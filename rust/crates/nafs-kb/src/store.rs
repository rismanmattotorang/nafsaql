//! The SurrealDB client (A-104): the RPC `query` method over HTTP with bound variables, so document text never has to
//! be escaped into SurrealQL. The wire format is **CBOR**, not JSON: SurrealDB's JSON decoding turns any string that
//! looks like a record id into one (`"Caption: Model of the gate."` arrives as the record `Caption:Model`), which would
//! corrupt passages and queries. CBOR keeps strings as strings and tags record ids. Record keys travel back as plain
//! strings (`record::id(id)`), and references are rebuilt with `type::record(table, key)`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use serde_json::{json, Value};

use crate::chunk::Chunk;
use crate::KbError;

/// SurrealDB's own datetime text style (fixed microseconds, `Z`): what a `datetime` field decoded from CBOR
/// `[seconds, nanoseconds]` is turned back into, matching what this project wrote before Phase 38 (chrono's
/// `to_rfc3339_opts(SecondsFormat::Micros, true)`).
const DATETIME_MICROS_Z: &[time::format_description::FormatItem<'static>] = time::macros::format_description!(
    "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]Z"
);

/// Connection settings (`[knowledge]`, IF-K02).
#[derive(Debug, Clone)]
pub struct StoreConfig {
    pub url: String,
    pub namespace: String,
    pub database: String,
    pub user: String,
    pub password: String,
}

/// What the store says when a transaction lost against another one and may simply be run again.
const CONFLICT: &str = "can be retried";

/// Run `f` again, up to five times with a growing wait, while the store answers that the transaction can be retried.
async fn retry_conflicts<T, F, R>(f: F) -> Result<T, KbError>
where
    F: Fn() -> R,
    R: std::future::Future<Output = Result<T, KbError>>,
{
    let mut wait = Duration::from_millis(50);
    for _ in 0..5 {
        match f().await {
            Err(KbError::Store(m)) if m.contains(CONFLICT) => {
                tokio::time::sleep(wait).await;
                wait *= 2;
            }
            other => return other,
        }
    }
    f().await
}

/// The result of the statement before COMMIT.
fn last_result(mut r: Vec<Value>) -> Value {
    r.pop();
    r.pop().unwrap_or(Value::Null)
}

#[derive(Clone)]
pub struct Store {
    http: reqwest::Client,
    cfg: StoreConfig,
}

/// Schema of Phase 1 (spec §6). Idempotent: run at every start.
pub const SCHEMA: &str = r#"
DEFINE ANALYZER IF NOT EXISTS kb_text TOKENIZERS blank, class FILTERS lowercase, ascii, snowball(english);
DEFINE TABLE IF NOT EXISTS kb SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS name        ON kb TYPE string;
DEFINE FIELD IF NOT EXISTS description ON kb TYPE string DEFAULT "";
DEFINE FIELD IF NOT EXISTS created_at  ON kb TYPE datetime;
DEFINE FIELD IF NOT EXISTS updated_at  ON kb TYPE datetime;
DEFINE FIELD IF NOT EXISTS embedder    ON kb TYPE option<string>;
DEFINE FIELD IF NOT EXISTS dims        ON kb TYPE option<int>;
-- FR-K54: the ontology a base's graph is built under, as JSON; "" means the default types.
DEFINE FIELD IF NOT EXISTS ontology ON kb TYPE string DEFAULT "";
DEFINE FIELD IF NOT EXISTS deleting ON kb TYPE bool DEFAULT false;
-- A base made before the field existed holds NONE, which fails the type on its next write (an upload, a rename): give it false.
UPDATE kb SET deleting = false WHERE deleting = NONE;
DEFINE INDEX IF NOT EXISTS kb_name     ON kb FIELDS name UNIQUE;
DEFINE TABLE IF NOT EXISTS document SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb         ON document TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS title      ON document TYPE string;
DEFINE FIELD IF NOT EXISTS filename   ON document TYPE string;
DEFINE FIELD IF NOT EXISTS kind       ON document TYPE string;
DEFINE FIELD IF NOT EXISTS bytes      ON document TYPE int;
DEFINE FIELD IF NOT EXISTS sha256     ON document TYPE string;
DEFINE FIELD IF NOT EXISTS path       ON document TYPE string;
DEFINE FIELD IF NOT EXISTS status     ON document TYPE string;
DEFINE FIELD IF NOT EXISTS error      ON document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS pages      ON document TYPE option<int>;
DEFINE FIELD IF NOT EXISTS n_chunks   ON document TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS n_chars    ON document TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS n_embedded ON document TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS parse_ms   ON document TYPE option<int>;
DEFINE FIELD IF NOT EXISTS created_at ON document TYPE datetime;
DEFINE FIELD IF NOT EXISTS updated_at ON document TYPE datetime;
DEFINE INDEX IF NOT EXISTS document_kb  ON document FIELDS kb;
DEFINE INDEX IF NOT EXISTS document_sha ON document FIELDS kb, sha256;
DEFINE TABLE IF NOT EXISTS chunk SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb        ON chunk TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS doc       ON chunk TYPE record<document>;
DEFINE FIELD IF NOT EXISTS ord       ON chunk TYPE int;
DEFINE FIELD IF NOT EXISTS text      ON chunk TYPE string;
DEFINE FIELD IF NOT EXISTS heading   ON chunk TYPE string DEFAULT "";
DEFINE FIELD IF NOT EXISTS page      ON chunk TYPE option<int>;
DEFINE FIELD IF NOT EXISTS chars     ON chunk TYPE int;
DEFINE FIELD IF NOT EXISTS embedding ON chunk TYPE option<array<float>>;
-- Phase 28: vectors of the passage's sentence windows; NONE until made, [] when the passage has none.
DEFINE FIELD IF NOT EXISTS pieces ON chunk TYPE option<array<array<float>>>;
DEFINE INDEX IF NOT EXISTS chunk_kb   ON chunk FIELDS kb;
DEFINE INDEX IF NOT EXISTS chunk_doc  ON chunk FIELDS doc;
-- FR-K51 (contextual BM25): the words are searched over the same text the passage is embedded as - its document
-- title, its heading path, its context line, then the body - so a passage that says "it" is still found by what it
-- is about. `search_text` falls back to the body for a base indexed before Phase 21; `reindex` fills it.
DEFINE FIELD IF NOT EXISTS search_text ON chunk TYPE string DEFAULT "";
DEFINE FIELD IF NOT EXISTS context ON chunk TYPE string DEFAULT "";
DEFINE INDEX IF NOT EXISTS chunk_text ON chunk FIELDS search_text FULLTEXT ANALYZER kb_text BM25;
DEFINE FIELD IF NOT EXISTS graph_done ON chunk TYPE bool DEFAULT false;
DEFINE FIELD IF NOT EXISTS n_graphed ON document TYPE int DEFAULT 0;
DEFINE TABLE IF NOT EXISTS entity SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb        ON entity TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS key       ON entity TYPE string;
DEFINE FIELD IF NOT EXISTS name      ON entity TYPE string;
DEFINE FIELD IF NOT EXISTS type      ON entity TYPE string;
DEFINE FIELD IF NOT EXISTS mentions  ON entity TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS community ON entity TYPE option<int>;
DEFINE FIELD IF NOT EXISTS embedding ON entity TYPE option<array<float>>;
DEFINE INDEX IF NOT EXISTS entity_kb   ON entity FIELDS kb;
DEFINE INDEX IF NOT EXISTS entity_name ON entity FIELDS name FULLTEXT ANALYZER kb_text BM25;
DEFINE TABLE IF NOT EXISTS mentions TYPE RELATION FROM chunk TO entity SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb ON mentions TYPE record<kb>;
DEFINE INDEX IF NOT EXISTS mentions_kb ON mentions FIELDS kb;
DEFINE TABLE IF NOT EXISTS related TYPE RELATION FROM entity TO entity SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb        ON related TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS predicate ON related TYPE string;
DEFINE FIELD IF NOT EXISTS weight    ON related TYPE int DEFAULT 0;
DEFINE FIELD IF NOT EXISTS evidence  ON related TYPE array<record<chunk>> DEFAULT [];
-- FR-K55: the sentence of the passage that states the relation, checked to occur in it verbatim before it is kept.
DEFINE FIELD IF NOT EXISTS quote ON related TYPE string DEFAULT "";
DEFINE INDEX IF NOT EXISTS related_kb ON related FIELDS kb;
DEFINE TABLE IF NOT EXISTS community SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb      ON community TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS n       ON community TYPE int;
DEFINE FIELD IF NOT EXISTS size    ON community TYPE int;
DEFINE FIELD IF NOT EXISTS label   ON community TYPE string;
DEFINE INDEX IF NOT EXISTS community_kb ON community FIELDS kb;
-- Phase 41 (FR-K91..K93): provenance of graph facts, and what was not stored with the reason. Optional types, so
-- records written before these fields existed stay valid on their next write.
DEFINE FIELD IF NOT EXISTS aliases ON entity TYPE option<array<string>>;
DEFINE FIELD IF NOT EXISTS onto ON entity TYPE option<string>;
-- Properties read from a table row, as a JSON object in a string.
DEFINE FIELD IF NOT EXISTS props ON entity TYPE option<string>;
DEFINE FIELD IF NOT EXISTS span ON related TYPE option<array<int>>;
DEFINE FIELD IF NOT EXISTS accepted_by ON related TYPE option<string>;
DEFINE FIELD IF NOT EXISTS onto ON related TYPE option<string>;
DEFINE TABLE IF NOT EXISTS held SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb         ON held TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS doc        ON held TYPE record<document>;
DEFINE FIELD IF NOT EXISTS chunk      ON held TYPE record<chunk>;
DEFINE FIELD IF NOT EXISTS kind       ON held TYPE string;
DEFINE FIELD IF NOT EXISTS name       ON held TYPE string;
DEFINE FIELD IF NOT EXISTS reason     ON held TYPE string;
DEFINE FIELD IF NOT EXISTS detail     ON held TYPE string;
DEFINE FIELD IF NOT EXISTS quote      ON held TYPE string;
DEFINE FIELD IF NOT EXISTS created_at ON held TYPE datetime;
DEFINE INDEX IF NOT EXISTS held_kb  ON held FIELDS kb;
DEFINE INDEX IF NOT EXISTS held_doc ON held FIELDS doc;
-- Phase 48 (SPECS.md section 7): knowledge packs. All fields are optional, so a 0.4.0 database opens unchanged.
DEFINE FIELD IF NOT EXISTS criteria ON kb TYPE option<string>;
DEFINE FIELD IF NOT EXISTS unit          ON document TYPE option<record<unit>>;
DEFINE FIELD IF NOT EXISTS url           ON document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS depth         ON document TYPE option<int>;
DEFINE FIELD IF NOT EXISTS etag          ON document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS last_modified ON document TYPE option<string>;
DEFINE FIELD IF NOT EXISTS fetched_at    ON document TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS changed_at    ON document TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS gone          ON document TYPE option<bool>;
-- The person named the document: reading it again keeps that title.
DEFINE FIELD IF NOT EXISTS renamed       ON document TYPE option<bool>;
DEFINE INDEX IF NOT EXISTS document_unit ON document FIELDS unit;
DEFINE TABLE IF NOT EXISTS unit SCHEMAFULL;
DEFINE FIELD IF NOT EXISTS kb         ON unit TYPE record<kb>;
DEFINE FIELD IF NOT EXISTS url        ON unit TYPE string;
DEFINE FIELD IF NOT EXISTS title      ON unit TYPE string;
DEFINE FIELD IF NOT EXISTS summary    ON unit TYPE string DEFAULT "";
-- What the person asked for, how far the crawl is and how it ended, each a JSON object in a string.
DEFINE FIELD IF NOT EXISTS plan       ON unit TYPE string;
DEFINE FIELD IF NOT EXISTS progress   ON unit TYPE string DEFAULT "{}";
DEFINE FIELD IF NOT EXISTS outcome    ON unit TYPE string DEFAULT "{}";
DEFINE FIELD IF NOT EXISTS refresh    ON unit TYPE string DEFAULT "manual";
DEFINE FIELD IF NOT EXISTS status     ON unit TYPE string;
DEFINE FIELD IF NOT EXISTS error      ON unit TYPE option<string>;
DEFINE FIELD IF NOT EXISTS created_at ON unit TYPE datetime;
DEFINE FIELD IF NOT EXISTS started_at ON unit TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS checked_at ON unit TYPE option<datetime>;
DEFINE FIELD IF NOT EXISTS changed_at ON unit TYPE option<datetime>;
DEFINE INDEX IF NOT EXISTS unit_kb ON unit FIELDS kb;
"#;

