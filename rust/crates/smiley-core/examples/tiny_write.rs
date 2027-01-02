//! Write the small random model the tests use, to try the servers without downloading one:
//! `cargo run --release -p smiley-core --example tiny_write -- /tmp/tiny.gguf [seed]`. It writes nonsense.
fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: tiny_write <file> [seed]");
    let seed = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    smiley_core::tiny::write(std::path::Path::new(&path), seed)
}
