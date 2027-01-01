//! robots.txt (FR-P02, RFC 9309): the group for our agent name or `*`, the longest matching rule wins, and `Allow` wins
//! a tie.

/// The rules that apply to one agent on one host.
#[derive(Debug, Clone, Default)]
pub struct Robots {
    rules: Vec<(bool, String)>,
    pub delay_ms: Option<u64>,
    /// The host could not be asked: nothing may be fetched.
    closed: bool,
}

/// The most of a robots.txt that is read (RFC 9309 asks for at least 500 KiB).
const MAX: usize = 512 * 1024;
const MAX_DELAY_MS: u64 = 10_000;

impl Robots {
    pub fn allow_all() -> Robots {
        Robots::default()
    }
    pub fn deny_all() -> Robots {
        Robots {
            closed: true,
            ..Default::default()
        }
    }

    /// `agent` is the product name without a version.
    pub fn parse(text: &str, agent: &str) -> Robots {
        let mut end = text.len().min(MAX);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let agent = agent.to_ascii_lowercase();
        let (mut ours, mut any) = (Robots::default(), Robots::default());
        let mut found = false;
        let (mut for_us, mut for_any, mut in_rules) = (false, false, true);
        for line in text[..end].trim_start_matches('\u{feff}').lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if in_rules {
                        (for_us, for_any, in_rules) = (false, false, false);
                    }
                    let name = v
                        .split('/')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if name == "*" {
                        for_any = true;
                    } else if name == agent {
                        for_us = true;
                        found = true;
                    }
                }
                "allow" | "disallow" => {
                    in_rules = true;
                    // An empty Disallow allows everything: it adds no rule.
                    if v.is_empty() {
                        continue;
                    }
                    let rule = (k == "allow", canonical(v));
                    if for_us {
                        ours.rules.push(rule.clone());
                    }
                    if for_any {
                        any.rules.push(rule);
                    }
                }
                "crawl-delay" => {
                    in_rules = true;
                    if let Ok(s) = v.parse::<f64>() {
                        let ms = Some(((s.max(0.0) * 1000.0) as u64).min(MAX_DELAY_MS));
                        if for_us {
                            ours.delay_ms = ms;
                        }
                        if for_any {
                            any.delay_ms = ms;
                        }
                    }
                }
                _ => {}
            }
        }
        if found {
            ours
        } else {
            any
        }
    }

    pub fn allowed(&self, u: &url::Url) -> bool {
        if u.path() == "/robots.txt" {
            return true;
        }
        if self.closed {
            return false;
        }
        let path = canonical(&match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        });
        let mut best: Option<(usize, bool)> = None;
        for (allow, pat) in &self.rules {
            if matches(pat.as_bytes(), path.as_bytes()) {
                let better = match best {
                    None => true,
                    Some((l, a)) => pat.len() > l || (pat.len() == l && *allow && !a),
                };
                if better {
                    best = Some((pat.len(), *allow));
                }
            }
        }
        best.is_none_or(|(_, a)| a)
    }
}

/// Percent-encode what is not ASCII and write every escape in capitals, so `/ö` and `/%c3%b6` compare equal.
fn canonical(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(b[i + 1].to_ascii_uppercase() as char);
            out.push(b[i + 2].to_ascii_uppercase() as char);
            i += 3;
        } else {
            if b[i].is_ascii() {
                out.push(b[i] as char);
            } else {
                out.push_str(&format!("%{:02X}", b[i]));
            }
            i += 1;
        }
    }
    out
}

/// `*` is any run of characters and a final `$` is the end. Linear in practice: one remembered `*`, no recursion, so a
/// hostile pattern cannot blow up.
fn matches(pat: &[u8], path: &[u8]) -> bool {
    let (pat, anchored) = match pat.split_last() {
        Some((b'$', rest)) => (rest, true),
        _ => (pat, false),
    };
    let (mut p, mut s) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    loop {
        if p == pat.len() {
            if !anchored || s == path.len() {
                return true;
            }
        } else if pat[p] == b'*' {
            star = Some((p, s));
            p += 1;
            continue;
        } else if s < path.len() && pat[p] == path[s] {
            p += 1;
            s += 1;
            continue;
        }
        match star {
            Some((sp, ss)) if ss < path.len() => {
                star = Some((sp, ss + 1));
                p = sp + 1;
                s = ss + 1;
            }
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ok(r: &Robots, p: &str) -> bool {
        r.allowed(&url::Url::parse(&format!("https://a.b{p}")).unwrap())
    }

    #[test]
    fn longest_rule_wins_and_allow_wins_a_tie() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /w/\nAllow: /w/load.php?\nDisallow: /p\nAllow: /p\n",
            "x",
        );
        assert!(!ok(&r, "/w/index.php"));
        assert!(ok(&r, "/w/load.php?a=1"));
        assert!(ok(&r, "/wiki/Owl"));
        assert!(ok(&r, "/p"));
    }

    #[test]
    fn our_group_replaces_the_general_one() {
        let t = "User-agent: *\nDisallow: /\n\nUser-agent: Other\nUser-agent: KnowledgePackReader/2\nDisallow: /private\nCrawl-delay: 2.5\n";
        let r = Robots::parse(t, "KnowledgePackReader");
        assert!(ok(&r, "/a") && !ok(&r, "/private/x"));
        assert_eq!(r.delay_ms, Some(2500));
        assert!(!ok(&Robots::parse(t, "somebody"), "/a"));
    }

    #[test]
    fn wildcards_ends_and_escapes() {
        let r = Robots::parse("User-agent: *\nDisallow: /*.pdf$\nDisallow: /a*b*c\nDisallow: /L%c3%b6sch\nDisallow: /ö\n", "x");
        assert!(!ok(&r, "/x/y.pdf") && ok(&r, "/x/y.pdf?d=1"));
        assert!(!ok(&r, "/a1b2c3") && ok(&r, "/a1c"));
        assert!(!ok(&r, "/L%C3%B6sch/2") && !ok(&r, "/%C3%B6"));
    }

    #[test]
    fn empty_rules_closed_hosts_and_hostile_patterns() {
        assert!(ok(&Robots::parse("User-agent: *\nDisallow:\n", "x"), "/a"));
        assert!(!ok(&Robots::deny_all(), "/a") && ok(&Robots::deny_all(), "/robots.txt"));
        let t = format!(
            "User-agent: *\nDisallow: /{}x$\nCrawl-delay: 99999\n",
            "*a".repeat(3000)
        );
        let r = Robots::parse(&t, "x");
        let t0 = std::time::Instant::now();
        assert!(ok(&r, &format!("/{}", "a".repeat(2000))));
        assert!(t0.elapsed().as_secs() < 2);
        assert_eq!(r.delay_ms, Some(10_000));
    }
}
