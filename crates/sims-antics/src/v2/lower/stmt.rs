//! Statement lowering: the statement dispatcher, range `for`, `let Some`, expression statements and
//! bitflag mutation.

use super::*;

mod analysis;
mod combinators;
mod const_branch;
pub(in crate::v2::lower) use const_branch::{CONST_BRANCH_BUDGET, EnvFacts};
mod dispatch;
mod expr_stmt;
mod guard;
pub(in crate::v2::lower) use guard::unknown_method;
mod lets;
mod loops;
mod min_max;
mod option;
mod option_helper;
pub(in crate::v2::lower) use option_helper::OPTION_NONE;
mod random_value;
pub(in crate::v2::lower) use random_value::RANDOM_NEVER_FAILS;
mod rel_value;

use combinators::iter_combinator;
pub(in crate::v2::lower) use combinators::{is_object_search, iter_combinator_misuse};
pub(in crate::v2) use option::OPTION_ADAPTERS;
pub(in crate::v2::lower) use option::is_unwrap_adapter;

impl<'a> TreeLowerer<'a> {
    pub(super) fn lower_stmts(&mut self, stmts: &[V2Stmt]) -> Result<()> {
        let after_block = self.next_ignores_last_result;
        // Guards a release below the top level of their scope consumed: the rest of this block
        // returns on every path, so they are live again where the lowering goes on.
        let mut released: Vec<&str> = Vec::new();
        let mut res = Ok(());
        for (i, stmt) in stmts.iter().enumerate() {
            self.next_ignores_last_result =
                self.stmts_ignore_last_result(&stmts[i + 1..], after_block);
            if let V2Stmt::Release { nested: true, .. } = stmt {
                match self.check_nested_release(stmt, &stmts[i + 1..]) {
                    Ok(name) => released.push(name),
                    Err(e) => {
                        res = Err(e);
                        break;
                    }
                }
            }
            if let Err(e) = self.lower_stmt(stmt) {
                res = Err(e);
                break;
            }
        }
        for name in released.into_iter().rev() {
            self.restore_released(name);
        }
        self.next_ignores_last_result = after_block;
        res
    }

    pub(super) fn lower_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        let desugared = std::mem::take(&mut self.desugared_stmt);
        if !desugared && self.any_option_helper {
            self.check_bare_option_helpers(stmt)?;
        }
        // A `Some` local waits for the call its desugared statement tests. A statement of the
        // source lowered meanwhile (an arm a branch lowering captures before the condition's
        // helper) runs its own calls, which must not take it.
        let waiting = if desugared {
            None
        } else {
            self.pending_option_slot.take()
        };
        let r = self.lower_checked_stmt(stmt);
        if waiting.is_some() {
            debug_assert!(self.pending_option_slot.is_none());
            self.pending_option_slot = waiting;
        }
        r
    }

    fn lower_checked_stmt(&mut self, stmt: &V2Stmt) -> Result<()> {
        self.reject_ambient_params(stmt)?;
        self.check_with_temps_callees(stmt)?;
        // `let x = Rel::..().get();` and the `try_get()` patterns: the out-parameter form.
        if let Some(stmts) = self.rewrite_rel_value_form(stmt)? {
            return stmts.iter().try_for_each(|s| self.lower_desugared_stmt(s));
        }
        // `f(..).is_some()` / `.is_none()` lower as the conditions `f(..)` / `!f(..)`.
        if let Some(rewritten) = self.rewrite_option_tests(stmt)? {
            return self.lower_desugared_stmt(&rewritten);
        }
        if let Some(split) = self.split_inline_specialization(stmt)? {
            return self.lower_desugared_stmt(&split);
        }
        // `Anim::new(match s { .. }).play();`: the call in each arm of its constant argument.
        if self.distribute_const_branch(stmt)? {
            return Ok(());
        }
        // A binding allocated after its statement's nested bodies (`let Some`'s `else`) keeps its
        // own statement as its declaration origin, so the span is restored on the way out.
        let outer = self
            .stmt_span
            .replace(crate::v2::specialize::stmt_span(stmt));
        // A saved-`self` fact holds past the statement only if the statement itself set it
        // last, or it held before the statement and nothing in it wrote the word: one a nested
        // body set (one arm of an `if`, a loop body, a block a `break` may leave early) may not
        // hold on the other paths.
        let entry_saved_self = self.saved_self_locals.clone();
        let outer_own = self.own_saved_self.take();
        let outer_removed = std::mem::take(&mut self.removed_saved_self);
        let lowered = self.lower_stmt_at(stmt);
        let own = std::mem::replace(&mut self.own_saved_self, outer_own);
        let removed = std::mem::replace(&mut self.removed_saved_self, outer_removed);
        self.saved_self_locals.retain(|name| {
            own.as_ref() == Some(name)
                || (entry_saved_self.contains(name) && !removed.contains(name))
        });
        self.removed_saved_self.extend(removed);
        self.stmt_span = outer;
        lowered
    }
}

