//! FR-475: allow / ask / deny rules for what an agent may do.
//!
//! The rule shape, the wildcard and the order of evaluation are OpenCode's (`packages/core/src/permission.ts`,
//! `packages/core/src/util/wildcard.ts`, revision 3ddd198, MIT; rewritten in Rust, no code copied): a rule is
//! (action, pattern, effect), `*` matches any run of characters, `?` one, a pattern ending in ` *` also matches
//! the command with no arguments, and the last matching rule wins. A command line is judged part by part, and
//! the strictest part decides (deny over ask over allow), which is also Codex's rule
//! (`codex-rs/execpolicy-rules/src/decision.rs`, revision f8cc658, Apache-2.0).
//!
//! From Codex's exec policy (`codex-rs/core/src/exec_policy.rs`,
//! `codex-rs/shell-command/src/command_safety/is_dangerous_command.rs`): a forced `rm` is never allowed
//! silently, a command line that cannot be split safely is treated as one opaque command, and some prefixes are
//! never offered as an "always allow" rule.
//!
//! Neither reference's shell parser is reused (tree-sitter-bash in Codex, a 2,585-line scanner in OpenCode).
//! The splitter here knows quotes and the four separators and gives up on anything else, which is the safe
//! direction: what it cannot read is not split, so no rule can allow a hidden part of it.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// What is being done: "edit", "run", "shell", or a pattern such as `*`.
    pub action: String,
    /// What it is done to: a path, a file, a command.
    pub pattern: String,
    pub effect: Effect,
}

impl Rule {
    pub fn new(action: &str, pattern: &str, effect: Effect) -> Self {
        Rule {
            action: action.into(),
            pattern: pattern.into(),
            effect,
        }
    }
}

/// Whether `pattern` matches all of `text`.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    // "git status *" also matches "git status".
    if let Some(head) = pattern.strip_suffix(" *")
        && glob(head.as_bytes(), text.as_bytes())
    {
        return true;
    }
    glob(pattern.as_bytes(), text.as_bytes())
}

/// Iterative glob with one backtrack point: linear in practice, no recursion on model-written input.
fn glob(p: &[u8], t: &[u8]) -> bool {
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == b'*')
}

/// The effect of the last rule that matches, or None when no rule does (the caller owns the default: OpenCode
/// asks, the code agent allows).
pub fn evaluate(rules: &[Rule], action: &str, resource: &str) -> Option<Effect> {
    rules
        .iter()
        .rev()
        .find(|r| wildcard_match(&r.action, action) && wildcard_match(&r.pattern, resource))
        .map(|r| r.effect)
}

/// The parts of a command line joined by `&&`, `||`, `;`, `|` or a line break, or None when the line holds
/// something that can hide a command (a substitution, a redirect, a subshell, a background job, an unclosed
/// quote).
pub fn split_command(cmd: &str) -> Option<Vec<String>> {
    let mut parts = vec![];
    let mut cur = String::new();
    let mut chars = cmd.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                }
                cur.push(c);
            }
            Some(_) => {
                match c {
                    '"' => quote = None,
                    '$' | '`' => return None,
                    '\\' => {
                        cur.push(c);
                        if let Some(n) = chars.next() {
                            cur.push(n);
                        }
                        continue;
                    }
                    _ => {}
                }
                cur.push(c);
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '\\' => {
                    cur.push(c);
                    cur.push(chars.next()?);
                }
                '$' | '`' | '<' | '>' | '(' | ')' | '{' | '}' => return None,
                '&' => {
                    // A single `&` starts a background job: not split.
                    chars.next_if_eq(&'&')?;
                    parts.push(std::mem::take(&mut cur));
                }
                '|' => {
                    chars.next_if_eq(&'|');
                    parts.push(std::mem::take(&mut cur));
                }
                ';' | '\n' => parts.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            },
        }
    }
    if quote.is_some() {
        return None;
    }
    parts.push(cur);
    let parts: Vec<String> = parts
        .into_iter()
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect();
    (!parts.is_empty()).then_some(parts)
}

