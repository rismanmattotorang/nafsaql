//! nafs-memory: the Context Manager (FR-003, FR-060, IF-010).
use nafs_types::{now_utc, Rfc3339Ext};
use nafs_types::{ChatReply, DecisionRecord, Message, NafsError, Result, TraceRecord};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use time::Duration;
use uuid::Uuid;

pub mod files;
pub mod persona;
pub mod recall;
pub mod redact;
pub mod sessions;

fn st(e: impl std::fmt::Display) -> NafsError {
    NafsError::Storage(e.to_string())
}

/// Free-text notes from clients are stored clipped (a request may carry up to the 2 MB body limit).
const NOTE_MAX_CHARS: usize = 1000;
fn clip(note: Option<&str>) -> Option<String> {
    note.map(|n| n.chars().take(NOTE_MAX_CHARS).collect())
}

/// The serde name of a unit enum variant (`"fast"`, `"verified"`), or "" for a value that is not a string.
fn summary_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ConversationSummary> {
    let id: String = r.get(0)?;
    let room: Option<String> = r.get(2)?;
    let pinned: i64 = r.get(5)?;
    Ok(ConversationSummary {
        conversation_id: Uuid::parse_str(&id).unwrap_or_default(),
        title: r.get(1)?,
        room_id: room.and_then(|x| Uuid::parse_str(&x).ok()),
        updated_at: r.get(3)?,
        messages: r.get(4)?,
        pinned: pinned != 0,
        snippet: None,
    })
}

/// About `width` characters of `text` on each side of the first case-insensitive hit of `q`, on one line.
fn snippet_around(text: &str, q: &str, width: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    let lower: Vec<char> = flat.to_lowercase().chars().collect();
    let ql: Vec<char> = q.to_lowercase().chars().collect();
    let at = if ql.is_empty() || lower.len() != chars.len() {
        None
    } else {
        (0..lower.len().saturating_sub(ql.len() - 1)).find(|&i| lower[i..].starts_with(&ql))
    };
    let Some(at) = at else {
        return chars.iter().take(width * 2).collect();
    };
    let start = at.saturating_sub(width);
    let end = (at + ql.len() + width).min(chars.len());
    let mut out: String = chars[start..end].iter().collect();
    if start > 0 {
        out.insert(0, '…');
    }
    if end < chars.len() {
        out.push('…');
    }
    out
}

fn enum_name<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub conversation_id: Uuid,
    pub title: String,
    pub room_id: Option<Uuid>,
    pub updated_at: String,
    pub messages: i64,
    /// Pinned chats are listed first (Phase 42).
    #[serde(default)]
    pub pinned: bool,
    /// For a search: the matching words in context, when the match is inside a message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMessage {
    pub role: String,
    pub content: String,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<Value>,
    /// Latest human rating of this reply (+1 / -1), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversation {
    pub conversation_id: Uuid,
    pub title: String,
    pub room_id: Option<Uuid>,
    pub messages: Vec<StoredMessage>,
    #[serde(default)]
    pub training_opt_out: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub room_id: Uuid,
    pub name: String,
    pub profile: String,
    pub conversation_id: Uuid,
    pub created_at: String,
    /// Questions asked in the room so far (user turns).
    #[serde(default)]
    pub questions: i64,
    /// Time of the latest message, or of creation for an empty room (RFC 3339).
    #[serde(default)]
    pub last_activity: String,
}

/// Most rooms one gateway keeps; a guard against unbounded creation, not a product limit.
pub const ROOM_CAP: usize = 500;
/// Longest room name, in characters.
pub const ROOM_NAME_MAX: usize = 80;

/// What a room deletion removed.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct RoomPurge {
    pub messages: i64,
    pub replies: i64,
    pub memory_entries: i64,
}

/// Room names as stored and compared: control characters dropped, runs of whitespace collapsed, trimmed,
/// at most `ROOM_NAME_MAX` characters. Empty means the name was unusable.
pub fn normalize_room_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() || c.is_whitespace())
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    joined
        .chars()
        .take(ROOM_NAME_MAX)
        .collect::<String>()
        .trim()
        .to_string()
}
fn room_key(name: &str) -> String {
    name.to_lowercase()
}
const ROOM_SELECT: &str = "SELECT r.id, r.name, r.profile, r.conversation_id, r.created_at, \
    (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = r.conversation_id AND m.role = 'user'), \
    COALESCE((SELECT MAX(m.created_at) FROM messages m WHERE m.conversation_id = r.conversation_id), r.created_at) \
    FROM rooms r";
fn room_from_row(r: &rusqlite::Row) -> rusqlite::Result<Room> {
    Ok(Room {
        room_id: Uuid::parse_str(&r.get::<_, String>(0)?).unwrap_or_default(),
        name: r.get(1)?,
        profile: r.get(2)?,
        conversation_id: Uuid::parse_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        created_at: r.get(4)?,
        questions: r.get(5)?,
        last_activity: r.get(6)?,
    })
}

/// (mode, wall_ms, escalated, verifier passed, verifier exact) for the alert window.
pub type RecentRow = (String, i64, bool, Option<bool>, bool);
/// (reply_id, conversation_id, created_at, domain, question, answer, verifier)
type MemoryDoc = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    Option<String>,
);

pub struct Store {
    conn: Mutex<Connection>,
    trace: Mutex<Option<std::fs::File>>,
    /// Phase 47 (FR-479): mask keys, tokens and passwords in a turn before the recall memory stores it.
    redact_secrets: std::sync::atomic::AtomicBool,
}

/// FR-R4 (after vLLM Semantic Router's cache polarity guard): two questions that differ by at most two content
/// words, where a negation cue or one side of an antonym pair is on one side only, ask opposite things, and a
/// stored answer to one must not be served for the other ("is caching enabled" / "is caching disabled").
pub fn polarity_conflict(a: &str, b: &str) -> bool {
    const NEGATION: [&str; 7] = ["not", "no", "never", "without", "cannot", "none", "nothing"];
    const ANTONYMS: [(&str, &str); 12] = [
        ("enable", "disable"),
        ("enabled", "disabled"),
        ("on", "off"),
        ("add", "remove"),
        ("allow", "deny"),
        ("start", "stop"),
        ("open", "close"),
        ("true", "false"),
        ("before", "after"),
        ("more", "less"),
        ("increase", "decrease"),
        ("always", "never"),
    ];
    let words = |t: &str| -> std::collections::HashSet<String> {
        t.to_lowercase()
            .replace("n't", " not")
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect()
    };
    let (wa, wb) = (words(a), words(b));
    let diff: Vec<&String> = wa.symmetric_difference(&wb).collect();
    if diff.is_empty() || diff.len() > 4 {
        // Identical, or different questions altogether: polarity is not what separates them.
        return false;
    }
    let only_a: std::collections::HashSet<&str> = wa.difference(&wb).map(String::as_str).collect();
    let only_b: std::collections::HashSet<&str> = wb.difference(&wa).map(String::as_str).collect();
    let negation_one_side = NEGATION
        .iter()
        .any(|n| only_a.contains(n) != only_b.contains(n));
    let antonym_swapped = ANTONYMS.iter().any(|(x, y)| {
        (only_a.contains(x) && only_b.contains(y)) || (only_a.contains(y) && only_b.contains(x))
    });
    negation_one_side || antonym_swapped
}

