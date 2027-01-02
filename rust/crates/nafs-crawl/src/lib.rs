//! nafs-crawl (Phase 48, SPECS.md): reading web pages for a knowledge pack.
//!
//! The crate has no store and no model. What a crawl needs from outside is a trait: [`Fetch`] gets a page,
//! [`Score`] says how close a link's words are to the subject, [`Sink`] takes each kept page. The gateway plugs in
//! the system's `curl`, the local embedder and the knowledge store; the tests plug in pages held in memory.

pub mod crawl;
pub mod criteria;
pub mod extract;
pub mod fetch;
pub mod plan;
pub mod robots;
pub mod urls;

pub use crawl::{
    crawl, read_one, Content, Item, Known, Limits, Outcome, Progress, Scope, Score, SharedWords,
    Sink, Skip, Skipped, Spec, Word,
};
pub use criteria::Criteria;
pub use extract::{extract, Fact, Link, LinkRole, Page, SiteKind};
pub use fetch::{CurlFetcher, Fetch, FetchError, Fetched, FetcherConfig, Validators};
pub use plan::Plan;
