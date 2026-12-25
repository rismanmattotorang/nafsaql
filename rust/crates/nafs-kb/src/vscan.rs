//! Scanning many vectors (Phase 47, FR-481 to FR-484).
//!
//! The exact scan of `vcache` and `index` is one AVX2/FMA dot product per row. That is as fast as the memory allows
//! once the vectors no longer fit in the processor's cache: a base of 100,000 passages of 1,024 dimensions is 400 MB
//! and every query reads all of it. This module adds what makes a large scan cheaper without changing its answer:
//!
//! - `TopK`: the best `k` of a stream of scores kept in a small heap, so a scan allocates `k` entries, not one per row,
//!   and returns the same order as a full sort (higher score first, the lower row number on a tie);
//! - `scan_f32`: the exact scan, on one thread or split over several (`std::thread::scope`, no pool); the result is
//!   the same on any number of threads;
//! - `Codes`: one signed byte per dimension (a quarter of the memory), with an AVX2 kernel; and `Bits`, one bit per
//!   dimension (a thirty-second);
//! - `search_i8` and `search_bits`: a first pass over the small codes that keeps `k * oversample` candidates, then the
//!   exact `f32` score of those candidates only. The scores returned are exact; the *set* is exact whenever the true
//!   best `k` are among the candidates, which is measured (`examples/vscan_bench.rs`), not assumed.
//!
//! The scalar paths are the reference: every fast kernel is tested against them on random and edge inputs, and is
//! used only when the processor reports the features at run time.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::vcache::dot;

// ---------------------------------------------------------------------------------------------- the best k

#[derive(Debug, Clone, Copy, PartialEq)]
struct Entry {
    score: f32,
    row: u32,
}

impl Eq for Entry {}

impl Ord for Entry {
    /// "Greater" is *worse* (lower score, then higher row), so the heap's top is the entry to drop first.
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then(self.row.cmp(&other.row))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The best `k` scores seen, in a bounded heap. A score that is not a number, or is negative infinity, is never kept.
pub struct TopK {
    k: usize,
    heap: BinaryHeap<Entry>,
}

impl TopK {
    pub fn new(k: usize) -> TopK {
        TopK {
            k,
            heap: BinaryHeap::with_capacity(k.min(4096) + 1),
        }
    }

    /// The score a row must beat (or equal, with a lower row number) to be kept; negative infinity until `k` are held.
    #[inline]
    pub fn floor(&self) -> f32 {
        if self.heap.len() < self.k {
            f32::NEG_INFINITY
        } else {
            self.heap.peek().map_or(f32::NEG_INFINITY, |e| e.score)
        }
    }

    #[inline]
    pub fn push(&mut self, row: u32, score: f32) {
        if self.k == 0 || score.is_nan() || score == f32::NEG_INFINITY {
            return;
        }
        let e = Entry { score, row };
        if self.heap.len() < self.k {
            self.heap.push(e);
        } else if let Some(mut worst) = self.heap.peek_mut() {
            if e < *worst {
                *worst = e;
            }
        }
    }

    pub fn merge(&mut self, other: TopK) {
        for e in other.heap {
            self.push(e.row, e.score);
        }
    }