/// A knowledge pack with its counts (IF-K01 `KbSummary`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KbSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub documents: u64,
    #[serde(default)]
    pub chunks: u64,
    #[serde(default)]
    pub chars: u64,
}

/// What the embedding pass needs of a passage: its id and the text it is embedded as (FR-K53).
#[derive(Debug, Clone)]
pub struct ChunkForEmbedding {
    pub id: String,
    pub heading: String,
    /// The context line the extractor wrote, empty until the graph pass has read the passage.
    pub context: String,
    pub text: String,
}

/// A document record (IF-K01 `Document`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Document {
    pub id: String,
    pub kb: String,
    pub title: String,
    pub filename: String,
    pub kind: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(skip_serializing)]
    pub path: String,
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub pages: Option<u64>,
    #[serde(default)]
    pub n_chunks: u64,
    #[serde(default)]
    pub n_chars: u64,
    /// Passages with a vector (Phase 2); fewer than `n_chunks` while indexing or when the embedder was down.
    #[serde(default)]
    pub n_embedded: u64,
    /// Passages read for the knowledge graph (Phase 3).
    #[serde(default)]
    pub n_graphed: u64,
    #[serde(default)]
    pub parse_ms: Option<u64>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub duplicate: bool,
    /// Phase 48: the crawled unit this page belongs to, where it came from and how fresh it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing)]
    pub depth: Option<u64>,
    #[serde(default, skip_serializing)]
    pub etag: Option<String>,
    #[serde(default, skip_serializing)]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<String>,
    /// The page does not exist at its source any more; the last good text is kept (FR-P33).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<bool>,
    #[serde(default, skip_serializing)]
    pub renamed: Option<bool>,
}

/// What `sync_chunks` did to a document's passages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Synced {
    pub kept: usize,
    pub added: usize,
    pub removed: usize,
}

/// A stored chunk as listed for one document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredChunk {
    pub id: String,
    pub ord: u64,
    pub text: String,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub page: Option<u64>,
    pub chars: u64,
}

/// A search result (IF-K01 `Hit`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub chunk_id: String,
    pub doc_id: String,
    pub doc_title: String,
    pub ord: u64,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub page: Option<u64>,
    pub text: String,
    pub score: f64,
    #[serde(default)]
    pub rank: usize,
    /// BM25 score when the lexical search found it (hybrid mode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_score: Option<f64>,
    /// Cosine similarity to the query when the vector search found it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector_score: Option<f64>,
    /// The web page this passage is from, and when it was last read (`Kb::add_sources`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
}

/// New-document fields supplied by the upload.
#[derive(Debug, Clone)]
pub struct NewDocument {
    pub title: String,
    pub filename: String,
    pub kind: String,
    pub bytes: u64,
    pub sha256: String,
    pub path: String,
    /// Phase 48: where a crawled page came from; `None` for an upload.
    pub source: Option<Source>,
}

/// The web address a document was read from.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Source {
    pub unit: String,
    pub url: String,
    pub depth: usize,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

const DOC_FIELDS: &str = "record::id(id) AS id, record::id(kb) AS kb, title, filename, kind, bytes, sha256, path, status, \
    error, pages, n_chunks, n_chars, n_embedded, n_graphed, parse_ms, <string> created_at AS created_at, <string> updated_at AS updated_at, \
    IF unit THEN record::id(unit) ELSE NONE END AS unit, url, depth, etag, last_modified, gone, renamed, \
    IF fetched_at THEN <string> fetched_at ELSE NONE END AS fetched_at, IF changed_at THEN <string> changed_at ELSE NONE END AS changed_at";

/// English function words: they appear in nearly every passage, carry no information for ranking, and (the words
/// being OR-ed) make the store score all of those passages. Measured at 50,000 passages: a query with one very
/// common word took 18 s against 1.4 s for the rare word alone.
pub(crate) const FUNCTION_WORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "of", "to", "in", "on", "at", "by", "for", "with",
    "from", "as", "is", "are", "was", "were", "be", "been", "being", "do", "does", "did", "have",
    "has", "had", "it", "its", "this", "that", "these", "those", "what", "which", "who", "whom",
    "how", "when", "where", "why", "many", "much", "than", "then", "there", "their", "they", "you",
    "your", "we", "our", "i", "he", "she", "his", "her", "not", "no", "can", "could", "would",
    "should", "will", "about", "into", "over", "under", "between", "per", "also", "so", "such",
];

/// The query with its function words removed; the query itself when nothing else would be left.
pub fn content_words(query: &str) -> String {
    let kept: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-' && c != '.' && c != '_')
        .filter(|w| !w.is_empty() && !FUNCTION_WORDS.contains(&w.to_lowercase().as_str()))
        .collect();
    if kept.is_empty() {
        query.to_string()
    } else {
        kept.join(" ")
    }
}

impl Store {
    pub fn new(cfg: StoreConfig) -> Store {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client");
        Store { http, cfg }
    }

    pub fn config(&self) -> &StoreConfig {
        &self.cfg
    }

    /// Run SurrealQL with bound variables in this store's namespace and database; returns each statement's result.
    pub async fn query(&self, sql: &str, vars: Value) -> Result<Vec<Value>, KbError> {
        self.query_within(sql, vars, None).await
    }

    /// Writes that collide with the store's own background work, or with another write, are refused with a "Transaction
    /// write conflict ... can be retried": seen when a document was deleted just after it was embedded, and by the
    /// 50,000-passage scale test. This runs the statements as one transaction, so that a refused one leaves nothing
    /// behind, and tries again after a short wait. Returns what the last statement returned.
    pub(crate) async fn write(&self, sql: &str, vars: Value) -> Result<Value, KbError> {
        self.write_within(sql, vars, None).await
    }

    async fn write_within(
        &self,
        sql: &str,
        vars: Value,
        secs: Option<u64>,
    ) -> Result<Value, KbError> {
        let sql = format!("BEGIN; {sql} COMMIT;");
        retry_conflicts(|| self.query_within(&sql, vars.clone(), secs))
            .await
            .map(last_result)
    }

    /// `query` with its own client limit in seconds, for work that is slow by nature (deleting passages one by one out
    /// of an HNSW index).
    pub async fn query_within(
        &self,
        sql: &str,
        vars: Value,
        secs: Option<u64>,
    ) -> Result<Vec<Value>, KbError> {
        let full = format!(
            "USE NS {} DB {};\n{sql}",
            ident(&self.cfg.namespace),
            ident(&self.cfg.database)
        );
        let mut res = self.rpc(&full, vars, secs).await?;
        res.remove(0); // the USE statement
        Ok(res)
    }

