//! Local mutability: a `let` says `mut` when the body writes its binding where it may already
//! hold a value, as Rust asks (v3.2 Wave 6F-1). The compiler refuses a write the rule needs
//! `mut` for ([`check_body_mutability`]); the linter's `needless_mut` reports a `mut` it does
//! not need ([`let_mutability`]), so the two read one rule.
//!
//! A binding needs `mut` when the body
//! - passes it as `&mut` (`dec_gt(&mut x, 0)`, `random(&mut x, ..)`, `.play(&mut x)`),
//! - writes it in place with a flag method (`x.set(F)`, `.clear(F)`, `.set_all([..])`,
//!   `.clear_all([..])`, `.set_bit(b)`, `.clear_bit(b)`),
//! - compound-assigns it (`x += 1`), or
//! - assigns it where it may already hold a value: anywhere after `let x = v;` or a
//!   `#[param(N)] let` (which holds the caller's argument), and, for a deferred
//!   `let x: i16;`, at an assignment some path reaches after an earlier one (a second one, or
//!   one a loop goes round to again). `let x: i16; if c { x = 1; } else { x = 2; }` needs none.
//!
//! A closure (an `on_drop` glue, an iterator test) runs its body whenever it runs: a write
//! there that needs `mut` whatever the binding holds as the body starts (a compound or
//! in-place write, a second assignment) needs it; a first assignment or `&mut` needs it where
//! the binding may hold a value when the closure is made, and gives no verdict where it may
//! not (`let x: i16; on_drop(|| { x = 1; })`: the closure may run before or after another
//! write). A guard's `on_drop` glue also runs where its scope ends, after the scope's writes.
//!
//! The rule reads the source as Rust does: names, not frame words (a write to `local[N]`,
//! `param[N]`, `temp[N]` is not a write of a binding, whichever binding the word holds), and
//! every path the syntax has, with no constant folded (`while false { x = 1; } x = 2;` needs
//! `mut`). A `&mut` out-argument writes on every path through its call, whatever the call
//! answers (`if r.try_get(&mut x) { .. } else { x = 1; }` needs `mut`). A pattern binding
//! (`let Some(x) = ..`, `if let Some(x)`, a tuple, a `for` or `match` binding) has no `mut`
//! to say: the rule covers `let` bindings alone.
//!
//! The analysis gives no verdict ([`Mutability::Unknown`]), and the compiler accepts the
//! `let`, where a raw `->` or `goto` edge is in the body (it may land anywhere: every `let`
//! of the body) or a `match` expression arm binds the name again (a scope the walk does not
//! follow). A write it cannot judge gives none either, unless another write needs `mut`
//! whatever that one did: a `raw { }` block whose code (not its comments or strings) names
//! the binding, and a closure's first assignment as above. A later `let` (or `for`, `match` arm, `if let`, guard, closure parameter)
//! of the same name shadows the binding for its scope: writes there are the new binding's.

use super::*;
use crate::v2::ast::{GuardBody, GuardDecl, ObjectMember, V2File};

/// What [`let_mutability`] found of one binding's later statements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutability {
    /// A write that needs `mut`: the first one the walk met, and what it is.
    Needs(Span, MutWrite),
    /// No write needs `mut`.
    Never,
    /// The source cannot tell.
    Unknown,
}

/// The kind of write that needs `mut` ([`Mutability::Needs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutWrite {
    /// `x = v` where `x` may already hold a value.
    Reassign,
    /// `x += v`, `x -= v`, ..
    Compound,
    /// `&mut x`.
    MutRef,
    /// `x.set(F)`, `x.set_bit(b)`, ..
    Method,
    /// An assignment inside a closure (`on_drop(|| { x = 1; })`).
    Closure,
}

impl MutWrite {
    /// What the write does, for the compiler's error.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::Reassign => "it is assigned where it may already hold a value",
            Self::Compound => "a compound assignment writes it",
            Self::MutRef => "'&mut' lends it to be written",
            Self::Method => "a flag method writes it in place",
            Self::Closure => "a closure assigns it",
        }
    }
}

