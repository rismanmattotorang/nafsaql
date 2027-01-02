//! Phase 46: models from Hugging Face. Settings lists the models Nafs-Aql suggests for the quick model (System 1) and
//! the reasoning model (System 2), searches Hugging Face for others, downloads one (resumable, one at a time, checked
//! against the SHA-256 Hugging Face publishes) and records which downloaded file each role should use.
//!
//! What can run here is decided in two steps, and the answer says which step it is:
//!
//! * before a download, from the repository's declared architecture and the quantisation in the file name
//!   (`expected`): "yes", "no" with the reason, or "check" for mixed formats such as `UD-Q4_K_XL`;
//! * after a download, by reading the GGUF header: the architecture and every tensor's weight format (`verified`).
//!
//! Smiley Core reads the architectures `llama`, `qwen2` and `qwen3` in F32, F16, Q5_0, Q8_0, Q4_K and Q6_K
//! (`smiley-core/src/model.rs`, `gguf.rs`); Peregrine lists its architectures and formats in its README
//! ("Supported models & hardware"). Both run on a CPU, so the list is limited to models a CPU can carry.
//!
//! Hugging Face is reached through the system's `curl` (the gateway has no TLS stack of its own, by design: it speaks
//! plain HTTP to 127.0.0.1). The only host contacted is huggingface.co (and the CDN it redirects to). `HF_TOKEN`
//! in the environment is used for gated repositories and is never returned by any route or written to a log.

use axum::extract::{Path, Query};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use nafs_types::NafsError;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::api::{ApiError, ApiResult, AppState};

const CATALOG: &str = include_str!("../../../../config/models.catalog.json");
/// The largest file offered: a CPU with this much memory is already past what the engines are tuned for.
const MAX_BYTES: u64 = 20_000_000_000;
/// Models above this many parameters are not listed from a search (a CPU-only machine cannot carry them usefully).
const MAX_PARAMS_B: f64 = 14.0;

const ROLES: [&str; 3] = ["system1", "system2", "embedding"];

const SMILEY_ARCHS: &[&str] = &["llama", "qwen2", "qwen3"];
const PEREGRINE_ARCHS: &[&str] = &[
    "llama", "qwen2", "qwen3", "qwen35", "gemma3", "phi3", "qwen3moe", "gpt-oss",
];
/// GGML tensor type ids each engine reads.
const SMILEY_TYPES: &[u32] = &[0, 1, 6, 8, 12, 14];
const PEREGRINE_TYPES: &[u32] = &[0, 1, 2, 3, 6, 7, 8, 10, 11, 12, 13, 14, 20, 23, 30, 39];
const ENGINES: [(&str, &str); 2] = [("smiley", "Smiley Core"), ("peregrine", "Peregrine")];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/models/catalog", get(catalog))
        .route("/v1/models/search", get(search))
        .route("/v1/models/repo", get(repo_files))
        .route("/v1/models/installed", get(installed))
        .route("/v1/models/updates", get(updates))
        .route("/v1/models/download", post(start_download))
        .route("/v1/models/downloads", get(downloads))
        .route("/v1/models/downloads/{id}", delete(cancel_download))
        .route("/v1/models/selection", put(set_selection))
        .route("/v1/models/files/{file}", delete(remove_file))
}

// ---------------------------------------------------------------------------------------------- names and rules

pub fn models_dir() -> PathBuf {
    std::env::var_os("NAFS_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("models"))
}

/// `owner/name`: letters, digits, `.`, `_`, `-`.
pub fn safe_repo(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 96
            && !p.starts_with('.')
            && !p.contains("..")
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    match s.split_once('/') {
        Some((a, b)) => ok(a) && ok(b),
        None => false,
    }
}

/// A top-level `.gguf` file name: no path separators, no `..`, not a shard or a vision projector.
pub fn safe_file(s: &str) -> bool {
    s.len() <= 200
        && s.to_ascii_lowercase().ends_with(".gguf")
        && !s.starts_with('.')
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn is_shard_or_projector(s: &str) -> bool {
    let l = s.to_ascii_lowercase();
    l.contains("mmproj") || l.contains("-of-0") || l.contains("imatrix")
}

/// The quantisation named by a file name (`Q4_K_M`, `UD-Q4_K_XL`, `Q8_0`, `F16`, ...), or `?`.
pub fn quant_of(file: &str) -> String {
    let up = file.to_ascii_uppercase();
    let up = up.strip_suffix(".GGUF").unwrap_or(&up);
    let last = up.rsplit(['-', '.']).next().unwrap_or("");
    let known = last.starts_with("Q")
        || last.starts_with("IQ")
        || matches!(last, "F16" | "F32" | "BF16" | "MXFP4");
    if !known || last.is_empty() {
        return "?".into();
    }
    if up.contains("-UD-") || up.starts_with("UD-") {
        format!("UD-{last}")
    } else {
        last.to_string()
    }
}

/// GGML tensor types a quantisation name promises. `None`: mixed or unknown, to be checked after the download.
fn expected_types(quant: &str) -> Option<Vec<u32>> {
    Some(match quant {
        "F32" => vec![0],
        "F16" => vec![1],
        "BF16" => vec![30],
        "Q4_0" => vec![2],
        "Q4_1" => vec![3],
        "Q5_0" => vec![6],
        "Q5_1" => vec![7],
        "Q8_0" => vec![8],
        "Q2_K" => vec![10],
        "Q3_K_S" | "Q3_K_M" | "Q3_K_L" => vec![11],
        "Q4_K_M" | "Q4_K_S" => vec![12, 14],
        "Q5_K_M" | "Q5_K_S" => vec![13, 14],
        "Q6_K" => vec![14],
        "IQ4_NL" => vec![20],
        "IQ4_XS" => vec![23],
        "MXFP4" => vec![39],
        _ => return None,
    })
}

pub fn type_name(id: u32) -> String {
    match id {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        6 => "Q5_0",
        7 => "Q5_1",
        8 => "Q8_0",
        9 => "Q8_1",
        10 => "Q2_K",
        11 => "Q3_K",
        12 => "Q4_K",
        13 => "Q5_K",
        14 => "Q6_K",
        15 => "Q8_K",
        16 => "IQ2_XXS",
        17 => "IQ2_XS",
        18 => "IQ3_XXS",
        19 => "IQ1_S",
        20 => "IQ4_NL",
        21 => "IQ3_S",
        22 => "IQ2_S",
        23 => "IQ4_XS",
        29 => "IQ1_M",
        30 => "BF16",
        34 => "TQ1_0",
        35 => "TQ2_0",
        39 => "MXFP4",
        n => return format!("type {n}"),
    }
    .to_string()
}

fn engine_archs(engine: &str) -> &'static [&'static str] {
    if engine == "smiley" {
        SMILEY_ARCHS
    } else {
        PEREGRINE_ARCHS
    }
}
fn engine_types(engine: &str) -> &'static [u32] {
    if engine == "smiley" {
        SMILEY_TYPES
    } else {
        PEREGRINE_TYPES
    }
}
fn engine_label(engine: &str) -> &'static str {
    ENGINES.iter().find(|e| e.0 == engine).map_or("", |e| e.1)
}

/// One engine's verdict on a file's architecture and weight formats.
fn verdict(engine: &str, arch: &str, types: Option<&[u32]>, step: &str) -> Value {
    let label = engine_label(engine);
    if !arch.is_empty() && !engine_archs(engine).contains(&arch) {
        return json!({"status": "no", "step": step, "reason": format!("{label} does not run the {arch} architecture")});
    }
    match types {
        None => {
            json!({"status": "check", "step": step, "reason": "mixed weight formats: they are read after the download"})
        }
        Some(ts) => {
            let bad: Vec<String> = ts
                .iter()
                .filter(|t| !engine_types(engine).contains(t))
                .map(|t| type_name(*t))
                .collect();
            if bad.is_empty() {
                json!({"status": "yes", "step": step})
            } else {
                json!({"status": "no", "step": step, "reason": format!("{label} cannot read {} weights", bad.join(", "))})
            }
        }
    }
}

