//! nafs-types: shared types and wire contracts (IF-005) for Nafs-Aql.
//! The JSON shapes mirror `api/openapi.yaml` and `api/schemas/*.schema.json`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use time::OffsetDateTime;
use uuid::Uuid;

/// Every timestamp this project writes, after Phase 38 (chrono replaced: RUSTSEC-2026-0543, chrono unmaintained,
/// no fixed version; the advisory's own two recommended alternatives are `jiff`, still pre-1.0 with no 1.0 date as of
/// this writing, and `time`, the mature 0.3 branch this project already needed nothing beyond: a UTC instant, RFC
/// 3339 text, and plain day/hour/minute arithmetic, none of which needs `jiff`'s timezone database).
///
/// `to_rfc3339()` keeps the method-call shape chrono's `DateTime<Utc>` had, so most call sites are an import and a
/// type-name change. Formatting always uses whatever sub-second precision the instant actually carries (`time`'s own
/// RFC 3339 writer; the same shape chrono's default produced), so a comparison between a value written before this
/// change and one written after sorts the same way its text always did: by the whole-second part first. Parsing
/// accepts any RFC 3339 text — any fractional width, `Z` or a numeric offset — so timestamps the previous engine
/// wrote still read back.
pub trait Rfc3339Ext {
    fn to_rfc3339(&self) -> String;
}
impl Rfc3339Ext for OffsetDateTime {
    fn to_rfc3339(&self) -> String {
        self.format(&time::format_description::well_known::Rfc3339)
            .expect("an OffsetDateTime always formats as RFC 3339")
    }
}

/// The current instant, in UTC. Replaces `chrono::Utc::now()`.
pub fn now_utc() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

/// RFC 3339 text (any fractional width, `Z` or a numeric offset) as a UTC instant. Replaces
/// `chrono::DateTime::parse_from_rfc3339(s).map(|t| t.with_timezone(&Utc))`.
pub fn parse_rfc3339(s: &str) -> std::result::Result<OffsetDateTime, time::error::Parse> {
    OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .map(|t| t.to_offset(time::UtcOffset::UTC))
}

/// `#[serde(with = "nafs_types::rfc3339")]` on an `OffsetDateTime` field: the same RFC 3339 text on the wire and in
/// storage that chrono's own `Serialize`/`Deserialize` impl for `DateTime<Utc>` produced and accepted.
pub mod rfc3339 {
    use super::{OffsetDateTime, Rfc3339Ext};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(t: &OffsetDateTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&t.to_rfc3339())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<OffsetDateTime, D::Error> {
        let s = String::deserialize(d)?;
        super::parse_rfc3339(&s).map_err(serde::de::Error::custom)
    }
}

/// Path that produced a reply (IF-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningMode {
    Fast,
    Slow,
}

/// Assurance level attached to every reply (FR-031).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Assurance {
    Verified,
    Consensus,
    Unverified,
    Abstained,
}

/// States of the request automaton (report Fig. 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TraceState {
    A,
    L,
    M,
    T,
    X,
    /// Phase 38: answered from the reasoning cache (a stored program ran; no model answered).
    C,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash, Default)]
#[serde(rename_all = "lowercase")]
pub enum Domain {
    Code,
    Math,
    Structured,
    Factual,
    Open,
    #[default]
    Other,
}

impl Domain {
    pub fn as_str(&self) -> &'static str {
        match self {
            Domain::Code => "code",
            Domain::Math => "math",
            Domain::Structured => "structured",
            Domain::Factual => "factual",
            Domain::Open => "open",
            Domain::Other => "other",
        }
    }
    pub fn all() -> [Domain; 6] {
        [
            Domain::Code,
            Domain::Math,
            Domain::Structured,
            Domain::Factual,
            Domain::Open,
            Domain::Other,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    pub content: String,
}

/// Optional inputs that make a task verifiable (FR-030).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerificationInputs {
    /// Python statements (asserts) appended after the candidate's code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tests: Option<Vec<String>>,
    /// HumanEval-style test program defining `check(candidate)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_code: Option<String>,
    /// Function name passed to `check` (HumanEval).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_point: Option<String>,
    /// Code prefix (e.g. HumanEval prompt) prepended when the answer is only a body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_prefix: Option<String>,
    /// Reference answer for the math verifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_answer: Option<String>,
    /// JSON Schema the answer must satisfy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<Value>,
    /// A Lean 4 theorem whose proof Lean must accept (Open Math Harness protocol, FR-090).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lean: Option<LeanTask>,
}

