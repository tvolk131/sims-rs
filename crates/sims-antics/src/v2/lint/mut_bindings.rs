//! `missing_mut` and `needless_mut`: a `let` says `mut` exactly when the body writes the
//! binding where it may already hold a value, as Rust asks.
//!
//! A binding needs `mut` when the body passes it as `&mut`, assigns it with a compound
//! operator (`x += 1`), or assigns it where it may already be set: anywhere after an
//! initialized `let x = v;` or a `#[param(N)] let` (which holds the caller's argument), and,
//! for a deferred `let x: i16;`, at an assignment some path reaches after an earlier one (a
//! second assignment, or one a loop goes round to again). `let x: i16; if c { x = 1; } else
//! { x = 2; }` needs none.
//!
//! The compiler gives a `let` one frame word whether it says `mut` or not, so neither fix
//! changes the built bytes. Both stand aside where the source cannot tell: a `raw { }` block
//! that names the binding or addresses `local[N]`, a write to a frame word by number
//! (`local[N]`, `param[N]`, and `temp[N]` for a `#[temp]` binding) that may be the binding's
//! own, a raw edge that may land anywhere, a closure or `defer` that assigns it, and a second
//! binding of the same name in its scope (in a diverging branch too).

use super::*;

/// What [`MutFlow`] found of one binding.
#[derive(Default)]
struct MutFlow<'n> {
    name: &'n str,
    /// The body writes it where it may already hold a value.
    needs: bool,
    /// The source cannot tell.
    unknown: bool,
    /// Per enclosing loop or labelled block (innermost last): its label, whether it is a loop
    /// (an unlabelled `break` / `continue` names the innermost loop), and the states its
    /// `break`s and `continue`s leave with.
    targets: Vec<Target>,
}

struct Target {
    label: Option<String>,
    is_loop: bool,
    breaks: State,
    continues: State,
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

/// Whether `x` writes `name` in place: `&mut name`, or a flag method on it
/// (`name.set(F)`, `.clear(F)`, `.set_all([..])`, `.clear_all([..])`).
fn writes_in_place(x: &V2Expr, name: &str) -> bool {
    match x {
        V2Expr::MutRef { inner, .. } => is_ident(inner, name),
        V2Expr::MethodCall {
            receiver, method, ..
        } => {
            is_ident(receiver, name)
                && matches!(method.as_str(), "set" | "clear" | "set_all" | "clear_all")
        }
        _ => false,
    }
}

/// Visits each statement of `list` once, nested ones included: the bodies a statement holds,
/// and the diverging branches (`V2Expr::Block`) and closures in its expressions.
fn visit_stmts<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt)) {
    for s in list {
        f(s);
        // `stmt_blocks` also gives a `let`'s and an expression statement's branches and
        // closures; the expression walk below enters those.
        if !matches!(s, V2Stmt::Let { .. } | V2Stmt::Expr { .. }) {
            for b in stmt_blocks(s) {
                visit_stmts(b, f);
            }
        }
        let mut nested = Vec::new();
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Block { body, .. } | V2Expr::Closure { body, .. } = x {
                    nested.push(body);
                }
            });
        }
        for b in nested {
            visit_stmts(b, f);
        }
    }
}