/// The one argument a bitflags list method (`set_all`, `clear_all`, `contains_all`,
/// `contains_any`) stands for: its flags joined by `|`, folded left as `A | B | C` parses, so
/// the list form lowers exactly as the single-argument method over that union. An empty list
/// is refused: it names no flag, and `contains_all([])` / `contains_any([])` would be a
/// constant answer.
pub(super) fn fold_flag_list(method: &str, args: &[CallArg], span: Span) -> Result<CallArg> {
    let mut items = args.iter();
    let Some(first) = items.next() else {
        return Err(Error::at(
            span,
            format!("'.{method}([])' names no flags: list at least one ('.{method}([A])')"),
        ));
    };
    let value = items.fold(first.value.clone(), |lhs, a| V2Expr::Binary {
        span: a.value.span(),
        lhs: Box::new(lhs),
        op: V2BinOp::BitOr,
        rhs: Box::new(a.value.clone()),
    });
    Ok(CallArg {
        span: first.span,
        value,
    })
}

/// How each atom of a loop body uses a counter `cell` (spelled as `.air` spells it).
#[derive(Clone, Copy)]
enum CellUse {
    /// The body stores into `cell` ([`air_writes_cell`]).
    Writes,
    /// Every use of `cell` in the body is a read ([`counter_only_read`]).
    OnlyRead,
}

/// Whether `use_` holds for every atom of `events` (`Writes`: for some atom). A typed atom is
/// read by its parts; a [`mir::InstForm::Text`] atom, a call holding a raw operand, and a raw
/// region by their spelling ([`text_writes_cell`], [`text_only_reads`]), line by line.
fn body_uses_cell(events: &[mir::Event], cell: &str, use_: CellUse) -> bool {
    let is = |o: &mir::Opnd| !o.is_raw() && o.to_string() == cell;
    let by_text = |text: &str| match use_ {
        CellUse::Writes => text_writes_cell(text, cell),
        CellUse::OnlyRead => text_only_reads(text, cell),
    };
    // A measure's `from:` operand and the input of a statement `idle(cell);` or
    // `random(.., cell);` are only read; a primitive's output argument (`dest: temp[0]`) writes.
    let call = |c: &mir::Call, statement: bool| -> bool {
        if c.operands().any(|(_, a)| a.is_raw()) {
            return by_text(&c.text());
        }
        match use_ {
            CellUse::Writes => c.keyed.iter().any(|(key, a)| &**key == "dest" && is(a)),
            CellUse::OnlyRead => {
                let last = c.args.len().wrapping_sub(1);
                c.args.iter().enumerate().all(|(k, a)| {
                    !is(a)
                        || (statement && &*c.name == "idle" && k == 0 && last == 0)
                        || (statement && &*c.name == "random" && k >= 1 && k == last)
                }) && c.keyed.iter().all(|(key, a)| !is(a) || &**key == "from")
            }
        }
    };
    let inst = |i: &mir::Inst| -> bool {
        match (i.form(), use_) {
            (mir::InstForm::Let { init, .. }, _)
                if init.as_ref().is_some_and(mir::Opnd::is_raw) =>
            {
                by_text(i.text())
            }
            (mir::InstForm::Assign { lhs, rhs, .. }, _) if lhs.is_raw() || rhs.is_raw() => {
                by_text(i.text())
            }
            (mir::InstForm::Call(c), _) => call(c, true),
            (mir::InstForm::Text(_), _) => by_text(i.text()),
            // `let cell = ..` and `cell OP ..` store into it.
            (mir::InstForm::Let { name, .. }, CellUse::Writes) => &**name == cell,
            (mir::InstForm::Assign { lhs, .. }, CellUse::Writes) => is(lhs),
            (mir::InstForm::Let { name, .. }, CellUse::OnlyRead) => &**name != cell,
            (mir::InstForm::Assign { lhs, .. }, CellUse::OnlyRead) => !is(lhs),
            (mir::InstForm::Return(_), _) => matches!(use_, CellUse::OnlyRead),
            (mir::InstForm::Break(label) | mir::InstForm::Continue(label), _) => match use_ {
                CellUse::Writes => false,
                CellUse::OnlyRead => label.as_deref() != Some(cell),
            },
        }
    };
    let cond = |c: &mir::Cond| -> bool {
        match c.form() {
            mir::CondForm::Compare { lhs, rhs, .. } if lhs.is_raw() || rhs.is_raw() => {
                by_text(c.text())
            }
            mir::CondForm::Text(_) => by_text(c.text()),
            mir::CondForm::Call { call: c, .. } => call(c, false),
            // `cell inc_lt ..` / `cell dec_gt ..` step it; any other compare reads it.
            mir::CondForm::Compare { lhs, op, .. } => {
                let steps = matches!(op.as_str(), "inc_lt" | "dec_gt");
                match use_ {
                    CellUse::Writes => steps && is(lhs),
                    CellUse::OnlyRead => !(steps && is(lhs)),
                }
            }
        }
    };
    let label = |l: Option<&str>| match use_ {
        CellUse::Writes => false,
        CellUse::OnlyRead => l != Some(cell),
    };
    let mut atoms = events.iter().map(|e| match e {
        mir::Event::Inst(i) => inst(i),
        mir::Event::If(c) | mir::Event::ElseIf(c) => cond(c),
        mir::Event::While { label: l, cond: c } => {
            // A bare `while true` neither reads nor writes `cell`.
            let c = c.as_ref().map_or(matches!(use_, CellUse::OnlyRead), cond);
            match use_ {
                CellUse::Writes => c,
                CellUse::OnlyRead => label(l.as_deref()) && c,
            }
        }
        mir::Event::Block(l) => label(Some(l)),
        mir::Event::Raw(region) => by_text(region.text()),
        mir::Event::Else | mir::Event::End => matches!(use_, CellUse::OnlyRead),
    });
    match use_ {
        CellUse::Writes => atoms.any(|w| w),
        CellUse::OnlyRead => atoms.all(|r| r),
    }
}

