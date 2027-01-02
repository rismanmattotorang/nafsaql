// nafs-aql: Phase 49. One decision, made once, about which vector kernels run (after Strata's `quant/isa.cpp` and
// `selfcheck.cpp`, MIT; the code here is our own).
//! The kernel tier: detected once, lowered by `NAFS_ISA`, and proven against the scalar code before it is used.
//!
//! Every vector kernel in this crate has a scalar twin that is its specification. The test suite holds them together
//! on the machines we test on; `check` holds them together on the machine that is actually running, which may have a
//! CPU, a hypervisor or a compiler we never saw. It costs well under a millisecond, and a tier that disagrees is not
//! used: the next lower one is checked instead, down to the scalar code.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, Once};

/// Kernel tiers. Within one architecture a larger value includes the smaller ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Tier {
    Scalar = 1,
    /// AVX2 without FMA or F16C: the one-row kernels only.
    Avx2 = 2,
    Avx2Fma = 3,
    /// AVX-512 F, BW, VL and VNNI, on top of AVX2, FMA and F16C.
    Avx512 = 4,
    Neon = 5,
    NeonDotprod = 6,
}

impl Tier {
    pub fn name(self) -> &'static str {
        match self {
            Tier::Scalar => "scalar",
            Tier::Avx2 => "avx2",
            Tier::Avx2Fma => "avx2+fma",
            Tier::Avx512 => "avx512+vnni",
            Tier::Neon => "neon",
            Tier::NeonDotprod => "neon+dotprod",
        }
    }

    fn lower(self) -> Tier {
        match self {
            Tier::Avx512 => Tier::Avx2Fma,
            Tier::NeonDotprod => Tier::Neon,
            _ => Tier::Scalar,
        }
    }

    fn of(v: u8) -> Tier {
        [
            Tier::Scalar,
            Tier::Avx2,
            Tier::Avx2Fma,
            Tier::Avx512,
            Tier::Neon,
            Tier::NeonDotprod,
        ]
        .into_iter()
        .find(|t| *t as u8 == v)
        .unwrap_or(Tier::Scalar)
    }
}

/// What the CPU offers, before any override or check.
pub fn detected() -> Tier {
    #[cfg(target_arch = "x86_64")]
    {
        if !is_x86_feature_detected!("avx2") {
            return Tier::Scalar;
        }
        if !(is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c")) {
            return Tier::Avx2;
        }
        if is_x86_feature_detected!("avx512f")
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512vl")
            && is_x86_feature_detected!("avx512vnni")
        {
            return Tier::Avx512;
        }
        return Tier::Avx2Fma;
    }
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::is_aarch64_feature_detected as has;
        if !(has!("neon") && has!("fp16")) {
            return Tier::Scalar;
        }
        return if has!("dotprod") {
            Tier::NeonDotprod
        } else {
            Tier::Neon
        };
    }
    #[allow(unreachable_code)]
    Tier::Scalar
}

/// `NAFS_ISA` can lower the tier and never raise it. `None` for a name that is not one of ours.
fn ceiling(name: &str, found: Tier) -> Option<Tier> {
    let want = match name {
        "scalar" => Tier::Scalar,
        "avx2" => Tier::Avx2Fma,
        "avx512" => Tier::Avx512,
        "neon" => Tier::Neon,
        "neon-dotprod" => Tier::NeonDotprod,
        _ => return None,
    };
    // A name of the other architecture changes nothing.
    let x86 = |t: Tier| matches!(t, Tier::Avx2 | Tier::Avx2Fma | Tier::Avx512);
    if want != Tier::Scalar && x86(want) != x86(found) {
        return Some(found);
    }
    Some(want.min(found))
}

static STATE: AtomicU8 = AtomicU8::new(0);
static INIT: Once = Once::new();
static NOTE: Mutex<Option<String>> = Mutex::new(None);
thread_local! {
    /// The tier under test, seen only by the thread that is testing it.
    static TRIAL: Cell<u8> = const { Cell::new(0) };
}

