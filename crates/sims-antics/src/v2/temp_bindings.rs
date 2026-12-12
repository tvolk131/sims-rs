//! Temp-bound variables (v3.1 Wave 4B): `#[temp(N)] let [mut] name [: i16] = init;` and
//! `#[temp(N)] let [mut] name: i16;`.
//!
//! The variable is a name for the register `temp[N]` itself, not a word of its own: the
//! `let` is the store `temp[N] = init;` (the uninitialized form stores nothing), and every
//! later mention of the name, to the last statement of its block that names it, is
//! `temp[N]`. So the form builds exactly the nodes the register spelling builds, and a tree
//! keeps its temps where its callers and callees look for them while its source names what
//! they hold (`let roll = random(4); match roll { .. }`).
//!
//! A temp is shared with every tree the frame calls, so the name only holds its value while
//! nothing else writes the register. Between the `let` and the last mention (its live range),
//! [`check_binding`] (run by the desugar, `expand_temp_bindings`) refuses:
//!
//! * a read of the name where the register may no longer hold it: after a call (any call but
//!   the builtin draw `random(..)`, which writes only its destination, a bitflags test
//!   such as `flags.contains(F)`, which writes nothing, as `flags.has_bit(N)`, and `a.min(b)` /
//!   `a.max(b)`, which write only their destination or a local of their own; a file
//!   declaring or importing its own `random` has no draw), a raw block, a write through a computed index
//!   (`temp[i] = ..`) or a reference (`*p = ..`: an inline helper's `&mut` parameter may be a
//!   caller's temp), a dynamic-sprite read by an index other than a register (staged in
//!   `temp[0]`), a lock block, a loop step that may write the temps (an object walk, an
//!   animation, a `#[temp(N)]` counter), or another `#[temp(N)]` `let`. A store to the name
//!   (`name = v;`, or a call's `&mut name` destination the call always writes, last in its
//!   statement) makes it hold a value again: a call that may read its destination first
//!   (`inc_lt`, a helper or tree) reads the name, and one that writes it on one edge alone
//!   (`Rel::..try_get`, `std::rel`'s `try_daily` and kin when true, `Anim::..step` when false)
//!   stores it on that edge of the `if` / `while` it tests. The built-in `try_get` and try
//!   helpers fail before they write anything (`sims-vm` `primitives/relationship.rs`), so on
//!   an `if`'s false edge of one whose operands run nothing the register keeps what it held
//!   (`if try_lifetime(&mut name) { .. } else if name <= -50 { .. }`), as on the edge of `&&`
//!   / `||` that goes on to the right (`!try_daily(&mut other) || name > 0`). An `if` / `match` joins its
//!   branches, and a loop its passes, so a read is accepted only where every path to it holds
//!   the value;
//! * a read the statement's own calls may run before: a node's nested calls run before it
//!   reads its operands, so the name is refused beside a call (`name + f()`), after the call
//!   on the left of `&&` / `||` or in an `if` / `match` expression's test, and in a staged list
//!   argument (`[a, name]`); a call's own arguments, and the left of `&&` / `||`, read first.
//!   The right of `&&` runs only where its left held, and the right of `||` only where it
//!   failed: where the left surely stored the name on that edge, with nothing after the store
//!   that may write the temps (`try_daily(&mut name) && name > 80`, `!try_daily(&mut name) ||
//!   name > 10`), the right reads that store, a declared binding's included. A `Rel` chain's
//!   constructor and modifiers run nothing (it lowers to one Relationship node, which reads
//!   their operands as it reads the terminal's), so `Rel::to_me().set(name)` reads the name
//!   before anything of its statement runs. Both hold only where `Rel` and the try helpers
//!   are the built-in ones (`UserRelGuard`);
//! * a read in a statement that stages a word over the register first (`temps(..)` with
//!   another value at place `N`, or `.add_index(n)` for `temp[0]`). The name itself at its
//!   own place in `temps(..)` stores nothing ([`super::temp_args`]), so the words staged on
//!   branches before a pass-through call are named by their bindings;
//! * `temp[N]` spelled out (it is the name), another `#[temp(N)]` binding (except as the
//!   live range's last statement), a rebinding of the name, a closure or a diverging
//!   `{ .. }` branch naming it, a raw block naming it, a raw jump label, and any `on_drop`
//!   guard (its closure runs at its scope's end, on every path leaving it).
//!
//! A tree some entry may reach past a binding's store takes none (`refuse_skipped_stores`,
//! run by the cursor desugar): one whose raw code branches to a node by number, and an
//! indexed tree (`kind = 4`).
//!
//! A later `let` of the same name at the top level of the block ends the scope (its
//! initializer still reads this binding), as shadowing does.

use crate::error::{Error, Result, Span};
use crate::v2::analysis::ast_walk::{stmt_blocks, stmt_exprs, subexprs, walk_expr, walk_stmts};
use crate::v2::ast::{
    CallArg, ForEachIter, GuardInit, OnLocked, V2AssignOp, V2BinOp, V2Expr, V2Stmt, V2Type,
    V2UnaryOp,
};
use crate::v2::temp_args;

/// The builtin that writes only its destination (`crates/sims-vm/src/primitives/random.rs`).
const DRAW: &str = "random";

thread_local! {
    /// The file being desugared declares or imports a callable named `random`, which then
    /// is no draw: [`UserDrawGuard`].
    static USER_DRAW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The names of [`UNRESERVED_PURE_METHODS`] the file being desugared declares or imports a
    /// callable of, one bit each ([`pure_method_bits`]), which then may be a call:
    /// [`UserFlagTestGuard`].
    static USER_FLAG_TEST: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// The names of [`REL_NAMES`] the file being desugared may give a meaning of its own, one
    /// bit each: [`UserRelGuard`].
    static USER_REL: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// The file being desugared declares or imports a callable named as one of
    /// [`PLACE_BUILTINS`], which then is no builtin: [`UserPlaceGuard`].
    static USER_PLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The builtin stepping comparisons (`lower::builtins::format_step_test`): one primitive node
/// that reads its `&mut` place and then writes it, and writes nothing else.
const STEP_TESTS: [&str; 2] = ["inc_lt", "dec_gt"];

/// The builtins whose use of a `&mut` place the checks here take from the name alone: the
/// [`STEP_TESTS`], and the [`PURE_OUT`] builtins but `random` (which [`UserDrawGuard`] covers).
pub(crate) const PLACE_BUILTINS: [&str; 5] = [
    STEP_TESTS[0],
    STEP_TESTS[1],
    PURE_OUT[1],
    PURE_OUT[2],
    PURE_OUT[3],
];

/// Marks the file being desugared as one with a callable named as one of [`PLACE_BUILTINS`]
/// (which a call of that name then runs in place of the builtin): while it lives, such a call
/// is a call like any other to the checks here, and a `&mut name` it takes may be written
/// through after the call writes the temps ([`Effect::args`]).
pub(crate) struct UserPlaceGuard(bool);

impl UserPlaceGuard {
    pub(crate) fn set(user: bool) -> Self {
        Self(USER_PLACE.with(|c| c.replace(user)))
    }
}

impl Drop for UserPlaceGuard {
    fn drop(&mut self) {
        USER_PLACE.with(|c| c.set(self.0));
    }
}

/// Whether the call `e` is a builtin step test ([`STEP_TESTS`], [`UserPlaceGuard`]).
fn is_step_test(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Call { callee, .. }
        if matches!(callee.as_ref(), V2Expr::Ident(_, n) if STEP_TESTS.contains(&n.as_str())))
        && !user_place()
}