/// Both engines' expected verdicts for a repository's file, from its architecture and its name.
fn expected(arch: &str, file: &str) -> Value {
    let q = quant_of(file);
    let t = expected_types(&q);
    let mut o = serde_json::Map::new();
    for (e, _) in ENGINES {
        o.insert(e.into(), verdict(e, arch, t.as_deref(), "expected"));
    }
    Value::Object(o)
}

/// Both engines' verdicts on an architecture alone (a search result has no file yet).
fn arch_verdicts(arch: &str) -> Value {
    let mut o = serde_json::Map::new();
    for (e, _) in ENGINES {
        let v = if engine_archs(e).contains(&arch) {
            json!({"status": "yes", "step": "architecture"})
        } else {
            json!({"status": "no", "step": "architecture", "reason": format!("{} does not run the {arch} architecture", engine_label(e))})
        };
        o.insert(e.into(), v);
    }
    Value::Object(o)
}

// ---------------------------------------------------------------------------------------------- GGUF header

#[derive(Debug, Clone, Default)]
pub struct Inspect {
    pub arch: String,
    pub name: String,
    pub context: u64,
    pub layers: u64,
    pub embd: u64,
    pub tensors: u64,
    pub params: f64,
    pub has_template: bool,
    /// (GGML type id, tensors, elements)
    pub types: Vec<(u32, u64, u64)>,
}

fn rd<const N: usize>(f: &mut impl Read) -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    f.read_exact(&mut b)?;
    Ok(b)
}
fn r32(f: &mut impl Read) -> std::io::Result<u32> {
    Ok(u32::from_le_bytes(rd(f)?))
}
fn r64(f: &mut impl Read) -> std::io::Result<u64> {
    Ok(u64::from_le_bytes(rd(f)?))
}
fn bad(m: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, m.to_string())
}

fn skip_value<F: Read + Seek>(f: &mut BufReader<F>, ty: u32, depth: u8) -> std::io::Result<()> {
    let fixed = |t: u32| -> Option<i64> {
        match t {
            0 | 1 | 7 => Some(1),
            2 | 3 => Some(2),
            4..=6 => Some(4),
            10..=12 => Some(8),
            _ => None,
        }
    };
    if let Some(n) = fixed(ty) {
        return f.seek_relative(n);
    }
    match ty {
        8 => {
            let n = r64(f)?;
            if n > 1 << 28 {
                return Err(bad("string too long"));
            }
            f.seek_relative(n as i64)
        }
        9 if depth < 2 => {
            let et = r32(f)?;
            let n = r64(f)?;
            if n > 1 << 26 {
                return Err(bad("array too long"));
            }
            if let Some(sz) = fixed(et) {
                return f.seek_relative(sz * n as i64);
            }
            for _ in 0..n {
                skip_value(f, et, depth + 1)?;
            }
            Ok(())
        }
        _ => Err(bad("unknown metadata type")),
    }
}

fn read_str<F: Read + Seek>(f: &mut BufReader<F>, cap: u64) -> std::io::Result<String> {
    let n = r64(f)?;
    if n > cap {
        return Err(bad("string too long"));
    }
    let mut b = vec![0u8; n as usize];
    f.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Reads the header of a GGUF file: its architecture, shape and the weight format of every tensor. Nothing is
/// executed and the weights are not read.
pub fn inspect_reader<F: Read + Seek>(src: F) -> std::io::Result<Inspect> {
    let mut f = BufReader::with_capacity(1 << 16, src);
    if &rd::<4>(&mut f)? != b"GGUF" {
        return Err(bad("not a GGUF file"));
    }
    let version = r32(&mut f)?;
    if !(2..=3).contains(&version) {
        return Err(bad("unsupported GGUF version"));
    }
    let n_tensors = r64(&mut f)?;
    let n_kv = r64(&mut f)?;
    if n_tensors > 200_000 || n_kv > 200_000 {
        return Err(bad("implausible header"));
    }
    let mut out = Inspect::default();
    let mut ints: HashMap<String, u64> = HashMap::new();
    for _ in 0..n_kv {
        let key = read_str(&mut f, 1 << 12)?;
        let ty = r32(&mut f)?;
        match (key.as_str(), ty) {
            ("general.architecture", 8) => out.arch = read_str(&mut f, 1 << 12)?,
            ("general.name", 8) => out.name = read_str(&mut f, 1 << 12)?,
            ("tokenizer.chat_template", 8) => {
                out.has_template = true;
                skip_value(&mut f, 8, 0)?;
            }
            (k, 4) | (k, 10)
                if k.ends_with(".context_length")
                    || k.ends_with(".block_count")
                    || k.ends_with(".embedding_length") =>
            {
                let v = if ty == 4 {
                    r32(&mut f)? as u64
                } else {
                    r64(&mut f)?
                };
                ints.insert(k.to_string(), v);
            }
            _ => skip_value(&mut f, ty, 0)?,
        }
    }
    let by = |suffix: &str| {
        ints.iter()
            .find(|(k, _)| k.ends_with(suffix))
            .map_or(0, |(_, v)| *v)
    };
    out.context = by(".context_length");
    out.layers = by(".block_count");
    out.embd = by(".embedding_length");
    let mut types: HashMap<u32, (u64, u64)> = HashMap::new();
    for _ in 0..n_tensors {
        let nlen = r64(&mut f)?;
        if nlen > 1 << 12 {
            return Err(bad("tensor name too long"));
        }
        f.seek_relative(nlen as i64)?;
        let nd = r32(&mut f)?;
        if nd > 8 {
            return Err(bad("too many dimensions"));
        }
        let mut el: u64 = 1;
        for _ in 0..nd {
            el = el.saturating_mul(r64(&mut f)?);
        }
        let t = r32(&mut f)?;
        let _offset = r64(&mut f)?;
        let e = types.entry(t).or_default();
        e.0 += 1;
        e.1 = e.1.saturating_add(el);
    }
    out.tensors = n_tensors;
    let mut v: Vec<(u32, u64, u64)> = types.into_iter().map(|(t, (c, e))| (t, c, e)).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.2));
    out.params = v.iter().map(|x| x.2 as f64).sum::<f64>() / 1e9;
    out.types = v;
    Ok(out)
}

pub fn inspect_file(path: &std::path::Path) -> std::io::Result<Inspect> {
    inspect_reader(std::fs::File::open(path)?)
}

fn verified(i: &Inspect) -> Value {
    let types: Vec<u32> = i.types.iter().map(|t| t.0).collect();
    let mut o = serde_json::Map::new();
    for (e, _) in ENGINES {
        o.insert(e.into(), verdict(e, &i.arch, Some(&types), "verified"));
    }
    Value::Object(o)
}

fn inspect_json(i: &Inspect) -> Value {
    json!({
        "arch": i.arch, "name": i.name, "context": i.context, "layers": i.layers, "embedding": i.embd,
        "params_b": (i.params * 100.0).round() / 100.0, "chat_template": i.has_template, "embedding": i.name.to_ascii_lowercase().contains("embed"),
        "formats": i.types.iter().map(|t| json!({"type": type_name(t.0), "tensors": t.1})).collect::<Vec<_>>(),
        "engines": verified(i),
    })
}

