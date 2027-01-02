//! Replies held to a form (Phase 49): a JSON Schema, a list of choices or a regular expression, enforced token by token.
//!
//! The grammar work is `llguidance`'s (MIT): it turns the form into the set of tokens that may come next. This module
//! reads the request's fields, gives the library the model's vocabulary, and is the engine's `Constraint`: it lets a
//! reasoning model think first, holds the answer to the form, and hands over the tokens the form leaves no choice about.

use llguidance::api::TopLevelGrammar;
use llguidance::toktrie::{InferenceCapabilities, TokEnv, TokRxInfo, TokTrie, TokenizerEnv};
use llguidance::{Matcher, ParserFactory};
use serde_json::{json, Value};
use smiley_core::model::Model;
use smiley_core::serve::Constraint;
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

/// A schema or pattern past this is refused before anything tries to compile it.
const MAX_FORM_BYTES: usize = 256 << 10;
const MAX_CHOICES: usize = 256;

/// The form a request asks its reply to have.
#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    Schema(Value),
    Choice(Vec<String>),
    Regex(String),
}

/// The form asked for in an OpenAI-style body, if any. `Err` says what is wrong with the request.
pub fn form_of(b: &Value) -> Result<Option<Form>, String> {
    let mut forms = Vec::new();
    let rf = &b["response_format"];
    match rf["type"].as_str() {
        None if rf.is_null() => {}
        Some("text") => {}
        Some("json_object") => forms.push(Form::Schema(json!({"type": "object"}))),
        Some("json_schema") => {
            // `schema` beside the type is llama.cpp's older place for it.
            let schema = rf["json_schema"]
                .get("schema")
                .or_else(|| rf.get("schema"))
                .ok_or("response_format.json_schema.schema is missing")?;
            forms.push(schema_form(schema)?);
        }
        _ => return Err("response_format.type must be text, json_object or json_schema".into()),
    }
    // The names llama.cpp and older vLLM clients send.
    for k in ["json_schema", "guided_json"] {
        if !b[k].is_null() {
            forms.push(schema_form(&b[k])?);
        }
    }
    match &b["guided_choice"] {
        Value::Null => {}
        Value::Array(a) if (1..=MAX_CHOICES).contains(&a.len()) => {
            let c: Option<Vec<String>> = a
                .iter()
                .map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_string))
                .collect();
            forms.push(Form::Choice(
                c.ok_or("guided_choice must hold non-empty strings")?,
            ));
        }
        _ => {
            return Err(format!(
                "guided_choice must be an array of 1 to {MAX_CHOICES} strings"
            ))
        }
    }
    match &b["guided_regex"] {
        Value::Null => {}
        Value::String(r) if !r.is_empty() => forms.push(Form::Regex(r.clone())),
        _ => return Err("guided_regex must be a non-empty string".into()),
    }
    if forms.len() > 1 {
        return Err("give one of response_format, guided_choice and guided_regex".into());
    }
    Ok(forms.pop())
}

fn schema_form(s: &Value) -> Result<Form, String> {
    match s.is_object() || s.is_boolean() {
        true => Ok(Form::Schema(s.clone())),
        false => Err("the schema must be a JSON Schema".into()),
    }
}

/// The model's vocabulary as the library reads it.
struct Vocabulary {
    model: Arc<Model>,
    trie: TokTrie,
}

impl TokenizerEnv for Vocabulary {
    fn tok_trie(&self) -> &TokTrie {
        &self.trie
    }
    fn tokenize_bytes(&self, s: &[u8]) -> Vec<u32> {
        self.trie
            .tokenize_with_greedy_fallback(s, |t| self.model.tk.encode_literal(t))
    }
}

/// Compiles forms for one model. The vocabulary's index is built once, on first use (or ahead of it, by `warm`).
pub struct Grammars {
    model: Arc<Model>,
    factory: OnceLock<Result<ParserFactory, String>>,
}

impl Grammars {
    pub fn new(model: Arc<Model>) -> Grammars {
        Grammars {
            model,
            factory: OnceLock::new(),
        }
    }

    pub fn warm(&self) {
        let _ = self.factory();
    }