impl Store {
    /// The connection. A panic while a guard was held must not turn every later request into a panic too: the
    /// guard is recovered (statements are atomic in SQLite and multi-statement updates run in a transaction).
    fn db(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn trace_file(&self) -> MutexGuard<'_, Option<std::fs::File>> {
        self.trace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(db_path: &Path, trace_path: &Path) -> Result<Self> {
        if let Some(p) = db_path.parent() {
            std::fs::create_dir_all(p).map_err(st)?;
        }
        if let Some(p) = trace_path.parent() {
            std::fs::create_dir_all(p).map_err(st)?;
        }
        let conn = Connection::open(db_path).map_err(st)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(st)?;
        conn.execute_batch(r#"
            PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS conversations (id TEXT PRIMARY KEY, title TEXT NOT NULL, room_id TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS messages (id INTEGER PRIMARY KEY AUTOINCREMENT, conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                role TEXT NOT NULL, content TEXT NOT NULL, reply_id TEXT, created_at TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS replies (id TEXT PRIMARY KEY, conversation_id TEXT, created_at TEXT NOT NULL, domain TEXT, mode TEXT, assurance TEXT,
                escalated INTEGER, wall_ms INTEGER, ttft_ms INTEGER, rule TEXT, backend TEXT, audit INTEGER, ephemeral INTEGER DEFAULT 0, json TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS decisions (id TEXT PRIMARY KEY, created_at TEXT NOT NULL, json TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS rooms (id TEXT PRIMARY KEY, name TEXT NOT NULL, profile TEXT NOT NULL, conversation_id TEXT NOT NULL, created_at TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS runs (id TEXT PRIMARY KEY, kind TEXT NOT NULL, created_at TEXT NOT NULL, status TEXT NOT NULL, json TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS audits (id TEXT PRIMARY KEY, decision_id TEXT NOT NULL, created_at TEXT NOT NULL, status TEXT NOT NULL,
                domain TEXT NOT NULL, request_json TEXT NOT NULL, kept_answer TEXT NOT NULL, kept_assurance TEXT, e1_hat REAL, features_json TEXT,
                slow_answer TEXT, kept_correct INTEGER, slow_correct INTEGER, agreement REAL, judge_v REAL, wall_ms INTEGER, completed_at TEXT, error TEXT);
            CREATE INDEX IF NOT EXISTS idx_audits_status ON audits(status, created_at);
            CREATE INDEX IF NOT EXISTS idx_messages_conv ON messages(conversation_id);
            CREATE INDEX IF NOT EXISTS idx_replies_created ON replies(created_at);
            CREATE TABLE IF NOT EXISTS feedback (id INTEGER PRIMARY KEY AUTOINCREMENT, reply_id TEXT NOT NULL, created_at TEXT NOT NULL, rating INTEGER NOT NULL, note TEXT);
            CREATE INDEX IF NOT EXISTS idx_feedback_reply ON feedback(reply_id);
            CREATE TABLE IF NOT EXISTS reviews (reply_id TEXT PRIMARY KEY, decision TEXT NOT NULL, reviewer TEXT NOT NULL, note TEXT, created_at TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS memory_index (reply_id TEXT PRIMARY KEY, conversation_id TEXT, created_at TEXT NOT NULL, domain TEXT, question TEXT NOT NULL, answer TEXT NOT NULL, verifier TEXT);
            CREATE TABLE IF NOT EXISTS preferences (id TEXT PRIMARY KEY, created_at TEXT NOT NULL, domain TEXT, prompt TEXT NOT NULL, fast_reply_id TEXT NOT NULL, slow_reply_id TEXT NOT NULL,
                preferred TEXT NOT NULL, fast_wall_ms INTEGER, slow_wall_ms INTEGER, note TEXT);
            CREATE INDEX IF NOT EXISTS idx_replies_conv ON replies(conversation_id);
            CREATE INDEX IF NOT EXISTS idx_decisions_created ON decisions(created_at);
            CREATE INDEX IF NOT EXISTS idx_audits_decision ON audits(decision_id);
            CREATE INDEX IF NOT EXISTS idx_memory_conv ON memory_index(conversation_id);
            CREATE INDEX IF NOT EXISTS idx_prefs_fast ON preferences(fast_reply_id);
            CREATE INDEX IF NOT EXISTS idx_prefs_slow ON preferences(slow_reply_id);
        "#).map_err(st)?;
        conn.execute_batch(recall::SCHEMA).map_err(st)?;
        conn.execute_batch(files::SCHEMA).map_err(st)?;
        conn.execute_batch(persona::SCHEMA).map_err(st)?;
        conn.execute_batch(sessions::SCHEMA).map_err(st)?;
        files::migrate(&conn)?;
        // Migration: per-conversation training opt-out (SR-004).
        let has_opt: bool = conn
            .prepare(
                "SELECT 1 FROM pragma_table_info('conversations') WHERE name='training_opt_out'",
            )
            .and_then(|mut q| q.exists([]))
            .map_err(st)?;
        if !has_opt {
            conn.execute_batch(
                "ALTER TABLE conversations ADD COLUMN training_opt_out INTEGER NOT NULL DEFAULT 0;",
            )
            .map_err(st)?;
        }
        // Learn progress (Phase 43): one row per lesson, shared by the Web and Desktop apps.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS learn_progress (lesson TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at TEXT NOT NULL);",
        )
        .map_err(st)?;
        // Migration: pinned chats (Phase 42).
        let has_pin: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('conversations') WHERE name='pinned'")
            .and_then(|mut q| q.exists([]))
            .map_err(st)?;
        if !has_pin {
            conn.execute_batch(
                "ALTER TABLE conversations ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;",
            )
            .map_err(st)?;
        }
        let trace = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(trace_path)
            .map_err(st)?;
        // Conversations and the trace are private to the service user (the files are created with the umask).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [db_path, trace_path] {
                let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
            }
        }
        Ok(Self {
            conn: Mutex::new(conn),
            trace: Mutex::new(Some(trace)),
            redact_secrets: std::sync::atomic::AtomicBool::new(true),
        })
    }

    pub fn ensure_conversation(
        &self,
        id: Option<Uuid>,
        title_hint: &str,
        room_id: Option<Uuid>,
    ) -> Result<Uuid> {
        let now = now_utc().to_rfc3339();
        let c = self.db();
        if let Some(id) = id {
            let exists: Option<String> = c
                .query_row(
                    "SELECT id FROM conversations WHERE id=?1",
                    params![id.to_string()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(st)?;
            if exists.is_some() {
                return Ok(id);
            }
        }
        let id = id.unwrap_or_else(Uuid::new_v4);
        let title: String = title_hint
            .chars()
            .take(60)
            .collect::<String>()
            .trim()
            .to_string();
        c.execute("INSERT INTO conversations (id,title,room_id,created_at,updated_at) VALUES (?1,?2,?3,?4,?4)",
            params![id.to_string(), if title.is_empty() { "New conversation".to_string() } else { title }, room_id.map(|r| r.to_string()), now]).map_err(st)?;
        Ok(id)
    }

    pub fn append_message(
        &self,
        conv: Uuid,
        role: &str,
        content: &str,
        reply_id: Option<Uuid>,
    ) -> Result<()> {
        let now = now_utc().to_rfc3339();
        let c = self.db();
        let tx = c.unchecked_transaction().map_err(st)?;
        tx.execute("INSERT INTO messages (conversation_id,role,content,reply_id,created_at) VALUES (?1,?2,?3,?4,?5)",
            params![conv.to_string(), role, content, reply_id.map(|r| r.to_string()), now]).map_err(st)?;
        tx.execute(
            "UPDATE conversations SET updated_at=?2 WHERE id=?1",
            params![conv.to_string(), now],
        )
        .map_err(st)?;
        tx.commit().map_err(st)
    }

    pub fn history(&self, conv: Uuid) -> Result<Vec<Message>> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT role, content FROM messages WHERE conversation_id=?1 ORDER BY id")
            .map_err(st)?;
        let rows = s
            .query_map(params![conv.to_string()], |r| {
                Ok(Message {
                    role: r.get(0)?,
                    content: r.get(1)?,
                })
            })
            .map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    pub fn list_conversations(&self, limit: i64) -> Result<Vec<ConversationSummary>> {
        let c = self.db();
        let mut s = c.prepare("SELECT c.id, c.title, c.room_id, c.updated_at, (SELECT COUNT(*) FROM messages m WHERE m.conversation_id=c.id), c.pinned FROM conversations c WHERE c.room_id IS NULL ORDER BY c.pinned DESC, c.updated_at DESC LIMIT ?1").map_err(st)?;
        let rows = s.query_map(params![limit], summary_row).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    /// Chats whose title or messages contain `q` (case-insensitive), newest first, pinned first.
    /// A match inside a message carries a short snippet around the first hit.
    pub fn search_conversations(&self, q: &str, limit: i64) -> Result<Vec<ConversationSummary>> {
        let q = q.trim();
        if q.is_empty() {
            return self.list_conversations(limit);
        }
        let like = format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let c = self.db();
        let mut s = c.prepare("SELECT c.id, c.title, c.room_id, c.updated_at, (SELECT COUNT(*) FROM messages m WHERE m.conversation_id=c.id), c.pinned,
                (SELECT m.content FROM messages m WHERE m.conversation_id=c.id AND m.content LIKE ?1 ESCAPE '\\' ORDER BY m.id LIMIT 1)
            FROM conversations c WHERE c.room_id IS NULL AND (c.title LIKE ?1 ESCAPE '\\'
                OR EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id=c.id AND m.content LIKE ?1 ESCAPE '\\'))
            ORDER BY c.pinned DESC, c.updated_at DESC LIMIT ?2").map_err(st)?;
        let rows = s
            .query_map(params![like, limit], |r| {
                let mut sum = summary_row(r)?;
                let hit: Option<String> = r.get(6)?;
                sum.snippet = hit.map(|t| snippet_around(&t, q, 60));
                Ok(sum)
            })
            .map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    /// Learn progress for every lesson: `{lesson: {..., "updated_at": ...}}`.
    pub fn learn_progress(&self) -> Result<serde_json::Map<String, Value>> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT lesson, json, updated_at FROM learn_progress")
            .map_err(st)?;
        let rows = s
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(st)?;
        let mut out = serde_json::Map::new();
        for row in rows {
            let (id, j, at) = row.map_err(st)?;
            let mut v: Value = serde_json::from_str(&j).unwrap_or_else(|_| json!({}));
            if let Some(o) = v.as_object_mut() {
                o.insert("updated_at".into(), Value::String(at));
            }
            out.insert(id, v);
        }
        Ok(out)
    }

    /// Store one lesson's progress (an object, at most 64 KB once serialised).
    pub fn set_learn_progress(&self, lesson: &str, progress: &Value) -> Result<()> {
        if !progress.is_object() {
            return Err(NafsError::BadRequest("progress must be an object".into()));
        }
        let mut p = progress.clone();
        if let Some(o) = p.as_object_mut() {
            o.remove("updated_at");
        }
        let j = p.to_string();
        if j.len() > 64 * 1024 {
            return Err(NafsError::BadRequest("progress is too large".into()));
        }
        self.db()
            .execute(
                "INSERT INTO learn_progress (lesson, json, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(lesson) DO UPDATE SET json=?2, updated_at=?3",
                params![lesson, j, now_utc().to_rfc3339()],
            )
            .map_err(st)?;
        Ok(())
    }

    pub fn set_pinned(&self, conv: Uuid, pinned: bool) -> Result<()> {
        let n = self
            .conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE conversations SET pinned=?2 WHERE id=?1",
                params![conv.to_string(), pinned as i64],
            )
            .map_err(st)?;
        if n == 0 {
            return Err(NafsError::NotFound(format!("conversation {conv}")));
        }
        Ok(())
    }

    pub fn get_conversation(&self, id: Uuid) -> Result<Conversation> {
        let c = self.db();
        let (title, room, opt): (String, Option<String>, i64) = c
            .query_row(
                "SELECT title, room_id, training_opt_out FROM conversations WHERE id=?1",
                params![id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(st)?
            .ok_or_else(|| NafsError::NotFound(format!("conversation {id}")))?;
        let mut s = c.prepare("SELECT m.role, m.content, m.created_at, r.json, (SELECT f.rating FROM feedback f WHERE f.reply_id = m.reply_id ORDER BY f.id DESC LIMIT 1) FROM messages m LEFT JOIN replies r ON r.id = m.reply_id WHERE m.conversation_id=?1 ORDER BY m.id").map_err(st)?;
        let rows = s
            .query_map(params![id.to_string()], |r| {
                let j: Option<String> = r.get(3)?;
                Ok(StoredMessage {
                    role: r.get(0)?,
                    content: r.get(1)?,
                    created_at: r.get(2)?,
                    reply: j.and_then(|x| serde_json::from_str(&x).ok()),
                    feedback: r.get(4)?,
                })
            })
            .map_err(st)?;
        let messages = rows
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(st)?;
        Ok(Conversation {
            conversation_id: id,
            title,
            room_id: room.and_then(|x| Uuid::parse_str(&x).ok()),
            messages,
            training_opt_out: opt != 0,
        })
    }

    /// Phase 35: keep the first `keep` messages of a conversation and delete the rest, with the replies those
    /// messages point at. This is what "edit and send again" and "write the answer again" do: the conversation goes
    /// back to the point before the message, and continues from there. Returns the number of messages removed. A
    /// room's conversation is shared by several people and is never rewound.
    pub fn rewind_conversation(&self, id: Uuid, keep: usize) -> Result<usize> {
        self.rewindable(id)?;
        let c = self.db();
        let tx = c.unchecked_transaction().map_err(st)?;
        let n = Self::rewind_tx(&tx, id, keep)?;
        tx.commit().map_err(st)?;
        Ok(n)
    }

    /// Whether a conversation may be rewound: it exists and is not a room's. Asked before an answer is generated,
    /// so that a request that cannot be honoured is refused before any work is done.
    pub fn rewindable(&self, id: Uuid) -> Result<()> {
        let in_room: bool = self
            .db()
            .query_row(
                "SELECT room_id IS NOT NULL FROM conversations WHERE id=?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(st)?
            .ok_or_else(|| NafsError::NotFound(format!("conversation {id}")))?;
        if in_room {
            return Err(NafsError::BadRequest(
                "a room's conversation cannot be rewound".into(),
            ));
        }
        Ok(())
    }

    /// The rewind itself. Everything a removed reply left elsewhere goes with it (its routing decision and audit,
    /// feedback, reviews, preference pairs, its entry in the memory of checked answers), and so does what the
    /// removed turns left in the recall memory: an edited question must not be recalled in its old wording.
    fn rewind_tx(tx: &rusqlite::Transaction, id: Uuid, keep: usize) -> Result<usize> {
        let conv = id.to_string();
        // The first message to go: the one after the `keep` oldest.
        let first: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, created_at FROM messages WHERE conversation_id=?1 ORDER BY id LIMIT 1 OFFSET ?2",
                params![conv, keep as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(st)?;
        let Some((first, since)) = first else {
            return Ok(0);
        };
        let replies: Vec<(String, String)> = {
            let mut s = tx
                .prepare("SELECT id, json FROM replies WHERE id IN (SELECT reply_id FROM messages WHERE conversation_id=?1 AND id>=?2 AND reply_id IS NOT NULL)")
                .map_err(st)?;
            let it = s
                .query_map(params![conv, first], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(st)?;
            it.collect::<std::result::Result<Vec<_>, _>>().map_err(st)?
        };
        for (rid, json) in &replies {
            Self::purge_reply_tx(tx, rid, json)?;
            tx.execute("DELETE FROM replies WHERE id=?1", params![rid])
                .map_err(st)?;
        }
        // Recall entries carry no reply: the turns and windows written since the first removed message go.
        let forgotten = tx
            .execute(
                "DELETE FROM episodes WHERE conversation_id=?1 AND created_at>=?2",
                params![conv, since],
            )
            .map_err(st)?;
        Self::persona_forget_tx(tx, forgotten)?;
        let n = tx
            .execute(
                "DELETE FROM messages WHERE conversation_id=?1 AND id>=?2",
                params![conv, first],
            )
            .map_err(st)?;
        Ok(n)
    }

    /// Store one finished turn: the question and its answer, in one transaction. With `rewind`, the conversation
    /// first goes back to its first `rewind` messages in the same transaction, so that an answer that was never
    /// produced (the model was down, the person pressed Stop) costs nothing that was stored before.
    pub fn append_turn(
        &self,
        conv: Uuid,
        rewind: Option<usize>,
        user: &str,
        assistant: &str,
        reply_id: Uuid,
    ) -> Result<()> {
        let now = now_utc().to_rfc3339();
        let c = self.db();
        let tx = c.unchecked_transaction().map_err(st)?;
        if let Some(keep) = rewind {
            Self::rewind_tx(&tx, conv, keep)?;
        }
        tx.execute(
            "INSERT INTO messages (conversation_id,role,content,reply_id,created_at) VALUES (?1,'user',?2,NULL,?3)",
            params![conv.to_string(), user, now],
        )
        .map_err(st)?;
        tx.execute(
            "INSERT INTO messages (conversation_id,role,content,reply_id,created_at) VALUES (?1,'assistant',?2,?3,?4)",
            params![conv.to_string(), assistant, reply_id.to_string(), now],
        )
        .map_err(st)?;
        tx.execute(
            "UPDATE conversations SET updated_at=?2 WHERE id=?1",
            params![conv.to_string(), now],
        )
        .map_err(st)?;
        tx.commit().map_err(st)
    }

    pub fn rename_conversation(&self, id: Uuid, title: &str) -> Result<()> {
        self.db()
            .execute(
                "UPDATE conversations SET title=?2 WHERE id=?1",
                params![id.to_string(), title],
            )
            .map_err(st)?;
        Ok(())
    }
    /// Delete a conversation and everything that holds its content (replies, decisions, audits, feedback,
    /// reviews, preference trials, retrieval memory). A room's conversation is deleted with the room.
    pub fn delete_conversation(&self, id: Uuid) -> Result<()> {
        let in_room: bool = self
            .db()
            .query_row(
                "SELECT room_id IS NOT NULL FROM conversations WHERE id=?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if in_room {
            return Err(NafsError::BadRequest(
                "this conversation belongs to a room: delete the room instead".into(),
            ));
        }
        self.purge_conversation_data(id, true).map(|_| ())
    }

    /// `ephemeral` column: 0 persisted, 1 ephemeral (API, Both trials), 2 lab traffic (evaluation, load tests).
    pub fn save_reply(&self, reply: &ChatReply, ephemeral: bool, lab: bool) -> Result<()> {
        let tag: i64 = if lab { 2 } else { ephemeral as i64 };
        let json = serde_json::to_string(reply).map_err(st)?;
        let decision = serde_json::to_string(&reply.decision).map_err(st)?;
        let now = now_utc().to_rfc3339();
        let c = self.db();
        let tx = c.unchecked_transaction().map_err(st)?;
        tx.execute("INSERT OR REPLACE INTO replies (id,conversation_id,created_at,domain,mode,assurance,escalated,wall_ms,ttft_ms,rule,backend,audit,ephemeral,json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![reply.reply_id.to_string(), reply.conversation_id.map(|x| x.to_string()), now, reply.domain.as_str(),
                enum_name(&reply.reasoning_mode), enum_name(&reply.assurance),
                reply.decision.escalate as i64, reply.usage.wall_ms as i64, reply.usage.ttft_ms.map(|x| x as i64), enum_name(&reply.decision.rule),
                reply.decision.backend, reply.decision.audit as i64, tag, json]).map_err(st)?;
        tx.execute(
            "INSERT OR REPLACE INTO decisions (id,created_at,json) VALUES (?1,?2,?3)",
            params![reply.decision.decision_id.to_string(), now, decision],
        )
        .map_err(st)?;
        tx.commit().map_err(st)
    }

    /// Phase 38: a stored reply with the question it answered (the user message just before it in its conversation),
    /// for building a reasoning-cache entry from it.
    pub fn reply_with_question(&self, id: &str) -> Result<Value> {
        let c = self.db();
        let (json, conv): (String, Option<String>) = c
            .query_row(
                "SELECT json, conversation_id FROM replies WHERE id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(st)?
            .ok_or_else(|| NafsError::NotFound(format!("reply {id}")))?;
        let reply: Value = serde_json::from_str(&json).map_err(st)?;
        let question: Option<String> = match conv {
            Some(cv) => c
                .query_row(
                    "SELECT content FROM messages WHERE conversation_id=?1 AND role='user' AND id < (SELECT id FROM messages WHERE reply_id=?2) ORDER BY id DESC LIMIT 1",
                    params![cv, id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(st)?,
            None => None,
        };
        let question = question.ok_or_else(|| {
            NafsError::BadRequest(format!(
                "reply {id} has no stored question (it was private)"
            ))
        })?;
        Ok(serde_json::json!({
            "question": question,
            "answer": reply["message"]["content"],
            "reasoning": reply["reasoning"],
            "domain": reply["domain"],
        }))
    }

    pub fn get_decision(&self, id: Uuid) -> Result<DecisionRecord> {
        let c = self.db();
        let j: String = c
            .query_row(
                "SELECT json FROM decisions WHERE id=?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(st)?
            .ok_or_else(|| NafsError::NotFound(format!("decision {id}")))?;
        serde_json::from_str(&j).map_err(st)
    }

    /// Per-domain aggregates for the self-model and the dashboard (FR-041). Unaudited domains are "unmeasured".
    pub fn reply_stats(&self) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare("SELECT domain, COUNT(*), SUM(escalated), SUM(assurance='verified'), SUM(assurance='consensus'), SUM(assurance='abstained'), AVG(wall_ms), AVG(ttft_ms), SUM(audit), SUM(ephemeral > 0) FROM replies GROUP BY domain ORDER BY COUNT(*) DESC").map_err(st)?;
        let rows = s.query_map([], |r| {
            let n: i64 = r.get(1)?; let slow: i64 = r.get::<_, Option<i64>>(2)?.unwrap_or(0);
            Ok(serde_json::json!({"domain": r.get::<_, String>(0)?, "n": n, "escalation_rate": if n>0 { slow as f64 / n as f64 } else { 0.0 },
                "verified": r.get::<_, Option<i64>>(3)?.unwrap_or(0), "consensus": r.get::<_, Option<i64>>(4)?.unwrap_or(0), "abstained": r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                "mean_wall_ms": r.get::<_, Option<f64>>(6)?, "mean_ttft_ms": r.get::<_, Option<f64>>(7)?, "n_audit": r.get::<_, Option<i64>>(8)?.unwrap_or(0), "n_eval": r.get::<_, Option<i64>>(9)?.unwrap_or(0)}))
        }).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    pub fn recent_replies(&self, limit: i64) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare("SELECT created_at, domain, mode, assurance, wall_ms, ttft_ms, rule, backend FROM replies ORDER BY created_at DESC LIMIT ?1").map_err(st)?;
        let rows = s.query_map(params![limit], |r| Ok(serde_json::json!({"created_at": r.get::<_, String>(0)?, "domain": r.get::<_, Option<String>>(1)?, "mode": r.get::<_, Option<String>>(2)?,
            "assurance": r.get::<_, Option<String>>(3)?, "wall_ms": r.get::<_, Option<i64>>(4)?, "ttft_ms": r.get::<_, Option<i64>>(5)?, "rule": r.get::<_, Option<String>>(6)?, "backend": r.get::<_, Option<String>>(7)?}))).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    /// Create a room. The name is normalised, must be non-empty and, compared without case, unused; the check
    /// and the insert happen under one lock, so two simultaneous creates cannot both win.
    pub fn create_room(&self, name: &str, profile: &str) -> Result<Room> {
        let name = normalize_room_name(name);
        if name.is_empty() {
            return Err(NafsError::BadRequest("room name required".into()));
        }
        let id = Uuid::new_v4();
        let conv = Uuid::new_v4();
        let now = now_utc().to_rfc3339();
        let mut c = self.db();
        let names: Vec<String> = {
            let mut s = c.prepare("SELECT name FROM rooms").map_err(st)?;
            let rows = s.query_map([], |r| r.get::<_, String>(0)).map_err(st)?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(st)?
        };
        if names.len() >= ROOM_CAP {
            return Err(NafsError::BadRequest(format!(
                "room limit reached ({ROOM_CAP}); delete rooms you no longer need"
            )));
        }
        if names.iter().any(|n| room_key(n) == room_key(&name)) {
            return Err(NafsError::Conflict(format!(
                "a room named '{name}' already exists"
            )));
        }
        let title: String = format!("Room: {name}").chars().take(60).collect();
        let tx = c.transaction().map_err(st)?;
        tx.execute("INSERT INTO conversations (id,title,room_id,created_at,updated_at) VALUES (?1,?2,?3,?4,?4)",
            params![conv.to_string(), title, id.to_string(), now]).map_err(st)?;
        tx.execute("INSERT INTO rooms (id,name,profile,conversation_id,created_at) VALUES (?1,?2,?3,?4,?5)",
            params![id.to_string(), name, profile, conv.to_string(), now]).map_err(st)?;
        tx.commit().map_err(st)?;
        Ok(Room {
            room_id: id,
            name,
            profile: profile.into(),
            conversation_id: conv,
            created_at: now.clone(),
            questions: 0,
            last_activity: now,
        })
    }
    /// Rename a room under the same rules as creation (a name equal to its own, ignoring case, is allowed).
    pub fn rename_room(&self, id: Uuid, name: &str) -> Result<Room> {
        let name = normalize_room_name(name);
        if name.is_empty() {
            return Err(NafsError::BadRequest("room name required".into()));
        }
        let mut c = self.db();
        let rows: Vec<(String, String)> = {
            let mut s = c.prepare("SELECT id, name FROM rooms").map_err(st)?;
            let it = s
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(st)?;
            it.collect::<std::result::Result<Vec<_>, _>>().map_err(st)?
        };
        if !rows.iter().any(|(rid, _)| *rid == id.to_string()) {
            return Err(NafsError::NotFound(format!("room {id}")));
        }
        if rows
            .iter()
            .any(|(rid, n)| *rid != id.to_string() && room_key(n) == room_key(&name))
        {
            return Err(NafsError::Conflict(format!(
                "a room named '{name}' already exists"
            )));
        }
        let title: String = format!("Room: {name}").chars().take(60).collect();
        let tx = c.transaction().map_err(st)?;
        tx.execute(
            "UPDATE rooms SET name=?2 WHERE id=?1",
            params![id.to_string(), name],
        )
        .map_err(st)?;
        tx.execute(
            "UPDATE conversations SET title=?2 WHERE room_id=?1",
            params![id.to_string(), title],
        )
        .map_err(st)?;
        tx.commit().map_err(st)?;
        drop(c);
        self.get_room(id)
    }
    /// Messages stored for a conversation (a room's history cursor).
    pub fn message_count(&self, conv: Uuid) -> Result<i64> {
        self.db()
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE conversation_id=?1",
                params![conv.to_string()],
                |r| r.get(0),
            )
            .map_err(st)
    }
    /// All rooms, most recently active first.
    pub fn list_rooms(&self) -> Result<Vec<Room>> {
        let c = self.db();
        let mut s = c
            .prepare(&format!("{ROOM_SELECT} ORDER BY 7 DESC, r.created_at DESC"))
            .map_err(st)?;
        let rows = s.query_map([], room_from_row).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }
    pub fn get_room(&self, id: Uuid) -> Result<Room> {
        let c = self.db();
        c.query_row(
            &format!("{ROOM_SELECT} WHERE r.id = ?1"),
            params![id.to_string()],
            room_from_row,
        )
        .optional()
        .map_err(st)?
        .ok_or_else(|| NafsError::NotFound(format!("room {id}")))
    }
    /// Delete a room for good: the room, its conversation and messages, and every ledger row that holds its
    /// content (replies, decisions, audits, feedback, reviews, preference trials, retrieval memory), in one
    /// transaction. The trace file keeps no message content and is append-only, so it is left as it is.
    pub fn delete_room(&self, id: Uuid) -> Result<RoomPurge> {
        let room = self.get_room(id)?;
        let mut c = self.db();
        let tx = c.transaction().map_err(st)?;
        let report = Self::purge_tx(&tx, room.conversation_id, true)?;
        let gone = tx
            .execute("DELETE FROM rooms WHERE id=?1", params![id.to_string()])
            .map_err(st)?;
        if gone == 0 {
            return Err(NafsError::NotFound(format!("room {id}")));
        }
        tx.commit().map_err(st)?;
        Ok(report)
    }
    /// Phase 40 (spec FR-PH-25): the personal harness was written from the episodes; when any of them is deleted
    /// the program goes too, in the same transaction, and is built again from what remains.
    pub(crate) fn persona_forget_tx(c: &Connection, episodes_deleted: usize) -> Result<()> {
        if episodes_deleted > 0 {
            c.execute("DELETE FROM persona", []).map_err(st)?;
        }
        Ok(())
    }

    /// Remove a conversation's ledger rows; with `with_conversation` also the conversation and its messages.
    /// Safe to call again (a turn that finished after its room was deleted leaves a reply behind).
    pub fn purge_conversation_data(
        &self,
        conv: Uuid,
        with_conversation: bool,
    ) -> Result<RoomPurge> {
        let mut c = self.db();
        let tx = c.transaction().map_err(st)?;
        let report = Self::purge_tx(&tx, conv, with_conversation)?;
        tx.commit().map_err(st)?;
        Ok(report)
    }
    /// Delete what one reply left outside the `replies` table: its routing decision and audit, feedback, reviews,
    /// preference pairs and its entry in the memory of checked answers. Returns the memory entries removed.
    fn purge_reply_tx(tx: &rusqlite::Transaction, rid: &str, json: &str) -> Result<i64> {
        let v: Value = serde_json::from_str(json).unwrap_or(Value::Null);
        let did = v["decision"]["decision_id"]
            .as_str()
            .or_else(|| v["decision_id"].as_str())
            .map(str::to_string);
        if let Some(d) = did {
            tx.execute("DELETE FROM audits WHERE decision_id=?1", params![d])
                .map_err(st)?;
            tx.execute("DELETE FROM decisions WHERE id=?1", params![d])
                .map_err(st)?;
        }
        tx.execute("DELETE FROM feedback WHERE reply_id=?1", params![rid])
            .map_err(st)?;
        tx.execute("DELETE FROM reviews WHERE reply_id=?1", params![rid])
            .map_err(st)?;
        tx.execute(
            "DELETE FROM preferences WHERE fast_reply_id=?1 OR slow_reply_id=?1",
            params![rid],
        )
        .map_err(st)?;
        Ok(tx
            .execute("DELETE FROM memory_index WHERE reply_id=?1", params![rid])
            .map_err(st)? as i64)
    }
    fn purge_tx(
        tx: &rusqlite::Transaction,
        conv: Uuid,
        with_conversation: bool,
    ) -> Result<RoomPurge> {
        let conv_s = conv.to_string();
        let replies: Vec<(String, String)> = {
            let mut s = tx
                .prepare("SELECT id, json FROM replies WHERE conversation_id=?1")
                .map_err(st)?;
            let it = s
                .query_map(params![conv_s], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(st)?;
            it.collect::<std::result::Result<Vec<_>, _>>().map_err(st)?
        };
        let mut report = RoomPurge::default();
        for (rid, json) in &replies {
            report.memory_entries += Self::purge_reply_tx(tx, rid, json)?;
        }
        report.memory_entries += tx
            .execute(
                "DELETE FROM memory_index WHERE conversation_id=?1",
                params![conv_s],
            )
            .map_err(st)? as i64;
        report.replies = tx
            .execute(
                "DELETE FROM replies WHERE conversation_id=?1",
                params![conv_s],
            )
            .map_err(st)? as i64;
        // What the conversation left in the recall memory (turns and windows) goes with it.
        let forgotten = tx
            .execute(
                "DELETE FROM episodes WHERE conversation_id=?1",
                params![conv_s],
            )
            .map_err(st)?;
        Self::persona_forget_tx(tx, forgotten)?;
        if with_conversation {
            report.messages = tx
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE conversation_id=?1",
                    params![conv_s],
                    |r| r.get(0),
                )
                .map_err(st)?;
            tx.execute("DELETE FROM conversations WHERE id=?1", params![conv_s])
                .map_err(st)?;
        }
        Ok(report)
    }

    pub fn save_run(&self, kind: &str, id: Uuid, status: &str, json: &Value) -> Result<()> {
        self.db().execute("INSERT INTO runs (id,kind,created_at,status,json) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET status=?4, json=?5",
            params![id.to_string(), kind, now_utc().to_rfc3339(), status, json.to_string()]).map_err(st)?;
        Ok(())
    }
    /// Keep the newest `keep` runs of one kind and delete the older ones. Returns how many were deleted.
    pub fn prune_runs(&self, kind: &str, keep: i64) -> Result<usize> {
        self.db()
            .execute(
                "DELETE FROM runs WHERE kind=?1 AND id NOT IN (SELECT id FROM runs WHERE kind=?1 ORDER BY created_at DESC LIMIT ?2)",
                params![kind, keep.max(0)],
            )
            .map_err(st)
    }
    pub fn get_run(&self, id: Uuid) -> Result<Value> {
        let c = self.db();
        let j: String = c
            .query_row(
                "SELECT json FROM runs WHERE id=?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(st)?
            .ok_or_else(|| NafsError::NotFound(format!("run {id}")))?;
        serde_json::from_str(&j).map_err(st)
    }
    pub fn list_runs(&self, kind: &str, limit: i64) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT json FROM runs WHERE kind=?1 ORDER BY created_at DESC LIMIT ?2")
            .map_err(st)?;
        let rows = s
            .query_map(params![kind, limit], |r| r.get::<_, String>(0))
            .map_err(st)?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|j| serde_json::from_str(&j).ok())
            .collect())
    }

    // ---------------- Audit stream (FR-040) and self-model (Prop. 5, FR-041) ----------------

    /// Queue an audit of a kept (fast-path) reply: System 2 will re-answer it offline, draft-blind.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_audit(
        &self,
        decision_id: Uuid,
        domain: &str,
        request: &Value,
        kept_answer: &str,
        kept_assurance: &str,
        e1_hat: f32,
        features: &Value,
    ) -> Result<Uuid> {
        let id = Uuid::new_v4();
        self.db().execute(
            "INSERT INTO audits (id,decision_id,created_at,status,domain,request_json,kept_answer,kept_assurance,e1_hat,features_json) VALUES (?1,?2,?3,'pending',?4,?5,?6,?7,?8,?9)",
            params![id.to_string(), decision_id.to_string(), now_utc().to_rfc3339(), domain, request.to_string(), kept_answer, kept_assurance, e1_hat as f64, features.to_string()],
        ).map_err(st)?;
        Ok(id)
    }
    /// Oldest pending audit: (id, request JSON, kept answer).
    pub fn next_pending_audit(&self) -> Result<Option<(Uuid, Value, String)>> {
        let c = self.db();
        let row: Option<(String, String, String)> = c
            .query_row("SELECT id, request_json, kept_answer FROM audits WHERE status='pending' ORDER BY created_at LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()
            .map_err(st)?;
        Ok(row.map(|(id, rq, k)| {
            (
                Uuid::parse_str(&id).unwrap_or_default(),
                serde_json::from_str(&rq).unwrap_or(Value::Null),
                k,
            )
        }))
    }
    #[allow(clippy::too_many_arguments)]
    pub fn complete_audit(
        &self,
        id: Uuid,
        status: &str,
        slow_answer: Option<&str>,
        kept_correct: Option<bool>,
        slow_correct: Option<bool>,
        agreement: Option<f32>,
        judge_v: Option<f32>,
        wall_ms: u64,
        error: Option<&str>,
    ) -> Result<()> {
        self.db().execute(
            "UPDATE audits SET status=?2, slow_answer=?3, kept_correct=?4, slow_correct=?5, agreement=?6, judge_v=?7, wall_ms=?8, completed_at=?9, error=?10 WHERE id=?1",
            params![id.to_string(), status, slow_answer, kept_correct, slow_correct, agreement.map(|x| x as f64), judge_v.map(|x| x as f64), wall_ms as i64, now_utc().to_rfc3339(), error],
        ).map_err(st)?;
        Ok(())
    }
    pub fn list_audits(&self, limit: i64) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare("SELECT id, decision_id, created_at, status, domain, kept_assurance, e1_hat, kept_correct, slow_correct, agreement, judge_v, wall_ms, completed_at, error, substr(kept_answer,1,300), substr(coalesce(slow_answer,''),1,300) FROM audits ORDER BY created_at DESC LIMIT ?1").map_err(st)?;
        let rows = s.query_map(params![limit], |r| Ok(serde_json::json!({
            "audit_id": r.get::<_, String>(0)?, "decision_id": r.get::<_, String>(1)?, "created_at": r.get::<_, String>(2)?, "status": r.get::<_, String>(3)?,
            "domain": r.get::<_, String>(4)?, "kept_assurance": r.get::<_, Option<String>>(5)?, "e1_hat": r.get::<_, Option<f64>>(6)?,
            "kept_correct": r.get::<_, Option<bool>>(7)?, "slow_correct": r.get::<_, Option<bool>>(8)?, "agreement": r.get::<_, Option<f64>>(9)?,
            "judge_v": r.get::<_, Option<f64>>(10)?, "wall_ms": r.get::<_, Option<i64>>(11)?, "completed_at": r.get::<_, Option<String>>(12)?,
            "error": r.get::<_, Option<String>>(13)?, "kept_preview": r.get::<_, String>(14)?, "slow_preview": r.get::<_, String>(15)?}))).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }
    pub fn audit_counts(&self) -> Result<Value> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT status, COUNT(*) FROM audits GROUP BY status")
            .map_err(st)?;
        let mut m = serde_json::Map::new();
        for r in s
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(st)?
            .flatten()
        {
            m.insert(r.0, r.1.into());
        }
        Ok(Value::Object(m))
    }

    /// Per-domain capability table (FR-041) with the audit-weighted estimator of Prop. 5:
    /// p2 = g * p2|esc + (1-g) * p2|audit, SE <= 0.5 sqrt((g + (1-g)/eps) / n). Unknown values are null, never 0.
    pub fn self_model(&self, eps: f64, min_audits: i64, backend: &str) -> Result<Vec<Value>> {
        let c = self.db();
        // Live (non-evaluation) traffic of one model pair, keyed by backend (the adapter hash is "none"
        // until Phase 3); evaluation runs have their own labelled reports.
        let mut s = c
            .prepare("SELECT domain, escalated, assurance, json FROM replies WHERE ephemeral=0 AND backend=?1")
            .map_err(st)?;
        #[derive(Default)]
        struct D {
            n: i64,
            esc: i64,
            esc_ver_n: i64,
            esc_ver_ok: i64,
            fast_ver_n: i64,
            fast_ver_ok: i64,
            verified: i64,
            consensus: i64,
            abstained: i64,
            audits: i64,
            a_slow_n: i64,
            a_slow_ok: i64,
            a_kept_n: i64,
            a_kept_ok: i64,
            a_agree_sum: f64,
            a_agree_n: i64,
        }
        let mut by: std::collections::BTreeMap<String, D> = Default::default();
        let rows = s
            .query_map(params![backend], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(st)?;
        for (dom, esc, assurance, json) in rows.flatten() {
            let d = by.entry(dom).or_default();
            d.n += 1;
            d.esc += esc;
            match assurance.as_str() {
                "verified" => d.verified += 1,
                "consensus" => d.consensus += 1,
                "abstained" => d.abstained += 1,
                _ => {}
            }
            let v: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
            if v["decision"]["features"]["verifiable"].as_bool() == Some(true) {
                let ok = assurance == "verified";
                if esc == 1 {
                    d.esc_ver_n += 1;
                    d.esc_ver_ok += ok as i64;
                } else {
                    d.fast_ver_n += 1;
                    d.fast_ver_ok += ok as i64;
                }
            }
        }
        let mut s = c
            .prepare("SELECT a.domain, a.kept_correct, a.slow_correct, a.agreement FROM audits a JOIN decisions d ON d.id = a.decision_id WHERE a.status='done' AND json_extract(d.json, '$.backend') = ?1")
            .map_err(st)?;
        let rows = s
            .query_map(params![backend], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<bool>>(1)?,
                    r.get::<_, Option<bool>>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                ))
            })
            .map_err(st)?;
        for (dom, kept, slow, agree) in rows.flatten() {
            let d = by.entry(dom).or_default();
            d.audits += 1;
            if let Some(x) = slow {
                d.a_slow_n += 1;
                d.a_slow_ok += x as i64;
            }
            if let Some(x) = kept {
                d.a_kept_n += 1;
                d.a_kept_ok += x as i64;
            }
            if let Some(x) = agree {
                d.a_agree_n += 1;
                d.a_agree_sum += x;
            }
        }
        let rate = |k: i64, n: i64| {
            if n > 0 {
                Some(k as f64 / n as f64)
            } else {
                None
            }
        };
        Ok(by.into_iter().map(|(dom, d)| {
            let g = rate(d.esc, d.n);
            let p_esc = rate(d.esc_ver_ok, d.esc_ver_n);
            let p_aud = rate(d.a_slow_ok, d.a_slow_n);
            let p2 = match (g, p_esc, p_aud) {
                (Some(g), Some(a), Some(b)) => Some(g * a + (1.0 - g) * b),
                (Some(0.0), None, Some(b)) => Some(b),
                (Some(1.0), Some(a), None) => Some(a),
                _ => None,
            };
            let se = g.map(|g| 0.5 * ((g + (1.0 - g) / eps.max(1e-6)) / d.n.max(1) as f64).sqrt());
            serde_json::json!({
                "domain": dom, "n": d.n, "escalation_rate": g, "verified": d.verified, "consensus": d.consensus, "abstained": d.abstained,
                "n_audit": d.audits, "n_audit_labelled": d.a_slow_n,
                "p2_given_escalated": p_esc, "n_escalated_labelled": d.esc_ver_n,
                "p2_given_audit": p_aud, "p2_hat": p2, "p2_se_bound": if p2.is_some() { se } else { None },
                "p1_kept_audited": rate(d.a_kept_ok, d.a_kept_n), "kept_vs_slow_agreement": if d.a_agree_n > 0 { Some(d.a_agree_sum / d.a_agree_n as f64) } else { None },
                "naive_p2_escalated_only": p_esc,
                "status": if d.audits >= min_audits { "measured" } else { "unmeasured" },
            })
        }).collect())
    }

    /// Labelled gate samples from the ledger (FR-015): decisions whose draft an exact verifier checked,
    /// plus completed audits with an exact label for the kept draft. Returns (features JSON, draft_wrong).
    /// Returns (decision id, features JSON, draft_wrong).
    pub fn labelled_gate_samples(&self, limit: i64) -> Result<Vec<(String, Value, bool)>> {
        let c = self.db();
        let mut out = vec![];
        let mut s = c
            .prepare("SELECT id, json FROM decisions ORDER BY created_at DESC LIMIT ?1")
            .map_err(st)?;
        for (id, j) in s
            .query_map(params![limit], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(st)?
            .flatten()
        {
            let v: Value = serde_json::from_str(&j).unwrap_or(Value::Null);
            let f = &v["features"];
            if let (Some(ver), true) = (
                f["draft_verified"].as_bool(),
                f["k"].as_u64().unwrap_or(0) > 0,
            ) {
                out.push((id, f.clone(), !ver));
            }
        }
        let mut s = c.prepare("SELECT decision_id, features_json, kept_correct FROM audits WHERE status='done' AND kept_correct IS NOT NULL").map_err(st)?;
        for (id, f, k) in s
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            })
            .map_err(st)?
            .flatten()
        {
            let fv: Value = f
                .and_then(|x| serde_json::from_str(&x).ok())
                .unwrap_or(Value::Null);
            if fv["draft_verified"].is_null() && fv["k"].as_u64().unwrap_or(0) > 0 {
                out.push((id, fv, !k));
            }
        }
        Ok(out)
    }
    /// Phase 8 (SR-K12): a deleted knowledge base (or document) is gone from the ledger too. A stored reply keeps the
    /// `sources` it was answered from, passage text and graph quotes included; this removes them from every reply
    /// of knowledge base `kb` (or, with `doc`, the passages of that document and the graph facts, whose quotes
    /// cannot be traced to one document) and leaves a note that says so. Returns the replies changed.
    pub fn scrub_kb_sources(&self, kb: &str, doc: Option<&str>) -> Result<usize> {
        // Ids are generated lowercase letters and digits; anything else cannot be one, and the LIKE pattern is bound.
        if kb.is_empty() || !kb.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Ok(0);
        }
        let c = self.db();
        let pattern = format!("%\"kb\":\"{kb}\"%");
        let rows: Vec<(String, String)> = c
            .prepare("SELECT id, json FROM replies WHERE json LIKE ?1")
            .map_err(st)?
            .query_map(params![pattern], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(st)?
            .flatten()
            .collect();
        let mut changed = 0;
        for (id, j) in rows {
            let Ok(mut v) = serde_json::from_str::<Value>(&j) else {
                continue;
            };
            let Some(src) = v.get_mut("sources").and_then(|x| x.as_array_mut()) else {
                continue;
            };
            let before = src.len();
            src.retain(|e| {
                if e["kb"].as_str() != Some(kb) || e.get("kb_deleted").is_some() {
                    return true;
                }
                match doc {
                    None => false,
                    Some(d) => !(e["doc_id"].as_str() == Some(d) || e.get("facts").is_some()),
                }
            });
            if src.len() == before {
                continue;
            }
            src.push(json!({
                "note": "Passages from a knowledge base document that was deleted were removed from this record.",
                "kb": kb,
                "kb_deleted": true
            }));
            c.execute(
                "UPDATE replies SET json = ?2 WHERE id = ?1",
                params![id, v.to_string()],
            )
            .map_err(st)?;
            changed += 1;
        }
        Ok(changed)
    }

    /// Requests currently stored as running (used to mark interrupted runs on startup).
    pub fn mark_interrupted_runs(&self) -> Result<Vec<(String, Uuid)>> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT kind, id FROM runs WHERE status='running'")
            .map_err(st)?;
        let ids: Vec<(String, Uuid)> = s
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(st)?
            .flatten()
            .filter_map(|(k, id)| Uuid::parse_str(&id).ok().map(|u| (k, u)))
            .collect();
        drop(s);
        c.execute("UPDATE runs SET status='interrupted', json=json_set(json, '$.status', 'interrupted') WHERE status='running'", []).map_err(st)?;
        Ok(ids)
    }

    /// Stage timings of replies from the last `hours` (P7-T01): (mode, wall_ms, stages). Lab traffic is
    /// included only when asked; replies stored before stage timing existed are skipped.
    pub fn stage_rows(
        &self,
        hours: i64,
        include_lab: bool,
    ) -> Result<Vec<(String, u64, Vec<nafs_types::StageTiming>)>> {
        let cutoff = (now_utc() - Duration::hours(hours)).to_rfc3339();
        let c = self.db();
        let mut s = c
            .prepare("SELECT mode, wall_ms, json FROM replies WHERE created_at >= ?1 AND (?2 OR ephemeral < 2) ORDER BY created_at DESC LIMIT 5000")
            .map_err(st)?;
        let rows = s
            .query_map(params![cutoff, include_lab], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(st)?;
        Ok(rows
            .flatten()
            .filter_map(|(m, w, j)| {
                let v: Value = serde_json::from_str(&j).ok()?;
                let stages: Vec<nafs_types::StageTiming> =
                    serde_json::from_value(v["usage"]["stages"].clone()).ok()?;
                (!stages.is_empty())
                    .then(|| (m.unwrap_or_default(), w.unwrap_or(0).max(0) as u64, stages))
            })
            .collect())
    }

    /// Live replies (lab traffic excluded) created in the last `minutes`: (mode, wall_ms, escalated, verifier passed, verifier exact).
    pub fn recent_window(&self, minutes: i64) -> Result<Vec<RecentRow>> {
        let cutoff = (now_utc() - Duration::minutes(minutes)).to_rfc3339();
        let c = self.db();
        let mut s = c
            .prepare("SELECT mode, wall_ms, escalated, json FROM replies WHERE created_at >= ?1 AND ephemeral < 2")
            .map_err(st)?;
        let rows = s
            .query_map(params![cutoff], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(st)?;
        Ok(rows
            .flatten()
            .map(|(m, w, e, j)| {
                let v: Value = serde_json::from_str(&j).unwrap_or(Value::Null);
                (
                    m.unwrap_or_default(),
                    w.unwrap_or(0),
                    e.unwrap_or(0) != 0,
                    v["verifier"]["passed"].as_bool(),
                    v["verifier"]["exact"].as_bool().unwrap_or(false),
                )
            })
            .collect())
    }

    // ---------------- Retrieval memory (FR-061) ----------------

    /// Index a verified answer for later retrieval.
    pub fn index_verified(
        &self,
        reply_id: Uuid,
        conv: Uuid,
        domain: &str,
        question: &str,
        answer: &str,
        verifier: &str,
    ) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO memory_index (reply_id, conversation_id, created_at, domain, question, answer, verifier) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![reply_id.to_string(), conv.to_string(), now_utc().to_rfc3339(), domain, question, answer, verifier],
        ).map_err(st)?;
        Ok(())
    }
    /// BM25 retrieval over indexed verified answers of conversations that allow research use. Scores are
    /// normalised by the best score the query could reach (every term saturated), so they lie in [0, 1].
    pub fn retrieve(
        &self,
        query: &str,
        k: usize,
        exclude_conv: Option<Uuid>,
    ) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare("SELECT m.reply_id, m.conversation_id, m.created_at, m.domain, m.question, m.answer, m.verifier FROM memory_index m LEFT JOIN conversations cv ON cv.id = m.conversation_id WHERE COALESCE(cv.training_opt_out, 0) = 0").map_err(st)?;
        let docs: Vec<MemoryDoc> = s
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .map_err(st)?
            .flatten()
            .filter(|d| exclude_conv.map(|x| x.to_string() != d.1).unwrap_or(true))
            // FR-R4: a stored answer to the opposite question is not a hit, however close the words.
            .filter(|d: &MemoryDoc| !polarity_conflict(query, d.4.as_str()))
            .collect();
        drop(s);
        drop(c);
        if docs.is_empty() {
            return Ok(vec![]);
        }
        // Questions weigh most: each is counted twice.
        let dt: Vec<Vec<String>> = docs
            .iter()
            .map(|d| recall::tokens(&format!("{} {}", d.4, d.4), &recall::STOP))
            .collect();
        let mut scored: Vec<(f64, usize)> =
            recall::bm25_normalised(&dt, &recall::tokens(query, &recall::STOP))
                .into_iter()
                .enumerate()
                .map(|(i, sc)| (sc, i))
                .filter(|(sc, _)| *sc > 0.0)
                .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(scored
            .into_iter()
            .take(k)
            .map(|(sc, i)| {
                let d = &docs[i];
                serde_json::json!({"reply_id": d.0, "created_at": d.2, "domain": d.3, "question": d.4, "answer": d.5, "verifier": d.6, "score": sc})
            })
            .collect())
    }

    // ---------------- Lab: paired human preferences between the two paths ----------------

    /// Store one compare-both-paths trial: the same prompt answered by System 1 and System 2 and the
    /// person's choice (fast | slow | tie | both_bad). An empirical estimate of the value of deliberation
    /// where no exact verifier exists.
    #[allow(clippy::too_many_arguments)]
    pub fn add_preference(
        &self,
        domain: &str,
        prompt: &str,
        fast_reply: Uuid,
        slow_reply: Uuid,
        preferred: &str,
        note: Option<&str>,
    ) -> Result<Uuid> {
        if !["fast", "slow", "tie", "both_bad"].contains(&preferred) {
            return Err(NafsError::BadRequest(
                "preferred must be fast, slow, tie or both_bad".into(),
            ));
        }
        let c = self.db();
        let wall = |id: Uuid| -> Result<Option<i64>> {
            c.query_row(
                "SELECT wall_ms FROM replies WHERE id=?1",
                params![id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(st)
        };
        let (fw, sw) = (wall(fast_reply)?, wall(slow_reply)?);
        if fw.is_none() || sw.is_none() {
            return Err(NafsError::NotFound("both replies must exist".into()));
        }
        let id = Uuid::new_v4();
        c.execute(
            "INSERT INTO preferences (id,created_at,domain,prompt,fast_reply_id,slow_reply_id,preferred,fast_wall_ms,slow_wall_ms,note) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![id.to_string(), now_utc().to_rfc3339(), domain, prompt, fast_reply.to_string(), slow_reply.to_string(), preferred, fw, sw, clip(note)],
        ).map_err(st)?;
        Ok(id)
    }
    /// Per-domain preference counts and the mean extra latency the slow path cost.
    pub fn preference_stats(&self) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare("SELECT COALESCE(domain,'other'), COUNT(*), SUM(preferred='slow'), SUM(preferred='fast'), SUM(preferred='tie'), SUM(preferred='both_bad'), AVG(slow_wall_ms - fast_wall_ms) FROM preferences GROUP BY 1 ORDER BY 2 DESC").map_err(st)?;
        let rows = s.query_map([], |r| Ok(serde_json::json!({"domain": r.get::<_, String>(0)?, "n": r.get::<_, i64>(1)?, "slow": r.get::<_, i64>(2)?, "fast": r.get::<_, i64>(3)?,
            "tie": r.get::<_, i64>(4)?, "both_bad": r.get::<_, i64>(5)?, "mean_extra_ms": r.get::<_, Option<f64>>(6)?}))).map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }

    /// Labelled gate observations in time order for drift monitoring (FR-042): (timestamp, domain,
    /// e1_hat, draft_wrong) from decisions whose draft an exact verifier checked, plus exact-labelled audits.
    pub fn labelled_series(&self) -> Result<Vec<(String, String, f64, bool)>> {
        let c = self.db();
        let mut out = vec![];
        let mut s = c
            .prepare("SELECT created_at, json FROM decisions ORDER BY created_at")
            .map_err(st)?;
        for (t, j) in s
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(st)?
            .flatten()
        {
            let v: Value = serde_json::from_str(&j).unwrap_or(Value::Null);
            if let (Some(ver), Some(e1)) = (
                v["features"]["draft_verified"].as_bool(),
                v["e1_hat"].as_f64(),
            ) {
                out.push((
                    t,
                    v["features"]["domain"]
                        .as_str()
                        .unwrap_or("other")
                        .to_string(),
                    e1,
                    !ver,
                ));
            }
        }
        let mut s = c.prepare("SELECT completed_at, domain, e1_hat, kept_correct FROM audits WHERE status='done' AND kept_correct IS NOT NULL").map_err(st)?;
        for row in s
            .query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            })
            .map_err(st)?
            .flatten()
        {
            if let (Some(t), Some(e1)) = (row.0, row.2) {
                out.push((t, row.1, e1, !row.3));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    // ---------------- Human feedback, review and privacy (FR-033, SR-004, Phase 3) ----------------

    pub fn add_feedback(&self, reply_id: Uuid, rating: i64, note: Option<&str>) -> Result<()> {
        let c = self.db();
        let exists: Option<String> = c
            .query_row(
                "SELECT id FROM replies WHERE id=?1",
                params![reply_id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(st)?;
        if exists.is_none() {
            return Err(NafsError::NotFound(format!("reply {reply_id}")));
        }
        c.execute(
            "INSERT INTO feedback (reply_id, created_at, rating, note) VALUES (?1, ?2, ?3, ?4)",
            params![
                reply_id.to_string(),
                now_utc().to_rfc3339(),
                rating.signum(),
                clip(note)
            ],
        )
        .map_err(st)?;
        Ok(())
    }
    /// FR-033: a reviewer approves or rejects a consensus-assured reply for the distillation set.
    pub fn set_review(
        &self,
        reply_id: Uuid,
        approved: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<()> {
        let c = self.db();
        let exists = c
            .query_row(
                "SELECT 1 FROM replies WHERE id=?1",
                params![reply_id.to_string()],
                |_| Ok(()),
            )
            .optional()
            .map_err(st)?
            .is_some();
        if !exists {
            return Err(NafsError::NotFound(format!("reply {reply_id}")));
        }
        c.execute(
            "INSERT INTO reviews (reply_id, decision, reviewer, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(reply_id) DO UPDATE SET decision=?2, reviewer=?3, note=?4, created_at=?5",
            params![reply_id.to_string(), if approved { "approved" } else { "rejected" }, reviewer, clip(note), now_utc().to_rfc3339()],
        ).map_err(st)?;
        Ok(())
    }
    pub fn set_training_opt_out(&self, conv: Uuid, opt_out: bool) -> Result<()> {
        let n = self
            .conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE conversations SET training_opt_out=?2 WHERE id=?1",
                params![conv.to_string(), opt_out as i64],
            )
            .map_err(st)?;
        if n == 0 {
            return Err(NafsError::NotFound(format!("conversation {conv}")));
        }
        Ok(())
    }
    /// Consensus replies awaiting human review, with the question that produced them.
    pub fn review_queue(&self, limit: i64) -> Result<Vec<Value>> {
        let c = self.db();
        let mut s = c.prepare(
            "SELECT r.id, r.created_at, r.domain, r.mode, (SELECT u.content FROM messages u WHERE u.conversation_id = m.conversation_id AND u.role='user' AND u.id < m.id ORDER BY u.id DESC LIMIT 1), m.content
             FROM replies r JOIN messages m ON m.reply_id = r.id JOIN conversations cv ON cv.id = m.conversation_id
             WHERE r.ephemeral=0 AND r.assurance='consensus' AND cv.training_opt_out=0 AND NOT EXISTS (SELECT 1 FROM reviews v WHERE v.reply_id = r.id)
             ORDER BY r.created_at DESC LIMIT ?1").map_err(st)?;
        let rows = s
            .query_map(params![limit], |r| {
                Ok(serde_json::json!({"reply_id": r.get::<_, String>(0)?, "created_at": r.get::<_, String>(1)?, "domain": r.get::<_, Option<String>>(2)?,
                    "mode": r.get::<_, Option<String>>(3)?, "question": r.get::<_, Option<String>>(4)?, "answer": r.get::<_, String>(5)?}))
            })
            .map_err(st)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(st)
    }
    /// What the distillation dataset builder would see (TR-002, FR-033, SR-004), per domain.
    pub fn tazkiya_summary(&self) -> Result<Value> {
        let c = self.db();
        let mut s = c.prepare(
            "SELECT r.domain,
                    SUM(r.assurance='verified' AND r.mode='slow'),
                    SUM(r.assurance='verified' AND r.mode='fast'),
                    SUM(r.assurance='consensus' AND v.decision='approved'),
                    SUM(r.assurance='consensus' AND v.decision IS NULL),
                    SUM(r.assurance='abstained'),
                    COUNT(*)
             FROM replies r JOIN messages m ON m.reply_id = r.id JOIN conversations cv ON cv.id = m.conversation_id
             LEFT JOIN reviews v ON v.reply_id = r.id
             WHERE r.ephemeral=0 AND cv.training_opt_out=0 GROUP BY r.domain").map_err(st)?;
        let rows: Vec<Value> = s
            .query_map([], |r| {
                Ok(serde_json::json!({"domain": r.get::<_, Option<String>>(0)?, "verified_slow": r.get::<_, i64>(1)?, "verified_fast": r.get::<_, i64>(2)?,
                    "consensus_approved": r.get::<_, i64>(3)?, "consensus_pending": r.get::<_, i64>(4)?, "abstained": r.get::<_, i64>(5)?, "replies": r.get::<_, i64>(6)?}))
            })
            .map_err(st)?
            .flatten()
            .collect();
        let opted: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM conversations WHERE training_opt_out=1",
                [],
                |r| r.get(0),
            )
            .map_err(st)?;
        let fb: (i64, i64) = c
            .query_row(
                "SELECT COALESCE(SUM(rating>0),0), COALESCE(SUM(rating<0),0) FROM feedback",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(st)?;
        let rv: (i64, i64) = c
            .query_row("SELECT COALESCE(SUM(decision='approved'),0), COALESCE(SUM(decision='rejected'),0) FROM reviews", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(st)?;
        Ok(
            serde_json::json!({"domains": rows, "opted_out_conversations": opted, "feedback": {"up": fb.0, "down": fb.1}, "reviews": {"approved": rv.0, "rejected": rv.1}}),
        )
    }
    /// Per-domain human ratings on live traffic (a soft signal, never a calibration label).
    pub fn feedback_by_domain(&self) -> Result<std::collections::BTreeMap<String, (i64, i64)>> {
        let c = self.db();
        let mut s = c
            .prepare("SELECT r.domain, SUM(f.rating>0), SUM(f.rating<0) FROM feedback f JOIN replies r ON r.id=f.reply_id GROUP BY r.domain")
            .map_err(st)?;
        let rows = s
            .query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    (r.get::<_, i64>(1)?, r.get::<_, i64>(2)?),
                ))
            })
            .map_err(st)?;
        Ok(rows.flatten().collect())
    }
    /// SR-004: bounded retention. Deletes conversations (and their messages) not updated for `days`,
    /// plus evaluation replies older than that. Returns the number of conversations removed.
    pub fn purge_older_than(&self, days: u32) -> Result<usize> {
        // Clamped so that an absurd value cannot overflow the date arithmetic.
        let cutoff = (now_utc() - Duration::days(i64::from(days.min(36_500)))).to_rfc3339();
        let mut conn = self.db();
        let c = conn.transaction().map_err(st)?;
        // The recall memory of a conversation is deleted with it; notes belong to no conversation and stay.
        let forgotten = c
            .execute(
                "DELETE FROM episodes WHERE conversation_id IN (SELECT id FROM conversations WHERE updated_at < ?1 AND room_id IS NULL)",
                params![cutoff],
            )
            .map_err(st)?;
        Self::persona_forget_tx(&c, forgotten)?;
        let n = c
            .execute(
                "DELETE FROM conversations WHERE updated_at < ?1 AND room_id IS NULL",
                params![cutoff],
            )
            .map_err(st)?;
        c.execute("DELETE FROM replies WHERE created_at < ?1", params![cutoff])
            .map_err(st)?;
        for t in [
            "feedback",
            "decisions",
            "audits",
            "reviews",
            "preferences",
            "memory_index",
        ] {
            c.execute(
                &format!("DELETE FROM {t} WHERE created_at < ?1"),
                params![cutoff],
            )
            .map_err(st)?;
        }
        c.commit().map_err(st)?;
        Ok(n)
    }

    /// Append-only, fsync'd JSONL trace (IF-010).
    pub fn write_trace(&self, rec: &TraceRecord) -> Result<()> {
        let mut g = self.trace_file();
        if let Some(f) = g.as_mut() {
            let line = serde_json::to_string(rec).map_err(st)?;
            f.write_all(line.as_bytes()).map_err(st)?;
            f.write_all(b"\n").map_err(st)?;
            f.sync_data().map_err(st)?;
        }
        Ok(())
    }
}

/// Prompt assembly within a token cap (FR-003, NFR-006): keep the system prompt and the newest whole turns,
/// dropping the oldest turns entirely so the remaining prefix is stable for the backend prompt cache.
pub fn assemble_prompt(
    system: &str,
    history: &[Message],
    new_turn: &[Message],
    cap_tokens: usize,
) -> Vec<Message> {
    let est = |m: &Message| (m.content.chars().count() as f64 / 3.5).ceil() as usize + 4;
    let mut budget = cap_tokens.saturating_sub(
        (system.len() as f64 / 3.5) as usize + new_turn.iter().map(est).sum::<usize>(),
    );
    let mut kept: Vec<Message> = Vec::new();
    // walk turns (user+assistant pairs) from newest to oldest
    let mut i = history.len();
    while i > 0 {
        let start = if i >= 2 && history[i - 2].role == "user" {
            i - 2
        } else {
            i - 1
        };
        let cost: usize = history[start..i].iter().map(est).sum();
        if cost > budget {
            break;
        }
        budget -= cost;
        let mut turn = history[start..i].to_vec();
        turn.extend(kept);
        kept = turn;
        i = start;
    }
    let mut out = vec![Message {
        role: "system".into(),
        content: system.into(),
    }];
    out.extend(kept);
    out.extend(new_turn.iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(r: &str, c: &str) -> Message {
        Message {
            role: r.into(),
            content: c.into(),
        }
    }
    #[test]
    fn pinned_chats_come_first_and_search_reads_messages() {
        let (st, _d) = tmp_store();
        let a = st.ensure_conversation(None, "Groceries", None).unwrap();
        st.append_message(a, "user", "Buy apples and pears", None)
            .unwrap();
        let b = st.ensure_conversation(None, "Physics", None).unwrap();
        st.append_message(
            b,
            "user",
            "Why is the sky blue? Rayleigh scattering_100%",
            None,
        )
        .unwrap();
        // b is newer, so it is first until a is pinned.
        assert_eq!(st.list_conversations(10).unwrap()[0].conversation_id, b);
        st.set_pinned(a, true).unwrap();
        let l = st.list_conversations(10).unwrap();
        assert_eq!((l[0].conversation_id, l[0].pinned), (a, true));
        assert!(st.set_pinned(Uuid::new_v4(), true).is_err());
        // A hit inside a message carries a snippet; a title hit needs none.
        let r = st.search_conversations("rayleigh", 10).unwrap();
        assert_eq!(r.len(), 1);
        assert!(r[0].snippet.as_deref().unwrap().contains("Rayleigh"));
        assert_eq!(
            st.search_conversations("groceries", 10).unwrap()[0].conversation_id,
            a
        );
        // LIKE wildcards are matched literally.
        assert_eq!(st.search_conversations("_100%", 10).unwrap().len(), 1);
        // A lone "%" is the character itself (only Physics has one), and a "%" between letters is not "anything".
        assert_eq!(st.search_conversations("%", 10).unwrap().len(), 1);
        assert_eq!(st.search_conversations("ray%scat", 10).unwrap().len(), 0);
        assert_eq!(st.search_conversations("  ", 10).unwrap().len(), 2);
    }

    #[test]
    fn learn_progress_round_trips() {
        let (st, _d) = tmp_store();
        assert!(st.learn_progress().unwrap().is_empty());
        st.set_learn_progress("n1", &json!({"seen": true, "quiz": {"0": 1}}))
            .unwrap();
        st.set_learn_progress(
            "n1",
            &json!({"seen": true, "done": true, "updated_at": "x"}),
        )
        .unwrap();
        let p = st.learn_progress().unwrap();
        assert_eq!(p["n1"]["done"], json!(true));
        assert_ne!(p["n1"]["updated_at"], json!("x"));
        assert!(st.set_learn_progress("n2", &json!([1])).is_err());
    }

    #[test]
    fn snippets_are_short_and_marked() {
        let long = format!("{} needle {}", "a ".repeat(100), "b ".repeat(100));
        let s = snippet_around(&long, "NEEDLE", 10);
        assert!(s.starts_with('…') && s.ends_with('…') && s.contains("needle"));
        assert!(s.chars().count() < 40);
        assert_eq!(snippet_around("short text", "zzz", 60), "short text");
    }

    fn tmp_store() -> (Store, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("nafs-mem-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        (
            Store::open(&d.join("db.sqlite"), &d.join("t.jsonl")).unwrap(),
            d,
        )
    }

    /// The rewind and the new turn are one step, and what the removed answer left elsewhere goes with it.
    #[test]
    fn a_turn_replaces_the_tail_in_one_step_and_takes_what_the_tail_left() {
        let (s, dir) = tmp_store();
        let c = s.ensure_conversation(None, "first question", None).unwrap();
        let (r1, r2, r3) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        s.append_turn(c, None, "first question", "first answer", r1)
            .unwrap();
        s.append_turn(c, None, "my code is 4417", "noted", r2)
            .unwrap();
        let now = now_utc().to_rfc3339();
        let count = |sql: &str| -> i64 { s.db().query_row(sql, [], |r| r.get(0)).unwrap() };
        {
            let db = s.db();
            for (rid, did) in [(r1, "d1"), (r2, "d2")] {
                db.execute(
                    "INSERT INTO replies (id,conversation_id,created_at,json) VALUES (?1,?2,?3,?4)",
                    params![
                        rid.to_string(),
                        c.to_string(),
                        now,
                        json!({"decision": {"decision_id": did}}).to_string()
                    ],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO decisions (id,created_at,json) VALUES (?1,?2,'{}')",
                    params![did, now],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO memory_index (reply_id,conversation_id,created_at,question,answer) VALUES (?1,?2,?3,'q','a')",
                    params![rid.to_string(), c.to_string(), now],
                )
                .unwrap();
            }
            // What the recall memory holds of the second turn (written after it, as the service does).
            db.execute(
                "INSERT INTO episodes (id,conversation_id,created_at,kind,text,importance) VALUES ('e2',?1,?2,'turn','my code is 4417',0.5)",
                params![c.to_string(), now],
            )
            .unwrap();
        }
        // The second question is edited and answered again.
        s.append_turn(c, Some(2), "my code is 9", "noted", r3)
            .unwrap();
        let h = s.history(c).unwrap();
        assert_eq!(
            h.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(),
            ["first question", "first answer", "my code is 9", "noted"]
        );
        assert_eq!(count("SELECT COUNT(*) FROM replies"), 1, "the old reply");
        assert_eq!(count("SELECT COUNT(*) FROM decisions"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM memory_index"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM episodes"), 0, "old wording");
        // Old runs are pruned by kind, newest kept.
        for i in 0..5 {
            s.save_run("agent", Uuid::new_v4(), "completed", &json!({ "n": i }))
                .unwrap();
        }
        s.save_run("eval", Uuid::new_v4(), "completed", &json!({}))
            .unwrap();
        assert_eq!(s.prune_runs("agent", 2).unwrap(), 3);
        assert_eq!(count("SELECT COUNT(*) FROM runs"), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_conversation_can_be_rewound_to_an_earlier_message() {
        let (s, dir) = tmp_store();
        let c = s.ensure_conversation(None, "first question", None).unwrap();
        for (role, text) in [
            ("user", "first question"),
            ("assistant", "first answer"),
            ("user", "second question"),
            ("assistant", "second answer"),
        ] {
            s.append_message(c, role, text, None).unwrap();
        }
        // Back to before the second question: the first exchange stays.
        assert_eq!(s.rewind_conversation(c, 2).unwrap(), 2);
        let h = s.history(c).unwrap();
        assert_eq!(h.len(), 2);
        assert_eq!(h[1].content, "first answer");
        // Nothing beyond the end to remove; rewinding to the start empties it; an unknown conversation is an error.
        assert_eq!(s.rewind_conversation(c, 9).unwrap(), 0);
        assert_eq!(s.rewind_conversation(c, 0).unwrap(), 2);
        assert!(s.history(c).unwrap().is_empty());
        assert!(s.rewind_conversation(Uuid::new_v4(), 0).is_err());
        // A room's conversation is shared and is never rewound.
        let room = Uuid::new_v4();
        let rc = s.ensure_conversation(None, "room", Some(room)).unwrap();
        s.append_message(rc, "user", "hello", None).unwrap();
        assert!(s.rewind_conversation(rc, 0).is_err());
        assert_eq!(s.history(rc).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
    fn fake_reply(st: &Store, conv: Uuid, assurance: &str, mode: &str) -> Uuid {
        let id = Uuid::new_v4();
        st.append_message(conv, "user", "What is patience?", None)
            .unwrap();
        st.conn.lock().unwrap().execute(
            "INSERT INTO replies (id,conversation_id,created_at,domain,mode,assurance,escalated,wall_ms,rule,backend,audit,ephemeral,json) VALUES (?1,?2,?3,'open',?4,?5,0,1,'fixed','llama',0,0,'{}')",
            params![id.to_string(), conv.to_string(), now_utc().to_rfc3339(), mode, assurance]).unwrap();
        st.append_message(conv, "assistant", "Patience is steadfastness.", Some(id))
            .unwrap();
        id
    }
    /// SR-K12: deleting a knowledge base (or one document of it) removes the passages from the replies they answered,
    /// and nothing of any other base.
    #[test]
    fn deleting_a_knowledge_base_scrubs_its_passages_from_stored_replies() {
        let (st, dir) = tmp_store();
        let put = |id: &str, sources: Value| {
            let reply =
                json!({"message": {"content": "an answer"}, "sources": sources}).to_string();
            st.conn.lock().unwrap().execute(
                "INSERT INTO replies (id,conversation_id,created_at,domain,mode,assurance,escalated,wall_ms,rule,backend,audit,ephemeral,json) VALUES (?1,NULL,'t','open','fast','unverified',0,1,'fixed','llama',0,0,?2)",
                params![id, reply]).unwrap();
        };
        let text = |id: &str| -> String {
            st.conn
                .lock()
                .unwrap()
                .query_row("SELECT json FROM replies WHERE id=?1", params![id], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        put(
            "a",
            json!([{"kb": "base1", "doc_id": "d1", "text": "SECRET ONE"}, {"kb": "base1", "doc_id": "d2", "text": "SECRET TWO"},
                        {"facts": [{"quote": "SECRET FACT"}], "kb": "base1"}, {"kb": "base2", "doc_id": "d9", "text": "OTHER BASE"}]),
        );
        put(
            "b",
            json!([{"kb": "base1", "doc_id": "d2", "text": "SECRET TWO"}]),
        );
        put(
            "c",
            json!([{"kb": "base2", "doc_id": "d9", "text": "OTHER BASE"}]),
        );
        // One document: its passages and the graph facts go; another document's passages and other bases stay.
        assert_eq!(st.scrub_kb_sources("base1", Some("d1")).unwrap(), 1);
        let a = text("a");
        assert!(
            !a.contains("SECRET ONE") && !a.contains("SECRET FACT"),
            "{a}"
        );
        assert!(a.contains("SECRET TWO") && a.contains("OTHER BASE"), "{a}");
        assert_eq!(text("b").matches("SECRET TWO").count(), 1);
        // The whole base: everything of it goes, with a note, and a second pass finds nothing left to change.
        assert_eq!(st.scrub_kb_sources("base1", None).unwrap(), 2);
        assert!(!text("a").contains("SECRET") && !text("b").contains("SECRET"));
        assert!(text("a").contains("OTHER BASE") && text("c").contains("OTHER BASE"));
        assert!(text("b").contains("kb_deleted"));
        assert_eq!(st.scrub_kb_sources("base1", None).unwrap(), 0);
        // An id that is not one is refused, so a pattern cannot be smuggled in.
        assert_eq!(st.scrub_kb_sources("%", None).unwrap(), 0);
        assert_eq!(st.scrub_kb_sources("", None).unwrap(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn room_names_are_normalised() {
        assert_eq!(
            normalize_room_name("  Study \t group \n 7  "),
            "Study group 7"
        );
        assert_eq!(normalize_room_name("a\u{0}b\u{7}c"), "abc");
        assert_eq!(normalize_room_name(" \n\t "), "");
        assert_eq!(
            normalize_room_name(&"x".repeat(200)).chars().count(),
            ROOM_NAME_MAX
        );
        // Truncation never leaves trailing whitespace behind.
        let n = normalize_room_name(&format!("{} tail", "y".repeat(79)));
        assert_eq!(n, "y".repeat(79));
    }
    #[test]
    fn room_names_are_unique_without_case_and_creation_is_capped() {
        let (st, d) = tmp_store();
        let a = st.create_room("  Study   Group ", "A").unwrap();
        assert_eq!(a.name, "Study Group");
        assert_eq!(a.questions, 0);
        assert!(!a.last_activity.is_empty());
        for dup in ["study group", "STUDY  GROUP", " Study Group"] {
            let e = st.create_room(dup, "A").unwrap_err();
            assert!(matches!(e, NafsError::Conflict(_)), "{dup}: {e}");
        }
        assert!(matches!(
            st.create_room(" \n ", "A").unwrap_err(),
            NafsError::BadRequest(_)
        ));
        // Rooms do not appear in the chat conversation list, and the room's conversation carries its title.
        assert!(st.list_conversations(10).unwrap().is_empty());
        assert_eq!(
            st.get_conversation(a.conversation_id).unwrap().title,
            "Room: Study Group"
        );
        for i in 1..ROOM_CAP {
            st.create_room(&format!("room {i}"), "A").unwrap();
        }
        let e = st.create_room("one too many", "A").unwrap_err();
        assert!(
            matches!(e, NafsError::BadRequest(ref m) if m.contains("limit")),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn rooms_can_be_renamed_under_the_same_rules() {
        let (st, d) = tmp_store();
        let a = st.create_room("Alpha", "A").unwrap();
        let b = st.create_room("Beta", "A").unwrap();
        assert!(matches!(
            st.rename_room(b.room_id, "alpha").unwrap_err(),
            NafsError::Conflict(_)
        ));
        assert!(matches!(
            st.rename_room(Uuid::new_v4(), "Gamma").unwrap_err(),
            NafsError::NotFound(_)
        ));
        assert!(matches!(
            st.rename_room(a.room_id, "   ").unwrap_err(),
            NafsError::BadRequest(_)
        ));
        // A room may change the case of its own name, and the conversation title follows.
        let r = st.rename_room(a.room_id, "ALPHA  Prime").unwrap();
        assert_eq!(r.name, "ALPHA Prime");
        assert_eq!(
            st.get_conversation(a.conversation_id).unwrap().title,
            "Room: ALPHA Prime"
        );
        let r2 = st.rename_room(a.room_id, "alpha prime").unwrap();
        assert_eq!(r2.name, "alpha prime");
        // The freed name can be taken again.
        st.rename_room(a.room_id, "Alpha 2").unwrap();
        st.create_room("Alpha Prime", "A").unwrap();
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn rooms_report_activity_and_sort_by_it() {
        let (st, d) = tmp_store();
        let a = st.create_room("quiet", "A").unwrap();
        let b = st.create_room("busy", "A").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        fake_reply(&st, b.conversation_id, "unverified", "fast");
        let list = st.list_rooms().unwrap();
        assert_eq!(
            list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            vec!["busy", "quiet"]
        );
        assert_eq!(list[0].questions, 1);
        assert!(list[0].last_activity > list[1].last_activity);
        assert_eq!(st.get_room(b.room_id).unwrap().questions, 1);
        assert_eq!(st.get_room(a.room_id).unwrap().questions, 0);
        assert!(matches!(
            st.get_room(Uuid::new_v4()).unwrap_err(),
            NafsError::NotFound(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn deleting_a_conversation_removes_its_ledger_rows_and_refuses_a_rooms_conversation() {
        let (st, d) = tmp_store();
        let chat = st.ensure_conversation(None, "a chat", None).unwrap();
        let rid = fake_reply(&st, chat, "verified", "slow");
        st.db().execute("INSERT INTO memory_index (reply_id,conversation_id,created_at,question,answer) VALUES (?1,?2,'t','q','a')", params![rid.to_string(), chat.to_string()]).unwrap();
        st.db()
            .execute(
                "INSERT INTO feedback (reply_id,created_at,rating) VALUES (?1,'t',1)",
                params![rid.to_string()],
            )
            .unwrap();
        let count = |table: &str| -> i64 {
            st.db()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(
            (count("replies"), count("memory_index"), count("feedback")),
            (1, 1, 1)
        );
        st.delete_conversation(chat).unwrap();
        assert_eq!(
            (
                count("conversations"),
                count("messages"),
                count("replies"),
                count("memory_index"),
                count("feedback")
            ),
            (0, 0, 0, 0, 0),
            "nothing of the conversation survives its deletion"
        );
        // A room's conversation goes with the room, never alone (that would orphan the room).
        let room = st.create_room("kept", "A").unwrap();
        assert!(st.delete_conversation(room.conversation_id).is_err());
        assert_eq!(count("conversations"), 1);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn deleting_a_room_removes_its_content_everywhere_and_nothing_else() {
        let (st, d) = tmp_store();
        let room = st.create_room("doomed", "A").unwrap();
        let keep_room = st.create_room("survivor", "A").unwrap();
        let chat = st.ensure_conversation(None, "a chat", None).unwrap();
        // Seed the room with a reply that has every kind of dependent row, and the others with one reply each.
        let seed = |conv: Uuid, with_deps: bool| -> Uuid {
            let rid = fake_reply(&st, conv, "verified", "slow");
            if with_deps {
                let did = Uuid::new_v4().to_string();
                let c = st.conn.lock().unwrap();
                c.execute(
                    "UPDATE replies SET json=?2 WHERE id=?1",
                    params![
                        rid.to_string(),
                        format!("{{\"decision\":{{\"decision_id\":\"{did}\"}}}}")
                    ],
                )
                .unwrap();
                c.execute(
                    "INSERT INTO decisions (id,created_at,json) VALUES (?1,'t','{}')",
                    params![did],
                )
                .unwrap();
                c.execute("INSERT INTO audits (id,decision_id,created_at,status,domain,request_json,kept_answer) VALUES (?1,?2,'t','done','open','{}','x')", params![Uuid::new_v4().to_string(), did]).unwrap();
                c.execute(
                    "INSERT INTO feedback (reply_id,created_at,rating) VALUES (?1,'t',1)",
                    params![rid.to_string()],
                )
                .unwrap();
                c.execute("INSERT INTO reviews (reply_id,decision,reviewer,created_at) VALUES (?1,'approve','t','t')", params![rid.to_string()]).unwrap();
                c.execute("INSERT INTO memory_index (reply_id,conversation_id,created_at,question,answer) VALUES (?1,?2,'t','q','a')", params![rid.to_string(), conv.to_string()]).unwrap();
                c.execute("INSERT INTO preferences (id,created_at,prompt,fast_reply_id,slow_reply_id,preferred) VALUES (?1,'t','p',?2,?3,'slow')", params![Uuid::new_v4().to_string(), rid.to_string(), Uuid::new_v4().to_string()]).unwrap();
            }
            rid
        };
        let doomed_reply = seed(room.conversation_id, true);
        seed(room.conversation_id, false);
        let other_room_reply = seed(keep_room.conversation_id, true);
        let chat_reply = seed(chat, true);
        let count = |sql: &str| -> i64 {
            st.conn
                .lock()
                .unwrap()
                .query_row(sql, [], |r| r.get(0))
                .unwrap()
        };
        let before = (
            count("SELECT COUNT(*) FROM replies"),
            count("SELECT COUNT(*) FROM decisions"),
            count("SELECT COUNT(*) FROM memory_index"),
        );
        assert_eq!(before, (4, 3, 3));
        let rep = st.delete_room(room.room_id).unwrap();
        assert_eq!(
            rep,
            RoomPurge {
                messages: 4,
                replies: 2,
                memory_entries: 1
            }
        );
        // The room, its conversation and every dependent row are gone ...
        assert!(matches!(
            st.get_room(room.room_id).unwrap_err(),
            NafsError::NotFound(_)
        ));
        assert!(st.get_conversation(room.conversation_id).is_err());
        let gone = |table: &str, col: &str, id: Uuid| {
            count(&format!("SELECT COUNT(*) FROM {table} WHERE {col}='{id}'"))
        };
        for (t, c) in [
            ("replies", "id"),
            ("feedback", "reply_id"),
            ("reviews", "reply_id"),
            ("memory_index", "reply_id"),
            ("preferences", "fast_reply_id"),
        ] {
            assert_eq!(gone(t, c, doomed_reply), 0, "{t}");
        }
        // ... and the survivor room and the chat keep all of theirs.
        for (t, c) in [
            ("replies", "id"),
            ("feedback", "reply_id"),
            ("reviews", "reply_id"),
            ("memory_index", "reply_id"),
            ("preferences", "fast_reply_id"),
        ] {
            assert_eq!(gone(t, c, other_room_reply), 1, "{t}");
            assert_eq!(gone(t, c, chat_reply), 1, "{t}");
        }
        assert_eq!(count("SELECT COUNT(*) FROM decisions"), 2);
        assert_eq!(count("SELECT COUNT(*) FROM audits"), 2);
        assert!(st.get_room(keep_room.room_id).is_ok());
        assert_eq!(st.get_conversation(chat).unwrap().messages.len(), 2);
        // A second delete is a clean not-found, and a late reply for the deleted room can still be purged.
        assert!(matches!(
            st.delete_room(room.room_id).unwrap_err(),
            NafsError::NotFound(_)
        ));
        st.conn.lock().unwrap().execute(
            "INSERT INTO replies (id,conversation_id,created_at,domain,mode,assurance,escalated,wall_ms,rule,backend,audit,ephemeral,json) VALUES (?1,?2,'t','open','fast','unverified',0,1,'fixed','llama',0,0,'{}')",
            params![Uuid::new_v4().to_string(), room.conversation_id.to_string()]).unwrap();
        let late = st
            .purge_conversation_data(room.conversation_id, false)
            .unwrap();
        assert_eq!(late.replies, 1);
        assert_eq!(late.messages, 0);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn feedback_review_and_opt_out_shape_the_training_view() {
        let (st, d) = tmp_store();
        let conv = st.ensure_conversation(None, "t", None).unwrap();
        let cons = fake_reply(&st, conv, "consensus", "slow");
        let ver = fake_reply(&st, conv, "verified", "slow");
        st.add_feedback(ver, 1, Some("good")).unwrap();
        assert!(st.add_feedback(Uuid::new_v4(), 1, None).is_err());
        let q = st.review_queue(10).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0]["question"], "What is patience?");
        st.set_review(cons, true, "tester", None).unwrap();
        assert!(st.review_queue(10).unwrap().is_empty());
        let sum = st.tazkiya_summary().unwrap();
        assert_eq!(sum["domains"][0]["verified_slow"], 1);
        assert_eq!(sum["domains"][0]["consensus_approved"], 1);
        assert_eq!(sum["feedback"]["up"], 1);
        let c = st.get_conversation(conv).unwrap();
        assert_eq!(
            c.messages
                .iter()
                .filter_map(|m| m.feedback)
                .collect::<Vec<_>>(),
            vec![1]
        );
        // Opt-out removes the conversation from the training view (SR-004).
        st.set_training_opt_out(conv, true).unwrap();
        assert!(st.tazkiya_summary().unwrap()["domains"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(st.get_conversation(conv).unwrap().training_opt_out);
        // Bounded retention: nothing is older than 1 day yet.
        assert_eq!(st.purge_older_than(1).unwrap(), 0);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn the_polarity_guard_separates_opposite_questions() {
        assert!(polarity_conflict(
            "Is caching enabled by default?",
            "Is caching disabled by default?"
        ));
        assert!(polarity_conflict(
            "Does the gate escalate?",
            "Does the gate not escalate?"
        ));
        assert!(polarity_conflict(
            "Can it run offline?",
            "Can't it run offline?"
        ));
        assert!(!polarity_conflict(
            "Is caching enabled by default?",
            "Is caching enabled by default?"
        ));
        assert!(!polarity_conflict(
            "Is caching enabled?",
            "Which port does the gateway use?"
        ));
        assert!(!polarity_conflict(
            "How many cores does it use?",
            "How many threads does it use?"
        ));
    }

    #[test]
    fn bm25_retrieves_the_relevant_verified_answer() {
        let (st, d) = tmp_store();
        let conv = st.ensure_conversation(None, "t", None).unwrap();
        st.index_verified(
            Uuid::new_v4(),
            conv,
            "math",
            "How many minutes from 3:40 pm to 6:05 pm?",
            "Answer: 145",
            "math_numeric",
        )
        .unwrap();
        st.index_verified(
            Uuid::new_v4(),
            conv,
            "code",
            "Write a function to reverse a string",
            "def rev(s): return s[::-1]",
            "code_tests",
        )
        .unwrap();
        let r = st
            .retrieve("minutes between 3:40 pm and 6:05 pm", 2, None)
            .unwrap();
        assert_eq!(r[0]["answer"], "Answer: 145");
        assert!(r[0]["score"].as_f64().unwrap() > 0.3);
        assert!(
            st.retrieve("minutes between 3:40 pm and 6:05 pm", 2, Some(conv))
                .unwrap()
                .is_empty(),
            "own conversation excluded"
        );
        st.set_training_opt_out(conv, true).unwrap();
        assert!(
            st.retrieve("reverse a string", 2, None).unwrap().is_empty(),
            "opted-out conversations are not reused"
        );
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn drops_whole_old_turns() {
        let hist = vec![
            m("user", &"a".repeat(400)),
            m("assistant", &"b".repeat(400)),
            m("user", "hi"),
            m("assistant", "hello"),
        ];
        let p = assemble_prompt("sys", &hist, &[m("user", "next")], 60);
        assert_eq!(p.len(), 4);
        assert_eq!(p[1].content, "hi");
    }
}
