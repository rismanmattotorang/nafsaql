//! `nafs-smiley-server`: one GGUF model served by the vendored Smiley Core engine behind the subset of the
//! OpenAI chat API that `nafs_core::Backend` speaks. The gateway then treats it like llama-server or vLLM
//! (`[backends.smiley]`, Phase 15): `POST /v1/chat/completions` (streamed or not, with `usage` and llama-style
//! `timings`), `GET /v1/models` (the health check), `GET /health`, `GET /metrics`.
//!
//! What it maps, and how:
//! - `messages` -> a Smiley session: the system message is the session's system text, earlier user/assistant
//!   pairs are seeded as history, the last user message is the turn. The session is reset per request; its
//!   cache prefix is reused when the new prompt shares it (the system prompt, the agent's prompt).
//! - `chat_template_kwargs.enable_thinking` -> `SessionCfg::thinking` (Qwen3's empty reasoning block when off).
//! - `thinking_budget_tokens` -> the reasoning span is counted by token; at the budget the turn is cancelled and
//!   replanned with the reasoning so far plus `</think>` as the assistant's prefix (`SessionCfg::assistant_prefix`,
//!   a Nafs-Aql addition), so the answer follows as llama-server's budget forcing does.
//! - `logprobs` -> each content token's log-probability (`Emitted::logprob`, a Nafs-Aql addition), which the gate's
//!   fixed rule reads.
//! - `response_format`, `guided_choice`, `guided_regex` (Phase 49) -> a format the reply is held to token by token
//!   (`format.rs`), from the end of the reasoning on.
//! - `conversation` (Phase 49) -> names the chat, so that its cache may be kept on disk (`--kv-dir`) and is deleted
//!   with it. A request without it is never written.
//! - `n > 1` and `grammar` (llama.cpp's own notation) are refused (400).
//!
//! - `memory_embeds` (Phase 20) -> Memorilla's memory tokens: the vectors replace the embeddings of the placeholder
//!   token's positions in the prompt (`Engine::admit_with_inputs`).
//!
//! - `GET /v1/cache`, `POST /v1/cache` (Phase 34): the prefix store's size and budget, and changing them while the
//!   server runs (`{"prefix_cache_mb": 256}`, `{"flush": true}`), applied by the engine thread between steps.
//!
//! - `POST /v1/decide` (Phase 49): questions about a text, answered with probabilities (`decide.rs`).
//! - `GET`/`DELETE /v1/cache/disk`: the saved conversations, and clearing them (`?conversation=` for one).
//!
//! One session per process (one stream at a time; requests queue): run one process per model, as with llama-server.
mod decide;
mod embed;
mod format;

use axum::{
    extract::State,
    http::StatusCode,
    response::{sse::Event, IntoResponse, Response, Sse},
    routing::{get, post},
    Json, Router,
};
use clap::Parser;
use serde_json::{json, Value};
use smiley_core::model::Model;
use smiley_core::serve::{Emission, Engine, Extras, Finish, SlotCfg, SlotId};
use smiley_core::template::Template;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Parser, Debug)]
#[command(about = "Serve a GGUF model with Smiley Core behind the OpenAI chat API")]
struct Args {
    /// The GGUF file (llama, qwen2 or qwen3; F32/F16/Q8_0/Q5_0/Q4_K/Q6_K tensors).
    #[arg(short = 'm', long)]
    model: std::path::PathBuf,
    /// The model id reported by /v1/models and expected in requests (any id is accepted).
    #[arg(long, default_value = "smiley")]
    alias: String,
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    #[arg(long, default_value_t = 8201)]
    port: u16,
    #[arg(short = 't', long)]
    threads: Option<usize>,
    /// Threads that read a prompt (prefill); default: the same as --threads. Reading a prompt scales with every
    /// core, writing tokens does not, so a machine that decodes best a thread short of its cores can still read
    /// prompts with all of them. For an embedding server, which only reads, this replaces --threads.
    #[arg(long = "prefill-threads")]
    prefill_threads: Option<usize>,
    /// Context length (clamped to the model's training context).
    #[arg(short = 'c', long, default_value_t = 8192)]
    ctx: usize,
    /// KV cache precision: f16 or i8.
    #[arg(long, default_value = "f16")]
    kv: String,
    /// A DSpark drafter directory (config.json + model.safetensors) trained for this model; greedy requests only.
    #[arg(long)]
    dspark: Option<std::path::PathBuf>,
    /// Phase 44: suffix speculation (prompt lookup, `smiley_core::suffix`) while one user is served alone, at any
    /// temperature: drafts are verified against the slot's own position-keyed draw, so the answer is unchanged.
    #[arg(long, default_value_t = false)]
    speculate: bool,
    /// Memory (MB) for snapshots of finished conversations' caches, so a prompt that shares a long beginning with an
    /// earlier one (not only the last) is not prefilled again; 0 = off. Not used with a DSpark drafter.
    #[arg(long = "prefix-cache-mb", default_value_t = 768)]
    prefix_cache_mb: usize,
    /// ShadowPrefill (Phase 30): while real requests are decoding, read one chunk of a shadow request every N steps
    /// (0 = shadows are read only when nothing else is being served).
    #[arg(long = "shadow-every", default_value_t = 0)]
    shadow_every: usize,
    /// Users served at once, each in one row of the same weight pass. Above the machine's roofline ridge
    /// (about seven rows here) another row adds no throughput and every user waits longer for its own tokens.
    #[arg(long, default_value_t = smiley_core::serve::DEFAULT_MAX_SLOTS)]
    slots: usize,
    /// Run the projections a LittleBit sidecar (`<model>.gguf.slb`, built by `lb_convert`) covers from it. Off by
    /// default: post-training sidecars measured here produce wrong answers (docs/decisions/013), so a stale one
    /// beside a model must not switch the weights silently. A missing or corrupt sidecar refuses to start.
    #[arg(long, default_value_t = false)]
    littlebit: bool,
    /// Do not read the weights into memory ahead of the first request (Phase 34). By default a thread walks the model
    /// file in the order a forward pass reads it, so a freshly started server's first request does not wait for the
    /// disk a page at a time; the server answers requests meanwhile.
    #[arg(long = "no-read-ahead", default_value_t = false)]
    no_read_ahead: bool,
    /// Give the prompt's last token a pass over the weights of its own, as before Phase 34, instead of sampling the
    /// first token from the last prompt chunk's pass (for measuring the two against each other).
    #[arg(long = "no-fuse-first-token", default_value_t = false)]
    no_fuse_first_token: bool,
    /// Serve an embedding model (Qwen3-Embedding) behind `POST /v1/embeddings` instead of the chat API (Phase 20).
    #[arg(long, default_value_t = false)]
    embedding: bool,
    /// Requests that may wait for a slot beyond the `--slots` being served; further ones get 503 with `Retry-After`
    /// (Phase 47). The default keeps the old total of 8 with the default 4 slots.
    #[arg(long = "max-waiting", default_value_t = 4)]
    max_waiting: usize,
    /// Directory for conversations' caches (Phase 49): one pushed out of memory, and every one at a clean stop, is
    /// written there and read back when the conversation goes on. Not set: nothing is written.
    #[arg(long = "kv-dir")]
    kv_dir: Option<std::path::PathBuf>,
    /// Most the directory may hold (MB); the conversations unused for longest go first.
    #[arg(long = "kv-dir-mb", default_value_t = 2048)]
    kv_dir_mb: u64,
    /// Divides the logits of a decision's options before they become probabilities (fitted per model).
    #[arg(long = "decide-temperature", default_value_t = 1.0)]
    decide_temperature: f32,
    /// Longest text embedded, in tokens (embedding mode); longer texts are truncated.
    #[arg(long = "embed-max-tokens", default_value_t = 1024)]
    embed_max_tokens: usize,
}

