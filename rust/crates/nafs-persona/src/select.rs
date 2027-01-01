//! Selection of the shared generator across training users (spec FR-PH-31, FR-PH-32).
//!
//! HyperHarness's rule, kept as it is: every candidate is scored on the same panel of users, the objective is the
//! mean over users of each user's own mean, and a candidate replaces the incumbent only when its panel mean is
//! strictly higher (a tie keeps the incumbent). Its optional stability gate is kept as well: a gain in at least
//! three of five fixed groups of users, and no kind of request falling more than one paired standard error below
//! the initial generator. What differs is who proposes: here every single-parameter change of the incumbent, not a
//! model that edits code.

use crate::generator::GeneratorSpec;
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

/// A score per user (0 to 100).
pub type Scores = BTreeMap<String, f64>;

/// What one generator scored on a panel.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Eval {
    /// Each user's mean over their requests.
    pub users: Scores,
    /// Per kind of request, each user's mean over their requests of that kind.
    pub tasks: BTreeMap<String, Scores>,
    /// Mean characters of personal context per request, over users.
    pub chars: f64,
}

/// The equal-user mean.
pub fn mean(s: &Scores) -> f64 {
    if s.is_empty() {
        0.0
    } else {
        s.values().sum::<f64>() / s.len() as f64
    }
}

fn comparable(a: &Scores, b: &Scores) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.keys().eq(b.keys())
        && a.values().chain(b.values()).all(|v| v.is_finite())
}

/// The plain rule: the same users on both sides and a strictly higher mean.
pub fn accept_mean(candidate: &Scores, incumbent: &Scores) -> bool {
    comparable(candidate, incumbent) && mean(candidate) > mean(incumbent) + 1e-9
}

/// Five fixed groups of users, by the hash of the seed and the user's name.
pub fn groups(users: &[String], seed: u64) -> Vec<Vec<String>> {
    let mut ordered: Vec<(String, &String)> = users
        .iter()
        .map(|u| {
            let h = Sha256::digest(format!("{seed}:{u}").as_bytes());
            (h.iter().map(|b| format!("{b:02x}")).collect(), u)
        })
        .collect();
    ordered.sort();
    (0..5)
        .map(|g| {
            ordered
                .iter()
                .skip(g)
                .step_by(5)
                .map(|(_, u)| (*u).clone())
                .collect()
        })
        .collect()
}

