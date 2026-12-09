//! A memo of whole single-file lint runs on this thread (`.antics` v3.3 Wave 5E-3).
//!
//! A run of [`super::entry`]'s driver on one file is a function of the file (its name, text,
//! path and pack), the lint mode and the thread's parse and lowering modes, apart from the
//! trial budget it charges (`sims_antics::v2::take_trial_build`). `check-corpus` lints each
//! file twice (`lint`, then `lint --fix --dry-run`'s first pass), and the lifter lints a text
//! again after a rewrite it did not keep.
//!
//! - **The thread's modes.** The lint cannot read them, so a kept run is tied to the
//!   incremental base its build gave: [`sims_antics::v2::lower::IncrementalV2Base`]'s
//!   `build_with_compile` keeps a thread's last few builds by file name, text and modes, and
//!   hands back the same `Rc` for the same three. A run is answered only when the build of
//!   its file gives the very base the kept run had (`Rc::ptr_eq`; the kept `Rc` keeps it
//!   alive, so its address cannot be reused). Under other modes the build is another one.
//! - **The trial budget.** A kept run records how many builds it charged; an answer charges
//!   as many, one by one. Every charged build of a kept run was granted, so its run under
//!   the same grants is the kept one. When a charge is refused, the budget is spent from
//!   that charge on and the lint returns no findings, as the run would have: the driver
//!   checks `trial_exhausted` after each stage that builds. A run with a refused charge is
//!   not kept.
//! - **What is kept.** Runs of one file that is not in a pack (a pack file's lint reads the
//!   pack on disk), in a mode whose run starts with that build ([`super::entry`]'s
//!   `fast_single`), and that end with findings. A failed lint is not kept.

use super::entry::LintMode;
use super::{LintDiagnostic, LintInput};
use sims_antics::v2::lower::IncrementalV2Base;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// How many runs [`KEPT`] holds.
const LINT_MEMO_LEN: usize = 8;

/// One kept run.
struct Kept {
    mode: LintMode,
    input: LintInput,
    /// The base its file's build gave.
    base: Rc<IncrementalV2Base>,
    /// The builds it charged after that build.
    charges: usize,
    out: Vec<LintDiagnostic>,
}