/// A frozen Lean statement: a whole `.lean` file whose theorem is proved by `sorry`. The answer must
/// reproduce the statement byte for byte and prove it; Lean decides, after textual rules that refuse
/// `sorry`, `axiom`, `native_decide` and commands that run code (FR-090).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LeanTask {
    pub statement: String,
    /// The theorem's name; read from the statement when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theorem: Option<String>,
}
impl VerificationInputs {
    /// Code tests that can actually run: plain asserts, or HumanEval `test_code` together with the
    /// `entry_point` that `check()` is called on (without it no assertion would execute; M1).
    pub fn has_code_tests(&self) -> bool {
        self.tests
            .as_ref()
            .map(|t| t.iter().any(|s| !s.trim().is_empty()))
            .unwrap_or(false)
            || (self.test_code.is_some()
                && self
                    .entry_point
                    .as_ref()
                    .map(|e| !e.trim().is_empty())
                    .unwrap_or(false))
    }
    pub fn is_verifiable(&self) -> bool {
        self.has_code_tests()
            || self
                .reference_answer
                .as_ref()
                .map(|r| !r.trim().is_empty())
                .unwrap_or(false)
            || self.json_schema.is_some()
            || self.lean.is_some()
    }
    /// Reason the inputs are malformed, if they are (used to reject requests with 400).
    pub fn validation_error(&self) -> Option<String> {
        if self.test_code.is_some()
            && self
                .entry_point
                .as_ref()
                .map(|e| e.trim().is_empty())
                .unwrap_or(true)
        {
            return Some("verification.test_code requires verification.entry_point (the function check() is called on)".into());
        }
        if let Some(ep) = &self.entry_point {
            if !ep.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Some("verification.entry_point must be a Python identifier".into());
            }
        }
        None
    }
}

