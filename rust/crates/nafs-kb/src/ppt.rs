//! PowerPoint 97-2003 files (FR-P25): an OLE2 compound file holding a stream of nested records ([MS-CFB], [MS-PPT]).
//! The persist directory says which version of each slide is the current one, so text from earlier saves is not read.
//! Every offset comes from the file and is checked; loops in sector chains are cut by counting.

use std::collections::{HashMap, HashSet};

use crate::parse::Parsed;

pub const MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const END: u32 = 0xFFFF_FFFC; // this and above are not sectors
const MAX_STREAM: usize = 200 * 1024 * 1024;
const MAX_DEPTH: usize = 24;

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(i..i.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// The compound file: streams by name.
struct Cfb<'a> {
    b: &'a [u8],
    sector: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini: Vec<u8>,
    cutoff: usize,
    /// name -> (first sector, size)
    entries: HashMap<String, (u32, usize)>,
}

impl<'a> Cfb<'a> {
    fn open(b: &'a [u8]) -> Option<Cfb<'a>> {
        if !b.starts_with(MAGIC) {
            return None;
        }
        let shift = u16_at(b, 30)?;
        if shift != 9 && shift != 12 {
            return None;
        }
        let mut c = Cfb {
            b,
            sector: 1 << shift,
            fat: vec![],
            mini_fat: vec![],
            mini: vec![],
            cutoff: u32_at(b, 56)? as usize,
            entries: HashMap::new(),
        };
        let most = b.len() / c.sector + 1;
        // The sectors of the allocation table: 109 in the header, the rest in a chain.
        let mut difat: Vec<u32> = (0..109)
            .filter_map(|i| u32_at(b, 76 + i * 4))
            .filter(|s| *s < END)
            .collect();
        let mut next = u32_at(b, 68)?;
        for _ in 0..most {
            if next >= END {
                break;
            }
            let s = c.sector_at(next)?;
            let n = c.sector / 4 - 1;
            difat.extend((0..n).filter_map(|i| u32_at(s, i * 4)).filter(|x| *x < END));
            next = u32_at(s, n * 4)?;
        }
        for s in difat.into_iter().take(most) {
            let s = c.sector_at(s)?;
            c.fat
                .extend(s.as_chunks::<4>().0.iter().map(|x| u32::from_le_bytes(*x)));
        }
        let dir = c.chain(u32_at(b, 48)?, usize::MAX);
        let mut root = None;
        for e in dir.as_chunks::<128>().0 {
            let len = (u16_at(e, 64)? as usize).min(64);
            let units: Vec<u16> = e[..len.saturating_sub(2)]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| u16::from_le_bytes(*x))
                .collect();
            let (start, size) = (u32_at(e, 116)?, u32_at(e, 120)? as usize);
            match e[66] {
                5 => root = Some((start, size)),
                2 => {
                    c.entries
                        .entry(String::from_utf16_lossy(&units))
                        .or_insert((start, size));
                }
                _ => {}
            }
        }
        let (start, size) = root?;
        c.mini = c.chain(start, size);
        c.mini_fat = c
            .chain(u32_at(b, 60)?, usize::MAX)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| u32::from_le_bytes(*x))
            .collect();
        Some(c)
    }

    fn sector_at(&self, n: u32) -> Option<&'a [u8]> {
        let at = (n as usize + 1).checked_mul(self.sector)?;
        // The last sector of a file may be cut short.
        self.b.get(at..(at + self.sector).min(self.b.len()))
    }

    fn chain(&self, start: u32, size: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let (mut s, mut left) = (start, self.fat.len() + 1);
        while s < END && left > 0 && out.len() < size.min(MAX_STREAM) {
            let Some(x) = self.sector_at(s) else { break };
            out.extend_from_slice(x);
            s = self.fat.get(s as usize).copied().unwrap_or(END);
            left -= 1;
        }
        out.truncate(size);
        out
    }

    fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let &(start, size) = self.entries.get(name)?;
        if size >= self.cutoff {
            return Some(self.chain(start, size));
        }
        let mut out = Vec::new();
        let (mut s, mut left) = (start, self.mini_fat.len() + 1);
        while s < END && left > 0 && out.len() < size {
            out.extend_from_slice(
                self.mini
                    .get(s as usize * 64..(s as usize * 64 + 64).min(self.mini.len()))?,
            );
            s = self.mini_fat.get(s as usize).copied().unwrap_or(END);
            left -= 1;
        }
        out.truncate(size);
        Some(out)
    }
}

/// One record: (instance, type, is a container, body).
struct Rec<'a> {
    instance: u16,
    kind: u16,
    container: bool,
    body: &'a [u8],
}

