// nafs-aql: Phase 49. Reading a prompt, blocked for the cache.
//! A wide batch against several weight rows at a time.
//!
//! Measured beside LiteRT-LM (`benchmarks/engines`), this engine wrote faster and read prompts more slowly. The
//! kernels were not the reason: `matmul` took one weight row against all 64 activations of a prompt chunk, about
//! 170 KB, so every activation came from the second-level cache again for every row. And the activations are separate
//! allocations of one size, so the same position of each tends to fall in the same few cache sets.
//!
//! Here the loops are turned round. The activations are copied once per product into a panel, all of them side by side
//! for each 256-value block, and up to [`ROWS`] weight rows go through one such block before the next: what the inner
//! loops touch fits the first-level cache. Each (row, activation) pair sees the operations it saw before, in the same
//! order, so the result has the same bits.

use crate::gguf::Format;
use crate::quant::QuantAct;

/// Activations side by side in a panel, and weight rows taken through a block together.
pub const ACTS: usize = 32;
pub const ROWS: usize = 8;

/// Where a k-quant kernel finds activation `t`'s 256-value block `sb`.
pub trait Acts {
    /// The block's codes (256), its sixteen run sums, and its scale.
    ///
    /// # Safety
    /// `t` and `sb` must be in bounds.
    unsafe fn block(&self, t: usize, sb: usize) -> (*const i8, *const i16, f32);
}

impl Acts for [QuantAct] {
    #[inline(always)]
    unsafe fn block(&self, t: usize, sb: usize) -> (*const i8, *const i16, f32) {
        let a = self.get_unchecked(t);
        let (q, b) = (a.qk.as_ptr(), a.bsums.as_ptr());
        (q.add(sb * 256), b.add(sb * 16), *a.dk.get_unchecked(sb))
    }
}

/// One 256-value block of `ACTS` activations.
#[repr(C, align(64))]
#[derive(Clone)]
pub struct Block {
    qk: [[i8; 256]; ACTS],
    bsums: [[i16; 16]; ACTS],
    dk: [f32; ACTS],
}

impl Acts for [Block] {
    #[inline(always)]
    unsafe fn block(&self, t: usize, sb: usize) -> (*const i8, *const i16, f32) {
        let b = self.get_unchecked(sb);
        let q = b.qk.as_ptr().add(t) as *const i8;
        let s = b.bsums.as_ptr().add(t) as *const i16;
        (q, s, *b.dk.get_unchecked(t))
    }
}

/// The activations of one batch, packed.
#[derive(Default)]
pub struct Panel {
    /// Group by group (of `ACTS` activations), block by block.
    blocks: Vec<Block>,
    /// Blocks per activation, and activations held.
    n_sb: usize,
    nb: usize,
}

/// Whether a product of this shape goes through a panel: k-quant rows, wider than one tile of the kernels.
pub fn applies(fmt: Format, n: usize, nb: usize) -> bool {
    matches!(fmt, Format::Q4_K | Format::Q6_K) && n.is_multiple_of(256) && nb > 4 && wide_kernels()
}

impl Panel {
    pub fn fill(&mut self, acts: &[QuantAct]) {
        self.n_sb = acts.first().map_or(0, |a| a.qk.len() / 256);
        self.nb = acts.len();
        let need = self.groups() * self.n_sb;
        if self.blocks.len() < need {
            let empty = Block {
                qk: [[0; 256]; ACTS],
                bsums: [[0; 16]; ACTS],
                dk: [0.0; ACTS],
            };
            self.blocks.resize(need, empty);
        }
        for (g, group) in acts.chunks(ACTS).enumerate() {
            for (sb, b) in self.blocks[g * self.n_sb..][..self.n_sb]
                .iter_mut()
                .enumerate()
            {
                for (t, a) in group.iter().enumerate() {
                    b.qk[t].copy_from_slice(&a.qk[sb * 256..(sb + 1) * 256]);
                    b.bsums[t].copy_from_slice(&a.bsums[sb * 16..(sb + 1) * 16]);
                    b.dk[t] = a.dk[sb];
                }
            }
        }
    }

    /// Groups of `ACTS` activations, the last one perhaps smaller.
    pub fn groups(&self) -> usize {
        self.nb.div_ceil(ACTS)
    }

