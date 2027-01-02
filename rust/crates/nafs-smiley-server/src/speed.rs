//! What runs on this computer and how fast (Phase 49): the report behind the Speed page, the speculation switch, and the
//! routes of the calibration (`calibrate.rs`).

use crate::calibrate::Calibrator;
use crate::{ask, bad, App, EngineMsg};
use axum::{extract::State, http::StatusCode, response::IntoResponse, response::Response, Json};
use serde_json::{json, Value};
use smiley_core::serve::Engine;
use std::path::Path;
use std::sync::Arc;

/// The processor's name, as the system gives it.
pub fn cpu_name() -> String {
    #[cfg(target_os = "macos")]
    {
        let mut buf = [0u8; 256];
        let mut len = buf.len();
        // SAFETY: the name is a C string, and `len` is the size of the buffer the call may write.
        let r = unsafe {
            libc::sysctlbyname(
                c"machdep.cpu.brand_string".as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r == 0 {
            let s = String::from_utf8_lossy(&buf[..len.min(buf.len())]);
            return s.trim_end_matches('\0').trim().to_string();
        }
    }
    let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    // ARM Linux names no model; the part number tells two processors apart.
    let field = |k: &str| {
        info.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_string())
    };
    field("model name")
        .or_else(|| {
            let (i, p) = (field("CPU implementer")?, field("CPU part")?);
            Some(format!("ARM {i} part {p}"))
        })
        .unwrap_or_else(|| format!("unknown {} processor", std::env::consts::ARCH))
}

/// Cores this process may use: a container's CPU quota and the process's own mask count (FR-E53).
pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Whether the disk of `dir` can take `bytes` more and still keep a tenth of itself, or 5 GB, free.
pub fn room_for(dir: &Path, bytes: u64) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: `statvfs` only writes the structure it is given, and the path is a C string.
        let st = unsafe {
            let mut st: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(path.as_ptr(), &mut st) != 0 {
                return false;
            }
            st
        };
        #[allow(clippy::unnecessary_cast)] // the fields' widths differ between systems
        let (unit, free, all) = (st.f_frsize as u64, st.f_bavail as u64, st.f_blocks as u64);
        let keep = (all.saturating_mul(unit) / 10).min(5 << 30);
        free.saturating_mul(unit) >= bytes.saturating_add(keep)
    }
    #[cfg(not(unix))]
    {
        let _ = (dir, bytes);
        true
    }
}

pub fn report(e: &Engine, cal: &Calibrator) -> Value {
    let (threads, prefill) = e.threads();
    let (plain, draft) = e.gate.costs();
    let ms = |s: Option<f64>| s.map(|s| s * 1e3);
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "weights": e.model_name(),
        "cpu": cpu_name(),
        "cores": cores(),
        "kernels": smiley_core::simd_name(),
        "kernels_note": smiley_core::isa::note(),
        "threads": threads,
        "prefill_threads": prefill,
        "calibrated": cal.in_use(),
        "speculation": {
            "enabled": e.speculate,
            // The gate has drafts on (also while nobody is being answered).
            "drafting": e.speculate && e.gate.allow(),
            "plain_ms_per_token": ms(plain),
            "draft_ms_per_token": ms(draft),
            "stopped": e.gate.closed, "resumed": e.gate.opened,
            "rounds": e.spec_rounds, "drafted": e.spec_drafted, "accepted": e.spec_accepted,
        },
        "forced_tokens": e.jumped,
        "saved": e.disk.as_ref().map(|d| {
            let s = d.stats();
            json!({"conversations": s.files, "bytes": s.bytes, "budget_bytes": s.budget, "written": s.written,
                "restored": s.restored, "positions_restored": s.positions_restored, "rejected": s.rejected,
                "refused": s.refused})
        }),
        "calibration": cal.status(),
    })
}

fn or_error(r: Result<Value, Box<Response>>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(r) => *r,
    }
}

pub async fn get(State(s): State<Arc<App>>) -> Response {
    let speculate = None;
    or_error(ask(&s, |reply| EngineMsg::Speed { speculate, reply }).await)
}

/// `POST /v1/speed {"speculate": true}`: switch drafting while the server runs. The tokens are the same either way.
pub async fn set(State(s): State<Arc<App>>, Json(b): Json<Value>) -> Response {
    let Some(on) = b["speculate"].as_bool() else {
        return bad("speculate must be true or false");
    };
    let speculate = Some(on);
    or_error(ask(&s, |reply| EngineMsg::Speed { speculate, reply }).await)
}

async fn run(s: &App, run: bool) -> Response {
    match ask(s, |reply| EngineMsg::Calibrate { run, reply }).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(why)) => (
            StatusCode::CONFLICT,
            Json(json!({"error": {"message": why, "type": "conflict", "code": 409}})),
        )
            .into_response(),
        Err(r) => *r,
    }
}

pub async fn calibrate(State(s): State<Arc<App>>) -> Response {
    run(&s, true).await
}

pub async fn stop(State(s): State<Arc<App>>) -> Response {
    run(&s, false).await
}

pub async fn calibration(State(s): State<Arc<App>>) -> Response {
    let speculate = None;
    or_error(
        ask(&s, |reply| EngineMsg::Speed { speculate, reply })
            .await
            .map(|v| v["calibration"].clone()),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_machine_has_a_name_and_a_full_disk_has_no_room() {
        assert!(!super::cpu_name().is_empty());
        assert!(super::cores() >= 1);
        let d = std::env::temp_dir();
        assert!(!super::room_for(&d, u64::MAX));
        assert!(!super::room_for(std::path::Path::new("/no/such/dir"), 1));
    }
}