/// The flag methods that write their receiver in place (`x.set(F)`, `x.set_bit(b)`, ..).
pub const IN_PLACE_METHODS: [&str; 6] = [
    "set",
    "clear",
    "set_all",
    "clear_all",
    "set_bit",
    "clear_bit",
];

/// The in-place write `x` makes of `name`: `&mut name`, or a flag method on it
/// ([`IN_PLACE_METHODS`]).
#[must_use]
pub fn writes_in_place(x: &V2Expr, name: &str) -> Option<MutWrite> {
    match x {
        V2Expr::MutRef { inner, .. } if is_ident(inner, name) => Some(MutWrite::MutRef),
        V2Expr::MethodCall {
            receiver, method, ..
        } if is_ident(receiver, name) && IN_PLACE_METHODS.contains(&method.as_str()) => {
            Some(MutWrite::Method)
        }
        _ => None,
    }
}

/// Whether `s` binds `name` for the statements after it in its list (a `let` form or a guard).
fn binds_rest(s: &V2Stmt, name: &str) -> bool {
    match s {
        V2Stmt::Let { .. } | V2Stmt::LetSome { .. } | V2Stmt::LetUninit { .. } => s.binds(name),
        V2Stmt::Guard { name: g, .. } => g == name,
        _ => false,
    }
}

/// Whether a `match` expression in `list` (nested lists included) has an arm that binds
/// `name` again, whose scope the expression walk does not follow.
fn binds_in_expr(list: &[V2Stmt], name: &str) -> bool {
    list.iter().any(|s| {
        let mut hit = false;
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Match { arms, .. } = x {
                    hit |= arms
                        .iter()
                        .any(|a| matches!(&a.pattern, MatchPattern::Ident(_, n) if n == name));
                }
            });
        }
        hit || nested(s).into_iter().any(|b| binds_in_expr(b, name))
    })
}

/// Whether the binding may hold a value here; `None` where no path reaches.
type State = Option<bool>;

