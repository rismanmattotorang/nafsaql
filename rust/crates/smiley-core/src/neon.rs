// nafs-aql: Phase 49. The engine ran its scalar code on ARM until here.
//! NEON kernels for aarch64 (Apple Silicon, ARM Linux).
//!
//! The scalar code in `quant.rs`, `attn.rs`, `kv.rs` and `vmath.rs` is the specification; `tests/simd.rs` holds these
//! against it, and `isa::check` does so again when the engine starts. The integer parts are exact and each block's
//! float expression is the scalar one, so a weight row gives the scalar path's bits.
//!
//! FEAT_DotProd is used when the CPU has it (Apple M1 and later, Cortex-A76 and later). The plain form widens through
//! 16 bits and reaches the same integers.
#![cfg(target_arch = "aarch64")]

use crate::gguf::{f16, Format};
use crate::panel::Acts;
use crate::quant::QuantAct;
use std::arch::aarch64::*;

/// Widest batch of one call; `model::MAX_BATCH` must not exceed it.
const MAX_WIDE: usize = 128;

/// `acc` plus the sums of four adjacent products.
#[inline]
#[target_feature(enable = "neon,dotprod")]
unsafe fn sdot(acc: int32x4_t, a: int8x16_t, b: int8x16_t) -> int32x4_t {
    // `vdotq_s32` is not stable in Rust 1.96 (issue 117224); this is the one instruction it stands for.
    let mut r = acc;
    std::arch::asm!("sdot {r:v}.4s, {a:v}.16b, {b:v}.16b", r = inout(vreg) r, a = in(vreg) a, b = in(vreg) b,
        options(pure, nomem, nostack, preserves_flags));
    r
}

/// The same total (in other lanes) without FEAT_DotProd. |a| ≤ 128 and |b| ≤ 127, so a product fits in 16 bits.
#[inline]
#[target_feature(enable = "neon")]
unsafe fn widening_dot(acc: int32x4_t, a: int8x16_t, b: int8x16_t) -> int32x4_t {
    let lo = vmull_s8(vget_low_s8(a), vget_low_s8(b));
    let hi = vmull_high_s8(a, b);
    vpadalq_s16(vpadalq_s16(acc, lo), hi)
}

#[inline(always)]
fn half(b: &[u8], at: usize) -> f32 {
    f16(u16::from_le_bytes([b[at], b[at + 1]]))
}

