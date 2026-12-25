//! FR-471: project instruction files (`AGENTS.md`), found the way Codex finds them and cut to a small budget.
//!
//! The discovery rules are Codex's (`codex-rs/core/src/agents_md.rs`, revision f8cc658, Apache-2.0; the logic
//! is rewritten here, no code is copied): walk up from the working directory to the nearest project-root
//! marker (`.git`), then take at most one file per directory from the root down, the first of
//! `AGENTS.override.md`, `AGENTS.md` that is not empty. `CLAUDE.md` is read where a directory has neither, as
//! OpenCode does (`packages/core/src/instruction-discovery.ts`, revision 3ddd198, MIT).
//!
//! One rule differs on purpose. Codex spends its byte budget from the root down, so when the files do not fit
//! it is the most specific one that is lost. Here the budget is spent from the working directory up: on a
//! 4,096-token slot the budget is about 1,500 bytes, files often will not fit, and the nearest file is the one
//! that speaks about the code being edited. The text is still laid out root first.
//!
//! Nothing here reads a disk: the caller passes the two probes (`is_root`, `read`).
use crate::patch::Workspace;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// File names in order of precedence within one directory.
pub const FILENAMES: [&str; 3] = ["AGENTS.override.md", "AGENTS.md", "CLAUDE.md"];

/// Default byte budget (about 500 tokens of a 2,600-token transcript budget).
pub const DEFAULT_MAX_BYTES: usize = 1_500;