fn join(a: State, b: State) -> State {
    match (a, b) {
        (Some(x), Some(y)) => Some(x || y),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Per enclosing loop or labelled block of the walk (innermost last): its label, whether it
/// is a loop (an unlabelled `break` / `continue` names the innermost loop), and the states
/// its `break`s and `continue`s leave with. A `break` or `continue` to a loop outside the
/// walk leaves the binding's scope.
struct Target {
    label: Option<String>,
    is_loop: bool,
    breaks: State,
    continues: State,
}

struct MutFlow<'n> {
    name: &'n str,
    /// The first write that needs `mut`.
    needs: Option<(Span, MutWrite)>,
    unknown: bool,
    /// A raw block that indexes `local[N]` gives no verdict (the linter's caution).
    raw_frame_words: bool,
    /// Inside the scope of a later binding of the same name: writes there are its.
    shadowed: bool,
    targets: Vec<Target>,
}

impl MutFlow<'_> {
    fn note(&mut self, at: Span, write: MutWrite) {
        if !self.shadowed && self.needs.is_none() {
            self.needs = Some((at, write));
        }
    }

    /// The state after the expression `e`, reached in `state`, noting its writes: a flag
    /// method needs `mut`, a `&mut` is a write as an assignment is (an out-write may
    /// initialize a deferred binding), a closure's writes are [`Self::closure`]'s, and a
    /// diverging branch (`if c { x = 2; return ..; } else { .. }`) runs as statements that
    /// leave.
    fn expr(&mut self, e: &V2Expr, state: State) -> State {
        let mut blocks = Vec::new();
        let mut closures = Vec::new();
        let mut in_place = Vec::new();
        walk_expr(e, &mut |x| match x {
            V2Expr::Block { body, .. } => blocks.push(body),
            // A closure with the binding's name for its parameter writes its own.
            V2Expr::Closure { param, body, .. } if param != self.name => closures.push(body),
            _ => {
                if let Some(w) = writes_in_place(x, self.name) {
                    in_place.push((x.span(), w));
                }
            }
        });
        let mut state = state;
        if !self.shadowed {
            for (at, w) in in_place {
                state = self.write(at, w, state);
            }
        }
        for body in blocks {
            // Its `break`s and `continue`s reach their targets; no path falls out of it.
            self.list(body, state);
        }
        for body in closures {
            self.closure(body, state);
        }
        state
    }

    /// The state after a write of the binding (not shadowed) at `at`, entered in `state`.
    fn write(&mut self, at: Span, w: MutWrite, state: State) -> State {
        match w {
            MutWrite::Reassign | MutWrite::MutRef | MutWrite::Closure => {
                if state == Some(true) {
                    self.note(at, w);
                }
            }
            MutWrite::Compound | MutWrite::Method => self.note(at, w),
        }
        state.map(|_| true)
    }

    /// A closure's statements, made in `state` and run at some later point (an iterator test
    /// as its call runs, an `on_drop` glue as its scope ends). Its body is walked as it runs:
    /// a write there that needs `mut` whatever the binding holds when the body starts (a
    /// compound or in-place write, a second assignment) needs it; one that needs it only if
    /// the binding holds a value then needs it where the binding may hold one when the
    /// closure is made, and gives no verdict where it may not (the closure may run before or
    /// after another write).
    fn closure(&mut self, body: &[V2Stmt], state: State) {
        if self.shadowed {
            return;
        }
        let walk = |set: bool| {
            let mut inner = MutFlow {
                name: self.name,
                needs: None,
                unknown: false,
                raw_frame_words: self.raw_frame_words,
                shadowed: false,
                targets: Vec::new(),
            };
            inner.list(body, Some(set));
            (inner.needs, inner.unknown)
        };
        let (unset, unset_unknown) = walk(false);
        self.unknown |= unset_unknown;
        if let Some((at, w)) = unset {
            self.note(at, w);
            return;
        }
        if let (Some((at, w)), _) = walk(true) {
            // An assignment, made a write of the closure's.
            let w = if w == MutWrite::Reassign {
                MutWrite::Closure
            } else {
                w
            };
            if state == Some(true) {
                self.note(at, w);
            } else {
                self.unknown = true;
            }
        }
    }

    fn list(&mut self, list: &[V2Stmt], mut state: State) -> State {
        let outer = self.shadowed;
        for s in list {
            // A write the walk cannot judge (`unknown`) does not stop it: a later one that
            // needs `mut` whatever that write did still does.
            if state.is_none() {
                self.shadowed = outer;
                return None;
            }
            state = self.stmt(s, state);
            self.shadowed |= binds_rest(s, self.name);
        }
        self.shadowed = outer;
        state
    }

    /// `list` in the scope of a binding of the same name.
    fn shadowed_list(&mut self, list: &[V2Stmt], state: State) -> State {
        let outer = std::mem::replace(&mut self.shadowed, true);
        let out = self.list(list, state);
        self.shadowed = outer;
        out
    }

    /// The state after `s`, entered in `state` (some path reaches it).
    fn stmt(&mut self, s: &V2Stmt, state: State) -> State {
        let name = self.name;
        match s {
            V2Stmt::Assign {
                target, op, value, ..
            } => {
                let state = self.expr(value, state);
                if is_ident(target, name) {
                    if self.shadowed {
                        return state;
                    }
                    let w = match op {
                        V2AssignOp::Set => MutWrite::Reassign,
                        // `x.set_bit(b)` / `x.clear_bit(b)`, as the parser spells them.
                        V2AssignOp::FlagSet | V2AssignOp::FlagClear => MutWrite::Method,
                        _ => MutWrite::Compound,
                    };
                    return self.write(target.span(), w, state);
                }
                self.expr(target, state)
            }
            // A raw block that names the binding may write it.
            V2Stmt::RawAir { code, .. } => {
                if (!self.shadowed && raw_names(&air_code_only(code), name))
                    || (self.raw_frame_words && raw_indexes(code, "local"))
                {
                    self.unknown = true;
                }
                state
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let state = self.expr(cond, state);
                let a = self.list(then_body, state);
                let b = self.list(else_body, state);
                join(a, b)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                let state = self.expr(init, state);
                let a = if s.binds(name) {
                    self.shadowed_list(then_body, state)
                } else {
                    self.list(then_body, state)
                };
                let b = self.list(else_body, state);
                join(a, b)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                let state = self.expr(init, state);
                // The `else` leaves; what it does before matters to where it goes.
                self.list(else_body, state);
                state
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let state = self.expr(scrutinee, state);
                // No arm may match: the state before stays among the ways out.
                arms.iter().fold(state, |acc, arm| {
                    let out = if matches!(&arm.pattern, MatchPattern::Ident(_, n) if n == name) {
                        self.shadowed_list(&arm.body, state)
                    } else {
                        self.list(&arm.body, state)
                    };
                    join(acc, out)
                })
            }
            // A guard is the `if` / block it means; its `on_drop` glue is a closure, which
            // runs at the scope's exits.
            V2Stmt::Guard { init, .. } => {
                let state = init
                    .exprs()
                    .into_iter()
                    .fold(state, |st, e| self.expr(e, st));
                if let GuardInit::OnDrop { body } = init {
                    self.closure(body, state);
                }
                match s.guard_view() {
                    // The scope's statements see the guard's name as the guard.
                    Some(view) if binds_rest(s, name) => {
                        self.shadowed_list(std::slice::from_ref(&view.stmt), state)
                    }
                    Some(view) => self.list(std::slice::from_ref(&view.stmt), state),
                    None => state,
                }
            }
            V2Stmt::Block { label, body, .. } => {
                self.targets.push(Target {
                    label: Some(label.clone()),
                    is_loop: false,
                    breaks: None,
                    continues: None,
                });
                let end = self.list(body, state);
                let t = self.targets.pop().expect("pushed above");
                join(end, t.breaks)
            }
            V2Stmt::While {
                cond, body, label, ..
            } => {
                let forever = matches!(cond, V2Expr::Bool(_, true));
                self.looped(
                    label,
                    body,
                    state,
                    |me, at| me.expr(cond, at),
                    !forever,
                    None,
                    false,
                )
            }
            V2Stmt::ForEach {
                iter,
                body,
                else_body,
                label,
                binding,
                ..
            } => {
                let state = iter
                    .exprs()
                    .into_iter()
                    .fold(state, |st, e| self.expr(e, st));
                self.looped(
                    label,
                    body,
                    state,
                    |_, at| at,
                    true,
                    else_body.as_deref(),
                    binding == name,
                )
            }
            V2Stmt::Break { label, .. } => {
                if let Some(t) = self.target(label.as_deref(), false) {
                    t.breaks = join(t.breaks, state);
                }
                None
            }
            V2Stmt::Continue { label, .. } => {
                if let Some(t) = self.target(label.as_deref(), true) {
                    t.continues = join(t.continues, state);
                }
                None
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v, state);
                }
                None
            }
            V2Stmt::ReturnError { .. } => None,
            _ => stmt_exprs(s)
                .into_iter()
                .fold(state, |st, e| self.expr(e, st)),
        }
    }

    /// The loop or block a `break` (`continue` when `cont`) labelled `label` leaves, when it
    /// is inside the walk.
    fn target(&mut self, label: Option<&str>, cont: bool) -> Option<&mut Target> {
        self.targets
            .iter_mut()
            .rev()
            .find(|t| match label {
                Some(l) => t.label.as_deref() == Some(l),
                None => t.is_loop,
            })
            .filter(|t| !cont || t.is_loop)
    }

    /// A loop entered in `state`: its head (`head` gives the state past its test) is reached
    /// from the entry, the end of the body and each `continue`, until that state stops growing.
    /// It ends at a `break` or, when `exits`, at its test (then running `else_body`).
    /// `shadows`: the loop binds the name for its body.
    #[allow(clippy::too_many_arguments)]
    fn looped(
        &mut self,
        label: &Option<String>,
        body: &[V2Stmt],
        state: State,
        head: impl Fn(&mut Self, State) -> State,
        exits: bool,
        else_body: Option<&[V2Stmt]>,
        shadows: bool,
    ) -> State {
        let mut entry = state;
        loop {
            // The state past the test, which both the body and the loop's end start from.
            let tested = head(self, entry);
            self.targets.push(Target {
                label: label.clone(),
                is_loop: true,
                breaks: None,
                continues: None,
            });
            let end = if shadows {
                self.shadowed_list(body, tested)
            } else {
                self.list(body, tested)
            };
            let t = self.targets.pop().expect("pushed above");
            let next = join(entry, join(end, t.continues));
            if next == entry {
                let out = if exits {
                    match else_body {
                        Some(e) => self.list(e, tested),
                        None => tested,
                    }
                } else {
                    None
                };
                return join(out, t.breaks);
            }
            entry = next;
        }
    }
}