    fn factory(&self) -> Result<&ParserFactory, String> {
        self.factory
            .get_or_init(|| {
                let tk = &self.model.tk;
                let words: Vec<Vec<u8>> = (0..tk.n_vocab as u32)
                    .map(|id| {
                        if tk.is_text(id) {
                            tk.token_bytes(id)
                        } else {
                            // The library's mark for an entry that is no text: no form allows it.
                            [&[TokTrie::SPECIAL_TOKEN_MARKER], tk.piece(id).as_bytes()].concat()
                        }
                    })
                    .collect();
                let info = TokRxInfo::new(tk.n_vocab as u32, tk.eos);
                let env: TokEnv = Arc::new(Vocabulary {
                    model: self.model.clone(),
                    trie: TokTrie::from(&info, &words),
                });
                let caps = InferenceCapabilities {
                    ff_tokens: true,
                    ..Default::default()
                };
                let slices = llguidance::earley::SlicedBiasComputer::general_slices();
                let mut f = ParserFactory::new(&env, caps, &slices).map_err(|e| e.to_string())?;
                f.quiet();
                // A request may be hostile: compiling and each mask stay within a fraction of a second.
                let l = f.limits_mut();
                l.initial_lexer_fuel = 1_000_000;
                l.max_grammar_size = 100_000;
                l.max_lexer_states = 50_000;
                l.verbose_errors = false;
                Ok(f)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Compile a form. `Err` is the reason to give the caller. Takes milliseconds for an ordinary schema, and is bounded
    /// by the library's limits for a hostile one; call it off the async threads.
    pub fn compile(&self, form: &Form) -> Result<Matcher, String> {
        let size = match form {
            Form::Schema(s) => s.to_string().len(),
            Form::Choice(c) => c.iter().map(String::len).sum(),
            Form::Regex(r) => r.len(),
        };
        if size > MAX_FORM_BYTES {
            return Err(format!(
                "the form is {size} bytes; at most {MAX_FORM_BYTES} are accepted"
            ));
        }
        let grammar = match form {
            Form::Schema(s) => {
                let mut s = match s {
                    Value::Bool(true) => json!({}),
                    other => other.clone(),
                };
                if let Some(o) = s.as_object_mut() {
                    // One spelling of the spaces between values, the one models write by themselves. Free white space
                    // lets a small model pad for ever, and every separator it may not choose is a token not computed.
                    o.insert(
                        "x-guidance".into(),
                        json!({"whitespace_flexible": false, "item_separator": ", ", "key_separator": ": "}),
                    );
                }
                TopLevelGrammar::from_json_schema(s)
            }
            Form::Choice(c) => {
                let any: Vec<String> = c.iter().map(|s| escape(s)).collect();
                TopLevelGrammar::from_regex(&any.join("|"))
            }
            Form::Regex(r) => TopLevelGrammar::from_regex(r),
        };
        let factory = self.factory()?;
        let parser = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            factory.create_parser(grammar)
        }))
        .map_err(|_| "the form cannot be compiled".to_string())?;
        let mut m = Matcher::new(parser);
        // A form nothing can satisfy has no first token.
        let first = m.compute_mask_or_eos();
        match (m.get_error(), first) {
            (Some(e), _) => Err(short(&e)),
            (None, Err(e)) => Err(short(&e.to_string())),
            (None, Ok(mask)) if mask.is_zero() => Err("no reply can have this form".into()),
            _ => Ok(m),
        }
    }
}

fn short(e: &str) -> String {
    let line = e.lines().next().unwrap_or("the form cannot be compiled");
    line.chars().take(400).collect()
}

/// `s` as a pattern that matches it and nothing else.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A reasoning span before the answer: its tags, and what the template puts between it and the answer.
#[derive(Debug, Clone)]
pub struct Reasoning {
    pub open: u32,
    pub close: u32,
    pub after: Vec<u32>,
}

enum Phase {
    /// The reply must open its reasoning.
    Open,
    Thinking,
    Answer,
}

/// The engine's view of one constrained reply.
pub struct Held {
    matcher: Matcher,
    reasoning: Option<Reasoning>,
    phase: Phase,
    /// Tokens that end a turn: not allowed inside the reasoning, or the reply would end without its answer.
    stop: Vec<u32>,
}