/// FR-K20: which knowledge base a chat request answers from, and how.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct KnowledgeRequest {
    /// Knowledge base id.
    pub kb: String,
    /// How the knowledge base answers: `auto` (the best mode this base can serve, FR-K24), `rag` (the best passages
    /// as numbered sources), `graph` (relations around the question's entities first), `memory` (Memorilla's memory
    /// tokens, quick model only), `hybrid` (memory tokens and the top passages), `off` (none). Default `rag`.
    #[serde(default)]
    pub mode: Option<String>,
    /// Passages to use (default from `[knowledge] rag_k`).
    #[serde(default)]
    pub k: Option<usize>,
    /// Units or documents of the pack the answer may use; all of them when empty (FR-P50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChatRequest {
    #[serde(default)]
    pub conversation_id: Option<Uuid>,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub domain_hint: Option<Domain>,
    /// Speed-care control: price of compute relative to the loss of a wrong answer (FR-004).
    #[serde(default)]
    pub lambda: Option<f32>,
    /// Operator override (experiments, baselines).
    #[serde(default)]
    pub force_mode: Option<ReasoningMode>,
    #[serde(default)]
    pub verification: Option<VerificationInputs>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub thinking_budget: Option<u32>,
    #[serde(default)]
    pub show_reasoning: Option<bool>,
    /// Do not persist the conversation (evaluation and benchmark traffic).
    #[serde(default)]
    pub ephemeral: Option<bool>,
    /// Phase 35: before answering, go back in the stored conversation to its first `rewind_to` messages (0 = the
    /// start) and drop the rest. An edited message, or an answer asked for again, replaces what followed it instead
    /// of being added after it. Ignored for ephemeral requests and refused for rooms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewind_to: Option<usize>,
    /// Force this request into the audit stream (FR-040); evaluation and operator use.
    #[serde(default)]
    pub audit: Option<bool>,
    /// Ablation only (coupling test, ER-004): System 2 sees the System 1 draft. Ignored unless enabled in config.
    #[serde(default)]
    pub ablation_draft_conditioned: Option<bool>,
    /// FR-061: use (true) or skip (false) retrieval of earlier verified answers; default from config.
    #[serde(default)]
    pub retrieve: Option<bool>,
    /// FR-K20 (Phase 20): answer from a knowledge base.
    #[serde(default)]
    pub knowledge: Option<KnowledgeRequest>,
    /// FR-082: use (true) or skip (false) the adaptive reasoning exit; default from config.
    #[serde(default)]
    pub adaptive_exit: Option<bool>,
    /// ShadowPrefill (Phase 30): "off", "between" (after the reply, the models read the conversation as the next turn
    /// will show it), "other" (only the model that did not answer, as before Phase 34), "arrival" (warm the
    /// reasoning model while the quick one drafts) or "both"; default from `[shadow]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<String>,
    /// Phase 30: keep what changes with each question out of the system prompt; default from `[shadow]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_prefix: Option<bool>,
    /// Gate-calibration probe: with `force_mode = fast`, still draw the k agreement samples, so the draft's gate
    /// features are recorded with no System 2 call behind them. Used by the evaluation system `fast_probe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_probe: Option<bool>,
    /// Phase 8: stopping rule of the adaptive exit on non-verifiable tasks, "consistency" (k consecutive
    /// agreeing probes) or "posterior" (majority posterior above a collapsing bound); default from config.
    #[serde(default)]
    pub adaptive_exit_rule: Option<String>,
    /// FR-085: domains the adaptive exit applies to for this request (overrides the configured list);
    /// `["all"]` means every domain. On code and structured tasks the probe is a full answer that the
    /// exact verifier judges, and a passing probe becomes the final answer.
    #[serde(default)]
    pub adaptive_exit_domains: Option<Vec<String>>,
    /// FR-086: factor applied to the thinking budget on each verified retry round (0.25..=1.0);
    /// default from configuration (1.0 = the same budget every round).
    #[serde(default)]
    pub retry_budget_decay: Option<f32>,
    /// FR-091: "best" (repair the best-scoring candidate, Open Math Harness search) or "last"; default
    /// from configuration.
    #[serde(default)]
    pub repair_policy: Option<String>,
    /// FR-092: allow a code retry to answer with a Codex patch to the candidate; default from configuration.
    #[serde(default)]
    pub patch_repair: Option<bool>,
    /// FR-094: candidates generated at once per System 2 round on a verifiable task (1 = one at a time, the
    /// sequential loop); default from the width policy in configuration. Capped by the System 2 slots.
    #[serde(default)]
    pub parallel: Option<u32>,
    /// FR-094: repair rounds after the first on a verifiable task (0 = fresh candidates only), at most the domain's
    /// configured R; default is the configured R. Lets a round of concurrent candidates replace serial repairs.
    #[serde(default)]
    pub repair_rounds: Option<u32>,
    /// FR-094: run the first attempt alone and widen only after it fails (the concurrent round then replaces the serial
    /// repairs). Easy tasks pass the first attempt and pay nothing for the width; default from configuration.
    #[serde(default)]
    pub hedge_after_failure: Option<bool>,
    /// FR-096: System 1 samples drawn at once, and verified as they finish, when the draft fails its exact check and before
    /// System 2 is used (0 = escalate at once); at most 4 (the System 1 slots). Default from configuration.
    #[serde(default)]
    pub rescue: Option<u32>,
    /// FR-095: draw the agreement samples of an unverified draft (math) together with the draft in one batch instead of
    /// after it; default from configuration.
    #[serde(default)]
    pub fuse_samples: Option<bool>,
    /// Phase 38: try the reasoning cache before the models (`false` turns it off for this request; default from
    /// `[arc]`).
    #[serde(default)]
    pub arc: Option<bool>,
    /// In-process lab traffic (evaluation and load-test runs). Never read from HTTP; such replies are stored
    /// as ephemeral and kept out of the operational alerts (OR-004), which describe the live service.
    #[serde(skip)]
    pub lab: bool,
    /// Phase 40, evaluation only: personal context (recalled records and guidance, already delimited) assembled for
    /// a supplied history, put where the memory of earlier conversations goes. Never read from HTTP.
    #[serde(skip)]
    pub personal_context: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub reasoning_tokens: u32,
    #[serde(default)]
    pub thinking_budget: Option<u32>,
    pub wall_ms: u64,
    #[serde(default)]
    pub ttft_ms: Option<u64>,
    pub model_calls: u32,
    pub verifier_calls: u32,
    /// Where the time went (P7-T01): one entry per stage, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<StageTiming>,
}

