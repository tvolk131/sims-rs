//! A lift's memo of whole-file lint runs ([`lint_full`]): the passes lint the same text
//! again (each try's `before`, and the kept `after` that is the next try's `before`), and a
//! full lint builds the file once per byte proof it runs.
//!
//! A lint is a function of its text and the thread's state: its parse and lowering modes
//! and its trial budget. So the memo is on only inside a [`LintMemoScope`], which a lift
//! opens once it has set its modes, and off inside a [`LintMemoPause`], which every scope
//! that changes them, or starts a budget ([`sims_antics::v2::TrialBudgetGuard`]), opens: a
//! lint there charges the budget, and what it reports depends on what is left.
//!
//! A lift owns its thread's trial budget: it runs with none
//! ([`super::decompile_iff_to_v2_report`]), and its strict trials start and clear their own.
//! A budget its caller holds on the same thread is not one the lift honors, and the memo
//! does not see it either (no budget is read without being charged).

use sims_antics_lint::LintDiagnostic;
use std::cell::RefCell;
use std::collections::VecDeque;

/// The most texts the memo keeps, the oldest dropped first (a lift's file runs to some
/// hundreds of kilobytes).
const LINT_MEMO_TEXTS: usize = 32;

#[derive(Default)]
struct LintMemo {
    /// Paused scopes open on this thread ([`LintMemoPause`]).
    paused: usize,
    /// Each text linted, with its findings, most recent last.
    texts: VecDeque<(String, Vec<LintDiagnostic>)>,
}

thread_local! {
    static LINT_MEMO: RefCell<Option<LintMemo>> = const { RefCell::new(None) };
}

/// The guards' marker: a guard stays on the thread whose memo it opened or paused.
type ThreadBound = std::marker::PhantomData<*const ()>;

/// RAII scope of one lift in which [`lint_full`] keeps what it finds. A scope opened while
/// an outer one is paused starts paused, until that pause ends (which is after this scope).
pub(super) struct LintMemoScope {
    previous: Option<LintMemo>,
    _thread: ThreadBound,
}

impl LintMemoScope {
    pub(super) fn open() -> Self {
        Self {
            previous: LINT_MEMO.with(|m| {
                let paused = m.borrow().as_ref().map_or(0, |memo| memo.paused);
                m.replace(Some(LintMemo {
                    paused,
                    ..LintMemo::default()
                }))
            }),
            _thread: std::marker::PhantomData,
        }
    }
}

impl Drop for LintMemoScope {
    fn drop(&mut self) {
        LINT_MEMO.with(|m| *m.borrow_mut() = self.previous.take());
    }
}

/// RAII scope in which [`lint_full`] neither reads nor keeps a memo.
pub(super) struct LintMemoPause(ThreadBound);

impl LintMemoPause {
    pub(super) fn open() -> Self {
        LINT_MEMO.with(|m| {
            if let Some(memo) = m.borrow_mut().as_mut() {
                memo.paused += 1;
            }
        });
        Self(std::marker::PhantomData)
    }
}

impl Drop for LintMemoPause {
    fn drop(&mut self) {
        LINT_MEMO.with(|m| {
            if let Some(memo) = m.borrow_mut().as_mut() {
                memo.paused = memo.paused.saturating_sub(1);
            }
        });
    }
}

/// [`sims_antics_lint::lint_v2_source_for_lift`] of `text` as `decompiled.antics` (the full
/// lint, the joins of a branch written twice left to the common-tail rounds), once per text
/// in a [`LintMemoScope`] (a failed lint is not kept).
pub(super) fn lint_full(text: &str) -> sims_antics::error::Result<Vec<LintDiagnostic>> {
    let live = || LINT_MEMO.with(|m| m.borrow().as_ref().is_some_and(|memo| memo.paused == 0));
    if !live() {
        return sims_antics_lint::lint_v2_source_for_lift(text, "decompiled.antics");
    }
    let kept = LINT_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        let memo = m.as_mut()?;
        let at = memo.texts.iter().position(|(t, _)| t == text)?;
        let entry = memo.texts.remove(at)?;
        let diags = entry.1.clone();
        memo.texts.push_back(entry);
        Some(diags)
    });
    if let Some(diags) = kept {
        return Ok(diags);
    }
    let found = sims_antics_lint::lint_v2_source_for_lift(text, "decompiled.antics")?;
    LINT_MEMO.with(|m| {
        if let Some(memo) = m.borrow_mut().as_mut()
            && memo.paused == 0
        {
            if memo.texts.len() == LINT_MEMO_TEXTS {
                memo.texts.pop_front();
            }
            memo.texts.push_back((text.to_owned(), found.clone()));
        }
    });
    Ok(found)
}