/// Words a command may be wrapped in; the command after them is the one judged.
const WRAPPERS: [&str; 6] = ["sudo", "env", "nohup", "time", "command", "exec"];

/// Codex's one POSIX heuristic: `rm` with `-f` or `--force` in any flag, also behind a wrapper.
pub fn is_dangerous(part: &str) -> bool {
    let mut words = part
        .split_whitespace()
        .skip_while(|w| WRAPPERS.contains(w) || (w.contains('=') && !w.starts_with('-')));
    let Some(prog) = words.next() else {
        return false;
    };
    if prog.rsplit('/').next() != Some("rm") {
        return false;
    }
    words.any(|w| w == "--force" || (w.starts_with('-') && !w.starts_with("--") && w.contains('f')))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub effect: Effect,
    /// Each part of the command and what the rules say about it.
    pub parts: Vec<(String, Effect)>,
    /// The line could not be split and was judged whole.
    pub opaque: bool,
    /// A part is a forced delete.
    pub dangerous: bool,
}

/// Judge a command line under `rules` for `action` (usually "shell"). `default` applies to a part no rule
/// matches. An opaque line is denied when any deny rule exists for the action (it might hide what the rule
/// forbids), and otherwise is at best asked about. A forced delete is never better than "ask".
pub fn evaluate_command(rules: &[Rule], action: &str, cmd: &str, default: Effect) -> Decision {
    let Some(parts) = split_command(cmd) else {
        let any_deny = rules
            .iter()
            .any(|r| r.effect == Effect::Deny && wildcard_match(&r.action, action));
        let whole = cmd.trim().to_string();
        let effect = if any_deny {
            Effect::Deny
        } else {
            evaluate(rules, action, &whole)
                .unwrap_or(default)
                .max(Effect::Ask)
        };
        return Decision {
            effect,
            parts: vec![(whole, effect)],
            opaque: true,
            dangerous: false,
        };
    };
    let mut dangerous = false;
    let parts: Vec<(String, Effect)> = parts
        .into_iter()
        .map(|p| {
            let mut e = evaluate(rules, action, &p).unwrap_or(default);
            if is_dangerous(&p) {
                dangerous = true;
                e = e.max(Effect::Ask);
            }
            (p, e)
        })
        .collect();
    let effect = parts.iter().map(|(_, e)| *e).max().unwrap_or(Effect::Ask);
    Decision {
        effect,
        parts,
        opaque: false,
        dangerous,
    }
}

/// Programs for which "always allow" would allow anything (after Codex's `BANNED_PREFIX_SUGGESTIONS`).
const NEVER_ALWAYS: [&str; 16] = [
    "bash", "sh", "zsh", "python", "python3", "node", "perl", "ruby", "git", "rm", "sudo", "env",
    "npm", "xargs", "eval", "exec",
];

/// Programs whose first argument names what they do, so the rule keeps it ("cargo test *").
const TWO_WORD: [&str; 8] = [
    "cargo", "go", "pip", "uv", "make", "docker", "kubectl", "pytest",
];