/// Whether a callable of the file may stand for a [`PLACE_BUILTINS`] name ([`UserPlaceGuard`]).
fn user_place() -> bool {
    USER_PLACE.with(std::cell::Cell::get)
}

/// Marks the file being desugared as one whose `random(..)` may be a callable of its own (a
/// tree, helper or import of that name), which may write any temp: while it lives, `random`
/// is a call like any other to the checks here and in [`super::temp_args`].
pub(crate) struct UserDrawGuard(bool);

impl UserDrawGuard {
    pub(crate) fn set(user: bool) -> Self {
        Self(USER_DRAW.with(|c| c.replace(user)))
    }
}

impl Drop for UserDrawGuard {
    fn drop(&mut self) {
        USER_DRAW.with(|c| c.set(self.0));
    }
}

/// The builtin methods that run no call whose names are not reserved builtins
/// (`lower::is_self_builtin_method`): the bitflags tests `intersects` and `is_empty`, and the
/// compares `min` and `max` (`lower::stmt::min_max`). A tree, helper or import of such a name
/// is called by `x.<name>(..)` in place of the builtin.
pub(crate) const UNRESERVED_PURE_METHODS: [&str; 4] = ["intersects", "is_empty", "min", "max"];

/// The bits of the [`UNRESERVED_PURE_METHODS`] that `named` holds, one per name in order.
pub(crate) fn pure_method_bits(named: impl Fn(&str) -> bool) -> u8 {
    UNRESERVED_PURE_METHODS
        .iter()
        .enumerate()
        .filter(|(_, n)| named(n))
        .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// Every bit of [`pure_method_bits`].
pub(crate) const ALL_PURE_METHODS: u8 = (1 << UNRESERVED_PURE_METHODS.len()) - 1;

/// Marks the names of [`UNRESERVED_PURE_METHODS`] the file being desugared has a callable of
/// ([`pure_method_bits`]): while it lives, a method call of such a name is a call like any
/// other to the checks here. Each name is its own: a file's `min` leaves `x.is_empty()` the
/// builtin.
pub(crate) struct UserFlagTestGuard(u8);

impl UserFlagTestGuard {
    pub(crate) fn set(user: u8) -> Self {
        Self(USER_FLAG_TEST.with(|c| c.replace(user)))
    }
}

impl Drop for UserFlagTestGuard {
    fn drop(&mut self) {
        USER_FLAG_TEST.with(|c| c.set(self.0));
    }
}

/// The names whose built-in meaning the checks here trust only where the file being desugared
/// gives them none of its own ([`UserRelGuard`]): the builder noun `Rel` and `std::rel`'s
/// [`REL_TRY_HELPERS`](crate::v2::analysis::definite_init::REL_TRY_HELPERS).
pub(crate) const REL_NAMES: [&str; 5] = [
    "Rel",
    "try_daily",
    "try_lifetime",
    "try_daily_to_me",
    "try_lifetime_to_me",
];

/// Every bit of [`REL_NAMES`]: no name of them is trusted.
pub(crate) const ALL_REL_NAMES: u8 = (1 << REL_NAMES.len()) - 1;

/// The bit of `name` among [`REL_NAMES`] (`0` for any other name).
pub(crate) fn rel_name_bit(name: &str) -> u8 {
    REL_NAMES
        .iter()
        .position(|n| *n == name)
        .map_or(0, |i| 1 << i)
}

/// Marks the names of [`REL_NAMES`] the file being desugared may give a meaning of its own
/// (`cursor::may_rebind_rel`: an item, member or import of that name, a glob of a module
/// outside `std` that an explicit `std::rel` import does not pin, or a scope whose calls may
/// resolve to members another file declares). While it lives, `Rel::..` with its bit is no
/// builder chain, and a try helper with its bit no `std::rel` helper, to the checks here: each
/// is a call like any other.
pub(crate) struct UserRelGuard(u8);

impl UserRelGuard {
    pub(crate) fn set(user: u8) -> Self {
        Self(USER_REL.with(|c| c.replace(user)))
    }
}

impl Drop for UserRelGuard {
    fn drop(&mut self) {
        USER_REL.with(|c| c.set(self.0));
    }
}

/// Whether `name` (one of [`REL_NAMES`]) means the built-in one ([`UserRelGuard`]).
fn builtin_rel(name: &str) -> bool {
    USER_REL.with(std::cell::Cell::get) & rel_name_bit(name) == 0
}

/// The compile-time operands of the `Rel` builder chain `e` (its constructor's and modifiers'
/// arguments), if `e` is one with the built-in meaning ([`builtin_rel`]), spelled with the
/// builder's own constructor, modifiers and terminal (`lower::builders::rel`).
///
/// The chain lowers to one Relationship node: its constructor and modifiers run nothing. They
/// name `stack_obj`, a local holding the other object, and constant column and flag numbers,
/// which the node reads as operands. `.on(o)` (`cursor`'s target step) moves the cursor to
/// `o` before the node: it writes `stack_obj` and no temp, and `o` is read as any operand is.
/// Only the terminal method is a node, and so the only part of the chain that runs. Any other
/// method makes it no such chain.
fn rel_chain_operands(e: &V2Expr) -> Option<Vec<&V2Expr>> {
    let chain = crate::v2::lower::extract_builder_chain(e)?;
    let builder = chain.noun == "Rel"
        && builtin_rel("Rel")
        && matches!(chain.ctor, "from_me" | "to_me" | "between")
        && chain.modifiers.iter().all(|(m, ..)| {
            matches!(
                *m,
                "column" | "neighborhood" | "legacy" | "flags" | "local" | "on"
            )
        })
        && matches!(chain.terminal, "get" | "try_get" | "set" | "try_set");
    builder.then(|| {
        chain
            .ctor_args
            .iter()
            .chain(
                chain
                    .modifiers
                    .iter()
                    .flat_map(|(_, args, _, _)| args.iter()),
            )
            .map(|a| &a.value)
            .collect()
    })
}

/// Whether `callee` is the builtin draw `random`: spelled so, in a file that declares no
/// callable of that name.
pub(crate) fn is_draw(callee: &V2Expr) -> bool {
    matches!(callee, V2Expr::Ident(_, n) if n == DRAW) && !USER_DRAW.with(std::cell::Cell::get)
}

/// The builtins that write a `&mut` destination without reading it, always
/// (`analysis::definite_init`).
const PURE_OUT: [&str; 4] = ["random", "distance_to", "direction_to", "direction_from"];

/// `obj.sprite_flags[i]` with an index other than a register (`temp[k]`, or `name`, the
/// binding's: another name may be a plain variable):
/// the lowering stages the index into `temp[0]` before the node that reads the flag
/// (`TreeLowerer::sprite_flag_cell`), a write the source does not spell.
pub(crate) fn stages_sprite_index(e: &V2Expr, name: &str) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if matches!(base.as_ref(), V2Expr::Field { field, .. } if field == "sprite_flags")
            && literal_temp(index.without_unsafe()).is_none_or(|k| k.is_none())
            && !matches!(index.without_unsafe(), V2Expr::Ident(_, n) if n == name))
}