fn inspect_cached(path: &std::path::Path) -> Option<Value> {
    type Key = (PathBuf, u64, u64);
    static CACHE: OnceLock<Mutex<HashMap<Key, Value>>> = OnceLock::new();
    let md = std::fs::metadata(path).ok()?;
    let mt = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = (path.to_path_buf(), md.len(), mt);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().ok()?.get(&key) {
        return Some(v.clone());
    }
    let v = inspect_file(path).ok().map(|i| inspect_json(&i))?;
    cache.lock().ok()?.insert(key, v.clone());
    Some(v)
}

// ---------------------------------------------------------------------------------------------- the machine

fn total_ram() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let o = Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        return String::from_utf8_lossy(&o.stdout).trim().parse().ok();
    }
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = t
        .lines()
        .find(|l| l.starts_with("MemTotal:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb * 1024)
}

fn free_disk(dir: &std::path::Path) -> Option<u64> {
    let probe = if dir.exists() {
        dir
    } else {
        std::path::Path::new(".")
    };
    let o = Command::new("df").arg("-k").arg(probe).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).to_string();
    let kb: u64 = s.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kb * 1024)
}

/// "ok", "tight" or "no": whether a file of this size can be held in memory next to everything else.
fn fit(bytes: u64, ram: Option<u64>) -> &'static str {
    let Some(ram) = ram else { return "unknown" };
    let need = bytes as f64 * 1.2 + 6e8;
    if need <= ram as f64 * 0.55 {
        "ok"
    } else if need <= ram as f64 * 0.8 {
        "tight"
    } else {
        "no"
    }
}

fn gb(b: u64) -> f64 {
    (b as f64 / 1e7).round() / 100.0
}

// ---------------------------------------------------------------------------------------------- Hugging Face

fn token() -> Option<String> {
    std::env::var("HF_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty())
}

/// An authorisation header file for curl (`-H @file`), so the token never appears in a process list.
fn header_file(dir: &std::path::Path) -> Option<PathBuf> {
    let t = token()?;
    let _ = std::fs::create_dir_all(dir);
    let p = dir.join(format!(
        ".hf-header-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
            .ok()?;
        use std::io::Write;
        writeln!(f, "Authorization: Bearer {}", t.trim()).ok()?;
    }
    #[cfg(not(unix))]
    std::fs::write(&p, format!("Authorization: Bearer {}\n", t.trim())).ok()?;
    Some(p)
}

fn curl_missing() -> String {
    "Downloading needs the `curl` program, which was not found. Install it, or fetch the file with scripts/fetch_models.sh.".into()
}

/// Phase 47 (NFR-477): what every curl call here is held to. HTTPS only, also after a redirect (a redirect to
/// `file://`, `ftp://` or plain HTTP is refused), a bounded number of redirects, and a bound on connecting.
const CURL_GUARDS: [&str; 8] = [
    "--proto",
    "=https",
    "--proto-redir",
    "=https",
    "--max-redirs",
    "5",
    "--connect-timeout",
    "20",
];
/// A download that receives under 1 kB/s for two minutes has stalled: curl gives up (and `--retry` resumes it)
/// instead of holding the one download slot for ever.
const CURL_STALL: [&str; 4] = ["--speed-limit", "1024", "--speed-time", "120"];

/// The arguments of a model download, apart from the authorisation header file.
fn download_args(repo: &str, file: &str, part: &std::path::Path, total: u64) -> Vec<String> {
    let mut a: Vec<String> = [
        "-g",
        "-L",
        "--fail",
        "-sS",
        "-C",
        "-",
        "--retry",
        "3",
        "--retry-delay",
        "3",
        "-H",
        "User-Agent: nafs-aql",
    ]
    .iter()
    .chain(CURL_GUARDS.iter())
    .chain(CURL_STALL.iter())
    .map(|s| s.to_string())
    .collect();
    if total > 0 {
        // Never write more than the size Hugging Face lists (the size is checked again when the download ends).
        a.push("--max-filesize".into());
        a.push(total.to_string());
    }
    a.push("-o".into());
    a.push(part.display().to_string());
    a.push(format!("https://huggingface.co/{repo}/resolve/main/{file}"));
    a
}

fn hf_json(url: &str) -> Result<Value, String> {
    let dir = models_dir();
    let hdr = header_file(&dir);
    let mut c = Command::new("curl");
    c.args(CURL_GUARDS);
    c.args([
        "-g",
        "-sS",
        "-L",
        "--fail",
        "--max-time",
        "25",
        "-H",
        "User-Agent: nafs-aql",
        "-H",
        "Accept: application/json",
    ]);
    if let Some(h) = &hdr {
        c.arg("-H").arg(format!("@{}", h.display()));
    }
    c.arg(url).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = c.output();
    if let Some(h) = hdr {
        let _ = std::fs::remove_file(h);
    }
    let out = out.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            curl_missing()
        } else {
            e.to_string()
        }
    })?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().last().unwrap_or("").trim();
        return Err(if why.contains("404") {
            "Hugging Face has no such model or file.".into()
        } else if why.contains("401") || why.contains("403") {
            "Hugging Face asked for a sign-in: this model is gated. Set HF_TOKEN and accept its terms on huggingface.co.".into()
        } else {
            format!("Hugging Face could not be reached. {why}")
        });
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Hugging Face sent something unexpected: {e}"))
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// (architecture, parameters in billions, gated) of a repository.
fn repo_info(repo: &str) -> Result<(String, f64, bool, String), String> {
    let v = hf_json(&format!(
        "https://huggingface.co/api/models/{repo}?expand[]=gguf&expand[]=gated&expand[]=cardData"
    ))?;
    let arch = v["gguf"]["architecture"].as_str().unwrap_or("").to_string();
    let params = v["gguf"]["total"].as_f64().unwrap_or(0.0) / 1e9;
    let gated = !matches!(v["gated"], Value::Bool(false) | Value::Null);
    let lic = v["cardData"]["license"].as_str().unwrap_or("").to_string();
    Ok((arch, params, gated, lic))
}

/// A model file in a repository: its name, size in bytes, and SHA-256 (empty when the site gives none).
type RepoFile = (String, u64, String);

/// The `.gguf` files at the top of a repository: (file, bytes, sha256).
fn repo_ggufs(repo: &str) -> Result<Vec<RepoFile>, String> {
    let v = hf_json(&format!(
        "https://huggingface.co/api/models/{repo}/tree/main"
    ))?;
    let mut out = vec![];
    for t in v.as_array().into_iter().flatten() {
        let p = t["path"].as_str().unwrap_or("");
        if safe_file(p) && !is_shard_or_projector(p) {
            let size = t["lfs"]["size"]
                .as_u64()
                .or(t["size"].as_u64())
                .unwrap_or(0);
            let sha = t["lfs"]["oid"].as_str().unwrap_or("").to_string();
            out.push((p.to_string(), size, sha));
        }
    }
    out.sort_by_key(|x| x.1);
    Ok(out)
}

// ---------------------------------------------------------------------------------------------- selection

fn selection_path() -> PathBuf {
    models_dir().join("selection.json")
}