    async fn rpc(&self, sql: &str, vars: Value, secs: Option<u64>) -> Result<Vec<Value>, KbError> {
        let body = cbor::encode(&json!({ "id": 1, "method": "query", "params": [sql, vars] }));
        let mut req = self
            .http
            .post(format!("{}/rpc", self.cfg.url.trim_end_matches('/')));
        if let Some(secs) = secs {
            req = req.timeout(Duration::from_secs(secs));
        }
        let resp = req
            .basic_auth(&self.cfg.user, Some(&self.cfg.password))
            .header("Content-Type", "application/cbor")
            .header("Accept", "application/cbor")
            .body(body)
            .send()
            .await
            .map_err(|e| {
                KbError::Unavailable(format!("the knowledge store is not reachable: {e}"))
            })?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| {
            KbError::Store(format!(
                "bad reply from the knowledge store ({status}): {e}"
            ))
        })?;
        let v = cbor::decode(&bytes).map_err(|e| {
            if status.as_u16() == 401 || status.as_u16() == 403 {
                KbError::Unavailable(
                    "the knowledge store refused the credentials (check [knowledge] password_file)"
                        .into(),
                )
            } else {
                KbError::Store(format!(
                    "bad reply from the knowledge store ({status}): {e}"
                ))
            }
        })?;
        if let Some(err) = v.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(
                if status.as_u16() == 401
                    || msg.contains("authentication")
                    || msg.contains("credentials")
                {
                    KbError::Unavailable(format!(
                        "the knowledge store refused the credentials: {msg}"
                    ))
                } else {
                    KbError::Store(msg.to_string())
                },
            );
        }
        let results = v
            .get("result")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let failed: Vec<String> = results
            .iter()
            .filter(|r| r.get("status").and_then(Value::as_str) != Some("OK"))
            .map(|r| match r.get("result") {
                Some(Value::String(m)) => m.clone(),
                Some(m) => m.to_string(),
                None => "query failed".into(),
            })
            .collect();
        // In a transaction every statement fails with it, and only one says why: a conflict is the reason to report.
        if let Some(m) = failed
            .iter()
            .find(|m| m.contains(CONFLICT))
            .or(failed.first())
        {
            return Err(KbError::Store(m.clone()));
        }
        Ok(results
            .into_iter()
            .map(|r| r.get("result").cloned().unwrap_or(Value::Null))
            .collect())
    }

    /// The server's version string, or an error when it is down.
    pub async fn version(&self) -> Result<String, KbError> {
        let resp = self
            .http
            .get(format!("{}/version", self.cfg.url.trim_end_matches('/')))
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .map_err(|e| {
                KbError::Unavailable(format!("the knowledge store is not reachable: {e}"))
            })?;
        resp.text()
            .await
            .map(|s| s.trim().to_string())
            .map_err(|e| KbError::Unavailable(e.to_string()))
    }

    /// Create the namespace, database and Phase 1 schema (idempotent).
    pub async fn bootstrap(&self) -> Result<(), KbError> {
        let ns = ident(&self.cfg.namespace);
        let db = ident(&self.cfg.database);
        self.rpc(&format!("DEFINE NAMESPACE IF NOT EXISTS {ns}; USE NS {ns}; DEFINE DATABASE IF NOT EXISTS {db};"), json!({}), None)
            .await?;
        self.query(SCHEMA, json!({})).await?;
        self.migrate_words_index().await
    }

    /// FR-K51: a database made before Phase 21 has its full-text index over `text`, and `DEFINE INDEX IF NOT
    /// EXISTS` leaves it alone, so lexical search would fail with "no suitable index" on `search_text`. Found by the
    /// live sweep on an existing database. The old index is dropped, every passage gets its `search_text`, and the
    /// index is defined over it. A database already migrated (or new) is left as it is.
    async fn migrate_words_index(&self) -> Result<(), KbError> {
        let r = self.query("INFO FOR TABLE chunk;", json!({})).await?;
        let def = r
            .into_iter()
            .last()
            .and_then(|v| {
                v.pointer("/indexes/chunk_text")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        if def.is_empty() || def.contains("FIELDS search_text") {
            return Ok(());
        }
        tracing::info!("migrating the full-text index to search_text (FR-K51)");
        self.query("REMOVE INDEX IF EXISTS chunk_text ON chunk;", json!({}))
            .await?;
        for kb in self.list_kbs().await? {
            self.backfill_search_text(&kb.id).await?;
        }
        self.query(
            "DEFINE INDEX IF NOT EXISTS chunk_text ON chunk FIELDS search_text FULLTEXT ANALYZER kb_text BM25;",
            json!({}),
        )
        .await
        .map(|_| ())
    }

    // ------------------------------------------------------------ knowledge packs

    pub async fn list_kbs(&self) -> Result<Vec<KbSummary>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, name, description, <string> created_at AS created_at, \
                 <string> updated_at AS updated_at, \
                 (SELECT VALUE count() FROM document WHERE kb = $parent.id GROUP ALL)[0] ?? 0 AS documents, \
                 (SELECT VALUE math::sum(n_chunks) FROM document WHERE kb = $parent.id GROUP ALL)[0] ?? 0 AS chunks, \
                 (SELECT VALUE math::sum(n_chars) FROM document WHERE kb = $parent.id GROUP ALL)[0] ?? 0 AS chars \
                 FROM kb WHERE deleting != true ORDER BY name ASC;",
                json!({}),
            )
            .await?;
        rows(r.into_iter().next())
    }

    pub async fn get_kb(&self, id: &str) -> Result<KbSummary, KbError> {
        self.list_kbs()
            .await?
            .into_iter()
            .find(|k| k.id == id)
            .ok_or(KbError::NotFound("knowledge pack"))
    }

    pub async fn create_kb(&self, name: &str, description: &str) -> Result<KbSummary, KbError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(KbError::BadInput(
                "a name of 1 to 80 characters is needed".into(),
            ));
        }
        if self
            .list_kbs()
            .await?
            .iter()
            .any(|k| k.name.eq_ignore_ascii_case(name))
        {
            return Err(KbError::Conflict(format!(
                "a knowledge pack called \"{name}\" already exists"
            )));
        }
        let r = self
            .write(
                "CREATE kb SET name = $name, description = $description, created_at = time::now(), updated_at = time::now() \
                 RETURN VALUE record::id(id);",
                json!({ "name": name, "description": description.trim() }),
            )
            .await?;
        let id = first_string(Some(r))
            .ok_or_else(|| KbError::Store("create returned no id".into()))?;
        self.get_kb(&id).await
    }

    pub async fn update_kb(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
    ) -> Result<KbSummary, KbError> {
        let current = self.get_kb(id).await?;
        let name = name.map(str::trim).unwrap_or(&current.name).to_string();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(KbError::BadInput(
                "a name of 1 to 80 characters is needed".into(),
            ));
        }
        if self
            .list_kbs()
            .await?
            .iter()
            .any(|k| k.id != id && k.name.eq_ignore_ascii_case(&name))
        {
            return Err(KbError::Conflict(format!(
                "a knowledge pack called \"{name}\" already exists"
            )));
        }
        let description = description
            .map(str::trim)
            .unwrap_or(&current.description)
            .to_string();
        self.write(
            "UPDATE type::record('kb', $id) SET name = $name, description = $description, updated_at = time::now();",
            json!({ "id": id, "name": name, "description": description }),
        )
        .await?;
        self.get_kb(id).await
    }

    /// Delete a knowledge pack with its documents and chunks, and return when it is gone; returns (documents, chunks)
    /// removed. A large base takes long (each passage leaves the HNSW index: about 16 passages a second on the
    /// reference machine, under an hour for 50,000), so the service uses `mark_kb_deleting` and finishes in the background.
    pub async fn delete_kb(&self, id: &str) -> Result<(u64, u64), KbError> {
        let kb = self.get_kb(id).await?;
        self.mark_kb_deleting(id).await?;
        self.finish_delete_kb(id).await?;
        Ok((kb.documents, kb.chunks))
    }

    /// Take a base out of use at once: it disappears from lists and searches, and its name is freed for a new base. Its
    /// rows go in `finish_delete_kb`, which a restart resumes (`deleting_kbs`).
    pub async fn mark_kb_deleting(&self, id: &str) -> Result<(), KbError> {
        self.write(
            "UPDATE type::record('kb', $id) SET deleting = true, name = string::concat(name, ' (deleting ', $id, ')');",
            json!({ "id": id }),
        )
        .await?;
        Ok(())
    }

    /// Bases marked for deletion whose rows are not all gone yet.
    pub async fn deleting_kbs(&self) -> Result<Vec<String>, KbError> {
        let r = self
            .query(
                "SELECT VALUE record::id(id) FROM kb WHERE deleting = true;",
                json!({}),
            )
            .await?;
        Ok(r.into_iter()
            .next()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect())
    }

    /// Remove a base's rows. The passages go in batches (one statement for 50,000 ran past the client's limit, and a
    /// base half deleted is worse than a slow delete); the rest is small. Safe to repeat.
    pub async fn finish_delete_kb(&self, id: &str) -> Result<(), KbError> {
        loop {
            let r = self
                .write_within(
                    "LET $ids = SELECT VALUE id FROM chunk WHERE kb = type::record('kb', $id) LIMIT 500; \
                     DELETE $ids; RETURN array::len($ids);",
                    json!({ "id": id }),
                    Some(600),
                )
                .await?;
            let left = r.as_u64().unwrap_or(0);
            if left < 500 {
                break;
            }
        }
        self.write(
            "LET $k = type::record('kb', $id); DELETE related WHERE kb = $k; DELETE mentions WHERE kb = $k; \
             DELETE entity WHERE kb = $k; DELETE community WHERE kb = $k; DELETE held WHERE kb = $k; DELETE chunk WHERE kb = $k; \
             DELETE document WHERE kb = $k; DELETE unit WHERE kb = $k; DELETE $k;",
            json!({ "id": id }),
        )
        .await?;
        Ok(())
    }

    // ------------------------------------------------------------ documents

    pub async fn list_documents(&self, kb: &str) -> Result<Vec<Document>, KbError> {
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM document WHERE kb = type::record('kb', $kb) ORDER BY created_at DESC;"),
                json!({ "kb": kb }),
            )
            .await?;
        rows(r.into_iter().next())
    }

    pub async fn get_document(&self, kb: &str, id: &str) -> Result<Document, KbError> {
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM type::record('document', $id) WHERE kb = type::record('kb', $kb);"),
                json!({ "kb": kb, "id": id }),
            )
            .await?;
        rows::<Document>(r.into_iter().next())?
            .into_iter()
            .next()
            .ok_or(KbError::NotFound("document"))
    }

    pub async fn find_by_sha(&self, kb: &str, sha256: &str) -> Result<Option<Document>, KbError> {
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM document WHERE kb = type::record('kb', $kb) AND sha256 = $sha LIMIT 1;"),
                json!({ "kb": kb, "sha": sha256 }),
            )
            .await?;
        Ok(rows::<Document>(r.into_iter().next())?.into_iter().next())
    }

    pub async fn create_document(&self, kb: &str, d: &NewDocument) -> Result<Document, KbError> {
        let r = self
            .write(
                "CREATE document SET kb = type::record('kb', $kb), title = $title, filename = $filename, kind = $kind, \
                 bytes = $bytes, sha256 = $sha256, path = $path, status = 'queued', created_at = time::now(), \
                 unit = IF $src THEN type::record('unit', $src.unit) ELSE NONE END, url = $src.url ?? NONE, \
                 depth = $src.depth ?? NONE, etag = $src.etag ?? NONE, last_modified = $src.last_modified ?? NONE, \
                 fetched_at = IF $src THEN time::now() ELSE NONE END, \
                 updated_at = time::now() RETURN VALUE record::id(id);",
                json!({ "kb": kb, "title": d.title, "filename": d.filename, "kind": d.kind, "bytes": d.bytes,
                        "sha256": d.sha256, "path": d.path, "src": d.source }),
            )
            .await?;
        let id = first_string(Some(r))
            .ok_or_else(|| KbError::Store("create returned no id".into()))?;
        self.get_document(kb, &id).await
    }

    pub async fn set_status(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
    ) -> Result<(), KbError> {
        self.write(
            "UPDATE type::record('document', $id) SET status = $status, error = $error ?? NONE, updated_at = time::now();",
            json!({ "id": id, "status": status, "error": error }),
        )
        .await
        .map(|_| ())
    }

    /// Bring a document's passages to `chunks` and record the parse results (FR-P32). A passage whose heading path and
    /// text did not change keeps its row, and with it its vector, sentence windows, context line and graph facts; only
    /// its position is updated. When the title changed every passage is made again, because the title is part of the
    /// text that is indexed.
    pub async fn store_chunks(
        &self,
        kb: &str,
        doc: &str,
        title: &str,
        pages: Option<usize>,
        parse_ms: u64,
        chunks: &[Chunk],
    ) -> Result<Synced, KbError> {
        let r = self
            .query(
                "LET $d = type::record('document', $doc); RETURN $d.title; \
                 SELECT record::id(id) AS id, ord, page, heading, text FROM chunk WHERE doc = $d ORDER BY ord ASC;",
                json!({ "doc": doc }),
            )
            .await?;
        let same_title = r.get(1).and_then(Value::as_str) == Some(title);
        let old: Vec<StoredChunk> = rows::<Value>(r.into_iter().nth(2))?
            .into_iter()
            .filter_map(|mut v| {
                v["chars"] = json!(0);
                serde_json::from_value(v).ok()
            })
            .collect();
        // Repeated passages are matched in order, each to one row.
        let mut by_text: HashMap<(&str, &str), std::collections::VecDeque<&StoredChunk>> =
            HashMap::new();
        if same_title {
            for c in &old {
                by_text
                    .entry((c.heading.as_str(), c.text.as_str()))
                    .or_default()
                    .push_back(c);
            }
        }
        let (mut moved, mut fresh, mut kept) =
            (Vec::new(), Vec::new(), std::collections::HashSet::new());
        for c in chunks {
            match by_text
                .get_mut(&(c.heading.as_str(), c.text.as_str()))
                .and_then(|q| q.pop_front())
            {
                Some(o) => {
                    kept.insert(o.id.as_str());
                    if o.ord != c.ord as u64 || o.page != c.page.map(|p| p as u64) {
                        moved.push(json!({ "id": o.id, "ord": c.ord, "page": c.page }));
                    }
                }
                None => fresh.push(c),
            }
        }
        let gone: Vec<&str> = old
            .iter()
            .map(|c| c.id.as_str())
            .filter(|id| !kept.contains(id))
            .collect();
        let done = Synced {
            kept: kept.len(),
            added: fresh.len(),
            removed: gone.len(),
        };
        // Large documents go in batches so no single request grows without bound.
        for batch in gone.chunks(500) {
            self.write(
                "DELETE $ids.map(|$x| type::record('chunk', $x));",
                json!({ "ids": batch }),
            )
            .await?;
        }
        for batch in moved.chunks(500) {
            self.write(
                "FOR $r IN $rows { UPDATE type::record('chunk', $r.id) SET ord = $r.ord, page = $r.page ?? NONE; };",
                json!({ "rows": batch }),
            )
            .await?;
        }
        for batch in fresh.chunks(500) {
            let rows: Vec<Value> = batch
                .iter()
                .map(|c| json!({ "ord": c.ord, "text": c.text, "heading": c.heading, "page": c.page, "chars": c.chars,
                    // FR-K51: the words are indexed over the same text the passage is embedded as.
                    "search_text": crate::embed::passage_text(title, &c.heading, "", &c.text) }))
                .collect();
            self.write(
                "LET $k = type::record('kb', $kb); LET $d = type::record('document', $doc); \
                 FOR $r IN $rows { CREATE chunk CONTENT { kb: $k, doc: $d, ord: $r.ord, text: $r.text, heading: $r.heading, \
                 page: $r.page ?? NONE, chars: $r.chars, search_text: $r.search_text }; };",
                json!({ "kb": kb, "doc": doc, "rows": rows }),
            )
            .await?;
        }
        let n_chars: usize = chunks.iter().map(|c| c.chars).sum();
        self.write(
            "LET $d = type::record('document', $doc); \
             UPDATE $d SET title = $title, pages = $pages ?? NONE, parse_ms = $ms, n_chunks = $n, n_chars = $chars, \
               n_graphed = (SELECT VALUE count() FROM chunk WHERE doc = $d AND graph_done = true GROUP ALL)[0] ?? 0, \
               n_embedded = (SELECT VALUE count() FROM chunk WHERE doc = $d AND embedding != NONE GROUP ALL)[0] ?? 0, \
               updated_at = time::now(); \
             UPDATE type::record('kb', $kb) SET updated_at = time::now();",
            json!({ "doc": doc, "kb": kb, "title": title, "pages": pages, "ms": parse_ms, "n": chunks.len(), "chars": n_chars }),
        )
        .await?;
        Ok(done)
    }

    /// Give a document another title. The title is part of the text each passage is indexed as, so the words index is
    /// rewritten and the vectors are cleared for the caller to make again; the graph's facts stay.
    pub async fn rename_document(&self, doc: &str, title: &str) -> Result<(), KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, heading, context, text FROM chunk WHERE doc = type::record('document', $doc);",
                json!({ "doc": doc }),
            )
            .await?;
        let done: Vec<Value> = rows::<Value>(r.into_iter().next())?
            .iter()
            .map(|c| {
                let s = |k: &str| c[k].as_str().unwrap_or("");
                json!({ "id": s("id"), "st": crate::embed::passage_text(title, s("heading"), s("context"), s("text")) })
            })
            .collect();
        for batch in done.chunks(200) {
            self.write(
                "FOR $r IN $rows { UPDATE type::record('chunk', $r.id) SET search_text = $r.st, embedding = NONE, pieces = NONE; };",
                json!({ "rows": batch }),
            )
            .await?;
        }
        self.write(
            "UPDATE type::record('document', $doc) SET title = $t, renamed = true, n_embedded = 0, updated_at = time::now();",
            json!({ "doc": doc, "t": title }),
        )
        .await
        .map(|_| ())
    }

    /// Delete one document and its chunks; returns the number of chunks removed.
    pub async fn delete_document(&self, kb: &str, id: &str) -> Result<u64, KbError> {
        let d = self.get_document(kb, id).await?;
        self.write(
            "LET $d = type::record('document', $id); DELETE chunk WHERE doc = $d; DELETE $d; \
             UPDATE type::record('kb', $kb) SET updated_at = time::now();",
            json!({ "id": id, "kb": kb }),
        )
        .await?;
        Ok(d.n_chunks)
    }

    pub async fn list_chunks(
        &self,
        kb: &str,
        doc: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<StoredChunk>, u64), KbError> {
        let r = self
            .query(
                "LET $d = type::record('document', $doc); \
                 SELECT record::id(id) AS id, ord, text, heading, page, chars FROM chunk \
                   WHERE doc = $d AND kb = type::record('kb', $kb) ORDER BY ord ASC LIMIT $limit START $offset; \
                 SELECT VALUE count() FROM chunk WHERE doc = $d GROUP ALL;",
                json!({ "kb": kb, "doc": doc, "offset": offset, "limit": limit.clamp(1, 500) }),
            )
            .await?;
        let mut it = r.into_iter().skip(1);
        let chunks = rows(it.next())?;
        let total = it
            .next()
            .and_then(|v| v.get(0).and_then(Value::as_u64))
            .unwrap_or(0);
        Ok((chunks, total))
    }

    /// Full-text BM25 search within one knowledge pack (FR-K07, lexical mode). Terms are OR-ed and ranked by score.
    pub async fn search_lexical(
        &self,
        kb: &str,
        query: &str,
        k: usize,
    ) -> Result<Vec<Hit>, KbError> {
        self.search_lexical_within(kb, query, k, 10).await
    }

    /// A words search the store itself stops after `secs` seconds (`TIMEOUT`): dropping the client's request does not
    /// stop the store's work, and in the scale test ten abandoned queries on very common words kept it busy for
    /// minutes and starved the searches that followed.
    pub async fn search_lexical_within(
        &self,
        kb: &str,
        query: &str,
        k: usize,
        secs: u64,
    ) -> Result<Vec<Hit>, KbError> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        // Function words score next to nothing and, because the words are OR-ed, make the store score every passage
        // that holds one; they are left out of what is sent (the query as typed is kept when nothing else is left).
        let q = content_words(q);
        let q = self.without_common_terms(kb, &q).await;
        let r = self
            .query(
                &"SELECT record::id(id) AS chunk_id, record::id(doc) AS doc_id, doc.title AS doc_title, ord, heading, page, text, \
                   search::score(1) AS score FROM chunk WHERE kb = type::record('kb', $kb) AND search_text @1,OR@ $q \
                   ORDER BY score DESC LIMIT $k TIMEOUT {secs}s;"
                    .replace("{secs}", &secs.clamp(1, 600).to_string()),
                json!({ "kb": kb, "q": q, "k": k.clamp(1, 100) }),
            )
            .await?;
        let mut hits: Vec<Hit> = rows(r.into_iter().next())?;
        for (i, h) in hits.iter_mut().enumerate() {
            h.rank = i + 1;
            h.lexical_score = Some(h.score);
        }
        Ok(hits)
    }

    /// Passages in a base, from its documents' own counts (one row per document through the `document_kb` index).
    pub async fn passage_count(&self, kb: &str) -> Result<u64, KbError> {
        let r = self
            .query(
                "RETURN (SELECT VALUE math::sum(n_chunks) FROM document WHERE kb = type::record('kb', $kb) GROUP ALL)[0] ?? 0;",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.last()
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|x| x as u64)))
            .unwrap_or(0))
    }

    /// In a large base, the words that most passages hold are left out of a words query when rarer words remain. The words
    /// are OR-ed and scored, so a word in half the passages makes the store score half the base: at 50,000 passages
    /// that was 30 s and more, against 2 s for the rare word alone. A word is common when a capped probe (`LIMIT`, no
    /// scoring, about a second at worst) fills its cap, which is a fiftieth of the base and at least 400 passages. Bases
    /// under 4,000 passages are searched whole, as every word there costs little.
    pub async fn without_common_terms(&self, kb: &str, query: &str) -> String {
        let terms: Vec<&str> = query.split_whitespace().collect();
        if terms.len() < 2 {
            return query.to_string();
        }
        let Ok(total) = self.passage_count(kb).await else {
            return query.to_string();
        };
        if total < 4_000 {
            return query.to_string();
        }
        let cap = (total / 50).max(400);
        let mut rare: Vec<&str> = Vec::new();
        for t in &terms {
            let probe = self
                .query(
                    "SELECT VALUE id FROM chunk WHERE kb = type::record('kb', $kb) AND search_text @1@ $t LIMIT $cap TIMEOUT 5s;",
                    json!({ "kb": kb, "t": t, "cap": cap }),
                )
                .await;
            // A probe that fails or times out says nothing: the word is kept, as it would have been before.
            let common = matches!(&probe, Ok(r) if r.first().and_then(|v| v.as_array()).is_some_and(|a| a.len() as u64 >= cap));
            if !common {
                rare.push(t);
            }
        }
        if rare.is_empty() {
            query.to_string()
        } else {
            rare.join(" ")
        }
    }

    // ------------------------------------------------------------ vectors (Phase 2)

    /// The HNSW index over passage vectors, for one embedding width (idempotent).
    pub async fn ensure_vector_index(&self, dims: usize) -> Result<(), KbError> {
        self.query(
            &format!("DEFINE INDEX IF NOT EXISTS chunk_vec ON chunk FIELDS embedding HNSW DIMENSION {dims} DIST COSINE TYPE F32 EFC 150 M 12;"),
            json!({}),
        )
        .await
        .map(|_| ())
    }

    /// A document's passages that have no vector yet: (id, heading, text), in order.
    pub async fn chunks_without_vectors(
        &self,
        doc: &str,
    ) -> Result<Vec<ChunkForEmbedding>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, heading, context, text, ord FROM chunk \
                 WHERE doc = type::record('document', $doc) AND embedding = NONE ORDER BY ord ASC;",
                json!({ "doc": doc }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .map(|v| {
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                ChunkForEmbedding {
                    id: s("id"),
                    heading: s("heading"),
                    context: s("context"),
                    text: s("text"),
                }
            })
            .collect())
    }

    /// Store passage vectors (one request per call; the caller batches).
    /// Phase 28: passages that have a vector and no sentence-window vectors yet, in order.
    pub async fn chunks_without_pieces(
        &self,
        doc: &str,
    ) -> Result<Vec<ChunkForEmbedding>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, heading, context, text, ord FROM chunk \
                 WHERE doc = type::record('document', $doc) AND embedding != NONE AND pieces = NONE ORDER BY ord ASC;",
                json!({ "doc": doc }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .map(|v| {
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                ChunkForEmbedding {
                    id: s("id"),
                    heading: s("heading"),
                    context: s("context"),
                    text: s("text"),
                }
            })
            .collect())
    }

    /// Phase 28: store the sentence-window vectors of passages (an empty list marks a passage that has none).
    pub async fn set_pieces(&self, rows: &[(String, Vec<Vec<f32>>)]) -> Result<(), KbError> {
        let rows: Vec<Value> = rows
            .iter()
            .map(|(id, v)| json!({ "id": id, "v": v }))
            .collect();
        self.write(
            "FOR $r IN $rows { UPDATE type::record('chunk', $r.id) SET pieces = $r.v; };",
            json!({ "rows": rows }),
        )
        .await?;
        Ok(())
    }

    pub async fn set_vectors(&self, rows: &[(String, Vec<f32>)]) -> Result<(), KbError> {
        let rows: Vec<Value> = rows
            .iter()
            .map(|(id, v)| json!({ "id": id, "v": v }))
            .collect();
        self.write(
            "FOR $r IN $rows { UPDATE type::record('chunk', $r.id) SET embedding = $r.v; };",
            json!({ "rows": rows }),
        )
        .await
        .map(|_| ())
    }

    /// The embedding model recorded on a knowledge pack, if a vector was ever written for it.
    pub async fn embedder_of(&self, kb: &str) -> Result<Option<String>, KbError> {
        let r = self
            .query(
                "RETURN type::record('kb', $kb).embedder;",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.last()
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
            .map(String::from))
    }

    /// Recount a document's vectors and record the embedder on its knowledge pack. The first model to write a vector
    /// names the base; it changes only when every vector is cleared (`clear_vectors`), so vectors of two models are
    /// never taken for one index.
    pub async fn finish_vectors(
        &self,
        kb: &str,
        doc: &str,
        model: &str,
        dims: usize,
    ) -> Result<u64, KbError> {
        let r = self
            .write(
                "LET $d = type::record('document', $doc); \
                 LET $n = (SELECT VALUE count() FROM chunk WHERE doc = $d AND embedding != NONE GROUP ALL)[0] ?? 0; \
                 UPDATE $d SET n_embedded = $n, updated_at = time::now(); \
                 UPDATE type::record('kb', $kb) SET embedder = embedder ?? $model, dims = $dims; \
                 RETURN $n;",
                json!({ "doc": doc, "kb": kb, "model": model, "dims": dims }),
            )
            .await?;
        Ok(r.as_u64().unwrap_or(0))
    }

    /// Ready documents whose passages are not all embedded (indexed again when the embedder is back).
    pub async fn documents_missing_vectors(
        &self,
        kb: Option<&str>,
    ) -> Result<Vec<Document>, KbError> {
        let filter = if kb.is_some() {
            "AND kb = type::record('kb', $kb)"
        } else {
            ""
        };
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM document WHERE status = 'ready' AND n_embedded < n_chunks {filter} ORDER BY created_at ASC;"),
                json!({ "kb": kb }),
            )
            .await?;
        rows(r.into_iter().next())
    }

    /// Every passage vector of a knowledge pack, in document and passage order, as one row-major buffer: (floats, rows).
    pub async fn vectors_of(&self, kb: &str, dims: usize) -> Result<(Vec<f32>, usize), KbError> {
        let r = self
            .query(
                "SELECT VALUE embedding FROM chunk WHERE kb = type::record('kb', $kb) AND embedding != NONE ORDER BY doc, ord;",
                json!({ "kb": kb }),
            )
            .await?;
        let rows = r
            .into_iter()
            .next()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len() * dims);
        let mut n = 0;
        for v in rows {
            let Some(a) = v.as_array() else { continue };
            if a.len() != dims {
                continue;
            }
            out.extend(a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32));
            n += 1;
        }
        Ok((out, n))
    }

    /// Passages of a knowledge pack that have a vector.
    pub async fn vector_count(&self, kb: &str) -> Result<u64, KbError> {
        let r = self
            // The documents carry their own count (`finish_vectors`, `clear_vectors`), so this reads one row per document
            // through the `document_kb` index. Counting `embedding != NONE` over the passages read every vector of the base
            // (200 MB at 50,000 passages: minutes under load), and every search asked.
            .query(
                "RETURN (SELECT VALUE math::sum(n_embedded) FROM document WHERE kb = type::record('kb', $kb) GROUP ALL)[0] ?? 0;",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.last()
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|x| x as u64)))
            .unwrap_or(0))
    }

    /// What the in-process index holds of a passage (Phase 25, FR-K67): (document, row), for one document or, with
    /// `doc = None`, the whole base in one request (small bases).
    pub async fn index_rows(
        &self,
        kb: &str,
        doc: Option<&str>,
    ) -> Result<Vec<(String, crate::index::Row)>, KbError> {
        let fields =
            "record::id(id) AS id, record::id(doc) AS doc, ord, heading, page, context, text, embedding, pieces";
        let r = match doc {
            Some(d) => {
                self.query(
                    &format!(
                        "SELECT {fields} FROM chunk WHERE doc = type::record('document', $doc);"
                    ),
                    json!({ "doc": d }),
                )
                .await?
            }
            None => {
                self.query(
                    &format!("SELECT {fields} FROM chunk WHERE kb = type::record('kb', $kb);"),
                    json!({ "kb": kb }),
                )
                .await?
            }
        };
        let mut out = Vec::new();
        for row in r
            .into_iter()
            .next()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
        {
            let s = |k: &str| row.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            out.push((
                s("doc"),
                crate::index::Row {
                    id: s("id"),
                    ord: row["ord"].as_u64().unwrap_or(0),
                    heading: s("heading"),
                    page: row["page"].as_u64(),
                    context: s("context"),
                    text: s("text"),
                    embedding: row["embedding"]
                        .as_array()
                        .map(|e| e.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect()),
                    pieces: row["pieces"]
                        .as_array()
                        .map(|ps| {
                            ps.iter()
                                .filter_map(Value::as_array)
                                .map(|e| {
                                    e.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                },
            ));
        }
        Ok(out)
    }

    /// The vectors of one document's passages: (passage id, vector). Read through the `chunk_doc` index (70 ms for 50
    /// passages at 50,000). Keyset paging over the whole base sorted every passage again for each page, and `doc IN [...]`
    /// scanned the table; neither finished in twenty minutes.
    pub async fn vectors_of_doc(&self, doc: &str) -> Result<Vec<(String, Vec<f32>)>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, embedding FROM chunk \
                 WHERE doc = type::record('document', $doc) AND embedding != NONE;",
                json!({ "doc": doc }),
            )
            .await?;
        let mut out = Vec::new();
        for row in r
            .into_iter()
            .next()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
        {
            let (Some(id), Some(e)) = (row["id"].as_str(), row["embedding"].as_array()) else {
                continue;
            };
            out.push((
                id.to_string(),
                e.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect(),
            ));
        }
        Ok(out)
    }

    /// Nearest passages by cosine similarity. `exact` scans the knowledge pack's vectors (exact, and fast for a few
    /// thousand passages); otherwise the HNSW index answers (approximate, for large bases).
    pub async fn search_vector(
        &self,
        kb: &str,
        v: &[f32],
        k: usize,
        exact: bool,
    ) -> Result<Vec<Hit>, KbError> {
        let k = k.clamp(1, 100);
        let fields = "record::id(id) AS chunk_id, record::id(doc) AS doc_id, doc.title AS doc_title, ord, heading, page, text";
        let sql = if exact {
            format!(
                "SELECT {fields}, vector::similarity::cosine(embedding, $v) AS score FROM chunk \
                 WHERE kb = type::record('kb', $kb) AND embedding != NONE ORDER BY score DESC LIMIT $k;"
            )
        } else {
            format!(
                "SELECT {fields}, 1 - vector::distance::knn() AS score FROM chunk \
                 WHERE kb = type::record('kb', $kb) AND embedding <|{k},{ef}|> $v ORDER BY score DESC;",
                ef = (k * 4).max(64)
            )
        };
        let r = self
            .query(&sql, json!({ "kb": kb, "v": v, "k": k }))
            .await?;
        let mut hits: Vec<Hit> = rows(r.into_iter().next())?;
        for (i, h) in hits.iter_mut().enumerate() {
            h.rank = i + 1;
            h.vector_score = Some(h.score);
        }
        Ok(hits)
    }

    // ------------------------------------------------------------ graph (Phase 3)

    /// A document's passages not yet read for the graph: (id, heading, text), in order.
    pub async fn chunks_for_graph(
        &self,
        doc: &str,
    ) -> Result<Vec<(String, String, String)>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, heading, text, ord FROM chunk \
                 WHERE doc = type::record('document', $doc) AND graph_done = false ORDER BY ord ASC;",
                json!({ "doc": doc }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .map(|v| {
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                (s("id"), s("heading"), s("text"))
            })
            .collect())
    }

    /// Which of these entity keys already exist in the knowledge pack: key -> (record key, type).
    pub async fn existing_entities(
        &self,
        kb: &str,
        ids: &[String],
    ) -> Result<HashMap<String, String>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, type FROM entity WHERE kb = type::record('kb', $kb) AND record::id(id) IN $ids;",
                json!({ "kb": kb, "ids": ids }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .filter_map(|v| {
                Some((
                    v.get("id")?.as_str()?.to_string(),
                    v.get("type")?.as_str()?.to_string(),
                ))
            })
            .collect())
    }

    /// The most similar entity of a type by name vector, if any reaches `min` (entity resolution, FR-K31).
    pub async fn similar_entity(
        &self,
        kb: &str,
        v: &[f32],
        kind: &str,
        min: f64,
    ) -> Result<Option<(String, f64)>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, vector::similarity::cosine(embedding, $v) AS s FROM entity \
                 WHERE kb = type::record('kb', $kb) AND type = $kind AND embedding != NONE ORDER BY s DESC LIMIT 1;",
                json!({ "kb": kb, "v": v, "kind": kind }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows.into_iter().next().and_then(|x| {
            let s = x.get("s")?.as_f64()?;
            (s >= min).then(|| {
                (
                    x.get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    s,
                )
            })
        }))
    }

    /// Record one passage's extraction: entities upserted (mention counts grow, aliases join), `mentions` edges from
    /// the passage, relations merged by id (weight grows, the passage joins their evidence; the first evidence keeps
    /// its quote, span and check), held facts with their reasons (FR-K91); the passage is marked read.
    ///
    /// An entity is `{id, key, name, type, v, aliases, props, onto}`; a relation `{id, s, t, p, quote, span, by,
    /// onto}`; a held fact `{kind, name, reason, detail, quote}`. The Phase 41 fields may be absent.
    pub async fn store_extraction(
        &self,
        kb: &str,
        doc: &str,
        chunk: &str,
        ents: &[Value],
        rels: &[Value],
        held: &[Value],
    ) -> Result<(), KbError> {
        self.write(
            "LET $k = type::record('kb', $kb); LET $c = type::record('chunk', $chunk); LET $d = type::record('document', $doc); \
             FOR $e IN $ents { \
               LET $id = type::record('entity', $e.id); \
               UPSERT $id SET kb = $k, key = key ?? $e.key, name = name ?? $e.name, type = type ?? $e.type, \
                 mentions += 1, embedding = embedding ?? ($e.v ?? NONE), onto = onto ?? $e.onto, props = props ?? $e.props; \
               IF array::len($e.aliases ?? []) > 0 { \
                 UPDATE $id SET aliases = array::slice(array::union(aliases ?? [], $e.aliases).filter(|$a| $a != name), 0, 16); \
               }; \
               RELATE $c->mentions->$id SET kb = $k; \
             }; \
             FOR $r IN $rels { \
               INSERT RELATION INTO related { id: type::record('related', $r.id), in: type::record('entity', $r.s), \
                 out: type::record('entity', $r.t), kb: $k, predicate: $r.p, weight: 1, evidence: [$c], quote: $r.quote, \
                 span: $r.span ?? NONE, accepted_by: $r.by ?? NONE, onto: $r.onto ?? NONE } \
               ON DUPLICATE KEY UPDATE weight += 1, evidence += $input.evidence, \
                 span = IF quote = '' THEN $input.span ELSE span END, \
                 accepted_by = IF quote = '' THEN $input.accepted_by ELSE accepted_by END, \
                 onto = $input.onto, \
                 quote = IF quote = '' THEN $input.quote ELSE quote END; \
             }; \
             FOR $h IN $held { \
               CREATE held SET kb = $k, doc = $d, chunk = $c, kind = $h.kind, name = $h.name, reason = $h.reason, \
                 detail = $h.detail, quote = $h.quote, created_at = time::now(); \
             }; \
             UPDATE $c SET graph_done = true; \
             UPDATE $d SET n_graphed = (SELECT VALUE count() FROM chunk WHERE doc = $d AND graph_done = true GROUP ALL)[0] ?? 0;",
            json!({ "kb": kb, "doc": doc, "chunk": chunk, "ents": ents, "rels": rels, "held": held }),
        )
        .await
        .map(|_| ())
    }

    /// FR-K92: the other names an entity is known by.
    pub async fn entity_aliases(&self, entity: &str) -> Result<Vec<String>, KbError> {
        let r = self
            .query(
                "SELECT VALUE aliases ?? [] FROM type::record('entity', $e);",
                json!({ "e": entity }),
            )
            .await?;
        Ok(r.into_iter()
            .last()
            .and_then(|v| v.as_array()?.first()?.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect())
    }

    /// FR-K91: what the graph build did not store, newest first; `reason` filters.
    pub async fn graph_held(
        &self,
        kb: &str,
        reason: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Value>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, record::id(doc) AS doc, doc.title AS doc_title, record::id(chunk) AS chunk, \
                   kind, name, reason, detail, quote, created_at FROM held \
                 WHERE kb = type::record('kb', $kb) AND ($reason = NONE OR reason = $reason) \
                 ORDER BY created_at DESC LIMIT $limit;",
                json!({ "kb": kb, "reason": reason, "limit": limit.clamp(1, 500) }),
            )
            .await?;
        rows(r.into_iter().last())
    }

    /// FR-K95: the whole model graph of a base (at most `max` entities, most mentioned first, and the relations
    /// between them), for export.
    pub async fn graph_dump(
        &self,
        kb: &str,
        max: usize,
    ) -> Result<
        (
            Vec<crate::graph_export::DumpEntity>,
            Vec<crate::graph_export::DumpRelation>,
        ),
        KbError,
    > {
        let r = self
            .query(
                "LET $k = type::record('kb', $kb); \
                 SELECT record::id(id) AS id, name, type, aliases ?? [] AS aliases, mentions, props FROM entity \
                   WHERE kb = $k ORDER BY mentions DESC, name ASC LIMIT $max; \
                 SELECT record::id(id) AS id, record::id(in) AS source, record::id(out) AS target, predicate, weight, quote, \
                   span, accepted_by ?? '' AS accepted_by, evidence.map(|$c| record::id($c)) AS evidence FROM related \
                   WHERE kb = $k ORDER BY weight DESC, id ASC;",
                json!({ "kb": kb, "max": max.clamp(1, 20_000) }),
            )
            .await?;
        let mut it = r.into_iter().skip(1);
        let raw: Vec<Value> = rows(it.next())?;
        let ents: Vec<crate::graph_export::DumpEntity> = raw
            .into_iter()
            .map(|mut v| {
                // Properties are stored as a JSON string.
                let p = v["props"]
                    .as_str()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                v["props"] = p;
                serde_json::from_value(v).unwrap_or_default()
            })
            .collect();
        let have: std::collections::HashSet<&str> = ents.iter().map(|e| e.id.as_str()).collect();
        let rels: Vec<crate::graph_export::DumpRelation> = rows::<Value>(it.next())?
            .into_iter()
            .filter_map(|v| serde_json::from_value::<crate::graph_export::DumpRelation>(v).ok())
            .filter(|r| have.contains(r.source.as_str()) && have.contains(r.target.as_str()))
            .collect();
        Ok((ents, rels))
    }

    /// FR-K54: the ontology a knowledge pack's graph is built under; `None` means the default types.
    pub async fn get_ontology(&self, kb: &str) -> Result<Option<crate::graph::Ontology>, KbError> {
        let r = self
            .query(
                "SELECT ontology FROM type::record('kb', $kb);",
                json!({ "kb": kb }),
            )
            .await?;
        let row: Vec<Value> = rows(r.into_iter().next())?;
        let raw = row
            .first()
            .and_then(|v| v.get("ontology"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if raw.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str(raw)
            .map(Some)
            .map_err(|e| KbError::Store(format!("the stored ontology could not be read: {e}")))
    }

    /// FR-K54: set a knowledge pack's ontology (an empty one restores the default).
    pub async fn set_ontology(
        &self,
        kb: &str,
        ontology: Option<&crate::graph::Ontology>,
    ) -> Result<(), KbError> {
        let raw = match ontology {
            Some(o) => serde_json::to_string(o).unwrap_or_default(),
            None => String::new(),
        };
        self.write(
            "UPDATE type::record('kb', $kb) SET ontology = $o, updated_at = time::now();",
            json!({ "kb": kb, "o": raw }),
        )
        .await
        .map(|_| ())
    }

    /// FR-K53: forget a knowledge pack's vectors so a reindex embeds every passage again - with the context lines
    /// the graph pass has written since. Returns how many passages were cleared.
    pub async fn clear_vectors(&self, kb: &str) -> Result<u64, KbError> {
        let r = self
            .write(
                "LET $k = type::record('kb', $kb); \
                 LET $n = (SELECT VALUE count() FROM chunk WHERE kb = $k AND embedding != NONE GROUP ALL)[0] ?? 0; \
                 UPDATE chunk SET embedding = NONE, pieces = NONE WHERE kb = $k; \
                 UPDATE document SET n_embedded = 0 WHERE kb = $k; \
                 UPDATE $k SET embedder = NONE; \
                 RETURN $n;",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.as_u64().unwrap_or(0))
    }

    /// FR-K51: fill `search_text` for passages stored before the words index moved to it, in batches. Returns how
    /// many were filled.
    pub async fn backfill_search_text(&self, kb: &str) -> Result<usize, KbError> {
        let mut done = 0usize;
        loop {
            let r = self
                .query(
                    "SELECT record::id(id) AS id, doc.title AS title, heading, context, text FROM chunk \
                     WHERE kb = type::record('kb', $kb) AND search_text = '' LIMIT 200;",
                    json!({ "kb": kb }),
                )
                .await?;
            let batch: Vec<Value> = rows(r.into_iter().next())?;
            if batch.is_empty() {
                return Ok(done);
            }
            let rows_in: Vec<Value> = batch
                .iter()
                .map(|c| {
                    let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
                    // Never empty: an empty `search_text` is what marks a passage as still to do, so a passage with
                    // no text at all would be picked again for ever.
                    let st = crate::embed::passage_text(s("title"), s("heading"), s("context"), s("text"));
                    json!({ "id": s("id"), "st": if st.trim().is_empty() { " ".to_string() } else { st } })
                })
                .collect();
            done += rows_in.len();
            self.write(
                "FOR $r IN $rows { UPDATE type::record('chunk', $r.id) SET search_text = $r.st; };",
                json!({ "rows": rows_in }),
            )
            .await?;
        }
    }

    /// FR-K53: the context line the extractor wrote for a passage, with the words index refreshed to the same text
    /// the passage would now be embedded as. The vector itself is left alone — it is refreshed by a reindex, so a
    /// passage keeps the vector it was embedded with until the owner asks for one.
    pub async fn set_chunk_context(
        &self,
        chunk: &str,
        context: &str,
        doc_title: &str,
    ) -> Result<(), KbError> {
        let r = self
            .query(
                "SELECT heading, text FROM type::record('chunk', $chunk);",
                json!({ "chunk": chunk }),
            )
            .await?;
        let row: Vec<Value> = rows(r.into_iter().next())?;
        let Some(c) = row.first() else {
            return Ok(());
        };
        let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let search_text = crate::embed::passage_text(doc_title, s("heading"), context, s("text"));
        self.write(
            "UPDATE type::record('chunk', $chunk) SET context = $ctx, search_text = $st;",
            json!({ "chunk": chunk, "ctx": context, "st": search_text }),
        )
        .await
        .map(|_| ())
    }

    /// Forget a knowledge pack's graph: entities, relations, mentions, communities; every passage unread again.
    pub async fn reset_graph(&self, kb: &str) -> Result<(), KbError> {
        self.write(
            "LET $k = type::record('kb', $kb); DELETE related WHERE kb = $k; DELETE mentions WHERE kb = $k; \
             DELETE entity WHERE kb = $k; DELETE community WHERE kb = $k; DELETE held WHERE kb = $k; \
             UPDATE chunk SET graph_done = false WHERE kb = $k; UPDATE document SET n_graphed = 0 WHERE kb = $k;",
            json!({ "kb": kb }),
        )
        .await
        .map(|_| ())
    }

    /// Ready documents whose passages are not all read for the graph.
    pub async fn documents_missing_graph(&self, kb: &str) -> Result<Vec<Document>, KbError> {
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM document WHERE kb = type::record('kb', $kb) AND status = 'ready' AND n_graphed < n_chunks ORDER BY created_at ASC;"),
                json!({ "kb": kb }),
            )
            .await?;
        rows(r.into_iter().next())
    }

    /// Remove what deleted passages leave behind: evidence pointing at them, relations without evidence, entities no
    /// passage mentions any more.
    pub async fn prune_graph(&self, kb: &str) -> Result<(), KbError> {
        self.write(
            "LET $k = type::record('kb', $kb); \
             DELETE mentions WHERE kb = $k AND !record::exists(in); \
             UPDATE related SET evidence = evidence.filter(|$c| record::exists($c)) WHERE kb = $k; \
             DELETE related WHERE kb = $k AND array::len(evidence) = 0; \
             UPDATE entity SET mentions = count(<-mentions) WHERE kb = $k; \
             DELETE entity WHERE kb = $k AND mentions = 0; \
             DELETE held WHERE kb = $k AND !record::exists(chunk);",
            json!({ "kb": kb }),
        )
        .await
        .map(|_| ())
    }

    /// Entity, relation and community counts of a knowledge pack.
    pub async fn graph_stats(&self, kb: &str) -> Result<Value, KbError> {
        let r = self
            .query(
                "LET $k = type::record('kb', $kb); RETURN { \
                   entities: (SELECT VALUE count() FROM entity WHERE kb = $k GROUP ALL)[0] ?? 0, \
                   relations: (SELECT VALUE count() FROM related WHERE kb = $k GROUP ALL)[0] ?? 0, \
                   communities: (SELECT VALUE count() FROM community WHERE kb = $k GROUP ALL)[0] ?? 0, \
                   held: (SELECT VALUE count() FROM held WHERE kb = $k GROUP ALL)[0] ?? 0, \
                   held_by_reason: (SELECT reason, count() AS n FROM held WHERE kb = $k GROUP BY reason) };",
                json!({ "kb": kb }),
            )
            .await?;
        Ok(r.into_iter().last().unwrap_or(Value::Null))
    }

    /// Every relation as (source key, target key, weight), for community detection.
    pub async fn graph_edges(&self, kb: &str) -> Result<Vec<(String, String, f64)>, KbError> {
        let r = self
            .query(
                "SELECT record::id(in) AS s, record::id(out) AS t, weight FROM related WHERE kb = type::record('kb', $kb);",
                json!({ "kb": kb }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .filter_map(|v| {
                Some((
                    v.get("s")?.as_str()?.to_string(),
                    v.get("t")?.as_str()?.to_string(),
                    v.get("weight")?.as_f64()?,
                ))
            })
            .collect())
    }

    /// Entities as (key, name, mentions).
    pub async fn graph_entities(&self, kb: &str) -> Result<Vec<(String, String, u64)>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS id, name, mentions FROM entity WHERE kb = type::record('kb', $kb) ORDER BY mentions DESC;",
                json!({ "kb": kb }),
            )
            .await?;
        let rows: Vec<Value> = rows(r.into_iter().next())?;
        Ok(rows
            .into_iter()
            .filter_map(|v| {
                Some((
                    v.get("id")?.as_str()?.to_string(),
                    v.get("name")?.as_str()?.to_string(),
                    v.get("mentions")?.as_u64()?,
                ))
            })
            .collect())
    }

    /// Replace the communities: each entity's community number, and one record per community (size, label).
    pub async fn set_communities(
        &self,
        kb: &str,
        assign: &[(String, usize)],
        comms: &[(usize, usize, String)],
    ) -> Result<(), KbError> {
        let assign: Vec<Value> = assign
            .iter()
            .map(|(id, c)| json!({ "id": id, "c": c }))
            .collect();
        let comms: Vec<Value> = comms
            .iter()
            .map(|(n, size, label)| json!({ "n": n, "size": size, "label": label }))
            .collect();
        self.write(
            "LET $k = type::record('kb', $kb); DELETE community WHERE kb = $k; \
             FOR $a IN $assign { UPDATE type::record('entity', $a.id) SET community = $a.c; }; \
             FOR $c IN $comms { CREATE community CONTENT { kb: $k, n: $c.n, size: $c.size, label: $c.label }; };",
            json!({ "kb": kb, "assign": assign, "comms": comms }),
        )
        .await
        .map(|_| ())
    }

    /// Entities whose names match the words (BM25) or, with a vector, are nearest in meaning: (key, name, type, score).
    pub async fn find_entities(
        &self,
        kb: &str,
        q: &str,
        v: Option<&[f32]>,
        k: usize,
    ) -> Result<Vec<Value>, KbError> {
        let k = k.clamp(1, 50);
        let mut out: Vec<Value> = Vec::new();
        if !q.trim().is_empty() {
            let r = self
                .query(
                    "SELECT record::id(id) AS id, name, type, mentions, community, search::score(1) AS score FROM entity \
                     WHERE kb = type::record('kb', $kb) AND name @1,OR@ $q ORDER BY score DESC LIMIT $k;",
                    json!({ "kb": kb, "q": q, "k": k }),
                )
                .await?;
            out = rows(r.into_iter().next())?;
        }
        if let Some(v) = v {
            let r = self
                .query(
                    "SELECT record::id(id) AS id, name, type, mentions, community, vector::similarity::cosine(embedding, $v) AS similarity \
                     FROM entity WHERE kb = type::record('kb', $kb) AND embedding != NONE ORDER BY similarity DESC LIMIT $k;",
                    json!({ "kb": kb, "v": v, "k": k }),
                )
                .await?;
            for e in rows::<Value>(r.into_iter().next())? {
                if !out.iter().any(|x| x["id"] == e["id"]) {
                    out.push(e);
                }
            }
        }
        Ok(out)
    }

    /// Relations touching any of the seed entities, strongest first: subject, predicate, object, weight, evidence.
    pub async fn facts_for(
        &self,
        kb: &str,
        seeds: &[String],
        limit: usize,
    ) -> Result<Vec<Value>, KbError> {
        let r = self
            .query(
                "LET $s = $seeds.map(|$x| type::record('entity', $x)); \
                 SELECT record::id(id) AS id, record::id(in) AS source_id, in.name AS source, predicate, \
                   record::id(out) AS target_id, out.name AS target, weight, quote, accepted_by ?? '' AS accepted_by, evidence.map(|$c| record::id($c)) AS evidence \
                 FROM related WHERE kb = type::record('kb', $kb) AND (in IN $s OR out IN $s) ORDER BY weight DESC LIMIT $limit;",
                json!({ "kb": kb, "seeds": seeds, "limit": limit.clamp(1, 200) }),
            )
            .await?;
        rows(r.into_iter().last())
    }

    /// Passages that mention any of the entities, most mentions first: chunk key -> entity count.
    pub async fn chunks_mentioning(
        &self,
        kb: &str,
        entities: &[String],
    ) -> Result<HashMap<String, usize>, KbError> {
        let r = self
            .query(
                "LET $s = $ents.map(|$x| type::record('entity', $x)); \
                 SELECT VALUE record::id(in) FROM mentions WHERE kb = type::record('kb', $kb) AND out IN $s;",
                json!({ "kb": kb, "ents": entities }),
            )
            .await?;
        let mut m = HashMap::new();
        for v in r
            .into_iter()
            .last()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
        {
            if let Some(id) = v.as_str() {
                *m.entry(id.to_string()).or_insert(0) += 1;
            }
        }
        Ok(m)
    }

    /// Passages by key (for evidence not already among the search results).
    pub async fn hits_by_id(&self, ids: &[String]) -> Result<Vec<Hit>, KbError> {
        let r = self
            .query(
                "SELECT record::id(id) AS chunk_id, record::id(doc) AS doc_id, doc.title AS doc_title, ord, heading, page, text, \
                 0.0 AS score FROM $ids.map(|$x| type::record('chunk', $x));",
                json!({ "ids": ids }),
            )
            .await?;
        rows(r.into_iter().next())
    }

    /// The graph around one entity (or the best-connected entities when none is given), for the Graph view:
    /// nodes {id, name, type, mentions, community} and edges {source, target, predicate, weight}.
    pub async fn graph_view(
        &self,
        kb: &str,
        center: Option<&str>,
        depth: usize,
        limit: usize,
    ) -> Result<Value, KbError> {
        let limit = limit.clamp(5, 300);
        let mut ids: Vec<String> = match center {
            Some(c) => vec![c.to_string()],
            None => self
                .graph_entities(kb)
                .await?
                .into_iter()
                .take(limit.min(40))
                .map(|e| e.0)
                .collect(),
        };
        for _ in 0..depth.clamp(0, 2) {
            if ids.len() >= limit {
                break;
            }
            let facts = self.facts_for(kb, &ids, limit * 2).await?;
            for f in facts {
                for k in ["source_id", "target_id"] {
                    if let Some(x) = f[k].as_str() {
                        if ids.len() < limit && !ids.iter().any(|i| i == x) {
                            ids.push(x.to_string());
                        }
                    }
                }
            }
        }
        let r = self
            .query(
                "LET $s = $ids.map(|$x| type::record('entity', $x)); \
                 SELECT record::id(id) AS id, name, type, mentions, community FROM $s; \
                 SELECT record::id(in) AS source, record::id(out) AS target, predicate, weight FROM related \
                   WHERE kb = type::record('kb', $kb) AND in IN $s AND out IN $s;",
                json!({ "kb": kb, "ids": ids }),
            )
            .await?;
        let mut it = r.into_iter().skip(1);
        let nodes: Vec<Value> = rows::<Value>(it.next())?
            .into_iter()
            .filter(|n| !n["id"].is_null())
            .collect();
        let edges: Vec<Value> = rows(it.next())?;
        Ok(json!({ "nodes": nodes, "edges": edges }))
    }

    /// Documents left mid-ingestion by a previous run (re-queued at start).
    pub async fn unfinished_documents(&self) -> Result<Vec<Document>, KbError> {
        let r = self
            .query(
                &format!("SELECT {DOC_FIELDS} FROM document WHERE status NOT IN ['ready', 'failed'] ORDER BY created_at ASC;"),
                json!({}),
            )
            .await?;
        rows(r.into_iter().next())
    }
}