    /// Best first: (row, score).
    pub fn into_sorted(self) -> Vec<(u32, f32)> {
        let mut v = self.heap.into_vec();
        v.sort_unstable();
        v.into_iter().map(|e| (e.row, e.score)).collect()
    }
}

/// How many threads a scan of `bytes` of vectors should use, given `max` (0 = this machine's parallelism, at most 4).
/// A scan under `PARALLEL_FROM_BYTES` stays on the caller's thread: starting threads costs more than it saves.
pub fn threads_for(bytes: usize, max: usize) -> usize {
    if bytes < PARALLEL_FROM_BYTES {
        return 1;
    }
    let host = std::thread::available_parallelism().map_or(1, |n| n.get());
    let cap = if max == 0 { host.min(4) } else { max };
    cap.max(1)
}

/// Measured (Phase 47, `benchmarks/phase47_rag/`): below this a second thread does not pay on the reference machine.
pub const PARALLEL_FROM_BYTES: usize = 64 * 1024 * 1024;

/// Run `scan` over `rows` rows split into `threads` contiguous ranges and merge the best `k`.
fn split<F>(rows: usize, k: usize, threads: usize, scan: F) -> Vec<(u32, f32)>
where
    F: Fn(std::ops::Range<usize>, &mut TopK) + Sync,
{
    let threads = threads.clamp(1, rows.max(1));
    if threads == 1 {
        let mut top = TopK::new(k);
        scan(0..rows, &mut top);
        return top.into_sorted();
    }
    let per = rows.div_ceil(threads);
    let scan = &scan;
    let mut all = TopK::new(k);
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let range = (t * per).min(rows)..((t + 1) * per).min(rows);
                s.spawn(move || {
                    let mut top = TopK::new(k);
                    scan(range, &mut top);
                    top
                })
            })
            .collect();
        for h in handles {
            if let Ok(top) = h.join() {
                all.merge(top);
            }
        }
    });
    all.into_sorted()
}

/// The exact scan: the `k` rows of `data` (row-major, `dims` wide) with the largest dot product with `q`, best
/// first. `data` and `q` are expected at unit length, so the score is the cosine. The same rows and scores come
/// back on any number of threads.
pub fn scan_f32(data: &[f32], dims: usize, q: &[f32], k: usize, threads: usize) -> Vec<(u32, f32)> {
    if dims == 0 || q.len() != dims || k == 0 {
        return Vec::new();
    }
    let rows = data.len() / dims;
    split(rows, k, threads, |range, top| {
        for i in range {
            top.push(i as u32, dot(&data[i * dims..(i + 1) * dims], q));
        }
    })
}

// ---------------------------------------------------------------------------------------------- one byte a dimension

/// Vectors as one signed byte per dimension: `round(x * scale)` clamped to -127..=127 (never -128, which the fast
/// kernel relies on). Row-major like the floats they were made from.
pub struct Codes {
    pub dims: usize,
    pub scale: f32,
    data: Vec<i8>,
}

/// The scale that maps the 99.9th percentile of the components' magnitudes to 127 (a sample of at most 200,000
/// components, evenly spaced, so the answer is the same on every run). Clipping the rare larger component costs less
/// than spending the byte's range on it.
pub fn scale_for(data: &[f32]) -> f32 {
    let step = (data.len() / 200_000).max(1);
    let mut sample: Vec<f32> = data
        .iter()
        .step_by(step)
        .map(|x| x.abs())
        .filter(|x| x.is_finite())
        .collect();
    if sample.is_empty() {
        return 1.0;
    }
    let at = ((sample.len() as f64 * 0.999) as usize).min(sample.len() - 1);
    sample.select_nth_unstable_by(at, |a, b| a.total_cmp(b));
    let clip = sample[at];
    if clip > 0.0 {
        127.0 / clip
    } else {
        1.0
    }
}

#[inline]
fn to_code(x: f32, scale: f32) -> i8 {
    // A value that is not a number becomes 0 (`as` saturates and maps NaN to 0).
    (x * scale).round().clamp(-127.0, 127.0) as i8
}

impl Codes {
    pub fn build(data: &[f32], dims: usize) -> Codes {
        let scale = scale_for(data);
        Codes {
            dims,
            scale,
            data: data.iter().map(|x| to_code(*x, scale)).collect(),
        }
    }

    pub fn rows(&self) -> usize {
        self.data.len().checked_div(self.dims).unwrap_or(0)
    }

    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    /// A query in the same code.
    pub fn encode(&self, q: &[f32]) -> Vec<i8> {
        q.iter().map(|x| to_code(*x, self.scale)).collect()
    }

    pub fn row(&self, i: usize) -> &[i8] {
        &self.data[i * self.dims..(i + 1) * self.dims]
    }
}

