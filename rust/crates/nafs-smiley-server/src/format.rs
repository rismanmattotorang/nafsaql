//! Replies held to a format (Phase 49): a JSON Schema, any JSON object, a list of choices or a regular expression.
//!
//! llguidance (MIT) keeps the grammar and says which tokens may come next; the engine masks the others before it
//! samples (`smiley_core::serve::Constraint`). The idea of masking in the sampler is LiteRT-LM's and llama.cpp's too;
//! what the engine adds is that tokens the grammar forces are read in one pass.

use llguidance::{api::TopLevelGrammar, Matcher, ParserFactory};
use serde_json::{json, Value};
use smiley_core::model::Model;
use smiley_core::serve::Constraint;
use std::sync::{Arc, OnceLock};
use toktrie::{TokRxInfo, TokTrie, TokenId, TokenizerEnv};

/// Bytes of schema or expression a request may bring.
const MAX_SOURCE: usize = 256 << 10;
const MAX_CHOICES: usize = 1000;

struct Env {
    trie: TokTrie,
    model: Arc<Model>,
}

impl TokenizerEnv for Env {
    fn tok_trie(&self) -> &TokTrie {
        &self.trie
    }
    fn tokenize_bytes(&self, s: &[u8]) -> Vec<TokenId> {
        self.trie
            .tokenize_with_greedy_fallback(s, |text| self.model.tk.encode(text))
    }
}

/// The grammar compiler for one model's vocabulary, built when the first request needs it.
pub struct Formats {
    model: Arc<Model>,
    stop: u32,
    factory: OnceLock<Result<ParserFactory, String>>,
}

impl Formats {
    pub fn new(model: Arc<Model>, stop: u32) -> Formats {
        Formats {
            model,
            stop,
            factory: OnceLock::new(),
        }
    }

    fn factory(&self) -> Result<&ParserFactory, String> {
        let f = self.factory.get_or_init(|| {
            let tk = &self.model.tk;
            let words: Vec<Vec<u8>> = (0..self.model.cfg.n_vocab as u32)
                .map(|id| match tk.is_special(id) {
                    // Marked, so that no grammar takes a special token for its text.
                    true => [&[TokTrie::SPECIAL_TOKEN_MARKER], tk.piece(id).as_bytes()].concat(),
                    false => tk.token_bytes(id),
                })
                .collect();
            let info = TokRxInfo::new(words.len() as u32, self.stop);
            let env: toktrie::TokEnv = Arc::new(Env {
                trie: TokTrie::from(&info, &words),
                model: self.model.clone(),
            });
            let mut f = ParserFactory::new_simple(&env).map_err(|e| e.to_string())?;
            f.quiet();
            // A request may be hostile: compiling and each mask stay within a fraction of a second.
            let l = f.limits_mut();
            l.initial_lexer_fuel = 1_000_000;
            l.max_grammar_size = 100_000;
            l.max_lexer_states = 50_000;
            l.verbose_errors = false;
            Ok(f)
        });
        f.as_ref().map_err(Clone::clone)
    }

    /// The constraint for a grammar; the reason when it cannot be compiled.
    pub fn compile(&self, g: &TopLevelGrammar) -> Result<Box<dyn Constraint>, String> {
        let parser = self
            .factory()?
            .create_parser(g.clone())
            .map_err(|e| format!("the format cannot be used: {e}"))?;
        let mut m = Matcher::new(Ok(parser));
        match m.get_error() {
            Some(e) => Err(format!("the format cannot be used: {e}")),
            None => {
                // Some limits are only met by the first mask.
                m.compute_mask()
                    .map_err(|e| format!("the format cannot be used: {e}"))?;
                Ok(Box::new(Held(m)))
            }
        }
    }
}

struct Held(Matcher);