macro_rules! kernels {
    ($module:ident, $feat:literal, $dot:ident) => {
        mod $module {
            use super::*;

            #[target_feature(enable = $feat)]
            pub unsafe fn q4_k<A: Acts + ?Sized, const CAP: usize>(
                w: &[u8],
                rb: usize,
                rows: usize,
                acts: &A,
                n: usize,
                out: &mut [f32],
            ) {
                let m = vdupq_n_u8(0x0F);
                let mut acc = [0.0f32; CAP];
                let z8 = vdupq_n_s8(0);
                for i in 0..rb / 144 * rows {
                    let (sb, r) = (i / rows, i % rows);
                    let blk = &w[r * rb + sb * 144..][..144];
                    let acc = &mut acc[r * n..(r + 1) * n];
                    let (d, dmin) = (half(blk, 0), half(blk, 2));
                    let sm = crate::quant::unpack_q4k_scales(&blk[4..16]);
                    let mins = vreinterpretq_s16_u16(vmovl_u8(vld1_u8(sm.as_ptr().add(8))));
                    let p = blk.as_ptr().add(16);
                    // The 128 code bytes as four quarters of (low, low, high, high): one weight row decoded once for
                    // every activation.
                    let mut c = [[z8; 4]; 4];
                    for (j, c) in c.iter_mut().enumerate() {
                        let r0 = vld1q_u8(p.add(32 * j));
                        let r1 = vld1q_u8(p.add(32 * j + 16));
                        c[0] = vreinterpretq_s8_u8(vandq_u8(r0, m));
                        c[1] = vreinterpretq_s8_u8(vandq_u8(r1, m));
                        c[2] = vreinterpretq_s8_u8(vshrq_n_u8::<4>(r0));
                        c[3] = vreinterpretq_s8_u8(vshrq_n_u8::<4>(r1));
                    }
                    for (t, acc) in acc.iter_mut().enumerate() {
                        let (q, bs, dk) = acts.block(t, sb);
                        let z = vdupq_n_s32(0);
                        let mut sum = z;
                        for (j, c) in c.iter().enumerate() {
                            let q = q.add(64 * j);
                            let lo = $dot($dot(z, c[0], vld1q_s8(q)), c[1], vld1q_s8(q.add(16)));
                            let hi = $dot(
                                $dot(z, c[2], vld1q_s8(q.add(32))),
                                c[3],
                                vld1q_s8(q.add(48)),
                            );
                            sum = vmlaq_n_s32(sum, lo, sm[2 * j] as i32);
                            sum = vmlaq_n_s32(sum, hi, sm[2 * j + 1] as i32);
                        }
                        // Two run sums make one 32-weight sum, at most 32·127: no overflow in 16 bits.
                        let pairs = vpaddq_s16(vld1q_s16(bs), vld1q_s16(bs.add(8)));
                        let min = vmlal_high_s16(
                            vmull_s16(vget_low_s16(pairs), vget_low_s16(mins)),
                            pairs,
                            mins,
                        );
                        *acc += dk * (d * vaddvq_s32(sum) as f32 - dmin * vaddvq_s32(min) as f32);
                    }
                }
                out[..rows * n].copy_from_slice(&acc[..rows * n]);
            }

            #[target_feature(enable = $feat)]
            pub unsafe fn q6_k<A: Acts + ?Sized, const CAP: usize>(
                w: &[u8],
                rb: usize,
                rows: usize,
                acts: &A,
                n: usize,
                out: &mut [f32],
            ) {
                let (m4, m2) = (vdupq_n_u8(0x0F), vdupq_n_u8(3));
                let mut acc = [0.0f32; CAP];
                let z8 = vdupq_n_s8(0);
                for i in 0..rb / 210 * rows {
                    let (sb, r) = (i / rows, i % rows);
                    let blk = &w[r * rb + sb * 210..][..210];
                    let acc = &mut acc[r * n..(r + 1) * n];
                    let d = half(blk, 208);
                    let p = blk.as_ptr();
                    let sc8 = vld1q_s8(p.add(192) as *const i8);
                    let (sc_lo, sc_hi) = (vmovl_s8(vget_low_s8(sc8)), vmovl_high_s8(sc8));
                    let mut scale = [0i8; 16];
                    vst1q_s8(scale.as_mut_ptr(), sc8);
                    // Sixteen runs of sixteen codes in activation order. A code is 0..=63, so it is the same number
                    // read as signed.
                    let mut codes = [z8; 16];
                    for c in 0..2 {
                        for hf in 0..2 {
                            let a0 = vld1q_u8(p.add(c * 64 + hf * 16));
                            let a1 = vld1q_u8(p.add(c * 64 + 32 + hf * 16));
                            let qh = vld1q_u8(p.add(128 + c * 32 + hf * 16));
                            let bits = |v: uint8x16_t| vshlq_n_u8::<4>(vandq_u8(v, m2));
                            let at = c * 8 + hf;
                            codes[at] = vreinterpretq_s8_u8(vorrq_u8(vandq_u8(a0, m4), bits(qh)));
                            codes[at + 2] = vreinterpretq_s8_u8(vorrq_u8(
                                vandq_u8(a1, m4),
                                bits(vshrq_n_u8::<2>(qh)),
                            ));
                            codes[at + 4] = vreinterpretq_s8_u8(vorrq_u8(
                                vshrq_n_u8::<4>(a0),
                                bits(vshrq_n_u8::<4>(qh)),
                            ));
                            codes[at + 6] = vreinterpretq_s8_u8(vorrq_u8(
                                vshrq_n_u8::<4>(a1),
                                bits(vshrq_n_u8::<6>(qh)),
                            ));
                        }
                    }
                    for (t, acc) in acc.iter_mut().enumerate() {
                        let (q, bs, dk) = acts.block(t, sb);
                        let mut sum = vdupq_n_s32(0);
                        for r in 0..16 {
                            let x = $dot(vdupq_n_s32(0), codes[r], vld1q_s8(q.add(16 * r)));
                            sum = vmlaq_n_s32(sum, x, scale[r] as i32);
                        }
                        // The offset of 32 on every code, taken off as 32·Σ scale·(run sum).
                        let (b0, b1) = (vld1q_s16(bs), vld1q_s16(bs.add(8)));
                        let mut off = vmull_s16(vget_low_s16(b0), vget_low_s16(sc_lo));
                        off = vmlal_high_s16(off, b0, sc_lo);
                        off = vmlal_s16(off, vget_low_s16(b1), vget_low_s16(sc_hi));
                        off = vmlal_high_s16(off, b1, sc_hi);
                        let sum = vsubq_s32(sum, vshlq_n_s32::<5>(off));
                        *acc += d * dk * vaddvq_s32(sum) as f32;
                    }
                }
                out[..rows * n].copy_from_slice(&acc[..rows * n]);
            }

            #[target_feature(enable = $feat)]
            pub unsafe fn q8_0(w: &[u8], acts: &[QuantAct], out: &mut [f32]) {
                let mut acc = [0.0f32; MAX_WIDE];
                for (b, blk) in w.chunks_exact(34).enumerate() {
                    let d = half(blk, 0);
                    let p = blk.as_ptr().add(2) as *const i8;
                    let (w0, w1) = (vld1q_s8(p), vld1q_s8(p.add(16)));
                    for (t, a) in acts.iter().enumerate() {
                        let q = a.q.as_ptr().add(b * 32);
                        let s = $dot(vdupq_n_s32(0), w0, vld1q_s8(q));
                        let s = vaddvq_s32($dot(s, w1, vld1q_s8(q.add(16))));
                        acc[t] += d * a.d[b] * s as f32;
                    }
                }
                out[..acts.len()].copy_from_slice(&acc[..acts.len()]);
            }

            #[target_feature(enable = $feat)]
            pub unsafe fn q5_0(w: &[u8], acts: &[QuantAct], out: &mut [f32]) {
                const BIT: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
                let (m, off) = (vdupq_n_u8(0x0F), vdupq_n_s8(16));
                let (bit, high) = (vld1q_u8(BIT.as_ptr()), vdupq_n_u8(0x10));
                let mut acc = [0.0f32; MAX_WIDE];
                for (b, blk) in w.chunks_exact(22).enumerate() {
                    let d = half(blk, 0);
                    let qs = vld1q_u8(blk.as_ptr().add(6));
                    // Bit `i` of a byte pair, spread to byte `i` as 0x10 or 0.
                    let fifth = |lo: u8, hi: u8| {
                        let v = vcombine_u8(vdup_n_u8(lo), vdup_n_u8(hi));
                        vandq_u8(vtstq_u8(v, bit), high)
                    };
                    // The offset comes off in the codes: -16..=15, exact in 8 bits.
                    let w0 = vsubq_s8(
                        vreinterpretq_s8_u8(vorrq_u8(vandq_u8(qs, m), fifth(blk[2], blk[3]))),
                        off,
                    );
                    let w1 = vsubq_s8(
                        vreinterpretq_s8_u8(vorrq_u8(vshrq_n_u8::<4>(qs), fifth(blk[4], blk[5]))),
                        off,
                    );
                    for (t, a) in acts.iter().enumerate() {
                        let q = a.q.as_ptr().add(b * 32);
                        let s = $dot(vdupq_n_s32(0), w0, vld1q_s8(q));
                        let s = vaddvq_s32($dot(s, w1, vld1q_s8(q.add(16))));
                        acc[t] += d * a.d[b] * s as f32;
                    }
                }
                out[..acts.len()].copy_from_slice(&acc[..acts.len()]);
            }
        }
    };
}
kernels!(dp, "neon,dotprod", sdot);
kernels!(wide, "neon", widening_dot);