fn rec_at(b: &[u8], at: usize) -> Option<(Rec<'_>, usize)> {
    let head = u16_at(b, at)?;
    let kind = u16_at(b, at + 2)?;
    let len = u32_at(b, at + 4)? as usize;
    let end = (at + 8).checked_add(len)?.min(b.len());
    Some((
        Rec {
            instance: head >> 4,
            kind,
            container: head & 0xF == 0xF,
            body: &b[at + 8..end],
        },
        end,
    ))
}

fn recs(b: &[u8]) -> Vec<Rec<'_>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some((r, next)) = rec_at(b, at) {
        out.push(r);
        at = next;
    }
    out
}

fn text_atom(r: &Rec) -> Option<String> {
    let s = match r.kind {
        // Two bytes a character.
        0x0FA0 => String::from_utf16_lossy(
            &r.body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|x| u16::from_le_bytes(*x))
                .collect::<Vec<_>>(),
        ),
        // One byte: the low half of U+0000..U+00FF, which for a few codes is Windows-1252 in practice.
        0x0FA8 => r.body.iter().map(|b| *b as char).collect(),
        _ => return None,
    };
    // 0x0B is a line break inside a paragraph, 0x0D ends one.
    let s: String = s
        .replace(['\r', '\u{b}'], "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    (!s.trim().is_empty()).then_some(s)
}

/// Every text atom below a record, in order. The two master placeholders of a slide never hold text atoms here.
fn texts_in(b: &[u8], out: &mut Vec<String>, depth: usize) {
    for r in recs(b) {
        if r.container && depth < MAX_DEPTH {
            texts_in(r.body, out, depth + 1);
        } else if let Some(t) = text_atom(&r) {
            out.push(t);
        }
    }
}

fn find<'a>(rs: &'a [Rec<'a>], kind: u16) -> Option<&'a Rec<'a>> {
    rs.iter().find(|r| r.kind == kind)
}

struct Slide {
    title: String,
    body: Vec<String>,
    notes: Vec<String>,
}

/// The slides as the last save left them, or None when the file's own directory cannot be followed.
fn current_slides(doc: &[u8], user: &[u8]) -> Option<Vec<Slide>> {
    let mut edit = u32_at(user, 16)? as usize;
    let mut offsets: HashMap<u32, usize> = HashMap::new();
    let (mut doc_ref, mut seen) = (None, HashSet::new());
    while seen.insert(edit) && seen.len() < 1_000 {
        let (r, _) = rec_at(doc, edit)?;
        if r.kind != 0x0FF5 {
            return None;
        }
        doc_ref = doc_ref.or(u32_at(r.body, 16));
        let (dir, _) = rec_at(doc, u32_at(r.body, 12)? as usize)?;
        let mut i = 0;
        while let Some(h) = u32_at(dir.body, i) {
            let (first, n) = (h & 0xF_FFFF, h >> 20);
            for k in 0..n {
                let Some(o) = u32_at(dir.body, i + 4 + k as usize * 4) else {
                    break;
                };
                // The newest save comes first, and its offsets win.
                offsets.entry(first + k).or_insert(o as usize);
            }
            i += 4 + n as usize * 4;
        }
        edit = u32_at(r.body, 8)? as usize;
        if edit == 0 {
            break;
        }
    }
    let (document, _) = rec_at(doc, *offsets.get(&doc_ref?)?)?;
    let parts = recs(document.body);
    let lists: Vec<&Rec> = parts.iter().filter(|r| r.kind == 0x0FF0).collect();
    let mut slides: Vec<(u32, Slide)> = Vec::new();
    // The slides of a real file do not overlap, so together they are no longer than the file. A made-up directory that
    // names one large slide a million times is cut off here.
    let mut left = doc.len();
    for r in recs(lists.iter().find(|r| r.instance == 0)?.body) {
        match r.kind {
            0x03F3 => {
                let mut s = Slide {
                    title: String::new(),
                    body: vec![],
                    notes: vec![],
                };
                // Text boxes that are not in the outline are only in the slide itself.
                if let Some((slide, _)) = u32_at(r.body, 0)
                    .and_then(|p| offsets.get(&p))
                    .and_then(|o| rec_at(doc, *o))
                {
                    if slide.kind == 0x03EE && slide.body.len() <= left {
                        left -= slide.body.len();
                        texts_in(slide.body, &mut s.body, 0);
                    }
                }
                slides.push((u32_at(r.body, 12).unwrap_or(0), s));
            }
            _ => {
                if let (Some(t), Some((_, s))) = (text_atom(&r), slides.last_mut()) {
                    if s.title.is_empty() {
                        s.title = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    } else {
                        s.body.push(t);
                    }
                }
            }
        }
    }
    if let Some(notes) = lists.iter().find(|r| r.instance == 2) {
        let mut left = doc.len();
        for r in recs(notes.body).iter().filter(|r| r.kind == 0x03F3) {
            let Some((n, _)) = u32_at(r.body, 0)
                .and_then(|p| offsets.get(&p))
                .and_then(|o| rec_at(doc, *o))
            else {
                continue;
            };
            if n.body.len() > left {
                break;
            }
            left -= n.body.len();
            let inner = recs(n.body);
            let of = find(&inner, 0x03F1).and_then(|a| u32_at(a.body, 0));
            if let Some((_, s)) = slides.iter_mut().find(|(id, _)| Some(*id) == of) {
                texts_in(n.body, &mut s.notes, 0);
            }
        }
    }
    Some(slides.into_iter().map(|x| x.1).collect())
}

