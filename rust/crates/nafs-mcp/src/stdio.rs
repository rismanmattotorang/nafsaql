//! The stdio transport: one JSON-RPC message per line in each direction (spec §4.1). Only protocol messages are
//! written to the output; logs go to stderr.

use crate::protocol::{classify, Incoming, RpcError, PARSE_ERROR};
use crate::server::{Connection, McpServer};
use serde_json::Value;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// Requests one connection may have running at once.
const MAX_INFLIGHT: usize = 64;
/// How long requests may keep running after the input has closed.
const EOF_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

enum Line {
    Message(Vec<u8>),
    TooLong,
    End,
}

/// Read one line of at most `max` bytes. A longer line is skipped to its end and reported, so one oversized
/// message cannot take the memory of the process.
async fn read_line<R: AsyncRead + Unpin>(
    r: &mut BufReader<R>,
    max: usize,
) -> std::io::Result<Line> {
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            return Ok(if too_long {
                Line::TooLong
            } else if line.is_empty() {
                Line::End
            } else {
                Line::Message(line)
            });
        }
        let (take, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        if !too_long {
            if line.len() + take > max + 1 {
                too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(&buf[..take]);
            }
        }
        r.consume(take);
        if done {
            return Ok(if too_long {
                Line::TooLong
            } else {
                Line::Message(line)
            });
        }
    }
}

/// Serve one connection until the input ends. Requests run side by side; a `notifications/cancelled` stops the
/// request it names, and nothing more is written for it.
pub async fn serve<R, W>(
    server: Arc<McpServer>,
    reader: R,
    mut writer: W,
    max_message_bytes: usize,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let writing = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            // serde_json never writes a raw newline inside a value, so one message is one line.
            let mut line = msg.to_string().into_bytes();
            line.push(b'\n');
            if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
                break;
            }
        }
    });
    let conn = Arc::new(Connection::stdio());
    let mut reader = BufReader::new(reader);
    loop {
        let line = match read_line(&mut reader, max_message_bytes).await? {
            Line::End => break,
            Line::TooLong => {
                let e = RpcError::invalid_request(format!(
                    "a message is at most {max_message_bytes} bytes"
                ));
                let _ = tx.send(e.to_response(None));
                continue;
            }
            Line::Message(l) => l,
        };
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let msg: Value = match serde_json::from_slice(&line) {
            Ok(v) => v,
            Err(e) => {
                let e = RpcError::new(PARSE_ERROR, format!("Parse error: {e}"));
                let _ = tx.send(e.to_response(None));
                continue;
            }
        };
        match classify(msg) {
            Err((id, e)) => {
                let _ = tx.send(e.to_response(id.as_ref()));
            }
            Ok(Incoming::Response) => {}
            Ok(Incoming::Notification { method, params }) => {
                server.handle_notification(&conn, &method, &params)
            }
            Ok(Incoming::Request { id, method, params }) => {
                if conn.inflight() >= MAX_INFLIGHT {
                    let e = RpcError::invalid_request(format!(
                        "more than {MAX_INFLIGHT} requests are in flight on this connection"
                    ));
                    let _ = tx.send(e.to_response(Some(&id)));
                    continue;
                }
                let (server, conn2, tx2, id2) =
                    (server.clone(), conn.clone(), tx.clone(), id.clone());
                let (work, handle) = futures::future::abortable(async move {
                    let out = server
                        .handle_request(&conn2, &id2, &method, params, Some(tx2.clone()))
                        .await;
                    // Removed before the response is written: a cancellation that arrives now is too late, and
                    // the id may be used again.
                    conn2.finish(&id2);
                    let _ = tx2.send(out.response);
                });
                if !conn.track(&id, handle) {
                    let e = RpcError::invalid_request(
                        "this id belongs to a request that is still running",
                    );
                    let _ = tx.send(e.to_response(Some(&id)));
                    continue;
                }
                tokio::spawn(work);
            }
        }
    }
    // The input is closed. Requests that are nearly done may still answer (so `echo request | nafs-mcp` works);
    // after a short wait whatever is left is stopped, because the client is gone.
    drop(tx);
    let mut writing = writing;
    if tokio::time::timeout(EOF_GRACE, &mut writing).await.is_err() {
        conn.cancel_all();
        let _ = writing.await;
    }
    Ok(())
}