/// Longest walk up from the working directory.
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocSource {
    pub path: String,
    /// Bytes of the file that were kept.
    pub bytes: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct ProjectDoc {
    /// The instructions, root first, files separated by a blank line.
    pub text: String,
    pub sources: Vec<DocSource>,
    /// Files found but left out because the budget was spent.
    pub skipped: Vec<String>,
}

impl ProjectDoc {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

pub fn is_instruction_file(name: &str) -> bool {
    FILENAMES.contains(&name)
}

/// The directories from the project root down to `cwd`. Without a marker above `cwd` only `cwd` is searched
/// (Codex: "it never goes above the root").
pub fn dirs_root_to_cwd(cwd: &Path, is_root: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut chain = vec![];
    let mut at = Some(cwd);
    let mut found = false;
    while let Some(d) = at {
        chain.push(d.to_path_buf());
        if is_root(d) {
            found = true;
            break;
        }
        if chain.len() >= MAX_DEPTH {
            break;
        }
        at = d.parent();
    }
    if !found {
        return vec![cwd.to_path_buf()];
    }
    chain.reverse();
    chain
}

/// Find and assemble the instruction files that apply to `cwd`.
pub fn discover(
    cwd: &Path,
    max_bytes: usize,
    is_root: impl Fn(&Path) -> bool,
    read: impl Fn(&Path) -> Option<String>,
) -> ProjectDoc {
    let layers = dirs_root_to_cwd(cwd, is_root)
        .into_iter()
        .filter_map(|dir| {
            FILENAMES.iter().find_map(|name| {
                let p = dir.join(name);
                let text = read(&p)?;
                (!text.trim().is_empty()).then(|| (p.to_string_lossy().into_owned(), text))
            })
        })
        .collect();
    assemble(layers, max_bytes)
}

/// The instruction file of a flat in-memory workspace (the code agent's), by the same precedence.
pub fn from_workspace(ws: &Workspace, max_bytes: usize) -> ProjectDoc {
    let layer = FILENAMES.iter().find_map(|name| {
        let text = ws.get(*name)?;
        (!text.trim().is_empty()).then(|| (name.to_string(), text.clone()))
    });
    assemble(layer.into_iter().collect(), max_bytes)
}

/// `layers` are (path, text) from the root down. The budget is spent from the last layer up; a file that does
/// not fit whole is cut at a line end, and files above it are skipped. `max_bytes = 0` loads nothing.
pub fn assemble(layers: Vec<(String, String)>, max_bytes: usize) -> ProjectDoc {
    let mut left = max_bytes;
    let mut kept: Vec<(String, String, bool)> = vec![];
    let mut skipped = vec![];
    for (path, text) in layers.into_iter().rev() {
        let text = text.trim();
        if left == 0 {
            skipped.push(path);
            continue;
        }
        if text.len() <= left {
            left -= text.len();
            kept.push((path, text.to_string(), false));
            continue;
        }
        let cut = cut_at_line(text, left);
        left = 0;
        if cut.is_empty() {
            skipped.push(path);
        } else {
            kept.push((path, cut.to_string(), true));
        }
    }
    kept.reverse();
    skipped.reverse();
    ProjectDoc {
        text: kept
            .iter()
            .map(|(_, t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
        sources: kept
            .into_iter()
            .map(|(path, t, truncated)| DocSource {
                path,
                bytes: t.len(),
                truncated,
            })
            .collect(),
        skipped,
    }
}

/// The longest prefix of `text` within `max` bytes that ends at a line end (or at a character boundary when
/// the first line alone is longer).
fn cut_at_line(text: &str, max: usize) -> &str {
    let end = crate::truncate::floor_boundary(text, max.min(text.len()));
    let head = &text[..end];
    match head.rfind('\n') {
        Some(nl) => head[..nl].trim_end(),
        None => head,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fs(files: &[(&str, &str)]) -> HashMap<PathBuf, String> {
        files
            .iter()
            .map(|(p, c)| (PathBuf::from(p), c.to_string()))
            .collect()
    }

    fn find(cwd: &str, max: usize, files: &[(&str, &str)]) -> ProjectDoc {
        let f = fs(files);
        discover(
            Path::new(cwd),
            max,
            |d| f.contains_key(&d.join(".git")),
            |p| f.get(p).cloned(),
        )
    }

    #[test]
    fn files_are_read_from_the_root_down_one_per_directory() {
        let d = find(
            "/r/a/b",
            1000,
            &[
                ("/r/.git", ""),
                ("/AGENTS.md", "above the root"),
                ("/r/AGENTS.md", "root rules"),
                ("/r/a/AGENTS.md", "a rules"),
                ("/r/a/AGENTS.override.md", "a override"),
                ("/r/a/b/CLAUDE.md", "b claude"),
            ],
        );
        assert_eq!(d.text, "root rules\n\na override\n\nb claude");
        assert_eq!(d.sources.len(), 3);
        assert!(d.skipped.is_empty());
    }

    #[test]
    fn without_a_root_marker_only_the_working_directory_is_read() {
        let d = find(
            "/r/a",
            1000,
            &[("/r/AGENTS.md", "parent"), ("/r/a/AGENTS.md", "here")],
        );
        assert_eq!(d.text, "here");
    }

    #[test]
    fn an_empty_override_falls_through_to_the_next_name() {
        let d = find(
            "/r",
            1000,
            &[
                ("/r/.git", ""),
                ("/r/AGENTS.override.md", "  \n"),
                ("/r/AGENTS.md", "real"),
            ],
        );
        assert_eq!(d.text, "real");
    }

    #[test]
    fn the_budget_is_spent_nearest_first_and_cut_at_a_line() {
        let d = find(
            "/r/a",
            30,
            &[
                ("/r/.git", ""),
                (
                    "/r/AGENTS.md",
                    "root line one\nroot line two\nroot line three",
                ),
                ("/r/a/AGENTS.md", "near rule"),
            ],
        );
        // 9 bytes for the near file, 21 left: one whole root line fits.
        assert_eq!(d.text, "root line one\n\nnear rule");
        assert!(d.sources[0].truncated && !d.sources[1].truncated);
        let none = find("/r/a", 0, &[("/r/a/AGENTS.md", "x")]);
        assert!(none.is_empty() && none.skipped.len() == 1);
    }

    #[test]
    fn a_workspace_file_is_found_by_precedence() {
        let mut ws = Workspace::new();
        ws.insert("CLAUDE.md".into(), "claude".into());
        ws.insert("AGENTS.md".into(), "agents".into());
        ws.insert("solution.py".into(), "x = 1\n".into());
        assert_eq!(from_workspace(&ws, 100).text, "agents");
        assert!(from_workspace(&Workspace::new(), 100).is_empty());
        assert!(is_instruction_file("AGENTS.md") && !is_instruction_file("agents.md"));
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let d = assemble(vec![("p".into(), "héllo wörld".into())], 2);
        assert_eq!(d.text, "h");
    }
}