/// The rule pattern to offer when a person answers "always" to one part of a command, or None when no pattern
/// for it would be safe.
pub fn always_pattern(part: &str) -> Option<String> {
    let mut words = part.split_whitespace();
    let prog = words.next()?;
    if NEVER_ALWAYS.contains(&prog) || prog.contains('/') || is_dangerous(part) {
        return None;
    }
    match words.next() {
        Some(sub) if TWO_WORD.contains(&prog) && !sub.starts_with('-') => {
            Some(format!("{prog} {sub} *"))
        }
        _ => Some(format!("{prog} *")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Effect::*;

    #[test]
    fn the_wildcard_matches_whole_strings() {
        assert!(wildcard_match("*", "anything at all"));
        assert!(wildcard_match("test_*.py", "test_add.py"));
        assert!(!wildcard_match("test_*.py", "solution.py"));
        assert!(wildcard_match("git status *", "git status"));
        assert!(wildcard_match("git status *", "git status --short"));
        assert!(!wildcard_match("git status *", "git statusx"));
        assert!(wildcard_match("a?c", "abc") && !wildcard_match("a?c", "ac"));
        assert!(wildcard_match("*.env.*", "prod.env.local"));
        assert!(wildcard_match("a*b*c", "a-x-b-y-b-c") && !wildcard_match("a*b*c", "a-b"));
        assert!(wildcard_match("", "") && !wildcard_match("", "x"));
    }

    #[test]
    fn the_last_matching_rule_wins() {
        let rules = [
            Rule::new("*", "*", Allow),
            Rule::new("edit", "test_*.py", Deny),
            Rule::new("edit", "test_scratch.py", Allow),
        ];
        assert_eq!(evaluate(&rules, "edit", "solution.py"), Some(Allow));
        assert_eq!(evaluate(&rules, "edit", "test_add.py"), Some(Deny));
        assert_eq!(evaluate(&rules, "edit", "test_scratch.py"), Some(Allow));
        assert_eq!(evaluate(&rules, "run", "test_add.py"), Some(Allow));
        assert_eq!(evaluate(&[], "edit", "x"), None);
    }

    #[test]
    fn a_command_line_is_split_outside_quotes_only() {
        assert_eq!(
            split_command("cargo  test && git status; ls | wc -l").unwrap(),
            ["cargo test", "git status", "ls", "wc -l"]
        );
        assert_eq!(
            split_command("echo 'a && b' \"c | d\"").unwrap(),
            ["echo 'a && b' \"c | d\""]
        );
        for opaque in [
            "echo $(rm -rf /)",
            "echo `id`",
            "cat x > y",
            "sleep 9 &",
            "(cd /; ls)",
            "echo \"$HOME\"",
            "echo 'unclosed",
        ] {
            assert!(split_command(opaque).is_none(), "{opaque}");
        }
        assert!(split_command("  ").is_none());
    }

    #[test]
    fn the_strictest_part_decides() {
        let rules = [
            Rule::new("shell", "*", Ask),
            Rule::new("shell", "git status *", Allow),
            Rule::new("shell", "ls *", Allow),
            Rule::new("shell", "curl *", Deny),
        ];
        assert_eq!(
            evaluate_command(&rules, "shell", "git status && ls -l", Allow).effect,
            Allow
        );
        assert_eq!(
            evaluate_command(&rules, "shell", "git status && make", Allow).effect,
            Ask
        );
        let d = evaluate_command(&rules, "shell", "ls | curl http://x", Allow);
        assert_eq!(d.effect, Deny);
        assert_eq!(d.parts[0].1, Allow);
    }

    #[test]
    fn what_cannot_be_split_is_never_allowed_silently() {
        let allow_all = [Rule::new("shell", "*", Allow)];
        let d = evaluate_command(&allow_all, "shell", "echo $(curl x)", Allow);
        assert!(d.opaque && d.effect == Ask);
        let with_deny = [
            Rule::new("shell", "*", Allow),
            Rule::new("shell", "curl *", Deny),
        ];
        assert_eq!(
            evaluate_command(&with_deny, "shell", "echo $(curl x)", Allow).effect,
            Deny
        );
    }

    #[test]
    fn a_forced_delete_is_asked_about_even_when_allowed() {
        assert!(is_dangerous("rm -rf build"));
        assert!(is_dangerous("sudo FOO=1 /bin/rm --force x"));
        assert!(!is_dangerous("rm -r build") && !is_dangerous("echo rm -f"));
        let rules = [Rule::new("shell", "*", Allow)];
        let d = evaluate_command(&rules, "shell", "ls && rm -f a", Allow);
        assert!(d.dangerous && d.effect == Ask);
    }

    #[test]
    fn always_is_offered_only_for_narrow_prefixes() {
        assert_eq!(
            always_pattern("cargo test -p x").as_deref(),
            Some("cargo test *")
        );
        assert_eq!(always_pattern("ls -la").as_deref(), Some("ls *"));
        assert_eq!(always_pattern("git push"), None);
        assert_eq!(always_pattern("python3 -c 'x'"), None);
        assert_eq!(always_pattern("./run.sh"), None);
    }
}