pub fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let cfb = Cfb::open(bytes).ok_or("the presentation is damaged and could not be read")?;
    if cfb.entries.contains_key("EncryptedSummary") {
        return Err("the presentation is protected by a password".into());
    }
    let doc = cfb
        .stream("PowerPoint Document")
        .ok_or("not a PowerPoint presentation (it holds no slides)")?;
    let slides = cfb
        .stream("Current User")
        .and_then(|u| current_slides(&doc, &u))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            // A file whose directory is damaged still gives its words, without the order of the slides.
            let mut body = Vec::new();
            texts_in(&doc, &mut body, 0);
            vec![Slide {
                title: String::new(),
                body,
                notes: vec![],
            }]
        });
    let mut out = String::new();
    let mut title = None;
    for (i, s) in slides.iter().enumerate() {
        let (mut body, mut have): (Vec<String>, HashSet<String>) = Default::default();
        for t in s.body.iter().flat_map(|t| t.split('\n')) {
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() && t != "*" && have.insert(t.clone()) {
                body.push(t);
            }
        }
        let head = if s.title.is_empty() && !body.is_empty() {
            body.remove(0)
        } else {
            s.title.clone()
        };
        if i == 0 && !head.is_empty() {
            title = Some(head.clone());
        }
        let notes: Vec<String> = s
            .notes
            .iter()
            .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|t| t != "*" && t.parse::<usize>().is_err() && *t != head)
            .collect();
        if head.is_empty() && body.is_empty() && notes.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "# Slide {}: {head}\n\n{}\n\n",
            i + 1,
            body.join("\n")
        ));
        if !notes.is_empty() {
            out.push_str(&format!("Notes: {}\n\n", notes.join(" ")));
        }
    }
    Ok(Parsed {
        title,
        text: out,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ver: u16, inst: u16, kind: u16, body: &[u8]) -> Vec<u8> {
        let mut v = ((inst << 4) | ver).to_le_bytes().to_vec();
        v.extend(kind.to_le_bytes());
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        v
    }
    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// A compound file with two streams, both past the small-stream limit.
    fn cfb(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut body: Vec<u8> = Vec::new();
        let mut fat: Vec<u32> = vec![0xFFFF_FFFD]; // sector 0 holds the table itself
        let mut dir = Vec::new();
        let entry = |name: &str, kind: u8, start: u32, size: u32| {
            let mut e = vec![0u8; 128];
            let n = utf16(name);
            e[..n.len()].copy_from_slice(&n);
            e[64..66].copy_from_slice(&((n.len() + 2) as u16).to_le_bytes());
            e[66] = kind;
            e[116..120].copy_from_slice(&start.to_le_bytes());
            e[120..124].copy_from_slice(&size.to_le_bytes());
            e
        };
        dir.extend(entry("Root Entry", 5, 0xFFFF_FFFE, 0));
        for (name, data) in streams {
            let start = fat.len() as u32;
            let n = data.len().div_ceil(512);
            for i in 0..n {
                fat.push(if i + 1 == n {
                    0xFFFF_FFFE
                } else {
                    start + i as u32 + 1
                });
            }
            body.extend(data);
            body.resize(body.len().next_multiple_of(512), 0);
            dir.extend(entry(name, 2, start, data.len() as u32));
        }
        let dir_at = fat.len() as u32;
        fat.push(0xFFFF_FFFE);
        dir.resize(512, 0);
        body.extend(dir);
        fat.resize(128, 0xFFFF_FFFF);
        let mut h = vec![0u8; 512];
        h[..8].copy_from_slice(MAGIC);
        h[30] = 9;
        h[32] = 6;
        h[48..52].copy_from_slice(&dir_at.to_le_bytes());
        h[60..64].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        h[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        h[76..80].copy_from_slice(&0u32.to_le_bytes());
        for i in 1..109 {
            h[76 + i * 4..80 + i * 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        }
        h.extend(words(&fat));
        h.extend(body);
        h
    }

    fn deck() -> Vec<u8> {
        let mut doc = Vec::new();
        // An earlier save of slide 1, which must not be read.
        doc.extend(rec(15, 0, 0x03EE, &rec(0, 0, 0x0FA0, &utf16("Old draft"))));
        let slide = doc.len() as u32;
        doc.extend(rec(
            15,
            0,
            0x03EE,
            &rec(15, 0, 0xF00D, &rec(0, 0, 0x0FA8, b"A text box")),
        ));
        let notes = doc.len() as u32;
        let mut n = rec(1, 0, 0x03F1, &words(&[256, 0]));
        n.extend(rec(0, 0, 0x0FA0, &utf16("Say hello first.")));
        doc.extend(rec(15, 0, 0x03F0, &n));
        let document = doc.len() as u32;
        let mut list = rec(0, 0, 0x03F3, &words(&[2, 0, 0, 256, 0]));
        list.extend(rec(0, 0, 0x0FA0, &utf16("Owls at night")));
        list.extend(rec(0, 0, 0x0FA0, &utf16("They hunt voles\rÜber felder")));
        let mut d = rec(15, 0, 0x0FF0, &list);
        d.extend(rec(
            15,
            2,
            0x0FF0,
            &rec(0, 0, 0x03F3, &words(&[3, 0, 0, 256, 0])),
        ));
        doc.extend(rec(15, 0, 0x03E8, &d));
        let dir = doc.len() as u32;
        doc.extend(rec(
            0,
            0,
            0x1772,
            &words(&[1 | (3 << 20), document, slide, notes]),
        ));
        let edit = doc.len() as u32;
        doc.extend(rec(0, 0, 0x0FF5, &words(&[256, 0, 0, dir, 1, 3, 0])));
        let mut user = rec(0, 0, 0x0FF6, &words(&[20, 0xE391_C05F, edit, 0, 0]));
        // Real streams this small live in the mini stream; the cut-off of 0 in the test's header keeps them out of it.
        user.resize(600, 0);
        cfb(&[("PowerPoint Document", doc), ("Current User", user)])
    }

    #[test]
    fn slides_text_boxes_and_notes_of_the_last_save() {
        let p = parse(&deck()).unwrap();
        assert_eq!(p.title.as_deref(), Some("Owls at night"));
        assert_eq!(p.text, "# Slide 1: Owls at night\n\nA text box\nThey hunt voles\nÜber felder\n\nNotes: Say hello first.\n\n");
    }

    #[test]
    fn a_directory_that_repeats_one_slide_does_not_multiply_it() {
        let big = "x".repeat(20_000);
        let mut doc = rec(15, 0, 0x03EE, &rec(0, 0, 0x0FA8, big.as_bytes()));
        let document = doc.len() as u32;
        let mut list = Vec::new();
        for i in 0..1_000 {
            list.extend(rec(0, 0, 0x03F3, &words(&[2, 0, 0, 256 + i, 0])));
        }
        doc.extend(rec(15, 0, 0x03E8, &rec(15, 0, 0x0FF0, &list)));
        let dir = doc.len() as u32;
        doc.extend(rec(0, 0, 0x1772, &words(&[1 | (2 << 20), document, 0])));
        let edit = doc.len() as u32;
        doc.extend(rec(0, 0, 0x0FF5, &words(&[256, 0, 0, dir, 1, 3, 0])));
        let mut user = rec(0, 0, 0x0FF6, &words(&[20, 0xE391_C05F, edit, 0, 0]));
        user.resize(600, 0);
        let whole = doc.len();
        let p = parse(&cfb(&[
            ("PowerPoint Document", doc),
            ("Current User", user),
        ]))
        .unwrap();
        assert!(p.text.contains(&big));
        assert!(p.text.len() < 2 * whole, "{} from {whole}", p.text.len());
    }

    #[test]
    fn damaged_files_end_cleanly() {
        let whole = deck();
        for cut in (0..whole.len()).step_by(37) {
            let _ = parse(&whole[..cut]);
        }
        for i in (0..whole.len()).step_by(3) {
            let mut b = whole.clone();
            b[i] = 0xFF;
            let _ = parse(&b);
            b[i] = 0;
            let _ = parse(&b);
        }
        assert!(parse(b"junk").is_err());
    }
}
