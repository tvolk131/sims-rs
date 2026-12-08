//! `needless_mut`: a `let mut` whose binding no statement writes where it may already hold a
//! value, like Rust's `unused_mut`. The compiler refuses the other way round (a write that
//! needs `mut` on a `let` without it, v3.2 Wave 6F-1), so the rule is the compiler's own
//! (`sims_antics::v2::analysis::let_mutability`): a `let mut` the rule does not need is
//! needless.
//!
//! The compiler gives a `let` one frame word whether it says `mut` or not, so the fix does not
//! change the built bytes. It stands aside where the source cannot tell (the shared rule's
//! `Unknown`: a raw edge, a raw block that names the binding, a closure that writes it before
//! it may hold a value), and where the binding's word may change by number: a raw block that
//! addresses `local[N]`, and a write to a frame word by number (`local[N]`, `param[N]`, and
//! `temp[N]` for a `#[temp]` binding) that may be the binding's own.

use super::*;
use sims_antics::v2::analysis::{Mutability, let_mutability, rule_binding};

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

/// Whether `list` writes a frame word by number (`local[N] = ..`, `&mut param[N]`, in a
/// branch or a closure too): one of `bases` that may hold the binding. A raw block counts
/// by its parsed `.air` writes (`sims_antics::v2::lower::raw_air_frame_writes`).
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
                let w = sims_antics::v2::lower::raw_air_frame_writes(code);
                hit |= w.any
                    || !w.words.is_empty()
                    || (w.params && bases.contains(&"param"))
                    || (w.temps && bases.contains(&"temp"));
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::MutRef { inner, .. } = x {
                    hit |= frame(inner);
                }
            });
        }
    });
    hit
}

/// Whether the binding `name` declared just before `rest` (holding a value from the start when
/// `set`) needs `mut`: `Some(true)` wherever the compiler asks for it, `Some(false)` where
/// neither it nor the cautions above see a write that would, `None` where the source cannot
/// tell. `in_temp` when a `#[temp(N)]` pin keeps it in a temp rather than a frame word.
pub(super) fn needs_mut(
    rest: &[V2Stmt],
    name: &str,
    set: bool,
    raw_edges: bool,
    in_temp: bool,
) -> Option<bool> {
    // What the compiler refuses without `mut` always takes it.
    if let Mutability::Needs(..) = let_mutability(rest, name, set, raw_edges, false) {
        return Some(true);
    }
    // `local[N]` / `param[N]` may be the binding's own word (`#[slot(0)] let mut x = 7;
    // local[0] = 8;`), and `temp[N]` a temp-pinned binding's.
    let bases: &[&str] = if in_temp {
        &["local", "param", "temp"]
    } else {
        &["local", "param"]
    };
    if writes_frame_word(rest, bases) {
        return None;
    }
    match let_mutability(rest, name, set, raw_edges, true) {
        Mutability::Needs(..) => Some(true),
        Mutability::Never => Some(false),
        Mutability::Unknown => None,
    }
}

impl FileLinter<'_> {
    /// `needless_mut` on the `let` at `list[i]`.
    pub(super) fn let_mut(&mut self, list: &[V2Stmt], i: usize) {
        let Some((name, true, set)) = rule_binding(&list[i]) else {
            return;
        };
        let span = sims_antics::v2::specialize::stmt_span(&list[i]);
        // A binding named `mut` (`let mut mut = 7;`) reads as the keyword once the other goes.
        if name == "mut" {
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
        // `mut` ends at any character that cannot go on a name: `let mut/* c */ x`. A comment
        // before it (`let /* c */ mut x`) hides where the keyword is.
        let spelled = self.source[word..]
            .strip_prefix("mut")
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        if !spelled || needs_mut(&list[i + 1..], name, set, self.raw_edges, in_temp) != Some(false)
        {
            return;
        }
        let rest = &self.source[word + 3..];
        let space = rest.len() - rest.trim_start().len();
        self.emit_with_fix(
            NEEDLESS_MUT,
            span,
            format!(
                "`{name}` is never written after it holds a value, so its `let` needs no `mut`"
            ),
            Some(format!("write `let {name}`")),
            None,
            None,
            Some(LintFix {
                edits: vec![TextEdit {
                    start: word,
                    end: word + 3 + space,
                    replacement: String::new(),
                }],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            }),
        );
    }
}
