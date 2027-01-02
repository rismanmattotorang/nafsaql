// nafs-aql: Phase 49. A whole model in a few hundred kilobytes, for tests that must not skip.
//! Writes a small random-weight Qwen3 GGUF: two layers, a byte vocabulary with a few merged tokens, the chat and
//! reasoning tokens, Q8_0 weights. What it says means nothing. What an engine must keep (the same tokens alone or in
//! company, with drafts or without, after a restart; a reply that fits its schema) does not depend on meaning, so those
//! tests run on every machine, CI included, without a download.

use std::io::Write;
use std::path::Path;

/// Width, heads, key/value heads, head width, feed-forward width, layers, context.
const D: usize = 64;
const HEADS: usize = 4;
const KV_HEADS: usize = 2;
const HEAD_DIM: usize = 16;
const FF: usize = 128;
const LAYERS: usize = 2;
const CTX: u32 = 4096;

const SPECIALS: [&str; 6] = [
    "<|endoftext|>",
    "<|im_start|>",
    "<|im_end|>",
    "<think>",
    "</think>",
    "<|fim_pad|>",
];
/// Merged tokens, each the join of two earlier ones, as a trained vocabulary has them.
const MERGES: [(&str, &str); 12] = [
    ("t", "h"),
    ("th", "e"),
    ("Ġ", "the"),
    ("i", "n"),
    ("a", "n"),
    ("an", "s"),
    ("{", "\""),
    ("\"", ":"),
    ("\"", ","),
    ("\"", "}"),
    ("Ċ", "Ċ"),
    ("t", "r"),
];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Roughly normal, unit variance.
    fn normal(&mut self) -> f32 {
        let s: f32 = (0..6)
            .map(|_| (self.next() >> 40) as f32 / (1u64 << 24) as f32)
            .sum();
        (s - 3.0) * std::f32::consts::SQRT_2
    }
}

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u64).to_le_bytes());
    out.extend(s.as_bytes());
}

enum Meta<'a> {
    U32(u32),
    F32(f32),
    Str(&'a str),
    Strs(Vec<String>),
    Ints(Vec<i32>),
}

fn meta(out: &mut Vec<u8>, key: &str, v: Meta) {
    string(out, key);
    let tag = |out: &mut Vec<u8>, t: u32| out.extend(t.to_le_bytes());
    match v {
        Meta::U32(x) => {
            tag(out, 4);
            out.extend(x.to_le_bytes());
        }
        Meta::F32(x) => {
            tag(out, 6);
            out.extend(x.to_le_bytes());
        }
        Meta::Str(s) => {
            tag(out, 8);
            string(out, s);
        }
        Meta::Strs(v) => {
            tag(out, 9);
            tag(out, 8);
            out.extend((v.len() as u64).to_le_bytes());
            v.iter().for_each(|s| string(out, s));
        }
        Meta::Ints(v) => {
            tag(out, 9);
            tag(out, 5);
            out.extend((v.len() as u64).to_le_bytes());
            v.iter().for_each(|x| out.extend(x.to_le_bytes()));
        }
    }
}

