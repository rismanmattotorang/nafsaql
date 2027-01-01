//! The bundled engine: when the app is installed on its own (the macOS .app carries the gateway and Smiley Core in
//! `Contents/Resources`), it starts them if nothing answers on the gateway's address, and stops what it started
//! when it quits. A gateway already running (from a terminal, launchd or another machine) is used as it is.
//!
//! Models are not bundled (several GB): they are looked for in `<data dir>/models` (or `NAFS_MODELS_DIR`) under the
//! names `scripts/fetch_models.sh` gives them. Without them the gateway still starts and the app says that the
//! models are not running; Learn, Files and the knowledge bases' documents work.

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

/// Start the bundled engine when `base` is a local address nobody answers on. Returns what was started, in words.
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

/// How long the engines may take to save their conversations when the app quits.
#[cfg(unix)]
const SAVE_LIMIT: Duration = Duration::from_secs(12);

/// Stop what this app started. Asked to stop first, so that the engines save the conversations they hold; what is
/// still there after `SAVE_LIMIT` is ended. Windows has no such request for a process without a window.
pub fn stop_all() {
    let mut kids = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(unix)]
    if !kids.is_empty() {
        let ids = kids.iter().map(|k| k.id().to_string());
        let _ = Command::new("kill").arg("-TERM").args(ids).status();
        let until = std::time::Instant::now() + SAVE_LIMIT;
        while std::time::Instant::now() < until
            && kids.iter_mut().any(|k| matches!(k.try_wait(), Ok(None)))
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    for k in kids.iter_mut() {
        let _ = k.kill();
        let _ = k.wait();
    }
    kids.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_addresses_are_launched() {
        assert_eq!(local_port("http://127.0.0.1:8080"), Some(8080));
        assert_eq!(local_port("http://localhost:9000/"), Some(9000));
        assert_eq!(local_port("http://localhost"), Some(80));
        assert_eq!(local_port("http://10.0.0.5:8080"), None);
        assert_eq!(local_port("https://127.0.0.1:8080"), None);
    }
}
