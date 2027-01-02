//! nafs-harness: the parts of two agent harnesses that Nafs-Aql integrates, as pure logic.
//!
//! - From **Open Math Harness** (Apache-2.0): Lean's textual rules and strict verify protocol (`lean`), the
//!   discovery scoring protocol (`scoring`) and a best-first candidate tree (`search`).
//! - From **OpenAI Codex** (Apache-2.0, Copyright 2025 OpenAI): the `apply_patch` format and fuzzy matcher
//!   (`patch`), middle truncation and the exec output format (`truncate`), and the shape of the turn loop
//!   (`agent`).
//!
//! - From the **current Codex CLI** (f8cc658, Apache-2.0) and **OpenCode** (3ddd198, MIT), Phase 47, as ideas
//!   rewritten for a small local model: project instruction files (`instructions`), a plan the transcript carries
//!   (`plan`), a shortening ladder before compaction (`context`), checkpoints (`snapshot`), permission rules
//!   (`permission`), a run record and resume (`session`), a cycle guard (`loopguard`) and a hint for a patch that
//!   missed (`hint`). Settings: `ext`. Exact replay of model requests is `replay`; long outputs kept whole, `spill`. See `docs/spec/harness_memory_upgrade_spec.md`.
//!
//! Nothing here runs a process, opens a socket or touches the filesystem: Lean, Python and the models are
//! reached through closures and traits the host provides (`nafs-verify` runs both interpreters in its OS
//! sandbox). See `docs/research/harness_integration.md` and this crate's `NOTICE`.
pub mod agent;
pub mod context;
pub mod diff;
pub mod ext;
pub mod grammar;
pub mod hint;
pub mod instructions;
pub mod lean;
pub mod loopguard;
pub mod patch;
pub mod permission;
pub mod plan;
pub mod replay;
pub mod scoring;
pub mod search;
pub mod session;
pub mod snapshot;
pub mod spill;
pub mod truncate;
