//! The shared generator: the registered parameters that turn any person's history into that person's program
//! (spec FR-PH-30). It is the only layer the cross-user search edits, and it is frozen before it is deployed.

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// How the candidates of several queries share the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pack {
    /// All of the first query, then the second: the first can fill the budget.
    Sequential,
    /// The best of each query, then the second best of each.
    Interleave,
}

/// How much of the current statements the rules constructor puts into guidance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guide {
    /// No guidance.
    None,
    /// The statements about the subject the request names.
    Subject,
    /// Those, and a short summary of likes and limits when the request asks for a suggestion.
    SubjectAndAsk,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratorSpec {
    /// Records a plan asks for when the program names no depth.
    pub top_k: u32,
    /// Queries a plan may hold.
    pub max_queries: u32,
    /// Characters kept of each record (0: the whole record).
    pub per_record: u32,
    pub pack: Pack,
    /// Characters of guidance (0: none).
    pub guidance_chars: u32,
    /// Words a statement occurred with that also open its subject's rule.
    pub context_terms: u32,
    /// Open retrieval when the request names a subject the person has spoken about.
    pub open_on_topic: bool,
    /// Open retrieval when the request asks for a suggestion or a choice.
    pub open_on_ask: bool,
    /// Withhold history from a plain task request that names no known subject and points at no earlier chat.
    pub restrain: bool,
    /// Add a query made of the subject's own words.
    pub expand_queries: bool,
    /// Leave out records that state what a later statement reversed.
    pub stale_filter: bool,
    /// Leave out records about what the person asked to be forgotten.
    pub forget_filter: bool,
    pub guide: Guide,
}

impl GeneratorSpec {
    /// Every mechanism off: the programs it writes are neutral, so it is the shared workflow.
    pub fn initial() -> Self {
        Self {
            top_k: 3,
            max_queries: 1,
            per_record: 0,
            pack: Pack::Sequential,
            guidance_chars: 0,
            context_terms: 0,
            open_on_topic: false,
            open_on_ask: false,
            restrain: false,
            expand_queries: false,
            stale_filter: false,
            forget_filter: false,
            guide: Guide::None,
        }
    }

    /// The generator selected on the training users of the Phase 40 cohort and frozen
    /// (`benchmarks/persona_phase40/train/selection.json`, `config/persona_generator.json`): in five rounds the search
    /// adopted, in order, routing a suggestion request to history, leaving out reversed statements, leaving out what
    /// the person asked to be forgotten, withholding history from plain tasks, and guidance (style and budget together).
    pub fn selected() -> Self {
        Self {
            top_k: 3,
            max_queries: 1,
            per_record: 0,
            pack: Pack::Sequential,
            guidance_chars: 300,
            context_terms: 0,
            open_on_topic: false,
            open_on_ask: true,
            restrain: true,
            expand_queries: false,
            stale_filter: true,
            forget_filter: true,
            guide: Guide::SubjectAndAsk,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let g: Self =
            serde_json::from_str(text).map_err(|e| format!("the generator is not valid: {e}"))?;
        g.validate()?;
        Ok(g)
    }

    /// A generator may only take registered values.
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, v: u32, allowed: &[u32]| {
            if allowed.contains(&v) {
                Ok(())
            } else {
                Err(format!("generator.{name} is {v}; allowed: {allowed:?}"))
            }
        };
        within("top_k", self.top_k, TOP_K)?;
        within("max_queries", self.max_queries, MAX_QUERIES)?;
        within("per_record", self.per_record, PER_RECORD)?;
        within("guidance_chars", self.guidance_chars, GUIDANCE_CHARS)?;
        within("context_terms", self.context_terms, CONTEXT_TERMS)
    }

    /// The first 16 hexadecimal digits of the SHA-256 of the canonical JSON: the generator's name in every record.
    pub fn hash(&self) -> String {
        let d = Sha256::digest(self.to_json().as_bytes());
        d.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }

