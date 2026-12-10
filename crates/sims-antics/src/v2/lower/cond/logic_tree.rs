//! Mixed `&&` / `||` / `!` conditions as test-node jumps, without a `__cond` local.
//!
//! A condition such as `a && (b || c)` or `!(a && b) || c` is a tree of simple tests. Each
//! test is one node, whose true and false exits go to the next test to run, to the `then` arm,
//! or to the `else` arm. Lowering writes that graph directly: nested `if`s where operands must
//! all hold, and a labelled block `'l: { .. }` where several exits meet. A labelled block passes
//! an unlabelled `break` / `continue` on to the loop around it, so the arms may leave loops,
//! and the tree may sit in an inline helper, an `on_drop` closure or a `cancel_on_abort` loop.
//!
//! The tests keep their source order and short-circuit as written. A test whose operands an
//! earlier test decided is never reached: its setup lines sit after the branch that skips them.

use super::*;

/// How [`TreeLowerer::guard_tree`] sees a condition: two operands joined by `&&` / `||`, a
/// `!` over such a tree, or one simple test (a leaf, which may itself be `!(a == b)`).
enum Logic<'e> {
    Chain(V2BinOp, &'e V2Expr, &'e V2Expr),
    Not(&'e V2Expr),
    Leaf,
}

/// The shape of `e`, looking through `unsafe { }`. A `!` is part of the tree only over a tree:
/// over a test it is the test's own (`!(a == b)` is one node with its exits swapped, and
/// `!f()` lowers as [`TreeLowerer::try_lower_simple_air_cond`] lowers it).
fn logic(e: &V2Expr) -> Logic<'_> {
    match e.without_unsafe() {
        V2Expr::Binary {
            lhs,
            op: op @ (V2BinOp::And | V2BinOp::Or),
            rhs,
            ..
        } => Logic::Chain(*op, lhs, rhs),
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } if !matches!(logic(inner), Logic::Leaf) => Logic::Not(inner),
        _ => Logic::Leaf,
    }
}

/// The operands of `e`'s `op` chain, left to right, looking through `unsafe { }`.
fn chain_operands<'e>(e: &'e V2Expr, op: V2BinOp, out: &mut Vec<&'e V2Expr>) {
    match logic(e) {
        Logic::Chain(o, lhs, rhs) if o == op => {
            chain_operands(lhs, op, out);
            chain_operands(rhs, op, out);
        }
        _ => out.push(e),
    }
}

/// Whether `cond` is a tree [`TreeLowerer::try_lower_short_circuit_if`] does not take: a `!`
/// over `&&` / `||`, or an `&&` / `||` chain with such an operand (`a && (b || c)`). A flat
/// chain of tests keeps its own lowering, and so its bytes.
pub(in crate::v2::lower) fn is_logic_tree(cond: &V2Expr) -> bool {
    match logic(cond) {
        Logic::Leaf => false,
        Logic::Not(_) => true,
        Logic::Chain(op, ..) => {
            let mut operands = Vec::new();
            flatten_logic_chain(cond, op, &mut operands);
            operands.iter().any(|o| !matches!(logic(o), Logic::Leaf))
        }
    }
}

/// Where a test's exit goes: another test (by its index in source order), or an arm.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Exit {
    Test(usize),
    Then,
    Else,
}

/// Each test of `cond` in source order, with where its true and false exits go when the whole
/// condition's true outcome goes to `on_true` and its false outcome to `on_false`.
fn test_exits<'e>(
    cond: &'e V2Expr,
    on_true: Exit,
    on_false: Exit,
    out: &mut Vec<(&'e V2Expr, Exit, Exit)>,
) {
    match logic(cond) {
        Logic::Leaf => out.push((cond, on_true, on_false)),
        Logic::Not(inner) => test_exits(inner, on_false, on_true, out),
        Logic::Chain(op, lhs, rhs) => {
            let rhs_first = Exit::Test(out.len() + count_tests(lhs));
            if op == V2BinOp::And {
                test_exits(lhs, rhs_first, on_false, out);
            } else {
                test_exits(lhs, on_true, rhs_first, out);
            }
            test_exits(rhs, on_true, on_false, out);
        }
    }
}

