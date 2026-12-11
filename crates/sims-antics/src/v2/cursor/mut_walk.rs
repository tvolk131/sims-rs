//! The back-edge rule of a `for mut o in SetToNext::X(..)` walk (v3.3 Wave 8C-1).
//!
//! The walk is `stack_obj = 0; while SetToNext::X(..).step() { let mut o: Object = stack_obj;
//! B }` (`.step(&mut stack_obj)` under `#[stack_obj]`), and the step goes on from the object
//! the cursor holds as a pass ends. A Rust `for mut` binding is the loop's value: reassigning
//! it leaves the iterator where it was. So the compiler takes a `for mut` walk only where
//! every path that goes round (the end of `B`, a `continue` of the walk) leaves the walk's
//! object in the cursor: the step then goes on from it, as the iterator would. (`o` itself
//! ends with the pass.) A path that leaves the walk (`return`, `break`) may leave anything
//! anywhere.
//!
//! The rule follows each path of `B` forward, with what is known as it goes:
//! - the names that hold the walk's object: `o` until it is reassigned or stepped, and each
//!   local ([`Locals`]) that copied it (`let s = o;`, `s = o;`, `s = stack_obj;` while the
//!   cursor holds the walk's object, or a copy of a copy) until it is written, or another
//!   name sharing its word (`#[slot(N)]`, `#[temp(N)]`) is, or (a `#[temp]` copy) a
//!   statement calls anything;
//! - whether the cursor holds `o` and whether it holds the walk's object: a statement that
//!   moves the cursor (`moves_cursor`) or names another handle of `B` (which puts it in the
//!   cursor) clears both; `o = E;` (`o` being the cursor) puts `E` in both, `stack_obj = E;`
//!   in the cursor alone; a read of `o` where the cursor no longer holds it puts `o` back.
//!
//! `o = s;` of a copy `s` puts the walk's object back in both, `stack_obj = s;` in the
//! cursor. Where paths meet, what each knows meets (the copies on every path, the cursor's
//! object where every path agrees); a loop in `B` goes round until that settles. A write the
//! rule cannot follow forgets: a frame word written by number (`local[N] = ..`, which a
//! local may live in) or a call of an inline helper holding raw code or writing a frame word
//! by number (directly or through another helper) forgets every copy, and
//! the rule refuses a raw block, a guard, `o` bound again, and a jump (`break`, `continue`)
//! inside an expression.

use std::collections::BTreeSet;

use super::{
    CURSOR, MovingFns, first_let, handle_let, mentions, moves_cursor, option_handle, raw_in,
    rebinds,
};
use crate::error::{Error, Result, Span};
use crate::v2::analysis::ast_walk::is_ident;
use crate::v2::analysis::mutability::IN_PLACE_METHODS;
use crate::v2::analysis::{stmt_exprs, walk_expr, walk_stmts};
use crate::v2::ast::{ForEachIter, MatchPattern, V2AssignOp, V2Expr, V2Stmt, V2Type};

/// Where a local a `for mut` walk's body may keep a copy of its object lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Home {
    /// A plain `let` or `let x: T;`: a word of the frame the compiler gives it alone while it
    /// is in scope, which only the body writes, by name (a call of a tree has a frame of its
    /// own).
    Frame,
    /// `#[slot(N)] let`: frame word `local[N]`, which another `#[slot(N)]` name may share.
    Slot(u8),
    /// `#[temp(N)] let`: register `temp[N]`, which a call may write, so a copy there lasts
    /// only through statements that call nothing ([`calls_nothing`]); another `#[temp]` name
    /// may share it.
    Temp,
}

/// The locals a `for mut` walk's body may keep a copy of its object in: each name a body
/// binds only one way (one [`Home`]), a value (no tuple, not a cursor handle: `: Object`, a
/// `SetToNext::..first()?` value), and nowhere as a pattern, a loop's binding, a guard or a
/// closure parameter.
#[derive(Debug, Default)]
pub(super) struct Locals {
    homes: std::collections::BTreeMap<String, Home>,
}

impl Locals {
    fn admits(&self, name: &str) -> bool {
        self.homes.contains_key(name)
    }

    fn home(&self, name: &str) -> Option<Home> {
        self.homes.get(name).copied()
    }

    fn is_temp(&self, name: &str) -> bool {
        self.home(name) == Some(Home::Temp)
    }
}

