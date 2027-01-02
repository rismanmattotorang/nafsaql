// nafs-aql: Phase 49.
//! AVX-512 kernels for the two k-quants and Q8_0.
//!
//! Each holds the same eight integer lanes as its AVX2 twin in `simd.rs` and ends in the same float folding, so the
//! two tiers give the same bits and a conversation does not change when it moves between machines. The gain is in
//! width (64 weights per instruction) and in `VPDPWSSD`, which multiplies, pairs and accumulates in one instruction
//! where AVX2 needs `VPMADDWD` and an add. `VPDPBUSD` is not used for the k-quants: their sub-blocks each have a scale,
//! and multiplying 32-bit lanes by it costs more than the widening saves.

#![cfg(target_arch = "x86_64")]

use crate::panel::Acts;
use crate::quant::QuantAct;
use crate::simd::{
    f16_at, hsum_ps, prefetch_ahead, prefetch_distance, q4k_fold, q4k_mins16, row_prefetch,
    tile_of, TILE,
};
use std::arch::x86_64::*;

/// Sixteen lanes to the eight of the AVX2 kernels, which add the same two halves.
#[inline(always)]
unsafe fn halves(v: __m512i) -> __m256i {
    _mm256_add_epi32(_mm512_castsi512_si256(v), _mm512_extracti64x4_epi64::<1>(v))
}

/// Word indices: `per` consecutive lanes take one scale, starting at scale `64 / (2·per) · i` for entry `i`.
const fn scale_index(per: usize) -> [[u16; 32]; 4] {
    let mut t = [[0u16; 32]; 4];
    let mut i = 0;
    while i < 4 {
        let mut l = 0;
        while l < 32 {
            t[i][l] = (i * (32 / per) + l / per) as u16;
            l += 1;
        }
        i += 1;
    }
    t
}
static Q4K_INDEX: [[u16; 32]; 4] = scale_index(16);
static Q6K_INDEX: [[u16; 32]; 4] = scale_index(8);

/// The scaled integer sums of one 256-weight block for `T` activations.
#[inline(always)]
unsafe fn block<const T: usize>(
    codes: &[__m512i; 4],
    scales: &[__m512i; 4],
    q: &[*const i8; TILE],
) -> [__m512i; 4] {
    let mut sum = [_mm512_setzero_si512(); 4];
    for j in 0..4 {
        for t in 0..T {
            let q = _mm512_loadu_si512(q[t].add(j * 64) as *const __m512i);
            let p = _mm512_maddubs_epi16(codes[j], q);
            sum[t] = _mm512_dpwssd_epi32(sum[t], p, scales[j]);
        }
    }
    sum
}

macro_rules! tiles {
    ($codes:expr, $scales:expr, $acts:expr, $n:expr, $sb:expr, |$t:ident, $sum:ident, $bs:ident, $dk:ident| $fold:expr) => {{
        let n = $n;
        let mut at = 0;
        while at < n {
            let w = (n - at).min(TILE);
            let (q, bs, dk) = tile_of($acts, at, w, $sb);
            let sums = match w {
                4 => block::<4>($codes, $scales, &q),
                3 => block::<3>($codes, $scales, &q),
                2 => block::<2>($codes, $scales, &q),
                _ => block::<1>($codes, $scales, &q),
            };
            for u in 0..w {
                let $t = at + u;
                let $sum = halves(sums[u]);
                let ($bs, $dk) = (bs[u], dk[u]);
                $fold;
            }
            at += w;
        }
    }};
}

/// Q4_K: one weight row against up to `CAP` activations, decoded once for all of them.
///
/// # Safety
/// The AVX-512 tier must be active, and as `simd::k_quant_rows`.
#[target_feature(enable = "avx2,fma,f16c,avx512f,avx512bw,avx512vl,avx512vnni")]
pub unsafe fn q4_k<A: Acts + ?Sized, const CAP: usize>(
    w: &[u8],
    rb: usize,
    rows: usize,
    acts: &A,
    n: usize,
    out: &mut [f32],
) {
    let pf = row_prefetch(rows, rb);
    let low = _mm512_set1_epi8(0x0F);
    let shift = _mm512_setr_epi64(0, 0, 0, 0, 4, 4, 4, 4);
    let idx = Q4K_INDEX.as_ptr() as *const __m512i;
    let mut acc = [_mm256_setzero_ps(); CAP];
    for i in 0..rb / 144 * rows {
        let (sb, r) = (i / rows, i % rows);
        let blk = &w[r * rb + sb * 144..][..144];
        let acc = &mut acc[r * n..(r + 1) * n];
        prefetch_ahead(blk.as_ptr(), pf, 3);
        let dv = _mm256_set1_ps(f16_at(blk, 0));
        let dminv = _mm256_set1_ps(f16_at(blk, 2));
        let sm = crate::quant::unpack_q4k_scales(&blk[4..16]);
        let mins16 = q4k_mins16(&sm[8..16]);
        let sc = _mm512_castsi256_si512(_mm256_cvtepu8_epi16(_mm_loadu_si128(
            sm.as_ptr() as *const __m128i
        )));
        let qs = blk.as_ptr().add(16);
        // Thirty-two bytes hold two sub-blocks: low nibbles in the low half, high nibbles in the high half, which is
        // the order the activation has them in.
        let c = |j: usize| {
            let raw = _mm512_broadcast_i64x4(_mm256_loadu_si256(qs.add(32 * j) as *const __m256i));
            _mm512_and_si512(_mm512_srlv_epi64(raw, shift), low)
        };
        let s = |j: usize| _mm512_permutexvar_epi16(_mm512_loadu_si512(idx.add(j)), sc);
        let codes = [c(0), c(1), c(2), c(3)];
        let scales = [s(0), s(1), s(2), s(3)];
        tiles!(&codes, &scales, acts, n, sb, |t, sum, bs, dk| {
            acc[t] = q4k_fold(acc[t], sum, mins16, bs, dv, dminv, dk)
        });
    }
    for (o, a) in out.iter_mut().zip(&acc).take(rows * n) {
        *o = hsum_ps(*a);
    }
}

