//! Phase 48: how many passages of a page survive an edit, with passages packed across headings (what the store uses)
//! and with passages that end at every heading. A passage that survives keeps its vector and its graph facts.
//!
//!     cargo run --release -p nafs-kb --example edit_eval -- PAGE.md...
use nafs_kb::{chunk, ChunkOpts, Parsed};

fn packed(text: &str) -> Vec<String> {
    chunk(
        &Parsed {
            title: None,
            text: text.into(),
            pages: None,
            page_starts: vec![],
        },
        ChunkOpts::default(),
    )
    .into_iter()
    .map(|c| c.text)
    .collect()
}

fn by_section(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    for l in text.split_inclusive('\n') {
        if l.starts_with('#') {
            parts.push(String::new());
        }
        if let Some(p) = parts.last_mut() {
            p.push_str(l);
        }
    }
    parts.iter().flat_map(|p| packed(p)).collect()
}

fn main() {
    println!("| page | passages packed | by section | kept packed | kept by section | mean chars packed | by section |\n|---|---|---|---|---|---|---|");
    for f in std::env::args().skip(1) {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        // Ten edits, one at a time: a sentence added to a paragraph, spread evenly over the page.
        let spots: Vec<usize> = text.match_indices(". ").map(|m| m.0 + 2).collect();
        if spots.len() < 20 {
            continue;
        }
        let mut row = vec![];
        for split in [packed as fn(&str) -> Vec<String>, by_section] {
            let before = split(&text);
            let mut kept = 0.0;
            for i in 0..10 {
                let at = spots[(2 * i + 1) * spots.len() / 20];
                let after = split(&format!(
                    "{}A later study confirmed this in 2026. {}",
                    &text[..at],
                    &text[at..]
                ));
                kept +=
                    after.iter().filter(|c| before.contains(c)).count() as f64 / after.len() as f64;
            }
            let chars =
                before.iter().map(|c| c.chars().count()).sum::<usize>() / before.len().max(1);
            row.push((before.len(), 10.0 * kept, chars));
        }
        let name = text
            .lines()
            .next()
            .unwrap_or("")
            .trim_start_matches("# ")
            .to_string();
        println!(
            "| {name} | {} | {} | {:.1} % | {:.1} % | {} | {} |",
            row[0].0, row[1].0, row[0].1, row[1].1, row[0].2, row[1].2
        );
    }
}