/// How a call writes a `&mut` destination it takes (`analysis::definite_init` reads the same
/// builtins so).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Dest {
    /// Always, without reading it first: a pure-out builtin, a builder chain's output.
    Out,
    /// After it may read it: a helper, tree or builtin taking `&mut T` (`inc_lt`).
    InOut,
    /// Only when it returns true (`Rel::..try_get`, `std::rel`'s `try_daily` and kin).
    OnTrue,
    /// Only when it returns false (`Anim::..step`, on the event edge).
    OnFalse,
    /// Perhaps, on either edge (`Anim::..play`, an object creation).
    Maybe,
}

/// The [`Dest`] of the call `e`.
fn dest_kind(e: &V2Expr) -> Dest {
    match e {
        V2Expr::Call { callee, .. } => match callee.as_ref() {
            V2Expr::Ident(_, f) if PURE_OUT.contains(&f.as_str()) => {
                if f == DRAW && !is_draw(callee) || f != DRAW && user_place() {
                    Dest::InOut
                } else {
                    Dest::Out
                }
            }
            V2Expr::Ident(_, f)
                if crate::v2::analysis::definite_init::REL_TRY_HELPERS.contains(&f.as_str())
                    && builtin_rel(f) =>
            {
                Dest::OnTrue
            }
            _ => Dest::InOut,
        },
        V2Expr::MethodCall {
            receiver, method, ..
        } => {
            // A builder chain starts at a `Noun::new(..)`-style call of a path.
            let mut root = receiver.as_ref();
            while let V2Expr::MethodCall { receiver, .. } = root {
                root = receiver;
            }
            let noun = match root {
                V2Expr::Call { callee, .. } => match callee.as_ref() {
                    V2Expr::Path(_, segs) if segs.len() == 2 => segs[0].as_str(),
                    _ => return Dest::InOut,
                },
                _ => return Dest::InOut,
            };
            match (noun, method.as_str()) {
                ("Rel", _) if !builtin_rel("Rel") => Dest::InOut,
                ("Rel", "try_get") => Dest::OnTrue,
                ("Anim", "step") => Dest::OnFalse,
                ("Anim", "play") | ("CreateObject", _) => Dest::Maybe,
                _ => Dest::Out,
            }
        }
        _ => Dest::InOut,
    }
}

/// The edge of the test `e` on which a call has surely written `name` through its `&mut name`
/// destination (`Some(true)`: when the test holds), with nothing run after it that may write
/// the temps.
fn written_edge(e: &V2Expr, name: &str) -> Option<bool> {
    let e = e.without_unsafe();
    match e {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => written_edge(inner, name).map(|b| !b),
        V2Expr::Binary {
            lhs,
            op: op @ (V2BinOp::And | V2BinOp::Or),
            rhs,
            ..
        } => {
            // `a && b` holds when both ran and held, `a || b` fails when both ran and failed;
            // `b` runs after `a`.
            let both = *op == V2BinOp::Or;
            let rhs_edge = written_edge(rhs, name);
            if rhs_edge == Some(!both) {
                return rhs_edge;
            }
            (written_edge(lhs, name) == Some(!both) && !calls_in(rhs, name)).then_some(!both)
        }
        V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }
            if args.iter().any(|a| {
                matches!(a.value.without_unsafe(), V2Expr::MutRef { inner, .. }
                    if matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name))
            }) =>
        {
            match dest_kind(e) {
                Dest::OnTrue => Some(true),
                Dest::OnFalse => Some(false),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether `temp[k]` holds the binding's value on each edge of the test `e` (`(true edge, false
/// edge)`), given whether it held it before the test (`holds`).
///
/// A test that runs no call that may write the temps ([`calls_in`]) keeps what held before on
/// both edges. A built-in fail-if-missing read (`Rel::..try_get(&mut d)`, `std::rel`'s
/// `try_daily(&mut d)` and kin: [`quiet_try`]) is false only before it writes anything
/// (`sims-vm` `primitives/relationship.rs` returns `false` on a missing row ahead of its
/// store), so its false edge keeps what held, and its true edge holds the value only when it
/// stored the name itself (`d` is `name`). `!` swaps the edges; `a && b` and `a || b` run `b`
/// on `a`'s edge that goes on to it. Any other test with a call holds nothing on either edge.
fn test_edges(e: &V2Expr, name: &str, holds: bool) -> (bool, bool) {
    let e = e.without_unsafe();
    if !calls_in(e, name) {
        return (holds, holds);
    }
    match e {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => {
            let (t, f) = test_edges(inner, name, holds);
            (f, t)
        }
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And,
            rhs,
            ..
        } => {
            let (ta, fa) = test_edges(lhs, name, holds);
            let (tb, fb) = test_edges(rhs, name, ta);
            (tb, fa && fb)
        }
        V2Expr::Binary {
            lhs,
            op: V2BinOp::Or,
            rhs,
            ..
        } => {
            let (ta, fa) = test_edges(lhs, name, holds);
            let (tb, fb) = test_edges(rhs, name, fa);
            (ta && tb, fb)
        }
        _ => match quiet_try(e, name) {
            Some(stores_name) => (stores_name, holds),
            None => (false, false),
        },
    }
}

/// Whether the call `e` is a built-in fail-if-missing relationship read whose operands run
/// nothing ([`Dest::OnTrue`]: `Rel::..try_get(&mut d)` with the built-in `Rel`, or a
/// `std::rel` try helper, [`UserRelGuard`]), and if so whether its destination is `name`.
/// Such a call writes only its destination, and only when it returns true.
fn quiet_try(e: &V2Expr, name: &str) -> Option<bool> {
    if dest_kind(e) != Dest::OnTrue {
        return None;
    }
    let (heads, args) = match e {
        V2Expr::Call { callee, args, .. } if matches!(callee.as_ref(), V2Expr::Ident(..)) => {
            (Vec::new(), args)
        }
        V2Expr::MethodCall { args, .. } => (rel_chain_operands(e)?, args),
        _ => return None,
    };
    let [dest] = args.as_slice() else {
        return None;
    };
    let V2Expr::MutRef { inner, .. } = dest.value.without_unsafe() else {
        return None;
    };
    if heads.iter().any(|h| calls_in(h, name)) || calls_in(inner, name) {
        return None;
    }
    Some(matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name))
}

