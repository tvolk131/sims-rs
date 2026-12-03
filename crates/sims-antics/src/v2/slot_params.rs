//! Constant slot parameters: a `Route::to_param(i)` / `Snap::to_param(i)` (or `to(name)` of
//! an argument word) reached only by `param[i] = K;` is `to(K)`, the slot by number.
//!
//! A structured reaching-constant analysis of one tree body, per argument word: the word's
//! value is `K` after `param[i] = K;`, unknown after any other write (a compound assignment,
//! `&mut`, a `raw { }` block, a `sleep` or animation for word 0, which count down or land
//! events in it), and the join of the paths that reach a point (a loop's head joins every
//! write its body makes; a labelled block's end joins its writes too). A use reads the word's
//! value where it runs.

use crate::error::Span;
use crate::v2::ast::{MatchPattern, V2AssignOp, V2Expr, V2Stmt, V2UnaryOp};
use crate::v2::specialize::{stmt_bodies, stmt_exprs, visit_expr};
use std::collections::{BTreeMap, BTreeSet};

/// One word's folds: each use written by its constant, and the writes that go with them
/// (`drop_writes`, every `param[i] = K;` of the body) when nothing else reads the word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WordFold {
    pub word: i64,
    /// Each foldable use: the span of the `Route::to_param(..)` / `Snap::to(..)` call and
    /// the slot it names.
    pub sites: Vec<(Span, i64)>,
    /// Spans of the `param[i] = K;` statements no read observes once every use is folded;
    /// empty when some read keeps them.
    pub drop_writes: Vec<Span>,
}

/// Calls that write argument word 0 unseen: `sleep`/`idle` count down in it (and the
/// `std::motives` loops that sleep), and an animation lands its events there.
const WORD0_WRITERS: [&str; 7] = [
    "sleep",
    "idle",
    "restore_motive_tracked",
    "restore_two_motives_tracked",
    "repair_by_progress",
    "animate",
    "Anim",
];

/// Calls that may read an argument word the source does not name: text formatters (whose
/// text may name one as `$Param:i`), Set To Next (its category search reads word 0) and
/// `RunTreeByName`. A write such a tree makes is kept.
const IMPLICIT_READERS: [&str; 6] = [
    "Dialog",
    "dialog",
    "action_string",
    "action_label",
    "SetToNext",
    "RunTreeByName",
];

/// The word an expression names: `param[N]` (with `param` unbound), or a name `names` binds.
fn word_of(e: &V2Expr, names: &BTreeMap<String, i64>) -> Option<i64> {
    match e {
        V2Expr::Index { base, index, .. } => match (base.as_ref(), index.as_ref()) {
            (V2Expr::Ident(_, b), V2Expr::Int(_, n))
                if b == "param" && !names.contains_key("param") =>
            {
                Some(*n)
            }
            _ => None,
        },
        V2Expr::Ident(_, n) => names.get(n).copied(),
        _ => None,
    }
}

/// A constant written as a literal (`K` or `-K`).
fn literal(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Int(_, n) => Some(*n),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, n) => Some(-n),
            _ => None,
        },
        _ => None,
    }
}

/// The slot-parameter use `e` is, of word `word`: `Route::to_param(N)` / `Snap::to_param(N)`
/// with `N == word`, or `Route::to(x)` / `Snap::to(x)` of the word.
fn site_word(e: &V2Expr, names: &BTreeMap<String, i64>) -> Option<i64> {
    let V2Expr::Call { callee, args, .. } = e else {
        return None;
    };
    let V2Expr::Path(_, path) = callee.as_ref() else {
        return None;
    };
    let [kind, method] = path.as_slice() else {
        return None;
    };
    if !matches!(kind.as_str(), "Route" | "Snap") {
        return None;
    }
    let [arg] = args.as_slice() else {
        return None;
    };
    match method.as_str() {
        "to_param" => match arg.value {
            V2Expr::Int(_, n) => Some(n),
            _ => None,
        },
        "to" => word_of(&arg.value, names),
        _ => None,
    }
}

/// What a body does with one word.
#[derive(Default)]
struct Facts {
    sites: Vec<(Span, Option<i64>)>,
    /// A read other than a slot-parameter use (or a use the analysis cannot fold).
    other_read: bool,
    /// A write other than `param[i] = K;`.
    other_write: bool,
    const_writes: Vec<Span>,
    /// The word appears where the analysis does not follow it (a closure, a block value, a
    /// `defer`): nothing is folded.
    bail: bool,
}

