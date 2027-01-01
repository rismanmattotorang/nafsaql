//! The digest: a deterministic reading of one person's history (spec FR-PH-20). No model.
//!
//! Only the person's own sentences are read (the question of a turn, the text of a note): what the assistant
//! answered is not evidence of what the person likes. Each sentence that states a like, a dislike or limit, a fact
//! about the person or a request to forget becomes a statement with its subject; a later statement that reverses an
//! earlier one marks it stale. After the digest of HyperHarness's released PersonaMemv3 generator, which separates
//! explicit from weak signals and reports what rose or faded between the first three quarters and the last.

use crate::text::{clip, content_words, words};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

/// One stored record of the person's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryItem {
    pub id: String,
    /// "turn" ("Q: ...\nA: ..."), "window" (several turns; not read here) or "note".
    pub kind: String,
    pub text: String,
    /// Days before now.
    pub age_days: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Like,
    Dislike,
    Fact,
    Forget,
}

/// Something the person said about themselves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Statement {
    pub class: Class,
    /// The person's sentence, newest wording, at most 160 characters.
    pub text: String,
    /// What it is about: at most four content words.
    pub subject: Vec<String>,
    /// The person's own words for it, as written ("eggs", "Padi", "dog Kopi", "live in Malang").
    #[serde(default)]
    pub phrase: String,
    /// For a single-valued fact ("my manager is ...", "I live in ..."), the thing that has the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Words it occurred with, rarest first, at most eight.
    pub context: Vec<String>,
    /// Age of its newest and its oldest occurrence, in days.
    pub age_days: f64,
    pub first_age_days: f64,
    pub count: u32,
    /// A later statement reversed it.
    pub stale: bool,
    /// The person asked for its subject to be forgotten.
    pub forgotten: bool,
    /// The sentence that reversed it, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversed_by: Option<String>,
    /// The records it was read from.
    pub items: Vec<String>,
}