/// Q6_K, as [`q4_k`].
///
/// # Safety
/// As [`q4_k`], for Q6_K rows.
#[target_feature(enable = "avx2,fma,f16c,avx512f,avx512bw,avx512vl,avx512vnni")]
pub unsafe fn q6_k<A: Acts + ?Sized, const CAP: usize>(
    w: &[u8],
    rb: usize,
    rows: usize,
    acts: &A,
    n: usize,
    out: &mut [f32],
) {
    let pf = row_prefetch(rows, rb);
    let (low, two) = (_mm512_set1_epi8(0x0F), _mm512_set1_epi8(0x03));
    let first = _mm512_setr_epi64(0, 0, 0, 0, 2, 2, 2, 2);
    let second = _mm512_setr_epi64(4, 4, 4, 4, 6, 6, 6, 6);
    let idx = Q6K_INDEX.as_ptr() as *const __m512i;
    let mut acc = [_mm256_setzero_ps(); CAP];
    for i in 0..rb / 210 * rows {
        let (sb, r) = (i / rows, i % rows);
        let blk = &w[r * rb + sb * 210..][..210];
        let acc = &mut acc[r * n..(r + 1) * n];
        prefetch_ahead(blk.as_ptr(), pf, 4);
        let d = f16_at(blk, 208);
        let sc16 = _mm256_cvtepi8_epi16(_mm_loadu_si128(blk.as_ptr().add(192) as *const __m128i));
        let sc = _mm512_castsi256_si512(sc16);
        // Entry 2c takes groups 0 and 1 of half c, entry 2c + 1 groups 2 and 3.
        let c = |i: usize| {
            let (c, g) = (i / 2, i % 2);
            let ql = _mm512_loadu_si512(blk.as_ptr().add(c * 64) as *const __m512i);
            let qh = _mm512_broadcast_i64x4(_mm256_loadu_si256(
                blk.as_ptr().add(128 + c * 32) as *const __m256i
            ));
            let (nib, sh) = if g == 0 {
                (ql, first)
            } else {
                (_mm512_srli_epi16::<4>(ql), second)
            };
            let high = _mm512_and_si512(_mm512_srlv_epi64(qh, sh), two);
            _mm512_or_si512(_mm512_and_si512(nib, low), _mm512_slli_epi16::<4>(high))
        };
        let s = |i: usize| _mm512_permutexvar_epi16(_mm512_loadu_si512(idx.add(i)), sc);
        let codes = [c(0), c(1), c(2), c(3)];
        let scales = [s(0), s(1), s(2), s(3)];
        tiles!(&codes, &scales, acts, n, sb, |t, sum, bs, dk| {
            let bs = _mm256_loadu_si256(bs as *const __m256i);
            let off = _mm256_slli_epi32::<5>(_mm256_madd_epi16(sc16, bs));
            let v = _mm256_cvtepi32_ps(_mm256_sub_epi32(sum, off));
            acc[t] = _mm256_fmadd_ps(v, _mm256_set1_ps(d * dk), acc[t])
        });
    }
    for (o, a) in out.iter_mut().zip(&acc).take(rows * n) {
        *o = hsum_ps(*a);
    }
}

/// Q8_0 against `T` activations: the AVX2 kernel with `VPDPBUSD` in place of its two multiply-adds.
///
/// # Safety
/// As [`q4_k`], for Q8_0 rows and exactly `T` activations.
#[target_feature(enable = "avx2,fma,f16c,avx512f,avx512bw,avx512vl,avx512vnni")]
pub unsafe fn q8_0<const T: usize>(w: &[u8], acts: &[QuantAct], out: &mut [f32]) {
    let pf = prefetch_distance();
    let mut acc = [_mm256_setzero_ps(); T];
    for (b, blk) in w.chunks_exact(34).enumerate() {
        prefetch_ahead(blk.as_ptr(), pf, 1);
        let wq = _mm256_loadu_si256(blk.as_ptr().add(2) as *const __m256i);
        let absw = _mm256_sign_epi8(wq, wq);
        let dw = f16_at(blk, 0);
        for t in 0..T {
            let a = &acts[t];
            let q = _mm256_loadu_si256(a.q.as_ptr().add(b * 32) as *const __m256i);
            let s = _mm256_dpbusd_epi32(_mm256_setzero_si256(), absw, _mm256_sign_epi8(q, wq));
            acc[t] = _mm256_fmadd_ps(_mm256_cvtepi32_ps(s), _mm256_set1_ps(dw * a.d[b]), acc[t]);
        }
    }
    for t in 0..T {
        out[t] = hsum_ps(acc[t]);
    }
}