struct Walk<'a> {
    word: i64,
    names: &'a BTreeMap<String, i64>,
    /// Whether a call node may run user code inlined into this frame, which may read or write
    /// any argument word (an inline helper's `#[param(i)] let` or `raw { }`).
    user_call: &'a dyn Fn(&V2Expr) -> bool,
    facts: Facts,
}

/// The join of two reaching values.
fn join(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    if a == b { a } else { None }
}

/// The join of the paths that fall through: `None` when none does.
fn join_reach(a: Option<Option<i64>>, b: Option<Option<i64>>) -> Option<Option<i64>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(join(a, b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    }
}

impl Walk<'_> {
    /// Whether `list` names the word anywhere (nested statements, closures and raw code
    /// included).
    fn mentions(&self, list: &[V2Stmt]) -> bool {
        list.iter().any(|s| self.stmt_mentions(s))
    }

    fn stmt_mentions(&self, s: &V2Stmt) -> bool {
        if let V2Stmt::RawAir { code, .. } = s {
            return code.contains("param") || self.names.keys().any(|n| code.contains(n.as_str()));
        }
        stmt_exprs(s).into_iter().any(|e| self.expr_mentions(e))
            || stmt_bodies(s).into_iter().any(|b| self.mentions(b))
    }

    fn expr_mentions(&self, e: &V2Expr) -> bool {
        let mut found = false;
        visit_expr(e, &mut |x| {
            found |= word_of(x, self.names) == Some(self.word)
                || site_word(x, self.names) == Some(self.word);
            if let V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } = x {
                found |= self.mentions(body);
            }
        });
        found
    }

    /// Every value `list` may write to the word: `Some(K)` for `param[i] = K;`, `None` for
    /// anything else.
    fn writes(&self, list: &[V2Stmt], out: &mut Vec<Option<i64>>) {
        for s in list {
            match s {
                V2Stmt::Assign {
                    target, op, value, ..
                } if word_of(target, self.names) == Some(self.word) => {
                    out.push(if *op == V2AssignOp::Set {
                        literal(value)
                    } else {
                        None
                    });
                }
                V2Stmt::RawAir { .. } => out.push(None),
                _ => {}
            }
            if stmt_exprs(s).into_iter().any(|e| self.expr_writes(e)) {
                out.push(None);
            }
            for b in stmt_bodies(s) {
                self.writes(b, out);
            }
        }
    }

    /// Whether evaluating `e` may write the word: `&mut` of it, a call to user code, or
    /// (word 0) a call that counts down or lands events in it.
    fn expr_writes(&self, e: &V2Expr) -> bool {
        let mut found = false;
        visit_expr(e, &mut |x| match x {
            V2Expr::MutRef { inner, .. } => {
                found |= word_of(inner, self.names) == Some(self.word);
            }
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } if (self.user_call)(x) => {
                found = true;
            }
            V2Expr::Call { callee, .. } if self.word == 0 => {
                found |= match callee.as_ref() {
                    V2Expr::Ident(_, n) => WORD0_WRITERS.contains(&n.as_str()),
                    V2Expr::Path(_, p) => p.iter().any(|s| WORD0_WRITERS.contains(&s.as_str())),
                    _ => false,
                };
            }
            V2Expr::Path(_, p) if self.word == 0 => {
                found |= p.first().is_some_and(|s| s == "Anim");
            }
            // A closure (an animation's event handler) or a block value runs its statements
            // here: their writes and helper calls count.
            V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
                found |= self.body_effects(body);
            }
            _ => {}
        });
        found
    }

    /// Whether running `list` may write the word or call user code (which may also read it).
    fn body_effects(&self, list: &[V2Stmt]) -> bool {
        let mut writes = Vec::new();
        self.writes(list, &mut writes);
        !writes.is_empty()
    }

    /// Records the reads and uses of `e`, evaluated with the word at `state`. A use in an
    /// expression that may also write the word reads an unknown value (the order of its
    /// parts is not followed), and a call to user code may read the word.
    fn scan(&mut self, e: &V2Expr, state: Option<i64>) {
        let state = if self.expr_writes(e) { None } else { state };
        let word = self.word;
        let names = self.names;
        let user_call = self.user_call;
        let mut sites = Vec::new();
        let mut site_args: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut reads = false;
        let mut opaque = false;
        visit_expr(e, &mut |x| {
            if site_word(x, names) == Some(word) {
                sites.push(x.span());
                if let V2Expr::Call { args, .. } = x
                    && let Some(a) = args.first()
                {
                    let s = a.value.span();
                    site_args.insert((s.line, s.column));
                }
            }
            if word_of(x, names) == Some(word) {
                let s = x.span();
                if !site_args.contains(&(s.line, s.column)) {
                    reads = true;
                }
            }
            if let V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } = x
                && (self.mentions(body) || self.body_effects(body))
            {
                opaque = true;
            }
            if matches!(x, V2Expr::Call { .. } | V2Expr::MethodCall { .. }) && user_call(x) {
                reads = true;
            }
        });
        self.facts.other_read |= reads;
        self.facts.bail |= opaque;
        for s in sites {
            self.facts.sites.push((s, state));
        }
    }

    /// The word's value after `list` from `state`: `None` when no path falls through.
    fn flow(&mut self, list: &[V2Stmt], mut state: Option<i64>) -> Option<Option<i64>> {
        for s in list {
            state = self.stmt(s, state)?;
        }
        Some(state)
    }

    /// The loop head's value: `state` joined with every write of `body`.
    fn head(&self, body: &[V2Stmt], state: Option<i64>) -> Option<i64> {
        let mut writes = Vec::new();
        self.writes(body, &mut writes);
        writes.into_iter().fold(state, join)
    }

    fn stmt(&mut self, s: &V2Stmt, state: Option<i64>) -> Option<Option<i64>> {
        match s {
            V2Stmt::Assign {
                target, op, value, ..
            } if word_of(target, self.names) == Some(self.word) => {
                self.scan(value, state);
                if *op == V2AssignOp::Set
                    && let Some(k) = literal(value)
                {
                    self.facts
                        .const_writes
                        .push(crate::v2::specialize::stmt_span(s));
                    return Some(Some(k));
                }
                // A compound assignment reads the word too.
                self.facts.other_read |= *op != V2AssignOp::Set;
                self.facts.other_write = true;
                Some(None)
            }
            V2Stmt::RawAir { code, .. } => {
                if code.contains("param") {
                    self.facts.bail = true;
                }
                self.facts.other_write = true;
                Some(None)
            }
            V2Stmt::Defer { body, .. } => {
                // A deferred body runs at a scope exit the walk does not place: one that names
                // the word, writes it or calls user code is not followed.
                if self.mentions(body) || self.body_effects(body) {
                    self.facts.bail = true;
                }
                Some(state)
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.scan(cond, state);
                let state = self.after_expr_writes(cond, state);
                let t = self.flow(then_body, state);
                let e = self.flow(else_body, state);
                join_reach(t, e)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                self.scan(init, state);
                let state = self.after_expr_writes(init, state);
                let t = self.flow(then_body, state);
                let e = self.flow(else_body, state);
                join_reach(t, e)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                self.scan(init, state);
                let state = self.after_expr_writes(init, state);
                // The `else` diverges.
                let _ = self.flow(else_body, state);
                Some(state)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.scan(scrutinee, state);
                let state = self.after_expr_writes(scrutinee, state);
                // A `match` with no wildcard may fall past its arms.
                let wild = arms
                    .iter()
                    .any(|a| matches!(a.pattern, MatchPattern::Wildcard(..)));
                let mut out = if wild { None } else { Some(state) };
                for a in arms {
                    let arm = self.flow(&a.body, state);
                    out = join_reach(out, arm);
                }
                out
            }
            V2Stmt::While { cond, body, .. } => {
                // The test runs at the head, each time round: its writes join there too.
                let head = self.head(body, state);
                let head = self.after_expr_writes(cond, head);
                self.scan(cond, head);
                let _ = self.flow(body, head);
                Some(head)
            }
            V2Stmt::ForEach {
                body, else_body, ..
            } => {
                let mut state = state;
                for e in stmt_exprs(s) {
                    self.scan(e, state);
                    state = self.after_expr_writes(e, state);
                }
                let head = self.head(body, state);
                let _ = self.flow(body, head);
                match else_body {
                    Some(b) => join_reach(self.flow(b, head), Some(head)),
                    None => Some(head),
                }
            }
            V2Stmt::Block { body, .. } | V2Stmt::CountedFor { lowered: body, .. } => {
                // A `break 'label;` leaves from any point of the body.
                let fall = self.flow(body, state);
                join_reach(fall, Some(self.head(body, state)))
            }
            V2Stmt::WithLock {
                lock_expr, body, ..
            } => {
                self.scan(lock_expr, state);
                let state = self.after_expr_writes(lock_expr, state);
                self.flow(body, state)
            }
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } => None,
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.scan(v, state);
                }
                None
            }
            V2Stmt::ReturnError { .. } => None,
            _ => {
                let mut next = state;
                for e in stmt_exprs(s) {
                    self.scan(e, next);
                    next = self.after_expr_writes(e, next);
                }
                Some(next)
            }
        }
    }

    fn after_expr_writes(&mut self, e: &V2Expr, state: Option<i64>) -> Option<i64> {
        if self.expr_writes(e) {
            self.facts.other_write = true;
            None
        } else {
            state
        }
    }
}