fn read_selection() -> serde_json::Map<String, Value> {
    std::fs::read_to_string(selection_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn catalog_doc() -> Value {
    serde_json::from_str(CATALOG).unwrap_or_else(|_| json!({"entries": []}))
}

fn default_file(role: &str) -> String {
    catalog_doc()["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["role"] == role && e["default"] == true)
        .and_then(|e| e["file"].as_str())
        .unwrap_or("")
        .to_string()
}

/// `storage.registry_file`: the artefacts `training/tazkiya.py promote` and `rollback` made active (OR-005).
static REGISTRY: OnceLock<PathBuf> = OnceLock::new();

pub fn use_registry(file: &str) {
    let _ = REGISTRY.set(PathBuf::from(file));
}

fn read_registry() -> Value {
    REGISTRY
        .get()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

/// The file name of an artefact in the registry, which gives a path.
fn artefact_file(a: &Value) -> Option<String> {
    let name = std::path::Path::new(a["gguf"].as_str()?).file_name()?;
    Some(name.to_string_lossy().to_string())
}

/// The registry's active file for a role.
fn active_file(reg: &Value, role: &str) -> Option<String> {
    artefact_file(&reg["active"][role])
}

/// True for a file the registry serves or that a rollback would bring back: it must stay on disk (OR-005).
fn kept_for_rollback(reg: &Value, file: &str) -> bool {
    let is = |f: Option<String>| f.as_deref() == Some(file);
    let active = ["system1", "system2"]
        .iter()
        .any(|r| is(active_file(reg, r)));
    active
        || reg["history"].as_array().into_iter().flatten().any(|h| {
            h["action"] == "promote"
                && h["rolled_back"] != true
                && (is(artefact_file(&h["from"])) || h["settings_choice"] == file)
        })
}

/// The file a role uses now (what the next start of the models loads, as in `scripts/active_model.sh`): the recorded
/// choice, else the promoted artefact, else the default.
fn in_use(role: &str) -> String {
    read_selection()
        .get(role)
        .and_then(Value::as_str)
        .map(String::from)
        .filter(|f| !f.is_empty())
        .or_else(|| active_file(&read_registry(), role))
        .unwrap_or_else(|| default_file(role))
}

fn bad_req(m: impl Into<String>) -> ApiError {
    ApiError(NafsError::BadRequest(m.into()))
}
fn internal(m: impl Into<String>) -> ApiError {
    ApiError(NafsError::Internal(m.into()))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| internal(format!("worker failed: {e}")))
}

// ---------------------------------------------------------------------------------------------- where files came from

fn origins_path() -> PathBuf {
    models_dir().join("origins.json")
}

/// What is known of each file: `repo`, and the `sha256` read from it with the size and time it was read at.
fn read_origins() -> serde_json::Map<String, Value> {
    std::fs::read_to_string(origins_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_origin(file: &str, v: Option<Value>) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _one = LOCK.lock();
    let mut all = read_origins();
    match v {
        Some(v) => all.insert(file.to_string(), v),
        None => all.remove(file),
    };
    let tmp = models_dir().join(".origins.json.tmp");
    let _ = std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&Value::Object(all)).unwrap_or_default(),
    )
    .and_then(|_| std::fs::rename(&tmp, origins_path()));
}

fn stamp(p: &std::path::Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((m.len(), t.as_secs()))
}

fn origin_entry(repo: &str, sha: &str, path: &std::path::Path) -> Value {
    let (bytes, modified) = stamp(path).unwrap_or_default();
    json!({ "repo": repo, "sha256": sha, "bytes": bytes, "modified": modified })
}

/// The repository an installed file is from: recorded when it was downloaded, else the suggested list's.
fn repo_of(file: &str, origins: &serde_json::Map<String, Value>) -> Option<String> {
    origins
        .get(file)
        .and_then(|o| o["repo"].as_str())
        .map(String::from)
        .or_else(|| {
            catalog_doc()["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|e| e["file"] == file)
                .and_then(|e| e["repo"].as_str())
                .map(String::from)
        })
}

/// The SHA-256 of an installed file; read once (about three seconds a gigabyte) and remembered until the file changes.
fn local_sha(
    file: &str,
    repo: &str,
    origins: &serde_json::Map<String, Value>,
) -> std::io::Result<String> {
    let path = models_dir().join(file);
    let now = stamp(&path);
    if let Some(o) = origins.get(file) {
        let known = (
            o["bytes"].as_u64().unwrap_or(0),
            o["modified"].as_u64().unwrap_or(0),
        );
        if let (true, Some(s)) = (now == Some(known), o["sha256"].as_str()) {
            return Ok(s.to_string());
        }
    }
    let sha = sha256_file(&path)?;
    write_origin(file, Some(origin_entry(repo, &sha, &path)));
    Ok(sha)
}

/// FR-P60: whether Hugging Face now has another file under the name of each installed one.
async fn updates() -> ApiResult<Json<Value>> {
    blocking(|| {
        let mut repos: HashMap<String, Result<Vec<RepoFile>, String>> = HashMap::new();
        let mut out = vec![];
        let mut names: Vec<String> = std::fs::read_dir(models_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| safe_file(n))
            .collect();
        names.sort();
        for file in names {
            let origins = read_origins();
            let Some(repo) = repo_of(&file, &origins).filter(|r| safe_repo(r)) else {
                out.push(json!({ "file": file, "status": "unknown",
                    "note": "This file was not downloaded here, so its source is not known." }));
                continue;
            };
            let listed = repos.entry(repo.clone()).or_insert_with(|| repo_ggufs(&repo));
            let mut row = json!({ "file": file, "repo": repo });
            match listed {
                Err(e) => {
                    row["status"] = json!("unreachable");
                    row["note"] = json!(e);
                }
                Ok(files) => match files.iter().find(|f| f.0 == file) {
                    None => {
                        row["status"] = json!("gone");
                        row["note"] = json!("Its repository no longer lists this file. The one you have keeps working.");
                    }
                    Some((_, bytes, sha)) => match local_sha(&file, &repo, &origins) {
                        Ok(have) if sha.len() == 64 && have != *sha => {
                            row["status"] = json!("newer");
                            row["bytes"] = json!(bytes);
                        }
                        // Without a checksum there is nothing to compare, so nothing is claimed.
                        Ok(_) if sha.len() != 64 => {
                            row["status"] = json!("unknown");
                            row["note"] = json!("Its repository gives no checksum to compare with.");
                        }
                        Ok(_) => row["status"] = json!("current"),
                        Err(e) => {
                            row["status"] = json!("unreadable");
                            row["note"] = json!(e.to_string());
                        }
                    },
                },
            }
            out.push(row);
        }
        Json(json!({ "files": out }))
    })
    .await
}

/// The suggested file of each role that suits this machine best: the largest that fits comfortably, among those the
/// project measured as defaults or smaller steps down from them.
fn best_for(role: &str, entries: &[Value], ram: Option<u64>) -> Option<String> {
    let of_role = || entries.iter().filter(|e| e["role"] == role);
    let bytes = |e: &Value| e["bytes"].as_u64().unwrap_or(0);
    let name = |e: &Value| e["id"].as_str().map(String::from);
    let default = of_role().find(|e| e["default"] == true)?;
    if fit(bytes(default), ram) != "no" {
        return name(default);
    }
    of_role()
        .filter(|e| bytes(e) < bytes(default) && fit(bytes(e), ram) != "no")
        .max_by_key(|e| bytes(e))
        .and_then(name)
}

// ---------------------------------------------------------------------------------------------- routes

#[derive(Deserialize, Default)]
struct Params {
    q: Option<String>,
    role: Option<String>,
    repo: Option<String>,
}

fn machine() -> Value {
    let dir = models_dir();
    json!({
        "dir": dir.to_string_lossy(),
        "ram_gb": total_ram().map(gb),
        "free_disk_gb": free_disk(&dir).map(gb),
        "token": token().is_some(),
        "engines": ENGINES.iter().map(|e| json!({"id": e.0, "name": e.1})).collect::<Vec<_>>(),
    })
}

/// The models Nafs-Aql suggests, with what is already on disk and what each engine can do with them.
async fn catalog() -> ApiResult<Json<Value>> {
    blocking(|| {
        let dir = models_dir();
        let ram = total_ram();
        let doc = catalog_doc();
        let mut entries = vec![];
        for e in doc["entries"].as_array().into_iter().flatten() {
            let file = e["file"].as_str().unwrap_or("");
            let bytes = e["bytes"].as_u64().unwrap_or(0);
            let path = dir.join(file);
            let have = std::fs::metadata(&path)
                .map(|m| m.len() == bytes)
                .unwrap_or(false);
            let role = e["role"].as_str().unwrap_or("");
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("installed".into(), json!(have));
            o.insert("in_use".into(), json!(in_use(role) == file));
            o.insert("fit".into(), json!(fit(bytes, ram)));
            let engines = if have {
                inspect_cached(&path).map_or_else(
                    || expected(e["arch"].as_str().unwrap_or(""), file),
                    |i| i["engines"].clone(),
                )
            } else {
                expected(e["arch"].as_str().unwrap_or(""), file)
            };
            o.insert("engines".into(), engines);
            entries.push(Value::Object(o));
        }
        for role in ROLES {
            let best = best_for(role, &entries, ram);
            for e in entries.iter_mut().filter(|e| e["role"] == role) {
                e["best"] = json!(best.as_deref() == e["id"].as_str());
            }
        }
        let mut m = machine();
        m["entries"] = Value::Array(entries);
        Json(m)
    })
    .await
}

/// Searches Hugging Face for GGUF text models that a CPU can carry and an engine here can read.
async fn search(Query(p): Query<Params>) -> ApiResult<Json<Value>> {
    let q = p.q.unwrap_or_default().trim().to_string();
    if q.len() < 2 || q.len() > 80 {
        return Err(bad_req("Type at least two letters to search."));
    }
    let role = p.role.unwrap_or_default();
    let r = blocking(move || -> Result<Value, String> {
        let url = format!(
            "https://huggingface.co/api/models?search={}&filter=gguf&sort=downloads&direction=-1&limit=60\
             &expand[]=gguf&expand[]=downloads&expand[]=likes&expand[]=gated&expand[]=cardData&expand[]=pipeline_tag",
            enc(&q)
        );
        let v = hf_json(&url)?;
        let mut shown = vec![];
        let mut hidden = 0;
        for m in v.as_array().into_iter().flatten() {
            let repo = m["id"].as_str().unwrap_or("");
            let arch = m["gguf"]["architecture"].as_str().unwrap_or("");
            let params = m["gguf"]["total"].as_f64().unwrap_or(0.0) / 1e9;
            let tag = m["pipeline_tag"].as_str().unwrap_or("text-generation");
            let any = ENGINES.iter().any(|(e, _)| engine_archs(e).contains(&arch));
            // Text models; a model that also reads images still answers text with its language part.
            if !safe_repo(repo) || !matches!(tag, "text-generation" | "image-text-to-text") || !any || params > MAX_PARAMS_B {
                hidden += 1;
                continue;
            }
            let fits_role = match role.as_str() {
                "system1" => params <= 4.5,
                "system2" => params <= 9.5,
                _ => true,
            };
            shown.push(json!({
                "repo": repo, "arch": arch, "params_b": (params * 10.0).round() / 10.0,
                "downloads": m["downloads"], "likes": m["likes"],
                "gated": !matches!(m["gated"], Value::Bool(false) | Value::Null),
                "license": m["cardData"]["license"],
                "engines": arch_verdicts(arch),
                "fits_role": fits_role,
            }));
        }
        Ok(json!({"query": q, "results": shown, "hidden": hidden}))
    })
    .await?;
    r.map(Json)
        .map_err(|e| ApiError(NafsError::BackendUnavailable(e)))
}

/// The GGUF files of one repository, with sizes, quantisations and what each engine can do with them.
async fn repo_files(Query(p): Query<Params>) -> ApiResult<Json<Value>> {
    let repo = p.repo.unwrap_or_default();
    if !safe_repo(&repo) {
        return Err(bad_req(
            "That is not a Hugging Face repository name (owner/name).",
        ));
    }
    let r = blocking(move || -> Result<Value, String> {
        let (arch, params, gated, lic) = repo_info(&repo)?;
        let files = repo_ggufs(&repo)?;
        let ram = total_ram();
        let dir = models_dir();
        let list: Vec<Value> = files
            .iter()
            .map(|(f, size, sha)| {
                json!({
                    "file": f, "bytes": size, "sha256": sha, "quant": quant_of(f),
                    "installed": std::fs::metadata(dir.join(f)).map(|m| m.len() == *size).unwrap_or(false),
                    "fit": fit(*size, ram), "too_big": *size > MAX_BYTES,
                    "engines": expected(&arch, f),
                })
            })
            .collect();
        let mut m = machine();
        m["repo"] = json!(repo);
        m["arch"] = json!(arch);
        m["params_b"] = json!((params * 10.0).round() / 10.0);
        m["gated"] = json!(gated);
        m["license"] = json!(lic);
        m["files"] = json!(list);
        Ok(m)
    })
    .await?;
    r.map(Json)
        .map_err(|e| ApiError(NafsError::BackendUnavailable(e)))
}

/// The files in the models folder, each read from its own header, and which one each role uses.
async fn installed() -> ApiResult<Json<Value>> {
    blocking(|| {
        let dir = models_dir();
        let used = [in_use("system1"), in_use("system2")];
        let origins = read_origins();
        let mut files = vec![];
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !safe_file(&name) {
                continue;
            }
            let bytes = e.metadata().map(|m| m.len()).unwrap_or(0);
            let insp = inspect_cached(&e.path());
            files.push(json!({
                "file": name, "bytes": bytes, "inspect": insp,
                "system1": used[0] == name, "system2": used[1] == name, "embedding": in_use("embedding") == name,
                "repo": repo_of(&name, &origins),
            }));
        }
        files.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
        let sel = read_selection();
        let mut m = machine();
        m["files"] = Value::Array(files);
        m["selection"] = json!({"system1": in_use("system1"), "system2": in_use("system2")});
        // Null means the default. A promoted model is somebody's choice too, made with the promotion tool.
        let promoted = |role: &str| Some(in_use(role)).filter(|f| *f != default_file(role));
        m["chosen"] = json!({
            "system1": sel.get("system1").cloned().or_else(|| promoted("system1").map(Value::from)),
            "system2": sel.get("system2").cloned().or_else(|| promoted("system2").map(Value::from)),
        });
        Json(m)
    })
    .await
}

#[derive(Deserialize)]
struct SelectBody {
    role: String,
    file: Option<String>,
}

/// Records the file a role should use. The engines read it when they start.
async fn set_selection(Json(b): Json<SelectBody>) -> ApiResult<Json<Value>> {
    if b.role != "system1" && b.role != "system2" {
        return Err(bad_req("role must be system1 or system2"));
    }
    let file = b.file.unwrap_or_default();
    blocking(move || -> Result<Value, ApiError> {
        let mut sel = read_selection();
        if file.is_empty() {
            sel.remove(&b.role);
        } else {
            if !safe_file(&file) {
                return Err(bad_req("That is not a model file name."));
            }
            let path = models_dir().join(&file);
            if !path.is_file() {
                return Err(bad_req("That file is not in the models folder. Download it first."));
            }
            let i = inspect_file(&path).map_err(|e| bad_req(format!("That file could not be read as a model: {e}")))?;
            if i.name.to_ascii_lowercase().contains("embed") || file.to_ascii_lowercase().contains("embed") {
                return Err(bad_req("That is an embedding model (it makes search vectors, not answers). It cannot answer questions."));
            }
            let v = verified(&i);
            if ENGINES.iter().all(|(e, _)| v[*e]["status"] != "yes") {
                let why: Vec<String> = ENGINES
                    .iter()
                    .filter_map(|(e, _)| v[*e]["reason"].as_str().map(String::from))
                    .collect();
                return Err(bad_req(format!("Neither engine can run this file. {}", why.join("; "))));
            }
            sel.insert(b.role.clone(), json!(file));
        }
        let dir = models_dir();
        std::fs::create_dir_all(&dir).map_err(|e| internal(e.to_string()))?;
        let tmp = dir.join(".selection.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(sel.clone())).unwrap_or_default())
            .and_then(|_| std::fs::rename(&tmp, selection_path()))
            .map_err(|e| internal(e.to_string()))?;
        Ok(json!({
            "selection": {"system1": in_use("system1"), "system2": in_use("system2")},
            "restart_needed": true,
            "note": "The models load this file the next time they start (restart the app, or scripts/gateway.sh restart).",
        }))
    })
    .await?
    .map(Json)
}

/// Removes a downloaded file that no role uses.
async fn remove_file(Path(file): Path<String>) -> ApiResult<Json<Value>> {
    if !safe_file(&file) {
        return Err(bad_req("That is not a model file name."));
    }
    blocking(move || -> Result<Value, ApiError> {
        if kept_for_rollback(&read_registry(), &file) {
            return Err(bad_req(
                "That file is in use, or is kept so that a model replacement can be undone (python3 training/tazkiya.py rollback).",
            ));
        }
        if in_use("system1") == file || in_use("system2") == file {
            return Err(bad_req(
                "That file is in use by the quick or the reasoning model. Choose another first.",
            ));
        }
        if in_use("embedding") == file {
            return Err(bad_req(
                "That file makes the vectors your knowledge packs are searched with. Without it a search finds words only, so it stays.",
            ));
        }
        let p = models_dir().join(&file);
        if !p.is_file() {
            return Err(ApiError(NafsError::NotFound(file.clone())));
        }
        std::fs::remove_file(&p).map_err(|e| internal(e.to_string()))?;
        write_origin(&file, None);
        Ok(json!({"deleted": file}))
    })
    .await?
    .map(Json)
}

// ---------------------------------------------------------------------------------------------- downloads

#[derive(Clone)]
struct Job {
    id: String,
    repo: String,
    file: String,
    role: Option<String>,
    total: u64,
    status: &'static str, // downloading | verifying | done | error | cancelled
    error: Option<String>,
    pid: Option<u32>,
    started: Instant,
    started_at: u64,
    finished: Option<Instant>,
}

fn jobs() -> &'static Mutex<Vec<Job>> {
    static J: OnceLock<Mutex<Vec<Job>>> = OnceLock::new();
    J.get_or_init(Default::default)
}

fn job_json(j: &Job) -> Value {
    let part = models_dir().join(format!("{}.part", j.file));
    let got = if j.status == "downloading" {
        std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0)
    } else if j.status == "done" || j.status == "verifying" {
        j.total
    } else {
        std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0)
    };
    let secs = j
        .finished
        .unwrap_or_else(Instant::now)
        .duration_since(j.started)
        .as_secs_f64();
    json!({
        "id": j.id, "repo": j.repo, "file": j.file, "role": j.role, "status": j.status, "error": j.error,
        "bytes": got, "total": j.total,
        "percent": if j.total > 0 { ((got as f64 / j.total as f64) * 1000.0).round() / 10.0 } else { 0.0 },
        "seconds": secs.round(), "started_at": j.started_at,
    })
}

