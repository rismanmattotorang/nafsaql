//! Phase 47 (FR-479): mask secrets before a turn is kept in the recall memory.
//!
//! Codex redacts what its memory pipeline stores (`codex-rs/memories/write/src/phase1.rs` calls
//! `codex_secrets::redact_secrets`, `codex-rs/secrets/src/sanitizer.rs`, revision f8cc658, Apache-2.0). The four
//! patterns of that function are matched here by hand, without a regex engine, plus the GitHub token prefixes
//! of its `redact_command_history`:
//!
//! - `sk-` followed by 20 or more letters and digits; `github_pat_`, `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`
//!   followed by 20 or more;
//! - `AKIA` and 16 capitals or digits (an AWS access key id);
//! - `Bearer` and a token of 16 or more characters;
//! - `api_key`, `token`, `secret` or `password`, then `:` or `=`, then a value of 8 or more characters.
//!
//! Two deliberate differences in the last rule. The name may be the end of a longer one (`MY_API_KEY=…`), which
//! Codex's `\b` does not match. And the value must hold something other than letters: recalled text is prose,
//! and "the token: explanation follows" is not a secret. Best effort, like the original: it lowers the chance
//! that a pasted key comes back in a later prompt, it does not promise it.

pub const MASK: &str = "[REDACTED_SECRET]";

const ASSIGNED: [&str; 6] = [
    "api_key", "api-key", "apikey", "token", "secret", "password",
];
const PREFIXES: [&str; 7] = ["sk-", "github_pat_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_"];

fn run(b: &[u8], from: usize, ok: impl Fn(u8) -> bool) -> usize {
    b[from.min(b.len())..]
        .iter()
        .take_while(|c| ok(**c))
        .count()
}

fn starts_ci(b: &[u8], at: usize, word: &str) -> bool {
    b.len() >= at + word.len() && b[at..at + word.len()].eq_ignore_ascii_case(word.as_bytes())
}

/// A secret starting at `at`: how many bytes of the input it covers, and how many of those are kept before
/// the mask (the name and the `=` of an assignment, the word `Bearer`).
fn secret_at(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let boundary = at == 0 || !b[at - 1].is_ascii_alphanumeric();
    if !boundary {
        return None;
    }
    if starts_ci(b, at, "bearer") {
        let gap = run(b, at + 6, |c| c == b' ' || c == b'\t');
        let tok = run(b, at + 6 + gap, |c| {
            c.is_ascii_alphanumeric() || b"._~+/-".contains(&c)
        });
        if gap > 0 && tok >= 16 {
            let pad = run(b, at + 6 + gap + tok, |c| c == b'=');
            return Some((6 + gap + tok + pad, 6 + gap));
        }
    }
    for p in PREFIXES {
        if b[at..].starts_with(p.as_bytes()) {
            let n = run(b, at + p.len(), |c| {
                c.is_ascii_alphanumeric() || (p != "sk-" && (c == b'_' || c == b'-'))
            });
            if n >= 20 {
                return Some((p.len() + n, 0));
            }
        }
    }
    if b[at..].starts_with(b"AKIA") && (at == 0 || !word(b[at - 1])) {
        let n = run(b, at + 4, |c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if n == 16 && !b.get(at + 20).is_some_and(|c| word(*c)) {
            return Some((20, 0));
        }
    }
    for name in ASSIGNED {
        if !starts_ci(b, at, name) {
            continue;
        }
        let mut i = at + name.len();
        i += run(b, i, |c| c.is_ascii_whitespace());
        if !matches!(b.get(i), Some(b':' | b'=')) {
            continue;
        }
        i += 1;
        i += run(b, i, |c| c.is_ascii_whitespace());
        if matches!(b.get(i), Some(b'"' | b'\'')) {
            i += 1;
        }
        let n = run(b, i, |c| {
            !c.is_ascii_whitespace() && c != b'"' && c != b'\''
        });
        // Punctuation that ends a sentence is not part of what makes a value look like a secret.
        let value = &b[i..i + n];
        let core = value.len()
            - value
                .iter()
                .rev()
                .take_while(|c| b".,;:!?)".contains(c))
                .count();
        if n >= 8 && value[..core].iter().any(|c| !c.is_ascii_alphabetic()) {
            return Some((i + n - at, i - at));
        }
    }
    None
}

impl crate::Store {
    /// Whether turns are masked before the recall memory stores them (on unless turned off).
    pub fn redacts_secrets(&self) -> bool {
        self.redact_secrets
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_redact_secrets(&self, on: bool) {
        self.redact_secrets
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }
}

/// `text` with every secret it recognises replaced by [`MASK`].
pub fn redact_secrets(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut skip_to = 0;
    for (i, c) in text.char_indices() {
        if i < skip_to {
            continue;
        }
        // Every pattern starts with an ASCII letter.
        let hit = c
            .is_ascii_alphabetic()
            .then(|| secret_at(b, i))
            .flatten()
            .filter(|(len, keep)| {
                text.is_char_boundary(i + keep) && text.is_char_boundary(i + len)
            });
        if let Some((len, keep)) = hit {
            out.push_str(&text[i..i + keep]);
            out.push_str(MASK);
            skip_to = i + len;
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_tokens_are_masked_and_the_rest_is_kept() {
        let key = format!("sk-{}", "a1B2".repeat(6));
        assert_eq!(
            redact_secrets(&format!("Q: my key is {key}, is it valid?")),
            "Q: my key is [REDACTED_SECRET], is it valid?"
        );
        assert_eq!(
            redact_secrets("id AKIAIOSFODNN7EXAMPLE here"),
            "id [REDACTED_SECRET] here"
        );
        assert_eq!(
            redact_secrets("Authorization: bearer abcdefghijklmnop.qrstu== ok"),
            "Authorization: bearer [REDACTED_SECRET] ok"
        );
        let gh = format!("ghp_{}", "x9".repeat(18));
        assert_eq!(
            redact_secrets(&format!("push with {gh}")),
            "push with [REDACTED_SECRET]"
        );
    }

    #[test]
    fn assignments_keep_their_name_and_lose_their_value() {
        assert_eq!(
            redact_secrets("set MY_API_KEY=abc123def456 then run"),
            "set MY_API_KEY=[REDACTED_SECRET] then run"
        );
        assert_eq!(
            redact_secrets("password: \"hunter2-hunter2\" é"),
            "password: \"[REDACTED_SECRET]\" é"
        );
        assert_eq!(
            redact_secrets("Token = 9f8e7d6c5b4a"),
            "Token = [REDACTED_SECRET]"
        );
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        for s in [
            "What is a token: explanation please, and why is the password: important?",
            "The secret = knowledge of sk-learn and risk-taking.",
            "password: short1",
            "A bearer of good news arrived",
            "AKIAIOSFODNN7EXAMPLEX is too long, AKIA123 too short",
            "mytoken: abc12345678",
            "héllo wörld, ünïcode stays",
            "",
        ] {
            assert_eq!(redact_secrets(s), s);
        }
    }
}
