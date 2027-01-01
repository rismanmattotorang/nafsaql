//! Phase 47 (FR-485 to FR-488): four steps a search may add, none of which calls a model.
//!
//! - **Repeats collapsed** (`dedup_cos`): a passage whose vector is nearly the vector of a passage already taken says
//!   the same thing (the same paper uploaded as PDF and as TeX, a chunk overlap); it gives its place to the next
//!   passage and goes to the end of the list. Compared by vector, so it does not depend on how the two copies were
//!   split into sentences (the reason the Phase 44 sentence filter failed).
//! - **Term proximity** (`proximity`): question words that stand close together in a passage count for more than the
//!   same words scattered (Büttcher, Clarke and Lushman 2006, BM25TP), computed for the best passages by words only.
//! - **Bridge terms** (`bridge`): the distinctive terms of the passages nearest in *meaning* join the words of the
//!   question at a low weight. RM3 feedback seeded by the words' own best passages was measured in Phase 25 and
//!   drifted; seeded by the meaning arm it is aimed at the reworded question, whose words are not the base's words.
//! - **Vector feedback** (`rocchio`): the question's vector moves toward the mean of its nearest passages and the
//!   scan is run again (Rocchio in the embedding space; Li et al. 2021).
//!
//! What is on by default is what a held-out measurement supported (`docs/spec/rag_sota_upgrade_spec.md` §5).

use std::collections::HashMap;

use super::{normalise, Analyzer, Base};
use crate::vcache::dot;

/// Terms from the passages nearest in meaning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bridge {
    pub passages: usize,
    pub terms: usize,
    pub weight: f32,
    /// Only when the best passage by words holds less than this share of the question's term weight (see
    /// `Base::term_cover`); 1.0 or more = always.
    pub below_cover: f32,
}

/// Feedback in the embedding space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rocchio {
    pub passages: usize,
    pub beta: f32,
}

/// Search options added in Phase 47. Kept apart from `Params` so code that builds `Params` field by field still
/// compiles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extras {
    /// Cosine at or above which a passage repeats one already taken; 0 = keep repeats.
    pub dedup_cos: f32,
    /// Weight of the proximity score added to the words' score for ranking; 0 = off.
    pub proximity: f32,
    pub bridge: Option<Bridge>,
    pub rocchio: Option<Rocchio>,
}

impl Extras {
    /// Every step off: the search as it was before Phase 47.
    pub const OFF: Extras = Extras {
        dedup_cos: 0.0,
        proximity: 0.0,
        bridge: None,
        rocchio: None,
    };
}

impl Default for Extras {
    fn default() -> Self {
        DEFAULT_EXTRAS
    }
}

/// The defaults, set from the Phase 47 measurements (`benchmarks/phase47_rag/`).
pub const DEFAULT_EXTRAS: Extras = Extras::OFF;

/// Distance (in terms) beyond which two question words in a passage are not counted as near each other.
const NEAR: usize = 8;

impl Base {
    /// The unit vector of passage `g`, when it has one.
    pub(super) fn vector_of(&self, g: u32) -> Option<&[f32]> {
        if g as usize >= self.n {
            return None;
        }
        let (part, i) = self.locate(g);
        (part.dims > 0 && part.has_vec[i]).then(|| &part.vecs[i * part.dims..(i + 1) * part.dims])
    }

    /// Cosine of two passages' vectors; none when either has no vector.
    pub fn cosine_between(&self, a: u32, b: u32) -> Option<f32> {
        Some(dot(self.vector_of(a)?, self.vector_of(b)?))
    }

    /// Move the repeats in a ranked list to its end: a passage is a repeat when its vector's cosine with one of the
    /// first `k` passages already kept is at least `cos`. A passage without a vector is never a repeat. The order of
    /// everything kept is unchanged.
    pub fn collapse_repeats(&self, ranked: Vec<(u32, f64)>, k: usize, cos: f32) -> Vec<(u32, f64)> {
        if cos <= 0.0 || ranked.len() < 2 {
            return ranked;
        }
        let mut kept: Vec<(u32, f64)> = Vec::with_capacity(ranked.len());
        let mut repeats = Vec::new();
        for (g, s) in ranked {
            let repeat = kept.len() < k
                && self.vector_of(g).is_some_and(|v| {
                    kept.iter()
                        .filter_map(|(h, _)| self.vector_of(*h))
                        .any(|w| dot(v, w) >= cos)
                });
            if repeat {
                repeats.push((g, s));
            } else {
                kept.push((g, s));
            }
        }
        kept.extend(repeats);
        kept
    }