thread_local! {
    /// This thread's last [`LINT_MEMO_LEN`] runs, oldest first.
    static KEPT: RefCell<VecDeque<Kept>> = const { RefCell::new(VecDeque::new()) };
    /// The builds this thread's lints charged, and the charges refused.
    static CHARGES: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

#[cfg(test)]
thread_local! {
    /// The runs [`answer`] answered on this thread.
    static HITS: Cell<usize> = const { Cell::new(0) };
}

/// Charges one build to the thread's trial budget (`sims_antics::v2::take_trial_build`),
/// counting it for [`Recording`].
pub(super) fn take_build() -> bool {
    let granted = sims_antics::v2::take_trial_build();
    CHARGES.with(|c| {
        let (taken, refused) = c.get();
        c.set(if granted {
            (taken + 1, refused)
        } else {
            (taken, refused + 1)
        });
    });
    granted
}

fn same_input(a: &LintInput, b: &LintInput) -> bool {
    a.name == b.name && a.path == b.path && a.pack_dir == b.pack_dir && a.source == b.source
}

/// The kept run of `input` in `mode` whose build gave `base`, its charges made again: its
/// findings, or none when a charge is refused.
pub(super) fn answer(
    mode: LintMode,
    input: &LintInput,
    base: &Rc<IncrementalV2Base>,
) -> Option<Vec<LintDiagnostic>> {
    let (charges, out) = KEPT.with_borrow_mut(|kept| {
        let at = kept.iter().position(|k| {
            k.mode == mode && Rc::ptr_eq(&k.base, base) && same_input(&k.input, input)
        })?;
        let hit = kept.remove(at)?;
        let answer = (hit.charges, hit.out.clone());
        kept.push_back(hit);
        Some(answer)
    })?;
    #[cfg(test)]
    HITS.with(|h| h.set(h.get() + 1));
    for _ in 0..charges {
        if !take_build() {
            return Some(Vec::new());
        }
    }
    Some(out)
}

/// A run being kept: [`Recording::keep`] stores it when it ends with findings.
pub(super) struct Recording {
    mode: LintMode,
    input: LintInput,
    base: Rc<IncrementalV2Base>,
    start: (usize, usize),
}

impl Recording {
    /// Starts keeping the run of `input` in `mode` whose build gave `base`.
    pub(super) fn start(mode: LintMode, input: &LintInput, base: &Rc<IncrementalV2Base>) -> Self {
        Self {
            mode,
            input: input.clone(),
            base: Rc::clone(base),
            start: CHARGES.with(Cell::get),
        }
    }

    /// Keeps the run, which found `out`, unless a charge was refused during it.
    pub(super) fn keep(self, out: &[LintDiagnostic]) {
        let (taken, refused) = CHARGES.with(Cell::get);
        if refused != self.start.1 {
            return;
        }
        let kept = Kept {
            mode: self.mode,
            input: self.input,
            base: self.base,
            charges: taken - self.start.0,
            out: out.to_vec(),
        };
        KEPT.with_borrow_mut(|memo| {
            memo.retain(|k| {
                !(k.mode == kept.mode
                    && Rc::ptr_eq(&k.base, &kept.base)
                    && same_input(&k.input, &kept.input))
            });
            if memo.len() == LINT_MEMO_LEN {
                memo.pop_front();
            }
            memo.push_back(kept);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LintInput, lint_v2_engine_fields, lint_v2_source, lint_v2_sources};
    use sims_antics::v2::{
        AmbientParamsGuard, LiftSyntaxGuard, OverlayLoweringGuard, TrialBudgetGuard,
    };

    /// A synthetic object (clean-room GUID) whose tree reads an engine cell by number: its
    /// `untyped_engine_field` finding stands only when its rewrite builds the same bytes.
    const SOURCE: &str = "#[derive(Default)]\nstruct SynthMemo {\n    _pad_0: [i16; 2],\n    level: i16,\n}\n\nimpl Object for SynthMemo {\n    const NAME: &str = \"Synth Memo\";\n    const GUID: u32 = 0x7E00_0E53;\n    const PRICE: u16 = 1;\n}\n\nimpl SynthMemo {\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {\n        temp[0] = self.data[13];\n        self.level = temp[0];\n    }\n}\n";

    const NAME: &str = "synth_memo.antics";

    /// Runs `f` on a thread of its own: its memo, and its compiler's build memo, start empty.
    fn on_thread<T: Send>(f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, f)
                .expect("spawn a test thread")
                .join()
                .expect("the test thread panicked")
        })
    }

    fn hits() -> usize {
        HITS.with(Cell::get)
    }

    fn kept() -> usize {
        KEPT.with_borrow(VecDeque::len)
    }

    /// The lint of [`SOURCE`] under a trial budget of `budget`: its findings, and the budget
    /// left and whether it ran out.
    fn budgeted(budget: usize) -> (Vec<LintDiagnostic>, (usize, bool)) {
        let guard = TrialBudgetGuard::start(budget);
        let out = lint_v2_source(SOURCE, NAME).expect("the source lints");
        (out, guard.finish())
    }

    #[test]
    fn an_answer_is_the_run_with_its_builds_charged() {
        on_thread(|| {
            let (run, (left, exhausted)) = budgeted(1_000);
            assert!(!exhausted);
            assert!(
                run.iter().any(|d| d.rule == crate::UNTYPED_ENGINE_FIELD),
                "{run:#?}"
            );
            // One build is charged before the file's build, the others after it.
            let charged = 1_000 - left;
            assert!(charged > 1, "the run builds its proof");
            assert_eq!(kept(), 1);
            assert_eq!(KEPT.with_borrow(|k| k[0].charges), charged - 1);
            let before = hits();
            let (answer, after) = budgeted(1_000);
            assert_eq!(hits(), before + 1);
            assert_eq!(answer, run);
            assert_eq!(after, (left, false));
            // Outside a budget too.
            assert_eq!(lint_v2_source(SOURCE, NAME).expect("the source lints"), run);
            assert_eq!(hits(), before + 2);
        });
    }

    #[test]
    fn an_answer_under_a_short_budget_is_the_run_under_it() {
        let charged = on_thread(|| 1_000 - budgeted(1_000).1.0);
        for budget in 0..=charged + 1 {
            let run = on_thread(|| {
                let run = budgeted(budget);
                // A run with a refused charge is not kept.
                assert_eq!(kept(), usize::from(budget >= charged), "budget {budget}");
                run
            });
            let answer = on_thread(|| {
                lint_v2_source(SOURCE, NAME).expect("the source lints");
                let before = hits();
                let answer = budgeted(budget);
                assert_eq!(hits(), before + usize::from(budget > 0), "budget {budget}");
                answer
            });
            assert_eq!(answer, run, "budget {budget}");
        }
    }

    #[test]
    fn other_thread_modes_lint_modes_and_inputs_are_not_answered() {
        on_thread(|| {
            let run = lint_v2_source(SOURCE, NAME).expect("the source lints");
            let before = hits();
            {
                let _ambient = AmbientParamsGuard::set(true);
                lint_v2_source(SOURCE, NAME).expect("the source lints");
            }
            assert_eq!(hits(), before);
            // The default modes' run is still kept.
            assert_eq!(lint_v2_source(SOURCE, NAME).expect("the source lints"), run);
            assert_eq!(hits(), before + 1);
            {
                let _lift = LiftSyntaxGuard::set(true);
                lint_v2_source(SOURCE, NAME).expect("the source lints");
            }
            assert_eq!(hits(), before + 1);
            {
                let _overlay = OverlayLoweringGuard::set(true);
                lint_v2_source(SOURCE, NAME).expect("the source lints");
            }
            lint_v2_engine_fields(SOURCE, NAME).expect("the source lints");
            lint_v2_source(SOURCE, "other.antics").expect("the source lints");
            let with_path = LintInput {
                name: NAME.to_owned(),
                source: SOURCE.to_owned(),
                path: Some("synth_memo.antics".into()),
                pack_dir: None,
            };
            lint_v2_sources(std::slice::from_ref(&with_path)).expect("the source lints");
            let edited = SOURCE.replace("self.level = temp[0];", "self.level = 1;");
            lint_v2_source(&edited, NAME).expect("the source lints");
            assert_eq!(hits(), before + 1);
            // Those builds pushed the text's build out of the compiler's memo: the next one is
            // another base, so the kept run is not answered, and the run is kept again.
            assert_eq!(lint_v2_source(SOURCE, NAME).expect("the source lints"), run);
            assert_eq!(hits(), before + 1);
            assert_eq!(lint_v2_source(SOURCE, NAME).expect("the source lints"), run);
            assert_eq!(hits(), before + 2);
        });
    }

    #[test]
    fn runs_of_several_files_are_not_kept() {
        on_thread(|| {
            let input = |name: &str| LintInput {
                name: name.to_owned(),
                source: SOURCE.replace("SynthMemo", &name.replace(".antics", "")),
                path: None,
                pack_dir: None,
            };
            let inputs = [input("SynthA.antics"), input("SynthB.antics")];
            let first = lint_v2_sources(&inputs).expect("the sources lint");
            assert_eq!(kept(), 0);
            assert_eq!(lint_v2_sources(&inputs).expect("the sources lint"), first);
            assert_eq!(hits(), 0);
        });
    }
}