/// The tier in use: one relaxed load after the first call.
#[inline(always)]
pub fn active() -> Tier {
    let s = STATE.load(Ordering::Relaxed);
    if s != 0 {
        // SAFETY: only `init` writes STATE, and only with a `Tier`.
        return unsafe { std::mem::transmute::<u8, Tier>(s) };
    }
    init()
}

#[cold]
#[inline(never)]
fn init() -> Tier {
    let trial = TRIAL.get();
    if trial != 0 {
        return Tier::of(trial);
    }
    INIT.call_once(|| {
        let found = detected();
        let mut notes: Vec<String> = Vec::new();
        let mut tier = match std::env::var("NAFS_ISA") {
            Ok(v) if !v.is_empty() => ceiling(&v, found).unwrap_or_else(|| {
                notes.push(format!("NAFS_ISA={v} is not a known tier and was ignored"));
                found
            }),
            _ => found,
        };
        while tier != Tier::Scalar {
            match check(tier) {
                Ok(()) => break,
                Err(e) => {
                    let next = tier.lower();
                    notes.push(format!(
                        "the {} kernels failed their check ({e}); using {}",
                        tier.name(),
                        next.name()
                    ));
                    tier = next;
                }
            }
        }
        if !notes.is_empty() {
            *NOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(notes.join("; "));
        }
        STATE.store(tier as u8, Ordering::Release);
    });
    Tier::of(STATE.load(Ordering::Acquire))
}