fn count_tests(e: &V2Expr) -> usize {
    match logic(e) {
        Logic::Leaf => 1,
        Logic::Not(inner) => count_tests(inner),
        Logic::Chain(_, lhs, rhs) => count_tests(lhs) + count_tests(rhs),
    }
}

/// What [`TreeLowerer::guard_tree`] learns while it lowers the tests.
#[derive(Default)]
struct TreeTests {
    /// Per test in source order: whether its setup and test overwrite the last result first
    /// ([`air_leaf_ignores_last_result`]).
    ignores: Vec<bool>,
    /// Per test in source order: whether its node's exits are swapped (`!(a == b)`, `!f()`), so
    /// that the last result it leaves is the opposite of the test's value.
    swapped: Vec<bool>,
    /// The cursor state on the exits of the tests lowered so far: the tests only ever widen
    /// it, so each arm starts from it (`stack_obj_may_be_self`, `cursor_moved_here`).
    stack_self: bool,
    cursor_moved: bool,
}

/// Why [`TreeLowerer::guard_tree`] stopped: a test that is not one simple `.air` condition
/// (the tree then takes another lowering), or an error.
enum GuardStop {
    NotSimple,
    Error(Error),
}

impl From<Error> for GuardStop {
    fn from(e: Error) -> Self {
        Self::Error(e)
    }
}

type GuardResult = std::result::Result<(), GuardStop>;