/// As `simd::k_quant_rows`, with the tier in use.
///
/// # Safety
/// As `simd::k_quant_rows`.
pub(crate) unsafe fn k_quant_rows<A: Acts + ?Sized, const CAP: usize>(
    fmt: Format,
    w: &[u8],
    rb: usize,
    rows: usize,
    acts: &A,
    n: usize,
    out: &mut [f32],
) {
    let dotprod = crate::isa::active() == crate::isa::Tier::NeonDotprod;
    k_quant_rows_in::<A, CAP>(dotprod, fmt, w, rb, rows, acts, n, out)
}

#[allow(clippy::too_many_arguments)]
unsafe fn k_quant_rows_in<A: Acts + ?Sized, const CAP: usize>(
    dotprod: bool,
    fmt: Format,
    w: &[u8],
    rb: usize,
    rows: usize,
    acts: &A,
    n: usize,
    out: &mut [f32],
) {
    debug_assert!(rows * n <= CAP && out.len() >= rows * n);
    match (fmt, dotprod) {
        (Format::Q4_K, true) => dp::q4_k::<A, CAP>(w, rb, rows, acts, n, out),
        (Format::Q4_K, false) => wide::q4_k::<A, CAP>(w, rb, rows, acts, n, out),
        (_, true) => dp::q6_k::<A, CAP>(w, rb, rows, acts, n, out),
        (_, false) => wide::q6_k::<A, CAP>(w, rb, rows, acts, n, out),
    }
}