/// What went wrong when the tier was chosen, if anything did.
pub fn note() -> Option<String> {
    active();
    NOTE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Run `f` with this thread's dispatch set to `tier`. Only the self-check and the tests use it: work handed to other
/// threads keeps the process's tier.
fn with_trial<R>(tier: Tier, f: impl FnOnce() -> R) -> R {
    struct Reset(u8);
    impl Drop for Reset {
        fn drop(&mut self) {
            TRIAL.set(self.0);
        }
    }
    let _reset = Reset(TRIAL.replace(tier as u8));
    f()
}

/// Every kernel of `tier` against the scalar code, on fixed data. `Err` names the first that disagrees.
///
/// Dispatch goes through `active`, which answers from `TRIAL` only while the process's tier is undecided; so this is
/// complete during start-up, and `tests/simd.rs` runs each tier in a process of its own.
fn check(tier: Tier) -> Result<(), String> {
    use crate::gguf::Format;
    use crate::quant::{dot, dot_batch, dot_scalar, row_bytes, QuantAct};
    with_trial(tier, || {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        let n = 512;
        let mut acts: Vec<QuantAct> = Vec::new();
        for i in 0..6 {
            let mut x: Vec<f32> = (0..n)
                .map(|_| ((rnd() >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 6.0)
                .collect();
            // One activation at the clamp everywhere: the largest sums the integer lanes must hold.
            if i == 5 {
                x.iter_mut().for_each(|v| *v = 3.0);
            }
            let (mut a, mut b) = (QuantAct::with_capacity(n), QuantAct::with_capacity(n));
            a.fill(&x);
            b.fill_scalar(&x);
            if a.q != b.q || a.qk != b.qk || a.bsums != b.bsums || a.lane_sums != b.lane_sums {
                return Err("activation codes".to_string());
            }
            acts.push(a);
        }
        for fmt in [Format::Q4_K, Format::Q6_K, Format::Q5_0, Format::Q8_0] {
            let mut w: Vec<u8> = (0..row_bytes(fmt, n))
                .map(|_| (rnd() >> 24) as u8)
                .collect();
            for blk in w.chunks_exact_mut(fmt.block_bytes()) {
                // Keep each half-precision scale an ordinary number: a random one is NaN now and then.
                let at: &[usize] = match fmt {
                    Format::Q4_K => &[1, 3],
                    Format::Q6_K => &[209],
                    _ => &[1],
                };
                for &i in at {
                    blk[i] = (blk[i] & 0x0F) | 0x30;
                }
            }
            let want: Vec<f32> = acts.iter().map(|a| dot_scalar(fmt, &w, a)).collect();
            let close = |got: f32, want: f32| (got - want).abs() <= 2e-4 * want.abs().max(1.0);
            // Six is past the tile width, so this runs the wide kernels; one and four run the tiled ones.
            for nb in [1usize, 4, 6] {
                let mut out = vec![f32::NAN; nb];
                dot_batch(fmt, &w, &acts[..nb], &mut out);
                if !out.iter().zip(&want).all(|(g, w)| close(*g, *w)) {
                    return Err(format!("{} with {nb} rows", fmt.label()));
                }
            }
            // Several rows against packed activations: on AVX-512 these are kernels of their own.
            if crate::panel::applies(fmt, n, acts.len()) {
                let rows = w.repeat(2);
                let mut panel = crate::panel::Panel::default();
                panel.fill(&acts);
                let mut out = [f32::NAN; crate::panel::ROWS * crate::panel::ACTS];
                panel.dot_rows(fmt, &rows, w.len(), 0, &mut out);
                let want = want.iter().cycle().take(2 * acts.len());
                if !out.iter().zip(want).all(|(g, w)| close(*g, *w)) {
                    return Err(format!("{} packed", fmt.label()));
                }
            }
            if !close(dot(fmt, &w, &acts[5]), want[5]) {
                return Err(format!("{} single row", fmt.label()));
            }
        }
        // exp, the maximum and SwiGLU against the library's own functions.
        let x: Vec<f32> = (0..67).map(|i| -0.37 * i as f32).collect();
        let mut y = x.clone();
        crate::vmath::exp_shift_sum(&mut y, 0.0);
        if !x.iter().zip(&y).all(|(x, y)| (x.exp() - y).abs() <= 1e-6) {
            return Err("exp".to_string());
        }
        if crate::vmath::max(&x[3..]) != x[3] {
            return Err("max".to_string());
        }
        let mut g = x.clone();
        crate::vmath::swiglu(&mut g, &x);
        if !x
            .iter()
            .zip(&g)
            .all(|(x, g)| (x / (1.0 + (-x).exp()) * x - g).abs() <= 1e-5)
        {
            return Err("swiglu".to_string());
        }
        // The cache codecs and the attention kernels, through one small attention call in both precisions.
        for prec in [crate::kv::KvPrec::F16, crate::kv::KvPrec::I8] {
            if !crate::attn::self_check(prec) {
                return Err(format!("attention over the {} cache", prec.label()));
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_lowers_and_never_raises() {
        assert_eq!(ceiling("scalar", Tier::Avx512), Some(Tier::Scalar));
        assert_eq!(ceiling("avx2", Tier::Avx512), Some(Tier::Avx2Fma));
        assert_eq!(ceiling("avx512", Tier::Avx2Fma), Some(Tier::Avx2Fma));
        assert_eq!(ceiling("avx2", Tier::Avx2), Some(Tier::Avx2));
        assert_eq!(ceiling("neon", Tier::NeonDotprod), Some(Tier::Neon));
        // Another architecture's name leaves the tier alone; an unknown one is reported.
        assert_eq!(ceiling("neon", Tier::Avx2Fma), Some(Tier::Avx2Fma));
        assert_eq!(ceiling("avx2", Tier::Neon), Some(Tier::Neon));
        assert_eq!(ceiling("sse9", Tier::Neon), None);
    }

    #[test]
    fn the_tier_in_use_is_one_this_cpu_has_and_passed_its_check() {
        let t = active();
        assert!(t <= detected() || t == Tier::Scalar);
        assert!(note().is_none(), "{:?}", note());
        assert_eq!(Tier::of(t as u8), t);
    }
}