/// The register words a binding cannot be named: substituting them would rewrite the
/// register spellings themselves.
const RESERVED: [&str; 6] = ["temp", "temps", "local", "param", "stack_obj", "self"];

/// A `#[temp(N)] let ..`.
struct TempLet<'s> {
    span: Span,
    name: &'s str,
    k: u8,
    ty: Option<&'s V2Type>,
    /// None for the uninitialized form.
    init: Option<&'s V2Expr>,
}

fn temp_let(s: &V2Stmt) -> Option<TempLet<'_>> {
    match s {
        V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty,
            init,
            temp: Some(k),
            ..
        } => Some(TempLet {
            span: *span,
            name,
            k: *k,
            ty: ty.as_ref(),
            init: Some(init),
        }),
        V2Stmt::LetUninit {
            span,
            name,
            ty,
            temp: Some(k),
            ..
        } => Some(TempLet {
            span: *span,
            name,
            k: *k,
            ty: Some(ty),
            init: None,
        }),
        _ => None,
    }
}

/// The register a `#[temp(N)] let` or `#[temp(N)] for` counter names, if `s` is one.
fn binds_temp(s: &V2Stmt) -> Option<u8> {
    match s {
        V2Stmt::Let { temp: Some(k), .. } | V2Stmt::LetUninit { temp: Some(k), .. } => Some(*k),
        V2Stmt::ForEach { iter, .. } => counter_temp(iter),
        _ => None,
    }
}

/// The temp a range loop keeps its counter in (`#[temp(N)] for`), through `.take(n)`.
fn counter_temp(iter: &ForEachIter) -> Option<u8> {
    match iter {
        ForEachIter::Range { temp, .. } => *temp,
        ForEachIter::Take { inner, .. } => counter_temp(inner),
        _ => None,
    }
}

/// `temp[k]` at `at`.
fn register(at: Span, k: u8) -> V2Expr {
    V2Expr::Index {
        span: at,
        base: Box::new(V2Expr::Ident(at, "temp".to_owned())),
        index: Box::new(V2Expr::Int(at, i64::from(k))),
    }
}

/// `e` with each name of `bound` (a `#[temp(k)]` binding's, in its range) written as its
/// register `temp[k]`: the expression the desugar hands to lowering, so a fact lowering keys
/// by an expression's text matches the source's.
#[must_use]
pub fn as_registers(e: &V2Expr, bound: &[(String, u8)]) -> V2Expr {
    bound.iter().fold(e.clone(), |out, (name, k)| {
        crate::v2::specialize::subst_ident(&out, name, register(out.span(), *k))
    })
}

/// The literal register `temp[k]` an expression spells, if it is one.
fn literal_temp(e: &V2Expr) -> Option<Option<u8>> {
    let V2Expr::Index { base, index, .. } = e else {
        return None;
    };
    if !matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "temp") {
        return None;
    }
    Some(match index.without_unsafe() {
        V2Expr::Int(_, i) => u8::try_from(*i).ok(),
        _ => None,
    })
}

/// Rewrites each `#[temp(N)] let` of `list` (not of the lists nested in it) to the register it
/// names: the `let` to the store `temp[N] = init;` (the uninitialized form to nothing), and the
/// name, to the end of its scope, to `temp[N]`. Refuses a binding its live range does not
/// keep (the module docs).
pub(crate) fn expand_temp_bindings(list: &mut Vec<V2Stmt>) -> Result<()> {
    let mut i = 0;
    while i < list.len() {
        let Some(TempLet {
            span,
            name,
            k,
            init,
            ..
        }) = temp_let(&list[i])
        else {
            i += 1;
            continue;
        };
        let name = name.to_owned();
        let has_init = init.is_some();
        let end = check_binding(list, i)?;
        let pairs = [(name, register(span, k))];
        crate::v2::specialize::subst_stmts(&mut list[i + 1..end], &pairs)?;
        match std::mem::replace(&mut list[i], V2Stmt::Break { span, label: None }) {
            V2Stmt::Let { init, .. } if has_init => {
                list[i] = V2Stmt::Assign {
                    span,
                    target: register(span, k),
                    op: V2AssignOp::Set,
                    value: init,
                    pad4: None,
                };
                i += 1;
            }
            _ => {
                list.remove(i);
            }
        }
    }
    Ok(())
}

/// Checks the `#[temp(N)] let` at `list[i]` against its live range (the module docs), and
/// returns the end (exclusive) of the statements its name must be rewritten in: through the
/// last statement naming it.
pub fn check_binding(list: &[V2Stmt], i: usize) -> Result<usize> {
    let Some(TempLet {
        span,
        name,
        k,
        ty,
        init,
    }) = temp_let(&list[i])
    else {
        return Ok(i + 1);
    };
    if RESERVED.contains(&name) {
        return Err(Error::at(
            span,
            format!("a '#[temp(N)]' binding cannot be named '{name}': the name is a register word"),
        ));
    }
    if let Some(t) = ty
        && *t != V2Type::I16
    {
        return Err(Error::at(
            span,
            format!(
                "a '#[temp({k})]' binding is an i16 (temp[{k}] holds one word), not '{}'",
                t.display_name()
            ),
        ));
    }
    // A top-level `let` of the same name ends the scope; its initializer still reads this one.
    let shadow = list[i + 1..]
        .iter()
        .position(|s| matches!(s, V2Stmt::Let { .. } | V2Stmt::LetUninit { .. }) && s.binds(name))
        .map(|p| i + 1 + p);
    let scope_end = shadow.unwrap_or(list.len());
    let last = list[i + 1..scope_end]
        .iter()
        .rposition(|s| mentions(s, name))
        .map(|p| i + 1 + p);
    let shadow_reads = shadow.filter(|&j| match &list[j] {
        V2Stmt::Let { init, .. } => reads_expr(init, name),
        _ => false,
    });
    let end = match (shadow_reads, last) {
        (Some(j), _) => j + 1,
        (None, Some(l)) => l + 1,
        (None, None) => return Ok(i + 1),
    };
    let live = &list[i + 1..end];
    // Past its last mention the name is dead, and a nested block may bind it again.
    if let Some(at) = rebinding(&list[i + 1..end.min(scope_end)], name) {
        return Err(Error::at(
            at,
            format!(
                "'{name}' is bound again while its '#[temp({k})]' binding is still read after this: rename one"
            ),
        ));
    }
    if let Some(j) = shadow_reads
        && let Some(at) = stmt_blocks(&list[j])
            .into_iter()
            .find_map(|b| rebinding(b, name))
    {
        return Err(Error::at(
            at,
            format!(
                "'{name}' is bound again while its '#[temp({k})]' binding is still read after this: rename one"
            ),
        ));
    }
    for (n, s) in live.iter().enumerate() {
        refuse_in_range(s, name, k, n + 1 == live.len())?;
    }
    let mut flow = Flow {
        name,
        k,
        frames: Vec::new(),
        dry: false,
    };
    flow.block(live, init.is_some())?;
    Ok(end)
}

