#!/usr/bin/env bash
# Draws every screen of the terminal client (nafs) from scripted examples into docs/shared/tui:
# <name>.txt is plain text, <name>.ans carries the colours (view with cat). No gateway and no terminal are needed.
# Run it after a deliberate change to a screen; `cargo test -p nafs-tui` fails while the files are out of date.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-docs/shared/tui}"
cargo run --quiet --manifest-path rust/Cargo.toml -p nafs-tui --bin nafs -- --tour "$out"