struct App {
    /// The engine thread's queue: every request is served there, several at a time.
    jobs: std::sync::mpsc::Sender<EngineMsg>,
    engine: Arc<EngineShared>,
    model: Arc<Model>,
    template: Template,
    default_system: Option<&'static str>,
    /// Token ids that end a turn under this model's template.
    stop: Vec<u32>,
    max_ctx: usize,
    max_slots: usize,
    /// Requests served or waiting before new ones are refused: the slots plus `--max-waiting` (Phase 47).
    max_busy: usize,
    alias: String,
    think_open: Option<u32>,
    think_close: Option<u32>,
    /// Requests being served or waiting (llama-server's `requests_processing`).
    busy: AtomicUsize,
    requests: AtomicU64,
    tokens: AtomicU64,
    started: Instant,
    simd: &'static str,
    formats: format::Formats,
    /// The option letters as single tokens; empty when the vocabulary lacks one, and then decisions are refused.
    letters: Vec<u32>,
    decide_temperature: f32,
    /// "dense" or "littlebit", reported in every response's timings.
    weights: &'static str,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let a = Args::parse();
    let threads = a
        .threads
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()));
    if a.embedding {
        embed::run(
            &a.model,
            a.alias.clone(),
            &a.host,
            a.port,
            a.prefill_threads.unwrap_or(threads),
            a.embed_max_tokens,
        )
        .await;
        return;
    }
    let t0 = Instant::now();
    let gguf = match smiley_core::gguf::Gguf::open(&a.model).and_then(|g| {
        smiley_core::check_compatible(&g)?;
        Ok(g)
    }) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("cannot open {}: {e}", a.model.display());
            std::process::exit(2);
        }
    };
    let template = match Template::detect(&gguf) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cannot serve {}: {e}", a.model.display());
            std::process::exit(2);
        }
    };
    let model = match smiley_core::model::keep::open_with(&a.model, a.littlebit) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("cannot open {}: {e}", a.model.display());
            std::process::exit(2);
        }
    };
    let kv_prec = if a.kv == "i8" {
        smiley_core::kv::KvPrec::I8
    } else {
        smiley_core::kv::KvPrec::F16
    };
    let max_ctx = a.ctx.clamp(32, model.cfg.ctx_train);
    let prefill_threads = a.prefill_threads.unwrap_or(threads).max(1);
    let mut engine = Engine::with_prefill_threads(
        model.clone(),
        threads,
        prefill_threads,
        max_ctx,
        a.slots,
        kv_prec,
        a.prefix_cache_mb << 20,
    );
    engine.shadow_every = a.shadow_every;
    engine.speculate = a.speculate;
    engine.fuse_first_token = !a.no_fuse_first_token;
    // The token that opens a turn: with it the engine can tell a conversation that has moved past its last turn
    // (whose cache the next request takes) from another conversation or another sample (copied from).
    engine.turn_starts = model.tk.id_of(template.turn_start()).into_iter().collect();
    let cache_mb = engine.cache_bytes_per_slot() >> 20;
    if let Some(dir) = &a.kv_dir {
        engine.disk = open_disk(dir, a.kv_dir_mb << 20, &model, kv_prec);
    }
    if !a.no_read_ahead {
        let m = model.clone();
        let _ = std::thread::Builder::new()
            .name("smiley-read-ahead".into())
            .spawn(move || {
                let t = Instant::now();
                let bytes = m.read_ahead();
                tracing::info!(
                    "read-ahead: {} MB of weights in memory after {:.1} s",
                    bytes >> 20,
                    t.elapsed().as_secs_f64()
                );
            });
    }
    let (jobs, rx) = std::sync::mpsc::channel::<EngineMsg>();
    let shared = Arc::new(EngineShared::default());
    {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("smiley-engine".into())
            .spawn(move || {
                // Phase 47: `/health` reports a dead engine thread (a panic in a kernel) instead of "ok" for ever.
                let alive = EngineAlive(shared.clone());
                engine_thread(engine, rx, shared);
                drop(alive);
            })
            .expect("spawn the engine thread");
    }
    let stop = template.stop_ids(&model.tk);
    let app = Arc::new(App {
        formats: format::Formats::new(model.clone(), stop.first().copied().unwrap_or(model.tk.eos)),
        letters: letters(&model),
        decide_temperature: a.decide_temperature.clamp(0.05, 20.0),
        think_open: model.tk.id_of("<think>"),
        think_close: model.tk.id_of("</think>"),
        stop,
        default_system: template.default_system(model.name()),
        template,
        max_ctx,
        max_slots: a.slots,
        max_busy: admission_cap(a.slots, a.max_waiting),
        alias: a.alias.clone(),
        busy: AtomicUsize::new(0),
        requests: AtomicU64::new(0),
        tokens: AtomicU64::new(0),
        started: Instant::now(),
        simd: smiley_core::simd_name(),
        weights: if model.lb_summary().is_some() {
            "littlebit"
        } else {
            "dense"
        },
        jobs,
        engine: shared,
        model,
    });
    let weights = match app.model.lb_summary() {
        Some((n, bytes)) => format!("LittleBit ({n} projections, {} MB of factors)", bytes >> 20),
        None => "dense".to_string(),
    };
    tracing::info!(
        "smiley-core: {} loaded in {:.1} s, {} threads ({} to read prompts), {}, ctx {}, {} slots ({} MB of cache each), {} weights, think tokens {:?}/{:?}",
        a.model.display(),
        t0.elapsed().as_secs_f64(),
        threads,
        prefill_threads,
        app.simd,
        max_ctx,
        a.slots,
        cache_mb,
        weights,
        app.think_open,
        app.think_close
    );
    let router = Router::new()
        .route("/health", get(health))
        .route("/v1/models", get(models))
        .route("/metrics", get(metrics))
        .route("/v1/cache", get(cache_get).post(cache_post))
        .route("/v1/cache/disk", get(disk_get).delete(disk_delete))
        .route("/v1/decide", post(decide_route))
        .route("/v1/chat/completions", post(chat))
        .with_state(app.clone());
    let addr = format!("{}:{}", a.host, a.port);
    let listener = tokio::net::TcpListener::bind(&addr).await.expect("bind");
    tracing::info!("listening on http://{addr}");
    // Phase 47: SIGTERM / Ctrl-C stop accepting, let requests in flight finish for a bounded time, then exit.
    let (began_tx, began_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = axum::serve(listener, router).with_graceful_shutdown(async move {
        #[cfg(unix)]
        {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("signal handler");
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("shutting down");
        let _ = began_tx.send(());
    });
    tokio::select! {
        r = std::future::IntoFuture::into_future(serve) => r.expect("serve"),
        _ = async {
            if began_rx.await.is_ok() {
                tokio::time::sleep(SHUTDOWN_GRACE).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => tracing::warn!("requests were still in flight after {} s; exiting", SHUTDOWN_GRACE.as_secs()),
    }
    // Phase 49: named conversations still in memory go to disk before the process ends.
    let (reply, done) = tokio::sync::oneshot::channel();
    if app.jobs.send(EngineMsg::Persist { reply }).is_ok() {
        let whole = tokio::time::timeout(PERSIST_GRACE + SHUTDOWN_GRACE, done).await;
        if !matches!(whole, Ok(Ok(true))) {
            tracing::warn!("not every conversation was saved");
        }
    }
}

/// How long the disk may take to save conversations at a stop.
const PERSIST_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// The option letters A to Z as tokens, when each is one.
fn letters(model: &Model) -> Vec<u32> {
    let one = |i| match model.tk.encode(&decide::letter(i).to_string())[..] {
        [t] => Some(t),
        _ => None,
    };
    (0..decide::MAX_OPTIONS)
        .map(one)
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// The disk store, or `None` with the reason in the log: the engine serves without it.
fn open_disk(
    dir: &std::path::Path,
    budget: u64,
    model: &Model,
    prec: smiley_core::kv::KvPrec,
) -> Option<smiley_core::store::DiskStore> {
    use smiley_core::store::{DiskStore, Identity};
    let c = model.cfg;
    let like = smiley_core::kv::KvCache::new(prec, c.n_layer, c.n_kv_head, c.head_dim, 1);
    let id = Identity::of(model.gguf().file_bytes(), &like);
    let at = dir.to_path_buf();
    match DiskStore::open(dir, id, budget, move |need| room_for(&at, need)) {
        Ok(d) => {
            let s = d.stats();
            tracing::info!(
                "saved conversations: {} files, {} MB in {}",
                s.files,
                s.bytes >> 20,
                dir.display()
            );
            Some(d)
        }
        Err(e) => {
            tracing::warn!("conversations will not be saved: {}: {e}", dir.display());
            None
        }
    }
}

/// Free space a saved conversation must leave on the disk.
const KEEP_FREE: u64 = 5 << 30;

fn room_for(dir: &std::path::Path, need: u64) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `path` is a terminated string and `st` is written by the call before it is read.
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
            return false;
        }
        #[allow(clippy::unnecessary_cast)]
        let free = st.f_bavail as u64 * st.f_frsize as u64;
        free >= need.saturating_add(KEEP_FREE)
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, need);
        true
    }
}