/// The statement lists nested in `s`: the bodies it holds, and the diverging branches and
/// closures anywhere in its expressions.
fn nested(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    let mut lists: Vec<&[V2Stmt]> = match s {
        V2Stmt::LetSome { else_body, .. } => vec![else_body],
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::Block { body, .. } | V2Stmt::While { body, .. } => vec![body],
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => vec![then_body, else_body],
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies();
            out.push(body);
            out
        }
        _ => Vec::new(),
    };
    for e in stmt_exprs(s) {
        walk_expr(e, &mut |x| {
            if let V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } = x {
                lists.push(body);
            }
        });
    }
    lists
}

/// Whether the binding `name` declared just before `rest` (holding a value from the start
/// when `set`: `let x = v;`, `#[param(N)] let`) is written in `rest` where it needs `mut`.
/// `raw_edges`: the body has a raw `->` edge, which may land anywhere (no verdict).
/// `raw_frame_words`: a `raw { }` block that indexes `local[N]` gives no verdict either (the
/// linter's caution: the word may be the binding's own).
#[must_use]
pub fn let_mutability(
    rest: &[V2Stmt],
    name: &str,
    set: bool,
    raw_edges: bool,
    raw_frame_words: bool,
) -> Mutability {
    if raw_edges || binds_in_expr(rest, name) {
        return Mutability::Unknown;
    }
    let mut flow = MutFlow {
        name,
        needs: None,
        unknown: false,
        raw_frame_words,
        shadowed: false,
        targets: Vec::new(),
    };
    flow.list(rest, Some(set));
    // A write that needs `mut` needs it whatever a write the walk cannot judge did (that one
    // can only add a value the binding may hold).
    match (flow.needs, flow.unknown) {
        (Some((at, w)), _) => Mutability::Needs(at, w),
        (None, true) => Mutability::Unknown,
        (None, false) => Mutability::Never,
    }
}