/// Write the model whose weights come from `seed` to `path`.
pub fn write(path: &Path, seed: u64) -> std::io::Result<()> {
    let (bytes, _) = crate::tokenizer::byte_alphabet();
    let mut tokens: Vec<String> = bytes.iter().map(char::to_string).collect();
    tokens.extend(MERGES.iter().map(|(a, b)| format!("{a}{b}")));
    let plain = tokens.len();
    tokens.extend(SPECIALS.iter().map(|s| s.to_string()));
    let n_vocab = tokens.len();
    let types = (0..n_vocab)
        .map(|i| if i < plain { 1 } else { 3 })
        .collect();
    let end = (plain + 2) as u32; // <|im_end|>

    let metas = [
        ("general.architecture", Meta::Str("qwen3")),
        ("general.name", Meta::Str("tiny-random")),
        ("qwen3.block_count", Meta::U32(LAYERS as u32)),
        ("qwen3.embedding_length", Meta::U32(D as u32)),
        ("qwen3.attention.head_count", Meta::U32(HEADS as u32)),
        ("qwen3.attention.head_count_kv", Meta::U32(KV_HEADS as u32)),
        ("qwen3.attention.key_length", Meta::U32(HEAD_DIM as u32)),
        ("qwen3.feed_forward_length", Meta::U32(FF as u32)),
        ("qwen3.context_length", Meta::U32(CTX)),
        ("qwen3.attention.layer_norm_rms_epsilon", Meta::F32(1e-6)),
        ("qwen3.rope.freq_base", Meta::F32(1e6)),
        ("tokenizer.ggml.model", Meta::Str("gpt2")),
        ("tokenizer.ggml.pre", Meta::Str("qwen2")),
        ("tokenizer.ggml.tokens", Meta::Strs(tokens)),
        ("tokenizer.ggml.token_type", Meta::Ints(types)),
        (
            "tokenizer.ggml.merges",
            Meta::Strs(MERGES.iter().map(|(a, b)| format!("{a} {b}")).collect()),
        ),
        ("tokenizer.ggml.bos_token_id", Meta::U32(plain as u32)),
        ("tokenizer.ggml.eos_token_id", Meta::U32(end)),
        (
            "tokenizer.chat_template",
            Meta::Str("<|im_start|> enable_thinking"),
        ),
    ];

    // (name, dims, one row's spread); a one-dimensional tensor is a norm of ones in F32.
    let mut tensors: Vec<(String, Vec<usize>, f32)> = vec![
        ("token_embd.weight".into(), vec![D, n_vocab], 1.0),
        ("output.weight".into(), vec![D, n_vocab], 0.6),
        ("output_norm.weight".into(), vec![D], 1.0),
    ];
    let w = 1.0 / (D as f32).sqrt();
    for i in 0..LAYERS {
        for (name, dims) in [
            ("attn_norm", vec![D]),
            ("ffn_norm", vec![D]),
            ("attn_q_norm", vec![HEAD_DIM]),
            ("attn_k_norm", vec![HEAD_DIM]),
            ("attn_q", vec![D, HEADS * HEAD_DIM]),
            ("attn_k", vec![D, KV_HEADS * HEAD_DIM]),
            ("attn_v", vec![D, KV_HEADS * HEAD_DIM]),
            ("attn_output", vec![HEADS * HEAD_DIM, D]),
            ("ffn_gate", vec![D, FF]),
            ("ffn_up", vec![D, FF]),
            ("ffn_down", vec![FF, D]),
        ] {
            tensors.push((format!("blk.{i}.{name}.weight"), dims, 2.0 * w));
        }
    }

    let mut head: Vec<u8> = b"GGUF".to_vec();
    head.extend(3u32.to_le_bytes());
    head.extend((tensors.len() as u64).to_le_bytes());
    head.extend((metas.len() as u64).to_le_bytes());
    for (k, v) in metas {
        meta(&mut head, k, v);
    }
    let mut rng = Rng(seed | 1);
    let mut data: Vec<u8> = Vec::new();
    for (name, dims, spread) in &tensors {
        string(&mut head, name);
        head.extend((dims.len() as u32).to_le_bytes());
        dims.iter()
            .for_each(|&d| head.extend((d as u64).to_le_bytes()));
        head.extend(if dims.len() == 1 { 0u32 } else { 8 }.to_le_bytes());
        head.extend((data.len() as u64).to_le_bytes());
        if dims.len() == 1 {
            (0..dims[0]).for_each(|_| data.extend(1.0f32.to_le_bytes()));
        } else {
            for _ in 0..dims[0] * dims[1] / 32 {
                let x: Vec<f32> = (0..32).map(|_| rng.normal() * spread).collect();
                let scale = x.iter().fold(0.0f32, |m, v| m.max(v.abs())) / 127.0;
                data.extend(crate::gguf::to_f16(scale).to_le_bytes());
                data.extend(x.iter().map(|v| (v / scale).round() as i8 as u8));
            }
        }
        data.resize(data.len().div_ceil(32) * 32, 0);
    }
    head.resize(head.len().div_ceil(32) * 32, 0);
    let mut f = std::fs::File::create(path)?;
    f.write_all(&head)?;
    f.write_all(&data)
}

/// The model of `seed`, loaded; its file is gone from the directory when this returns.
pub fn model(seed: u64) -> std::sync::Arc<crate::model::Model> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("nafs-tiny-{}-{n}.gguf", std::process::id()));
    write(&path, seed).expect("write the test model");
    let m = crate::gguf::Gguf::open(&path)
        .and_then(crate::model::Model::load)
        .expect("load the test model");
    let _ = std::fs::remove_file(&path);
    std::sync::Arc::new(m)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_test_model_loads_and_its_tokenizer_goes_both_ways() {
        let m = super::model(1);
        assert!(crate::check_compatible(m.gguf()).is_ok());
        let text = "<|im_start|>user\n{\"the\": ans}<|im_end|>\né";
        let ids = m.tk.encode(text);
        assert!(ids.len() < text.len());
        assert_eq!(m.tk.piece(ids[0]), "<|im_start|>");
        let plain = m.tk.encode("{\"the\": ans}\né");
        assert_eq!(m.tk.decode(&plain), "{\"the\": ans}\né");
    }
}