/// The [`Locals`] of `body`.
pub(super) fn plain_locals(body: &[V2Stmt]) -> Locals {
    let mut homes = std::collections::BTreeMap::new();
    let mut other = BTreeSet::new();
    let mut note = |name: &String, home: Home, other: &mut BTreeSet<String>| {
        if *homes.entry(name.clone()).or_insert(home) != home {
            other.insert(name.clone());
        }
    };
    walk_stmts(body, &mut |s| {
        match s {
            V2Stmt::Let {
                name,
                tuple: None,
                ty,
                slot,
                temp,
                ..
            } if ty != &Some(V2Type::Object)
                && handle_let(s).is_none()
                && first_let(s).is_none() =>
            {
                let home = match (slot, temp) {
                    (Some(k), None) => Home::Slot(*k),
                    (None, Some(_)) => Home::Temp,
                    (None, None) => Home::Frame,
                    (Some(_), Some(_)) => {
                        other.insert(name.clone());
                        Home::Frame
                    }
                };
                note(name, home, &mut other);
            }
            V2Stmt::LetUninit {
                name,
                ty,
                slot,
                param: None,
                temp: None,
                ..
            } if ty != &V2Type::Object => {
                note(name, slot.map_or(Home::Frame, Home::Slot), &mut other);
            }
            V2Stmt::Match { arms, .. } => {
                for a in arms {
                    if let MatchPattern::Ident(_, n) = &a.pattern {
                        other.insert(n.clone());
                    }
                }
            }
            _ => other.extend(s.binding_names().cloned()),
        }
        if let V2Stmt::Guard { name, .. } = s {
            other.insert(name.clone());
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { param, .. } = x {
                    other.insert(param.clone());
                }
            });
        }
    });
    homes.retain(|n, _| !other.contains(n));
    Locals { homes }
}

/// Whether `s` (nested statements and closures included) calls nothing and writes no
/// register by number: no tree, builtin or primitive runs, so no `temp[N]` changes but by
/// the names it assigns.
fn calls_nothing(s: &V2Stmt) -> bool {
    let mut calls = false;
    walk_stmts(std::slice::from_ref(s), &mut |t| {
        calls |= matches!(t, V2Stmt::RawAir { .. } | V2Stmt::ForEach { .. });
        for e in stmt_exprs(t) {
            walk_expr(e, &mut |x| {
                calls |= matches!(
                    x,
                    V2Expr::Call { .. } | V2Expr::MethodCall { .. } | V2Expr::Closure { .. }
                ) || matches!(x, V2Expr::Index { base, .. } if is_ident(base, "temp"));
            });
        }
    });
    !calls
}

/// What one path knows as it reaches a point of the body; `None` where no path does.
type State = Option<Held>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    /// The names holding the walk's object: the binding, until it is reassigned or stepped,
    /// and the locals that copied it.
    copies: BTreeSet<String>,
    /// The cursor holds the binding (a read of it needs no restore).
    holds: bool,
    /// The cursor holds the walk's object: where a pass goes round, the step goes on from it.
    cur: bool,
}

/// A move of the cursor to another object: it holds neither `o` nor the walk's object.
fn displace(h: &mut Held) {
    h.holds = false;
    h.cur = false;
}

/// Where two paths meet: what both know.
fn join(a: State, b: State) -> State {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(Held {
            copies: a.copies.intersection(&b.copies).cloned().collect(),
            holds: a.holds && b.holds,
            cur: a.cur && b.cur,
        }),
    }
}

/// A loop or labelled block of the body a jump may name, and what the jumps to it bring.
struct Jump {
    label: Option<String>,
    is_loop: bool,
    /// The scopes open around it: a jump to it leaves the ones opened inside.
    depth: usize,
    breaks: State,
    conts: State,
}

/// Where a `break` or `continue` goes.
enum To {
    Inner(usize),
    Walk,
    Out,
}

struct Walk<'a> {
    /// The walk's binding.
    o: &'a str,
    label: Option<&'a str>,
    plain: &'a Locals,
    /// What moves the cursor, but for a write of `o` (which the rule follows itself).
    moving_fns: &'a MovingFns,
    /// The other cursor handles the body binds: naming one puts it in the cursor.
    handles: BTreeSet<String>,
    /// The names each open scope binds.
    scopes: Vec<Vec<String>>,
    jumps: Vec<Jump>,
}

