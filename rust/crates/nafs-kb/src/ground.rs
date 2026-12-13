//! Evidence for the knowledge graph (Phase 41, FR-K89, FR-K90, FR-K92): where a model's quote is in its passage,
//! whether that quote (or its sentence) names both ends of the relation it is offered for, and the shorter names a
//! text uses for an entity once it has introduced it.
//!
//! Adapted from Ontology Anything (github.com/gogoymh/ontology-anything @ e8d4632, Apache-2.0):
//! `src/pipeline/grounded_v2/verify.rs` (the normaliser with an origin map and word boundaries; its bounded fuzzy match was not taken) and
//! `src/pipeline/schema_driven/mod.rs` (`locate_quote`, the grounding ladder, `short_forms`, `strip_honorific`). The
//! changes: one normaliser serves names and quotes, the ladder returns a verdict instead of mutating provenance, and
//! there is no calibrated "weak" tier (a weak relation is held, not scored by a hosted model).
//! Copyright 2026 the Ontology Anything authors; modifications copyright 2026 Dirac R&D Team.

use unicode_normalization::UnicodeNormalization;

/// Normalised text with, for each normalised char, the index of the source char it came from.
#[derive(Debug, Clone)]
pub struct NormText {
    pub chars: Vec<char>,
    pub origin: Vec<usize>,
}

/// NFC, lower case, separator punctuation as one space, other punctuation dropped, digit grouping kept whole
/// (`1,000` is `1000`), with a map back to the source. Origin indices count chars of the NFC form, which for the
/// precomposed text documents hold is the source itself.
pub fn normalize_with_map(s: &str) -> NormText {
    let src: Vec<char> = s.nfc().collect();
    let mut chars = Vec::with_capacity(src.len());
    let mut origin = Vec::with_capacity(src.len());
    let mut pending_space = false;
    for (idx, &c) in src.iter().enumerate() {
        let between_digits = idx > 0
            && src[idx - 1].is_ascii_digit()
            && src.get(idx + 1).is_some_and(|n| n.is_ascii_digit());
        if c.is_alphanumeric() {
            if pending_space && !chars.is_empty() {
                chars.push(' ');
                origin.push(idx);
            }
            pending_space = false;
            for lc in c.to_lowercase() {
                chars.push(lc);
                origin.push(idx);
            }
        } else if (c == ',' || c == '.') && between_digits {
            // `1,000` == `1000`: digit grouping never splits a number.
        } else if c.is_whitespace() || is_separator(c) {
            pending_space = true;
        }
    }
    NormText { chars, origin }
}

fn is_separator(c: char) -> bool {
    matches!(
        c,
        '-' | '_'
            | '/'
            | '|'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | ':'
            | ';'
            | '"'
            | '“'
            | '”'
            | '·'
            | '•'
            | '–'
            | '—'
            | '\''
            | '’'
            | ','
            | '\u{3001}'
            | '\u{3002}'
    )
}

pub fn normalize(s: &str) -> String {
    normalize_with_map(s).chars.into_iter().collect()
}

/// `needle` in `hay` (both normalised) on word boundaries for ASCII letters and digits, so "Ann" is not found inside
/// "Annual". Scripts without spaces (CJK) get no boundary check.
pub fn find_exact(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len())
        .find(|&i| hay[i..i + needle.len()] == *needle && boundary_ok(hay, i, i + needle.len()))
}

fn boundary_ok(hay: &[char], start: usize, end: usize) -> bool {
    let left = start == 0
        || !(hay[start - 1].is_ascii_alphanumeric() && hay[start].is_ascii_alphanumeric());
    let right = end >= hay.len()
        || !(hay[end].is_ascii_alphanumeric() && hay[end - 1].is_ascii_alphanumeric());
    left && right
}

/// Whether `hay` names one of `forms` as whole words, after normalisation. One-char forms count only outside ASCII.
pub fn names_one_of(hay: &str, forms: &[String]) -> bool {
    let h = normalize_with_map(hay).chars;
    forms.iter().any(|f| {
        let n: Vec<char> = normalize(f).chars().collect();
        if n.len() < 2 {
            return n.len() == 1 && !n[0].is_ascii() && h.contains(&n[0]);
        }
        find_exact(&h, &n).is_some()
    })
}

/// Char offsets of `needle` in `hay`, with whitespace collapsed and case folded on both sides.
pub fn locate(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let n: String = needle
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if n.chars().count() < 2 {
        return None;
    }
    let mut norm = String::new();
    let mut map: Vec<usize> = Vec::new();
    let mut prev_space = true;
    for (ci, c) in hay.chars().enumerate() {
        if c.is_whitespace() {
            if !prev_space {
                norm.push(' ');
                map.push(ci);
            }
            prev_space = true;
        } else {
            for lc in c.to_lowercase() {
                norm.push(lc);
                map.push(ci);
            }
            prev_space = false;
        }
    }
    let byte = norm.find(&n)?;
    let start_idx = norm[..byte].chars().count();
    let len = n.chars().count();
    Some((*map.get(start_idx)?, map.get(start_idx + len - 1)? + 1))
}

