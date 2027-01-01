//! Personal harness (Phase 40), after HyperHarness (Tan et al., arXiv 2611.29062).
//!
//! One person's history is turned, once, into a small rule program that decides for each request whether earlier
//! conversations are read, with which queries and how deep (`route`), which retrieved records are left out (`keep`),
//! and what short guidance goes with them (`guidance`). The program is data: it is interpreted here under fixed
//! limits, and nothing in it can call a model, read a file or raise a limit.
//!
//! Three layers with fixed edit rights, as in the paper:
//! - the **host** (this crate's interpreter, limits and check) is fixed;
//! - the **generator** ([`generator::GeneratorSpec`]) is a set of registered parameters, selected once across
//!   training users by [`select`] and then frozen;
//! - the **program** ([`program::Program`]) is written per person by a constructor ([`construct`]) from the
//!   [`digest`] of that person's history, and accepted only by [`check`].
//!
//! No I/O: storage, retrieval and the model call live in `nafs-memory` and `nafs-core`.

pub mod check;
pub mod construct;
pub mod digest;
pub mod generator;
pub mod program;
pub mod run;
pub mod select;
pub mod text;

pub use check::{check, CheckReport};
pub use digest::{digest, Digest, HistoryItem};
pub use generator::{GeneratorSpec, Pack};
pub use program::{Limits, Program};
pub use run::{guidance, keep, route, Guidance, Plan, Record};