/// Checks the body `body` of the walk `for mut o in SetToNext::X(..)` at `span` (labelled
/// `label`): every path that goes round leaves the walk's object in `o` and the cursor.
pub(super) fn check(
    span: Span,
    o: &str,
    body: &[V2Stmt],
    label: Option<&str>,
    moving_fns: &MovingFns,
    plain: &Locals,
) -> Result<()> {
    if let Some(at) = rebinds(body, o) {
        return Err(Error::at(
            at,
            format!("'{o}' is bound again inside its 'for mut' walk: name the new value otherwise"),
        ));
    }
    if let Some(at) = raw_in(body) {
        return Err(Error::at(
            at,
            "a 'for mut' walk's body cannot hold raw code, which may move the cursor or write the walk's object where the compiler cannot follow: walk with 'while'",
        ));
    }
    let mut handles = BTreeSet::new();
    let mut guard = None;
    walk_stmts(body, &mut |s| {
        if let Some((_, n, _)) = handle_let(s).or_else(|| option_handle(s)) {
            handles.insert(n.to_owned());
        }
        if let Some((_, n, _)) = first_let(s) {
            handles.insert(n.to_owned());
        }
        if let V2Stmt::ForEach {
            binding,
            iter: ForEachIter::SetToNext { .. },
            ..
        } = s
        {
            handles.insert(binding.clone());
        }
        if let V2Stmt::Guard { span, .. } | V2Stmt::Release { span, .. } = s {
            guard = guard.or(Some(*span));
        }
    });
    if let Some(at) = guard {
        return Err(Error::at(
            at,
            "a 'for mut' walk's body cannot hold a guard, whose glue runs where the compiler does not follow the walk's object: walk with 'while'",
        ));
    }
    handles.remove(o);
    let moving_fns = moving_fns.without_handle(o);
    let mut w = Walk {
        o,
        label,
        plain,
        moving_fns: &moving_fns,
        handles,
        scopes: Vec::new(),
        jumps: Vec::new(),
    };
    let start = Some(Held {
        copies: BTreeSet::from([o.to_owned()]),
        holds: true,
        cur: true,
    });
    let end = w.list(body, start, &[])?;
    w.goes_round(span, end)
}