/// One stage of a request's latency (P7-T01). Model stages carry the server's own split: queue wait in the
/// gateway, prompt evaluation (prefill) and generation (decode), and how much of the prompt came from the cache.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StageTiming {
    /// retrieval, draft, verify_draft, deliberate, verify, judge, persist.
    pub stage: String,
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode_ms: Option<f64>,
    /// Prompt tokens evaluated, and prompt tokens reused from the KV cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_n: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_n: Option<u32>,
    /// Tokens generated (answer and reasoning).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u32>,
    /// Free text, e.g. how an adaptive reasoning exit ended (P7-T08).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rates {
    /// True-accept rate (correct answers accepted).
    pub r: f64,
    /// False-accept rate (wrong answers accepted).
    pub phi: f64,
    pub n_mutants: u32,
    #[serde(default)]
    pub n_correct: u32,
    /// Clopper-Pearson 95% upper bound on phi.
    #[serde(default)]
    pub phi_upper95: Option<f64>,
    #[serde(default)]
    pub measured_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifierResult {
    pub verifier: String,
    pub passed: bool,
    #[serde(default)]
    pub score: Option<f32>,
    #[serde(default)]
    pub evidence: Option<String>,
    #[serde(default)]
    pub rates: Option<Rates>,
    #[serde(default)]
    pub duration_ms: u64,
    /// Exact verifiers accept at threshold 1.0 (Thm 1); soft ones never yield `verified`.
    #[serde(default)]
    pub exact: bool,
    /// Structured details, e.g. the judge's rubric scores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GateFeatures {
    pub mean_logprob: Option<f32>,
    pub min_logprob: Option<f32>,
    /// Phase 8: lowest mean log-prob over any `gate.confidence_window` consecutive draft tokens
    /// ("lowest group confidence"); a running minimum, so an early crossing is the full draft's value.
    #[serde(default)]
    pub low_window_logprob: Option<f32>,
    pub k: u8,
    pub agreement: Option<f32>,
    pub domain: Domain,
    pub verifiable: bool,
    pub draft_verified: Option<bool>,
    pub prompt_tokens: u32,
    pub draft_tokens: u32,
    /// FR-R3: the question repeats the previous user turn of the conversation (content-word overlap at or above
    /// `[gate] reask_overlap`), which is evidence the last answer did not satisfy.
    #[serde(default)]
    pub reask: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateRule {
    Fixed,
    Calibrated,
    Budget,
    ForcedFailedVerification,
    ForcedOverride,
    /// FR-R1: the calibrated rule would keep the draft, but its e1 bin's certified error bound is above
    /// `[gate] max_risk`, so it was escalated.
    UncertifiedBin,
    /// FR-R2: a feature the gate needs was missing (no log-probabilities), and `[gate] on_unknown` decided.
    UnknownEscalate,
    UnknownKeep,
    /// Phase 26: the quick answer from documents states what its passages do not (`[knowledge]
    /// support_escalate_below`), so the reasoning model answers from the same passages.
    UnsupportedBySources,
    /// Phase 38: answered by running a trusted entry of the reasoning cache; no model was asked to answer.
    ReasoningCache,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionRecord {
    pub decision_id: Uuid,
    pub request_id: String,
    #[serde(with = "rfc3339")]
    pub timestamp: OffsetDateTime,
    pub config_hash: String,
    pub model_profile: String,
    pub backend: String,
    pub calibration_version: Option<String>,
    pub features: GateFeatures,
    pub e1_hat: f32,
    pub e2_hat: f32,
    pub lambda: f32,
    pub delta_c: f32,
    pub escalate: bool,
    pub rule: GateRule,
    pub audit: bool,
    pub explanation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatReply {
    pub reply_id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub decision_id: Uuid,
    pub reasoning_mode: ReasoningMode,
    pub assurance: Assurance,
    pub trace_state: TraceState,
    pub states: Vec<TraceState>,
    pub message: Message,
    #[serde(default)]
    pub uncertainty_notice: Option<String>,
    #[serde(default)]
    pub verifier: Option<VerifierResult>,
    pub usage: Usage,
    #[serde(default)]
    pub degraded: bool,
    /// System 1 draft when the reply came from System 2.
    #[serde(default)]
    pub draft: Option<String>,
    #[serde(default)]
    pub reasoning: Option<String>,
    pub decision: DecisionRecord,
    pub domain: Domain,
    /// One record per System 2 attempt (empty on the fast path); used by the Phase-0 Beta fit (FR-021).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<RoundRecord>,
    /// True when System 2 saw the System 1 draft (coupling ablation only, ER-004).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft_conditioned: bool,
    /// FR-061: earlier verified answers placed in the prompt as data (provenance and score).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retrieved: Vec<Value>,
    /// FR-K21: knowledge-base passages placed in the prompt as numbered sources (document, heading, page, scores).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Value>,
}

/// SSE / WebSocket stream events (FR-006).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum StreamEvent {
    Start {
        request_id: String,
        conversation_id: Option<Uuid>,
        domain: Domain,
        backend: String,
    },
    Phase {
        state: TraceState,
        label: String,
    },
    Token {
        text: String,
        mode: ReasoningMode,
        reasoning: bool,
        round: u32,
    },
    Decision(Box<DecisionRecord>),
    Verification {
        round: u32,
        result: VerifierResult,
    },
    Retry {
        round: u32,
        of: u32,
        evidence: Option<String>,
    },
    Degraded {
        reason: String,
    },
    Done(Box<ChatReply>),
    Error {
        code: String,
        message: String,
    },
}
impl StreamEvent {
    pub fn name(&self) -> &'static str {
        match self {
            StreamEvent::Start { .. } => "start",
            StreamEvent::Phase { .. } => "phase",
            StreamEvent::Token { .. } => "token",
            StreamEvent::Decision(_) => "decision",
            StreamEvent::Verification { .. } => "verification",
            StreamEvent::Retry { .. } => "retry",
            StreamEvent::Degraded { .. } => "degraded",
            StreamEvent::Done(_) => "done",
            StreamEvent::Error { .. } => "error",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoundRecord {
    pub round: u32,
    pub candidate_tokens: u32,
    pub reasoning_tokens: u32,
    pub verifier: String,
    pub passed: bool,
}

/// Newline-delimited trace record (IF-010).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceRecord {
    pub schema_version: String,
    pub request_id: String,
    pub decision_id: Uuid,
    pub conversation_id: Option<Uuid>,
    #[serde(with = "rfc3339")]
    pub timestamp: OffsetDateTime,
    pub config_hash: String,
    pub model_profile: String,
    pub backend: String,
    pub model_hash: String,
    pub adapter_hash: String,
    pub domain: Domain,
    pub path: ReasoningMode,
    pub states: Vec<TraceState>,
    pub rounds: Vec<RoundRecord>,
    pub assurance: Assurance,
    pub usage: Usage,
    pub audit: bool,
}

/// Error taxonomy (spec Section 8.7).
#[derive(Debug, thiserror::Error)]
pub enum NafsError {
    #[error("bad request: {0}")]
    BadRequest(String),
    #[error("unauthorized")]
    Unauthorized,
    #[error("rate limited")]
    RateLimited,
    #[error("queue timeout for backend {0}")]
    QueueTimeout(String),
    #[error("backend unavailable: {0}")]
    BackendUnavailable(String),
    #[error("backend timeout: {0}")]
    BackendTimeout(String),
    #[error("backend protocol error: {0}")]
    BackendProtocol(String),
    #[error("thinking budget exhausted")]
    BudgetExhausted,
    #[error("verifier unavailable: {0}")]
    VerifierUnavailable(String),
    #[error("sandbox limit: {0}")]
    SandboxLimit(String),
    #[error("storage error: {0}")]
    Storage(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("internal error: {0}")]
    Internal(String),
    #[error("request cancelled by the client")]
    Cancelled,
    #[error("forbidden: {0}")]
    Forbidden(String),
    /// The request is well formed but clashes with existing state (for example a duplicate room name).
    #[error("conflict: {0}")]
    Conflict(String),
}
impl NafsError {
    pub fn code(&self) -> &'static str {
        match self {
            NafsError::BadRequest(_) => "E_BAD_REQUEST",
            NafsError::Unauthorized => "E_UNAUTHORIZED",
            NafsError::RateLimited => "E_RATE_LIMITED",
            NafsError::QueueTimeout(_) => "E_QUEUE_TIMEOUT",
            NafsError::BackendUnavailable(_) => "E_BACKEND_UNAVAILABLE",
            NafsError::BackendTimeout(_) => "E_BACKEND_TIMEOUT",
            NafsError::BackendProtocol(_) => "E_BACKEND_PROTOCOL",
            NafsError::BudgetExhausted => "E_BUDGET_EXHAUSTED",
            NafsError::VerifierUnavailable(_) => "E_VERIFIER_UNAVAILABLE",
            NafsError::SandboxLimit(_) => "E_SANDBOX_LIMIT",
            NafsError::Storage(_) => "E_STORAGE",
            NafsError::Config(_) => "E_CONFIG",
            NafsError::NotFound(_) => "E_NOT_FOUND",
            NafsError::Internal(_) => "E_INTERNAL",
            NafsError::Cancelled => "E_CANCELLED",
            NafsError::Forbidden(_) => "E_FORBIDDEN",
            NafsError::Conflict(_) => "E_CONFLICT",
        }
    }
    pub fn http_status(&self) -> u16 {
        match self {
            NafsError::BadRequest(_) => 400,
            NafsError::Unauthorized => 401,
            NafsError::RateLimited | NafsError::QueueTimeout(_) => 429,
            NafsError::NotFound(_) => 404,
            NafsError::Forbidden(_) => 403,
            NafsError::Conflict(_) => 409,
            NafsError::Cancelled => 499,
            NafsError::BackendUnavailable(_) => 503,
            NafsError::BackendTimeout(_) => 504,
            _ => 500,
        }
    }
}

pub type Result<T> = std::result::Result<T, NafsError>;

/// `POST /v1/harness/code` (FR-093): a bounded code agent over a small workspace.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodeAgentRequest {
    /// What to build or fix.
    pub task: String,
    /// Starting files (flat names, e.g. `solution.py`); empty starts from nothing.
    #[serde(default)]
    pub files: std::collections::BTreeMap<String, String>,
    /// The hidden tests that end the run (`tests` asserts, or HumanEval `test_code` + `entry_point`); they
    /// run against `solution.py`.
    pub verification: VerificationInputs,
    /// Model calls (1..=12); default from configuration.
    #[serde(default)]
    pub max_steps: Option<u32>,
    /// "system2" or "system1"; default from configuration.
    #[serde(default)]
    pub model: Option<String>,
    /// Phase 11 A/B override of `harness.context`: "append" (Codex transcript) or "reset" (Phase 10 loop).
    #[serde(default)]
    pub context: Option<String>,
    /// Phase 11 A/B override of `harness.constrain`: sample actions under the action grammar.
    #[serde(default)]
    pub constrain: Option<bool>,
    /// Phase 11 A/B override of `harness.stream_cut`: end the stream when the action is complete.
    #[serde(default)]
    pub stream_cut: Option<bool>,
    /// Phase 11 A/B override of `harness.edit_format`: "auto", "any" or "whole".
    #[serde(default)]
    pub edit_format: Option<String>,
    /// Phase 11 A/B override of `harness.unstick`: break a repetition loop (compact, sample more diversely).
    #[serde(default)]
    pub unstick: Option<bool>,
    /// Override of `harness.thinking_budget` (System 2 reasoning tokens per step, 64..=4096).
    #[serde(default)]
    pub thinking_budget: Option<u32>,
    /// Override of `harness.first_step_thinking_budget` (0 = off, else 64..=4096).
    #[serde(default)]
    pub first_step_thinking_budget: Option<u32>,
    /// Phase 14 override of `harness.cascade`: the first step on System 1 with several candidates, System 2 after.
    #[serde(default)]
    pub cascade: Option<bool>,
    /// Override of `harness.cascade_samples` (1..=4).
    #[serde(default)]
    pub cascade_samples: Option<u32>,
    /// Phase 16 override of `harness.lint`: refuse an edit whose Python file does not compile.
    #[serde(default)]
    pub lint: Option<bool>,
    /// Phase 16 override of `harness.rollback`: restore the best version when a change scores lower.
    #[serde(default)]
    pub rollback: Option<bool>,
    /// Phase 16 override of `harness.stuck_after` (0 = never, else 2..=12).
    #[serde(default)]
    pub stuck_after: Option<u32>,
    /// Phase 22 (FR-H2): cut older long observations before compacting (default true); false compacts at once.
    #[serde(default)]
    pub prune: Option<bool>,
    /// Phase 22: an older observation over this many bytes is cut when pruning (200..=4,000; default 1,200).
    #[serde(default)]
    pub prune_over: Option<u32>,
    /// Phase 22: override of `harness.compact_at_tokens` for this run (400..=20,000), to make a short run reach
    /// compaction when measuring it.
    #[serde(default)]
    pub compact_at_tokens: Option<u32>,
    /// Phase 16: the caller's conventions for this workspace (at most 2,000 characters), shown to the model with
    /// the task, as AGENTS.md, CLAUDE.md and GEMINI.md are in the agents that read them.
    #[serde(default)]
    pub guidance: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeAgentStep {
    pub step: u32,
    /// patch, write, run, read (lines of a saved output), submit, none, rejected (an edit the compile check refused)
    /// or model_error.
    pub action: String,
    /// What the model was shown after the action.
    pub observation: String,
    /// The verifier's verdict after a change to the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    pub ms: u64,
    /// What the step's model call cost (absent when the call failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<CodeAgentUsage>,
    /// The transcript was compacted before this step's call.
    #[serde(default)]
    pub compacted: bool,
    /// Older observations were cut before this step's call (FR-H2).
    #[serde(default)]
    pub pruned: bool,
    /// The model this step went to ("system1" on a cascade step).
    #[serde(default)]
    pub model: String,
    /// Candidates judged on this step (1 outside a cascade step).
    #[serde(default = "one")]
    pub samples: u32,
    /// Model calls retried before this step's reply arrived.
    #[serde(default)]
    pub retries: u32,
    /// Phase 16: the change scored below the best version so far and the files were restored to that version.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rolled_back: bool,
}
fn one() -> u32 {
    1
}

/// One model call of the code agent, as the server reported it (Phase 11).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CodeAgentUsage {
    /// Prompt tokens prefilled (not served from the server's cache).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u32>,
    /// Prompt tokens served from the cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode_ms: Option<f64>,
    pub completion_tokens: u32,
    pub reasoning_tokens: u32,
    /// stop, length, or action_complete (the stream was cut after the action).
    pub finish_reason: String,
    /// Sampled under the action grammar.
    pub constrained: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeAgentReply {
    pub run_id: Uuid,
    /// verified, exhausted, deadline, model_error, stuck (the same failure on `stuck_after` consecutive steps) or
    /// stopped (by the person who started it).
    pub status: String,
    /// `verified` only when the exact verifier accepted the returned files; otherwise `unverified`.
    pub assurance: Assurance,
    /// The verified files, or the best-scoring files seen.
    pub files: std::collections::BTreeMap<String, String>,
    pub passed: bool,
    pub score: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    pub steps: Vec<CodeAgentStep>,
    pub model_calls: u32,
    pub model: String,
    pub wall_ms: u64,
    /// "append" or "reset".
    #[serde(default)]
    pub context: String,
    /// Whether actions were sampled under the action grammar.
    #[serde(default)]
    pub constrained: bool,
    /// "auto", "any" or "whole".
    #[serde(default)]
    pub edit_format: String,
    /// Sandbox runs of the verifier (a workspace already judged is not judged again).
    #[serde(default)]
    pub verifier_calls: u32,
    #[serde(default)]
    pub compactions: u32,
    /// Prompt tokens prefilled over the run, and those served from the server's cache.
    #[serde(default)]
    pub prefill_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    /// Tokens decoded over the run (reasoning included).
    #[serde(default)]
    pub decoded_tokens: u64,
    /// The run's net change as a unified diff (returned files against the starting ones).
    #[serde(default)]
    pub diff: String,
    /// Phase 14: the first step went to System 1 with `cascade_samples` candidates.
    #[serde(default)]
    pub cascade: bool,
    #[serde(default)]
    pub cascade_samples: u32,
    /// Phase 16: edits refused by the compile check (they cost no verifier run).
    #[serde(default)]
    pub lint_rejections: u32,
    /// Phase 16: changes dropped because they scored below the best version so far.
    #[serde(default)]
    pub rollbacks: u32,
}

/// Lock acquisition that survives poisoning. A panic while a std lock was held poisons it, and `lock().unwrap()`
/// would then panic in every later request; these recover the guard instead (every critical section in this
/// workspace leaves its data valid or is a single statement), so one failed request cannot take the service down.
pub trait LockExt<T> {
    fn locked(&self) -> std::sync::MutexGuard<'_, T>;
}
impl<T> LockExt<T> for std::sync::Mutex<T> {
    fn locked(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The same for `RwLock`.
pub trait RwLockExt<T> {
    fn read_locked(&self) -> std::sync::RwLockReadGuard<'_, T>;
    fn write_locked(&self) -> std::sync::RwLockWriteGuard<'_, T>;
}
impl<T> RwLockExt<T> for std::sync::RwLock<T> {
    fn read_locked(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn write_locked(&self) -> std::sync::RwLockWriteGuard<'_, T> {
        self.write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
