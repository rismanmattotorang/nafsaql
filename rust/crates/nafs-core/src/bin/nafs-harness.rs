//! `nafs-harness replay <run>` (FR-H6): the model requests of a code-agent run, rebuilt from its record.
use nafs_harness::replay::{replay, Replayed};
use std::io::{Read, Write};
use std::path::Path;

const USAGE: &str = "nafs-harness replay <run> [--step N | --call N] [--db FILE]

Rebuilds every model request of a code-agent run from its record and compares it with the SHA-256 written when
the request was sent.

  <run>      the run's id, a file with the record's lines (or with the answer of
             GET /v1/harness/runs/{id}/rollout), or - to read either from standard input
  --step N   print the request the model saw at step N, byte for byte (the last one, if the step sent several)
  --call N   print the run's N-th request
  --db FILE  the database that holds the record (default: [storage] sqlite_path of NAFS_CONFIG, or of
             config/nafs-aql.toml)

Without --step or --call it lists the requests. It exits with 1 if any of the requests it was asked for differs from
what was sent, and with 2 if the record cannot be replayed.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return;
    }
    match run(&args) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("nafs-harness: {e}");
            std::process::exit(2);
        }
    }
}

fn run(args: &[String]) -> Result<bool, String> {
    let mut args = args.iter();
    if args.next().map(String::as_str) != Some("replay") {
        return Err(format!("the only command is replay\n\n{USAGE}"));
    }
    let (mut source, mut step, mut call, mut db) = (None, None, None, None);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        let number = |v: &String| v.parse::<u32>().map_err(|_| format!("{v} is not a number"));
        match a.as_str() {
            "--step" => step = Some(number(value()?)?),
            "--call" => call = Some(number(value()?)?),
            "--db" => db = Some(value()?.clone()),
            f if f.starts_with("--") => return Err(format!("unknown option {f}")),
            _ if source.is_none() => source = Some(a.as_str()),
            _ => return Err("name one run".into()),
        }
    }
    let source = source.ok_or("name a run, a file or -")?;
    let requests = replay(lines(source, db)?.iter().map(String::as_str))?;
    if step.is_none() && call.is_none() {
        return list(&requests).map_err(|e| e.to_string());
    }
    let r = requests
        .iter()
        .rev()
        .find(|r| step.is_none_or(|s| r.step == s) && call.is_none_or(|c| r.call == c))
        .ok_or("the run sent no such request")?;
    std::io::stdout()
        .write_all(r.body.as_bytes())
        .map_err(|e| e.to_string())?;
    if !r.exact {
        eprintln!("nafs-harness: this is not the request that was sent: its hash differs from the recorded one");
    }
    Ok(r.exact)
}

fn list(requests: &[Replayed]) -> std::io::Result<bool> {
    let mut out = std::io::stdout().lock();
    for r in requests {
        let note = match (r.compacted, r.pruned) {
            (true, _) => " compacted",
            (false, true) => " pruned",
            _ => "",
        };
        writeln!(
            out,
            "step {} call {} {} bytes {}{note}",
            r.step,
            r.call,
            r.body.len(),
            if r.exact { "exact" } else { "DIFFERS" }
        )?;
    }
    let exact = requests.iter().filter(|r| r.exact).count();
    writeln!(out, "{exact} of {} requests exact", requests.len())?;
    Ok(exact == requests.len())
}

fn lines(source: &str, db: Option<String>) -> Result<Vec<String>, String> {
    let text = if source == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| e.to_string())?;
        s
    } else if Path::new(source).is_file() {
        std::fs::read_to_string(source).map_err(|e| format!("{source}: {e}"))?
    } else {
        let id = uuid::Uuid::parse_str(source)
            .map_err(|_| format!("{source} is neither a file nor a run's id"))?;
        let db = match db {
            Some(d) => d,
            None => {
                let config = std::env::var("NAFS_CONFIG")
                    .unwrap_or_else(|_| "config/nafs-aql.toml".to_string());
                nafs_core::config::Config::load(&config)
                    .map_err(|e| e.to_string())?
                    .storage
                    .sqlite_path
            }
        };
        let lines = nafs_memory::sessions::session_lines_at(Path::new(&db), &id.to_string())
            .map_err(|e| format!("{db}: {e}"))?;
        if lines.is_empty() {
            return Err(format!("{db} holds no record of run {id}"));
        }
        return Ok(lines);
    };
    // The gateway's answer holds the lines as `items`.
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
        if let Some(items) = v["items"].as_array() {
            return Ok(items.iter().map(|i| i.to_string()).collect());
        }
    }
    Ok(text.lines().map(String::from).collect())
}
