//! Reading server-sent events: the one thing the parser we use gets wrong.

use futures::{Stream, StreamExt};

/// The byte stream without a leading UTF-8 byte order mark, which the event-stream format allows and
/// `eventsource-stream` 0.2.3 panics on (RUSTSEC-2026-0733, no fixed release).
pub fn without_bom<B: AsRef<[u8]>, E>(
    bytes: impl Stream<Item = Result<B, E>>,
) -> impl Stream<Item = Result<Vec<u8>, E>> {
    const BOM: &[u8] = b"\xEF\xBB\xBF";
    // The first bytes, until there are enough of them to tell.
    let mut head = Some(Vec::new());
    bytes.map(move |chunk| {
        chunk.map(|b| {
            let Some(h) = head.as_mut() else {
                return b.as_ref().to_vec();
            };
            h.extend_from_slice(b.as_ref());
            if h.len() < BOM.len() && BOM.starts_with(h) {
                return Vec::new();
            }
            let h = head.take().unwrap_or_default();
            h.strip_prefix(BOM).map(<[u8]>::to_vec).unwrap_or(h)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_mark_goes_however_it_is_split_and_nothing_else_does() {
        let run = |chunks: &[&[u8]]| {
            let s = futures::stream::iter(chunks.iter().map(|c| Ok::<_, ()>(c.to_vec())));
            let v: Vec<_> = futures::executor::block_on(without_bom(s).collect());
            v.into_iter().flat_map(|r| r.unwrap()).collect::<Vec<u8>>()
        };
        assert_eq!(run(&[b"\xEF\xBB\xBFdata: a\n\n"]), b"data: a\n\n");
        assert_eq!(run(&[b"\xEF", b"\xBB", b"\xBFda", b"ta"]), b"data");
        assert_eq!(run(&[b"", b"da", b"\xEF\xBB\xBF"]), b"da\xEF\xBB\xBF");
        assert_eq!(run(&[b"\xEF\xBBx"]), b"\xEF\xBBx");
    }
}