/// A conversation's name as the engine keeps it (FNV-1a; never 0, which means unnamed).
fn owner_of(name: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in name.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    h.max(1)
}

/// How long requests in flight may finish after a stop signal.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

async fn disk_get(State(s): State<Arc<App>>) -> Response {
    let d = *s.engine.disk.lock().unwrap_or_else(|e| e.into_inner());
    Json(disk_json(d)).into_response()
}

fn disk_json(d: Option<smiley_core::store::DiskStats>) -> Value {
    match d {
        None => json!({"enabled": false}),
        Some(d) => {
            json!({"enabled": true, "conversations": d.files, "mb": d.bytes >> 20, "bytes": d.bytes,
            "budget_mb": d.budget >> 20, "written": d.written, "restored": d.restored,
            "positions_restored": d.positions_restored, "rejected": d.rejected, "refused": d.refused})
        }
    }
}

async fn disk_delete(
    State(s): State<Arc<App>>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Response {
    let owner = match q.get("conversation").map(String::as_str) {
        Some("") => return bad("conversation is empty"),
        name => name.map(owner_of),
    };
    let (reply, done) = tokio::sync::oneshot::channel();
    let sent = s.jobs.send(EngineMsg::Forget { owner, reply }).is_ok();
    match tokio::time::timeout(std::time::Duration::from_secs(60), done).await {
        Ok(Ok(n)) if sent => Json(json!({"deleted": n})).into_response(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": {"message": "the engine did not answer", "type": "server_error", "code": 503}})),
        )
            .into_response(),
    }
}

/// `POST /v1/decide`: see `decide.rs`.
async fn decide_route(State(app): State<Arc<App>>, Json(body): Json<Value>) -> Response {
    let d = match decide::of_request(&body, app.decide_temperature) {
        Ok(d) => d,
        Err(e) => return bad(e),
    };
    if app.letters.is_empty() {
        return bad("this model's vocabulary has no single token for each letter");
    }
    if !try_reserve(&app.busy, app.max_busy) {
        return overloaded();
    }
    let _busy = BusyGuard(app.clone());
    app.requests.fetch_add(1, Ordering::SeqCst);
    let t0 = Instant::now();
    let (mut answers, mut read, mut reused) = (Vec::with_capacity(d.questions.len()), 0, 0);
    for q in &d.questions {
        let text = smiley_core::serve::chat_prompt(
            app.template,
            Some(decide::SYSTEM),
            &[],
            &decide::message(&d, q),
            false,
            None,
        );
        let prompt = app.model.tk.encode(&text);
        if prompt.len() + 1 >= app.max_ctx {
            return bad(format!(
                "the text and a question are {} tokens; this model is served with {} positions",
                prompt.len(),
                app.max_ctx
            ));
        }
        let (out, mut rx) = tokio::sync::mpsc::unbounded_channel::<Emission>();
        let job = Job {
            prompt,
            cfg: SlotCfg {
                max_tokens: 1,
                stop: app.stop.clone(),
                labels: app.letters[..q.options.len()].to_vec(),
                ..SlotCfg::default()
            },
            extras: Extras::default(),
            out,
            duty: 1.0,
        };
        let sent = app.jobs.send(EngineMsg::Run(Box::new(job))).is_ok();
        let em = match rx.recv().await {
            Some(em) if sent && em.labels.len() == q.options.len() => em,
            Some(Emission {
                finish: Some(Finish::Error(e)),
                ..
            }) => return server_error(e),
            _ => return server_error("the engine did not answer".into()),
        };
        if let Some(c) = &em.cost {
            read += c.prefilled + 1;
            reused += c.prompt_tokens - c.prefilled - 1;
        }
        answers.push(decide::answer(q, &em.labels, d.temperature));
    }
    Json(json!({"object": "decision", "model": app.alias, "temperature": d.temperature, "answers": answers,
        "usage": {"prompt_tokens": read, "reused_tokens": reused, "completion_tokens": 0},
        "ms": t0.elapsed().as_secs_f64() * 1e3}))
    .into_response()
}

fn overloaded() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(axum::http::header::RETRY_AFTER, "2")],
        Json(json!({"error": {"message": "too many requests are waiting for this model", "type": "overloaded_error", "code": 503}})),
    )
        .into_response()
}

fn server_error(message: String) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": {"message": message, "type": "server_error", "code": 500}})),
    )
        .into_response()
}

async fn health(State(s): State<Arc<App>>) -> Response {
    if s.engine.dead.load(Ordering::SeqCst) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"status": "error", "error": {"message": "the engine thread has stopped; restart the server"}})),
        )
            .into_response();
    }
    Json(json!({"status": "ok", "kernels": s.simd, "kernels_note": smiley_core::isa::note()}))
        .into_response()
}

/// Marks the engine as stopped when the engine thread ends, also by a panic (Phase 47).
struct EngineAlive(Arc<EngineShared>);
impl Drop for EngineAlive {
    fn drop(&mut self) {
        self.0.dead.store(true, Ordering::SeqCst);
    }
}

/// Requests served or waiting at once: every slot plus the waiting room. The old fixed total of 8 refused requests
/// while slots were free when a server ran with 8 or more slots.
fn admission_cap(slots: usize, max_waiting: usize) -> usize {
    slots.max(1) + max_waiting
}

async fn models(State(s): State<Arc<App>>) -> Json<Value> {
    Json(
        json!({"object": "list", "data": [{"id": s.alias, "object": "model", "owned_by": "smiley-core", "weights": s.weights}]}),
    )
}

