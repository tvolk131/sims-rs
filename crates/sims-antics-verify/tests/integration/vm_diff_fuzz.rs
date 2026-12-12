//! A deterministic differential fuzzer for the equivalence checkers against `sims-vm`
//! (`docs/decisions/20261212-verify-soundness-audit-and-vm-diff-fuzzer.md`).
//!
//! Each seed makes a synthetic tree `A` (expressions over temps, parameters, locals, my
//! and the stack object's attributes, data words and temps, globals, the stack object
//! itself; boundary words such as `i16::MIN`, `-1`, `0`, `1`, `i16::MAX`; small counted
//! loops; Sleep, which yields, and Random Number) and a tree `B` rewritten from it: by
//! rewrites that keep its behavior (renumbering, dummy nodes, negated or swapped
//! comparisons, `x -= c` as `x += -c`, duplicated nodes, dead local writes) and, more often
//! than not, by one small change that may not.
//!
//! Every checker is asked about the pair: the lockstep checker, the live checker under the
//! strict and the behavioral relation, and the combined check under each. Whenever one
//! says `Equivalent`, both trees run in `sims-vm` from many seeded starts (the stack object
//! is me, another object or none; any temps, attributes, data words, globals, parameters
//! and frame-storage words, some of them half a pointer), both as `run_tree`'s synchronous
//! tree and as a thread's only frame turn by turn, with the same writes by the rest of the
//! lot between turns. The two runs must end the same way (return value, or fault) and
//! leave the same world after every yield and at their end, as that checker's relation
//! observes it.
//!
//! `SIMS_VERIFY_FUZZ_SEEDS` (default [`DEFAULT_SEEDS`]) sets how many seeds run, from
//! `SIMS_VERIFY_FUZZ_START` (default 0): for example `SIMS_VERIFY_FUZZ_SEEDS=20000 cargo
//! test --release -p sims-antics-verify --test integration vm_diff_fuzz`.

mod pairs;
mod vm;

use crate::equiv_helpers::{behavioral, live_with};
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{
    EquivOptions, EquivResult, LiveContext, LiveOptions, check_bhav_equivalent,
    check_bhav_equivalent_combined,
};
use vm::{Relation, State};

/// Seeds the default `cargo test` run checks.
const DEFAULT_SEEDS: u64 = 200;
/// Starts each proved pair runs from.
const STARTS: u64 = 12;

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// A checker and the relation its `Equivalent` claims.
#[derive(Debug, Clone, Copy)]
enum Checker {
    Lockstep,
    LiveStrict,
    LiveBehavioral,
    CombinedStrict,
    CombinedBehavioral,
}

const CHECKERS: [Checker; 5] = [
    Checker::Lockstep,
    Checker::LiveStrict,
    Checker::LiveBehavioral,
    Checker::CombinedStrict,
    Checker::CombinedBehavioral,
];

impl Checker {
    fn verdict(self, a: &BhavChunk, b: &BhavChunk) -> EquivResult {
        let ctx = LiveContext::default();
        match self {
            Self::Lockstep => check_bhav_equivalent(a, b, &EquivOptions::default()),
            Self::LiveStrict => live_with(a, b, &LiveOptions::default()),
            Self::LiveBehavioral => live_with(a, b, &behavioral()),
            Self::CombinedStrict => {
                check_bhav_equivalent_combined(
                    a,
                    &ctx,
                    b,
                    &ctx,
                    &EquivOptions::default(),
                    &LiveOptions::default(),
                )
                .1
            }
            Self::CombinedBehavioral => {
                check_bhav_equivalent_combined(
                    a,
                    &ctx,
                    b,
                    &ctx,
                    &EquivOptions::default(),
                    &behavioral(),
                )
                .1
            }
        }
    }

    fn relation(self) -> Relation {
        match self {
            Self::LiveStrict | Self::CombinedStrict => Relation::Strict,
            Self::Lockstep | Self::LiveBehavioral | Self::CombinedBehavioral => {
                Relation::Behavioral
            }
        }
    }
}

/// How the runs of one proved pair went.
#[derive(Default)]
struct Runs {
    /// The first start from which `a` and `b` ran differently.
    difference: Option<String>,
    /// Runs where both trees stayed inside the model and were compared.
    compared: usize,
    /// Runs where one tree left the model (a path `sims-vm` does not port) and the other
    /// did not: not compared, and counted apart.
    one_sided: usize,
}