fn update(id: &str, f: impl FnOnce(&mut Job)) {
    if let Ok(mut g) = jobs().lock() {
        if let Some(j) = g.iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }
}

fn sha256_file(p: &std::path::Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn run_download(id: String, repo: String, file: String, total: u64, sha: String) {
    let dir = models_dir();
    let part = dir.join(format!("{file}.part"));
    let fin = dir.join(&file);
    let hdr = header_file(&dir);
    let mut c = Command::new("curl");
    if let Some(h) = &hdr {
        c.arg("-H").arg(format!("@{}", h.display()));
    }
    c.args(download_args(&repo, &file, &part, total));
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    let child = c.spawn();
    let fail = |msg: String| {
        update(&id, |j| {
            if j.status != "cancelled" {
                j.status = "error";
                j.error = Some(msg);
            }
            j.finished = Some(Instant::now());
        })
    };
    let child = match child {
        Ok(ch) => ch,
        Err(e) => {
            if let Some(h) = hdr {
                let _ = std::fs::remove_file(h);
            }
            return fail(if e.kind() == std::io::ErrorKind::NotFound {
                curl_missing()
            } else {
                e.to_string()
            });
        }
    };
    update(&id, |j| j.pid = Some(child.id()));
    let out = child.wait_with_output();
    if let Some(h) = hdr {
        let _ = std::fs::remove_file(h);
    }
    let cancelled = jobs()
        .lock()
        .ok()
        .is_some_and(|g| g.iter().any(|j| j.id == id && j.status == "cancelled"));
    if cancelled {
        update(&id, |j| j.finished = Some(Instant::now()));
        return;
    }
    match out {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            let e = String::from_utf8_lossy(&o.stderr);
            return fail(format!(
                "The download stopped: {}. Start it again to resume.",
                e.lines().last().unwrap_or("").trim()
            ));
        }
        Err(e) => return fail(e.to_string()),
    }
    update(&id, |j| j.status = "verifying");
    let size = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if total > 0 && size != total {
        let _ = std::fs::remove_file(&part);
        return fail(format!("The file is {size} bytes, not the {total} Hugging Face lists. It was removed; try again."));
    }
    if sha.len() == 64 {
        match sha256_file(&part) {
            Ok(got) if got == sha => {}
            Ok(_) => {
                let _ = std::fs::remove_file(&part);
                return fail("The file does not match the checksum Hugging Face publishes. It was removed; try again.".into());
            }
            Err(e) => return fail(e.to_string()),
        }
    }
    if let Err(e) = inspect_file(&part) {
        let _ = std::fs::remove_file(&part);
        return fail(format!(
            "The file is not a readable GGUF model ({e}). It was removed."
        ));
    }
    let _ = std::fs::remove_file(dir.join(format!("{file}.part.sha")));
    if let Err(e) = std::fs::rename(&part, &fin) {
        return fail(e.to_string());
    }
    write_origin(
        &file,
        (sha.len() == 64).then(|| origin_entry(&repo, &sha, &fin)),
    );
    update(&id, |j| {
        j.status = "done";
        j.finished = Some(Instant::now());
    });
}