/// Dot product of two byte vectors whose values are in -127..=127 (what `Codes` holds), over the shorter length.
pub fn dot_i8(a: &[i8], b: &[i8]) -> i32 {
    #[cfg(target_arch = "x86_64")]
    {
        static FAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *FAST.get_or_init(|| is_x86_feature_detected!("avx2")) {
            // SAFETY: AVX2 was detected; the kernel reads only `min(a.len(), b.len())` bytes of each slice.
            return unsafe { dot_i8_avx2(a, b) };
        }
    }
    dot_i8_portable(a, b)
}

/// The reference the fast kernel is tested against.
pub fn dot_i8_portable(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(x, y)| *x as i32 * *y as i32).sum()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn dot_i8_avx2(a: &[i8], b: &[i8]) -> i32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len());
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    let ones = _mm256_set1_epi16(1);
    let (mut s0, mut s1) = (_mm256_setzero_si256(), _mm256_setzero_si256());
    // |a| as unsigned bytes times b carrying a's sign: `maddubs` adds neighbouring products into 16 bits. With values in
    // -127..=127 a pair is at most 2 * 127 * 127 = 32,258, under the 32,767 where it would saturate.
    macro_rules! step {
        ($acc:ident, $at:expr) => {
            let va = _mm256_loadu_si256(pa.add($at) as *const __m256i);
            let vb = _mm256_loadu_si256(pb.add($at) as *const __m256i);
            let p = _mm256_maddubs_epi16(_mm256_abs_epi8(va), _mm256_sign_epi8(vb, va));
            $acc = _mm256_add_epi32($acc, _mm256_madd_epi16(p, ones));
        };
    }
    let mut i = 0;
    while i + 64 <= n {
        step!(s0, i);
        step!(s1, i + 32);
        i += 64;
    }
    while i + 32 <= n {
        step!(s0, i);
        i += 32;
    }
    let s = _mm256_add_epi32(s0, s1);
    let q = _mm_add_epi32(_mm256_castsi256_si128(s), _mm256_extracti128_si256(s, 1));
    let q = _mm_hadd_epi32(q, q);
    let q = _mm_hadd_epi32(q, q);
    let mut sum = _mm_cvtsi128_si32(q);
    while i < n {
        sum += *pa.add(i) as i32 * *pb.add(i) as i32;
        i += 1;
    }
    sum
}

/// The `k` rows of `codes` with the largest byte dot product with `qc`, best first (score as a float for `TopK`; the
/// integers involved are exact in an `f32` up to 16.7 million, which 1,024 dimensions of 127 * 127 stay under).
pub fn scan_i8(codes: &Codes, qc: &[i8], k: usize, threads: usize) -> Vec<(u32, f32)> {
    if codes.dims == 0 || qc.len() != codes.dims || k == 0 {
        return Vec::new();
    }
    split(codes.rows(), k, threads, |range, top| {
        for i in range {
            top.push(i as u32, dot_i8(codes.row(i), qc) as f32);
        }
    })
}

/// Two passes: the best `k * oversample` rows by the byte codes, then their exact scores from `data`; the best `k` of
/// those, best first. `q` at unit length. The scores are exact; a row is missed only if the codes ranked it below
/// the candidates.
pub fn search_i8(
    data: &[f32],
    codes: &Codes,
    q: &[f32],
    k: usize,
    oversample: usize,
    threads: usize,
) -> Vec<(u32, f32)> {
    let dims = codes.dims;
    if dims == 0 || q.len() != dims || data.len() != codes.bytes() {
        return Vec::new();
    }
    let first = scan_i8(
        codes,
        &codes.encode(q),
        k.saturating_mul(oversample.max(1)),
        threads,
    );
    rescore(data, dims, q, first.into_iter().map(|x| x.0), k)
}

fn rescore(
    data: &[f32],
    dims: usize,
    q: &[f32],
    rows: impl Iterator<Item = u32>,
    k: usize,
) -> Vec<(u32, f32)> {
    let mut top = TopK::new(k);
    for r in rows {
        let i = r as usize;
        top.push(r, dot(&data[i * dims..(i + 1) * dims], q));
    }
    top.into_sorted()
}