impl MutFlow<'_> {
    /// Notes the expression `e`'s writes, reached in `state`: any `&mut name` needs `mut`, a
    /// closure that writes the binding hides when it runs, and a diverging branch
    /// (`if c { x = 2; return ..; } else { .. }`) runs as statements that leave.
    fn expr(&mut self, e: &V2Expr, state: State) {
        let mut blocks = Vec::new();
        walk_expr(e, &mut |x| match x {
            V2Expr::Block { body, .. } => blocks.push(body),
            _ if writes_in_place(x, self.name) => self.needs = true,
            _ => {}
        });
        for body in blocks {
            // Its `break`s and `continue`s reach their targets; no path falls out of it.
            self.list(body, state);
        }
        for body in crate::v2::specialize::closure_bodies(e) {
            if writes_anywhere(body, self.name) {
                self.unknown = true;
            }
            // A closure's own `&mut name` counts as any other.
            visit_stmts(body, &mut |s| {
                for x in stmt_exprs(s) {
                    walk_expr(x, &mut |y| {
                        if writes_in_place(y, self.name) {
                            self.needs = true;
                        }
                    });
                }
            });
        }
    }

    fn list(&mut self, list: &[V2Stmt], mut state: State) -> State {
        for s in list {
            if state.is_none() || self.unknown {
                return None;
            }
            state = self.stmt(s, state);
        }
        state
    }

    /// The state after `s`, entered in `state` (some path reaches it).
    fn stmt(&mut self, s: &V2Stmt, state: State) -> State {
        let name = self.name;
        match s {
            V2Stmt::Assign {
                target, op, value, ..
            } => {
                self.expr(value, state);
                if is_ident(target, name) {
                    if *op != V2AssignOp::Set || state == Some(true) {
                        self.needs = true;
                    }
                    return Some(true);
                }
                self.expr(target, state);
                state
            }
            // A raw block may write any frame word by number (`local[N] := ..`).
            V2Stmt::RawAir { code, .. } => {
                if raw_names(code, name) || raw_indexes(code, "local") {
                    self.unknown = true;
                }
                state
            }
            V2Stmt::Defer { body, .. } => {
                if writes_anywhere(body, name) {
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
                self.expr(cond, state);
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
                self.expr(init, state);
                let a = self.list(then_body, state);
                let b = self.list(else_body, state);
                join(a, b)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                self.expr(init, state);
                // The `else` leaves; what it does before matters to where it goes.
                self.list(else_body, state);
                state
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee, state);
                // No arm may match: the state before stays among the ways out.
                arms.iter()
                    .fold(state, |acc, arm| join(acc, self.list(&arm.body, state)))
            }
            V2Stmt::WithLock {
                lock_expr, body, ..
            } => {
                self.expr(lock_expr, state);
                self.list(body, state)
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
                )
            }
            V2Stmt::ForEach {
                iter,
                body,
                else_body,
                label,
                ..
            } => {
                let exprs: Vec<&V2Expr> = match iter {
                    ForEachIter::ObjectsByGuid(e) => vec![e],
                    ForEachIter::Range { start, end, .. } => vec![start, end],
                    _ => Vec::new(),
                };
                for e in exprs {
                    self.expr(e, state);
                }
                self.looped(label, body, state, |_, _| {}, true, else_body.as_deref())
            }
            V2Stmt::Break { label, .. } => {
                if let Some(t) = self.target(label.as_deref(), false) {
                    t.breaks = join(t.breaks, state);
                } else {
                    self.unknown = true;
                }
                None
            }
            V2Stmt::Continue { label, .. } => {
                if let Some(t) = self.target(label.as_deref(), true) {
                    t.continues = join(t.continues, state);
                } else {
                    self.unknown = true;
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
            _ => {
                for e in stmt_exprs(s) {
                    self.expr(e, state);
                }
                state
            }
        }
    }

    /// The loop or block a `break` (`continue` when `cont`) labelled `label` leaves.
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

    /// A loop entered in `state`: its head (with `head` reading its test) is reached from
    /// the entry, the end of the body and each `continue`, until that state stops growing.
    /// It ends at a `break` or, when `exits`, at its test (then running `else_body`).
    fn looped(
        &mut self,
        label: &Option<String>,
        body: &[V2Stmt],
        state: State,
        head: impl Fn(&mut Self, State),
        exits: bool,
        else_body: Option<&[V2Stmt]>,
    ) -> State {
        let mut entry = state;
        loop {
            head(self, entry);
            self.targets.push(Target {
                label: label.clone(),
                is_loop: true,
                breaks: None,
                continues: None,
            });
            let end = self.list(body, entry);
            let t = self.targets.pop().expect("pushed above");
            let next = join(entry, join(end, t.continues));
            if next == entry || self.unknown {
                let out = if exits {
                    match else_body {
                        Some(e) => self.list(e, entry),
                        None => entry,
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

/// Whether `list` (and the branches and closures in it) assigns `name` or writes it in
/// place.
fn writes_anywhere(list: &[V2Stmt], name: &str) -> bool {
    let mut hit = false;
    visit_stmts(list, &mut |s| {
        if let V2Stmt::Assign { target, .. } = s
            && is_ident(target, name)
        {
            hit = true;
        }
        if let V2Stmt::RawAir { code, .. } = s {
            hit |= raw_names(code, name);
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| hit |= writes_in_place(x, name));
        }
    });
    hit
}

/// Whether `list` binds `name` again (a `let`, a `for` binding, a closure parameter, a
/// `match` arm's name), in a diverging branch's statements too.
fn binds_again(list: &[V2Stmt], name: &str) -> bool {
    let mut hit = false;
    visit_stmts(list, &mut |s| {
        match s {
            V2Stmt::Let { name: n, .. }
            | V2Stmt::LetUninit { name: n, .. }
            | V2Stmt::LetSome { name: n, .. }
            | V2Stmt::IfLetSome { name: n, .. }
            | V2Stmt::ForEach { binding: n, .. } => hit |= n == name,
            V2Stmt::Match { arms, .. } => {
                hit |= arms
                    .iter()
                    .any(|a| matches!(&a.pattern, MatchPattern::Ident(_, n) if n == name));
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Closure { param, .. } = x {
                    hit |= param == name;
                }
            });
        }
    });
    hit
}

/// Whether `list` writes a frame word by number (`local[N] = ..`, `&mut param[N]`, in a
/// branch or a closure too): one of `bases` that may hold the binding. A raw block counts
/// by its parsed `.air` writes (`crate::v2::lower::raw_air_frame_writes`), and `play_events`
/// by the argument word its handler's event goes to.
fn writes_frame_word(list: &[V2Stmt], bases: &[&str]) -> bool {
    let frame = |e: &V2Expr| {
        matches!(e, V2Expr::Index { base, .. }
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if bases.contains(&b.as_str())))
    };
    let mut hit = false;
    visit_stmts(list, &mut |s| {
        match s {
            V2Stmt::Assign { target, .. } => hit |= frame(target),
            V2Stmt::RawAir { code, .. } => {
                let w = crate::v2::lower::raw_air_frame_writes(code);
                hit |= w.any
                    || !w.words.is_empty()
                    || (w.params && bases.contains(&"param"))
                    || (w.temps && bases.contains(&"temp"));
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| match x {
                V2Expr::MutRef { inner, .. } => hit |= frame(inner),
                V2Expr::MethodCall { method, .. } => hit |= method == "play_events",
                _ => {}
            });
        }
    });
    hit
}

/// `in_temp` when a `#[temp(N)]` pin keeps it in a temp rather than a frame word.
pub(super) fn needs_mut(
    rest: &[V2Stmt],
    name: &str,
    set: bool,
    raw_edges: bool,
    in_temp: bool,
) -> Option<bool> {
    // `local[N]` / `param[N]` may be the binding's own word (`#[slot(0)] let mut x = 7;
    // local[0] = 8;`), and `temp[N]` a temp-pinned binding's.
    let bases: &[&str] = if in_temp {
        &["local", "param", "temp"]
    } else {
        &["local", "param"]
    };
    if raw_edges || binds_again(rest, name) || writes_frame_word(rest, bases) {
        return None;
    }
    let mut flow = MutFlow {
        name,
        ..MutFlow::default()
    };
    flow.list(rest, Some(set));
    (!flow.unknown).then_some(flow.needs)
}

impl FileLinter<'_> {
    /// `missing_mut` / `needless_mut` on the `let` at `list[i]`.
    pub(super) fn let_mut(&mut self, list: &[V2Stmt], i: usize) {
        let (span, name, set) = match &list[i] {
            V2Stmt::Let { span, name, .. } => (*span, name, true),
            V2Stmt::LetUninit {
                span, name, param, ..
            } => (*span, name, param.is_some()),
            _ => return,
        };
        // A binding named `mut` (`let mut mut = 7;`) reads as the keyword once the other goes.
        if name == "_" || name == "mut" {
            return;
        }
        let Some(mut at) = self.offset(span) else {
            return;
        };
        // A pinned `let` starts at its attributes: `#[slot(0)] let x: i16;`.
        let mut in_temp = false;
        while let Some(attr) = self.source[at..].strip_prefix("#[") {
            let Some(close) = attr.find(']') else {
                return;
            };
            in_temp |= attr.starts_with("temp(");
            let rest = &attr[close + 1..];
            at = self.source.len() - rest.trim_start().len();
        }
        let Some(after_let) = self.source[at..].strip_prefix("let") else {
            return;
        };
        let gap = after_let.len() - after_let.trim_start().len();
        let word = at + 3 + gap;
        // A comment before the name (`let /* c */ mut x`) hides where the keyword goes.
        if self.source[word..].starts_with("/*") || self.source[word..].starts_with("//") {
            return;
        }
        // `mut` ends at any character that cannot go on a name: `let mut/* c */ x`.
        let has_mut = self.source[word..]
            .strip_prefix("mut")
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        let Some(needs) = needs_mut(&list[i + 1..], name, set, self.raw_edges, in_temp) else {
            return;
        };
        let (rule, message, help, edit) = match (needs, has_mut) {
            (true, false) => (
                MISSING_MUT,
                format!(
                    "`{name}` is written after it may hold a value, but its `let` is not `mut`"
                ),
                format!("write `let mut {name}`"),
                TextEdit {
                    start: word,
                    end: word,
                    replacement: "mut ".to_owned(),
                },
            ),
            (false, true) => {
                let rest = &self.source[word + 3..];
                let space = rest.len() - rest.trim_start().len();
                (
                    NEEDLESS_MUT,
                    format!(
                        "`{name}` is never written after it holds a value, so its `let` needs no `mut`"
                    ),
                    format!("write `let {name}`"),
                    TextEdit {
                        start: word,
                        end: word + 3 + space,
                        replacement: String::new(),
                    },
                )
            }
            _ => return,
        };
        self.emit_with_fix(
            rule,
            span,
            message,
            Some(help),
            None,
            None,
            Some(LintFix {
                edits: vec![edit],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            }),
        );
    }
}