impl Constraint for Held {
    fn mask(&mut self, logits: &mut [f32]) -> Result<(), String> {
        let mask = self.0.compute_mask_or_eos().map_err(|e| e.to_string())?;
        for (word, chunk) in mask.as_slice().iter().zip(logits.chunks_mut(32)) {
            match *word {
                u32::MAX => {}
                0 => chunk.fill(f32::NEG_INFINITY),
                w => {
                    for (i, x) in chunk.iter_mut().enumerate() {
                        if w >> i & 1 == 0 {
                            *x = f32::NEG_INFINITY;
                        }
                    }
                }
            }
        }
        // The mask may be shorter than the row: what it does not name is not allowed.
        let named = mask.as_slice().len() * 32;
        if named < logits.len() {
            logits[named..].fill(f32::NEG_INFINITY);
        }
        if logits.iter().all(|x| *x == f32::NEG_INFINITY) {
            return Err("no token fits".into());
        }
        Ok(())
    }

    fn accept(&mut self, token: u32) -> Result<(), String> {
        self.0.consume_token(token).map_err(|e| e.to_string())
    }

    fn forced(&mut self) -> Vec<u32> {
        if self.0.is_stopped() {
            return vec![];
        }
        self.0.compute_ff_tokens()
    }
}

/// The format a request body asks for: `response_format`, `guided_choice`, `guided_regex`, or the older names for a
/// schema (`json_schema`, `guided_json`).
pub fn of_request(b: &Value) -> Result<Option<TopLevelGrammar>, String> {
    let given = |k: &str| b.get(k).filter(|v| !v.is_null());
    if given("grammar").is_some() {
        return Err(
            "grammar (GBNF) is not supported: use response_format, guided_choice or guided_regex"
                .into(),
        );
    }
    let mut found: Vec<TopLevelGrammar> = vec![];
    for k in ["json_schema", "guided_json"] {
        if let Some(s) = given(k) {
            found.push(schema(s)?);
        }
    }
    if let Some(rf) = given("response_format") {
        match rf["type"].as_str() {
            Some("text") => {}
            Some("json_object") => found.push(schema(&json!({"type": "object"}))?),
            Some("json_schema") => {
                let s = match &rf["json_schema"]["schema"] {
                    Value::Null => &rf["schema"],
                    s => s,
                };
                found.push(schema(s)?);
            }
            _ => {
                return Err("response_format.type must be text, json_object or json_schema".into())
            }
        }
    }
    if let Some(c) = given("guided_choice") {
        let all: Option<Vec<&str>> = c
            .as_array()
            .and_then(|a| a.iter().map(Value::as_str).collect());
        let all = all.ok_or("guided_choice must be a list of texts")?;
        if all.is_empty() || all.len() > MAX_CHOICES || all.iter().any(|t| t.is_empty()) {
            return Err(format!("guided_choice takes 1 to {MAX_CHOICES} texts"));
        }
        size(all.iter().map(|t| t.len()).sum())?;
        let options: Vec<String> = all.iter().map(|t| json!(t).to_string()).collect();
        found.push(TopLevelGrammar::from_lark(format!(
            "start: {}",
            options.join(" | ")
        )));
    }
    if let Some(r) = given("guided_regex") {
        let r = r.as_str().ok_or("guided_regex must be a text")?;
        size(r.len())?;
        found.push(TopLevelGrammar::from_regex(r));
    }
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err("give one format, not several".into()),
    }
}

fn size(n: usize) -> Result<(), String> {
    match n <= MAX_SOURCE {
        true => Ok(()),
        false => Err(format!("a format takes at most {} KB", MAX_SOURCE >> 10)),
    }
}

