//! The bundled engine: when the app is installed on its own (the macOS .app and the Linux package carry the gateway,
//! Smiley Core and the knowledge store), it starts them if nothing answers on the gateway's address, and stops what it started
//! when it quits. A gateway already running (from a terminal, launchd or another machine) is used as it is.
//!
//! Models are not bundled (several GB): they are looked for in `<data dir>/models` (or `NAFS_MODELS_DIR`) under the
//! names `scripts/fetch_models.sh` gives them. Without them the gateway still starts and the app says that the
//! models are not running; Learn, Files and the knowledge packs' documents work.

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

/// Processes this app started, stopped on quit.
pub static CHILDREN: Mutex<Vec<Child>> = Mutex::new(Vec::new());

const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// The directory with `bin/nafs-gateway`, `config/` and `learn/`, if this is an installed app.
pub fn bundle_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("NAFS_BUNDLE_DIR") {
        return Some(PathBuf::from(d));
    }
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    [bin.join("../Resources"), bin.to_path_buf(), bin.join("..")]
        .into_iter()
        .find(|d| {
            d.join(format!("bin/nafs-gateway{EXE}")).is_file()
                && d.join("config/nafs-aql.toml").is_file()
        })
}

pub fn listening(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok()
}

/// The port of a local gateway address (`http://127.0.0.1:8080` → 8080), None for any other host.
pub fn local_port(base: &str) -> Option<u16> {
    let rest = base.strip_prefix("http://")?;
    let host_port = rest.split('/').next()?;
    let (host, port) = host_port.rsplit_once(':').unwrap_or((host_port, "80"));
    matches!(host, "127.0.0.1" | "localhost")
        .then(|| port.parse().ok())
        .flatten()
}

/// When this app last started its own gateway (the window says "starting" for a while instead of "not running").
pub static STARTED_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// True for the first minutes after this app started its own gateway: the models are still loading.
pub fn starting() -> bool {
    STARTED_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|t| t.elapsed() < Duration::from_secs(180))
}

fn spawn(cmd: &mut Command, log: &Path) -> Option<Child> {
    let out = std::fs::File::create(log).ok()?;
    let err = out.try_clone().ok()?;
    // A console program started from a window app would open a black console window on Windows.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .stdin(Stdio::null())
        .spawn()
        .ok()
}

