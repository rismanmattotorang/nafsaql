//! FR-478: what to tell the model when the old lines of a patch are not in the file.
//!
//! Codex says only "Failed to find expected lines in …" and the model must guess what it miscopied, which at
//! 10 tokens/s costs a whole step. OpenCode's edit tool answers a miss with a hint
//! (`packages/core/src/tool/plugin/edit.ts`, `missHint`, revision 3ddd198, MIT; the two rules are reused, the
//! code is rewritten for patch chunks): when the new text is already in the file the edit was probably applied
//! before, and otherwise the old lines vote for where they were meant to go, and if at least half of the
//! distinctive ones agree the file's real lines at that place are shown with their numbers.
//!
//! The hint changes only the text of a step that had already failed. It never applies anything: a looser match
//! (ignoring indentation) is deliberately not attempted on Python, where indentation is meaning.
use crate::patch::{Hunk, UpdateFileChunk, Workspace, normalise_path, parse_patch};
use std::collections::HashMap;

/// Lines shown, and the longest line shown (OpenCode: `hintLines = 12`, `hintLineLength = 200`).
pub const HINT_LINES: usize = 12;
pub const HINT_LINE_CHARS: usize = 200;
/// The new text must be at least this long before "already in the file" means anything (OpenCode: 20).
const ALREADY_MIN_CHARS: usize = 20;
/// A line with fewer characters than this (after collapsing spaces) is too common to vote: `else:`, `}`.
const DISTINCTIVE_MIN_CHARS: usize = 6;

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A hint for the first chunk of `patch` whose old lines are not in its file, or None when the patch does not
/// parse, names no existing file, or nothing useful can be said.
pub fn miss_hint(ws: &Workspace, patch: &str) -> Option<String> {
    let hunks = parse_patch(patch).ok()?;
    for h in &hunks {
        let Hunk::UpdateFile { path, chunks, .. } = h else {
            continue;
        };
        let Ok(path) = normalise_path(path) else {
            continue;
        };
        let Some(file) = ws.get(&path) else { continue };
        let lines: Vec<&str> = file.lines().collect();
        let collapsed: Vec<String> = lines.iter().map(|l| collapse(l)).collect();
        for chunk in chunks.iter().filter(|c| !c.old_lines.is_empty()) {
            if contains_run(&lines, &chunk.old_lines) {
                continue;
            }
            return chunk_hint(&path, &lines, &collapsed, chunk);
        }
    }
    None
}

/// Whether `old` occurs in `lines` as a run, ignoring spaces at the ends of lines (the matcher's own slack).
fn contains_run(lines: &[&str], old: &[String]) -> bool {
    let old: Vec<&str> = old.iter().map(|l| l.trim()).collect();
    // The parser may end a chunk with an empty line that stands for the final line break.
    let old = match old.split_last() {
        Some((last, rest)) if last.is_empty() && !rest.is_empty() => rest,
        _ => &old[..],
    };
    old.len() <= lines.len()
        && lines
            .windows(old.len())
            .any(|w| w.iter().zip(old).all(|(a, b)| a.trim() == *b))
}

fn chunk_hint(
    path: &str,
    lines: &[&str],
    collapsed: &[String],
    chunk: &UpdateFileChunk,
) -> Option<String> {
    let new: Vec<String> = chunk
        .new_lines
        .iter()
        .map(|l| collapse(l))
        .filter(|l| !l.is_empty())
        .collect();
    let new_chars: usize = new.iter().map(String::len).sum();
    if new_chars >= ALREADY_MIN_CHARS && contains_run_collapsed(collapsed, &new) {
        return Some(format!(
            "The lines this patch adds are already in {path}, so this edit seems to be applied already. Do not send it again."
        ));
    }
    // Each distinctive old line votes for the file line the chunk would start at.
    let mut votes: HashMap<usize, usize> = HashMap::new();
    let mut voters = 0usize;
    for (i, old) in chunk.old_lines.iter().enumerate() {
        let old = collapse(old);
        if old.chars().count() < DISTINCTIVE_MIN_CHARS {
            continue;
        }
        voters += 1;
        for (j, have) in collapsed.iter().enumerate() {
            if *have == old && j >= i {
                *votes.entry(j - i).or_default() += 1;
            }
        }
    }
    // Most votes; the earliest place on a tie, so the answer does not depend on the map's order.
    let (start, n) = votes
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))?;
    if voters == 0 || n * 2 < voters {
        return None;
    }
    let end = (start + chunk.old_lines.len().clamp(1, HINT_LINES)).min(lines.len());
    let mut s = format!(
        "The closest lines in {path} are these (line number, then the line). Copy the lines you change exactly, with their indentation:\n"
    );
    for (k, line) in lines[start..end].iter().enumerate() {
        let shown: String = line.chars().take(HINT_LINE_CHARS).collect();
        s.push_str(&format!("{}: {shown}\n", start + k + 1));
    }
    Some(s.trim_end().to_string())
}

fn contains_run_collapsed(collapsed: &[String], new: &[String]) -> bool {
    if new.is_empty() {
        return false;
    }
    // Empty file lines are skipped, as they were in `new`.
    let have: Vec<&String> = collapsed.iter().filter(|l| !l.is_empty()).collect();
    new.len() <= have.len()
        && have
            .windows(new.len())
            .any(|w| w.iter().zip(new).all(|(a, b)| *a == b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(code: &str) -> Workspace {
        [("solution.py".to_string(), code.to_string())]
            .into_iter()
            .collect()
    }

    const CODE: &str = "def total(items):\n    result = 0\n    for item in items:\n        result += item.price\n    return result\n";

    fn patch(body: &str) -> String {
        format!("*** Begin Patch\n*** Update File: solution.py\n{body}*** End Patch")
    }

    #[test]
    fn a_miscopied_line_gets_the_real_lines_with_numbers() {
        // The model wrote `result += item.cost`: one of three old lines is wrong.
        let p = patch(
            "@@\n     for item in items:\n-        result += item.cost\n+        result += item.price * item.qty\n     return result\n",
        );
        assert!(crate::patch::apply_patch(&mut ws(CODE), &p).is_err());
        let h = miss_hint(&ws(CODE), &p).unwrap();
        assert!(h.contains("3:     for item in items:"), "{h}");
        assert!(h.contains("4:         result += item.price"), "{h}");
        assert!(h.contains("5:     return result"), "{h}");
        assert!(!h.contains("1: def total"), "{h}");
    }

    #[test]
    fn an_edit_that_is_already_there_is_named_as_such() {
        let p = patch(
            "@@\n-        result += item.cost\n+        result += item.price\n+    return result\n",
        );
        let h = miss_hint(&ws(CODE), &p).unwrap();
        assert!(h.contains("applied already"), "{h}");
    }

    #[test]
    fn nothing_is_said_without_agreement_or_without_a_miss() {
        // Old lines that are nowhere in the file.
        let p = patch("@@\n-    something_else_entirely()\n-    and_another_line()\n+    x = 1\n");
        assert_eq!(miss_hint(&ws(CODE), &p), None);
        // A patch that applies has no hint.
        let ok = patch("@@\n-    result = 0\n+    result = 1\n");
        assert!(crate::patch::apply_patch(&mut ws(CODE), &ok).is_ok());
        assert_eq!(miss_hint(&ws(CODE), &ok), None);
        assert_eq!(miss_hint(&ws(CODE), "not a patch"), None);
        // A file that is not in the workspace.
        let other = "*** Begin Patch\n*** Update File: other.py\n@@\n-a = 1\n+a = 2\n*** End Patch";
        assert_eq!(miss_hint(&ws(CODE), other), None);
    }
}