/// The body [`TreeLowerer::guard_tree`] runs where its condition holds.
type GuardBody<'b, 'a> = dyn FnMut(&mut TreeLowerer<'a>, &mut TreeTests) -> GuardResult + 'b;

/// Whether every exit of the tree `cond` that leaves it (to `Then` or `Else`) from a test that
/// is not negated carries the last result the `__cond` lowering hands that arm: `then_last` /
/// `else_last` give it, or `None` where the arm overwrites the last result before anything
/// reads it. A test's node leaves its own result, the test's value. So the exits of a test
/// under an odd number of `!`s over the tree (`x == 0` in `!(x == 0 && y == 0)`) carry the
/// opposite of the condition's value.
///
/// Not compared:
/// - a test spelled negated (`!(a == b)`, `!f()`), whose node has its exits swapped: as in a
///   flat chain or a nested `if`, its exits carry its node's result (`negated_comparison`
///   notes where that is quiet);
/// - exits to another test: as in a flat chain, each test is entered from the one before it.
fn exits_keep_last_result(
    cond: &V2Expr,
    swapped: &[bool],
    then_last: Option<bool>,
    else_last: Option<bool>,
) -> bool {
    let mut exits = Vec::new();
    test_exits(cond, Exit::Then, Exit::Else, &mut exits);
    let keeps = |exit: Exit, last: bool| match exit {
        Exit::Test(_) => true,
        Exit::Then => then_last.is_none_or(|want| want == last),
        Exit::Else => else_last.is_none_or(|want| want == last),
    };
    exits
        .iter()
        .enumerate()
        .all(|(i, &(_, on_true, on_false))| {
            swapped.get(i).copied().unwrap_or(false)
                || (keeps(on_true, true) && keeps(on_false, false))
        })
}

impl<'a> TreeLowerer<'a> {
    /// `if cond { then } else { else }` (or the `if` expression of `result`) for a tree of
    /// `&&` / `||` / `!` ([`is_logic_tree`]) whose tests are each a simple `.air` condition,
    /// lowered as test-node jumps with no `__cond` local:
    /// - when the tree holds only if every operand of its top chain does (`a && (b || c)`):
    ///   `'j: { <tests>{ then; break 'j; } else }`;
    /// - when one operand suffices (`(a && b) || c`): `'j: { <negated tests>{ else; break 'j; }
    ///   then }`.
    ///
    /// Without an `else`, an `&&` tree is the nest of `if`s it spells (`if a { if b || c { .. }
    /// }`), so it builds the same bytes. Returns `false`, with nothing emitted, when the shape
    /// does not apply or a test is not simple.
    pub(in crate::v2::lower) fn try_lower_logic_tree_if(
        &mut self,
        cond: &V2Expr,
        then_body: ArmBody<'_>,
        else_body: ArmBody<'_>,
        mut result: Option<&mut MatchResult>,
    ) -> Result<bool> {
        if !is_logic_tree(cond) || self.env.reads_global_34 || self.folds_in_tree(cond) {
            return Ok(false);
        }
        // Whether the tree holds only if every operand of its top chain does.
        let mut pol = true;
        let mut top = cond;
        while let Logic::Not(inner) = logic(top) {
            pol = !pol;
            top = inner;
        }
        let all_of = matches!(logic(top), Logic::Chain(op, ..) if (op == V2BinOp::And) == pol);
        let (first, second) = if all_of {
            (then_body, else_body)
        } else {
            (else_body, then_body)
        };
        let is_empty = |b: ArmBody<'_>| matches!(b, ArmBody::Stmts([]));
        let always_leaves = |this: &Self, b: ArmBody<'_>| match b {
            ArmBody::Stmts(s) => !s.is_empty() && this.stmts_always_leave(s),
            ArmBody::Value(_) => false,
        };
        let (first_leaves, second_leaves) =
            (always_leaves(self, first), always_leaves(self, second));
        let needs_join = !is_empty(second) && !first_leaves;

        let marks_len = self.stmt_marks.len();
        let prefix = self.em.take();
        let mut trial = self.clone();
        self.em.set(prefix);
        let join = needs_join.then(|| trial.fresh("l_sc"));
        let facts = stmt::EnvFacts::take(self.env);

        let mut tests = TreeTests {
            stack_self: trial.stack_obj_may_be_self,
            cursor_moved: trial.cursor_moved_here,
            ..TreeTests::default()
        };
        // The cursor state after the first arm, when it falls through to the join.
        let mut after_first = None;
        if let Some(j) = &join {
            trial.open_block(j);
        }
        let guarded = trial.guard_tree(
            top,
            if all_of { pol } else { !pol },
            &mut tests,
            &mut |c, tests| {
                c.stack_obj_may_be_self = tests.stack_self;
                c.cursor_moved_here = tests.cursor_moved;
                c.lower_branch(first, result.as_deref_mut())?;
                if !first_leaves {
                    after_first = Some((c.stack_obj_may_be_self, c.cursor_moved_here));
                }
                if let Some(j) = &join {
                    c.emit(mir::Inst::brk(Some(j)));
                }
                Ok(())
            },
        );
        match guarded {
            Ok(()) => {}
            Err(GuardStop::NotSimple) => {
                facts.restore(self.env);
                return Ok(false);
            }
            Err(GuardStop::Error(e)) => {
                facts.restore(self.env);
                return Err(e);
            }
        }
        // Each arm is entered with the last result `__cond != 0` leaves it (`true` for `then`,
        // `false` for `else`) unless it overwrites it first; otherwise the tree keeps that
        // lowering.
        let after = self.next_ignores_last_result;
        let arm_last = |b: ArmBody<'_>, last: bool| match b {
            ArmBody::Stmts(s) if result.is_none() && self.stmts_ignore_last_result(s, after) => {
                None
            }
            _ => Some(last),
        };
        if !exits_keep_last_result(
            cond,
            &tests.swapped,
            arm_last(then_body, true),
            arm_last(else_body, false),
        ) {
            facts.restore(self.env);
            return Ok(false);
        }
        trial.stack_obj_may_be_self = tests.stack_self;
        trial.cursor_moved_here = tests.cursor_moved;
        trial.lower_branch(second, result.as_deref_mut())?;
        if join.is_some() {
            trial.close();
        }
        // The cursor state after the `if`: the union over the arms that fall through to it.
        let after_second =
            (!second_leaves).then_some((trial.stack_obj_may_be_self, trial.cursor_moved_here));
        if let Some(state) = after_first.or(after_second) {
            let (other_stack_self, other_cursor_moved) = after_second.unwrap_or(state);
            trial.stack_obj_may_be_self = state.0 | other_stack_self;
            trial.cursor_moved_here = state.1 | other_cursor_moved;
        }
        self.commit_trial(trial, marks_len);
        self.note_tree_negations(cond, &tests.ignores, then_body, else_body, result.is_some());
        Ok(true)
    }

    /// The exit test of `while cond { .. }` for a tree of `&&` / `||` / `!` ([`is_logic_tree`]):
    /// a `break` taken when the condition comes out false, falling through to the body when it
    /// comes out true, with no `__cond` local. Returns `None`, with nothing emitted, when the
    /// shape does not apply or a test is not simple; else the cursor state on the exits of the
    /// tests and, per test, whether it overwrites the last result first. `body_quiet` and
    /// `after_quiet` say whether the body and the code after the loop overwrite the last result
    /// before reading it: where one does not, each exit to it must carry the last result the
    /// `__wcond` lowering gives it (`false` into the body, `true` past the loop), or the loop
    /// keeps that lowering.
    ///
    /// A `!` over a flat chain (`while !(a && b)`) is left to the `__wcond` lowering, as the flat
    /// chain itself is (`while a && b`): the loop keeps its bytes, and so `loop { if a && b {
    /// break; } .. }` keeps its own spelling.
    pub(in crate::v2::lower) fn try_lower_logic_tree_exit(
        &mut self,
        cond: &V2Expr,
        body_quiet: bool,
        after_quiet: bool,
    ) -> Result<Option<(bool, bool, Vec<bool>)>> {
        let negated_flat_chain = matches!(logic(cond), Logic::Not(inner) if !is_logic_tree(inner));
        if negated_flat_chain
            || !is_logic_tree(cond)
            || self.env.reads_global_34
            || self.folds_in_tree(cond)
        {
            return Ok(None);
        }
        let marks_len = self.stmt_marks.len();
        let prefix = self.em.take();
        let mut trial = self.clone();
        self.em.set(prefix);
        let facts = stmt::EnvFacts::take(self.env);
        let mut tests = TreeTests {
            stack_self: trial.stack_obj_may_be_self,
            cursor_moved: trial.cursor_moved_here,
            ..TreeTests::default()
        };
        let guarded = trial.guard_tree(cond, false, &mut tests, &mut |c, tests| {
            c.stack_obj_may_be_self = tests.stack_self;
            c.cursor_moved_here = tests.cursor_moved;
            c.emit(mir::Inst::brk(None));
            Ok(())
        });
        if let Err(stop) = guarded {
            facts.restore(self.env);
            return match stop {
                GuardStop::NotSimple => Ok(None),
                GuardStop::Error(e) => Err(e),
            };
        }
        if !exits_keep_last_result(
            cond,
            &tests.swapped,
            (!body_quiet).then_some(false),
            (!after_quiet).then_some(true),
        ) {
            facts.restore(self.env);
            return Ok(None);
        }
        trial.stack_obj_may_be_self = tests.stack_self;
        trial.cursor_moved_here = tests.cursor_moved;
        self.commit_trial(trial, marks_len);
        Ok(Some((tests.stack_self, tests.cursor_moved, tests.ignores)))
    }

    /// Whether some operand of the tree `cond`, or the tree itself, is a constant
    /// ([`Self::try_eval_const_bool`], [`Self::try_fold_literal_cond`]): the `__cond` lowering
    /// folds it away and checks what it drops, so the tree keeps that lowering.
    fn folds_in_tree(&self, cond: &V2Expr) -> bool {
        if self.try_eval_const_bool(cond).is_some() || self.try_fold_literal_cond(cond).is_some() {
            return true;
        }
        match logic(cond) {
            Logic::Leaf => false,
            Logic::Not(inner) => self.folds_in_tree(inner),
            Logic::Chain(_, lhs, rhs) => self.folds_in_tree(lhs) || self.folds_in_tree(rhs),
        }
    }

    /// Runs `body` exactly when `cond` comes out `pol`; otherwise control falls through past
    /// what this emits. `body` is lowered once, after every test.
    /// - one test: `if test { body }` (its exits swapped for `pol == false`);
    /// - a chain that holds only if each operand comes out `pol` (`&&` for `true`, `||` for
    ///   `false`): each operand guards the next, then `body`;
    /// - a chain one operand of which suffices: `'l: { <cond guarded for !pol>{ break 'l; }
    ///   body }`.
    fn guard_tree(
        &mut self,
        cond: &V2Expr,
        pol: bool,
        tests: &mut TreeTests,
        body: &mut GuardBody<'_, 'a>,
    ) -> GuardResult {
        match logic(cond) {
            Logic::Not(inner) => self.guard_tree(inner, !pol, tests, body),
            Logic::Chain(op, ..) if (op == V2BinOp::And) == pol => {
                let mut operands = Vec::new();
                chain_operands(cond, op, &mut operands);
                self.guard_operands(&operands, pol, tests, body)
            }
            Logic::Chain(..) => {
                let label = self.fresh("l_sc");
                self.open_block(&label);
                self.guard_tree(cond, !pol, tests, &mut |c, _| {
                    c.emit(mir::Inst::brk(Some(&label)));
                    Ok(())
                })?;
                body(self, tests)?;
                self.close();
                Ok(())
            }
            Logic::Leaf => {
                // Any test lowered so far may have run before this one, or been skipped: the
                // test starts from the union of their cursor states, not the last one's.
                self.stack_obj_may_be_self = tests.stack_self;
                self.cursor_moved_here = tests.cursor_moved;
                let at = self.em.mark();
                let Some(test) = self.try_lower_simple_air_cond(cond)? else {
                    return Err(GuardStop::NotSimple);
                };
                tests
                    .ignores
                    .push(air_leaf_ignores_last_result(self.em.since(at), &test));
                tests.swapped.push(test.text().starts_with('!'));
                tests.stack_self |= self.stack_obj_may_be_self;
                tests.cursor_moved |= self.cursor_moved_here;
                self.open_if(if pol { test } else { test.swap_exits() });
                body(self, tests)?;
                self.close();
                Ok(())
            }
        }
    }

    /// [`Self::guard_tree`] for each of `operands` in turn, the next one inside the last.
    fn guard_operands(
        &mut self,
        operands: &[&V2Expr],
        pol: bool,
        tests: &mut TreeTests,
        body: &mut GuardBody<'_, 'a>,
    ) -> GuardResult {
        match operands {
            [] => body(self, tests),
            [first, rest @ ..] => self.guard_tree(first, pol, tests, &mut |c, tests| {
                c.guard_operands(rest, pol, tests, body)
            }),
        }
    }

    /// Notes, for `negated_comparison`, each `!(a op b)` test of a tree lowered by
    /// [`Self::try_lower_logic_tree_if`]: each of its exits goes to another test, quiet when
    /// that test overwrites the last result first (`ignores`), or to an arm, quiet when the arm
    /// does ([`Self::stmts_ignore_last_result`]). Under a value arm, every test is loud.
    fn note_tree_negations(
        &self,
        cond: &V2Expr,
        ignores: &[bool],
        then_body: ArmBody<'_>,
        else_body: ArmBody<'_>,
        has_result: bool,
    ) {
        let after = self.next_ignores_last_result;
        let arm_quiet = |b: ArmBody<'_>| match b {
            ArmBody::Stmts(s) if !has_result => self.stmts_ignore_last_result(s, after),
            _ => false,
        };
        self.note_exit_negations(cond, ignores, arm_quiet(then_body), arm_quiet(else_body));
    }

    /// Notes each `!(a op b)` test of `cond` with the quietness of its exits: a test's own
    /// (`ignores`), or `then_quiet` / `else_quiet` for the arms.
    pub(in crate::v2::lower) fn note_exit_negations(
        &self,
        cond: &V2Expr,
        ignores: &[bool],
        then_quiet: bool,
        else_quiet: bool,
    ) {
        let mut exits = Vec::new();
        test_exits(cond, Exit::Then, Exit::Else, &mut exits);
        let quiet = |exit: Exit| match exit {
            Exit::Test(k) => ignores.get(k).copied().unwrap_or(false),
            Exit::Then => then_quiet,
            Exit::Else => else_quiet,
        };
        for (test, on_true, on_false) in exits {
            self.note_negation(test, quiet(on_true), quiet(on_false));
        }
    }
}
