//! Words: how a request, a record and a term are compared.

use std::collections::HashSet;

/// Function words: never a subject, never counted in the grounding check.
pub const STOP: &[&str] = &[
    "a", "about", "after", "again", "all", "also", "am", "an", "and", "any", "are", "as", "at",
    "be", "because", "been", "before", "being", "but", "by", "can", "could", "did", "do", "does",
    "doing", "done", "each", "even", "ever", "every", "few", "for", "from", "get", "got", "had",
    "has", "have", "having", "he", "her", "here", "him", "his", "how", "i", "if", "in", "into",
    "is", "it", "its", "just", "lot", "lots", "many", "may", "me", "might", "more", "most", "much",
    "must", "my", "mine", "myself", "no", "nor", "not", "now", "of", "off", "often", "on", "once",
    "one", "only", "or", "other", "our", "ours", "out", "over", "own", "per", "quite", "rather",
    "really", "same", "shall", "she", "should", "since", "so", "some", "still", "such", "than",
    "that", "the", "their", "them", "then", "there", "these", "they", "thing", "things", "this",
    "those", "through", "to", "too", "under", "until", "up", "us", "very", "was", "we", "were",
    "what", "when", "where", "which", "while", "who", "whom", "whose", "why", "will", "with",
    "would", "yet", "you", "your", "yours", "don't", "doesn't", "didn't", "can't", "cannot",
    "won't", "isn't", "aren't", "wasn't", "i'm", "i've", "i'll", "i'd", "it's", "that's",
    "there's", "what's", "let's", "you're", "please",
];

/// A word as it is compared: lower case, with a plural ending folded ("recipes" and "recipe" are one word).
pub fn fold(word: &str) -> String {
    let w = word.to_lowercase();
    let n = w.chars().count();
    if n > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if n > 4 && w.ends_with("es") {
        let stem = &w[..w.len() - 2];
        if ["s", "x", "z", "ch", "sh"]
            .iter()
            .any(|e| stem.ends_with(e))
        {
            return stem.to_string();
        }
    }
    if n > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        return w[..w.len() - 1].to_string();
    }
    w
}

/// The words of a text, folded. An apostrophe stays inside a word ("don't"); everything else separates.
pub fn words(text: &str) -> Vec<String> {
    text.replace('\u{2019}', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.trim_matches('\''))
        // A possessive is the word itself ("sister's" is "sister").
        .map(|w| {
            w.strip_suffix("'s")
                .or_else(|| w.strip_suffix("'S"))
                .unwrap_or(w)
        })
        .filter(|w| !w.is_empty())
        .map(fold)
        .collect()
}

/// Whether a folded word is a function word.
pub fn is_stop(word: &str) -> bool {
    STOP.contains(&word)
}

/// The words of a text that carry content: folded, longer than two characters, not function words, not numbers
/// alone.
pub fn content_words(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|w| w.chars().count() > 2 && !is_stop(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .collect()
}

/// A request or a record, prepared once for many term tests.
pub struct Words {
    pub list: Vec<String>,
    set: HashSet<String>,
}

impl Words {
    pub fn new(text: &str) -> Self {
        let list = words(text);
        let set = list.iter().cloned().collect();
        Self { list, set }
    }

    /// Whether `term` (one or more words) occurs: every word of it, in order and next to each other.
    pub fn has(&self, term: &str) -> bool {
        let t = words(term);
        match t.len() {
            0 => false,
            1 => self.set.contains(&t[0]),
            n => self.list.windows(n).any(|w| w == t.as_slice()),
        }
    }
}

/// The first `max` characters of a text.
pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_endings_fold_to_one_word() {
        assert_eq!(fold("Recipes"), "recipe");
        assert_eq!(fold("dishes"), "dish");
        assert_eq!(fold("berries"), "berry");
        assert_eq!(fold("glass"), "glass");
        assert_eq!(fold("bus"), "bus");
        assert_eq!(fold("tennis"), "tennis");
        assert_eq!(fold("cats"), "cat");
    }

    #[test]
    fn a_term_matches_whole_words_in_order() {
        let w = Words::new("Any good vegetarian recipes for a week-night dinner?");
        assert!(w.has("recipe"));
        assert!(w.has("Vegetarian Recipe"));
        assert!(!w.has("recipe vegetarian"));
        assert!(!w.has("din"));
        assert!(!w.has(""));
    }

    #[test]
    fn content_words_leave_out_function_words_and_numbers() {
        assert_eq!(
            content_words("I don't eat the 2 peanuts at my desk"),
            vec!["eat", "peanut", "desk"]
        );
    }
}