    /// The activations in group `g`.
    pub fn width(&self, g: usize) -> usize {
        (self.nb - g * ACTS).min(ACTS)
    }

    /// `rows` weight rows of `rb` bytes each, one after another in `w`, against group `g`: `out[r * width(g) + t]`.
    pub fn dot_rows(
        &self,
        fmt: Format,
        w: &[u8],
        rb: usize,
        g: usize,
        out: &mut [f32; ROWS * ACTS],
    ) {
        let (rows, n) = (w.len() / rb, self.width(g));
        let blocks = &self.blocks[g * self.n_sb..][..self.n_sb];
        assert!(rows <= ROWS && w.len() == rows * rb);
        assert_eq!(rb, crate::quant::row_bytes(fmt, self.n_sb * 256));
        // SAFETY: `applies` checked the tier; `w` holds whole rows over `n_sb` blocks, `blocks` as many blocks of `n`
        // activations, and `out` has room for every pair.
        unsafe { panel_kernel(fmt, w, rb, rows, blocks, n, out) }
    }
}

/// Whether this CPU's tier has kernels for a panel.
fn wide_kernels() -> bool {
    #[cfg(target_arch = "x86_64")]
    return crate::simd::have_batched();
    #[cfg(target_arch = "aarch64")]
    return crate::isa::active() >= crate::isa::Tier::Neon;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    return false;
}

/// # Safety
/// As `simd::k_quant_rows` and `neon::k_quant_rows`.
#[allow(unused_variables)]
unsafe fn panel_kernel(
    fmt: Format,
    w: &[u8],
    rb: usize,
    rows: usize,
    acts: &[Block],
    n: usize,
    out: &mut [f32],
) {
    #[cfg(target_arch = "x86_64")]
    crate::simd::k_quant_rows::<_, { ROWS * ACTS }>(fmt, w, rb, rows, acts, n, out);
    #[cfg(target_arch = "aarch64")]
    crate::neon::k_quant_rows::<_, { ROWS * ACTS }>(fmt, w, rb, rows, acts, n, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quant::{dot_batch, row_bytes};

    #[test]
    fn a_panel_gives_the_bits_of_one_row_at_a_time() {
        let n = 768;
        let acts: Vec<QuantAct> = (0..70)
            .map(|t| {
                let x: Vec<f32> = (0..n)
                    .map(|i| ((i * 37 + t * 101) % 211) as f32 / 50.0 - 2.0)
                    .collect();
                let mut a = QuantAct::with_capacity(n);
                a.fill(&x);
                a
            })
            .collect();
        for fmt in [Format::Q4_K, Format::Q6_K] {
            let rb = row_bytes(fmt, n);
            let mut w: Vec<u8> = (0..rb * 11).map(|i| (i * 167 % 251) as u8).collect();
            // The half-precision scales must be ordinary numbers.
            let (size, at) = if fmt == Format::Q4_K {
                (144, [0, 2])
            } else {
                (210, [208, 208])
            };
            for b in w.chunks_exact_mut(size) {
                for o in at {
                    b[o..o + 2].copy_from_slice(&0x2E66u16.to_le_bytes());
                }
            }
            for nb in [5, 31, 32, 33, 64, 70] {
                if !applies(fmt, n, nb) {
                    return;
                }
                let mut p = Panel::default();
                p.fill(&acts[..nb]);
                let (mut want, mut got) = (vec![0.0f32; nb], [0.0f32; ROWS * ACTS]);
                for lo in (0..11).step_by(ROWS) {
                    let rows = &w[lo * rb..(lo + ROWS).min(11) * rb];
                    for g in 0..p.groups() {
                        p.dot_rows(fmt, rows, rb, g, &mut got);
                        for (r, row) in rows.chunks_exact(rb).enumerate() {
                            dot_batch(fmt, row, &acts[..nb], &mut want);
                            for t in 0..p.width(g) {
                                let (a, b) = (got[r * p.width(g) + t], want[g * ACTS + t]);
                                assert_eq!(a.to_bits(), b.to_bits(), "{fmt:?} {nb} {r} {t}");
                            }
                        }
                    }
                }
            }
        }
    }
}