impl Walk<'_> {
    /// The error where a pass that goes round (at `at`) may leave another object in the
    /// binding or the cursor.
    fn goes_round(&self, at: Span, st: State) -> Result<()> {
        let Some(h) = st else { return Ok(()) };
        if h.cur {
            return Ok(());
        }
        let o = self.o;
        Err(Error::at(
            at,
            format!(
                "a pass of this 'for mut' walk can go round with the cursor on another object than the one the walk found, and the walk's step goes on from the object the cursor holds: put the walk's object back in '{o}' ('let s = {o};' .. '{o} = s;') on every path that goes round, or walk with 'while'"
            ),
        ))
    }

    fn list(&mut self, list: &[V2Stmt], mut st: State, bound: &[String]) -> Result<State> {
        self.scopes.push(bound.to_vec());
        if let Some(h) = &mut st {
            for n in bound {
                h.copies.remove(n);
            }
        }
        for s in list {
            if st.is_none() {
                break;
            }
            st = self.stmt(s, st)?;
        }
        let scope = self.scopes.pop().unwrap_or_default();
        Ok(st.map(|mut h| {
            for n in &scope {
                h.copies.remove(n);
            }
            h
        }))
    }

    /// Notes that `s` binds its names in the innermost scope, which forgets any copy in them.
    fn bind(&mut self, s: &V2Stmt, h: &mut Held) {
        for n in s.binding_names() {
            self.shared(n, h);
        }
        for n in s.binding_names() {
            h.copies.remove(n);
            if let Some(scope) = self.scopes.last_mut() {
                scope.push(n.clone());
            }
        }
    }

    fn stmt(&mut self, s: &V2Stmt, st: State) -> Result<State> {
        let Some(mut h) = st else { return Ok(None) };
        match s {
            V2Stmt::Let {
                name,
                tuple: None,
                init,
                ..
            } => {
                self.restore(s, &mut h);
                let copy = self.copy_of(init, &h);
                self.effect(s, &mut h)?;
                self.bind(s, &mut h);
                if copy && self.plain.admits(name) {
                    h.copies.insert(name.clone());
                }
                Ok(Some(h))
            }
            V2Stmt::Let { .. } | V2Stmt::LetUninit { .. } => {
                self.restore(s, &mut h);
                self.effect(s, &mut h)?;
                self.bind(s, &mut h);
                Ok(Some(h))
            }
            V2Stmt::Assign {
                target: V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                value,
                ..
            } if n == self.o || n == CURSOR || self.plain.admits(n) => {
                self.restore(s, &mut h);
                let copy = self.copy_of(value, &h);
                self.effect(s, &mut h)?;
                if n == self.o {
                    // `o` is the cursor: the assignment puts its value there.
                    h.holds = true;
                    h.cur = copy;
                } else if n == CURSOR {
                    // `stack_obj = E;` puts `E` in the cursor; `o` keeps its value.
                    h.holds = is_ident(value, self.o);
                    h.cur = copy;
                }
                if copy && n != CURSOR {
                    h.copies.insert(n.clone());
                }
                Ok(Some(h))
            }
            V2Stmt::Assign { .. } | V2Stmt::Expr { .. } => {
                self.restore(s, &mut h);
                self.effect(s, &mut h)?;
                Ok(Some(h))
            }
            V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => Ok(None),
            V2Stmt::Break { label, .. } => {
                match self.to(label.as_deref()) {
                    To::Inner(i) => {
                        let h = self.leave(h, self.jumps[i].depth);
                        self.jumps[i].breaks = join(self.jumps[i].breaks.take(), Some(h));
                    }
                    To::Walk | To::Out => {}
                }
                Ok(None)
            }
            V2Stmt::Continue { span, label } => {
                match self.to(label.as_deref()) {
                    To::Inner(i) => {
                        let h = self.leave(h, self.jumps[i].depth);
                        self.jumps[i].conts = join(self.jumps[i].conts.take(), Some(h));
                    }
                    To::Walk => self.goes_round(*span, Some(h))?,
                    To::Out => {}
                }
                Ok(None)
            }
            V2Stmt::Block { label, body, .. } => {
                if label.is_empty() {
                    return self.list(body, Some(h), &[]);
                }
                self.jumps.push(Jump {
                    label: Some(label.clone()),
                    is_loop: false,
                    depth: self.scopes.len(),
                    breaks: None,
                    conts: None,
                });
                let end = self.list(body, Some(h), &[]);
                let jump = self.jumps.pop().expect("pushed above");
                Ok(join(end?, jump.breaks))
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                span,
            } => {
                self.effect_expr(*span, cond, &mut h)?;
                let a = self.list(then_body, Some(h.clone()), &[])?;
                let b = self.list(else_body, Some(h), &[])?;
                Ok(join(a, b))
            }
            V2Stmt::IfLetSome {
                span,
                name,
                tuple,
                init,
                then_body,
                else_body,
                ..
            } => {
                self.effect_expr(*span, init, &mut h)?;
                if option_handle(s).is_some() {
                    displace(&mut h);
                }
                let bound: Vec<String> = tuple
                    .clone()
                    .unwrap_or_else(|| vec![name.clone()])
                    .into_iter()
                    .filter(|n| n != "_")
                    .collect();
                let a = self.list(then_body, Some(h.clone()), &bound)?;
                let b = self.list(else_body, Some(h), &[])?;
                Ok(join(a, b))
            }
            V2Stmt::LetSome {
                span,
                init,
                else_body,
                ..
            } => {
                self.effect_expr(*span, init, &mut h)?;
                if option_handle(s).is_some() {
                    displace(&mut h);
                }
                // The `else` diverges: only its jumps go anywhere.
                self.list(else_body, Some(h.clone()), &[])?;
                self.bind(s, &mut h);
                Ok(Some(h))
            }
            V2Stmt::Match {
                span,
                scrutinee,
                arms,
            } => {
                self.effect_expr(*span, scrutinee, &mut h)?;
                let mut out = None;
                let mut total = false;
                for a in arms {
                    let bound = match &a.pattern {
                        MatchPattern::Ident(_, n) => {
                            total = true;
                            vec![n.clone()]
                        }
                        MatchPattern::Wildcard(_) => {
                            total = true;
                            Vec::new()
                        }
                        _ => Vec::new(),
                    };
                    let end = self.list(&a.body, Some(h.clone()), &bound)?;
                    out = join(out, end);
                }
                if !total {
                    out = join(out, Some(h));
                }
                Ok(out)
            }
            V2Stmt::While {
                span,
                cond,
                body,
                label,
                ..
            } => {
                let forever = matches!(cond, V2Expr::Bool(_, true));
                self.looped(label, h, body, &[], forever, None, &mut |w, h| {
                    w.effect_expr(*span, cond, h)
                })
            }
            V2Stmt::ForEach {
                span,
                binding,
                iter,
                body,
                else_body,
                label,
                ..
            } => {
                for e in iter.exprs() {
                    self.effect_expr(*span, e, &mut h)?;
                }
                let objects = !matches!(iter, ForEachIter::Range { .. } | ForEachIter::Anim(_));
                let bound: Vec<String> = (binding != "_")
                    .then(|| binding.clone())
                    .into_iter()
                    .collect();
                self.looped(
                    label,
                    h,
                    body,
                    &bound,
                    false,
                    else_body.as_deref(),
                    &mut |_, h| {
                        // Each pass of an object loop moves the cursor to its next object.
                        if objects {
                            displace(h);
                        }
                        Ok(())
                    },
                )
            }
            V2Stmt::Guard { span, .. }
            | V2Stmt::Release { span, .. }
            | V2Stmt::RawAir { span, .. } => Err(Error::at(
                *span,
                "a 'for mut' walk's body cannot hold this statement: walk with 'while'",
            )),
        }
    }

    /// A loop of the body (labelled `label`, binding `bound` in `body`), entered with
    /// `start`: what its head knows goes round until it settles. `head` is what a pass does
    /// before the body (its test, its step); `forever` loops leave only by a jump, and
    /// `else_body` runs where the loop runs out.
    #[allow(clippy::too_many_arguments)]
    fn looped(
        &mut self,
        label: &Option<String>,
        start: Held,
        body: &[V2Stmt],
        bound: &[String],
        forever: bool,
        else_body: Option<&[V2Stmt]>,
        head: &mut dyn FnMut(&Self, &mut Held) -> Result<()>,
    ) -> Result<State> {
        let mut entry = start;
        loop {
            let mut at = entry.clone();
            head(self, &mut at)?;
            self.jumps.push(Jump {
                label: label.clone(),
                is_loop: true,
                depth: self.scopes.len(),
                breaks: None,
                conts: None,
            });
            let end = self.list(body, Some(at.clone()), bound);
            let jump = self.jumps.pop().expect("pushed above");
            let back = join(end?, jump.conts);
            let next = match join(Some(entry.clone()), back) {
                Some(next) => next,
                None => entry.clone(),
            };
            if next == entry {
                let out = if forever { None } else { Some(at) };
                let out = match else_body {
                    Some(list) => self.list(list, out, &[])?,
                    None => out,
                };
                return Ok(join(out, jump.breaks));
            }
            entry = next;
        }
    }

    /// Where `break`/`continue` (labelled `label`) goes.
    fn to(&self, label: Option<&str>) -> To {
        let inner = self.jumps.iter().rposition(|j| match label {
            None => j.is_loop,
            Some(l) => j.label.as_deref() == Some(l),
        });
        match inner {
            Some(i) => To::Inner(i),
            None if label.is_none() || label == self.label => To::Walk,
            None => To::Out,
        }
    }

    /// `h` as a jump leaves the scopes opened at `depth` and inside.
    fn leave(&self, mut h: Held, depth: usize) -> Held {
        for scope in &self.scopes[depth.min(self.scopes.len())..] {
            for n in scope {
                h.copies.remove(n);
            }
        }
        h
    }

    /// Forgets the copies in the other names that may share `name`'s word (a write or a
    /// binding of `name` writes it): `#[temp]` names share registers, `#[slot(N)]` names the
    /// frame word `local[N]`.
    fn shared(&self, name: &str, h: &mut Held) {
        let Some(home) = self.plain.home(name) else {
            return;
        };
        if home == Home::Frame {
            return;
        }
        h.copies
            .retain(|n| n == name || n == self.o || self.plain.home(n) != Some(home));
    }

    /// Whether `e` reads a name holding the walk's object.
    fn copy_of(&self, e: &V2Expr, h: &Held) -> bool {
        match e {
            V2Expr::Ident(_, n) if n == CURSOR => h.cur,
            V2Expr::Ident(_, n) => h.copies.contains(n),
            V2Expr::Unsafe { inner, .. } => self.copy_of(inner, h),
            _ => false,
        }
    }

    /// What evaluating `e` (a test, a scrutinee, an initializer) does.
    fn effect_expr(&self, span: Span, e: &V2Expr, h: &mut Held) -> Result<()> {
        let s = V2Stmt::Expr {
            span,
            expr: e.clone(),
        };
        self.restore(&s, h);
        self.effect(&s, h)
    }

    /// A read of `o` in `s` where the cursor no longer holds it puts it back there first.
    fn restore(&self, s: &V2Stmt, h: &mut Held) {
        if !h.holds && super::reads_handle(s, self.o) {
            h.holds = true;
            h.cur = h.copies.contains(self.o);
        }
    }

    /// What running the statement `s` whole (an expression's, an assignment's, a binding's
    /// work; not the lists of a compound statement, whose test alone it is then) does to
    /// what `h` knows.
    fn effect(&self, s: &V2Stmt, h: &mut Held) -> Result<()> {
        let list = std::slice::from_ref(s);
        // A jump out of an expression (a diverging branch of `let x = if ..`).
        let mut jump = None;
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } = x {
                    walk_stmts(body, &mut |t| {
                        if let V2Stmt::Break { span, .. } | V2Stmt::Continue { span, .. } = t {
                            jump = jump.or(Some(*span));
                        }
                    });
                }
            });
        }
        if let Some(at) = jump {
            return Err(Error::at(
                at,
                "a 'for mut' walk's body cannot jump out of an expression: write the 'if' as a statement",
            ));
        }
        if moves_cursor(s, self.moving_fns) || self.handles.iter().any(|n| mentions(s, n)) {
            displace(h);
        }
        let (written, frame) = written(list, self.moving_fns);
        if frame {
            h.copies.retain(|n| n == self.o);
        }
        if !calls_nothing(s) {
            h.copies.retain(|n| !self.plain.is_temp(n));
        }
        for n in &written {
            self.shared(n, h);
        }
        for n in &written {
            if n == self.o {
                // Only a write of its value: `o = E;` or `&mut o`, not `o.attr[1] = E;`.
                if super::writes(list, n).is_some() {
                    // A step of `o` (or `o = E;`, which the caller then follows) moves the
                    // cursor, with `o`, to another object.
                    h.copies.remove(n);
                    h.holds = true;
                    h.cur = false;
                }
            } else {
                h.copies.remove(n);
            }
        }
        Ok(())
    }
}