/// Runs `a` and `b` in `sims-vm` from every start, under `relation`.
fn compare_runs(seed: u64, a: &BhavChunk, b: &BhavChunk, relation: Relation) -> Runs {
    let mut runs = Runs::default();
    for start in 0..STARTS {
        let s = State::new(seed.wrapping_mul(STARTS) + start, a, b);
        for (how, run) in [
            ("run_tree", vm::run_sync as fn(&_, &_, _) -> _),
            ("thread", vm::run_thread),
        ] {
            let (ra, rb) = match (run(a, &s, relation), run(b, &s, relation)) {
                (Some(ra), Some(rb)) => (ra, rb),
                (None, None) => continue,
                _ => {
                    runs.one_sided += 1;
                    continue;
                }
            };
            runs.compared += 1;
            if ra != rb {
                let at = ra
                    .snapshots
                    .iter()
                    .zip(&rb.snapshots)
                    .position(|(x, y)| x != y);
                let detail = match at {
                    Some(k) => first_text_difference(&ra.snapshots[k], &rb.snapshots[k]),
                    None => String::new(),
                };
                runs.difference = Some(format!(
                    "{how} from {s:?}: A {:?} ({} snapshots), B {:?} ({} snapshots); \
                     first differing snapshot {at:?}: {detail}",
                    ra.outcome,
                    ra.snapshots.len(),
                    rb.outcome,
                    rb.snapshots.len(),
                ));
                return runs;
            }
        }
    }
    runs
}

/// The text around the first place `x` and `y` differ.
fn first_text_difference(x: &str, y: &str) -> String {
    let i = x
        .bytes()
        .zip(y.bytes())
        .position(|(p, q)| p != q)
        .unwrap_or(x.len().min(y.len()));
    let around = |s: &str| {
        let from = s[..i].rfind(", ").map_or(0, |k| k.saturating_sub(100));
        let from = (0..=from)
            .rev()
            .find(|&k| s.is_char_boundary(k))
            .unwrap_or(0);
        let end = (i + 100).min(s.len());
        let end = (end..=s.len())
            .find(|&k| s.is_char_boundary(k))
            .unwrap_or(s.len());
        s[from..end].to_owned()
    };
    format!("A …{}… / B …{}…", around(x), around(y))
}

/// What one checker's proofs came to.
#[derive(Default, Debug, Clone, Copy)]
struct Tally {
    /// Pairs it proved.
    proved: usize,
    /// Proved pairs whose trees differ, with at least one run compared.
    changed_compared: usize,
    /// Runs compared.
    compared: usize,
    /// Runs one tree of which left the model.
    one_sided: usize,
}

#[test]
fn equivalent_verdicts_agree_in_sims_vm() {
    let seeds = env_u64("SIMS_VERIFY_FUZZ_SEEDS", DEFAULT_SEEDS);
    let first = env_u64("SIMS_VERIFY_FUZZ_START", 0);
    let mut tallies = [Tally::default(); CHECKERS.len()];
    let mut failures = Vec::new();
    for seed in first..first + seeds {
        let (a, b, how) = pairs::pair(seed);
        for (tally, checker) in tallies.iter_mut().zip(CHECKERS) {
            let verdict = checker.verdict(&a, &b);
            if !matches!(verdict, EquivResult::Equivalent { .. }) {
                continue;
            }
            tally.proved += 1;
            let runs = compare_runs(seed, &a, &b, checker.relation());
            tally.compared += runs.compared;
            tally.one_sided += runs.one_sided;
            if runs.compared > 0 && format!("{a:?}") != format!("{b:?}") {
                tally.changed_compared += 1;
            }
            if let Some(diff) = runs.difference {
                failures.push(format!(
                    "seed {seed} ({how:?}), {checker:?} proved Equivalent but {diff}\n\
                     A = {a:?}\nB = {b:?}"
                ));
            }
        }
    }
    let summary: Vec<String> = CHECKERS
        .iter()
        .zip(tallies)
        .map(|(c, t)| {
            format!(
                "{c:?}: {} proved, {} changed and compared, {} runs compared, {} one-sided",
                t.proved, t.changed_compared, t.compared, t.one_sided
            )
        })
        .collect();
    eprintln!("vm_diff_fuzz: {seeds} seeds from {first}; {summary:#?}");
    assert!(
        failures.is_empty(),
        "{} false Equivalent verdicts:\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    // The generator must keep producing changed pairs the checkers prove and the VM runs,
    // or the fuzzer checks nothing.
    if seeds >= DEFAULT_SEEDS {
        for (c, t) in CHECKERS.iter().zip(tallies) {
            assert!(
                t.changed_compared as u64 >= seeds / 20,
                "{c:?} proved and ran only {} changed pairs of {seeds}: {t:?}",
                t.changed_compared
            );
        }
    }
}
