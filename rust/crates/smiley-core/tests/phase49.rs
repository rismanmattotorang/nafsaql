// nafs-aql: Phase 49. What the engine promises about drafts, grammars, scoring and saved conversations, on a small
// random model that every machine can build (`smiley_core::tiny`).
use smiley_core::kv::KvPrec;
use smiley_core::model::Model;
use smiley_core::prefix::Owner;
use smiley_core::serve::{Constraint, Emission, Engine, Extras, Finish, Score, SlotCfg};
use smiley_core::store::DiskStore;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn engine(m: &Arc<Model>, slots: usize, cache: usize) -> Engine {
    Engine::new(m.clone(), 2, 1024, slots, KvPrec::F16, cache)
}

fn cfg(max_tokens: usize, temperature: f32) -> SlotCfg {
    SlotCfg {
        max_tokens,
        temperature,
        ..SlotCfg::default()
    }
}

fn prompt(n: u32, salt: u32) -> Vec<u32> {
    (0..n).map(|i| (i * 37 + i * i * 5 + salt) % 256).collect()
}

/// Run to the end: each slot's tokens, and its last emission.
fn drain(e: &mut Engine) -> HashMap<u64, (Vec<u32>, Emission)> {
    let mut out: HashMap<u64, (Vec<u32>, Emission)> = HashMap::new();
    while e.active() > 0 {
        for em in e.step() {
            let s = out.entry(em.slot).or_default();
            s.0.push(em.token);
            s.1 = em;
        }
    }
    out
}

fn alone(e: &mut Engine, p: Vec<u32>, c: SlotCfg, x: Extras) -> (Vec<u32>, Emission) {
    let id = e.admit_with(p, c, x).unwrap();
    drain(e).remove(&id).unwrap()
}

/// Spells `fixed`, then `free` tokens out of `set`, then `tail`.
struct Spell {
    fixed: Vec<u32>,
    set: Vec<u32>,
    free: usize,
    tail: Vec<u32>,
}

impl Constraint for Spell {
    fn begin(&mut self, forced: &mut VecDeque<u32>) -> Result<bool, String> {
        forced.extend(&self.fixed);
        Ok(false)
    }
    fn mask(&mut self, logits: &mut [f32]) -> Result<(), String> {
        for (i, l) in logits.iter_mut().enumerate() {
            if !self.set.contains(&(i as u32)) {
                *l = f32::NEG_INFINITY;
            }
        }
        Ok(())
    }
    fn accept(&mut self, token: u32, forced: &mut VecDeque<u32>) -> Result<bool, String> {
        if !self.set.contains(&token) {
            return Err(format!("{token} is not allowed"));
        }
        self.free -= 1;
        if self.free == 0 {
            forced.extend(&self.tail);
        }
        Ok(self.free == 0)
    }
}

fn spell() -> Extras {
    Extras {
        constraint: Some(Box::new(Spell {
            fixed: vec![65, 66, 67, 68, 69, 70],
            set: (48..58).collect(),
            free: 5,
            tail: vec![90, 91, 92],
        })),
        ..Extras::default()
    }
}

#[test]
fn drafts_never_change_the_tokens() {
    let mut rounds = 0;
    for seed in 1..4 {
        let m = smiley_core::tiny::model(seed);
        for temperature in [0.0, 0.3, 0.9] {
            // A prompt that repeats itself, so that there is something to draft from.
            let p: Vec<u32> = prompt(40, seed as u32).repeat(3);
            let want = alone(
                &mut engine(&m, 1, 0),
                p.clone(),
                cfg(160, temperature),
                Extras::default(),
            );
            let mut e = engine(&m, 1, 0);
            e.speculate = true;
            let got = alone(&mut e, p, cfg(160, temperature), Extras::default());
            assert_eq!(want.0, got.0, "seed {seed}, temperature {temperature}");
            rounds += e.spec_rounds;
        }
    }
    assert!(
        rounds > 0,
        "nothing was ever drafted: the test shows nothing"
    );
}