/// Refuses a `#[temp(N)]` binding of a tree some entry may reach past its store: a raw block
/// branching to a node by number (`-> true: 2`) may jump over it, and every node of an
/// indexed tree (`kind = 4`) is an entry.
pub(crate) fn refuse_skipped_stores(body: &[V2Stmt], indexed: bool) -> Result<()> {
    let mut binding = None;
    let mut by_number = false;
    walk_stmts(body, &mut |s| {
        if binding.is_none()
            && let Some(t) = temp_let(s)
        {
            binding = Some((t.span, t.k));
        }
        if let V2Stmt::RawAir { code, .. } = s {
            by_number |= crate::v2::lower::raw_jumps_by_number(code);
        }
    });
    let Some((at, k)) = binding else {
        return Ok(());
    };
    if indexed {
        return Err(Error::at(
            at,
            format!(
                "a '#[temp({k})]' binding cannot sit in an indexed tree ('kind = 4'): a call may enter it at any node, past the binding's store"
            ),
        ));
    }
    if by_number {
        return Err(Error::at(
            at,
            format!(
                "a '#[temp({k})]' binding cannot sit in a tree whose raw code branches to a node by number: the branch may skip the binding's store"
            ),
        ));
    }
    Ok(())
}

/// Whether `s` (nested statements and closures included) names `name`.
fn mentions(s: &V2Stmt, name: &str) -> bool {
    let mut found = false;
    walk_stmts(std::slice::from_ref(s), &mut |st| {
        for e in stmt_exprs(st) {
            found |= reads_expr(e, name);
        }
        if let V2Stmt::RawAir { code, .. } = st {
            found |= crate::v2::analysis::ast_walk::raw_names(code, name);
        }
    });
    found
}

/// Whether `e` names `name` (not as a callee), closure and branch bodies included.
fn reads_expr(e: &V2Expr, name: &str) -> bool {
    match e {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Call { callee, args, .. } => {
            !matches!(callee.as_ref(), V2Expr::Ident(..)) && reads_expr(callee, name)
                || args.iter().any(|a| reads_expr(&a.value, name))
        }
        V2Expr::Closure { param, body, .. } => {
            param != name && body.iter().any(|s| mentions(s, name))
        }
        V2Expr::Block { body, .. } => body.iter().any(|s| mentions(s, name)),
        _ => subexprs(e).into_iter().any(|c| reads_expr(c, name)),
    }
}

/// A statement of `list` (nested statements and closures included) that binds `name` again.
fn rebinding(list: &[V2Stmt], name: &str) -> Option<Span> {
    let mut at = None;
    walk_stmts(list, &mut |s| {
        if at.is_none() && s.binds(name) {
            at = Some(crate::v2::specialize::stmt_span(s));
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { span, param, .. } = x
                    && param == name
                {
                    at = at.or(Some(*span));
                }
            });
        }
    });
    at
}

/// Refuses what no statement of a live range may hold (the module docs): `last` is whether
/// `s` is the range's last statement, which may bind the register again.
fn refuse_in_range(s: &V2Stmt, name: &str, k: u8, last: bool) -> Result<()> {
    let mut err: Option<Error> = None;
    let mut first = true;
    walk_stmts(std::slice::from_ref(s), &mut |st| {
        if err.is_some() {
            return;
        }
        let top = std::mem::take(&mut first);
        if binds_temp(st) == Some(k) && !(top && last && matches!(st, V2Stmt::Let { .. })) {
            err = Some(Error::at(
                crate::v2::specialize::stmt_span(st),
                format!(
                    "temp[{k}] is bound again while '{name}' (its '#[temp({k})]' binding) is still read after this: end one range before the other starts"
                ),
            ));
            return;
        }
        match st {
            V2Stmt::RawAir { code, span } => {
                if crate::v2::lower::raw_defines_label(code) {
                    err = Some(Error::at(
                        *span,
                        format!(
                            "a raw block defining a jump label cannot sit in the range of the '#[temp({k})]' binding '{name}'"
                        ),
                    ));
                } else if crate::v2::analysis::ast_walk::raw_names(code, name) {
                    err = Some(Error::at(
                        *span,
                        format!(
                            "a raw block cannot name the '#[temp({k})]' binding '{name}': write 'temp[{k}]' there"
                        ),
                    ));
                }
            }
            V2Stmt::Guard {
                span,
                init: GuardInit::OnDrop { .. },
                ..
            } => {
                err = Some(Error::at(
                    *span,
                    format!(
                        "an 'on_drop' guard cannot sit in the range of the '#[temp({k})]' binding '{name}': its closure runs on every path leaving its scope, where it may write the register"
                    ),
                ));
            }
            _ => {}
        }
        for e in stmt_exprs(st) {
            if err.is_some() {
                return;
            }
            walk_expr(e, &mut |x| {
                if err.is_some() {
                    return;
                }
                if literal_temp(x) == Some(Some(k)) {
                    err = Some(Error::at(
                        x.span(),
                        format!(
                            "'temp[{k}]' is '{name}' here (its '#[temp({k})]' binding): write the name"
                        ),
                    ));
                } else if let V2Expr::Closure { span, .. } | V2Expr::Block { span, .. } = x
                    && reads_expr(x, name)
                {
                    err = Some(Error::at(
                        *span,
                        format!(
                            "a closure or diverging branch cannot name the '#[temp({k})]' binding '{name}'"
                        ),
                    ));
                }
            });
        }
    });
    err.map_or(Ok(()), Err)
}