    /// Every generator that differs from this one in exactly one parameter, with the name of the change.
    pub fn neighbours(&self) -> Vec<(String, GeneratorSpec)> {
        let mut out = Vec::new();
        let mut num = |name: &str, cur: u32, allowed: &[u32], set: &dyn Fn(&mut Self, u32)| {
            for &v in allowed.iter().filter(|&&v| v != cur) {
                let mut g = self.clone();
                set(&mut g, v);
                out.push((format!("{name}={v}"), g));
            }
        };
        num("top_k", self.top_k, TOP_K, &|g, v| g.top_k = v);
        num("max_queries", self.max_queries, MAX_QUERIES, &|g, v| {
            g.max_queries = v
        });
        num("per_record", self.per_record, PER_RECORD, &|g, v| {
            g.per_record = v
        });
        num(
            "guidance_chars",
            self.guidance_chars,
            GUIDANCE_CHARS,
            &|g, v| g.guidance_chars = v,
        );
        num(
            "context_terms",
            self.context_terms,
            CONTEXT_TERMS,
            &|g, v| g.context_terms = v,
        );
        for p in [Pack::Sequential, Pack::Interleave] {
            if p != self.pack {
                let mut g = self.clone();
                g.pack = p;
                out.push((format!("pack={p:?}").to_lowercase(), g));
            }
        }
        for gd in [Guide::None, Guide::Subject, Guide::SubjectAndAsk] {
            if gd != self.guide {
                let mut g = self.clone();
                g.guide = gd;
                out.push((format!("guide={gd:?}").to_lowercase(), g));
            }
        }
        let mut flag = |name: &str, cur: bool, set: &dyn Fn(&mut Self, bool)| {
            let mut g = self.clone();
            set(&mut g, !cur);
            out.push((format!("{name}={}", !cur), g));
        };
        flag("open_on_topic", self.open_on_topic, &|g, v| {
            g.open_on_topic = v
        });
        flag("open_on_ask", self.open_on_ask, &|g, v| g.open_on_ask = v);
        flag("restrain", self.restrain, &|g, v| g.restrain = v);
        flag("expand_queries", self.expand_queries, &|g, v| {
            g.expand_queries = v
        });
        flag("stale_filter", self.stale_filter, &|g, v| {
            g.stale_filter = v
        });
        flag("forget_filter", self.forget_filter, &|g, v| {
            g.forget_filter = v
        });
        out
    }
}

pub const TOP_K: &[u32] = &[2, 3, 4, 6];
pub const MAX_QUERIES: &[u32] = &[1, 2, 3];
pub const PER_RECORD: &[u32] = &[0, 300, 500, 800];
pub const GUIDANCE_CHARS: &[u32] = &[0, 300, 500, 800];
pub const CONTEXT_TERMS: &[u32] = &[0, 4, 8];

impl Default for GeneratorSpec {
    fn default() -> Self {
        Self::selected()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_names_the_values_and_nothing_else() {
        let a = GeneratorSpec::initial();
        let mut b = GeneratorSpec::initial();
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash().len(), 16);
        b.restrain = true;
        assert_ne!(a.hash(), b.hash());
        assert_eq!(GeneratorSpec::from_json(&b.to_json()).unwrap(), b);
    }

    #[test]
    fn only_registered_values_are_accepted() {
        let mut g = GeneratorSpec::initial();
        g.top_k = 5;
        assert!(g.validate().unwrap_err().contains("top_k"));
        assert!(GeneratorSpec::from_json(&g.to_json()).is_err());
        assert!(GeneratorSpec::from_json(r#"{"top_k":3}"#).is_err());
        assert!(GeneratorSpec::selected().validate().is_ok());
        // The built-in copy is the file the selection wrote.
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../../../config/persona_generator.json"))
                .unwrap();
        let frozen = GeneratorSpec::from_json(&file["generator"].to_string()).unwrap();
        assert_eq!(frozen, GeneratorSpec::selected());
        assert_eq!(file["hash"], GeneratorSpec::selected().hash());
    }

    #[test]
    fn neighbours_differ_in_one_parameter_and_are_all_valid() {
        let g = GeneratorSpec::initial();
        let ns = g.neighbours();
        // 3 + 2 + 3 + 3 + 2 numeric alternatives, 1 pack, 2 guides, 6 flags.
        assert_eq!(ns.len(), 22);
        for (name, n) in &ns {
            assert!(n.validate().is_ok(), "{name}");
            assert_ne!(n, &g, "{name}");
            let (a, b) = (
                serde_json::to_value(&g).unwrap(),
                serde_json::to_value(n).unwrap(),
            );
            let changed = a
                .as_object()
                .unwrap()
                .iter()
                .filter(|(k, v)| b[k.as_str()] != **v)
                .count();
            assert_eq!(changed, 1, "{name}");
        }
        let mut names: Vec<&String> = ns.iter().map(|x| &x.0).collect();
        names.dedup();
        assert_eq!(names.len(), ns.len());
    }
}