fn schema(s: &Value) -> Result<TopLevelGrammar, String> {
    if !s.is_object() {
        return Err("the JSON Schema must be an object".into());
    }
    size(s.to_string().len())?;
    let mut s = s.clone();
    if let Some(o) = s.as_object_mut() {
        // The spacing models write, and no other: free white space costs tokens and lets a reply wander.
        o.entry("x-guidance").or_insert(
            json!({"whitespace_flexible": false, "item_separator": ", ", "key_separator": ": "}),
        );
    }
    Ok(TopLevelGrammar::from_json_schema(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_one_format_at_most() {
        let of = |b: Value| of_request(&b).map(|g| g.is_some());
        assert_eq!(of(json!({})), Ok(false));
        assert_eq!(of(json!({"response_format": {"type": "text"}})), Ok(false));
        assert_eq!(
            of(json!({"response_format": {"type": "json_object"}})),
            Ok(true)
        );
        let s = json!({"type": "object", "properties": {"a": {"type": "integer"}}});
        assert_eq!(
            of(
                json!({"response_format": {"type": "json_schema", "json_schema": {"name": "x", "schema": s}}})
            ),
            Ok(true)
        );
        assert_eq!(
            of(json!({"guided_choice": ["yes", "no \"maybe\""]})),
            Ok(true)
        );
        assert_eq!(of(json!({"guided_regex": "[0-9]{4}"})), Ok(true));
        for bad in [
            json!({"response_format": {"type": "xml"}}),
            json!({"response_format": {"type": "json_schema"}}),
            json!({"guided_choice": []}),
            json!({"guided_choice": [1]}),
            json!({"guided_regex": 5}),
            json!({"grammar": "root ::= \"a\""}),
            json!({"guided_choice": ["a"], "guided_regex": "a"}),
            json!({"guided_regex": "a".repeat(MAX_SOURCE + 1)}),
        ] {
            assert!(
                of_request(&bad).is_err(),
                "{}",
                bad.to_string().get(..60).unwrap_or("")
            );
        }
    }

    /// Needs a model file for its vocabulary (`SMILEY_CORE_MODEL`).
    #[test]
    fn what_is_allowed_follows_the_schema() {
        let Some(path) = std::env::var_os("SMILEY_CORE_MODEL") else {
            eprintln!("skipped: set SMILEY_CORE_MODEL");
            return;
        };
        let m = smiley_core::model::keep::open(std::path::Path::new(&path)).unwrap();
        let stop = m.tk.id_of("<|im_end|>").unwrap();
        let f = Formats::new(m.clone(), stop);
        let n = m.cfg.n_vocab;
        let b = json!({"json_schema": {"type": "object", "properties": {"name": {"type": "string"}, "age": {"type": "integer"}},
            "required": ["name", "age"], "additionalProperties": false}});
        let mut c = f.compile(&of_request(&b).unwrap().unwrap()).unwrap();
        assert_eq!(m.tk.decode(&c.forced()), "{\"name\": \"");
        for t in m.tk.encode("{\"name\": \"Ali\", \"age\": 4") {
            let mut l = vec![0.0f32; n];
            c.mask(&mut l).unwrap();
            assert_eq!(l[t as usize], 0.0, "{}", m.tk.piece(t));
            assert_eq!(l[stop as usize], f32::NEG_INFINITY);
            c.accept(t).unwrap();
        }
        let mut l = vec![0.0f32; n];
        c.mask(&mut l).unwrap();
        let x = m.tk.encode("x")[0];
        assert_eq!(l[x as usize], f32::NEG_INFINITY);
        c.accept(m.tk.encode("}")[0]).unwrap();
        // Finished: only the end of the turn is left.
        let mut l = vec![0.0f32; n];
        c.mask(&mut l).unwrap();
        assert_eq!(l.iter().filter(|v| **v == 0.0).count(), 1);
        assert_eq!(l[stop as usize], 0.0);
        // Refused with a reason, not run.
        for bad in [
            json!({"json_schema": {"type": "nonsense"}}),
            json!({"guided_regex": "("}),
            json!({"guided_regex": "(a{1000}){1000}b{1000}"}),
        ] {
            let e = of_request(&bad).and_then(|g| f.compile(&g.unwrap()));
            assert!(e.is_err(), "{bad}");
        }
    }
}
