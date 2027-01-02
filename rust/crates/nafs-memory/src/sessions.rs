//! Phase 47 (FR-476): the record of an agent run, one line per event, kept as it happens.
//!
//! Codex appends every session to a JSONL "rollout" file and resumes from it (`codex-rs/rollout/src/recorder.rs`,
//! revision f8cc658, Apache-2.0; the idea, not the code). The lines here are `nafs_harness::session::SessionItem`
//! values; this module only stores and returns them, in order, so a run that was cut off (a crash, a restart)
//! can be continued from what it had already tried. The store does not parse them.
use crate::{st, Store};
use nafs_types::{now_utc, NafsError, Result, Rfc3339Ext};
use rusqlite::params;

pub(crate) const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS agent_session (run_id TEXT NOT NULL, seq INTEGER NOT NULL, at TEXT NOT NULL, line TEXT NOT NULL,
        PRIMARY KEY (run_id, seq));
";

/// Longest line kept (the first line carries the starting files).
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

impl Store {
    /// Append one line to a run's record. Returns its position (0 for the first).
    pub fn append_session_line(&self, run_id: &str, line: &str) -> Result<i64> {
        if line.len() > MAX_LINE_BYTES {
            return Err(NafsError::BadRequest(format!(
                "a session line may be at most {MAX_LINE_BYTES} bytes"
            )));
        }
        let c = self.db();
        let tx = c.unchecked_transaction().map_err(st)?;
        let seq: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq), -1) + 1 FROM agent_session WHERE run_id = ?1",
                params![run_id],
                |r| r.get(0),
            )
            .map_err(st)?;
        tx.execute(
            "INSERT INTO agent_session (run_id, seq, at, line) VALUES (?1, ?2, ?3, ?4)",
            params![run_id, seq, now_utc().to_rfc3339(), line.replace('\n', " ")],
        )
        .map_err(st)?;
        tx.commit().map_err(st)?;
        Ok(seq)
    }

    /// A run's record, in the order it was written. Empty for a run that has none.
    pub fn session_lines(&self, run_id: &str) -> Result<Vec<String>> {
        lines_of(&self.db(), run_id)
    }

    pub fn delete_session(&self, run_id: &str) -> Result<usize> {
        self.db()
            .execute(
                "DELETE FROM agent_session WHERE run_id = ?1",
                params![run_id],
            )
            .map_err(st)
    }

    /// Keep the records of the `keep` runs written to most recently; remove the rest. Returns lines removed.
    pub fn prune_sessions(&self, keep: usize) -> Result<usize> {
        self.db()
            .execute(
                "DELETE FROM agent_session WHERE run_id NOT IN (SELECT run_id FROM agent_session \
                 GROUP BY run_id ORDER BY MAX(at) DESC, MAX(rowid) DESC LIMIT ?1)",
                params![keep as i64],
            )
            .map_err(st)
    }
}

/// A run's record read from the database file without opening it for writing (FR-H6: `nafs-harness replay` while the
/// service runs). Empty for a run that has none.
pub fn session_lines_at(db: &std::path::Path, run_id: &str) -> Result<Vec<String>> {
    let c = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(st)?;
    c.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(st)?;
    lines_of(&c, run_id)
}

fn lines_of(c: &rusqlite::Connection, run_id: &str) -> Result<Vec<String>> {
    let mut q = c
        .prepare("SELECT line FROM agent_session WHERE run_id = ?1 ORDER BY seq")
        .map_err(st)?;
    let rows = q.query_map(params![run_id], |r| r.get(0)).map_err(st)?;
    rows.collect::<std::result::Result<Vec<String>, _>>()
        .map_err(st)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (Store, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("nafs-sessions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        (Store::open(&d.join("m.db"), &d.join("t.jsonl")).unwrap(), d)
    }

    #[test]
    fn lines_come_back_in_order_per_run_and_survive_reopening() {
        let (s, d) = store();
        assert_eq!(
            s.append_session_line("a", "{\"type\":\"meta\"}").unwrap(),
            0
        );
        assert_eq!(s.append_session_line("b", "other run").unwrap(), 0);
        assert_eq!(s.append_session_line("a", "two\nlines").unwrap(), 1);
        drop(s);
        let s = Store::open(&d.join("m.db"), &d.join("t.jsonl")).unwrap();
        assert_eq!(
            s.session_lines("a").unwrap(),
            ["{\"type\":\"meta\"}", "two lines"]
        );
        assert_eq!(
            session_lines_at(&d.join("m.db"), "a").unwrap(),
            s.session_lines("a").unwrap()
        );
        assert_eq!(s.session_lines("none").unwrap(), Vec::<String>::new());
        assert_eq!(s.delete_session("a").unwrap(), 2);
        assert_eq!(s.session_lines("b").unwrap(), ["other run"]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn old_records_are_pruned_and_an_oversized_line_is_refused() {
        let (s, d) = store();
        for run in ["r1", "r2", "r3"] {
            s.append_session_line(run, "x").unwrap();
            s.append_session_line(run, "y").unwrap();
        }
        assert_eq!(s.prune_sessions(2).unwrap(), 2);
        assert!(s.session_lines("r1").unwrap().is_empty());
        assert_eq!(s.session_lines("r3").unwrap().len(), 2);
        assert!(s
            .append_session_line("r3", &"z".repeat(MAX_LINE_BYTES + 1))
            .is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}