/// FR-K89: [`locate`] for a model's quote, also without the punctuation it added at its ends and with typographic
/// quotes and dashes made plain.
pub fn locate_quote(hay: &str, quote: &str) -> Option<(usize, usize)> {
    if let Some(hit) = locate(hay, quote) {
        return Some(hit);
    }
    let trimmed = quote.trim_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '“' | '”' | '‘' | '’'
            )
    });
    if trimmed != quote {
        if let Some(hit) = locate(hay, trimmed) {
            return Some(hit);
        }
    }
    let plain = |s: &str| -> String {
        s.chars()
            .map(|c| match c {
                '“' | '”' | '„' => '"',
                '‘' | '’' => '\'',
                '–' | '—' => '-',
                _ => c,
            })
            .collect()
    };
    let (ph, pq) = (plain(hay), plain(trimmed));
    // Same char count, so offsets in the plain text are offsets in `hay`.
    (ph != hay || pq != trimmed)
        .then(|| locate(&ph, &pq))
        .flatten()
}

/// The sentences holding chars `s..e` of `chars`, plus `extra` sentences on each side.
pub fn sentences_around(chars: &[char], s: usize, e: usize, extra: usize) -> (usize, usize) {
    let is_end = |i: usize| {
        matches!(chars[i], '.' | '!' | '?' | '。' | '\n')
            && chars.get(i + 1).is_none_or(|c| c.is_whitespace())
    };
    let mut a = s.min(chars.len());
    let mut seen = 0;
    while a > 0 {
        if is_end(a - 1) {
            seen += 1;
            if seen == extra + 1 {
                break;
            }
        }
        a -= 1;
    }
    let mut b = e.saturating_sub(1);
    let mut seen = 0;
    while b < chars.len() {
        if is_end(b) {
            seen += 1;
            if seen == extra + 1 {
                b += 1;
                break;
            }
        }
        b += 1;
    }
    while a < chars.len() && chars[a].is_whitespace() {
        a += 1;
    }
    (a.min(b), b.min(chars.len()))
}

/// Pronouns and bare definite descriptions a sentence may use for an entity it named before.
const PRONOUNS: &[&str] = &[
    "he",
    "she",
    "it",
    "they",
    "him",
    "her",
    "them",
    "his",
    "hers",
    "its",
    "their",
    "theirs",
    "we",
    "us",
    "our",
    "this",
    "that",
    "these",
    "those",
    "the company",
    "the firm",
    "the group",
    "the organization",
    "the organisation",
    "the person",
    "the team",
    "the university",
    "the agency",
    "the paper",
    "the model",
    "the patient",
    "the agreement",
];

pub fn refers_by_pronoun(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    let joined = format!(" {} ", words.join(" "));
    PRONOUNS.iter().any(|p| joined.contains(&format!(" {p} ")))
}

/// How a relation's evidence was found (FR-K90), or why it was not.
#[derive(Debug, Clone, PartialEq)]
pub enum Grounding {
    /// Kept: the evidence text, its char span in the passage, and which rung accepted it.
    Accepted {
        evidence: String,
        span: (usize, usize),
        by: &'static str,
    },
    /// The quote is real but names only one end nearby: held as `weak_evidence`.
    Weak { evidence: String },
    /// Held as `evidence_not_found`, with the reason.
    NotFound(&'static str),
}

fn elided_parts(quote: &str) -> Vec<&str> {
    quote
        .split('…')
        .flat_map(|p| p.split("..."))
        .map(|p| p.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '(' || c == ')'))
        .filter(|p| !p.is_empty())
        .collect()
}