// ---------------------------------------------------------------------------------------------- one bit a dimension

/// Vectors as the signs of their components, 64 to a word.
pub struct Bits {
    pub dims: usize,
    words: usize,
    data: Vec<u64>,
}

fn sign_words(v: &[f32], out: &mut Vec<u64>) {
    for chunk in v.chunks(64) {
        let mut w = 0u64;
        for (b, x) in chunk.iter().enumerate() {
            if *x > 0.0 {
                w |= 1 << b;
            }
        }
        out.push(w);
    }
}

impl Bits {
    pub fn build(data: &[f32], dims: usize) -> Bits {
        let words = dims.div_ceil(64);
        let mut out = Vec::with_capacity(data.len().checked_div(dims).unwrap_or(0) * words);
        if dims > 0 {
            for row in data.chunks_exact(dims) {
                sign_words(row, &mut out);
            }
        }
        Bits {
            dims,
            words,
            data: out,
        }
    }

    pub fn rows(&self) -> usize {
        self.data.len().checked_div(self.words).unwrap_or(0)
    }

    pub fn bytes(&self) -> usize {
        self.data.len() * 8
    }

    pub fn encode(&self, q: &[f32]) -> Vec<u64> {
        let mut out = Vec::with_capacity(self.words);
        sign_words(q, &mut out);
        out
    }
}

/// Bits that differ between two sign vectors.
pub fn hamming(a: &[u64], b: &[u64]) -> u32 {
    #[cfg(target_arch = "x86_64")]
    {
        static FAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *FAST.get_or_init(|| is_x86_feature_detected!("popcnt")) {
            // SAFETY: POPCNT was detected; the function body is safe code compiled with that instruction allowed.
            return unsafe { hamming_popcnt(a, b) };
        }
    }
    hamming_portable(a, b)
}

pub fn hamming_portable(a: &[u64], b: &[u64]) -> u32 {
    a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "popcnt")]
unsafe fn hamming_popcnt(a: &[u64], b: &[u64]) -> u32 {
    a.iter().zip(b).map(|(x, y)| (x ^ y).count_ones()).sum()
}