#[derive(Deserialize)]
struct DownloadBody {
    repo: String,
    file: String,
    /// Which role the person was looking at (shown with the download). Choosing the file is a separate step.
    role: Option<String>,
}

async fn start_download(Json(b): Json<DownloadBody>) -> ApiResult<Json<Value>> {
    if !safe_repo(&b.repo) {
        return Err(bad_req(
            "That is not a Hugging Face repository name (owner/name).",
        ));
    }
    if !safe_file(&b.file) || is_shard_or_projector(&b.file) {
        return Err(bad_req(
            "That is not a single model file. Split files and vision projectors are not offered.",
        ));
    }
    if let Some(r) = &b.role {
        if !ROLES.contains(&r.as_str()) {
            return Err(bad_req("role must be system1, system2 or embedding"));
        }
    }
    let r = blocking(move || -> Result<Value, ApiError> {
        if let Ok(g) = jobs().lock() {
            if let Some(j) = g.iter().find(|j| j.status == "downloading" || j.status == "verifying") {
                return Err(bad_req(format!("{} is still downloading. Wait for it, or cancel it.", j.file)));
            }
        }
        // Size and checksum come from Hugging Face, never from the request; the catalog is the fallback offline.
        let live = repo_ggufs(&b.repo).ok().and_then(|f| f.into_iter().find(|x| x.0 == b.file));
        let cat = catalog_doc()["entries"].as_array().cloned().unwrap_or_default().into_iter().find(|e| e["repo"] == b.repo.as_str() && e["file"] == b.file.as_str());
        let (total, sha) = match (live, cat) {
            (Some((_, s, h)), _) => (s, h),
            (None, Some(e)) => (e["bytes"].as_u64().unwrap_or(0), e["sha256"].as_str().unwrap_or("").to_string()),
            (None, None) => {
                return Err(ApiError(NafsError::NotFound(format!("{} in {}", b.file, b.repo))));
            }
        };
        if total > MAX_BYTES {
            return Err(bad_req(format!("{} GB is more than a CPU-only machine should carry; the limit is {} GB.", gb(total), gb(MAX_BYTES))));
        }
        if let Ok((_, _, true, _)) = repo_info(&b.repo) {
            if token().is_none() {
                return Err(bad_req("This model is gated: accept its terms on huggingface.co and set HF_TOKEN, then try again."));
            }
        }
        let dir = models_dir();
        std::fs::create_dir_all(&dir).map_err(|e| internal(e.to_string()))?;
        let have = std::fs::metadata(dir.join(&b.file)).map(|m| m.len()).unwrap_or(0);
        // The same size can still be another file: an update is compared by its checksum.
        if have > 0 && (sha.len() != 64 || local_sha(&b.file, &b.repo, &read_origins()).is_ok_and(|h| h == sha)) {
            return Err(bad_req("That file is already downloaded."));
        }
        // What is left of a download of an older version cannot be continued with the bytes of a newer one.
        let part_of = dir.join(format!("{}.part", b.file));
        let tag = dir.join(format!("{}.part.sha", b.file));
        if std::fs::read_to_string(&tag).is_ok_and(|t| t != sha) {
            let _ = std::fs::remove_file(&part_of);
        }
        let _ = std::fs::write(&tag, &sha);
        let part = std::fs::metadata(dir.join(format!("{}.part", b.file))).map(|m| m.len()).unwrap_or(0);
        if let Some(free) = free_disk(&dir) {
            let need = total.saturating_sub(part) + 1_000_000_000;
            if free < need {
                return Err(bad_req(format!("There is not enough disk space: {} GB free, about {} GB needed.", gb(free), gb(need))));
            }
        }
        let id = format!("{:08x}", fastrand::u32(..));
        let job = Job {
            id: id.clone(), repo: b.repo.clone(), file: b.file.clone(), role: b.role.clone(), total,
            status: "downloading", error: None, pid: None, started: Instant::now(), finished: None,
            started_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        };
        if let Ok(mut g) = jobs().lock() {
            g.retain(|j| j.status == "downloading" || j.status == "verifying" || j.finished.is_some_and(|f| f.elapsed().as_secs() < 3600));
            g.push(job.clone());
        }
        let (i2, r2, f2) = (id.clone(), b.repo.clone(), b.file.clone());
        std::thread::spawn(move || run_download(i2, r2, f2, total, sha));
        Ok(job_json(&job))
    })
    .await?;
    r.map(Json)
}