impl Held {
    pub fn new(matcher: Matcher, reasoning: Option<Reasoning>, stop: Vec<u32>) -> Held {
        Held {
            matcher,
            phase: match reasoning {
                Some(_) => Phase::Open,
                None => Phase::Answer,
            },
            reasoning,
            stop,
        }
    }

    /// Tokens the form has decided from here; true when nothing may follow them.
    fn decided(&mut self, forced: &mut VecDeque<u32>) -> Result<bool, String> {
        if !self.matcher.is_stopped() {
            forced.extend(self.matcher.consume_ff_tokens());
        }
        match self.matcher.get_error() {
            Some(e) => Err(short(&e)),
            None => Ok(self.matcher.is_stopped()),
        }
    }
}

impl Constraint for Held {
    fn begin(&mut self, forced: &mut VecDeque<u32>) -> Result<bool, String> {
        match (&self.phase, &self.reasoning) {
            (Phase::Open, Some(r)) => {
                forced.push_back(r.open);
                self.phase = Phase::Thinking;
                Ok(false)
            }
            _ => self.decided(forced),
        }
    }

    fn mask(&mut self, logits: &mut [f32]) -> Result<(), String> {
        if let (Phase::Thinking, Some(r)) = (&self.phase, &self.reasoning) {
            for &t in self.stop.iter().chain([&r.open]) {
                if let Some(l) = logits.get_mut(t as usize) {
                    *l = f32::NEG_INFINITY;
                }
            }
            return Ok(());
        }
        let mask = self
            .matcher
            .compute_mask_or_eos()
            .map_err(|e| short(&e.to_string()))?;
        mask.iter_unset_entries(|i| {
            if let Some(l) = logits.get_mut(i) {
                *l = f32::NEG_INFINITY;
            }
        });
        // A model's rows may be wider than its vocabulary: what the mask does not name is not allowed.
        if let Some(rest) = logits.get_mut(mask.len()..) {
            rest.fill(f32::NEG_INFINITY);
        }
        Ok(())
    }