/// The names `list` (nested statements, closures and diverging branches included) may write:
/// the root of each assignment's target, of each `&mut`, and of each flag method's receiver
/// that writes it in place; and whether it may write a frame word by number (`local[N]`,
/// `param[N]`) or call an inline helper holding raw code or writing one.
fn written(list: &[V2Stmt], moving_fns: &MovingFns) -> (BTreeSet<String>, bool) {
    fn root(e: &V2Expr) -> Option<&V2Expr> {
        match e {
            V2Expr::Ident(..) => Some(e),
            V2Expr::Index { base, .. } | V2Expr::Field { base, .. } => root(base),
            V2Expr::Deref { inner, .. } | V2Expr::Unsafe { inner, .. } => root(inner),
            _ => None,
        }
    }
    let mut names = BTreeSet::new();
    let mut frame = super::calls_raw_helper(list, moving_fns).is_some()
        || super::calls_helper_in(list, &moving_fns.frame).is_some();
    let note = |target: &V2Expr, names: &mut BTreeSet<String>, frame: &mut bool| {
        if let V2Expr::Index { base, .. } = target
            && (is_ident(base, "local") || is_ident(base, "param"))
        {
            *frame = true;
        }
        if let Some(V2Expr::Ident(_, n)) = root(target) {
            names.insert(n.clone());
        }
    };
    walk_stmts(list, &mut |s| {
        if let V2Stmt::Assign { target, .. } = s {
            note(target, &mut names, &mut frame);
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| match x {
                V2Expr::MutRef { inner, .. } => note(inner, &mut names, &mut frame),
                V2Expr::MethodCall {
                    receiver, method, ..
                } if IN_PLACE_METHODS.contains(&method.as_str()) => {
                    note(receiver, &mut names, &mut frame);
                }
                _ => {}
            });
        }
    });
    (names, frame)
}

/// Whether `list` (nested statements, closures and diverging branches included) may write a
/// frame word by number (`local[N]`, `param[N]`), as [`written`] finds.
pub(super) fn writes_frame_word(list: &[V2Stmt]) -> bool {
    written(list, &MovingFns::default()).1
}