/// What evaluating a statement's own expressions does to the binding.
///
/// The order the reads take against the calls is the lowering's: a node's nested calls run
/// before the node reads its operands (a call's arguments are read before it runs: an inline
/// helper snapshots one unless its body keeps the cell), `a && b` / `a || b` run `a` first,
/// and an `if` / `match` expression its test first; siblings run in no order the source
/// fixes.
#[derive(Default)]
struct Effect {
    /// The first read of the name.
    read: Option<Span>,
    /// The first read that may come after a call of the same statement.
    late: Option<Span>,
    /// The first write the register may see that does not store the name: a call other than
    /// the draw, a write through a computed index, a closure or a diverging branch.
    clobber: Option<Span>,
    /// The name is a call's `&mut` destination the call always writes (last, so it holds a
    /// value after), with nothing after it that may write the temps.
    stored: bool,
    /// A diverging branch (`{ ..; break; }`), which may leave any frame on any path.
    leaves: bool,
    /// Inside a part that may not run (the right of `&&` / `||`, an arm of an `if` / `match`
    /// expression): a destination written there is not surely written.
    maybe: u32,
    /// Inside the right of `&&` / `||` that runs right after a store of the name
    /// ([`Self::stored_expr`]): a `&mut name` passed to a call that may read it is late
    /// there, as everywhere after a call. An inline helper takes the register cell itself, so
    /// its body reads the name only after its own writes may have run.
    after_store: bool,
    /// The first `&mut name` passed to a call that takes the register cell itself and may
    /// write the temps before it reads it: an inline helper or tree, a file's own builtin
    /// name. Only a builtin step test ([`is_step_test`]) reads its place before it writes.
    aliased: Option<Span>,
}

/// Whether `e` is a builtin method that runs no call: a bitflags test (`flags.contains(F)`,
/// `.intersects(F)`, `.is_empty()`, `.contains_all([..])`, `.contains_any([..])`), lowered to
/// a `flag_test` or a compare on a local of its own, as `flags.has_bit(N)` is a `flag_test`,
/// or `a.min(b)` / `a.max(b)`, lowered to compares and stores into the destination or a local
/// of its own. It writes no temp; its receiver and arguments are walked as any operands are.
/// `contains`, `contains_all` and `contains_any` are reserved builtins on every receiver,
/// never a tree or helper call; the [`UNRESERVED_PURE_METHODS`] are builtins only in a file
/// with no callable of that name ([`UserFlagTestGuard`]).
fn is_pure_method(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { method, type_args, .. }
    if type_args.is_empty()
        && match method.as_str() {
            "contains" | "contains_all" | "contains_any" => true,
            m => {
                let bit = pure_method_bits(|n| n == m);
                bit != 0 && USER_FLAG_TEST.with(std::cell::Cell::get) & bit == 0
            }
        })
}

/// Whether evaluating `e` may run a call that writes the temps (any call but the draw and a
/// [`is_pure_method`], a closure, a diverging branch), or a dynamic-sprite read staging its index
/// in `temp[0]`.
fn calls_in(e: &V2Expr, name: &str) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= match x {
            V2Expr::Call { callee, .. } => !is_draw(callee),
            V2Expr::MethodCall { .. } => !is_pure_method(x),
            V2Expr::Closure { .. } | V2Expr::Block { .. } => true,
            _ => stages_sprite_index(x, name),
        };
    });
    found
}

impl Effect {
    /// The effect of `exprs`, evaluated in no fixed order (a statement's own expressions).
    fn of(exprs: &[&V2Expr], name: &str) -> Self {
        let mut fx = Self::default();
        fx.node(exprs, name, false);
        fx
    }

    /// `children`, evaluated in no fixed order and then read by their node: a read is late
    /// when another child calls (or `late`: a call ran before the node).
    fn node(&mut self, children: &[&V2Expr], name: &str, late: bool) {
        let calls: Vec<bool> = children.iter().map(|c| calls_in(c, name)).collect();
        let n = calls.iter().filter(|c| **c).count();
        for (c, own) in children.iter().zip(&calls) {
            let stored = std::mem::take(&mut self.stored);
            self.expr(c, name, late || n > usize::from(*own));
            // A sibling's call may run after the store.
            self.stored = stored || self.stored && n <= usize::from(*own);
        }
    }