/// One weight row against `acts.len()` activations, writing `out[t]` for each.
///
/// # Safety
/// NEON must be available, and FEAT_DotProd when `dotprod` is set. `w` must be exactly `row_bytes(fmt, a.n)` long for
/// every activation `a`.
pub unsafe fn dot_batch(dotprod: bool, fmt: Format, w: &[u8], acts: &[QuantAct], out: &mut [f32]) {
    assert!(out.len() >= acts.len());
    if matches!(fmt, Format::Q4_K | Format::Q6_K) {
        assert!(
            acts.iter().all(|a| !a.qk.is_empty()),
            "a k-quant row needs a multiple-of-256 activation"
        );
    }
    for (acts, out) in acts.chunks(MAX_WIDE).zip(out.chunks_mut(MAX_WIDE)) {
        match (fmt, dotprod) {
            (Format::Q4_K | Format::Q6_K, _) => {
                k_quant_rows_in::<_, MAX_WIDE>(dotprod, fmt, w, w.len(), 1, acts, acts.len(), out)
            }
            (Format::Q5_0, true) => dp::q5_0(w, acts, out),
            (Format::Q5_0, false) => wide::q5_0(w, acts, out),
            (Format::Q8_0, true) => dp::q8_0(w, acts, out),
            (Format::Q8_0, false) => wide::q8_0(w, acts, out),
            (Format::F32 | Format::F16, _) => {
                for (o, a) in out.iter_mut().zip(acts) {
                    *o = crate::quant::dot_scalar(fmt, w, a);
                }
            }
        }
    }
}

/// `out[i] = clamp(round(x[i]·inv), ±127)` for 32 values, halves away from zero (what `vcvtaq` does).
///
/// # Safety
/// `x` must point at 32 readable floats and `out` at 32 writable bytes.
#[target_feature(enable = "neon")]
pub unsafe fn quantize32(x: *const f32, inv: f32, out: *mut i8) {
    let q = |i: usize| vqmovn_s32(vcvtaq_s32_f32(vmulq_n_f32(vld1q_f32(x.add(i)), inv)));
    for h in [0, 16] {
        let lo = vcombine_s16(q(h), q(h + 4));
        let hi = vcombine_s16(q(h + 8), q(h + 12));
        let v = vcombine_s8(vqmovn_s16(lo), vqmovn_s16(hi));
        vst1q_s8(out.add(h), vmaxq_s8(v, vdupq_n_s8(-127)));
    }
}

/// The largest `|x|`; the `nm` forms pass over a NaN as `f32::max` does.
///
/// # Safety
/// NEON must be available.
#[target_feature(enable = "neon")]
pub unsafe fn absmax(x: &[f32]) -> f32 {
    let mut m = vdupq_n_f32(0.0);
    let (whole, tail) = x.split_at(x.len() / 4 * 4);
    for c in whole.chunks_exact(4) {
        m = vmaxnmq_f32(m, vabsq_f32(vld1q_f32(c.as_ptr())));
    }
    tail.iter().fold(vmaxnmvq_f32(m), |r, v| r.max(v.abs()))
}

/// The largest element of `x`, which must hold at least four.
///
/// # Safety
/// NEON must be available.
#[target_feature(enable = "neon")]
pub unsafe fn max(x: &[f32]) -> f32 {
    let mut m = vdupq_n_f32(f32::NEG_INFINITY);
    let (whole, tail) = x.split_at(x.len() / 4 * 4);
    for c in whole.chunks_exact(4) {
        m = vmaxnmq_f32(m, vld1q_f32(c.as_ptr()));
    }
    tail.iter().fold(vmaxnmvq_f32(m), |r, &v| r.max(v))
}