async fn downloads() -> Json<Value> {
    // A finished download is listed for five minutes, then it is history.
    let g = jobs().lock().map(|g| g.clone()).unwrap_or_default();
    let fresh = |j: &&Job| j.finished.is_none_or(|f| f.elapsed().as_secs() < 300);
    Json(json!({"downloads": g.iter().rev().filter(fresh).map(job_json).collect::<Vec<_>>()}))
}

async fn cancel_download(Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let pid = {
        let mut g = jobs().lock().map_err(|_| internal("lock"))?;
        let Some(j) = g.iter_mut().find(|j| j.id == id) else {
            return Err(ApiError(NafsError::NotFound(id)));
        };
        if j.status != "downloading" {
            return Err(bad_req("That download is not running."));
        }
        j.status = "cancelled";
        j.pid
    };
    if let Some(pid) = pid {
        #[cfg(unix)]
        // SAFETY: signalling the curl child this module started (its pid was recorded when it was spawned).
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
        #[cfg(not(unix))]
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output();
    }
    Ok(Json(
        json!({"cancelled": id, "note": "The part already downloaded is kept, so the download can resume."}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curl_is_held_to_https_and_cannot_stall_for_ever() {
        let a = download_args(
            "owner/name",
            "m.gguf",
            std::path::Path::new("/tmp/m.gguf.part"),
            1234,
        );
        let has = |k: &str, v: &str| a.windows(2).any(|w| w[0] == k && w[1] == v);
        assert!(has("--proto", "=https") && has("--proto-redir", "=https"));
        assert!(has("--max-redirs", "5") && has("--connect-timeout", "20"));
        assert!(has("--speed-limit", "1024") && has("--speed-time", "120"));
        assert!(has("--max-filesize", "1234"));
        assert_eq!(
            a.last().unwrap(),
            "https://huggingface.co/owner/name/resolve/main/m.gguf"
        );
        // Without a listed size there is no size bound to give.
        let b = download_args("owner/name", "m.gguf", std::path::Path::new("/tmp/x"), 0);
        assert!(!b.iter().any(|x| x == "--max-filesize"));
    }
    #[test]
    fn names_are_checked() {
        assert!(safe_repo("unsloth/Qwen3-1.7B-GGUF"));
        assert!(!safe_repo("../etc/passwd"));
        assert!(!safe_repo("a/b/c"));
        assert!(!safe_repo("a/.."));
        assert!(safe_file("Qwen3-1.7B-Q4_K_M.gguf"));
        assert!(!safe_file("sub/Qwen.gguf"));
        assert!(!safe_file("..gguf"));
        assert!(!safe_file("a b.gguf"));
        assert!(!safe_file("model.bin"));
        assert!(is_shard_or_projector("m-00001-of-00003.gguf"));
        assert!(is_shard_or_projector("mmproj-F16.gguf"));
    }

    #[test]
    fn quantisation_is_read_from_the_name() {
        assert_eq!(quant_of("Qwen3-1.7B-Q4_K_M.gguf"), "Q4_K_M");
        assert_eq!(quant_of("qwen2.5-1.5b-instruct-q4_k_m.gguf"), "Q4_K_M");
        assert_eq!(quant_of("Qwen3-1.7B-UD-Q4_K_XL.gguf"), "UD-Q4_K_XL");
        assert_eq!(quant_of("Qwen3-0.6B-Q8_0.gguf"), "Q8_0");
        assert_eq!(quant_of("model-F16.gguf"), "F16");
        assert_eq!(quant_of("weights.gguf"), "?");
    }

    #[test]
    fn engines_are_told_apart() {
        // Smiley Core cannot read Q5_K, Peregrine can; Gemma 3 runs on Peregrine only.
        assert_eq!(
            expected("qwen3", "x-Q4_K_M.gguf")["smiley"]["status"],
            "yes"
        );
        assert_eq!(expected("qwen3", "x-Q5_K_M.gguf")["smiley"]["status"], "no");
        assert_eq!(
            expected("qwen3", "x-Q5_K_M.gguf")["peregrine"]["status"],
            "yes"
        );
        assert_eq!(
            expected("gemma3", "x-Q4_K_M.gguf")["smiley"]["status"],
            "no"
        );
        assert_eq!(
            expected("gemma3", "x-Q4_K_M.gguf")["peregrine"]["status"],
            "yes"
        );
        assert_eq!(
            expected("qwen3", "x-UD-Q4_K_XL.gguf")["smiley"]["status"],
            "check"
        );
        assert_eq!(
            expected("mamba", "x-Q4_K_M.gguf")["peregrine"]["status"],
            "no"
        );
        assert_eq!(
            expected("qwen3", "x-IQ4_XS.gguf")["peregrine"]["status"],
            "yes"
        );
        assert_eq!(expected("qwen3", "x-IQ4_XS.gguf")["smiley"]["status"], "no");
    }

    /// A tiny GGUF: architecture, a chat template, an array the reader must skip, and three tensors.
    fn synthetic(arch: &str, types: &[u32]) -> Vec<u8> {
        fn s(o: &mut Vec<u8>, t: &str) {
            o.extend((t.len() as u64).to_le_bytes());
            o.extend(t.as_bytes());
        }
        let mut o = b"GGUF".to_vec();
        o.extend(3u32.to_le_bytes());
        o.extend((types.len() as u64).to_le_bytes());
        o.extend(4u64.to_le_bytes());
        s(&mut o, "general.architecture");
        o.extend(8u32.to_le_bytes());
        s(&mut o, arch);
        s(&mut o, "tokenizer.chat_template");
        o.extend(8u32.to_le_bytes());
        s(&mut o, "{{ messages }}");
        s(&mut o, "tokenizer.ggml.tokens");
        o.extend(9u32.to_le_bytes());
        o.extend(8u32.to_le_bytes());
        o.extend(3u64.to_le_bytes());
        for t in ["a", "bb", "ccc"] {
            s(&mut o, t);
        }
        s(&mut o, &format!("{arch}.block_count"));
        o.extend(4u32.to_le_bytes());
        o.extend(28u32.to_le_bytes());
        for (i, t) in types.iter().enumerate() {
            s(&mut o, &format!("blk.{i}.w"));
            o.extend(2u32.to_le_bytes());
            o.extend(256u64.to_le_bytes());
            o.extend(4u64.to_le_bytes());
            o.extend(t.to_le_bytes());
            o.extend(0u64.to_le_bytes());
        }
        o
    }

    #[test]
    fn a_gguf_header_is_read() {
        let i = inspect_reader(std::io::Cursor::new(synthetic("qwen3", &[12, 14, 0]))).unwrap();
        assert_eq!(i.arch, "qwen3");
        assert!(i.has_template);
        assert_eq!(i.layers, 28);
        assert_eq!(i.tensors, 3);
        assert_eq!(i.types.len(), 3);
        let v = verified(&i);
        assert_eq!(v["smiley"]["status"], "yes");
        assert_eq!(v["peregrine"]["status"], "yes");
        // Q5_K weights (13): Peregrine only.
        let i = inspect_reader(std::io::Cursor::new(synthetic("qwen3", &[13, 14]))).unwrap();
        let v = verified(&i);
        assert_eq!(v["smiley"]["status"], "no");
        assert!(v["smiley"]["reason"].as_str().unwrap().contains("Q5_K"));
        assert_eq!(v["peregrine"]["status"], "yes");
        // An architecture neither engine runs.
        let i = inspect_reader(std::io::Cursor::new(synthetic("mamba", &[12]))).unwrap();
        assert_eq!(verified(&i)["peregrine"]["status"], "no");
    }

    #[test]
    fn a_bad_header_is_refused() {
        assert!(inspect_reader(std::io::Cursor::new(b"NOPE0000".to_vec())).is_err());
        let mut v = synthetic("qwen3", &[12]);
        v.truncate(60);
        assert!(inspect_reader(std::io::Cursor::new(v)).is_err());
    }

    #[test]
    fn the_registry_names_the_active_file_and_keeps_what_a_rollback_needs() {
        let mut reg = json!({
            "active": {"system1": {"gguf": "models/new.gguf"}, "system2": {"gguf": "models/big.gguf"}},
            "history": [{"action": "promote", "role": "system1", "from": {"gguf": "models/old.gguf"},
                         "to": {"gguf": "models/new.gguf"}, "settings_choice": "mine.gguf"}]
        });
        assert_eq!(active_file(&reg, "system1").as_deref(), Some("new.gguf"));
        assert_eq!(active_file(&Value::Null, "system1"), None);
        assert_eq!(active_file(&reg, "embedding"), None);
        for f in ["new.gguf", "big.gguf", "old.gguf", "mine.gguf"] {
            assert!(kept_for_rollback(&reg, f), "{f}");
        }
        assert!(!kept_for_rollback(&reg, "other.gguf"));
        // Once rolled back, the promoted file is free to go and the restored one is active.
        reg["active"]["system1"] = json!({"gguf": "models/old.gguf"});
        reg["history"][0]["rolled_back"] = json!(true);
        assert!(!kept_for_rollback(&reg, "new.gguf"));
        assert!(kept_for_rollback(&reg, "old.gguf"));
        assert!(!kept_for_rollback(&Value::Null, "old.gguf"));
    }

    #[test]
    fn the_catalog_is_consistent() {
        let doc = catalog_doc();
        let es = doc["entries"].as_array().unwrap();
        assert!(es.len() >= 10);
        for role in ["system1", "system2"] {
            let d: Vec<_> = es
                .iter()
                .filter(|e| e["role"] == role && e["default"] == true)
                .collect();
            assert_eq!(d.len(), 1, "one default for {role}");
            assert!(es.iter().filter(|e| e["role"] == role).count() >= 4);
        }
        for e in es {
            assert!(safe_repo(e["repo"].as_str().unwrap()));
            assert!(safe_file(e["file"].as_str().unwrap()));
            assert_eq!(e["sha256"].as_str().unwrap().len(), 64);
            assert!(e["bytes"].as_u64().unwrap() < MAX_BYTES);
        }
        // The defaults are the files the engines start with.
        assert_eq!(default_file("system1"), "Qwen3-1.7B-Q4_K_M.gguf");
        assert_eq!(
            default_file("system2"),
            "Qwen3-4B-Thinking-2507-Q4_K_M.gguf"
        );
    }

    #[test]
    fn urls_are_encoded_and_fit_is_graded() {
        assert_eq!(enc("qwen 3/b"), "qwen%203%2Fb");
        let ram = Some(16_000_000_000);
        assert_eq!(fit(2_500_000_000, ram), "ok");
        assert_eq!(fit(8_700_000_000, ram), "tight");
        assert_eq!(fit(14_000_000_000, ram), "no");
        assert_eq!(fit(1, None), "unknown");
    }

    #[test]
    fn the_best_model_steps_down_with_memory() {
        let d = catalog_doc();
        let e = d["entries"].as_array().unwrap();
        let gib = |n: u64| Some(n << 30);
        assert_eq!(
            best_for("system2", e, gib(16)).as_deref(),
            Some("s2-qwen3-4b-think-q4km")
        );
        assert_eq!(
            best_for("system2", e, gib(3)).as_deref(),
            Some("s2-r1-distill-1.5b-q4km")
        );
        assert_eq!(
            best_for("system1", e, None).as_deref(),
            Some("s1-qwen3-1.7b-q4km")
        );
        assert!(best_for("system2", e, gib(1)).is_none());
        // Every role has one default, and the embedding model is one of the roles.
        for r in ROLES {
            assert_eq!(
                e.iter()
                    .filter(|x| x["role"] == r && x["default"] == true)
                    .count(),
                1,
                "{r}"
            );
        }
    }
}