/// The stability rule: a positive mean gain, and a positive mean gain in at least three of the five groups.
pub fn balanced_gain(candidate: &Scores, incumbent: &Scores, seed: u64) -> bool {
    if !comparable(candidate, incumbent) || candidate.len() < 5 {
        return false;
    }
    let users: Vec<String> = candidate.keys().cloned().collect();
    let delta = |u: &String| candidate[u] - incumbent[u];
    let total: f64 = users.iter().map(delta).sum::<f64>() / users.len() as f64;
    let positive = groups(&users, seed)
        .iter()
        .filter(|g| !g.is_empty() && g.iter().map(delta).sum::<f64>() / g.len() as f64 > 0.0)
        .count();
    total > 1e-9 && positive >= 3
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskGate {
    pub passed: bool,
    pub users: usize,
    pub mean_delta: f64,
    pub paired_standard_error: f64,
}

/// No kind of request may fall more than one paired standard error below the initial generator. A kind that fewer
/// than four fifths of the users (or fewer than two) have on both sides does not pass.
pub fn task_gate(candidate: &Eval, initial: &Eval) -> BTreeMap<String, TaskGate> {
    let expected = initial.users.len();
    let mut out = BTreeMap::new();
    for (task, base) in &initial.tasks {
        let cand = candidate.tasks.get(task);
        let deltas: Vec<f64> = base
            .iter()
            .filter_map(|(u, b)| cand.and_then(|c| c.get(u)).map(|c| c - b))
            .filter(|d| d.is_finite())
            .collect();
        let n = deltas.len();
        let need = ((0.8 * expected as f64).ceil() as usize)
            .max(2)
            .min(base.len().max(2));
        if n < need {
            out.insert(
                task.clone(),
                TaskGate {
                    passed: false,
                    users: n,
                    mean_delta: 0.0,
                    paired_standard_error: 0.0,
                },
            );
            continue;
        }
        let m = deltas.iter().sum::<f64>() / n as f64;
        let var = deltas.iter().map(|d| (d - m).powi(2)).sum::<f64>() / (n as f64 - 1.0).max(1.0);
        let se = (var / n as f64).sqrt();
        out.insert(
            task.clone(),
            TaskGate {
                passed: m >= -se - 1e-9,
                users: n,
                mean_delta: m,
                paired_standard_error: se,
            },
        );
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// A strictly higher panel mean.
    Mean,
    /// That, a gain in three of five groups, and no kind of request below the initial generator by more than one
    /// paired standard error.
    Groups,
}

#[derive(Debug, Clone, Serialize)]
pub struct Tried {
    pub change: String,
    pub mean: f64,
    pub chars: f64,
    pub eligible: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Round {
    pub round: usize,
    pub incumbent_mean: f64,
    pub tried: Vec<Tried>,
    /// The change adopted in this round, if any.
    pub adopted: Option<String>,
    pub mean_after: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Search {
    pub gate: Gate,
    pub initial: GeneratorSpec,
    pub initial_hash: String,
    pub initial_mean: f64,
    pub selected: GeneratorSpec,
    pub selected_hash: String,
    pub selected_mean: f64,
    /// The last round that adopted a change (0: the initial generator was kept).
    pub selected_round: usize,
    pub rounds: Vec<Round>,
}

/// Search from `initial`. In each round every neighbour of the incumbent is scored by `evaluate`; the eligible one
/// with the highest mean is adopted. Ends after `max_rounds` or a round that adopts nothing.
/// Generators that differ from `g` in exactly two parameters, each change one of `singles`.
pub fn pair_neighbours(
    g: &GeneratorSpec,
    singles: &[(String, GeneratorSpec)],
) -> Vec<(String, GeneratorSpec)> {
    let base = serde_json::to_value(g).unwrap_or_default();
    let changed_key = |x: &GeneratorSpec| -> Option<(String, serde_json::Value)> {
        let v = serde_json::to_value(x).ok()?;
        v.as_object()?
            .iter()
            .find(|(k, val)| base[k.as_str()] != **val)
            .map(|(k, val)| (k.clone(), val.clone()))
    };
    let keyed: Vec<(String, String, serde_json::Value)> = singles
        .iter()
        .filter_map(|(name, x)| changed_key(x).map(|(k, v)| (name.clone(), k, v)))
        .collect();
    let mut out = Vec::new();
    for i in 0..keyed.len() {
        for j in (i + 1)..keyed.len() {
            if keyed[i].1 == keyed[j].1 {
                continue;
            }
            let mut v = base.clone();
            v[keyed[i].1.as_str()] = keyed[i].2.clone();
            v[keyed[j].1.as_str()] = keyed[j].2.clone();
            if let Ok(x) = serde_json::from_value::<GeneratorSpec>(v) {
                out.push((format!("{} + {}", keyed[i].0, keyed[j].0), x));
            }
        }
    }
    out
}

/// Search from `initial`. In each round every neighbour of the incumbent is scored by `evaluate`; the eligible one
/// with the highest mean is adopted. With `pairs`, a round that adopts no single change tries every pair of changes
/// before it gives up. Ends after `max_rounds` or a round that adopts nothing.
pub fn search(
    initial: GeneratorSpec,
    evaluate: &mut dyn FnMut(&GeneratorSpec) -> Eval,
    max_rounds: usize,
    gate: Gate,
    seed: u64,
) -> Search {
    search_with(initial, evaluate, max_rounds, gate, seed, true)
}

pub fn search_with(
    initial: GeneratorSpec,
    evaluate: &mut dyn FnMut(&GeneratorSpec) -> Eval,
    max_rounds: usize,
    gate: Gate,
    seed: u64,
    pairs: bool,
) -> Search {
    let first = evaluate(&initial);
    let mut incumbent = initial.clone();
    let mut inc_eval = first.clone();
    let mut rounds = Vec::new();
    let mut selected_round = 0;
    for round in 1..=max_rounds {
        let inc_mean = mean(&inc_eval.users);
        let mut tried = Vec::new();
        let mut best: Option<(f64, String, GeneratorSpec, Eval)> = None;
        // Single changes first; only when none is adopted, pairs of changes to different parameters (a mechanism
        // that pays off only with another, such as a guidance style and a guidance budget).
        let singles = incumbent.neighbours();
        let mut candidates: Vec<(String, GeneratorSpec)> = singles.clone();
        let mut paired = false;
        loop {
            for (change, cand) in std::mem::take(&mut candidates) {
                let e = evaluate(&cand);
                let m = mean(&e.users);
                let eligible = match gate {
                    Gate::Mean => accept_mean(&e.users, &inc_eval.users),
                    Gate::Groups => {
                        balanced_gain(&e.users, &inc_eval.users, seed)
                            && task_gate(&e, &first).values().all(|t| t.passed)
                    }
                };
                tried.push(Tried {
                    change: change.clone(),
                    mean: m,
                    chars: e.chars,
                    eligible,
                });
                // The first of equal candidates stays: the order of `neighbours` is fixed.
                if eligible && best.as_ref().is_none_or(|b| m > b.0 + 1e-9) {
                    best = Some((m, change, cand, e));
                }
            }
            if best.is_some() || paired || !pairs {
                break;
            }
            paired = true;
            candidates = pair_neighbours(&incumbent, &singles);
        }
        match best {
            Some((m, change, cand, e)) => {
                incumbent = cand;
                inc_eval = e;
                selected_round = round;
                rounds.push(Round {
                    round,
                    incumbent_mean: inc_mean,
                    tried,
                    adopted: Some(change),
                    mean_after: m,
                });
            }
            None => {
                rounds.push(Round {
                    round,
                    incumbent_mean: inc_mean,
                    tried,
                    adopted: None,
                    mean_after: inc_mean,
                });
                break;
            }
        }
    }
    Search {
        gate,
        initial_hash: initial.hash(),
        initial_mean: mean(&first.users),
        initial,
        selected_hash: incumbent.hash(),
        selected_mean: mean(&inc_eval.users),
        selected: incumbent,
        selected_round,
        rounds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scores(v: &[f64]) -> Scores {
        v.iter()
            .enumerate()
            .map(|(i, x)| (format!("u{i:02}"), *x))
            .collect()
    }

    #[test]
    fn a_higher_mean_adopts_and_a_tie_keeps() {
        let inc = scores(&[50.0, 60.0, 70.0]);
        assert!(accept_mean(&scores(&[50.0, 60.0, 71.0]), &inc));
        assert!(
            !accept_mean(&scores(&[50.0, 60.0, 70.0]), &inc),
            "a tie keeps the incumbent"
        );
        assert!(!accept_mean(&scores(&[40.0, 60.0, 70.0]), &inc));
        // A different panel, an empty one or a score that is not a number is never adopted.
        assert!(!accept_mean(&scores(&[99.0, 99.0]), &inc));
        assert!(!accept_mean(&Scores::new(), &Scores::new()));
        assert!(!accept_mean(&scores(&[50.0, 60.0, f64::NAN]), &inc));
    }

    #[test]
    fn the_five_groups_are_fixed_and_cover_every_user_once() {
        let users: Vec<String> = (0..23).map(|i| format!("user{i}")).collect();
        let g = groups(&users, 7);
        assert_eq!(g.len(), 5);
        let mut all: Vec<String> = g.iter().flatten().cloned().collect();
        all.sort();
        let mut want = users.clone();
        want.sort();
        assert_eq!(all, want);
        assert_eq!(g, groups(&users, 7));
        assert_ne!(g, groups(&users, 8));
        assert!(g.iter().all(|x| x.len() == 4 || x.len() == 5));
    }

    #[test]
    fn a_gain_carried_by_one_group_is_not_balanced() {
        let inc = scores(&[50.0; 20]);
        let users: Vec<String> = inc.keys().cloned().collect();
        let g = groups(&users, 1);
        // +40 for the users of one group, a little less for everyone else: the mean rises.
        let mut lopsided = inc.clone();
        for u in &users {
            *lopsided.get_mut(u).unwrap() += if g[0].contains(u) { 40.0 } else { -1.0 };
        }
        assert!(accept_mean(&lopsided, &inc));
        assert!(!balanced_gain(&lopsided, &inc, 1));
        // +2 for everyone.
        let even: Scores = inc.iter().map(|(u, v)| (u.clone(), v + 2.0)).collect();
        assert!(balanced_gain(&even, &inc, 1));
        assert!(!balanced_gain(&inc, &inc, 1));
        assert!(
            !balanced_gain(&scores(&[60.0; 4]), &scores(&[50.0; 4]), 1),
            "fewer than five users"
        );
    }

    #[test]
    fn a_kind_of_request_may_not_fall_below_the_initial_generator() {
        let users = scores(&[50.0; 10]);
        let task = |v: f64| -> Scores { users.keys().map(|u| (u.clone(), v)).collect() };
        let initial = Eval {
            users: users.clone(),
            tasks: [
                ("fact".to_string(), task(80.0)),
                ("taste".to_string(), task(20.0)),
            ]
            .into(),
            chars: 0.0,
        };
        let mut better = initial.clone();
        better.tasks.insert("taste".into(), task(60.0));
        assert!(task_gate(&better, &initial).values().all(|t| t.passed));
        let mut worse = better.clone();
        worse.tasks.insert("fact".into(), task(70.0));
        let gate = task_gate(&worse, &initial);
        assert!(!gate["fact"].passed && gate["taste"].passed);
        assert_eq!(gate["fact"].mean_delta, -10.0);
        // A kind the candidate was not scored on does not pass.
        let mut missing = better.clone();
        missing.tasks.remove("fact");
        assert!(!task_gate(&missing, &initial)["fact"].passed);
    }

    /// A panel where one parameter helps every user, one helps one group at the others' cost, and the rest do nothing.
    fn toy(g: &GeneratorSpec) -> Eval {
        let users: Vec<String> = (0..10).map(|i| format!("u{i}")).collect();
        let lucky = &groups(&users, 3)[0];
        let users_scores: Scores = users
            .iter()
            .map(|u| {
                let mut s = 40.0;
                if g.open_on_ask {
                    s += 10.0;
                }
                if g.restrain {
                    s += if lucky.contains(u) { 60.0 } else { -2.0 };
                }
                if g.top_k == 6 {
                    s -= 5.0;
                }
                (u.clone(), s)
            })
            .collect();
        Eval {
            tasks: [("all".to_string(), users_scores.clone())].into(),
            users: users_scores,
            chars: 100.0,
        }
    }

    #[test]
    fn a_pair_of_changes_is_adopted_when_neither_helps_alone() {
        // Guidance needs both a style and a budget: each alone scores the same as the incumbent.
        let mut eval = |g: &GeneratorSpec| {
            let both = g.guide != crate::generator::Guide::None && g.guidance_chars > 0;
            Eval {
                users: (0..6)
                    .map(|i| (format!("u{i}"), if both { 60.0 } else { 50.0 }))
                    .collect(),
                ..Default::default()
            }
        };
        let s = search(GeneratorSpec::initial(), &mut eval, 10, Gate::Mean, 0);
        assert!(s.selected.guide != crate::generator::Guide::None && s.selected.guidance_chars > 0);
        assert_eq!(s.selected_round, 1);
        assert!(s.rounds[0].adopted.as_deref().unwrap().contains(" + "));
        let s = search_with(
            GeneratorSpec::initial(),
            &mut eval,
            10,
            Gate::Mean,
            0,
            false,
        );
        assert_eq!(s.selected, GeneratorSpec::initial());
    }

    #[test]
    fn the_search_adopts_the_best_change_and_stops_when_nothing_is_better() {
        let mut calls = 0;
        let mut eval = |g: &GeneratorSpec| {
            calls += 1;
            toy(g)
        };
        let s = search(GeneratorSpec::initial(), &mut eval, 10, Gate::Mean, 3);
        // By mean alone both helpful parameters are adopted, the lopsided one first (it adds more to the mean).
        assert!(s.selected.restrain && s.selected.open_on_ask);
        assert_eq!(s.rounds.len(), 3);
        assert_eq!(s.rounds[0].adopted.as_deref(), Some("restrain=true"));
        assert_eq!(s.rounds[1].adopted.as_deref(), Some("open_on_ask=true"));
        assert_eq!(s.rounds[2].adopted, None);
        assert_eq!(s.selected_round, 2);
        assert!(s.selected_mean > s.initial_mean);
        assert_eq!(
            s.selected.top_k, 3,
            "a change that lowers the mean is never adopted"
        );
        // The last round adopted no single change, so it tried the 219 pairs of changes to different parameters.
        assert_eq!(calls, 1 + 3 * 22 + 219);
        let mut calls = 0;
        let mut eval = |g: &GeneratorSpec| {
            calls += 1;
            toy(g)
        };
        let s2 = search_with(
            GeneratorSpec::initial(),
            &mut eval,
            10,
            Gate::Mean,
            3,
            false,
        );
        assert_eq!(s2.selected, s.selected);
        assert_eq!(calls, 1 + 3 * 22);
        assert_ne!(s.initial_hash, s.selected_hash);
    }

    #[test]
    fn the_group_gate_refuses_the_lopsided_change() {
        let mut eval = |g: &GeneratorSpec| toy(g);
        let s = search(GeneratorSpec::initial(), &mut eval, 10, Gate::Groups, 3);
        assert!(s.selected.open_on_ask && !s.selected.restrain);
        assert_eq!(s.selected_round, 1);
        let tried = &s.rounds[0].tried;
        assert!(
            !tried
                .iter()
                .find(|t| t.change == "restrain=true")
                .unwrap()
                .eligible
        );
        assert!(
            tried
                .iter()
                .find(|t| t.change == "open_on_ask=true")
                .unwrap()
                .eligible
        );
    }

    #[test]
    fn with_nothing_better_the_initial_generator_is_kept() {
        let mut flat = |_: &GeneratorSpec| Eval {
            users: scores(&[50.0; 6]),
            ..Default::default()
        };
        let s = search(GeneratorSpec::initial(), &mut flat, 10, Gate::Mean, 0);
        assert_eq!(s.selected, GeneratorSpec::initial());
        assert_eq!((s.selected_round, s.rounds.len()), (0, 1));
        assert_eq!(s.initial_hash, s.selected_hash);
    }
}