    /// `e`, a part of the expression that may not run.
    fn maybe_expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        self.maybe += 1;
        self.expr(e, name, late);
        self.maybe -= 1;
    }

    /// `e`, a part of the expression that may not run and that runs only right after a store
    /// of the name (the right of `try_daily(&mut name) && ..`): its reads read that store, not
    /// what the register held before the statement, so they are no [`Self::read`] and are not
    /// late for the calls run before the store. Its own calls still make its own later reads
    /// late, and a call before the statement's node (`late`) still makes them all late.
    fn stored_expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        let mut fx = Self {
            maybe: self.maybe + 1,
            after_store: true,
            ..Self::default()
        };
        fx.expr(e, name, late);
        self.late = self.late.or(fx.late);
        self.clobber = self.clobber.or(fx.clobber);
        self.leaves |= fx.leaves;
        self.aliased = self.aliased.or(fx.aliased);
    }

    fn expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        match e {
            V2Expr::Ident(at, n) if n == name => {
                self.read = self.read.or(Some(*at));
                if late {
                    self.late = self.late.or(Some(*at));
                }
            }
            V2Expr::Binary {
                lhs,
                op: op @ (V2BinOp::And | V2BinOp::Or),
                rhs,
                ..
            } => {
                self.expr(lhs, name, late);
                // The right runs only on the left's edge that goes on to it (true for `&&`,
                // false for `||`): where the left surely stored the name on that edge, with
                // nothing run after the store, the right reads that store.
                let goes_on = *op == V2BinOp::And;
                if written_edge(lhs, name) == Some(goes_on) {
                    self.stored_expr(rhs, name, late);
                } else {
                    // Where the left keeps the register on that edge ([`test_edges`]: a
                    // failed `try_get` writes nothing), the right reads what it held.
                    let (t, f) = test_edges(lhs, name, true);
                    let kept = if goes_on { t } else { f };
                    self.maybe_expr(rhs, name, late || calls_in(lhs, name) && !kept);
                }
                // The right runs after the left's store.
                self.stored &= !calls_in(rhs, name);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.expr(cond, name, late);
                let after = late || calls_in(cond, name);
                self.maybe_expr(then_value, name, after);
                self.maybe_expr(else_value, name, after);
                self.stored &= !calls_in(then_value, name) && !calls_in(else_value, name);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee, name, late);
                let after = late || calls_in(scrutinee, name);
                for a in arms {
                    self.maybe_expr(&a.value, name, after);
                }
                self.stored &= !arms.iter().any(|a| calls_in(&a.value, name));
            }
            V2Expr::Call {
                span, callee, args, ..
            } => {
                if !is_draw(callee) {
                    self.clobber = self.clobber.or(Some(*span));
                }
                let dest = dest_kind(e);
                let callee: Vec<&V2Expr> = (!matches!(callee.as_ref(), V2Expr::Ident(..)))
                    .then_some(callee.as_ref())
                    .into_iter()
                    .collect();
                let step = is_step_test(e);
                self.args(&callee, args, name, late, dest, step);
            }
            V2Expr::MethodCall { .. } if is_pure_method(e) => self.node(&subexprs(e), name, late),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                args,
                type_args,
            } if method == "on"
                && type_args.is_empty()
                && args.len() == 1
                && crate::v2::cursor::targets_by_name(receiver) =>
            {
                // `P.on(o)` is `stack_obj = o;` before the statement holding `P`
                // (`v2::cursor`): `o` is read before any call of it runs.
                self.clobber = self.clobber.or(Some(*span));
                self.expr(&args[0].value, name, late);
                self.expr(receiver, name, late);
            }
            V2Expr::MethodCall {
                span,
                receiver,
                args,
                ..
            } => {
                self.clobber = self.clobber.or(Some(*span));
                // A `Rel` chain's constructor and modifiers run nothing: the node reads their
                // operands, as it reads the terminal's.
                let heads = rel_chain_operands(e).unwrap_or_else(|| vec![receiver.as_ref()]);
                self.args(&heads, args, name, late, dest_kind(e), false);
            }
            V2Expr::Index { span, .. } if stages_sprite_index(e, name) => {
                // The staged index is written before the node reads the flag.
                self.clobber = self.clobber.or(Some(*span));
                self.node(&subexprs(e), name, late);
            }
            V2Expr::MutRef { inner, span } => {
                if literal_temp(inner) == Some(None) {
                    self.clobber = self.clobber.or(Some(*span));
                }
                self.expr(inner, name, late);
            }
            V2Expr::Closure { span, .. } => {
                self.clobber = self.clobber.or(Some(*span));
            }
            V2Expr::Block { span, .. } => {
                self.clobber = self.clobber.or(Some(*span));
                self.leaves = true;
            }
            _ => self.node(&subexprs(e), name, late),
        }
    }

    /// A call's receiver or callee (`heads`: a `Rel` chain's operands in place of its
    /// receiver) and arguments: a `&mut name` destination the call always writes is a store
    /// ([`Dest`]: one it may read first is a read too, and one it writes on one edge alone is
    /// the test's, [`written_edge`]), and a list (`[a, b]`, staged in the temps before the
    /// call) reads late. A `&mut name` an in-out call other than a builtin step test (`step`)
    /// takes is [`Self::aliased`]: the callee takes the register cell itself, and may write
    /// the temps before it reads it.
    fn args(
        &mut self,
        heads: &[&V2Expr],
        args: &[CallArg],
        name: &str,
        late: bool,
        dest: Dest,
        step: bool,
    ) {
        let mut children: Vec<&V2Expr> = heads.to_vec();
        let mut stores = false;
        for a in args {
            if let V2Expr::MutRef { inner, .. } = a.value.without_unsafe()
                && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name)
            {
                if dest == Dest::InOut && !step {
                    self.aliased = self.aliased.or(Some(inner.span()));
                }
                if dest == Dest::InOut {
                    if self.after_store {
                        self.expr(inner, name, true);
                    } else {
                        children.push(inner);
                    }
                }
                stores |= matches!(dest, Dest::Out | Dest::InOut) && self.maybe == 0;
            } else if matches!(a.value, V2Expr::Array(..) | V2Expr::Tuple(..)) {
                self.expr(&a.value, name, true);
            } else {
                children.push(&a.value);
            }
        }
        self.node(&children, name, late);
        // Written last, after its arguments' calls.
        self.stored |= stores;
    }
}

/// A loop or labelled block a `break` / `continue` in the live range may leave: whether every
/// path leaving it so far still holds the value.
struct Frame {
    label: Option<String>,
    is_loop: bool,
    breaks: bool,
    continues: bool,
}

/// What a loop runs each pass before its body.
struct LoopHead<'e> {
    /// The test or step, evaluated each pass.
    exprs: &'e [&'e V2Expr],
    /// The step itself may write the temps.
    steps_write: bool,
    /// The test's edge that surely wrote the name ([`written_edge`]): `Some(true)` holds it in
    /// the body, `Some(false)` once the loop is done.
    edge: Option<bool>,
}

/// The forward walk of a live range: whether the register still holds the binding's value
/// (`true` where no path reaches: an exit leaves nothing to join).
struct Flow<'n> {
    name: &'n str,
    k: u8,
    frames: Vec<Frame>,
    /// A loop's first pass, which only finds the state its head settles at: no refusals.
    dry: bool,
}