/// Whether every use of `cell` in a loop body is a read: the right side of an assignment or an
/// operator, a side of a comparison, or the input of `idle` / `random`. Anything else (a
/// primitive's argument, which may be an output) may write it.
fn counter_only_read(events: &[mir::Event], cell: &str) -> bool {
    body_uses_cell(events, cell, CellUse::OnlyRead)
}

/// Whether a loop body stores into `cell` (an assignment, compound assignment, or one of the
/// in-place operators `inc_lt` / `dec_gt` / `flag_set` / `flag_clear` / `sqrt` with `cell` on
/// the left). Calls and primitives that write temps as a side effect are not visible here.
fn air_writes_cell(events: &[mir::Event], cell: &str) -> bool {
    body_uses_cell(events, cell, CellUse::Writes)
}

/// [`counter_only_read`] of an atom by its `.air` spelling.
fn text_only_reads(air: &str, cell: &str) -> bool {
    const AFTER_READS: &[&str] = &["==", "!=", "<=", ">=", "<", ">", "flag_test"];
    const BEFORE_READS: &[&str] = &[
        "=",
        "<",
        ">",
        "flag_test",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
        // A measure's `from:` operand (Get Direction To, Get Distance To) is only read.
        "from:",
    ];
    air.match_indices(cell).all(|(at, _)| {
        // A longer name that merely contains `cell` (`__v_i_10` for `__v_i_1`) is not a use.
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if air[..at]
            .chars()
            .next_back()
            .is_some_and(|c| is_word(c) || c == '.')
            || air[at + cell.len()..].chars().next().is_some_and(is_word)
        {
            return true;
        }
        let before = air[..at].trim_end();
        let after = air[at + cell.len()..].trim_start();
        let line = before.rsplit('\n').next().unwrap_or("").trim_start();
        BEFORE_READS.iter().any(|op| before.ends_with(op))
            || (AFTER_READS.iter().any(|op| after.starts_with(op)) && !after.starts_with("<<="))
            || (line == "idle(" && after.starts_with(')'))
            || (line.starts_with("random(") && line.ends_with(',') && after.starts_with(')'))
    })
}