/// Two passes with the sign bits first: the `k * oversample` rows nearest in Hamming distance, then their exact scores.
pub fn search_bits(
    data: &[f32],
    bits: &Bits,
    q: &[f32],
    k: usize,
    oversample: usize,
    threads: usize,
) -> Vec<(u32, f32)> {
    let dims = bits.dims;
    if dims == 0 || q.len() != dims || data.len() != bits.rows() * dims || k == 0 {
        return Vec::new();
    }
    let qb = bits.encode(q);
    let w = bits.words;
    let first = split(
        bits.rows(),
        k.saturating_mul(oversample.max(1)),
        threads,
        |range, top| {
            for i in range {
                let d = hamming(&bits.data[i * w..(i + 1) * w], &qb);
                top.push(i as u32, -(d as f32));
            }
        },
    );
    rescore(data, dims, q, first.into_iter().map(|x| x.0), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn unit(&mut self) -> f32 {
            (self.next() % 20_001) as f32 / 10_000.0 - 1.0
        }
    }

    fn rows(seed: u64, n: usize, dims: usize) -> Vec<f32> {
        let mut r = Rng(seed);
        let mut data: Vec<f32> = (0..n * dims).map(|_| r.unit()).collect();
        for row in data.chunks_exact_mut(dims) {
            let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
            row.iter_mut().for_each(|x| *x /= norm);
        }
        data
    }

    fn brute(data: &[f32], dims: usize, q: &[f32], k: usize) -> Vec<(u32, f32)> {
        let mut v: Vec<(u32, f32)> = data
            .chunks_exact(dims)
            .enumerate()
            .map(|(i, r)| (i as u32, dot(r, q)))
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(k);
        v
    }

    /// The heap returns what a full sort returns, ties by the lower row, and never keeps a score that is not a number.
    #[test]
    fn the_best_k_are_those_of_a_full_sort() {
        let mut r = Rng(7);
        let scores: Vec<f32> = (0..1000).map(|_| (r.next() % 50) as f32).collect();
        for k in [0usize, 1, 3, 50, 999, 1000, 5000] {
            let mut top = TopK::new(k);
            for (i, s) in scores.iter().enumerate() {
                top.push(i as u32, *s);
            }
            let mut want: Vec<(u32, f32)> = scores
                .iter()
                .enumerate()
                .map(|(i, s)| (i as u32, *s))
                .collect();
            want.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            want.truncate(k);
            assert_eq!(top.into_sorted(), want, "k={k}");
        }
        let mut top = TopK::new(3);
        for (i, s) in [
            f32::NAN,
            1.0,
            f32::NEG_INFINITY,
            -f32::NAN,
            0.5,
            f32::INFINITY,
        ]
        .iter()
        .enumerate()
        {
            top.push(i as u32, *s);
        }
        assert_eq!(
            top.into_sorted(),
            vec![(5, f32::INFINITY), (1, 1.0), (4, 0.5)]
        );
    }

    /// The exact scan gives the same rows and the same bits of score on one thread and on several, for widths that
    /// are and are not multiples of 8 and for row counts that do not divide evenly.
    #[test]
    fn the_exact_scan_is_the_same_on_any_number_of_threads() {
        for (n, dims) in [(0usize, 16usize), (1, 16), (7, 37), (257, 64), (1001, 33)] {
            let data = rows(3 + n as u64, n, dims);
            let q = rows(99, 1, dims);
            let want = brute(&data, dims, &q, 10);
            for threads in [1usize, 2, 3, 4, 9] {
                let got = scan_f32(&data, dims, &q, 10, threads);
                assert_eq!(got.len(), want.len());
                for (g, w) in got.iter().zip(&want) {
                    assert_eq!(g.0, w.0, "n={n} dims={dims} threads={threads}");
                    assert_eq!(g.1.to_bits(), w.1.to_bits());
                }
            }
        }
        // A query of the wrong width, no dimensions or k = 0 find nothing.
        let data = rows(1, 4, 8);
        assert!(scan_f32(&data, 8, &[1.0; 7], 3, 1).is_empty());
        assert!(scan_f32(&data, 0, &[], 3, 1).is_empty());
        assert!(scan_f32(&data, 8, &[1.0; 8], 0, 2).is_empty());
    }

    /// A zero row scores 0 and a row holding a value that is not a number is left out, not ranked first.
    #[test]
    fn zero_and_nan_rows_do_not_win() {
        let dims = 8;
        let mut data = rows(5, 4, dims);
        data[dims..2 * dims].fill(0.0);
        data[2 * dims] = f32::NAN;
        let q = data[3 * dims..4 * dims].to_vec();
        let got = scan_f32(&data, dims, &q, 4, 1);
        assert_eq!(got[0].0, 3);
        assert!(got.iter().all(|x| x.0 != 2), "the NaN row is left out");
        assert!(got.iter().any(|x| x.0 == 1 && x.1 == 0.0));
        let codes = Codes::build(&data, dims);
        assert!(codes.row(1).iter().all(|c| *c == 0));
        assert_eq!(codes.row(2)[0], 0, "NaN becomes 0 in the code");
        assert_eq!(search_i8(&data, &codes, &q, 1, 4, 1)[0].0, 3);
    }

    /// The AVX2 byte kernel equals the scalar sum exactly, on every length (the 64, 32 and remainder paths) and at the
    /// extreme values.
    #[test]
    fn the_fast_byte_dot_equals_the_portable_one() {
        let mut r = Rng(11);
        for n in [
            0usize, 1, 7, 8, 31, 32, 33, 63, 64, 65, 96, 127, 384, 1000, 1024,
        ] {
            let a: Vec<i8> = (0..n)
                .map(|_| (r.next() % 255) as i32 - 127)
                .map(|x| x as i8)
                .collect();
            let b: Vec<i8> = (0..n)
                .map(|_| (r.next() % 255) as i32 - 127)
                .map(|x| x as i8)
                .collect();
            assert_eq!(dot_i8(&a, &b), dot_i8_portable(&a, &b), "n={n}");
        }
        for (x, y) in [
            (127i8, 127i8),
            (-127, 127),
            (-127, -127),
            (0, -127),
            (127, 0),
        ] {
            let (a, b) = (vec![x; 1024], vec![y; 1024]);
            assert_eq!(dot_i8(&a, &b), x as i32 * y as i32 * 1024);
        }
        // Slices of different lengths: the shorter decides.
        assert_eq!(dot_i8(&[1; 70], &[2; 40]), 80);
    }

    #[test]
    fn codes_never_hold_minus_128_and_follow_the_sign() {
        let data = [
            -10.0f32,
            -1.0,
            -0.001,
            0.0,
            0.001,
            1.0,
            10.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        let codes = Codes::build(&data, 9);
        assert!(codes.row(0).iter().all(|c| *c >= -127));
        assert!(codes.row(0)[0] < 0 && codes.row(0)[6] > 0);
        assert_eq!(codes.row(0)[3], 0);
        assert_eq!(Codes::build(&[], 4).rows(), 0);
        assert_eq!(Codes::build(&[0.0; 8], 4).scale, 1.0);
    }

    #[test]
    fn hamming_agrees_with_the_portable_count() {
        let mut r = Rng(5);
        for n in [0usize, 1, 2, 16, 17] {
            let a: Vec<u64> = (0..n).map(|_| r.next()).collect();
            let b: Vec<u64> = (0..n).map(|_| r.next()).collect();
            assert_eq!(hamming(&a, &b), hamming_portable(&a, &b));
        }
        let bits = Bits::build(&[1.0, -1.0, 0.0, 2.0, -3.0, 1.0], 3);
        assert_eq!(bits.rows(), 2);
        assert_eq!(bits.encode(&[1.0, -1.0, 0.0]), vec![0b001]);
    }

    /// With every row a candidate the two-pass searches are the exact scan; with few candidates their scores are
    /// still exact scores of the rows they return.
    #[test]
    fn two_pass_searches_return_exact_scores() {
        let (n, dims, k) = (600usize, 70usize, 10usize);
        let data = rows(21, n, dims);
        let codes = Codes::build(&data, dims);
        let bits = Bits::build(&data, dims);
        for qs in [1u64, 2, 3] {
            let q = rows(1000 + qs, 1, dims);
            let want = brute(&data, dims, &q, k);
            for threads in [1usize, 3] {
                assert_eq!(search_i8(&data, &codes, &q, k, n, threads), want);
                assert_eq!(search_bits(&data, &bits, &q, k, n, threads), want);
            }
            for got in [
                search_i8(&data, &codes, &q, k, 4, 2),
                search_bits(&data, &bits, &q, k, 4, 2),
            ] {
                assert_eq!(got.len(), k);
                for (row, s) in &got {
                    let i = *row as usize;
                    assert_eq!(
                        s.to_bits(),
                        dot(&data[i * dims..(i + 1) * dims], &q).to_bits()
                    );
                }
                assert!(got.windows(2).all(|w| w[0].1 >= w[1].1));
            }
            // The byte code keeps the order of well-separated rows: the true first is found with 4x candidates.
            assert_eq!(search_i8(&data, &codes, &q, 1, 4, 1)[0].0, want[0].0);
        }
        // Mismatched inputs find nothing rather than reading out of bounds.
        assert!(search_i8(&data[..dims], &codes, &rows(1, 1, dims), 3, 4, 1).is_empty());
        assert!(search_i8(&data, &codes, &[0.0; 3], 3, 4, 1).is_empty());
        assert!(search_bits(&data[..dims], &bits, &rows(1, 1, dims), 3, 4, 1).is_empty());
    }
}
