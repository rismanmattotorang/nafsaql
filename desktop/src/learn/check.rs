//! Assessment rules of `nafs-learn/1` (docs/spec/learn_schema.md §6): the seeded option order shared
//! with the Web page and Smiley, and the answer checks for exercises.

use serde_json::Value;

/// Display order of `n` quiz options for `seed` = "<lesson id>#<question index>".
/// `ix[p]` is the option shown at position `p`. Bit-for-bit the same as the Web page.
pub fn order(seed: &str, n: usize) -> Vec<usize> {
    let mut h: u32 = 2_166_136_261;
    for c in seed.encode_utf16() {
        h ^= c as u32;
        h = h.wrapping_mul(16_777_619);
    }
    let mut ix: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        h ^= h << 13;
        h ^= h >> 17;
        h ^= h << 5;
        let j = (h % (i as u32 + 1)) as usize;
        ix.swap(i, j);
    }
    ix
}

/// Parse a reader's number: trims, drops commas and spaces, accepts a k/m/g/b/t/% suffix.
pub fn parse_number(s: &str) -> Option<f64> {
    let t: String = s
        .trim()
        .chars()
        .filter(|c| *c != ',' && !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    if t.is_empty() {
        return None;
    }
    let (body, mult) = match t.chars().last()? {
        'k' => (&t[..t.len() - 1], 1e3),
        'm' => (&t[..t.len() - 1], 1e6),
        'g' | 'b' => (&t[..t.len() - 1], 1e9),
        't' => (&t[..t.len() - 1], 1e12),
        '%' => (&t[..t.len() - 1], 1.0),
        _ => (&t[..], 1.0),
    };
    // ^[-+]?\d*\.?\d+(e[-+]?\d+)?$ : reject what Rust would accept but the rule does not (inf, nan, "1.").
    let b = body.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let s = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - s
    };
    let whole = digits(&mut i);
    if i < b.len() && b[i] == b'.' {
        i += 1;
        if digits(&mut i) == 0 {
            return None;
        }
    } else if whole == 0 {
        return None;
    }
    if i < b.len() && b[i] == b'e' {
        i += 1;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    body.parse::<f64>().ok().map(|x| x * mult)
}

fn fold(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Is `input` a right answer to an exercise whose `answer` is `{num, tol?, abs?}` or `{text: [..]}`?
pub fn check(answer: &Value, input: &str) -> bool {
    if let Some(num) = answer["num"].as_f64() {
        let tol = answer["tol"].as_f64().unwrap_or(0.02);
        let abs = answer["abs"].as_f64().unwrap_or(1e-9);
        return parse_number(input).is_some_and(|x| (x - num).abs() <= (num.abs() * tol).max(abs));
    }
    if let Some(list) = answer["text"].as_array() {
        let got = fold(input);
        return !got.is_empty()
            && list
                .iter()
                .filter_map(|v| v.as_str())
                .any(|a| fold(a) == got);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn order_is_a_permutation_and_stable() {
        for n in 1..7 {
            let o = order("n4#0", n);
            let mut s = o.clone();
            s.sort();
            assert_eq!(s, (0..n).collect::<Vec<_>>());
            assert_eq!(o, order("n4#0", n));
        }
        // The same orders as the Web page's `order` in learn.js (computed there with node).
        assert_eq!(order("n4#0", 4), vec![2, 3, 1, 0]);
        assert_eq!(order("n4#0", 5), vec![4, 1, 2, 0, 3]);
        assert_eq!(order("a1#2", 4), vec![1, 2, 3, 0]);
        assert_eq!(order("a1#2", 5), vec![4, 3, 0, 1, 2]);
        assert_eq!(order("e4#1", 4), vec![1, 2, 0, 3]);
        assert_eq!(order("e4#1", 5), vec![0, 3, 4, 1, 2]);
    }

    #[test]
    fn numbers_follow_the_rule() {
        assert_eq!(parse_number(" 1,024 "), Some(1024.0));
        assert_eq!(parse_number("2.5k"), Some(2500.0));
        assert_eq!(parse_number("7B"), Some(7e9));
        assert_eq!(parse_number("19%"), Some(19.0));
        assert_eq!(parse_number(".5"), Some(0.5));
        assert_eq!(parse_number("1e-3"), Some(0.001));
        assert_eq!(parse_number("1."), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number(""), None);
    }

    #[test]
    fn answers_are_checked() {
        let a = json!({"num": 107.08, "tol": 0.01});
        assert!(check(&a, "107.1"));
        assert!(check(&a, "106.5"));
        assert!(!check(&a, "106"));
        assert!(!check(&a, "100"));
        let t = json!({"text": ["Draft blind", "draft-blind"]});
        assert!(check(&t, "  draft   BLIND "));
        assert!(!check(&t, "draft"));
        assert!(!check(&json!({}), "1"));
    }
}

#[cfg(test)]
mod frame_decode {
    use gpui::{DefaultImageDecoder, ImageDecodeLimits, ImageDecoder, ImageFormat};

    /// The Learn frames are WebP; GPUI's decoder must read them (a figure would otherwise draw empty).
    #[test]
    fn lesson_frames_decode() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../learn/figures/a1-dot/0.webp"
        ))
        .unwrap();
        let img = DefaultImageDecoder
            .decode(
                &bytes,
                Some(&ImageFormat::WEBP),
                ImageDecodeLimits::default(),
            )
            .unwrap()
            .expect("decoded");
        let sz = img.size(0);
        assert_eq!((sz.width.0, sz.height.0), (1440, 376));
        let px = img.as_bytes(0).unwrap();
        // Not all white: the figure has dark text on a light ground.
        assert!(
            px.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 128 && p[1] < 128 && p[2] < 128)
        );
    }
}