/// `n` half-precision values widened to f32; `n` is a multiple of 4.
///
/// # Safety
/// FEAT_FP16 must be available; `src` holds `2n` bytes and `out` `n` floats.
#[target_feature(enable = "neon,fp16")]
pub unsafe fn decode_f16(src: *const u8, n: usize, out: *mut f32) {
    for i in (0..n).step_by(4) {
        let h = vreinterpret_f16_u16(vreinterpret_u16_u8(vld1_u8(src.add(2 * i))));
        vst1q_f32(out.add(i), vcvt_f32_f16(h));
    }
}

/// `n` floats to half precision, nearest even; `n` is a multiple of 4.
///
/// # Safety
/// FEAT_FP16 must be available; `x` holds `n` floats and `out` `2n` bytes.
#[target_feature(enable = "neon,fp16")]
pub unsafe fn encode_f16(x: *const f32, n: usize, out: *mut u8) {
    for i in (0..n).step_by(4) {
        let h = vcvt_f16_f32(vld1q_f32(x.add(i)));
        vst1_u8(out.add(2 * i), vreinterpret_u8_u16(vreinterpret_u16_f16(h)));
    }
}

/// `n` int8 codes times `scale`; `n` is a multiple of 8.
///
/// # Safety
/// `src` holds `n` bytes and `out` `n` floats.
#[target_feature(enable = "neon")]
pub unsafe fn decode_i8(src: *const i8, n: usize, scale: f32, out: *mut f32) {
    for i in (0..n).step_by(8) {
        let v = vmovl_s8(vld1_s8(src.add(i)));
        let lo = vcvtq_f32_s32(vmovl_s16(vget_low_s16(v)));
        let hi = vcvtq_f32_s32(vmovl_high_s16(v));
        vst1q_f32(out.add(i), vmulq_n_f32(lo, scale));
        vst1q_f32(out.add(i + 4), vmulq_n_f32(hi, scale));
    }
}

/// `s[j] = scale · q·k_j` for the first `vis` keys of a decoded tile; see `attn::scores`.
///
/// # Safety
/// `hd` is a multiple of 8, `q` holds `hd` floats, `kf` at least `vis·hd`, `s` at least `vis`.
#[target_feature(enable = "neon")]
pub unsafe fn scores(q: &[f32], kf: &[f32], vis: usize, hd: usize, scale: f32, s: &mut [f32]) {
    let (qp, kp) = (q.as_ptr(), kf.as_ptr());
    let z = vdupq_n_f32(0.0);
    let mut j = 0;
    while j + 4 <= vis {
        // Four keys, two accumulators each, and one pairwise reduction for all four.
        let mut a = [z; 8];
        for i in (0..hd).step_by(8) {
            let (q0, q1) = (vld1q_f32(qp.add(i)), vld1q_f32(qp.add(i + 4)));
            for u in 0..4 {
                let k = kp.add((j + u) * hd + i);
                a[2 * u] = vfmaq_f32(a[2 * u], q0, vld1q_f32(k));
                a[2 * u + 1] = vfmaq_f32(a[2 * u + 1], q1, vld1q_f32(k.add(4)));
            }
        }
        let t = |u: usize| vaddq_f32(a[2 * u], a[2 * u + 1]);
        let r = vpaddq_f32(vpaddq_f32(t(0), t(1)), vpaddq_f32(t(2), t(3)));
        vst1q_f32(s.as_mut_ptr().add(j), vmulq_n_f32(r, scale));
        j += 4;
    }
    while j < vis {
        let (mut a, mut b) = (z, z);
        for i in (0..hd).step_by(8) {
            let k = kp.add(j * hd + i);
            a = vfmaq_f32(a, vld1q_f32(qp.add(i)), vld1q_f32(k));
            b = vfmaq_f32(b, vld1q_f32(qp.add(i + 4)), vld1q_f32(k.add(4)));
        }
        s[j] = vaddvq_f32(vaddq_f32(a, b)) * scale;
        j += 1;
    }
}

/// `o = alpha·o + Σ_j p_j·v_j`; see `attn::mix`.
///
/// # Safety
/// `hd` is a multiple of 8, `o` holds `hd` floats and `vf` at least `p.len()·hd`.
#[target_feature(enable = "neon")]
pub unsafe fn mix(o: &mut [f32], alpha: f32, p: &[f32], vf: &[f32], hd: usize) {
    let (op, vp) = (o.as_mut_ptr(), vf.as_ptr());
    for d0 in (0..hd).step_by(32) {
        let lanes = (hd - d0).min(32) / 4;
        let mut acc = [vdupq_n_f32(0.0); 8];
        for (l, a) in acc.iter_mut().enumerate().take(lanes) {
            *a = vmulq_n_f32(vld1q_f32(op.add(d0 + l * 4)), alpha);
        }
        for (j, &w) in p.iter().enumerate() {
            let row = vp.add(j * hd + d0);
            for (l, a) in acc.iter_mut().enumerate().take(lanes) {
                *a = vfmaq_n_f32(*a, vld1q_f32(row.add(l * 4)), w);
            }
        }
        for (l, a) in acc.iter().enumerate().take(lanes) {
            vst1q_f32(op.add(d0 + l * 4), *a);
        }
    }
}

