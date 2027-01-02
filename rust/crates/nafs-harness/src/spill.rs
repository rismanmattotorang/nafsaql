//! FR-H5: a long output kept whole beside the run, with a head, a tail and its name shown to the model.
//!
//! DeepSeek Harness writes a result over its inline limit to a file and shows a preview with the path; its models
//! read the file back with a tool. The code agent has no such tool, and its workspace is a map in memory, so both
//! halves are here: [`Scratch`] holds the outputs (never part of the result, never judged), and a `read` block
//! names one of them and a range of lines. The files are also put beside the workspace when the model runs its own
//! Python, so a script can open them by the same name.
//!
//! Off by default (`[harness.ext] spill`): it changes what the model is shown and what it may reply.
use crate::patch::Workspace;

/// A longer line counts as several, so that a range of lines can name any part of the output (one printed list may
/// be a single line of many kilobytes).
pub const LINE_CHARS: usize = 200;

/// The outputs of one run that were too long to show, by name.
#[derive(Debug, Clone, Default)]
pub struct Scratch {
    files: Workspace,
    bytes: usize,
    max_bytes: usize,
}

impl Scratch {
    pub fn new(max_bytes: usize) -> Self {
        Scratch {
            max_bytes,
            ..Default::default()
        }
    }

    pub fn files(&self) -> &Workspace {
        &self.files
    }

    /// Keep `text` whole. Returns its name, or None when it does not fit what is left of the run's allowance (the
    /// caller then shortens it as if spilling were off).
    pub fn keep(&mut self, step: u32, what: &str, text: &str, ws: &Workspace) -> Option<String> {
        let name = format!("{what}_{step}.txt");
        if self.bytes + text.len() > self.max_bytes
            || ws.contains_key(&name)
            || self.files.contains_key(&name)
        {
            return None;
        }
        self.bytes += text.len();
        self.files.insert(name.clone(), text.to_string());
        Some(name)
    }

    /// The workspace with the kept outputs beside it, for a run of the model's own Python. A file of the
    /// workspace wins over an output of the same name.
    pub fn beside(&self, ws: &Workspace) -> Workspace {
        let mut all = self.files.clone();
        all.extend(ws.iter().map(|(k, v)| (k.clone(), v.clone())));
        all
    }

    /// The kept outputs in one line, for the message a compaction writes ("" when there are none).
    pub fn listing(&self) -> String {
        if self.files.is_empty() {
            return String::new();
        }
        let names: Vec<String> = self
            .files
            .iter()
            .map(|(n, t)| format!("{n} ({} lines)", lines(t).len()))
            .collect();
        format!("Saved outputs: {}. {}\n\n", names.join(", "), HOW_TO_READ)
    }

    /// What a `read` shows: the asked lines, as many as fit `max_bytes`, and where to go on.
    pub fn read(&self, r: &ReadRange, max_bytes: usize) -> String {
        let Some(text) = self.files.get(&r.file) else {
            let have: Vec<&str> = self.files.keys().map(String::as_str).collect();
            return format!(
                "No saved output is called {}. There are: {}.",
                r.file,
                have.join(", ")
            );
        };
        let all = lines(text);
        let from = r.from.max(1);
        if from > all.len() {
            return format!("{} has {} lines.", r.file, all.len());
        }
        let to = r.to.clamp(from, all.len());
        let mut shown = String::new();
        let mut last = from - 1;
        for l in &all[from - 1..to] {
            // The first line always fits: a line is at most LINE_CHARS characters.
            if last >= from && shown.len() + l.len() + 1 > max_bytes {
                break;
            }
            shown.push_str(l);
            shown.push('\n');
            last += 1;
        }
        let rest = if last < to {
            format!(
                "(stopped at line {last}; ask for {}-{to} to go on)",
                last + 1
            )
        } else {
            String::new()
        };
        format!(
            "{}, lines {from}-{last} of {}:\n{shown}{rest}",
            r.file,
            all.len()
        )
    }
}

const HOW_TO_READ: &str = "To see part of one, reply with a ```read block that holds its name and a range of lines, as in: name.txt 40-80";

/// The lines of an output as they are numbered for the model.
fn lines(text: &str) -> Vec<&str> {
    let mut out = vec![];
    for line in text.lines() {
        let mut rest = line;
        while let Some((at, _)) = rest.char_indices().nth(LINE_CHARS) {
            out.push(&rest[..at]);
            rest = &rest[at..];
        }
        out.push(rest);
    }
    out
}

/// What the model is shown in place of a long output: its head, where the rest is, and its tail. The parts of the
/// output take at most `max_bytes`.
pub fn preview(text: &str, name: &str, max_bytes: usize) -> String {
    let all = lines(text);
    let half = max_bytes / 2;
    let fits = |it: &mut dyn Iterator<Item = &&str>| {
        let mut used = 0;
        it.take_while(|l| {
            used += l.len() + 1;
            used <= half
        })
        .count()
    };
    let head = fits(&mut all.iter());
    let tail = fits(&mut all[head..].iter().rev());
    let gap = (head + 1, all.len() - tail);
    format!(
        "{}\n[lines {}-{} of {} are not shown; the whole output is saved as {name}. To see part of it, reply with:\n```read\n{name} {}-{}\n```]\n{}",
        all[..head].join("\n"),
        gap.0,
        gap.1,
        all.len(),
        gap.0,
        gap.1.min(gap.0 + 39),
        all[all.len() - tail..].join("\n")
    )
}