/// A SurrealQL identifier: letters, digits and underscores only (namespace and database names come from config).
fn ident(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if clean.is_empty() {
        "nafs".into()
    } else {
        clean
    }
}

pub(crate) fn rows<T: for<'de> Deserialize<'de>>(v: Option<Value>) -> Result<Vec<T>, KbError> {
    match v {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(v) => serde_json::from_value(v)
            .map_err(|e| KbError::Store(format!("unexpected record shape: {e}"))),
    }
}

pub(crate) fn first_string(v: Option<Value>) -> Option<String> {
    match v? {
        Value::Array(a) => a
            .into_iter()
            .next()
            .and_then(|x| x.as_str().map(str::to_string)),
        Value::String(s) => Some(s),
        _ => None,
    }
}

/// CBOR <-> JSON for SurrealDB's RPC (its CBOR tags: 0 and 12 datetime, 6 NONE, 7 table, 8 record id, 9 and 37 UUID,
/// 10 decimal, 13 and 14 duration).
mod cbor {
    use super::DATETIME_MICROS_Z;
    use ciborium::value::{Integer, Value as C};
    use serde_json::{Map, Number, Value as J};

    pub fn encode(v: &J) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(&to_cbor(v), &mut out).expect("CBOR encoding into a Vec cannot fail");
        out
    }

    fn to_cbor(v: &J) -> C {
        match v {
            J::Null => C::Null,
            J::Bool(b) => C::Bool(*b),
            J::Number(n) => match (n.as_i64(), n.as_u64()) {
                (Some(i), _) => C::Integer(i.into()),
                (_, Some(u)) => C::Integer(u.into()),
                _ => C::Float(n.as_f64().unwrap_or(0.0)),
            },
            J::String(s) => C::Text(s.clone()),
            J::Array(a) => C::Array(a.iter().map(to_cbor).collect()),
            J::Object(o) => C::Map(
                o.iter()
                    .map(|(k, v)| (C::Text(k.clone()), to_cbor(v)))
                    .collect(),
            ),
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<J, String> {
        let v: C = ciborium::from_reader(bytes).map_err(|e| e.to_string())?;
        Ok(to_json(v))
    }

    fn to_json(v: C) -> J {
        match v {
            C::Null => J::Null,
            C::Bool(b) => J::Bool(b),
            C::Integer(i) => int(i),
            C::Float(f) => Number::from_f64(f).map(J::Number).unwrap_or(J::Null),
            C::Text(s) => J::String(s),
            C::Bytes(b) => J::String(b.iter().map(|x| format!("{x:02x}")).collect()),
            C::Array(a) => J::Array(a.into_iter().map(to_json).collect()),
            C::Map(m) => {
                let mut o = Map::new();
                for (k, v) in m {
                    let key = match to_json(k) {
                        J::String(s) => s,
                        other => other.to_string(),
                    };
                    o.insert(key, to_json(v));
                }
                J::Object(o)
            }
            C::Tag(tag, inner) => tagged(tag, *inner),
            _ => J::Null,
        }
    }

    fn int(i: Integer) -> J {
        let i: i128 = i.into();
        if let Ok(v) = i64::try_from(i) {
            J::Number(v.into())
        } else if let Ok(v) = u64::try_from(i) {
            J::Number(v.into())
        } else {
            J::String(i.to_string())
        }
    }

    fn tagged(tag: u64, inner: C) -> J {
        match (tag, inner) {
            (6, _) => J::Null,
            // Record id: [table, key]; written as "table:key".
            (8, C::Array(mut parts)) if parts.len() == 2 => {
                let key = parts.pop().map(to_json).unwrap_or(J::Null);
                let table = parts.pop().map(to_json).unwrap_or(J::Null);
                let key = match key {
                    J::String(s) => s,
                    other => other.to_string(),
                };
                J::String(format!("{}:{key}", table.as_str().unwrap_or("")))
            }
            (8, C::Text(s))
            | (7, C::Text(s))
            | (0, C::Text(s))
            | (9, C::Text(s))
            | (13, C::Text(s)) => J::String(s),
            // Datetime as [seconds, nanoseconds].
            (12, C::Array(parts)) => {
                let n: Vec<i128> = parts
                    .into_iter()
                    .filter_map(|p| p.as_integer().map(i128::from))
                    .collect();
                let secs = n.first().copied().unwrap_or(0) as i64;
                let nanos = n.get(1).copied().unwrap_or(0) as u32;
                time::OffsetDateTime::from_unix_timestamp(secs)
                    .and_then(|d| d.replace_nanosecond(nanos))
                    .ok()
                    .and_then(|d| d.format(DATETIME_MICROS_Z).ok())
                    .map(J::String)
                    .unwrap_or(J::Null)
            }
            (37, C::Bytes(b)) if b.len() == 16 => {
                let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
                J::String(format!(
                    "{}-{}-{}-{}-{}",
                    &h[..8],
                    &h[8..12],
                    &h[12..16],
                    &h[16..20],
                    &h[20..]
                ))
            }
            (10, C::Text(s)) => s
                .parse::<f64>()
                .ok()
                .and_then(Number::from_f64)
                .map(J::Number)
                .unwrap_or(J::String(s)),
            (_, other) => to_json(other),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn round_trips_and_tags() {
            let v = json!({ "s": "Caption: Model of the gate.", "n": -3, "f": 1.5, "a": [true, null], "o": { "k": 1 } });
            assert_eq!(decode(&encode(&v)).unwrap(), v);
            let rec = C::Tag(
                8,
                Box::new(C::Array(vec![C::Text("kb".into()), C::Text("x1".into())])),
            );
            assert_eq!(
                tagged(
                    8,
                    match rec {
                        C::Tag(_, b) => *b,
                        _ => unreachable!(),
                    }
                ),
                json!("kb:x1")
            );
            assert_eq!(tagged(6, C::Null), J::Null);
            let dt = C::Array(vec![
                C::Integer(1_762_480_000.into()),
                C::Integer(5_000.into()),
            ]);
            assert_eq!(tagged(12, dt), json!("2025-11-07T01:46:40.000005Z"));
            assert_eq!(tagged(10, C::Text("2.5".into())), json!(2.5));
        }
    }
}

#[cfg(test)]
mod tests {
    /// Function words are left out of a words search, and the query is kept whole when nothing else is left.
    #[test]
    fn function_words_are_left_out_of_a_words_search() {
        assert_eq!(
            content_words("How many parameters does the memory module for System 1 have?"),
            "parameters memory module System 1"
        );
        assert_eq!(
            content_words("What is the prefix store's size?"),
            "prefix store's size"
        );
        assert_eq!(content_words("to be or not to be"), "to be or not to be");
        assert_eq!(content_words("12.9 GB/s"), "12.9 GB s");
    }

    use super::*;

    #[test]
    fn identifiers_are_sanitised() {
        assert_eq!(ident("nafs"), "nafs");
        assert_eq!(ident("kb; REMOVE NAMESPACE x"), "kbREMOVENAMESPACEx");
        assert_eq!(ident(""), "nafs");
    }

    #[test]
    fn rows_and_first_string() {
        let v: Vec<StoredChunk> = rows(Some(
            json!([{ "id": "a", "ord": 0, "text": "t", "chars": 1 }]),
        ))
        .unwrap();
        assert_eq!(v[0].heading, "");
        assert!(rows::<StoredChunk>(Some(Value::Null)).unwrap().is_empty());
        assert_eq!(first_string(Some(json!(["x"]))).as_deref(), Some("x"));
        assert_eq!(first_string(Some(json!("y"))).as_deref(), Some("y"));
    }
}