#[test]
fn a_grammar_is_kept_and_what_it_decides_is_not_sampled() {
    let m = smiley_core::tiny::model(1);
    let mut e = engine(&m, 1, 0);
    let (got, last) = alone(&mut e, prompt(30, 1), cfg(60, 0.8), spell());
    assert_eq!(got.len(), 14);
    assert_eq!(got[..6], [65, 66, 67, 68, 69, 70]);
    assert!(got[6..11].iter().all(|t| (48..58).contains(t)), "{got:?}");
    assert_eq!(got[11..], [90, 91, 92]);
    assert_eq!(last.finish, Some(Finish::Stop));
    assert_eq!(last.cost.unwrap().produced, 14);
    assert!(e.jumped >= 5, "{}", e.jumped);
    assert!(
        e.decode_steps <= 7,
        "{} passes for 5 free tokens",
        e.decode_steps
    );
    // Drafts under a grammar: the same reply.
    let mut f = engine(&m, 1, 0);
    f.speculate = true;
    assert_eq!(alone(&mut f, prompt(30, 1), cfg(60, 0.8), spell()).0, got);
    // A grammar cut by the token limit ends as `Length`, wherever the limit falls.
    for n in 1..14 {
        let (t, last) = alone(&mut e, prompt(30, 1), cfg(n, 0.8), spell());
        assert_eq!(t, got[..n]);
        assert_eq!(last.finish, Some(Finish::Length), "limit {n}");
    }
}

#[test]
fn a_constrained_neighbour_changes_nobodys_tokens() {
    let m = smiley_core::tiny::model(2);
    let plain = alone(
        &mut engine(&m, 1, 0),
        prompt(50, 3),
        cfg(40, 0.7),
        Extras::default(),
    );
    let bound = alone(&mut engine(&m, 1, 0), prompt(30, 1), cfg(60, 0.7), spell());
    let mut e = engine(&m, 3, 0);
    let a = e.admit(prompt(50, 3), cfg(40, 0.7)).unwrap();
    let b = e.admit_with(prompt(30, 1), cfg(60, 0.7), spell()).unwrap();
    let c = e.admit(prompt(50, 3), cfg(40, 0.7)).unwrap();
    let out = drain(&mut e);
    assert_eq!(out[&a].0, plain.0);
    assert_eq!(out[&b].0, bound.0);
    assert_eq!(out[&c].0, plain.0);
}

#[test]
fn what_a_reply_keeps_in_the_store_is_what_it_wrote() {
    // The next turn continues a constrained reply, whose last tokens were never fed.
    let m = smiley_core::tiny::model(3);
    let mut e = engine(&m, 1, 1 << 26);
    let first = prompt(40, 9);
    let (reply, _) = alone(&mut e, first.clone(), cfg(60, 0.8), spell());
    let mut next = [first, reply].concat();
    next.extend(prompt(20, 5));
    let warm = alone(&mut e, next.clone(), cfg(30, 0.0), Extras::default());
    let cold = alone(&mut engine(&m, 1, 0), next, cfg(30, 0.0), Extras::default());
    assert_eq!(warm.0, cold.0);
    assert!(warm.1.cost.unwrap().prefilled < cold.1.cost.unwrap().prefilled);
}

fn score(endings: &[Vec<u32>]) -> Extras {
    Extras {
        score: Some(Score {
            endings: endings.to_vec(),
            labels: vec![vec![65, 66, 67]; endings.len()],
        }),
        ..Extras::default()
    }
}

#[test]
fn questions_about_one_text_score_as_if_each_had_been_read_alone() {
    let m = smiley_core::tiny::model(4);
    let text = prompt(150, 2);
    // One short, one exactly a chunk with the token that opens it, one longer than a chunk.
    let endings = [prompt(9, 7), prompt(63, 8), prompt(100, 9)];
    let mut e = engine(&m, 3, 1 << 26);
    let chat = e.admit(prompt(50, 3), cfg(40, 0.7)).unwrap();
    let id = e
        .admit_with(text.clone(), cfg(1, 0.0), score(&endings))
        .unwrap();
    let out = drain(&mut e);
    let together = out[&id].1.scores.clone().unwrap();
    assert_eq!(
        out[&id].1.cost.as_ref().unwrap().prefilled,
        149 + 10 + 64 + 101
    );
    for (i, ending) in endings.iter().enumerate() {
        let (_, one) = alone(
            &mut engine(&m, 1, 0),
            text.clone(),
            cfg(1, 0.0),
            score(std::slice::from_ref(ending)),
        );
        assert_eq!(one.scores.unwrap()[0], together[i]);
        // ... and the best label is the token that plain decoding, allowed only the labels, writes after both.
        let whole = [text.clone(), ending.clone()].concat();
        let bound = Extras {
            constraint: Some(Box::new(Spell {
                fixed: vec![],
                set: vec![65, 66, 67],
                free: 1,
                tail: vec![],
            })),
            ..Extras::default()
        };
        let (t, _) = alone(&mut engine(&m, 1, 0), whole, cfg(1, 0.0), bound);
        let best = (0..3).max_by(|&a, &b| together[i][a].total_cmp(&together[i][b]));
        assert_eq!(t[0], 65 + best.unwrap() as u32);
    }
    let plain = alone(
        &mut engine(&m, 1, 0),
        prompt(50, 3),
        cfg(40, 0.7),
        Extras::default(),
    );
    assert_eq!(out[&chat].0, plain.0, "the neighbour's tokens");
    // The text is in the store now: the next question about it reads the question alone.
    let (_, again) = alone(&mut e, text, cfg(1, 0.0), score(&endings[..1]));
    assert_eq!(again.cost.unwrap().prefilled, 10);
    assert_eq!(again.scores.unwrap()[0], together[0]);
}