async fn metrics(State(s): State<Arc<App>>) -> String {
    let (entries, bytes, hits, saved) = *s
        .engine
        .prefix_full
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (taken, copied, evicted) = *s.engine.handoff.lock().unwrap_or_else(|e| e.into_inner());
    format!(
        "# Smiley Core server\nllamacpp:requests_processing {}\nllamacpp:requests_deferred {}\nsmiley_slots_total {}\nsmiley_requests_total {}\nsmiley_tokens_predicted_total {}\nsmiley_decode_steps_total {}\nsmiley_decode_rows_total {}\nsmiley_uptime_seconds {}\nsmiley_prefix_entries {}\nsmiley_prefix_bytes {}\nsmiley_prefix_budget_bytes {}\nsmiley_prefix_reuses_total {}\nsmiley_prefix_positions_saved_total {}\nsmiley_prefix_taken_total {}\nsmiley_prefix_copied_total {}\nsmiley_prefix_evicted_total {}\n",
        s.engine.active.load(Ordering::SeqCst),
        s.engine.waiting.load(Ordering::SeqCst),
        s.max_slots,
        s.requests.load(Ordering::SeqCst),
        s.tokens.load(Ordering::SeqCst),
        s.engine.steps.load(Ordering::SeqCst),
        s.engine.rows.load(Ordering::SeqCst),
        s.started.elapsed().as_secs(),
        entries,
        bytes,
        s.engine.budget.load(Ordering::SeqCst),
        hits,
        saved,
        taken,
        copied,
        evicted
    )
}

/// The prefix store as the engine thread last published it.
fn cache_json(c: &CacheState) -> Value {
    json!({"prefix_store": {"entries": c.entries, "mb": c.bytes >> 20, "bytes": c.bytes,
        "budget_mb": c.budget >> 20, "reuses": c.hits, "positions_saved": c.saved,
        "taken": c.taken, "copied": c.copied, "evicted": c.evicted}, "disk": disk_json(c.disk)})
}

async fn cache_get(State(s): State<Arc<App>>) -> Response {
    cache_ask(&s, None, false).await
}

/// Largest prefix-store budget a request may set (MB): a typing slip must not ask for more than a machine has.
const MAX_PREFIX_CACHE_MB: u64 = 1 << 16;

/// `POST /v1/cache {"prefix_cache_mb": n}` changes the memory the prefix store may hold; `{"flush": true}` drops what
/// it holds. Both are applied by the engine thread between two steps, so requests being served are not disturbed
/// (their caches are their own); the reply is the store after the change.
async fn cache_post(State(s): State<Arc<App>>, Json(b): Json<Value>) -> Response {
    let budget = match &b["prefix_cache_mb"] {
        Value::Null => None,
        v => match v.as_u64() {
            Some(mb) if mb <= MAX_PREFIX_CACHE_MB => Some((mb as usize) << 20),
            _ => {
                return bad(format!(
                    "prefix_cache_mb must be a whole number of megabytes from 0 to {MAX_PREFIX_CACHE_MB}"
                ))
            }
        },
    };
    let flush = match &b["flush"] {
        Value::Null => false,
        Value::Bool(f) => *f,
        _ => return bad("flush must be true or false"),
    };
    if budget.is_none() && !flush {
        return bad("give prefix_cache_mb, flush, or both");
    }
    cache_ask(&s, budget, flush).await
}

async fn cache_ask(s: &App, budget: Option<usize>, flush: bool) -> Response {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if s.jobs
        .send(EngineMsg::Cache {
            budget,
            flush,
            reply: tx,
        })
        .is_err()
    {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": {"message": "the engine is not running", "type": "server_error", "code": 503}})),
        )
            .into_response();
    }
    // The engine thread answers between two steps: at most one prompt chunk or one token away.
    match tokio::time::timeout(std::time::Duration::from_secs(30), rx).await {
        Ok(Ok(c)) => Json(cache_json(&c)).into_response(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error": {"message": "the engine did not answer", "type": "server_error", "code": 503}})),
        )
            .into_response(),
    }
}

fn bad(msg: impl Into<String>) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(
            json!({"error": {"message": msg.into(), "type": "invalid_request_error", "code": 400}}),
        ),
    )
        .into_response()
}

/// What one request asks for, read from the OpenAI-style body.
struct Plan {
    system: Option<String>,
    pairs: Vec<(String, String)>,
    user: String,
    max_tokens: usize,
    temperature: f32,
    top_p: f32,
    top_k: usize,
    min_p: f32,
    seed: u64,
    thinking: bool,
    budget: Option<usize>,
    logprobs: bool,
    stream: bool,
    /// Memorilla's memory tokens (Phase 20): vectors for the placeholder token's positions in the prompt, in order.
    memory: Option<std::sync::Arc<Vec<Vec<f32>>>>,
    placeholder: String,
    // nafs-aql (ShadowPrefill, Phase 30): `"shadow": true` (or `{"duty": 0.25}`) only reads the prompt into the cache,
    // at the lowest priority, for a request that may come later. A shadow may end with an assistant message: then
    // the conversation so far is read (the beginning of the next turn), with no new user turn.
    shadow: bool,
    /// Share of wall time a shadow may compute while it is the only work (1 = as fast as it can).
    duty: f32,
    /// The messages end with the assistant's turn (shadow only).
    open_end: bool,
    /// The format the answer is held to (Phase 49), and the conversation it belongs to (0: not named).
    format: Option<llguidance::api::TopLevelGrammar>,
    owner: u64,
}

/// `memory_embeds: {"vectors": [[f32; d_model]; K], "placeholder"?: "<|fim_pad|>"}`: K vectors for the K places
/// the placeholder token takes in the prompt (Memorilla puts them in the system prompt).
/// Memory vectors (shared, as the request is planned twice when the reasoning budget closes) and the placeholder.
type Memory = (Option<std::sync::Arc<Vec<Vec<f32>>>>, String);