/// FR-K90: the grounding ladder. `src` and `dst` are the surface forms of the two ends (name, aliases, short forms).
pub fn ground_relation(passage: &str, quote: &str, src: &[String], dst: &[String]) -> Grounding {
    let chars: Vec<char> = passage.chars().collect();
    let text = |a: usize, b: usize| -> String {
        chars[a..b]
            .iter()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let q = quote.trim();
    let parts = elided_parts(q);
    let missing = q.chars().count() < 12
        || (parts.len() >= 2 && parts.iter().all(|p| locate(passage, p).is_some()));
    let hit = if missing {
        None
    } else {
        locate_quote(passage, q)
    };
    let Some((s, e)) = hit else {
        if !missing {
            return Grounding::NotFound("the quote is not in the passage");
        }
        // A missing or elided quote: the first sentence of the passage that names both ends.
        let mut start = 0;
        while start < chars.len() {
            let (a, b) = sentences_around(&chars, start, start + 1, 0);
            let b = b.max(start + 1);
            let sentence = text(a.min(b), b);
            if names_one_of(&sentence, src) && names_one_of(&sentence, dst) {
                return Grounding::Accepted {
                    evidence: sentence,
                    span: (a.min(b), b),
                    by: "sentence",
                };
            }
            start = b;
        }
        return Grounding::NotFound("no quote, and no sentence names both ends");
    };
    let found = text(s, e);
    if names_one_of(&found, src) && names_one_of(&found, dst) {
        return Grounding::Accepted {
            evidence: found,
            span: (s, e),
            by: "quote",
        };
    }
    let (a, b) = sentences_around(&chars, s, e, 0);
    let sentence = text(a, b);
    if names_one_of(&sentence, src) && names_one_of(&sentence, dst) {
        return Grounding::Accepted {
            evidence: sentence,
            span: (a, b),
            by: "sentence",
        };
    }
    let (wa, wb) = sentences_around(&chars, s, e, 1);
    let window = text(wa, wb);
    let (src_near, dst_near) = (names_one_of(&window, src), names_one_of(&window, dst));
    if refers_by_pronoun(&found) && src_near && dst_near {
        return Grounding::Accepted {
            evidence: window,
            span: (wa, wb),
            by: "window",
        };
    }
    if (src_near && names_one_of(passage, dst)) || (dst_near && names_one_of(passage, src)) {
        return Grounding::Weak { evidence: window };
    }
    Grounding::NotFound("the quote does not name the relation's ends")
}

/// Courtesy titles that are not part of a name.
const HONORIFICS: &[&str] = &[
    "dr",
    "mr",
    "mrs",
    "ms",
    "mx",
    "miss",
    "prof",
    "professor",
    "sir",
    "dame",
    "rev",
];

/// `name` without leading courtesy titles, when at least two words remain.
pub fn strip_honorific(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut i = 0;
    while i < words.len()
        && HONORIFICS.contains(&words[i].trim_end_matches('.').to_lowercase().as_str())
    {
        i += 1;
    }
    (i > 0 && words.len() - i >= 2).then(|| words[i..].join(" "))
}

/// Words that never stand for an entity on their own.
const NOT_SHORT_FORMS: &[&str] = &[
    "the",
    "of",
    "and",
    "for",
    "inc",
    "ltd",
    "llc",
    "gmbh",
    "corp",
    "co",
    "plc",
    "sa",
    "ag",
    "bv",
    "nv",
    "pty",
    "de",
    "la",
    "von",
    "van",
    "new",
    "team",
    "group",
    "project",
    "university",
    "institute",
    "company",
    "hospital",
    "clinic",
    "center",
    "centre",
];

fn fold(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// FR-K92: shorter forms a text uses for `name` once introduced: the label before a colon, the name without a
/// courtesy title, and the first and last word of a capitalised multi-word name (at least 4 chars, not a stop word,
/// not all digits).
pub fn short_forms(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: &str| {
        let s = s
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
        if s.chars().count() >= 3 && !out.iter().any(|o| o == s) && fold(s) != fold(name) {
            out.push(s.to_string());
        }
    };
    if let Some((head, rest)) = name.split_once(':') {
        if !rest.trim().is_empty() && head.split_whitespace().count() <= 3 {
            push(head);
        }
    }
    let base = strip_honorific(name).unwrap_or_else(|| name.to_string());
    if base != name {
        push(&base);
    }
    let words: Vec<&str> = base
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-'))
        .filter(|w| !w.is_empty())
        .collect();
    let capital = |w: &str| w.chars().next().is_some_and(char::is_uppercase);
    if words.len() >= 2 && !name.contains(':') {
        for w in [words[0], words[words.len() - 1]] {
            let lw = w.to_lowercase();
            if capital(w)
                && w.chars().count() >= 4
                && !NOT_SHORT_FORMS.contains(&lw.as_str())
                && !w.chars().all(|c| c.is_ascii_digit())
            {
                push(w);
            }
        }
    }
    out
}

/// Whether `short` is one of `long`'s short forms (compared after folding).
pub fn is_short_form(short: &str, long: &str) -> bool {
    let f = fold(short);
    !f.is_empty() && short_forms(long).iter().any(|s| fold(s) == f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: &[&str]) -> Vec<String> {
        x.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normaliser_folds_case_punctuation_and_digit_grouping() {
        assert_eq!(normalize("ACME  Corp."), "acme corp");
        assert_eq!(normalize("1,000 units"), "1000 units");
        assert_eq!(normalize("PO-4471"), "po 4471");
        assert_eq!(normalize("“Quoted”—text"), "quoted text");
        let n = normalize_with_map("Hi, Bob");
        assert_eq!(n.origin[n.chars.iter().position(|c| *c == 'b').unwrap()], 4);
    }

    #[test]
    fn exact_match_respects_word_boundaries() {
        let h: Vec<char> = normalize("the annual report by ann lee").chars().collect();
        let ann: Vec<char> = "ann".chars().collect();
        assert_eq!(find_exact(&h, &ann), Some(21));
        assert!(!names_one_of("Annual reports", &v(&["Ann"])));
        assert!(names_one_of("Signed by Ann.", &v(&["Ann"])));
        assert!(names_one_of(
            "Fernhill Outdoor placed PO-4471.",
            &v(&["po 4471"])
        ));
    }

    #[test]
    fn quotes_are_found_despite_punctuation_and_typography() {
        let p =
            "The order ships from the Reno Fulfillment Center — once stock is in. It is “urgent”.";
        assert!(locate_quote(p, "The order ships from the Reno Fulfillment Center").is_some());
        assert!(locate_quote(p, "the order SHIPS  from the reno fulfillment center.").is_some());
        assert!(locate_quote(p, "Center - once stock is in").is_some());
        assert!(locate_quote(p, "It is \"urgent\"").is_some());
        assert!(locate_quote(p, "The order ships from Ogden").is_none());
    }

    #[test]
    fn the_ladder_needs_both_ends() {
        let p = "TideNet was written by Mireille Okonjo. She works at the Halden Institute. The weather was fine.";
        let okonjo = v(&["Mireille Okonjo", "Okonjo"]);
        let tidenet = v(&["TideNet"]);
        let halden = v(&["Halden Institute"]);
        match ground_relation(
            p,
            "TideNet was written by Mireille Okonjo.",
            &okonjo,
            &tidenet,
        ) {
            Grounding::Accepted { by, .. } => assert_eq!(by, "quote"),
            g => panic!("{g:?}"),
        }
        // A fragment of the sentence is widened to the sentence.
        match ground_relation(p, "written by Mireille Okonjo", &okonjo, &tidenet) {
            Grounding::Accepted { by, evidence, .. } => {
                assert_eq!(by, "sentence");
                assert_eq!(evidence, "TideNet was written by Mireille Okonjo.");
            }
            g => panic!("{g:?}"),
        }
        // "She" refers back: the window around the quote names both.
        match ground_relation(p, "She works at the Halden Institute.", &okonjo, &halden) {
            Grounding::Accepted { by, .. } => assert_eq!(by, "window"),
            g => panic!("{g:?}"),
        }
        // A real sentence that names neither end does not support the relation.
        assert!(matches!(
            ground_relation(p, "The weather was fine.", &okonjo, &tidenet),
            Grounding::NotFound(_)
        ));
        // An invented quote.
        assert!(matches!(
            ground_relation(
                p,
                "TideNet was funded by the Halden Institute.",
                &halden,
                &tidenet
            ),
            Grounding::NotFound("the quote is not in the passage")
        ));
        // No quote: the first sentence naming both ends.
        match ground_relation(p, "", &okonjo, &tidenet) {
            Grounding::Accepted { by, span, .. } => {
                assert_eq!(by, "sentence");
                assert_eq!(span.0, 0);
            }
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn weak_when_only_one_end_is_near() {
        let p = "Contract C-7 was signed in Lyon.\n\nParties: Brightwater Data Inc.\n\nIt runs for two years.";
        let g = ground_relation(
            p,
            "It runs for two years.",
            &v(&["Contract C-7"]),
            &v(&["Lyon"]),
        );
        assert!(
            matches!(g, Grounding::NotFound(_) | Grounding::Weak { .. }),
            "{g:?}"
        );
    }

    #[test]
    fn short_forms_of_names() {
        assert_eq!(
            short_forms("TideNet: Lightweight Segmentation of Plankton Imagery"),
            v(&["TideNet"])
        );
        assert_eq!(
            short_forms("Dr. Naomi Castell"),
            v(&["Naomi Castell", "Naomi", "Castell"])
        );
        assert_eq!(short_forms("Brightwater Data Inc."), v(&["Brightwater"]));
        assert!(short_forms("New York").is_empty() || short_forms("New York") == v(&["York"]));
        assert!(is_short_form("Okonjo", "Mireille Okonjo"));
        assert!(!is_short_form("Mireille", "Okonjo"));
        assert!(short_forms("Halden Institute").contains(&"Halden".to_string()));
    }
}