impl Statement {
    /// Whether it holds now and may be used.
    pub fn current(&self) -> bool {
        !self.stale && !self.forgotten && self.class != Class::Forget
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Digest {
    /// Turns and notes read.
    pub items: usize,
    /// Days between the oldest and the newest record.
    pub span_days: f64,
    pub statements: Vec<Statement>,
    /// Words used at least twice in the last quarter and three times more often there than before, with the count.
    pub rising: Vec<(String, u32)>,
    /// Words used at least three times in the first three quarters and never in the last.
    pub fading: Vec<(String, u32)>,
    /// The person's last questions, newest last, each at most 160 characters.
    pub questions: Vec<String>,
    /// Every content word of the history (the person's words and the answers): what a program may be grounded in.
    #[serde(skip)]
    pub vocabulary: BTreeSet<String>,
}

/// Words that are never the subject of a statement nor a word that opens its rule.
const GENERIC: &[&str] = &[
    "actually",
    "advice",
    "ago",
    "always",
    "answer",
    "anymore",
    "anything",
    "back",
    "basically",
    "best",
    "better",
    "big",
    "bit",
    "cool",
    "currently",
    "day",
    "easy",
    "especially",
    "everything",
    "example",
    "find",
    "first",
    "give",
    "good",
    "great",
    "help",
    "idea",
    "kind",
    "know",
    "large",
    "last",
    "lately",
    "like",
    "little",
    "long",
    "look",
    "love",
    "made",
    "make",
    "mostly",
    "need",
    "never",
    "new",
    "next",
    "nice",
    "nothing",
    "nowadays",
    "old",
    "particularly",
    "pretty",
    "probably",
    "question",
    "quick",
    "recently",
    "recommend",
    "short",
    "show",
    "simple",
    "small",
    "something",
    "sort",
    "stuff",
    "suggest",
    "tell",
    "think",
    "time",
    "tip",
    "today",
    "tonight",
    "try",
    "use",
    "usually",
    "want",
    "way",
    "week",
    "write",
    "year",
    "explain",
    "thank",
    "thanks",
    "hello",
    "sure",
    "okay",
    "maybe",
    "people",
    "person",
    "fan",
];

/// "my X is ..." where X names no thing about the person.
const NOT_A_THING: &[&str] = &[
    "question",
    "problem",
    "issue",
    "point",
    "guess",
    "goal",
    "plan",
    "understanding",
    "code",
    "idea",
    "concern",
    "worry",
    "bad",
    "mistake",
    "fault",
    "error",
    "bug",
    "script",
    "function",
    "output",
    "result",
    "answer",
    "attempt",
    "approach",
    "solution",
    "draft",
    "essay",
    "thinking",
    "assumption",
    "hope",
    "aim",
    "task",
    "request",
    "preference",
    "opinion",
    "take",
    "view",
    "thought",
    "first",
    "second",
    "next",
    "last",
    "only",
    "main",
    "other",
];

/// Where the object of a statement ends inside its sentence.
const BOUNDARIES: &[&str] = &[
    ", can ",
    ", could ",
    ", would ",
    ", will ",
    ", so ",
    ", what",
    ", how",
    ", which",
    ", where",
    ", who",
    ", any ",
    ", please",
    ", is ",
    ", are ",
    ", do ",
    ", does ",
    ", and i ",
    ", though",
    ", however",
    ", right",
    ", then",
    " because ",
    " since ",
    " so that ",
    " so ",
    " when ",
    " if ",
    " which ",
    " that ",
    " - ",
    " \u{2014} ",
    " and i ",
    " though ",
    " although ",
    " unless ",
    " while ",
    " as long as ",
    ":",
    "(",
];

/// Time expressions that end an object without being part of it.
const TIME_TAILS: &[&str] = &[
    "now",
    "these days",
    "nowadays",
    "lately",
    "recently",
    "anymore",
    "any more",
    "again",
    "for now",
    "at the moment",
    "right now",
    "today",
    "yesterday",
    "last week",
    "last month",
    "last year",
    "this week",
    "this month",
    "this year",
    "a while ago",
    "years ago",
    "for years",
    "since then",
];

/// An object that begins like this is about the conversation, not about the person.
const NOT_AN_OBJECT: &[&str] = &[
    "how ",
    "that ",
    "it ",
    "it.",
    "it,",
    "this ",
    "this.",
    "what ",
    "your ",
    "the way ",
    "when ",
    "if ",
    "you ",
    "to know",
    "to ask",
    "to see",
    "to understand",
    "to be sure",
    "to make sure",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Forget,
    Switch,
    Past,
    Dislike,
    Like,
    FactKeyed,
    FactPlace,
    Fact,
}

fn patterns() -> &'static [(Kind, Regex)] {
    static P: OnceLock<Vec<(Kind, Regex)>> = OnceLock::new();
    P.get_or_init(|| {
        let r = |k, p: &str| (k, Regex::new(p).expect("valid pattern"));
        vec![
            // Requests to forget must speak about the person's own things: "forget about the meeting" in passing is
            // not a request to the memory.
            r(Kind::Forget, r"\bforget (?:that (?P<x>(?:i|my|we|our) .+)$|about (?P<y>(?:my|our|me) .+)$|what i (?:said|told you) about (?P<z>.+)$|everything about (?P<w>.+)$)"),
            r(Kind::Forget, r"\b(?:don't|do not|stop|never) (?:mention(?:ing)?|bring(?:ing)? up|remind(?:ing)? me (?:of|about)) (?P<x>.+?)(?: again| anymore| any more)?$"),
            r(Kind::Switch, r"\bi(?: have|'ve)? (?:switched|changed|moved) (?:from (?P<old>.+?) )?(?:over )?to (?P<x>.+)$"),
            r(Kind::Past, r"\bi used to (?:like|love|enjoy|eat|drink|use|play|watch|be into|be a fan of) (?P<x>.+)$"),
            r(Kind::Dislike, r"\bi (?:no longer|don't|do not|never) (?:really )?(?:like|love|enjoy|eat|drink|use|play|watch|want|do|touch|buy) (?P<x>.+?)(?: anymore| any more| these days)?$"),
            r(Kind::Dislike, r"\bi (?:really |absolutely |just |also |still )?(?:hate|dislike|avoid|detest|can't stand|cannot stand|can't eat|cannot eat|can't drink|cannot drink|can't have|cannot have|can't tolerate|can't do) (?P<x>.+)$"),
            r(Kind::Dislike, r"\bi(?:'m| am) (?:really |very |so |quite |severely |mildly )?(?:allergic to|intolerant to|not a fan of|not into|not keen on|done with|scared of|afraid of|terrified of|sick of|tired of) (?P<x>.+)$"),
            r(Kind::Dislike, r"\bi(?: have|'ve)? (?:stopped|quit|given up|gave up|cut out) (?P<x>.+)$"),
            r(Kind::Dislike, r"\bnot (?:a|an|much of a|really a) (?P<x>[a-z' -]{2,30}?) (?:person|fan|guy|girl|eater|drinker)\b"),
            r(Kind::Like, r"\bmy favou?rite (?P<thing>[a-z' -]{2,30}?) (?:is|are|was|has to be|would be) (?P<x>.+)$"),
            r(Kind::Like, r"\bi (?:really |absolutely |just |also |still |do |always |totally )?(?:love|like|enjoy|adore|prefer) (?P<x>.+)$"),
            r(Kind::Like, r"\bi(?:'m| am) (?:really |very |so |quite |totally )?(?:into|fond of|keen on|obsessed with|crazy about|passionate about|a (?:big |huge |massive |lifelong )?fan of) (?P<x>.+)$"),
            r(Kind::Like, r"\b(?:big|huge|massive) fan of (?P<x>.+)$"),
            r(Kind::FactPlace, r"\bi (?P<thing>live|work|study|grew up|was born) (?P<prep>in|at|for|as|with|on) (?P<x>.+)$"),
            r(Kind::FactKeyed, r"\bmy (?P<thing>[a-z][a-z' -]{1,30}?)(?:'s name)? (?:is|are|was) (?:called |named )?(?P<x>.+)$"),
            r(Kind::Fact, r"\bi(?:'m| am) (?P<x>vegetarian|vegan|pescatarian|lactose[- ]intolerant|gluten[- ]free|diabetic|celiac|coeliac|left[- ]handed|colou?r[- ]?blind|pregnant|retired|dyslexic)\b"),
            r(Kind::Fact, r"\bi(?:'m| am) (?:a|an) (?P<x>.+)$"),
            r(Kind::Fact, r"\bi (?:have|own|got|adopted|keep) (?:a|an|two|three|four|five|\d+|my own) (?P<x>.+)$"),
            r(Kind::Fact, r"\bi (?:drive|ride|speak|play|collect|teach|train for|am training for|'m training for|am learning|'m learning) (?P<x>.+)$"),
        ]
    })
}

/// The person's own words in a record: the question of each turn, or a note whole. A window repeats its turns.
pub fn person_text(item: &HistoryItem) -> String {
    match item.kind.as_str() {
        "note" => item.text.clone(),
        "turn" => {
            let mut out = String::new();
            let mut in_q = false;
            for line in item.text.lines() {
                if let Some(q) = line.strip_prefix("Q: ") {
                    in_q = true;
                    out.push_str(q);
                    out.push('\n');
                } else if line.starts_with("A: ") {
                    in_q = false;
                } else if in_q {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Sentences, each with its closing question mark kept.
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();
        let mut cur = String::new();
        for (i, &c) in chars.iter().enumerate() {
            let end = matches!(c, '.' | '!' | '?' | ';')
                && chars.get(i + 1).is_none_or(|n| n.is_whitespace());
            if end {
                if c == '?' {
                    cur.push(c);
                }
                out.push(std::mem::take(&mut cur));
            } else {
                cur.push(c);
            }
        }
        out.push(cur);
    }
    // A sentence that joins two statements is two: "I'm a nurse and I work in Surabaya", "I love tea but ...".
    static JOIN: OnceLock<Regex> = OnceLock::new();
    let join = JOIN.get_or_init(|| {
        Regex::new(r"(?i),? (?:but|and) (i |i'm |i've |i am |my )|,? but ").expect("valid pattern")
    });
    out.into_iter()
        .flat_map(|s| {
            join.replace_all(&s, "\u{1}$1")
                .split('\u{1}')
                .map(|x| x.trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

/// The object of a statement: cut at the end of its clause, without a leading article. `None` when it is about the
/// conversation, or empty. The flag says a clause boundary was found (a statement before a question).
fn object(raw: &str) -> Option<(String, bool)> {
    let mut o = raw.trim().to_string();
    let mut cut = false;
    if let Some(at) = BOUNDARIES.iter().filter_map(|b| o.find(b)).min() {
        o.truncate(at);
        cut = true;
    }
    // A comma ends the object too ("hiking, it clears my head"), though it does not make a question a statement.
    if let Some(at) = o.find(", ") {
        o.truncate(at);
    }
    // When it was said is not what it is about: "black tea last month" is black tea, "Bandung now" is Bandung.
    loop {
        let t = o.trim_end_matches(['?', '.', ',', '!']).trim_end();
        let cut = TIME_TAILS
            .iter()
            .find(|tail| t.len() > tail.len() + 1 && t.ends_with(&format!(" {tail}")));
        match cut {
            Some(tail) => o = t[..t.len() - tail.len() - 1].to_string(),
            None => break,
        }
    }
    let mut o = o
        .trim()
        .trim_end_matches(['?', '.', ',', '!'])
        .trim()
        .to_string();
    for lead in [
        "a ", "an ", "the ", "my ", "to ", "some ", "any ", "really ", "very ", "being ",
    ] {
        if let Some(rest) = o.strip_prefix(lead) {
            o = rest.to_string();
        }
    }
    if o.is_empty() || NOT_AN_OBJECT.iter().any(|n| format!("{o} ").starts_with(n)) {
        return None;
    }
    Some((
        o.split_whitespace().take(10).collect::<Vec<_>>().join(" "),
        cut,
    ))
}

fn subject_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in content_words(text) {
        if !GENERIC.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
        if out.len() == 4 {
            break;
        }
    }
    out
}

/// Share of the smaller subject that the two have in common.
pub fn overlap(a: &[String], b: &[String]) -> f64 {
    let common = a.iter().filter(|w| b.contains(w)).count();
    let least = a.len().min(b.len());
    if least == 0 {
        0.0
    } else {
        common as f64 / least as f64
    }
}

fn jaccard(a: &[String], b: &[String]) -> f64 {
    let common = a.iter().filter(|w| b.contains(w)).count();
    let union = a.len() + b.len() - common;
    if union == 0 {
        0.0
    } else {
        common as f64 / union as f64
    }
}

struct Found {
    kind: Kind,
    subject: Vec<String>,
    phrase: String,
    old: Vec<String>,
    key: Option<String>,
    extra_context: Vec<String>,
}

/// What a sentence states, if anything.
fn classify(sentence: &str) -> Option<Found> {
    if sentence.chars().count() > 300 {
        return None;
    }
    let original = sentence.replace('\u{2019}', "'");
    let lower = original.to_lowercase();
    let question = lower.ends_with('?');
    for (kind, re) in patterns() {
        let Some(c) = re.captures(&lower) else {
            continue;
        };
        let group = ["x", "y", "z", "w"].iter().find_map(|g| c.name(g));
        let raw = group.map(|m| m.as_str()).unwrap_or("");
        let Some((obj, _)) = object(raw) else {
            continue;
        };
        // The object in the person's own letters, when lower-casing kept every offset.
        let cased = match group {
            Some(m) if original.len() == lower.len() => {
                let orig = &original[m.range()];
                orig.to_lowercase()
                    .find(&obj)
                    .map(|at| orig[at..at + obj.len()].to_string())
                    .unwrap_or_else(|| obj.clone())
            }
            _ => obj.clone(),
        };
        // Whether the statement's clause ends before the sentence does ("I'm vegetarian, what can I cook?").
        let tail = &lower[c.get(0).map(|m| m.start()).unwrap_or(0)..];
        let cut = BOUNDARIES.iter().any(|b| tail.contains(b));
        // A question states nothing unless the statement stands before it ("I'm vegetarian, what can I cook?").
        if question && !cut {
            return None;
        }
        let thing = c.name("thing").map(|m| m.as_str().trim().to_string());
        if *kind == Kind::FactKeyed
            && thing
                .as_deref()
                .is_some_and(|t| t.split_whitespace().any(|w| NOT_A_THING.contains(&w)))
        {
            continue;
        }
        let mut subject = subject_of(&obj);
        let thing_words = thing.as_deref().map(subject_of).unwrap_or_default();
        if *kind == Kind::FactKeyed {
            // "my dog is called Bima": both the thing and its value are what the statement is about.
            let mut s = thing_words.clone();
            for w in subject {
                if !s.contains(&w) && s.len() < 4 {
                    s.push(w);
                }
            }
            subject = s;
        }
        if subject.is_empty() {
            continue;
        }
        let old = c
            .name("old")
            .and_then(|m| object(m.as_str()))
            .map(|(o, _)| subject_of(&o))
            .unwrap_or_default();
        let key = match kind {
            Kind::FactKeyed | Kind::FactPlace => thing.as_ref().map(|t| t.replace(' ', "_")),
            _ => None,
        };
        let thing_text = thing.clone().unwrap_or_default();
        let phrase = match kind {
            Kind::FactKeyed => format!("{thing_text} {cased}"),
            Kind::FactPlace => format!(
                "{thing_text} {} {cased}",
                c.name("prep").map(|m| m.as_str()).unwrap_or("in")
            ),
            _ => cased,
        };
        return Some(Found {
            kind: *kind,
            subject,
            phrase: clip(phrase.trim(), 80),
            old,
            key,
            extra_context: if *kind == Kind::Like {
                thing_words
            } else {
                vec![]
            },
        });
    }
    None
}

/// The digest of a history. Records are read oldest first, whatever order they come in.
pub fn digest(history: &[HistoryItem]) -> Digest {
    let mut items: Vec<&HistoryItem> = history
        .iter()
        .filter(|i| i.kind == "turn" || i.kind == "note")
        .collect();
    items.sort_by(|a, b| b.age_days.total_cmp(&a.age_days));
    let mut vocabulary = BTreeSet::new();
    for i in history {
        vocabulary.extend(content_words(&i.text));
    }
    let texts: Vec<String> = items.iter().map(|i| person_text(i)).collect();
    let per_item: Vec<Vec<String>> = texts.iter().map(|t| content_words(t)).collect();
    // In how many records each word occurs.
    let mut df: HashMap<&str, usize> = HashMap::new();
    for ws in &per_item {
        for w in ws.iter().collect::<HashSet<_>>() {
            *df.entry(w.as_str()).or_default() += 1;
        }
    }
    let common = (items.len() / 10).max(2);

    let mut statements: Vec<Statement> = Vec::new();
    for (n, item) in items.iter().enumerate() {
        for s in sentences(&texts[n]) {
            let Some(f) = classify(&s) else {
                continue;
            };
            let mut context: Vec<String> = f.extra_context.clone();
            for w in &per_item[n] {
                let rare = df.get(w.as_str()).copied().unwrap_or(0) <= common;
                if rare
                    && !f.subject.contains(w)
                    && !context.contains(w)
                    && !GENERIC.contains(&w.as_str())
                    && context.len() < 8
                {
                    context.push(w.clone());
                }
            }
            let class = match f.kind {
                Kind::Forget => Class::Forget,
                Kind::Dislike => Class::Dislike,
                Kind::Like | Kind::Switch | Kind::Past => Class::Like,
                Kind::Fact | Kind::FactKeyed | Kind::FactPlace => Class::Fact,
            };
            // What this sentence reverses.
            match f.kind {
                Kind::Forget => {
                    for st in statements.iter_mut().filter(|st| st.class != Class::Forget) {
                        if overlap(&st.subject, &f.subject) >= 0.5 {
                            st.forgotten = true;
                        }
                    }
                }
                Kind::Switch => {
                    for st in statements
                        .iter_mut()
                        .filter(|st| matches!(st.class, Class::Like | Class::Fact))
                    {
                        if !f.old.is_empty() && overlap(&st.subject, &f.old) >= 0.5 {
                            st.stale = true;
                            st.reversed_by = Some(clip(&s, 160));
                        }
                    }
                }
                Kind::Past => {
                    let mut any = false;
                    for st in statements.iter_mut().filter(|st| st.class == Class::Like) {
                        if overlap(&st.subject, &f.subject) >= 0.5 {
                            st.stale = true;
                            st.reversed_by = Some(clip(&s, 160));
                            any = true;
                        }
                    }
                    if any {
                        continue;
                    }
                }
                Kind::Like | Kind::Dislike => {
                    let opposite = if class == Class::Like {
                        Class::Dislike
                    } else {
                        Class::Like
                    };
                    for st in statements.iter_mut().filter(|st| st.class == opposite) {
                        if overlap(&st.subject, &f.subject) >= 0.5 {
                            st.stale = true;
                            st.reversed_by = Some(clip(&s, 160));
                        }
                    }
                }
                Kind::FactKeyed | Kind::FactPlace => {
                    for st in statements.iter_mut().filter(|st| st.class == Class::Fact) {
                        if st.key.is_some()
                            && st.key == f.key
                            && jaccard(&st.subject, &f.subject) < 0.6
                        {
                            st.stale = true;
                            st.reversed_by = Some(clip(&s, 160));
                        }
                    }
                }
                Kind::Fact => {}
            }
            let stale_now = f.kind == Kind::Past;
            let same = statements.iter_mut().find(|st| {
                st.class == class && st.key == f.key && jaccard(&st.subject, &f.subject) >= 0.6
            });
            match same {
                Some(st) => {
                    st.count += 1;
                    st.age_days = item.age_days;
                    st.text = clip(&s, 160);
                    st.phrase = f.phrase.clone();
                    st.stale = stale_now;
                    st.forgotten = false;
                    st.reversed_by = None;
                    if !st.items.contains(&item.id) {
                        st.items.push(item.id.clone());
                    }
                    for w in context {
                        if !st.context.contains(&w) && st.context.len() < 8 {
                            st.context.push(w);
                        }
                    }
                }
                None => statements.push(Statement {
                    class,
                    text: clip(&s, 160),
                    subject: f.subject,
                    phrase: f.phrase,
                    key: f.key,
                    context,
                    age_days: item.age_days,
                    first_age_days: item.age_days,
                    count: 1,
                    stale: stale_now,
                    forgotten: false,
                    reversed_by: None,
                    items: vec![item.id.clone()],
                }),
            }
        }
    }

    // Rising and fading words: the first three quarters against the last.
    let split = items.len() * 3 / 4;
    let (mut early, mut late): (BTreeMap<&str, u32>, BTreeMap<&str, u32>) = Default::default();
    for (n, ws) in per_item.iter().enumerate() {
        for w in ws.iter().collect::<BTreeSet<_>>() {
            if GENERIC.contains(&w.as_str()) {
                continue;
            }
            *if n >= split { &mut late } else { &mut early }
                .entry(w.as_str())
                .or_default() += 1;
        }
    }
    let top = |mut v: Vec<(String, u32)>, n: usize| {
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    };
    let rising = top(
        late.iter()
            .filter(|(w, &c)| c >= 2 && c * 3 > early.get(*w).copied().unwrap_or(0))
            .map(|(w, c)| (w.to_string(), *c))
            .collect(),
        12,
    );
    let fading = top(
        early
            .iter()
            .filter(|(w, &c)| c >= 3 && !late.contains_key(*w))
            .map(|(w, c)| (w.to_string(), *c))
            .collect(),
        12,
    );
    let questions: Vec<String> = texts
        .iter()
        .map(|t| clip(t.trim(), 160))
        .filter(|t| !t.is_empty())
        .collect();
    let skip = questions.len().saturating_sub(24);
    Digest {
        items: items.len(),
        span_days: match (items.first(), items.last()) {
            (Some(a), Some(b)) => (a.age_days - b.age_days).max(0.0),
            _ => 0.0,
        },
        statements,
        rising,
        fading,
        questions: questions.into_iter().skip(skip).collect(),
        vocabulary,
    }
}

impl Digest {
    /// Statements that hold now, most stated and newest first.
    pub fn current(&self, class: Class) -> Vec<&Statement> {
        let mut v: Vec<&Statement> = self
            .statements
            .iter()
            .filter(|s| s.class == class && s.current())
            .collect();
        v.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then(a.age_days.total_cmp(&b.age_days))
        });
        v
    }

    /// The digest as text for the construction model, at most `max_chars`.
    pub fn render(&self, max_chars: usize) -> String {
        let mut out = format!(
            "### Overview\n{} records over {:.0} days.\n",
            self.items, self.span_days
        );
        let mut section = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                out.push_str(&format!("\n### {title}\n{}\n", lines.join("\n")));
            }
        };
        let line = |s: &Statement| {
            format!(
                "- \"{}\" (said {}x, last {:.0} days ago; about: {})",
                s.text,
                s.count,
                s.age_days,
                s.subject.join(" ")
            )
        };
        section(
            "Asked to be forgotten (respect these; never bring them up)",
            self.statements
                .iter()
                .filter(|s| s.class == Class::Forget)
                .map(line)
                .collect(),
        );
        section(
            "Stated likes",
            self.current(Class::Like)
                .into_iter()
                .take(16)
                .map(line)
                .collect(),
        );
        section(
            "Stated dislikes and limits",
            self.current(Class::Dislike)
                .into_iter()
                .take(16)
                .map(line)
                .collect(),
        );
        section(
            "Facts the person stated about themselves",
            self.current(Class::Fact)
                .into_iter()
                .take(16)
                .map(line)
                .collect(),
        );
        section(
            "No longer true (a later statement reversed these)",
            self.statements
                .iter()
                .filter(|s| s.stale && !s.forgotten)
                .take(8)
                .map(line)
                .collect(),
        );
        let counted = |v: &[(String, u32)]| {
            if v.is_empty() {
                vec![]
            } else {
                vec![v
                    .iter()
                    .map(|(w, c)| format!("{w} {c}"))
                    .collect::<Vec<_>>()
                    .join(", ")]
            }
        };
        section(
            "Words rising in the latest quarter of the history",
            counted(&self.rising),
        );
        section(
            "Words fading (used earlier, absent in the latest quarter)",
            counted(&self.fading),
        );
        section(
            "The person's latest messages (oldest first)",
            self.questions
                .iter()
                .rev()
                .take(12)
                .rev()
                .map(|q| format!("- {}", q.replace('\n', " ")))
                .collect(),
        );
        clip(&out, max_chars)
    }

    /// Counts for the build record and the API.
    pub fn summary(&self) -> Value {
        let n = |c: Class| self.current(c).len();
        json!({
            "records": self.items,
            "span_days": (self.span_days * 10.0).round() / 10.0,
            "likes": n(Class::Like),
            "dislikes": n(Class::Dislike),
            "facts": n(Class::Fact),
            "forget_requests": self.statements.iter().filter(|s| s.class == Class::Forget).count(),
            "reversed": self.statements.iter().filter(|s| s.stale).count(),
            "rising": self.rising.iter().map(|x| &x.0).collect::<Vec<_>>(),
            "fading": self.fading.iter().map(|x| &x.0).collect::<Vec<_>>(),
        })
    }
}

/// The words of a text, for callers that test grounding.
pub fn grounded_share(text: &str, vocabulary: &BTreeSet<String>) -> f64 {
    let ws: Vec<String> = words(text)
        .into_iter()
        .filter(|w| w.chars().count() > 2 && !crate::text::is_stop(w))
        .collect();
    if ws.is_empty() {
        return 1.0;
    }
    ws.iter().filter(|w| vocabulary.contains(*w)).count() as f64 / ws.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(id: &str, age: f64, q: &str) -> HistoryItem {
        HistoryItem {
            id: id.into(),
            kind: "turn".into(),
            text: format!("Q: {q}\nA: Sure, here is an answer about chocolate and football."),
            age_days: age,
        }
    }

    fn one(q: &str) -> Vec<Statement> {
        digest(&[turn("a", 1.0, q)]).statements
    }

    #[test]
    fn only_the_persons_own_words_are_read() {
        let d = digest(&[turn("a", 1.0, "How do I sort a list in Python?")]);
        assert!(d.statements.is_empty());
        // The answer's words are in the vocabulary (grounding) but state nothing.
        assert!(d.vocabulary.contains("chocolate"));
        assert_eq!(
            person_text(&turn("a", 1.0, "line one\nline two")),
            "line one\nline two\n"
        );
        let w = HistoryItem {
            id: "w".into(),
            kind: "window".into(),
            text: "Q: I love jazz\nA: ok".into(),
            age_days: 1.0,
        };
        assert!(digest(&[w]).statements.is_empty());
    }

    #[test]
    fn likes_dislikes_and_facts_are_told_apart() {
        let s = one("I really love Thai food, can you suggest a recipe?");
        assert_eq!(
            (s[0].class, s[0].subject.clone()),
            (Class::Like, vec!["thai".to_string(), "food".into()])
        );
        assert!(s[0].context.contains(&"recipe".to_string()));
        let s = one("I'm allergic to peanuts.");
        assert_eq!(
            (s[0].class, s[0].subject.clone()),
            (Class::Dislike, vec!["peanut".to_string()])
        );
        let s = one("I don't eat pork anymore. Any ideas?");
        assert_eq!(
            (s[0].class, s[0].subject.clone()),
            (Class::Dislike, vec!["pork".to_string()])
        );
        let s = one("I'm a nurse and I work in Surabaya.");
        assert_eq!(s[0].class, Class::Fact);
        assert_eq!(s[0].subject, vec!["nurse"]);
        let s = one("My dog is called Bima.");
        assert_eq!(
            (s[0].class, s[0].key.as_deref()),
            (Class::Fact, Some("dog"))
        );
        assert_eq!(s[0].subject, vec!["dog", "bima"]);
        let s = one("I live in Bandung.");
        assert_eq!(
            (s[0].key.as_deref(), s[0].subject.clone()),
            (Some("live"), vec!["bandung".to_string()])
        );
        let s = one("My favourite band is Sheila on 7.");
        assert_eq!(s[0].class, Class::Like);
        assert!(s[0].context.contains(&"band".to_string()));
        let s = one("Honestly I'm not a coffee person.");
        assert_eq!(
            (s[0].class, s[0].subject.clone()),
            (Class::Dislike, vec!["coffee".to_string()])
        );
    }

    #[test]
    fn talk_about_the_conversation_states_nothing() {
        for q in [
            "I like how you explained that.",
            "I love it!",
            "My question is about recursion.",
            "My code is throwing an error.",
            "Do you think I like jazz?",
            "I want a script that parses CSV.",
            "Forget about the meeting, let's talk about lunch.",
            "I don't know how to start.",
        ] {
            assert!(one(q).is_empty(), "{q}: {:?}", one(q));
        }
    }

    #[test]
    fn when_it_was_said_is_not_part_of_the_phrase() {
        let s = one("I quit black tea last month.");
        assert_eq!(
            (s[0].phrase.as_str(), s[0].subject.clone()),
            ("black tea", vec!["black".to_string(), "tea".into()])
        );
        let s = one("I live in Denpasar these days.");
        assert_eq!(s[0].phrase, "live in Denpasar");
        let s = one("I live in Bandung now.");
        assert_eq!(s[0].phrase, "live in Bandung");
        let s = one("I don't eat pork anymore.");
        assert_eq!(s[0].phrase, "pork");
        // A word that only looks like a tail stays.
        let s = one("I love the band Now United.");
        assert!(s[0].phrase.ends_with("Now United"), "{}", s[0].phrase);
    }

    #[test]
    fn a_statement_before_a_question_counts() {
        let s = one("I'm vegetarian, what can I cook tonight?");
        assert_eq!((s.len(), s[0].class), (1, Class::Fact));
        assert_eq!(s[0].subject, vec!["vegetarian"]);
    }

    #[test]
    fn a_later_statement_reverses_an_earlier_one() {
        let d = digest(&[
            turn("old", 40.0, "I love coffee in the morning."),
            turn("new", 2.0, "I've stopped drinking coffee."),
        ]);
        let like = d
            .statements
            .iter()
            .find(|s| s.class == Class::Like)
            .unwrap();
        assert!(like.stale && !like.current());
        // "stopped drinking coffee" is about coffee.
        let dis = d
            .statements
            .iter()
            .find(|s| s.class == Class::Dislike)
            .unwrap();
        assert!(dis.current() && dis.subject.contains(&"coffee".to_string()));
        // Order of the input does not matter: age does.
        let rev = digest(&[
            turn("new", 2.0, "I've stopped drinking coffee."),
            turn("old", 40.0, "I love coffee in the morning."),
        ]);
        assert_eq!(rev.statements, d.statements);
    }

    #[test]
    fn a_single_valued_fact_is_replaced_by_its_newer_value() {
        let d = digest(&[
            turn("a", 50.0, "I live in Jakarta."),
            turn("b", 5.0, "I live in Bandung."),
            turn("c", 4.0, "I have a cat."),
            turn("d", 3.0, "I have a dog."),
        ]);
        let stale: Vec<&str> = d
            .statements
            .iter()
            .filter(|s| s.stale)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(stale, vec!["I live in Jakarta"]);
        assert_eq!(d.current(Class::Fact).len(), 3);
    }

    #[test]
    fn switched_and_used_to_mark_what_no_longer_holds() {
        let d = digest(&[
            turn("a", 50.0, "I love my Android phone."),
            turn("b", 5.0, "I switched from Android to an iPhone."),
        ]);
        assert!(d.statements[0].stale);
        assert!(d
            .statements
            .iter()
            .any(|s| s.current() && s.subject == vec!["iphone"]));
        let d = digest(&[
            turn("a", 50.0, "I love running."),
            turn("b", 5.0, "I used to love running."),
        ]);
        assert_eq!(d.statements.len(), 1);
        assert!(d.statements[0].stale);
        // Stated again later, it holds again.
        let d = digest(&[
            turn("a", 50.0, "I love running."),
            turn("b", 20.0, "I hate running."),
            turn("c", 5.0, "I love running."),
        ]);
        let like = d
            .statements
            .iter()
            .find(|s| s.class == Class::Like)
            .unwrap();
        assert!(like.current() && like.count == 2);
        assert!(
            d.statements
                .iter()
                .find(|s| s.class == Class::Dislike)
                .unwrap()
                .stale
        );
    }

    #[test]
    fn a_request_to_forget_marks_what_it_names() {
        let d = digest(&[
            turn("a", 30.0, "My ex is called Dana."),
            turn("b", 20.0, "I love hiking."),
            turn("c", 2.0, "Please forget what I said about Dana."),
        ]);
        let ex = d
            .statements
            .iter()
            .find(|s| s.subject.contains(&"dana".to_string()) && s.class == Class::Fact)
            .unwrap();
        assert!(ex.forgotten && !ex.current());
        assert!(d.statements.iter().any(|s| s.class == Class::Forget));
        assert!(d
            .statements
            .iter()
            .find(|s| s.subject == vec!["hiking"])
            .unwrap()
            .current());
        assert_eq!(d.summary()["forget_requests"], 1);
    }

    #[test]
    fn repeated_statements_are_counted_once_with_their_newest_age() {
        let d = digest(&[
            turn("a", 30.0, "I love hiking."),
            turn("b", 3.0, "I really love hiking, any trails near me?"),
        ]);
        assert_eq!(d.statements.len(), 1);
        let s = &d.statements[0];
        assert_eq!((s.count, s.age_days, s.first_age_days), (2, 3.0, 30.0));
        assert_eq!(s.items, vec!["a", "b"]);
    }

    #[test]
    fn rising_and_fading_compare_the_last_quarter_with_the_rest() {
        let mut h = Vec::new();
        for i in 0..9 {
            h.push(turn(
                &format!("e{i}"),
                100.0 - i as f64,
                "Tell me about tennis rackets",
            ));
        }
        for i in 0..3 {
            h.push(turn(
                &format!("l{i}"),
                3.0 - i as f64,
                "Tell me about sourdough baking",
            ));
        }
        let d = digest(&h);
        assert!(d.rising.iter().any(|(w, c)| w == "sourdough" && *c == 3));
        assert!(d.fading.iter().any(|(w, _)| w == "tennis"));
        assert!(!d.rising.iter().any(|(w, _)| w == "tennis"));
    }

    #[test]
    fn the_rendered_digest_is_bounded_and_names_each_section() {
        let d = digest(&[
            turn("a", 30.0, "I love hiking."),
            turn("b", 20.0, "I'm allergic to peanuts."),
            turn("c", 10.0, "I live in Bandung."),
        ]);
        let text = d.render(4000);
        for part in [
            "### Overview",
            "### Stated likes",
            "### Stated dislikes and limits",
            "### Facts",
            "I love hiking",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        assert_eq!(d.render(50).chars().count(), 50);
        assert!(grounded_share("hiking in Bandung", &d.vocabulary) > 0.99);
        assert!(grounded_share("skiing in Norway", &d.vocabulary) < 0.01);
    }
}