fn memory_of(b: &Value) -> Result<Memory, String> {
    let m = &b["memory_embeds"];
    let placeholder = m["placeholder"]
        .as_str()
        .unwrap_or("<|fim_pad|>")
        .to_string();
    if m.is_null() {
        return Ok((None, placeholder));
    }
    let rows = m["vectors"]
        .as_array()
        .ok_or("memory_embeds.vectors must be an array of vectors")?;
    if rows.is_empty() || rows.len() > 256 {
        return Err("memory_embeds.vectors must hold 1 to 256 vectors".into());
    }
    let vecs = rows
        .iter()
        .map(|r| {
            r.as_array()
                .ok_or("each memory vector must be an array of numbers")?
                .iter()
                .map(|x| {
                    x.as_f64()
                        .map(|v| v as f32)
                        .ok_or("each memory vector must be an array of numbers")
                })
                .collect::<Result<Vec<f32>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((Some(std::sync::Arc::new(vecs)), placeholder))
}

/// The prompt positions that take memory vectors: every occurrence of the placeholder token, which must match the
/// number of vectors.
fn memory_inputs(
    prompt: &[u32],
    placeholder: Option<u32>,
    vecs: &[Vec<f32>],
) -> Result<Vec<(usize, Vec<f32>)>, String> {
    let id =
        placeholder.ok_or("the placeholder is not a single token of this model's vocabulary")?;
    let at: Vec<usize> = prompt
        .iter()
        .enumerate()
        .filter(|(_, t)| **t == id)
        .map(|(i, _)| i)
        .collect();
    if at.len() != vecs.len() {
        return Err(format!(
            "the prompt holds {} memory placeholders for {} memory vectors",
            at.len(),
            vecs.len()
        ));
    }
    Ok(at.into_iter().zip(vecs.iter().cloned()).collect())
}

fn plan(b: &Value) -> Result<Plan, String> {
    if b["n"].as_u64().unwrap_or(1) > 1 {
        return Err("n > 1 is not supported: the engine decodes one stream".into());
    }
    let format = format::of_request(b)?;
    let Some(msgs) = b["messages"].as_array() else {
        return Err("messages must be an array".into());
    };
    let text = |m: &Value| -> String {
        match &m["content"] {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join(""),
            _ => String::new(),
        }
    };
    let mut system: Vec<String> = vec![];
    let mut pairs: Vec<(String, String)> = vec![];
    let mut pending_user: Option<String> = None;
    for m in msgs {
        match m["role"].as_str().unwrap_or("user") {
            "system" => system.push(text(m)),
            "user" => {
                if let Some(u) = pending_user.replace(text(m)) {
                    // Two user messages in a row: the earlier one got no answer.
                    pairs.push((u, String::new()));
                }
            }
            "assistant" => {
                let u = pending_user.take().unwrap_or_default();
                pairs.push((u, text(m)));
            }
            _ => {}
        }
    }
    let shadow_v = &b["shadow"];
    let shadow = shadow_v.as_bool().unwrap_or(false) || shadow_v.is_object();
    let duty = shadow_v["duty"].as_f64().unwrap_or(1.0).clamp(0.05, 1.0) as f32;
    let open_end = shadow && pending_user.is_none() && !pairs.is_empty();
    let Some(user) = pending_user.or_else(|| open_end.then(String::new)) else {
        return Err("the last message must be from the user".into());
    };
    let kw = &b["chat_template_kwargs"];
    let (memory, placeholder) = memory_of(b)?;
    Ok(Plan {
        memory,
        placeholder,
        system: (!system.is_empty()).then(|| system.join("\n\n")),
        pairs,
        user,
        max_tokens: b["max_tokens"].as_u64().unwrap_or(256).clamp(1, 32_768) as usize,
        temperature: b["temperature"].as_f64().unwrap_or(0.8) as f32,
        top_p: b["top_p"].as_f64().unwrap_or(0.95) as f32,
        // llama-server's defaults, so the two engines sample alike unless a request says otherwise.
        top_k: b["top_k"].as_u64().unwrap_or(40) as usize,
        min_p: b["min_p"].as_f64().unwrap_or(0.05) as f32,
        seed: b["seed"].as_u64().unwrap_or(42),
        thinking: kw["enable_thinking"].as_bool().unwrap_or(true),
        budget: b["thinking_budget_tokens"]
            .as_u64()
            .or_else(|| b["reasoning_budget_tokens"].as_u64())
            .map(|v| v as usize),
        logprobs: b["logprobs"].as_bool().unwrap_or(false),
        stream: b["stream"].as_bool().unwrap_or(false) && !shadow,
        shadow,
        duty,
        open_end,
        format,
        owner: b["conversation"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map_or(0, owner_of),
    })
}

enum Msg {
    /// A piece of text: (text, is_reasoning, logprob).
    Delta(String, bool, f32),
    Done {
        finish: &'static str,
        usage: Value,
        timings: Value,
    },
    Err(String),
}

/// What one request produced, for its usage and timings block.
#[derive(Default)]
struct Run {
    in_think: bool,
    /// The model wrote the opening think tag itself (it is not part of `reasoning`).
    saw_open: bool,
    reasoning: String,
    content_tokens: u64,
    reasoning_tokens: u64,
    budget_hit: bool,
    prompt_n: u64,
    cache_n: u64,
    prompt_ms: f64,
    predicted_ms: f64,
    /// Decode seconds attributed to this request by the engine (its share of the shared steps).
    decode_ms: f64,
}

/// What the assistant has written when the reasoning budget is hit: the text that was generated, token for token, with
/// the think span closed. The model wrote `<think>` and then a reasoning that starts with its own newline; a second
/// newline here made the first reasoning token a different one, so the cache stopped matching at that position and every
/// reasoning token was prefilled again (measured: 108 tokens and 2.2 s at a budget of 200 on the 1.7B model, 5 and 0.2 s
/// after). A model that never wrote the opening tag gets it, with its newline.
fn continuation_prefix(saw_open: bool, reasoning: &str, closing: &str) -> String {
    if saw_open {
        format!("<think>{reasoning}{closing}")
    } else {
        format!("<think>\n{reasoning}{closing}")
    }
}

/// A request handed to the engine thread, and where its tokens go.
struct Job {
    prompt: Vec<u32>,
    cfg: SlotCfg,
    extras: Extras,
    out: tokio::sync::mpsc::UnboundedSender<Emission>,
    /// ShadowPrefill: the share of time a shadow may compute when it is the only work.
    duty: f32,
}

enum EngineMsg {
    Run(Box<Job>),
    Cancel(SlotId),
    /// Phase 34: read the prefix store's state, after changing its budget and/or dropping what it holds.
    Cache {
        budget: Option<usize>,
        flush: bool,
        reply: tokio::sync::oneshot::Sender<CacheState>,
    },
    /// Phase 49: delete one conversation's caches, or all, in memory and on disk; how many files went.
    Forget {
        owner: Option<u64>,
        reply: tokio::sync::oneshot::Sender<usize>,
    },
    /// Phase 49: the server is stopping; write the named conversations. Whether all were.
    Persist {
        reply: tokio::sync::oneshot::Sender<bool>,
    },
}

/// The prefix store, as `/v1/cache` reports it.
#[derive(Debug, Clone, Copy, Default)]
struct CacheState {
    entries: usize,
    bytes: usize,
    budget: usize,
    hits: u64,
    saved: u64,
    taken: u64,
    copied: u64,
    evicted: u64,
    disk: Option<smiley_core::store::DiskStats>,
}

fn cache_state(engine: &Engine) -> CacheState {
    let (entries, bytes, hits, saved) = engine.prefix_stats();
    let (taken, copied, evicted) = engine.handoff_stats();
    CacheState {
        entries,
        bytes,
        budget: engine.prefix_budget(),
        hits,
        saved,
        taken,
        copied,
        evicted,
        disk: engine.disk.as_ref().map(|d| d.stats()),
    }
}

/// Publish the prefix store's counters for `/metrics` and the timings block.
fn publish_cache(engine: &Engine, shared: &EngineShared) {
    let c = cache_state(engine);
    shared.budget.store(c.budget as u64, Ordering::SeqCst);
    *shared.prefix_full.lock().unwrap_or_else(|e| e.into_inner()) =
        (c.entries, c.bytes, c.hits, c.saved);
    *shared.handoff.lock().unwrap_or_else(|e| e.into_inner()) = (c.taken, c.copied, c.evicted);
    *shared.disk.lock().unwrap_or_else(|e| e.into_inner()) =
        engine.disk.as_ref().map(|d| d.stats());
}

/// The engine thread: it owns the model and serves every request, several at a time in one pass over the weights.
///
/// One thread rather than a lock each request takes in turn, because the batching only exists if the steps of
/// different requests meet in the same place. It sleeps when there is nothing to serve.
fn engine_thread(
    mut engine: Engine,
    rx: std::sync::mpsc::Receiver<EngineMsg>,
    shared: Arc<EngineShared>,
) {
    let mut routes: HashMap<SlotId, tokio::sync::mpsc::UnboundedSender<Emission>> = HashMap::new();
    // ShadowPrefill: the duty of each shadow slot.
    let mut duties: HashMap<SlotId, f32> = HashMap::new();
    let mut waiting: VecDeque<Job> = VecDeque::new();
    publish_cache(&engine, &shared);
    let shared_take = shared.clone();
    // Every message is taken between two steps of the engine, which is the safe point for all of them: no pass
    // over the weights is in progress, and each slot's cache is whole.
    let take = move |msg,
                     waiting: &mut VecDeque<Job>,
                     engine: &mut Engine,
                     routes: &mut HashMap<_, _>| match msg {
        EngineMsg::Run(j) => waiting.push_back(*j),
        EngineMsg::Cancel(id) => {
            engine.cancel(id);
            routes.remove(&id);
        }
        EngineMsg::Cache {
            budget,
            flush,
            reply,
        } => {
            if flush {
                engine.flush_prefixes();
            }
            if let Some(b) = budget {
                engine.set_prefix_budget(b);
            }
            publish_cache(engine, &shared_take);
            let _ = reply.send(cache_state(engine));
        }
        EngineMsg::Forget { owner, reply } => {
            let n = engine.forget(owner);
            publish_cache(engine, &shared_take);
            let _ = reply.send(n);
        }
        EngineMsg::Persist { reply } => {
            let _ = reply.send(engine.persist(PERSIST_GRACE));
        }
    };
    loop {
        loop {
            match rx.try_recv() {
                Ok(m) => take(m, &mut waiting, &mut engine, &mut routes),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        while engine.has_room() {
            let Some(j) = waiting.pop_front() else { break };
            // A caller that has gone is not worth a prefill.
            if j.out.is_closed() {
                continue;
            }
            let (shadow, duty) = (j.cfg.shadow, j.duty);
            match engine.admit_with(j.prompt, j.cfg, j.extras) {
                Ok(id) => {
                    routes.insert(id, j.out);
                    if shadow {
                        duties.insert(id, duty);
                    }
                }
                Err((_, why)) => {
                    let _ = j.out.send(Emission::end(0, Finish::Error(why), None));
                }
            }
        }
        shared.active.store(engine.active(), Ordering::SeqCst);
        shared.waiting.store(waiting.len(), Ordering::SeqCst);
        if engine.active() == 0 {
            // Nothing to serve: block until something arrives rather than spin on four cores.
            match rx.recv() {
                Ok(m) => take(m, &mut waiting, &mut engine, &mut routes),
                Err(_) => return,
            }
            continue;
        }
        // A caller that has gone while its prompt is still being read (no token has been sent to notice it by):
        // stop reading. Cancelling keeps what was read, as for any cancelled request.
        let gone: Vec<SlotId> = routes
            .iter()
            .filter(|(_, tx)| tx.is_closed())
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            engine.cancel(id);
            routes.remove(&id);
            duties.remove(&id);
        }
        duties.retain(|id, _| routes.contains_key(id));
        let only_shadows = engine.real_active() == 0 && engine.shadow_active() > 0;
        let duty = duties.values().copied().fold(1.0f32, f32::min);
        let t_step = Instant::now();
        for em in engine.step() {
            let done = em.finish.is_some();
            let slot = em.slot;
            if let Some(tx) = routes.get(&slot) {
                if tx.send(em).is_err() && !done {
                    // The caller has gone: stop generating for it.
                    engine.cancel(slot);
                    routes.remove(&slot);
                    continue;
                }
            }
            if done {
                routes.remove(&slot);
            }
        }
        // A shadow alone keeps to its duty: it rests in proportion to the time it computed, and a request that
        // arrives meanwhile wakes the engine at once.
        if only_shadows && duty < 1.0 {
            let rest = t_step.elapsed().mul_f32((1.0 - duty) / duty);
            if let Ok(m) = rx.recv_timeout(rest) {
                take(m, &mut waiting, &mut engine, &mut routes);
            }
        }
        shared.steps.store(engine.decode_steps, Ordering::SeqCst);
        shared.rows.store(engine.decode_rows, Ordering::SeqCst);
        publish_cache(&engine, &shared);
        *shared.phases.lock().unwrap_or_else(|e| e.into_inner()) = engine.phases_ms();
        *shared.shadow.lock().unwrap_or_else(|e| e.into_inner()) = (
            engine.shadow_done,
            engine.shadow_taken,
            engine.shadow_positions,
        );
        *shared.spec.lock().unwrap_or_else(|e| e.into_inner()) = (
            engine.spec_rounds,
            engine.spec_drafted,
            engine.spec_accepted,
        );
        let (plain, drafted) = engine.gate.costs();
        *shared.gate.lock().unwrap_or_else(|e| e.into_inner()) = GateState {
            on: engine.speculate,
            drafting: engine.speculate && engine.gate.allow(),
            closed: engine.gate.closed,
            opened: engine.gate.opened,
            plain_ms: plain.map(|s| s * 1e3),
            drafted_ms: drafted.map(|s| s * 1e3),
            forced: engine.forced_tokens,
        };
    }
}

/// Counters the engine thread publishes for `/metrics` and the timings block.
#[derive(Default)]
struct EngineShared {
    active: AtomicUsize,
    waiting: AtomicUsize,
    steps: AtomicU64,
    rows: AtomicU64,
    prefix_full: Mutex<(usize, usize, u64, u64)>,
    /// Phase 34: reuses that took a kept cache, reuses that copied from one, caches evicted; and the store's budget.
    handoff: Mutex<(u64, u64, u64)>,
    budget: AtomicU64,
    phases: Mutex<[f64; 6]>,
    /// ShadowPrefill: shadows read to the end, shadows a real request took over, positions shadows read.
    shadow: Mutex<(u64, u64, u64)>,
    /// Phase 44: verification passes that carried a draft, drafted tokens verified, drafted tokens accepted.
    spec: Mutex<(u64, u64, u64)>,
    /// Phase 49: the speculation gate, and the disk store when there is one.
    gate: Mutex<GateState>,
    disk: Mutex<Option<smiley_core::store::DiskStats>>,
    /// Phase 47: set when the engine thread has ended (it never does in normal service).
    dead: AtomicBool,
}

#[derive(Debug, Clone, Copy, Default)]
struct GateState {
    /// Speculation is switched on, and the gate lets it draft now.
    on: bool,
    drafting: bool,
    closed: u64,
    opened: u64,
    /// Milliseconds per token of plain steps and of drafted ones, as measured while serving.
    plain_ms: Option<f64>,
    drafted_ms: Option<f64>,
    /// Tokens a format forced, read together with others.
    forced: u64,
}

impl GateState {
    fn json(&self) -> Value {
        json!({"on": self.on, "drafting": self.drafting, "closed": self.closed, "opened": self.opened,
            "plain_ms": self.plain_ms, "drafted_ms": self.drafted_ms, "forced_tokens": self.forced})
    }
}

impl EngineShared {
    fn phases(&self) -> [f64; 6] {
        *self.phases.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Serve one request: build its prompt, hand it to the engine, and turn the tokens it sends back into the
/// deltas the caller is streamed. The reasoning budget is enforced here, by replanning the turn with what the
/// model has written so far — the engine's prefix store then restores that reasoning instead of recomputing it.
async fn generate(app: &App, p: &Plan, tx: tokio::sync::mpsc::UnboundedSender<Msg>) {
    let t0 = Instant::now();
    let mut run = Run::default();
    let mut budget_left = p.max_tokens;
    let mut prefix: Option<String> = None;
    let mut finish = "stop";
    // At most two passes: the turn as asked, then the same turn continued with the reasoning closed.
    for pass in 0..2 {
        let thinking = p.thinking && pass == 0;
        let prompt_text = if p.open_end {
            // The conversation so far, as the next turn's prompt will begin.
            let mut t = app.template.system_block(
                p.system.as_deref().or(app.default_system),
                &smiley_core::template::today_llama3(),
            );
            for (u, a) in &p.pairs {
                t.push_str(&app.template.user_turn(u));
                t.push_str(&app.template.assistant_turn(a));
            }
            t
        } else {
            smiley_core::serve::chat_prompt(
                app.template,
                p.system.as_deref().or(app.default_system),
                &p.pairs,
                &p.user,
                thinking || prefix.is_some(),
                prefix.as_deref(),
            )
        };
        let prompt = app.model.tk.encode(&prompt_text);
        let inputs = match &p.memory {
            Some(v) => match memory_inputs(&prompt, app.model.tk.id_of(&p.placeholder), v) {
                Ok(i) => i,
                Err(e) => {
                    let _ = tx.send(Msg::Err(e));
                    return;
                }
            },
            None => Vec::new(),
        };
        if prompt.len() + 1 >= app.max_ctx {
            let _ = tx.send(Msg::Err(format!(
                "the prompt is {} tokens; this model is served with {} positions",
                prompt.len(),
                app.max_ctx
            )));
            return;
        }
        let (etx, mut erx) = tokio::sync::mpsc::unbounded_channel::<Emission>();
        let cfg = SlotCfg {
            temperature: p.temperature,
            top_p: p.top_p,
            top_k: p.top_k,
            min_p: p.min_p,
            seed: p.seed,
            max_tokens: budget_left.max(1),
            stop: app.stop.clone(),
            logprobs: p.logprobs,
            shadow: p.shadow,
            owner: p.owner,
            labels: vec![],
        };
        // The format is for the answer: with reasoning on it begins after the closing tag.
        let constraint = match p.format.as_ref().filter(|_| !p.shadow) {
            Some(g) => match app.formats.compile(g) {
                Ok(c) => Some(c),
                Err(e) => {
                    let _ = tx.send(Msg::Err(e));
                    return;
                }
            },
            None => None,
        };
        let extras = Extras {
            inputs,
            constraint,
            after: app.think_close.filter(|_| thinking),
        };
        if app
            .jobs
            .send(EngineMsg::Run(Box::new(Job {
                prompt,
                cfg,
                extras,
                out: etx,
                duty: p.duty,
            })))
            .is_err()
        {
            let _ = tx.send(Msg::Err("the engine is not running".into()));
            return;
        }
        let mut replan = false;
        let mut slot = 0;
        loop {
            // Phase 47: a caller that goes away while its prompt is still waiting or being read (no token has been
            // sent to notice it by) is noticed here; leaving the loop drops `erx`, which the engine thread sees as
            // a closed route and cancels. Before, the whole prompt was read for nobody. A shadow is left as it was:
            // the gateway drops its shadow request when a real one starts, and the real one takes the slot over.
            let em = tokio::select! {
                em = erx.recv() => em,
                _ = tx.closed(), if !p.shadow => None,
            };
            let Some(em) = em else { break };
            slot = em.slot;
            if let Some(c) = &em.cost {
                run.prompt_n += c.prefilled as u64;
                run.cache_n += (c.prompt_tokens - c.prefilled) as u64;
                run.prompt_ms += c.prefill_s * 1e3;
                run.decode_ms += c.decode_s * 1e3;
            }
            if let Some(f) = &em.finish {
                match f {
                    Finish::Error(e) => {
                        let _ = tx.send(Msg::Err(e.clone()));
                        return;
                    }
                    Finish::Stop => finish = "stop",
                    Finish::Length | Finish::Context => finish = "length",
                }
                if em.text.is_empty() {
                    break;
                }
            }
            // The think tags mark the span; they are not part of either text.
            if Some(em.token) == app.think_open && pass == 0 {
                run.in_think = true;
                run.saw_open = true;
                continue;
            }
            if Some(em.token) == app.think_close {
                run.in_think = false;
                continue;
            }
            if run.in_think {
                run.reasoning_tokens += 1;
                run.reasoning.push_str(&em.text);
                budget_left = budget_left.saturating_sub(1);
                if tx.send(Msg::Delta(em.text, true, em.logprob)).is_err() {
                    break;
                }
                if p.budget.is_some_and(|b| run.reasoning_tokens as usize >= b) {
                    run.budget_hit = true;
                    replan = true;
                    break;
                }
            } else {
                run.content_tokens += 1;
                budget_left = budget_left.saturating_sub(1);
                if tx.send(Msg::Delta(em.text, false, em.logprob)).is_err() {
                    break;
                }
            }
            if em.finish.is_some() {
                break;
            }
        }
        if !replan {
            break;
        }
        // Close the reasoning and continue the same turn. The cache of the pass just cancelled holds every
        // reasoning token, and the engine's prefix store hands it to the continuation.
        let _ = app.jobs.send(EngineMsg::Cancel(slot));
        let closing = "\n</think>\n\n";
        let _ = tx.send(Msg::Delta(closing.to_string(), true, 0.0));
        prefix = Some(continuation_prefix(run.saw_open, &run.reasoning, closing));
        run.in_think = false;
        if budget_left == 0 {
            finish = "length";
            break;
        }
    }
    let predicted_n = run.content_tokens + run.reasoning_tokens;
    app.tokens.fetch_add(predicted_n, Ordering::SeqCst);
    let (entries, bytes, hits, saved) = *app
        .engine
        .prefix_full
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (steps, rows) = (
        app.engine.steps.load(Ordering::SeqCst),
        app.engine.rows.load(Ordering::SeqCst),
    );
    // The decode time attributed to this request (its share of the steps it was in), not the wall clock: with
    // other users in the same pass the wall clock includes their tokens too.
    if run.predicted_ms == 0.0 {
        run.predicted_ms = run.decode_ms;
    }
    let wall_ms = t0.elapsed().as_secs_f64() * 1e3;
    let shadow = *app.engine.shadow.lock().unwrap_or_else(|e| e.into_inner());
    let gate = *app.engine.gate.lock().unwrap_or_else(|e| e.into_inner());
    let spec = *app.engine.spec.lock().unwrap_or_else(|e| e.into_inner());
    let (taken, copied, evicted) = *app.engine.handoff.lock().unwrap_or_else(|e| e.into_inner());
    let _ = tx.send(Msg::Done {
        finish,
        usage: json!({"prompt_tokens": run.prompt_n + run.cache_n, "completion_tokens": predicted_n, "total_tokens": run.prompt_n + run.cache_n + predicted_n}),
        timings: json!({"prompt_n": run.prompt_n, "cache_n": run.cache_n, "prompt_ms": run.prompt_ms, "predicted_n": predicted_n, "predicted_ms": run.predicted_ms,
            "predicted_per_second": if run.predicted_ms > 0.0 { predicted_n as f64 / run.predicted_ms * 1e3 } else { 0.0 },
            "smiley": {"simd": app.simd, "weights": app.weights, "budget_forced": run.budget_hit, "wall_ms": wall_ms,
                "phases_ms": {"names": ["matmul", "head", "attention", "other", "sampling", "drafting"], "decode": app.engine.phases(), "prefill": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]},
                "concurrency": {"slots": app.max_slots, "active": app.engine.active.load(Ordering::SeqCst), "waiting": app.engine.waiting.load(Ordering::SeqCst),
                    "decode_steps": steps, "decode_rows": rows,
                    "rows_per_step": if steps > 0 { rows as f64 / steps as f64 } else { 0.0 }},
                "prefix_store": {"entries": entries, "mb": bytes >> 20, "restores": hits, "positions_saved": saved,
                    "taken": taken, "copied": copied, "evicted": evicted},
                "shadow": {"done": shadow.0, "taken_over": shadow.1, "positions": shadow.2},
                "speculation": {"rounds": spec.0, "drafted": spec.1, "accepted": spec.2, "gate": gate.json()}}}),
    });
}

/// Reserve one slot of `cap` on a counter: false when it is full. A compare-exchange loop rather than
/// `fetch_update`, which newer toolchains deprecate (renamed `try_update`) and older ones lack.
fn try_reserve(counter: &AtomicUsize, cap: usize) -> bool {
    let mut n = counter.load(Ordering::SeqCst);
    while n < cap {
        match counter.compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return true,
            Err(now) => n = now,
        }
    }
    false
}

/// Counts a request as processing (the `requests_processing` metric) until dropped.
struct BusyGuard(Arc<App>);
impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

async fn chat(State(app): State<Arc<App>>, Json(body): Json<Value>) -> Response {
    let p = match plan(&body) {
        Ok(p) => p,
        Err(e) => return bad(e),
    };
    // A format that cannot be compiled is the caller's mistake, said before anything is read.
    if let Some(Err(e)) = p.format.as_ref().map(|g| app.formats.compile(g)) {
        return bad(e);
    }
    // One session decodes one request at a time; the others wait. A bounded wait queue keeps a burst of (possibly
    // abandoned) long prompts from piling up blocking threads and CPU-hours of prefill.
    if !try_reserve(&app.busy, app.max_busy) {
        return overloaded();
    }
    let busy = BusyGuard(app.clone());
    app.requests.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Msg>();
    let app2 = app.clone();
    let p = Arc::new(p);
    let p2 = p.clone();
    tokio::spawn(async move {
        let _busy = busy; // released when the generation ends, also if it panics
        generate(&app2, &p2, tx).await;
    });
    let id = format!("chatcmpl-{}", app.requests.load(Ordering::SeqCst));
    let model = app.alias.clone();
    if p.stream {
        let logprobs = p.logprobs;
        let stream = async_stream(rx, id, model, logprobs);
        return Sse::new(stream).into_response();
    }
    // Not streamed: collect everything.
    let mut rx = rx;
    let (mut content, mut reasoning, mut lps) = (String::new(), String::new(), vec![]);
    while let Some(m) = rx.recv().await {
        match m {
            Msg::Delta(t, r, lp) => {
                if r {
                    reasoning.push_str(&t)
                } else {
                    content.push_str(&t);
                    lps.push(json!({"token": t, "logprob": lp}));
                }
            }
            Msg::Done {
                finish,
                usage,
                timings,
            } => {
                let mut choice = json!({"index": 0, "message": {"role": "assistant", "content": content, "reasoning_content": reasoning}, "finish_reason": finish});
                if p.logprobs {
                    choice["logprobs"] = json!({"content": lps});
                }
                return Json(json!({"id": id, "object": "chat.completion", "model": model, "choices": [choice], "usage": usage, "timings": timings})).into_response();
            }
            Msg::Err(e) => {
                return server_error(e);
            }
        }
    }
    server_error("the generation ended without a result".into())
}

fn async_stream(
    rx: tokio::sync::mpsc::UnboundedReceiver<Msg>,
    id: String,
    model: String,
    logprobs: bool,
) -> impl futures::Stream<Item = Result<Event, std::convert::Infallible>> {
    use tokio_stream::StreamExt;
    tokio_stream::wrappers::UnboundedReceiverStream::new(rx).map(move |m| {
        let v = match m {
            Msg::Delta(t, r, lp) => {
                let mut choice = json!({"index": 0, "delta": if r { json!({"reasoning_content": t}) } else { json!({"content": t}) }, "finish_reason": Value::Null});
                if logprobs && !r {
                    choice["logprobs"] = json!({"content": [{"token": t, "logprob": lp}]});
                }
                json!({"id": id, "object": "chat.completion.chunk", "model": model, "choices": [choice]})
            }
            Msg::Done {
                finish,
                usage,
                timings,
            } => {
                json!({"id": id, "object": "chat.completion.chunk", "model": model, "choices": [{"index": 0, "delta": {}, "finish_reason": finish}], "usage": usage, "timings": timings})
            }
            Msg::Err(e) => {
                json!({"error": {"message": e}})
            }
        };
        Ok(Event::default().data(v.to_string()))
    })
    // `[DONE]` after the last chunk, as llama-server and vLLM send it.
    .chain(tokio_stream::once(Ok(Event::default().data("[DONE]"))))
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_waiting_room_is_on_top_of_the_slots() {
        // The default server keeps its old total of 8.
        assert_eq!(admission_cap(4, 4), 8);
        // A server with many slots can fill all of them, and still lets some wait.
        assert_eq!(admission_cap(16, 4), 20);
        assert_eq!(admission_cap(0, 0), 1);
        let n = AtomicUsize::new(0);
        assert!((0..20).all(|_| try_reserve(&n, admission_cap(16, 4))));
        assert!(!try_reserve(&n, admission_cap(16, 4)));
    }

    /// Phase 47: the wait for the engine ends when the caller goes away, without a token having been sent.
    #[tokio::test]
    async fn a_caller_that_leaves_ends_the_wait_for_the_engine() {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Msg>();
        let (etx, mut erx) = tokio::sync::mpsc::unbounded_channel::<Emission>();
        let wait = tokio::spawn(async move {
            tokio::select! {
                em = erx.recv() => em.is_some(),
                _ = tx.closed() => false,
            }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!wait.is_finished(), "the engine has sent nothing yet");
        drop(rx); // the HTTP response (stream or collected) is dropped when the client disconnects
        let got = tokio::time::timeout(std::time::Duration::from_secs(5), wait)
            .await
            .expect("the wait ends")
            .unwrap();
        assert!(!got);
        // The engine thread sees the route closed and cancels the slot.
        assert!(etx.is_closed());
    }

    #[test]
    fn memory_vectors_go_to_the_placeholders_in_order() {
        use crate::{memory_inputs, plan};
        let b = serde_json::json!({"messages": [{"role": "user", "content": "q"}],
            "memory_embeds": {"vectors": [[1.0, 2.0], [3.0, 4.0]]}});
        let p = plan(&b).unwrap();
        let v = p.memory.unwrap();
        assert_eq!(p.placeholder, "<|fim_pad|>");
        let inputs = memory_inputs(&[5, 9, 7, 9, 2], Some(9), &v).unwrap();
        assert_eq!(inputs, vec![(1, vec![1.0, 2.0]), (3, vec![3.0, 4.0])]);
        assert!(memory_inputs(&[5, 9, 2], Some(9), &v)
            .unwrap_err()
            .contains("1 memory placeholders for 2"));
        assert!(memory_inputs(&[5, 9, 2], None, &v).is_err());
        let bad = serde_json::json!({"messages": [{"role": "user", "content": "q"}], "memory_embeds": {"vectors": [["x"]]}});
        assert!(plan(&bad).is_err());
    }

    use super::continuation_prefix;
    use super::{admission_cap, try_reserve, Emission, Msg};
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn the_continuation_repeats_what_was_generated_without_an_extra_newline() {
        let closing = "\n</think>\n\n";
        // The model wrote <think>, then "\nOkay, ...": the prefix is those two pieces, not <think>\n + "\nOkay".
        assert_eq!(
            continuation_prefix(true, "\nOkay, let me think", closing),
            "<think>\nOkay, let me think\n</think>\n\n"
        );
        assert!(!continuation_prefix(true, "\nOkay", closing).contains("<think>\n\n"));
        // A model that never wrote the opening tag gets one.
        assert_eq!(
            continuation_prefix(false, "Okay", closing),
            "<think>\nOkay\n</think>\n\n"
        );
    }
}
