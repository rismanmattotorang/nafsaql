//! Nafs-Aql in the terminal (Phase 47).
//!
//! The crate is split so that everything but the terminal and the network can be tested:
//!
//! * [`app`] holds the state and `App::update(Event) -> Vec<Command>`; it does no IO.
//! * [`ui`] draws an `App` through ratatui, so tests draw into a `TestBackend`.
//! * [`runtime`] owns the terminal and runs the commands against the gateway ([`api`]).
//! * [`ask`] is the non-interactive mode (`nafs ask "question"`).
//! * [`tour`] draws each screen from scripted state into text files for the documentation.
//!
//! Specification: `docs/spec/tui_spec.md`. Keys and commands: `docs/operations/tui.md`.

pub mod api;
pub mod app;
pub mod ask;
pub mod commands;
pub mod composer;
pub mod markdown;
pub mod runtime;
pub mod sse;
pub mod text;
pub mod theme;
pub mod tour;
pub mod ui;

#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod ui_tests;