impl Flow<'_> {
    fn refuse(&self, at: Span, message: String) -> Result<()> {
        if self.dry {
            Ok(())
        } else {
            Err(Error::at(at, message))
        }
    }

    /// A guard ([`V2Stmt::Guard`]): a `MutexGuard`'s glue writes only its mutex word; an
    /// `on_drop` guard is refused in the range up front. Out of line, to keep the guard's
    /// temporaries out of [`Self::stmt`]'s recursive frame.
    #[inline(never)]
    fn guard(&mut self, s: &V2Stmt, holds: bool) -> Result<bool> {
        let V2Stmt::Guard {
            init: init @ GuardInit::TryLock { on_locked, .. },
            body,
            ..
        } = s
        else {
            return Ok(false);
        };
        let fx = Effect::of(&init.exprs(), self.name);
        let at = self.head(&fx, holds)?;
        let scope = self.block(body, at)?;
        match on_locked {
            OnLocked::Else(alt) => {
                self.block(alt, at)?;
                Ok(scope)
            }
            OnLocked::Try => Ok(scope),
            OnLocked::IfLet(alt) => {
                let other = self.block(alt, at)?;
                Ok(scope && other)
            }
        }
    }

    fn block(&mut self, list: &[V2Stmt], mut holds: bool) -> Result<bool> {
        for s in list {
            holds = self.stmt(s, holds)?;
        }
        Ok(holds)
    }

    /// Checks the reads of the expressions evaluated at the head of a statement, and returns
    /// whether the register holds the value after them.
    fn head(&mut self, fx: &Effect, holds: bool) -> Result<bool> {
        let (name, k) = (self.name, self.k);
        if let Some(at) = fx.read
            && !holds
        {
            self.refuse(
                at,
                format!(
                    "'{name}' is read where temp[{k}] may no longer hold it (a call, raw block or another store since its last store may have written the register): store it again first, or write 'temp[{k}]' without the binding"
                ),
            )?;
        }
        if let Some(at) = fx.late {
            self.refuse(
                at,
                format!(
                    "'{name}' is read after a call of the same statement, which may write temp[{k}] first: read it into a statement of its own first"
                ),
            )?;
        }
        if let Some(at) = fx.aliased {
            self.refuse(
                at,
                format!(
                    "'&mut {name}' hands the call temp[{k}] itself, which the call may write before it reads '{name}' through it: pass a variable of its own ('let mut v = {name};'), or write '&mut temp[{k}]' without the binding"
                ),
            )?;
        }
        if fx.leaves {
            // A diverging branch may leave any frame, through any path.
            for f in &mut self.frames {
                f.breaks = false;
                f.continues = false;
            }
        }
        Ok(fx.stored || holds && fx.clobber.is_none())
    }

    fn stmt(&mut self, s: &V2Stmt, holds: bool) -> Result<bool> {
        let name = self.name;
        // `temps(..)` and `.add_index(n)` write their words before the statement runs: a
        // word other than the name itself at its place overwrites the register.
        let holds = holds
            && !temp_args::staged_words(s).iter().any(|(i, v)| {
                *i == usize::from(self.k) && !matches!(v, V2Expr::Ident(_, n) if n == name)
            });
        match s {
            V2Stmt::Let { init, temp, .. } => {
                let fx = Effect::of(&[init], name);
                let after = self.head(&fx, holds)?;
                Ok(after && *temp != Some(self.k))
            }
            V2Stmt::LetUninit { .. } => Ok(holds),
            V2Stmt::Assign {
                target, op, value, ..
            } => {
                let sets_name =
                    *op == V2AssignOp::Set && matches!(target, V2Expr::Ident(_, n) if n == name);
                if sets_name {
                    // `name = value;`: the store comes after the value, calls and all.
                    self.head(&Effect::of(&[value], name), holds)?;
                    return Ok(true);
                }
                let mut fx = Effect::of(&[target, value], name);
                // Through a computed index, or a reference (an inline helper's `&mut`
                // parameter may be a caller's temp).
                if literal_temp(target) == Some(None) || matches!(target, V2Expr::Deref { .. }) {
                    fx.clobber = fx.clobber.or(Some(target.span()));
                }
                self.head(&fx, holds)
            }
            V2Stmt::Expr { expr, .. } => {
                let fx = Effect::of(&[expr], name);
                self.head(&fx, holds)
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    let fx = Effect::of(&[v], name);
                    self.head(&fx, holds)?;
                }
                Ok(true)
            }
            V2Stmt::ReturnError { .. } => Ok(true),
            V2Stmt::Break { label, .. } => {
                if let Some(f) = self.frame(label.as_deref()) {
                    f.breaks &= holds;
                }
                Ok(true)
            }
            V2Stmt::Continue { label, .. } => {
                if let Some(f) = self.frame(label.as_deref()) {
                    f.continues &= holds;
                }
                Ok(true)
            }
            V2Stmt::RawAir { .. } => Ok(false),
            // A `MutexGuard`'s glue writes only its mutex word; an `on_drop` guard is refused
            // in the range up front. `drop(g)` may run an `on_drop` closure here, whose calls
            // may write the register.
            V2Stmt::Guard { .. } => self.guard(s, holds),
            // `defuse()` runs nothing, and a `MutexGuard`'s `drop` only stores to its word.
            V2Stmt::Release { defuse, mutex, .. } => Ok(holds && (*defuse || *mutex)),
            V2Stmt::Block { label, body, .. } => {
                let label = (!label.is_empty()).then(|| label.clone());
                self.frames.push(Frame {
                    label,
                    is_loop: false,
                    breaks: true,
                    continues: true,
                });
                let out = self.block(body, holds);
                let f = self.frames.pop().expect("pushed");
                Ok(out? && f.breaks)
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let fx = Effect::of(&[cond], name);
                let at = self.head(&fx, holds)?;
                let edge = written_edge(cond, name);
                // A failed fail-if-missing read keeps the register ([`test_edges`]).
                let (t, f) = test_edges(cond, name, holds);
                let a = self.block(then_body, at || edge == Some(true) || t)?;
                let b = self.block(else_body, at || edge == Some(false) || f)?;
                Ok(a && b)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                let fx = Effect::of(&[init], name);
                let at = self.head(&fx, holds)?;
                let a = self.block(then_body, at)?;
                let b = self.block(else_body, at)?;
                Ok(a && b)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                let fx = Effect::of(&[init], name);
                let at = self.head(&fx, holds)?;
                self.block(else_body, at)?;
                Ok(at)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let fx = Effect::of(&[scrutinee], name);
                let at = self.head(&fx, holds)?;
                let mut out = at;
                for arm in arms {
                    out &= self.block(&arm.body, at)?;
                }
                Ok(out)
            }
            V2Stmt::While {
                cond, body, label, ..
            } => {
                let edge = written_edge(cond, name);
                self.looped(
                    holds,
                    label,
                    LoopHead {
                        exprs: &[cond],
                        steps_write: false,
                        edge,
                    },
                    body,
                    None,
                )
            }
            V2Stmt::ForEach {
                iter,
                body,
                else_body,
                label,
                ..
            } => {
                let steps_write = match iter {
                    ForEachIter::Range { temp, .. } => *temp == Some(self.k),
                    _ => true,
                };
                let exprs = iter.exprs();
                let head = LoopHead {
                    exprs: &exprs,
                    steps_write,
                    edge: None,
                };
                self.looped(holds, label, head, body, else_body.as_deref())
            }
        }
    }

    /// The innermost loop (`continue`, or an unlabelled `break`) or the frame carrying
    /// `label`. `None` when the jump leaves the live range, which then imposes nothing.
    fn frame(&mut self, label: Option<&str>) -> Option<&mut Frame> {
        match label {
            Some(l) => self
                .frames
                .iter_mut()
                .rev()
                .find(|f| f.label.as_deref() == Some(l)),
            None => self.frames.iter_mut().rev().find(|f| f.is_loop),
        }
    }

    /// A loop: its [`LoopHead`], then its body, until the state at the head settles.
    fn looped(
        &mut self,
        entry: bool,
        label: &Option<String>,
        LoopHead {
            exprs,
            steps_write,
            edge,
        }: LoopHead<'_>,
        body: &[V2Stmt],
        else_body: Option<&[V2Stmt]>,
    ) -> Result<bool> {
        let fx = Effect::of(exprs, self.name);
        let pass = |this: &mut Self, top: bool, dry: bool| -> Result<(bool, bool, Frame)> {
            let dry = this.dry || dry;
            let was = std::mem::replace(&mut this.dry, dry);
            let res = (|| {
                let head = this.head(&fx, top)? && !steps_write;
                this.frames.push(Frame {
                    label: label.clone(),
                    is_loop: true,
                    breaks: true,
                    continues: true,
                });
                let out = this.block(body, head || edge == Some(true));
                let f = this.frames.pop().expect("pushed");
                Ok((head, out?, f))
            })();
            this.dry = was;
            res
        };
        let (_, out, f) = pass(self, entry, true)?;
        let top = entry && out && f.continues;
        let (head, _, f) = pass(self, top, false)?;
        let head = head || edge == Some(false);
        let exhausted = match else_body {
            Some(e) => self.block(e, head)?,
            None => head,
        };
        Ok(exhausted && f.breaks)
    }
}