    fn accept(&mut self, token: u32, forced: &mut VecDeque<u32>) -> Result<bool, String> {
        if let (Phase::Thinking, Some(r)) = (&self.phase, &self.reasoning) {
            if token != r.close {
                return Ok(false);
            }
            forced.extend(&r.after);
            self.phase = Phase::Answer;
            return self.decided(forced);
        }
        self.matcher
            .consume_token(token)
            .map_err(|e| short(&e.to_string()))?;
        self.decided(forced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smiley_core::kv::KvPrec;
    use smiley_core::serve::{Engine, Extras, Finish, SlotCfg};

    fn schema() -> Value {
        json!({"type": "object", "additionalProperties": false, "required": ["name", "kind", "n"], "properties": {
            "name": {"type": "string", "maxLength": 8},
            "kind": {"enum": ["person", "place"]},
            "n": {"type": "integer", "minimum": 0, "maximum": 99}}})
    }

    /// The text a random model writes under `held`, how it ended, and the passes it took for how many tokens.
    fn write(m: &Arc<Model>, held: Held, seed: u64, max: usize) -> (String, Finish, u64, usize) {
        let mut e = Engine::new(m.clone(), 2, 1024, 1, KvPrec::F16, 0);
        let cfg = SlotCfg {
            temperature: 1.0,
            top_k: 0,
            top_p: 1.0,
            min_p: 0.0,
            seed,
            max_tokens: max,
            stop: vec![m.tk.eos],
            ..SlotCfg::default()
        };
        let extras = Extras {
            constraint: Some(Box::new(held)),
            ..Extras::default()
        };
        e.admit_with(m.tk.encode("<|im_start|>user\nthe"), cfg, extras)
            .unwrap();
        let (mut ids, mut finish) = (vec![], None);
        while e.active() > 0 {
            for em in e.step() {
                if em.finish != Some(Finish::Stop) || em.token != m.tk.eos {
                    ids.push(em.token);
                }
                finish = em.finish.or(finish);
            }
        }
        (
            m.tk.decode(&ids),
            finish.unwrap(),
            e.decode_steps,
            ids.len(),
        )
    }

    fn held(g: &Grammars, form: Form) -> Held {
        Held::new(g.compile(&form).unwrap(), None, vec![])
    }

    #[test]
    fn a_random_model_writes_json_that_fits_the_schema() {
        let m = smiley_core::tiny::model(1);
        let g = Grammars::new(m.clone());
        for seed in 1..30 {
            let (text, finish, passes, tokens) =
                write(&m, held(&g, Form::Schema(schema())), seed, 300);
            assert_eq!(finish, Finish::Stop, "{text}");
            let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert!(v["name"].as_str().unwrap().chars().count() <= 8);
            assert!(["person", "place"].contains(&v["kind"].as_str().unwrap()));
            assert!(v["n"].as_u64().unwrap() <= 99);
            assert_eq!(v.as_object().unwrap().len(), 3);
            assert!(
                (passes as usize) < tokens,
                "{passes} passes for {tokens} tokens"
            );
        }
    }

    #[test]
    fn a_reply_cut_short_says_so() {
        let m = smiley_core::tiny::model(1);
        let g = Grammars::new(m.clone());
        for max in [1, 5, 12] {
            let (text, finish, ..) = write(&m, held(&g, Form::Schema(schema())), 3, max);
            assert_eq!(finish, Finish::Length);
            assert!(serde_json::from_str::<Value>(&text).is_err());
        }
    }

    #[test]
    fn choices_and_patterns_are_kept() {
        let m = smiley_core::tiny::model(2);
        let g = Grammars::new(m.clone());
        let choices = ["yes", "no (not now)", "a|b", "日本"].map(str::to_string);
        for seed in 1..20 {
            let (t, f, ..) = write(&m, held(&g, Form::Choice(choices.to_vec())), seed, 60);
            assert!(choices.contains(&t) && f == Finish::Stop, "{t:?}");
            let (t, f, ..) = write(
                &m,
                held(&g, Form::Regex("[a-c]{2,4}-[0-9]+x".into())),
                seed,
                200,
            );
            let (a, b) = t.split_once('-').unwrap();
            assert!((2..=4).contains(&a.len()) && a.chars().all(|c| "abc".contains(c)));
            assert!(f == Finish::Length || b.ends_with('x'), "{t}");
        }
    }

    #[test]
    fn reasoning_comes_first_and_the_form_begins_after_it() {
        let m = smiley_core::tiny::model(3);
        let g = Grammars::new(m.clone());
        let (open, close) = (
            m.tk.id_of("<think>").unwrap(),
            m.tk.id_of("</think>").unwrap(),
        );
        let mut closed = 0;
        for seed in 1..12 {
            let mut h = Held::new(
                g.compile(&Form::Choice(vec!["yes".into(), "no".into()]))
                    .unwrap(),
                Some(Reasoning {
                    open,
                    close,
                    after: m.tk.encode("\n\n"),
                }),
                vec![m.tk.eos],
            );
            // By hand, as the engine calls it: thinking allows everything but the end of the turn.
            let mut forced = VecDeque::new();
            assert!(!h.begin(&mut forced).unwrap());
            assert_eq!(forced, [open]);
            let mut l = vec![0.0; m.cfg.n_vocab];
            h.mask(&mut l).unwrap();
            assert_eq!(l[m.tk.eos as usize], f32::NEG_INFINITY);
            assert_eq!(l.iter().filter(|x| x.is_finite()).count(), l.len() - 2);
            forced.clear();
            assert!(!h.accept(65, &mut forced).unwrap());
            assert!(!h.accept(close, &mut forced).unwrap());
            assert_eq!(m.tk.decode(forced.make_contiguous()), "\n\n");
            h.mask(&mut l).unwrap();
            assert!(
                l[b'x' as usize] == f32::NEG_INFINITY && l[close as usize] == f32::NEG_INFINITY
            );
            // And through the engine.
            let h = Held::new(
                g.compile(&Form::Choice(vec!["yes".into(), "no".into()]))
                    .unwrap(),
                Some(Reasoning {
                    open,
                    close,
                    after: m.tk.encode("\n\n"),
                }),
                vec![m.tk.eos],
            );
            let (text, finish, ..) = write(&m, h, seed, 900);
            assert!(text.starts_with("<think>") || !text.contains("</think>"));
            if finish == Finish::Stop {
                closed += 1;
                assert!(text.ends_with("\n\nyes") || text.ends_with("\n\nno"));
            }
        }
        assert!(closed > 0, "no run ever closed its reasoning");
    }

    #[test]
    fn forms_are_read_from_the_request_and_bad_ones_are_refused() {
        let f = |b: Value| form_of(&b);
        assert_eq!(f(json!({})), Ok(None));
        assert_eq!(f(json!({"response_format": {"type": "text"}})), Ok(None));
        assert!(matches!(
            f(json!({"response_format": {"type": "json_object"}})),
            Ok(Some(Form::Schema(_)))
        ));
        for (k, v) in [
            ("json_schema", json!({"type": "object"})),
            ("guided_json", json!({"type": "object"})),
            (
                "response_format",
                json!({"type": "json_schema", "schema": {"type": "object"}}),
            ),
        ] {
            let b = Value::Object([(k.to_string(), v)].into_iter().collect());
            assert!(matches!(f(b), Ok(Some(Form::Schema(_)))), "{k}");
        }
        for bad in [
            json!({"response_format": {"type": "xml"}}),
            json!({"response_format": "json"}),
            json!({"response_format": {"type": "json_schema"}}),
            json!({"response_format": {"type": "json_schema", "json_schema": {"schema": 3}}}),
            json!({"guided_choice": []}),
            json!({"guided_choice": ["a", 1]}),
            json!({"guided_regex": 5}),
            json!({"guided_regex": "a", "guided_choice": ["a"]}),
        ] {
            assert!(f(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_form_that_cannot_be_kept_is_refused_with_a_reason_and_quickly() {
        let g = Grammars::new(smiley_core::tiny::model(1));
        let mut deep = json!({"type": "integer"});
        for _ in 0..100 {
            deep = json!({"type": "array", "items": deep, "minItems": 1});
        }
        let wide: serde_json::Map<String, Value> = (0..20_000)
            .map(|i| (format!("property number {i}"), json!({"type": "string"})))
            .collect();
        let t = std::time::Instant::now();
        for form in [
            Form::Schema(json!({"type": "no such type"})),
            Form::Schema(json!({"$ref": "https://example.com/schema.json"})),
            Form::Schema(json!({"type": "integer", "minimum": 5, "maximum": 4})),
            Form::Schema(json!(false)),
            Form::Schema(json!({"type": "object", "properties": wide})),
            Form::Regex("(unclosed".into()),
        ] {
            let shown: String = format!("{form:?}").chars().take(80).collect();
            let e = g.compile(&form).err();
            assert!(e.as_ref().is_some_and(|e| !e.is_empty()), "{shown}");
        }
        // Not refused, and not slow either.
        let _ = g.compile(&Form::Schema(deep));
        // Counted repetitions are kept as counts: either refused, or as quick to follow as any other.
        for r in [
            "((((a{1,1000}){1,1000}){1,1000}){1,1000})b",
            "(a{1000}){1000}b{1000}",
        ] {
            let Ok(mut m) = g.compile(&Form::Regex(r.into())) else {
                continue;
            };
            for _ in 0..300 {
                // Past the limit the reply ends with the reason, and the server goes on.
                let next = m
                    .compute_mask_or_eos()
                    .and_then(|_| m.consume_token(b'a' as u32));
                if next.is_err() {
                    break;
                }
            }
        }
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }

    /// A caller cannot turn the checks off with the library's own switch.
    #[test]
    fn the_librarys_own_options_are_not_taken_from_the_request() {
        let m = smiley_core::tiny::model(1);
        let g = Grammars::new(m.clone());
        let s = json!({"type": "object", "x-guidance": {"whitespace_flexible": true}});
        let (t, ..) = write(&m, held(&g, Form::Schema(s)), 1, 40);
        assert!(t.starts_with("{\"") || t == "{}", "{t}");
    }
}