/// Four `exp`s at once: ggml's `ggml_v_expf`, the form `vmath::exp8` also transcribes.
#[inline]
#[target_feature(enable = "neon")]
unsafe fn exp4(x: float32x4_t) -> float32x4_t {
    let c = |b: u32| vdupq_n_f32(f32::from_bits(b));
    let r = c(0x4b40_0000);
    let z = vfmaq_f32(r, x, c(0x3fb8_aa3b));
    let n = vsubq_f32(z, r);
    let b = vfmsq_f32(vfmsq_f32(x, n, c(0x3f31_7200)), n, c(0x35bf_be8e));
    let e = vshlq_n_u32::<23>(vreinterpretq_u32_f32(z));
    let one = vreinterpretq_u32_f32(vdupq_n_f32(1.0));
    let k = vreinterpretq_f32_u32(vaddq_u32(e, one));
    let big = vcagtq_f32(n, vdupq_n_f32(126.0));
    let u = vmulq_f32(b, b);
    let hi = vfmaq_f32(c(0x3d2b_9f17), c(0x3c07_2010), b);
    let lo = vfmaq_f32(c(0x3eff_fedb), c(0x3e2a_af33), b);
    let j = vfmaq_f32(vmulq_f32(c(0x3f7f_fff6), b), vfmaq_f32(lo, hi, u), u);
    if vmaxvq_u32(big) == 0 {
        return vfmaq_f32(k, j, k);
    }
    let g = vandq_u32(vclezq_f32(n), vdupq_n_u32(0x8200_0000));
    let s1 = vreinterpretq_f32_u32(vaddq_u32(g, vdupq_n_u32(0x7f00_0000)));
    let s2 = vreinterpretq_f32_u32(vsubq_u32(e, g));
    let huge = vcagtq_f32(n, vdupq_n_f32(192.0));
    let far = vmulq_f32(vfmaq_f32(s2, s2, j), s1);
    vbslq_f32(
        huge,
        vmulq_f32(s1, s1),
        vbslq_f32(big, far, vfmaq_f32(k, k, j)),
    )
}

/// `x[i] = exp((x[i] − shift)·scale)` in place; returns the sum.
///
/// # Safety
/// NEON must be available.
#[target_feature(enable = "neon")]
pub unsafe fn exp_scaled_sum(x: &mut [f32], shift: f32, scale: f32) -> f64 {
    let s = vdupq_n_f32(shift);
    let mut sum = 0.0f64;
    let mut it = x.chunks_exact_mut(4);
    for c in &mut it {
        let v = exp4(vmulq_n_f32(vsubq_f32(vld1q_f32(c.as_ptr()), s), scale));
        vst1q_f32(c.as_mut_ptr(), v);
        sum += vaddvq_f32(v) as f64;
    }
    for v in it.into_remainder() {
        *v = ((*v - shift) * scale).exp();
        sum += *v as f64;
    }
    sum
}

/// `gate[i] = silu(gate[i])·up[i]` in place.
///
/// # Safety
/// NEON must be available; the slices have one length.
#[target_feature(enable = "neon")]
pub unsafe fn swiglu(gate: &mut [f32], up: &[f32]) {
    let one = vdupq_n_f32(1.0);
    let n = gate.len() / 4 * 4;
    for i in (0..n).step_by(4) {
        let x = vld1q_f32(gate.as_ptr().add(i));
        let silu = vdivq_f32(x, vaddq_f32(one, exp4(vnegq_f32(x))));
        vst1q_f32(
            gate.as_mut_ptr().add(i),
            vmulq_f32(silu, vld1q_f32(up.as_ptr().add(i))),
        );
    }
    for i in n..gate.len() {
        let g = gate[i];
        gate[i] = (g / (1.0 + (-g).exp())) * up[i];
    }
}
