//! What belongs in a pack (FR-P15, FR-P16), as the person wrote it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Criteria {
    /// What the pack is about, in the person's words. It also steers which links a crawl follows first.
    pub about: String,
    /// A page must have at least one of these words or phrases.
    pub include: Vec<String>,
    /// A page with one of these in its title or address is not kept.
    pub exclude: Vec<String>,
    pub min_words: usize,
    /// Two-letter codes; empty means any language. A page that does not say its language is kept.
    pub languages: Vec<String>,
    /// 0 to 1: the lowest similarity of a page to `about`.
    pub min_relevance: f32,
}

impl Criteria {
    /// Trim, drop blanks and repeats, and refuse what makes no sense.
    pub fn cleaned(mut self) -> Result<Criteria, String> {
        let tidy = |v: Vec<String>, max: usize| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for s in v {
                let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
                if !s.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&s)) {
                    out.push(s.chars().take(80).collect());
                }
            }
            out.truncate(max);
            out
        };
        self.about = self.about.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.about.chars().count() > 500 {
            return Err("Describe the subject in at most 500 characters.".into());
        }
        self.include = tidy(self.include, 50);
        self.exclude = tidy(self.exclude, 50);
        self.languages = tidy(self.languages, 20)
            .into_iter()
            .map(|l| {
                l.split(['-', '_'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
            })
            .collect();
        if self
            .languages
            .iter()
            .any(|l| !(2..=3).contains(&l.len()) || !l.chars().all(|c| c.is_ascii_alphabetic()))
        {
            return Err("Write languages as two-letter codes, such as en or id.".into());
        }
        if !(0.0..=1.0).contains(&self.min_relevance) {
            return Err("The lowest relevance is a number from 0 to 1.".into());
        }
        if self.min_words > 100_000 {
            return Err("The fewest words must be at most 100,000.".into());
        }
        Ok(self)
    }

    /// The reason a page does not belong, in words, or None when it does. `relevance` is None when it was not measured.
    pub fn reject(
        &self,
        title: &str,
        url: &str,
        text: &str,
        lang: &str,
        words: usize,
        relevance: Option<f32>,
    ) -> Option<String> {
        if words < self.min_words {
            return Some(format!(
                "it has {words} words, fewer than {}",
                self.min_words
            ));
        }
        let code = lang
            .split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if !self.languages.is_empty() && !code.is_empty() && !self.languages.contains(&code) {
            return Some(format!("its language is {code}"));
        }
        let head = format!("{} {}", title, url.replace(['_', '-', '/'], " ")).to_lowercase();
        if let Some(w) = self
            .exclude
            .iter()
            .find(|w| has_phrase(&head, &w.to_lowercase()))
        {
            return Some(format!("its title has \u{201c}{w}\u{201d}"));
        }
        if !self.include.is_empty() {
            let body = format!("{title}\n{text}").to_lowercase();
            if !self
                .include
                .iter()
                .any(|w| has_phrase(&body, &w.to_lowercase()))
            {
                return Some("it has none of the words you asked for".into());
            }
        }
        if let Some(r) = relevance {
            if r < self.min_relevance {
                return Some(format!(
                    "its relevance is {r:.2}, below {:.2}",
                    self.min_relevance
                ));
            }
        }
        None
    }
}

/// Whole-word match: "art" is not in "party".
pub fn has_phrase(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    hay.match_indices(needle).any(|(i, m)| {
        let before = hay[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after = hay[i + m.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_rule_gives_its_reason() {
        let c = Criteria {
            include: vec!["barn owl".into(), " barn  owl".into()],
            exclude: vec!["List of".into()],
            min_words: 5,
            languages: vec!["EN-gb".into()],
            min_relevance: 0.4,
            ..Default::default()
        }
        .cleaned()
        .unwrap();
        assert_eq!(c.include.len(), 1);
        let r = |t: &str, x: &str, l: &str, w, rel| c.reject(t, "https://a.b/wiki/X", x, l, w, rel);
        assert_eq!(r("Owl", "the Barn Owl hunts", "en-US", 9, Some(0.5)), None);
        assert!(r("Owl", "barn owl", "en", 2, None)
            .unwrap()
            .contains("fewer than 5"));
        assert!(r("Owl", "barn owl", "de", 9, None)
            .unwrap()
            .contains("language"));
        assert!(r("List of owls", "barn owl", "en", 9, None)
            .unwrap()
            .contains("title"));
        assert!(r("Owl", "barn owls", "en", 9, None)
            .unwrap()
            .contains("none of the words"));
        assert!(r("Owl", "barn owl", "", 9, Some(0.1))
            .unwrap()
            .contains("relevance"));
    }

    #[test]
    fn nonsense_is_refused() {
        assert!(Criteria {
            min_relevance: 2.0,
            ..Default::default()
        }
        .cleaned()
        .is_err());
        assert!(Criteria {
            languages: vec!["english".into()],
            ..Default::default()
        }
        .cleaned()
        .is_err());
        assert!(serde_json::from_str::<Criteria>(r#"{"abuot":"x"}"#).is_err());
    }
}