/// The file Settings chose for a role (`selection.json`, written by the gateway), else the default name.
fn chosen(models: &Path, role: &str, default: &str) -> String {
    std::fs::read_to_string(models.join("selection.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v[role].as_str().map(str::to_string))
        .filter(|f| {
            !f.is_empty()
                && !f.contains(['/', '\\'])
                && !f.contains("..")
                && models.join(f).is_file()
        })
        .unwrap_or_else(|| default.to_string())
}

/// The knowledge store (SurrealDB) that the installers carry beside the gateway. It keeps its database under `data`, listens on this
/// computer only, and its password is made here on the first start, in a file only this person can read.
/// Returns its address for the gateway; None without a bundled store.
#[cfg(unix)]
fn start_store(b: &Path, data: &Path, logs: &Path, kids: &mut Vec<Child>) -> Option<String> {
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    let bin = b.join("bin/surreal");
    if !bin.is_file() {
        return None;
    }
    // Where the gateway's configuration looks, below the folder it is started in.
    let dir = data.join("data/runtime/surreal");
    std::fs::create_dir_all(&dir).ok()?;
    let secret = dir.join("root.secret");
    let pass = match std::fs::read_to_string(&secret) {
        Ok(p) if !p.trim().is_empty() => p.trim().to_string(),
        _ => {
            let mut raw = [0u8; 24];
            std::fs::File::open("/dev/urandom")
                .ok()?
                .read_exact(&mut raw)
                .ok()?;
            let p: String = raw.iter().map(|b| format!("{b:02x}")).collect();
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&secret)
                .ok()?;
            f.write_all(p.as_bytes()).ok()?;
            p
        }
    };
    // Another store may hold the usual port (a development stack): ours takes the next free one.
    let port = (8300..8320u16).find(|p| !listening(*p))?;
    let mut c = Command::new(&bin);
    c.args(["start", "--no-banner", "--log", "warn", "--bind"])
        .arg(format!("127.0.0.1:{port}"))
        .arg(format!("surrealkv://{}", dir.join("kb.db").display()))
        // Through the environment, not the command line, so that it does not show in the process list.
        .env("SURREAL_USER", "root")
        .env("SURREAL_PASS", &pass);
    kids.push(spawn(&mut c, &logs.join("surreal.log"))?);
    Some(format!("http://127.0.0.1:{port}"))
}
#[cfg(not(unix))]
fn start_store(_: &Path, _: &Path, _: &Path, _: &mut Vec<Child>) -> Option<String> {
    None
}

/// Start the bundled engine when `base` is a local address nobody answers on. Returns what was started, in words.
pub fn start_if_needed(base: &str, data: &Path) -> Vec<String> {
    let mut said = vec![];
    if std::env::var_os("NAFS_DESKTOP_NO_LAUNCH").is_some() {
        return said;
    }
    let (Some(port), Some(b)) = (local_port(base), bundle_dir()) else {
        return said;
    };
    if listening(port) {
        return said;
    }
    let logs = data.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let models = std::env::var_os("NAFS_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| data.join("models"));
    let server = b.join(format!("bin/nafs-smiley-server{EXE}"));
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let mut kids = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    // First in the list, so that it is stopped last.
    let store = start_store(&b, data, &logs, &mut kids);
    if store.is_some() {
        said.push("the knowledge store".into());
    }
    if server.is_file() {
        for (alias, p, file, embed) in [
            ("system1", 8201u16, "Qwen3-1.7B-Q4_K_M.gguf", false),
            ("system2", 8202, "Qwen3-4B-Thinking-2507-Q4_K_M.gguf", false),
            ("embed", 8203, "Qwen3-Embedding-0.6B-Q8_0.gguf", true),
        ] {
            // Settings → Models may have chosen another file for the two answering roles.
            let m = models.join(chosen(&models, alias, file));
            if !m.is_file() || listening(p) {
                continue;
            }
            let mut c = Command::new(&server);
            c.arg("-m").arg(&m).args([
                "--alias",
                alias,
                "--port",
                &p.to_string(),
                "--prefill-threads",
                &threads.to_string(),
            ]);
            if embed {
                c.args(["-t", &threads.to_string(), "--embedding"]);
            } else {
                c.args([
                    "-t",
                    &threads.saturating_sub(1).max(1).to_string(),
                    "-c",
                    "8192",
                    "--kv",
                    "f16",
                    "--slots",
                    "4",
                ]);
                // Phase 49: conversations kept for the next start, and what "Calibrate" found on this computer.
                let kept = data.join("data/runtime");
                c.arg("--kv-dir")
                    .arg(kept.join("kv").join(alias))
                    .arg("--calibration")
                    .arg(kept.join(format!("calibration-{alias}.json")));
                let fitted = b.join("config/decide_calibration.json");
                if fitted.is_file() {
                    c.arg("--decide-calibration").arg(fitted);
                }
            }
            if let Some(k) = spawn(&mut c, &logs.join(format!("smiley-{alias}.log"))) {
                kids.push(k);
                said.push(format!("the {alias} model"));
            }
        }
    }
    let mut g = Command::new(b.join(format!("bin/nafs-gateway{EXE}")));
    g.arg("--config")
        .arg(b.join("config/nafs-aql.toml"))
        .current_dir(data)
        .env("NAFS_LEARN_DIR", b.join("learn"))
        // Settings → Models downloads into, and chooses from, the folder the engines above load from.
        .env("NAFS_MODELS_DIR", &models);
    if let Some(url) = &store {
        g.env("NAFS_KB_URL", url);
    }
    if port != 8080 {
        g.env("NAFS_BIND", format!("127.0.0.1:{port}"));
    }
    if let Some(k) = spawn(&mut g, &logs.join("gateway.log")) {
        kids.push(k);
        said.push("the gateway".into());
        *STARTED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    }
    said
}

/// How long a process may take to write what it holds (the engines their conversations) when the app quits.
#[cfg(unix)]
const SAVE_LIMIT: Duration = Duration::from_secs(12);

/// Stop what this app started, the newest first: the gateway ends its requests before the store under it goes. The
/// engines between them are asked together, so that they save at the same time.
pub fn stop_all() {
    let mut kids = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(gateway) = kids.last_mut() {
        stop(gateway);
    }
    #[cfg(unix)]
    for k in kids.iter_mut().skip(1) {
        if matches!(k.try_wait(), Ok(None)) {
            ask(k);
        }
    }
    for k in kids.iter_mut().rev() {
        stop(k);
    }
    kids.clear();
}

#[cfg(unix)]
fn ask(k: &Child) -> bool {
    Command::new("kill")
        .arg(k.id().to_string())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Ask a process to end and give it `SAVE_LIMIT` to write what it holds; only then end it. Windows has no such request
/// for a process without a window.
fn stop(k: &mut Child) {
    #[cfg(unix)]
    if matches!(k.try_wait(), Ok(None)) && ask(k) {
        let until = std::time::Instant::now() + SAVE_LIMIT;
        while std::time::Instant::now() < until {
            if matches!(k.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = k.kill();
    let _ = k.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process that ends when asked is given the time to; the store's password is made once and is private.
    #[cfg(unix)]
    #[test]
    fn the_store_is_started_and_asked_to_stop() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("nafs-store-{}", std::process::id()));
        let (bundle, data) = (root.join("app"), root.join("data"));
        std::fs::create_dir_all(bundle.join("bin")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        assert!(start_store(&bundle, &data, &root, &mut vec![]).is_none());
        let bin = bundle.join("bin/surreal");
        std::fs::write(
            &bin,
            "#!/bin/sh\ntrap 'echo bye; exit 0' TERM\necho \"$SURREAL_PASS $*\"\nwhile :; do sleep 0.1; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let log = || std::fs::read_to_string(root.join("surreal.log")).unwrap_or_default();
        let mut seen = vec![];
        for _ in 0..2 {
            let mut kids = vec![];
            let url = start_store(&bundle, &data, &root, &mut kids).unwrap();
            assert!(url.starts_with("http://127.0.0.1:83"), "{url}");
            for _ in 0..100 {
                if log().contains("--bind 127.0.0.1") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            stop(&mut kids[0]);
            assert!(log().contains("bye"), "{}", log());
            seen.push(log().split(' ').next().unwrap_or("").to_string());
        }
        assert!(seen[0].len() == 48 && seen[0] == seen[1], "{seen:?}");
        let secret = data.join("data/runtime/surreal/root.secret");
        assert_eq!(
            std::fs::metadata(secret).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_local_addresses_are_launched() {
        assert_eq!(local_port("http://127.0.0.1:8080"), Some(8080));
        assert_eq!(local_port("http://localhost:9000/"), Some(9000));
        assert_eq!(local_port("http://localhost"), Some(80));
        assert_eq!(local_port("http://10.0.0.5:8080"), None);
        assert_eq!(local_port("https://127.0.0.1:8080"), None);
    }
}