#[test]
fn a_text_and_question_that_do_not_fit_are_refused() {
    let m = smiley_core::tiny::model(4);
    let mut e = engine(&m, 1, 0);
    let e1 = e
        .admit_with(prompt(1000, 1), cfg(1, 0.0), score(&[prompt(30, 1)]))
        .unwrap_err();
    assert!(e1.1.contains("1031 tokens"), "{}", e1.1);
    assert!(e
        .admit_with(prompt(10, 1), cfg(1, 0.0), score(&[]))
        .is_err());
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("nafs-p49-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn with_disk(m: &Arc<Model>, d: &Path, cache: usize) -> Engine {
    let mut e = engine(m, 2, cache);
    let store = DiskStore::open(d, e.identity(), 1 << 30, |_| true).unwrap();
    e.set_disk(store);
    e
}

fn owned(tag: u64, store: bool) -> SlotCfg {
    SlotCfg {
        owner: Owner { tag, store },
        ..cfg(20, 0.8)
    }
}

#[test]
fn a_conversation_goes_on_after_a_restart_with_the_same_tokens() {
    let m = smiley_core::tiny::model(5);
    let d = dir("restart");
    let first = prompt(400, 1);
    let mut e = with_disk(&m, &d, 1 << 28);
    let (reply, _) = alone(&mut e, first.clone(), owned(7, true), Extras::default());
    assert!(e.stop(Duration::from_secs(10)));
    drop(e);
    let mut next = [first, reply].concat();
    next.extend(prompt(30, 5));
    let want = alone(
        &mut engine(&m, 1, 0),
        next.clone(),
        owned(7, true),
        Extras::default(),
    );
    let mut e = with_disk(&m, &d, 1 << 28);
    let (got, last) = alone(&mut e, next, owned(7, true), Extras::default());
    assert_eq!(got, want.0);
    assert!(last.cost.unwrap().prefilled < 60);
    let s = e.disk.as_ref().unwrap().stats();
    assert_eq!((s.files, s.restored), (1, 1));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn what_memory_has_no_room_for_goes_to_disk_and_what_is_private_never_does() {
    let m = smiley_core::tiny::model(5);
    let d = dir("private");
    // No budget in memory: every finished conversation is pushed out at once.
    let mut e = with_disk(&m, &d, 0);
    alone(&mut e, prompt(400, 1), owned(1, true), Extras::default());
    alone(&mut e, prompt(400, 2), owned(2, false), Extras::default());
    alone(&mut e, prompt(100, 3), owned(3, true), Extras::default());
    assert!(e.stop(Duration::from_secs(10)));
    assert_eq!(
        e.disk.as_ref().unwrap().stats().files,
        1,
        "neither the private one nor the short one"
    );
    drop(e);
    // A chat deleted while it is being answered leaves nothing behind, in memory or on disk.
    let mut e = with_disk(&m, &d, 1 << 28);
    alone(&mut e, prompt(400, 4), owned(4, true), Extras::default());
    e.admit(prompt(500, 5), owned(4, true)).unwrap();
    while e.step().is_empty() {}
    assert_eq!(e.forget(Some(4)), 0, "nothing of it was on disk yet");
    assert_eq!(e.prefix_stats().0, 0);
    assert!(e.stop(Duration::from_secs(10)));
    assert_eq!(e.disk.as_ref().unwrap().stats().files, 1);
    assert_eq!(e.forget(Some(1)), 1);
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
    std::fs::remove_dir_all(d).unwrap();
}