/// The binding a `let` at the head of a list makes that the mutability rule covers: its name,
/// whether it says `mut`, and whether it holds a value from the start. A cursor handle
/// (`let o: Object = E;`, `v2::cursor`), a tuple and `_` are not.
#[must_use]
pub fn rule_binding(s: &V2Stmt) -> Option<(&str, bool, bool)> {
    match s {
        V2Stmt::Let {
            name,
            tuple: None,
            ty,
            slot,
            temp,
            is_mut,
            ..
        } if name != "_" => {
            let handle = *ty == Some(V2Type::Object) && slot.is_none() && temp.is_none();
            (!handle).then_some((name.as_str(), *is_mut, true))
        }
        V2Stmt::LetUninit {
            name,
            param,
            is_mut,
            ..
        } => Some((name.as_str(), *is_mut, param.is_some())),
        _ => None,
    }
}

/// One write the mutability rule refuses: the `let` (its statement's span), the binding, the
/// write, and what the write is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutViolation {
    pub let_span: Span,
    pub name: String,
    pub at: Span,
    pub write: MutWrite,
}

/// Refuses a write of a `let` binding without `mut` that needs it ([`let_mutability`]), in
/// `body` and every list nested in it (closures and diverging branches included): the first
/// of [`body_mutability_violations`].
pub fn check_body_mutability(body: &[V2Stmt]) -> Result<()> {
    let Some(v) = body_mutability_violations(body).into_iter().next() else {
        return Ok(());
    };
    Err(Error::at(
        v.at,
        format!(
            "cannot mutate immutable local '{}' ({}): declare it 'let mut {}' (its 'let' is at {})",
            v.name,
            v.write.describe(),
            v.name,
            v.let_span
        ),
    ))
}