/// The range a `read` block asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRange {
    pub file: String,
    pub from: usize,
    pub to: usize,
}

/// The body of a `read` block: a name, then `a-b`, `a b`, `a` or nothing (the start).
pub fn parse_read(body: &str) -> Option<ReadRange> {
    let line = body.lines().map(str::trim).find(|l| !l.is_empty())?;
    let (file, range) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let file = file.trim_end_matches([':', ',']);
    let n: Vec<usize> = range
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    let from = n.first().copied().unwrap_or(1);
    Some(ReadRange {
        file: file.to_string(),
        from,
        to: n.get(1).copied().unwrap_or(from.saturating_add(39)),
    })
}

/// `text` within `max_bytes` as [`preview`] shows it, when `scratch` could keep it whole; otherwise shortened in
/// the middle. Returns the name it was kept under.
pub fn shorten(
    scratch: Option<&mut Scratch>,
    step: u32,
    what: &str,
    text: &str,
    ws: &Workspace,
    max_bytes: usize,
) -> (String, Option<String>) {
    if text.len() > max_bytes
        && let Some(name) = scratch.and_then(|s| s.keep(step, what, text, ws))
    {
        return (preview(text, &name, max_bytes), Some(name));
    }
    (crate::truncate::truncate_middle(text, max_bytes), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    #[test]
    fn a_long_output_is_kept_whole_and_every_line_can_be_read_back() {
        let mut s = Scratch::new(100_000);
        let text = numbered(1000);
        let (shown, name) = shorten(Some(&mut s), 3, "out", &text, &Workspace::new(), 400);
        assert_eq!(name.as_deref(), Some("out_3.txt"));
        assert_eq!(s.files()["out_3.txt"], text);
        assert!(shown.starts_with("line 1\n") && shown.ends_with("line 1000"));
        assert!(shown.len() < 700, "{}", shown.len());
        // Reading on from where each answer stops gives the whole text back.
        let mut from = 1;
        let mut seen = vec![];
        while from <= 1000 {
            let r = s.read(
                &ReadRange {
                    file: "out_3.txt".into(),
                    from,
                    to: 1000,
                },
                300,
            );
            let got: Vec<&str> = r.lines().filter(|l| l.starts_with("line ")).collect();
            assert!(!got.is_empty());
            from += got.len();
            seen.extend(got.iter().map(|l| format!("{l}\n")));
        }
        assert_eq!(seen.concat(), text);
    }

    #[test]
    fn one_very_long_line_is_numbered_in_pieces() {
        let mut s = Scratch::new(100_000);
        let text = "é".repeat(5_000);
        let (shown, _) = shorten(Some(&mut s), 1, "out", &text, &Workspace::new(), 1000);
        assert!(shown.contains("of 25 are not shown"), "{shown}");
        let r = s.read(&parse_read("out_1.txt 25-25").unwrap(), 1000);
        assert!(r.starts_with("out_1.txt, lines 25-25 of 25:\n"));
    }

    #[test]
    fn short_text_no_scratch_and_no_room_shorten_as_before() {
        let text = numbered(100);
        let cut = crate::truncate::truncate_middle(&text, 100);
        let ws = Workspace::new();
        assert_eq!(
            shorten(None, 1, "out", &text, &ws, 100),
            (cut.clone(), None)
        );
        let mut small = Scratch::new(50);
        assert_eq!(
            shorten(Some(&mut small), 1, "out", &text, &ws, 100),
            (cut, None)
        );
        let mut s = Scratch::new(1000);
        assert_eq!(
            shorten(Some(&mut s), 1, "out", "ok", &ws, 100),
            ("ok".into(), None)
        );
        assert!(s.files().is_empty() && s.listing().is_empty());
    }

    #[test]
    fn a_file_of_the_workspace_is_never_shadowed() {
        let mut s = Scratch::new(1000);
        let ws: Workspace = [("out_1.txt".to_string(), "mine".to_string())].into();
        assert_eq!(s.keep(1, "out", "long", &ws), None);
        s.keep(2, "out", "kept", &ws).unwrap();
        let later: Workspace = [("out_2.txt".to_string(), "mine".to_string())].into();
        assert_eq!(s.beside(&later)["out_2.txt"], "mine");
        assert_eq!(s.beside(&ws).len(), 2);
    }

    #[test]
    fn ranges_are_read_as_small_models_write_them() {
        let r = |b: &str| parse_read(b).map(|r| (r.file, r.from, r.to));
        assert_eq!(r("out_1.txt 40-80"), Some(("out_1.txt".into(), 40, 80)));
        assert_eq!(
            r("\nout_1.txt: lines 40 to 80\n"),
            Some(("out_1.txt".into(), 40, 80))
        );
        assert_eq!(r("out_1.txt"), Some(("out_1.txt".into(), 1, 40)));
        assert_eq!(r("  \n"), None);
        let s = Scratch::new(10);
        assert!(
            s.read(&parse_read("x 1-2").unwrap(), 100)
                .contains("No saved output")
        );
    }
}
