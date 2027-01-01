//! Server-sent events from a response body.
//!
//! `eventsource-stream` 0.2.3 panics when a stream starts with a UTF-8 byte order mark (RUSTSEC-2026-0733), and no
//! release has the fix. [`events`] takes the mark off before the parser sees it, so every reader of an event stream in
//! this workspace goes through here and none calls the parser directly.
use eventsource_stream::{EventStream, EventStreamError};
use futures::{Stream, StreamExt};

pub use eventsource_stream::Event;

const BOM: &[u8] = b"\xEF\xBB\xBF";

/// The events of a byte stream. A leading byte order mark is dropped, however the chunks divide it.
pub fn events<S, B, E>(
    body: S,
) -> impl Stream<Item = Result<Event, EventStreamError<E>>> + Unpin + Send
where
    S: Stream<Item = Result<B, E>> + Unpin + Send,
    B: AsRef<[u8]>,
    E: Send,
{
    let mut head = Head::default();
    EventStream::new(body.map(move |chunk| chunk.map(|b| head.strip(b.as_ref()))))
}

/// The start of the stream, until a byte arrives that is not part of a mark.
#[derive(Default)]
struct Head {
    /// Bytes that may still turn out to be a mark (at most two between chunks).
    held: Vec<u8>,
    past: bool,
}

impl Head {
    /// The chunk without leading marks. All of them go, not only the first: the parser would panic on a second one.
    /// Bytes still held when the stream ends are an unfinished character and no event, so they are left out.
    fn strip(&mut self, chunk: &[u8]) -> Vec<u8> {
        if self.past {
            return chunk.to_vec();
        }
        self.held.extend_from_slice(chunk);
        while self.held.starts_with(BOM) {
            self.held.drain(..BOM.len());
        }
        if BOM.starts_with(&self.held) {
            return Vec::new();
        }
        self.past = true;
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn read(chunks: &[&[u8]]) -> Vec<String> {
        let body =
            futures::stream::iter(chunks.iter().map(|c| Ok::<_, std::io::Error>(c.to_vec())));
        events(body).map(|e| e.unwrap().data).collect().await
    }

    #[tokio::test]
    async fn a_leading_byte_order_mark_is_dropped_however_it_is_split() {
        let whole = b"\xEF\xBB\xBFdata: one\n\ndata: two\n\n";
        for cut in 0..=whole.len() {
            let (a, b) = whole.split_at(cut);
            assert_eq!(read(&[a, b]).await, ["one", "two"], "cut at {cut}");
        }
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(read(&bytes).await, ["one", "two"]);
    }

    #[tokio::test]
    async fn repeated_marks_and_marks_alone_do_not_panic() {
        assert_eq!(
            read(&[b"\xEF\xBB\xBF\xEF\xBB", b"\xBFdata: x\n\n"]).await,
            ["x"]
        );
        assert!(read(&[b"\xEF\xBB\xBF"]).await.is_empty());
        assert!(read(&[b"\xEF\xBB"]).await.is_empty());
        assert!(read(&[]).await.is_empty());
    }

    #[tokio::test]
    async fn everything_else_reaches_the_parser_unchanged() {
        // A character that shares the mark's first byte, and a mark inside the data, are both text.
        assert_eq!(
            read(&["data: \u{feff}ｱ".as_bytes(), "é\n\n".as_bytes()]).await,
            ["\u{feff}ｱé"]
        );
        assert_eq!(read(&["\u{ff71}: y\ndata: z\n\n".as_bytes()]).await, ["z"]);
    }
}