/// Every `let` of `body` (nested lists included, in source order) that the mutability rule
/// asks to say `mut` and does not, with the first write that needs it. None where a raw `->`
/// edge may land anywhere.
#[must_use]
pub fn body_mutability_violations(body: &[V2Stmt]) -> Vec<MutViolation> {
    let mut raw_edges = false;
    walk_stmts(body, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            let clean = air_code_only(code);
            raw_edges |= clean.contains("->")
                || clean
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| w == "goto");
        }
    });
    let mut out = Vec::new();
    if !raw_edges {
        violations_in(body, &mut out);
    }
    out
}

/// [`body_mutability_violations`] of every body `file` compiles: its objects' and templates'
/// trees, hooks, interactions, functionals (and their block guards) and inline helpers, its
/// top-level helpers, and its `#[test] fn`s. The lift settles each `let`'s `mut` by it.
#[must_use]
pub fn file_mutability_violations(file: &V2File) -> Vec<MutViolation> {
    fn guard(g: Option<&GuardDecl>, out: &mut Vec<MutViolation>) {
        if let Some(GuardDecl {
            kind: GuardBody::Block(b),
            ..
        }) = g
        {
            out.extend(body_mutability_violations(b));
        }
    }
    fn members(ms: &[ObjectMember], out: &mut Vec<MutViolation>) {
        for m in ms {
            match m {
                ObjectMember::Tree(t) => out.extend(body_mutability_violations(&t.body)),
                ObjectMember::ImplObject(i) => {
                    for h in &i.hooks {
                        out.extend(body_mutability_violations(&h.body));
                    }
                }
                ObjectMember::Interaction(i) => {
                    out.extend(body_mutability_violations(&i.run_body));
                    guard(i.guard.as_ref(), out);
                }
                ObjectMember::Functional(f) => {
                    out.extend(body_mutability_violations(&f.body));
                    guard(f.guard.as_ref(), out);
                }
                ObjectMember::Fn(f) => out.extend(body_mutability_violations(&f.body)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::Object(o) => members(&o.members, &mut out),
            V2Item::Template(t) => members(&t.members, &mut out),
            V2Item::Fn(f) => out.extend(body_mutability_violations(&f.body)),
            _ => {}
        }
    }
    for t in &file.tests {
        out.extend(body_mutability_violations(&t.tree.body));
    }
    out
}

fn violations_in(list: &[V2Stmt], out: &mut Vec<MutViolation>) {
    for (i, s) in list.iter().enumerate() {
        if let Some((name, false, set)) = rule_binding(s)
            && let Mutability::Needs(at, write) =
                let_mutability(&list[i + 1..], name, set, false, false)
        {
            out.push(MutViolation {
                let_span: crate::v2::specialize::stmt_span(s),
                name: name.to_owned(),
                at,
                write,
            });
        }
        for b in nested(s) {
            violations_in(b, out);
        }
    }
}