/// The folds of a tree body ([`WordFold`]): `names` maps the tree's positional `i16`
/// parameters to their words (a `#[param(N)] let` in the body is added). Only words some use
/// names. `user_call` tells a call that may run user code inlined into the frame (see
/// [`Walk::user_call`]). A slot is folded only to a value a literal slot can name (`0..`).
pub(crate) fn constant_slot_params(
    body: &[V2Stmt],
    params: &BTreeMap<String, i64>,
    slot_names: &BTreeSet<String>,
    user_call: &dyn Fn(&V2Expr) -> bool,
) -> Vec<WordFold> {
    let mut names = params.clone();
    let mut lets = Vec::new();
    collect_param_lets(body, &mut lets);
    // A name bound twice (two `#[param]` lets in different scopes, or one that a positional
    // parameter's name also has) is not followed: the map has no scopes.
    let mut twice = BTreeSet::new();
    for (name, n) in lets {
        if names.insert(name.clone(), n).is_some() {
            twice.insert(name);
        }
    }
    names.retain(|n, _| !twice.contains(n));
    // `to(name)` of a routing slot's name is the slot, as in the compiler.
    names.retain(|n, _| !slot_names.contains(n));
    // A name some `let` rebinds is not followed.
    let mut rebound = BTreeSet::new();
    collect_let_names(body, &mut rebound);
    names.retain(|n, _| !rebound.contains(n));
    let mut words = BTreeSet::new();
    for_each_expr(body, &mut |e| {
        visit_expr(e, &mut |x| {
            if let Some(w) = site_word(x, &names) {
                words.insert(w);
            }
        });
    });
    let mut text = false;
    let mut raw = false;
    for_each_stmt(body, &mut |s| raw |= matches!(s, V2Stmt::RawAir { .. }));
    for_each_expr(body, &mut |e| {
        visit_expr(e, &mut |x| match x {
            V2Expr::Call { callee, .. } => {
                text |= match callee.as_ref() {
                    V2Expr::Ident(_, n) => IMPLICIT_READERS.contains(&n.as_str()),
                    V2Expr::Path(_, p) => p.iter().any(|s| IMPLICIT_READERS.contains(&s.as_str())),
                    _ => false,
                };
            }
            V2Expr::Path(_, p) => {
                text |= p
                    .first()
                    .is_some_and(|s| IMPLICIT_READERS.contains(&s.as_str()));
            }
            _ => {}
        });
    });
    let mut out = Vec::new();
    for word in words {
        let mut walk = Walk {
            word,
            names: &names,
            user_call,
            facts: Facts::default(),
        };
        // The word holds the caller's argument on entry.
        let _ = walk.flow(body, None);
        let facts = walk.facts;
        if facts.bail {
            continue;
        }
        let sites: Vec<(Span, i64)> = facts
            .sites
            .iter()
            .filter_map(|&(s, v)| Some((s, v.filter(|k| (0..=i64::from(i16::MAX)).contains(k))?)))
            .collect();
        if sites.is_empty() {
            continue;
        }
        let all_folded = sites.len() == facts.sites.len();
        let drop_writes = if all_folded && !facts.other_read && !facts.other_write && !text && !raw
        {
            facts.const_writes
        } else {
            Vec::new()
        };
        out.push(WordFold {
            word,
            sites,
            drop_writes,
        });
    }
    out
}

fn collect_param_lets(list: &[V2Stmt], out: &mut Vec<(String, i64)>) {
    for s in list {
        if let V2Stmt::LetUninit {
            name,
            param: Some(n),
            ..
        } = s
        {
            out.push((name.clone(), i64::from(*n)));
        }
        for b in stmt_bodies(s) {
            collect_param_lets(b, out);
        }
    }
}

fn collect_let_names(list: &[V2Stmt], out: &mut BTreeSet<String>) {
    for_each_stmt(list, &mut |s| match s {
        V2Stmt::Let { name, .. }
        | V2Stmt::LetSome { name, .. }
        | V2Stmt::IfLetSome { name, .. }
        | V2Stmt::LetUninit {
            name, param: None, ..
        }
        | V2Stmt::ForEach { binding: name, .. } => {
            out.insert(name.clone());
        }
        _ => {}
    });
}

fn for_each_stmt<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt)) {
    for s in list {
        f(s);
        for b in stmt_bodies(s) {
            for_each_stmt(b, f);
        }
    }
}

fn for_each_expr<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Expr)) {
    for_each_stmt(list, &mut |s| {
        for e in stmt_exprs(s) {
            f(e);
        }
    });
}