/// [`air_writes_cell`] of an atom by its `.air` spelling.
fn text_writes_cell(air: &str, cell: &str) -> bool {
    const WRITES: &[&str] = &[
        ":=",
        "=",
        "+=",
        "-=",
        "*=",
        "/=",
        "%=",
        "&=",
        "|=",
        "^=",
        "<<=",
        ">>=",
        "inc_lt",
        "dec_gt",
        "flag_set",
        "flag_clear",
        "sqrt",
    ];
    air.match_indices(cell).any(|(at, _)| {
        let before_ok = air[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            && air[at + cell.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let op = air[at + cell.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("");
        // A primitive's output argument (`dest: temp[0]`) writes it too.
        let is_dest = air[..at].trim_end().ends_with("dest:");
        before_ok && (WRITES.contains(&op) || is_dest)
    })
}

/// `e as i16 as i16 ..` → `e` and the span of the outermost cast, if there is one.
fn peel_as_i16(mut expr: &V2Expr) -> (&V2Expr, Option<Span>) {
    let mut at = None;
    while let V2Expr::Unary {
        span,
        op: V2UnaryOp::AsI16,
        inner,
    } = expr
    {
        at.get_or_insert(*span);
        expr = inner;
    }
    (expr, at)
}

/// The builtins `lower_expr_stmt` dispatches before user helpers: a statement `name(..);`
/// runs the builtin even when a helper has the name. Keep in step with its match.
const STMT_BUILTINS_BEFORE_HELPERS: &[&str] = &[
    "sleep",
    "idle",
    "play_sound",
    "stop_all_sounds",
    "debit_funds",
    "credit_funds",
    "destroy_self",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
];

/// Why an `if let Some(..) = ..` scrutinee is refused.
const IF_LET_NEEDS_OPTION_TREE: &str = "'if let Some(v) = ..' needs a call to a tree returning 'Option<T>' with '#[ret(temp = N)]'; find_best_object, CreateObject::typed::<T>(), and run_functional bind with 'let Some(v) = .. else { .. }'";

/// The target of a one-line `.air` assignment `target op value`, where `op` is one of
/// [`mir::ASSIGN_OPS`] outside any bracket: `scope(22, 0) := 7` → `scope(22, 0)`. Unlike
/// [`mir::classify`], which leaves a bracketed target to the optimizer as an unknown line, this
/// accepts every target the assembler does. `None` when the line is not an assignment (a call,
/// a comparison, a string).
fn air_assign_target(body: &str) -> Option<&str> {
    if body.contains('"') {
        return None;
    }
    let mut depth = 0i32;
    for (i, c) in body.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                let rest = &body[i + 1..];
                let op = rest.split(' ').next().unwrap_or("");
                if mir::ASSIGN_OPS.contains(&op) && rest.len() > op.len() {
                    let lhs = &body[..i];
                    return (!lhs.is_empty()).then_some(lhs);
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

/// Whether `place op= value;` may be written in each branch of an `if` or arm of a `match`
/// (`parts`: its condition or scrutinee and its values) instead of through a scratch copy, with
/// nothing to tell the two apart:
/// - a store that cannot trap or fault, which would leave a different last result: a cell
///   [`in_place_cell`] accepts, and no `/=` or `%=` (nor a flag op);
/// - nothing in the parts that calls or holds a block, which may move the cursor or set the
///   index of a place the compiler tracks, as an inlined helper may.
fn in_place_if_store(air: &str, op: V2AssignOp, parts: &[&V2Expr]) -> bool {
    if !matches!(
        op,
        V2AssignOp::Set
            | V2AssignOp::Add
            | V2AssignOp::Sub
            | V2AssignOp::Mul
            | V2AssignOp::BitAnd
            | V2AssignOp::BitOr
            | V2AssignOp::BitXor
    ) || !in_place_cell(air)
    {
        return false;
    }
    let mut calls = false;
    for part in parts {
        crate::v2::specialize::visit_expr(part, &mut |e| {
            calls |= matches!(
                e,
                V2Expr::Call { .. }
                    | V2Expr::MethodCall { .. }
                    | V2Expr::Try { .. }
                    | V2Expr::Block { .. }
                    | V2Expr::Closure { .. }
            );
        });
    }
    !calls
}

/// The literal index of `air` if it is `base[N]`.
fn literal_index<'a>(air: &'a str, base: &str) -> Option<&'a str> {
    air.strip_prefix(base)?
        .strip_prefix('[')?
        .strip_suffix(']')
        .filter(|index| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
}

/// The cells an in-place `if` store reached before Wave 9A-1: a local, or `temp[N]`,
/// `local[N]`, `param[N]` or `my.attr[N]` with a literal index. Their `i16` stores keep the
/// lowering they had, a folded test included.
fn v2_21_in_place_cell(air: &str) -> bool {
    match air.split_once('[') {
        None => !air.contains('.') && !air.contains('(') && air != "stack_obj",
        Some((base, _)) => {
            matches!(base, "temp" | "local" | "param" | "my.attr")
                && literal_index(air, base).is_some()
        }
    }
}

/// Whether an in-place `if` or `match` store to `air` of type `ty` is one v2.21 already made:
/// an `i16` [`v2_21_in_place_cell`]. A folded test or scrutinee keeps that lowering there;
/// elsewhere it keeps the scratch form, which stores the one value with no staging.
fn v2_21_in_place_target(air: &str, ty: &ValueType) -> bool {
    *ty == ValueType::I16 && v2_21_in_place_cell(air)
}

/// A cell whose store cannot trap or fault: a [`v2_21_in_place_cell`], or the running object's
/// own data word `my.data[N]` (`my.cook_score` is `my.data[32]`), short of:
/// - words 2, 3 and 11 (the container, its slot and the object's ID), which trap on a changed
///   value;
/// - word 25 (the lockout), whose resolve wakes the object, which may fault;
/// - word 64 and up: the engine bounds the index at 72 and creates 72 words, but a smaller
///   block (64 words) is not ruled out.
fn in_place_cell(air: &str) -> bool {
    if v2_21_in_place_cell(air) {
        return true;
    }
    let air = canonical_air_cell(air);
    literal_index(&air, "my.data")
        .and_then(|index| index.parse::<u16>().ok())
        .is_some_and(|index| index < 64 && !matches!(index, 2 | 3 | 11 | 25))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The typed counter scans read each atom as its spelling's text scan does.
    #[test]
    fn typed_counter_scans_match_the_spelling() {
        use mir::{Call, Cond, Inst, Opnd};
        let insts = [
            Inst::store("x", ":=", 1),
            Inst::store("y", ":=", "x"),
            Inst::store("x", "+=", 1),
            Inst::store("x", "-=", "y"),
            Inst::store("y", "|=", "x"),
            Inst::store("x", "flag_set", 4),
            Inst::let_("x", 3),
            Inst::let_("y", "x"),
            Inst::prim("idle", vec![Opnd::of("x")]),
            Inst::prim("random", vec![Opnd::temp(1), Opnd::of("x")]),
            Inst::prim("random", vec![Opnd::of("x"), Opnd::int(5)]),
            Inst::call(Call::new("f").key("dest", "x")),
            Inst::call(Call::new("f").key("from", "x")),
            Inst::call(Call::new("f").arg("x")),
            Inst::store("y", ":=", "x_1"),
            Inst::cont(Some("x")),
        ];
        let conds = [
            Cond::cmp("x", "==", 0),
            Cond::negate(Cond::cmp("x", ">=", 3)),
            Cond::cmp("y", "<", "x"),
            Cond::cmp("x", "inc_lt", 8),
            Cond::cmp("x", "dec_gt", 0),
            Cond::call(Call::new("f").arg("x")),
        ];
        let events = insts
            .into_iter()
            .map(mir::Event::Inst)
            .chain(conds.into_iter().map(mir::Event::If));
        for event in events {
            let text = event.line().into_owned();
            let text = text
                .strip_prefix("if ")
                .and_then(|t| t.strip_suffix(" {"))
                .unwrap_or(&text);
            let one = [event];
            assert_eq!(
                counter_only_read(&one, "x"),
                text_only_reads(text, "x"),
                "reads {text}"
            );
            assert_eq!(
                air_writes_cell(&one, "x"),
                text_writes_cell(text, "x"),
                "writes {text}"
            );
        }
    }

    /// In-place `if` stores reach only cells whose store cannot trap: the running object's
    /// own words with a literal index, short of the guarded data words, the lockout word and
    /// word 64.
    #[test]
    fn in_place_if_stores_reach_only_cells_that_cannot_trap() {
        for air in [
            "x",
            "temp[0]",
            "local[3]",
            "param[1]",
            "my.attr[9]",
            "my.data[0]",
            "my.data[7]",
            "my.data[63]",
            "my.cook_score",
            "my.room",
        ] {
            assert!(in_place_if_store(air, V2AssignOp::Set, &[]), "{air}");
        }
        for air in [
            "stack_obj",
            "stack_obj[0]",
            "my.data",
            "my.data[]",
            "my.data[2]",
            "my.data[3]",
            "my.data[11]",
            "my.id",
            "my.data[25]",
            "my.in_use",
            "my.data[64]",
            "my.data[71]",
            "stack.cook_score",
            "my.priority",
            "my.data[72]",
            "my.data[99999]",
            "my.data[temp[0]]",
            "my.attr[temp[0]]",
            "stack_obj.data[7]",
            "stack_obj.attr[1]",
            "my.person[9]",
            "global[5]",
            "my.motive[0]",
        ] {
            assert!(!in_place_if_store(air, V2AssignOp::Set, &[]), "{air}");
        }
        assert!(!in_place_if_store("my.data[7]", V2AssignOp::Div, &[]));
    }
}