    /// The proximity score of passage `g` for the question's terms (BM25TP): every pair of neighbouring occurrences
    /// of two different question terms, at most `NEAR` terms apart, adds the other term's IDF over the squared
    /// distance to each of the two; a term's sum is saturated like a term frequency.
    pub fn proximity(&self, g: u32, terms: &[(String, f32)], k1: f32) -> f32 {
        if terms.len() < 2 || g as usize >= self.n {
            return 0.0;
        }
        let (part, local) = self.locate(g);
        // The question's terms as this document numbers them; a term the document does not hold cannot occur.
        let ids: Vec<(u32, usize)> = terms
            .iter()
            .enumerate()
            .filter_map(|(i, (t, _))| part.term_ids.get(t.as_str()).map(|id| (*id, i)))
            .collect();
        if ids.len() < 2 {
            return 0.0;
        }
        let n = self.n as f32;
        let idf: Vec<f32> = terms
            .iter()
            .map(|(t, _)| {
                let df = self.df(t) as f32;
                (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
            })
            .collect();
        let mut acc = vec![0f32; terms.len()];
        let mut last: Option<(usize, usize)> = None;
        for (pos, id) in part.seqs[local].iter().enumerate() {
            let Some(&(_, q)) = ids.iter().find(|x| x.0 == *id) else {
                continue;
            };
            if let Some((lp, lq)) = last {
                let d = pos - lp;
                if lq != q && d <= NEAR {
                    let w = 1.0 / (d * d) as f32;
                    acc[q] += idf[lq] * w;
                    acc[lq] += idf[q] * w;
                }
            }
            last = Some((pos, q));
        }
        acc.iter()
            .zip(&idf)
            .zip(terms)
            .map(|((a, i), (_, qw))| qw * i.min(1.0) * a * (k1 + 1.0) / (a + k1))
            .sum()
    }

    /// The most distinctive terms of the passages `seeds` that are not already among `have`: (term, weight), the best
    /// weighing `weight` and the rest in proportion (term frequency times IDF). Numbers and terms that more than a
    /// fifth of the passages hold are left out.
    pub fn feedback_terms(
        &self,
        an: &Analyzer,
        seeds: &[u32],
        have: &[(String, f32)],
        count: usize,
        weight: f32,
    ) -> Vec<(String, f32)> {
        if seeds.is_empty() || count == 0 || weight <= 0.0 {
            return Vec::new();
        }
        let n = self.n as f32;
        let mut tf: HashMap<String, f32> = HashMap::new();
        for &g in seeds {
            if (g as usize) < self.n {
                an.terms(self.text_of(g), |t| *tf.entry(t).or_insert(0.0) += 1.0);
            }
        }
        let mut extra: Vec<(String, f32)> = tf
            .into_iter()
            .filter(|(t, _)| {
                !have.iter().any(|x| &x.0 == t)
                    && t.chars().count() > 2
                    && !t.chars().all(|c| c.is_ascii_digit() || c == '.')
            })
            .filter_map(|(t, tf)| {
                let df = self.df(&t) as f32;
                (df <= (n / 5.0).max(2.0)).then(|| {
                    let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
                    (t, tf.sqrt() * idf)
                })
            })
            .collect();
        extra.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        extra.truncate(count);
        let top = extra.first().map_or(1.0, |x| x.1).max(f32::MIN_POSITIVE);
        extra
            .into_iter()
            .map(|(t, w)| (t, weight * w / top))
            .collect()
    }

    /// The question's vector moved toward the mean of the passages `seeds` (unit length again).
    pub fn moved_query(&self, q: &[f32], seeds: &[u32], beta: f32) -> Vec<f32> {
        let mut out = q.to_vec();
        normalise(&mut out);
        let vs: Vec<&[f32]> = seeds
            .iter()
            .filter_map(|g| self.vector_of(*g))
            .filter(|v| v.len() == out.len())
            .collect();
        if vs.is_empty() || beta <= 0.0 {
            return out;
        }
        let share = beta / vs.len() as f32;
        for v in vs {
            for (o, x) in out.iter_mut().zip(v) {
                *o += share * x;
            }
        }
        normalise(&mut out);
        out
    }
}
