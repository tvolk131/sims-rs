//! v3.3 Wave 8A-2: a spawn the lift still spells `..spawn_into_stack()` written as the
//! `Option<Object>` that `CreateObject::new(..)..spawn()` is (Wave 8A-1).
//!
//! The cursor handles (`cursor_handle`, and in strict mode its spawn guards alone) already
//! write a spawn whose object is read by name as `if let Some(obj) = S.spawn()` /
//! `let Some(obj) = S.spawn() else { .. };`. This pass writes the sites left where nothing
//! reads the new object by name:
//!
//! | Before | After |
//! | --- | --- |
//! | `S.spawn_into_stack()` in a test (`if`, `while`, `&&`, `\|\|`, `return`, a tail, a value) | `S.spawn().is_some()` |
//! | `!S.spawn_into_stack()` there | `S.spawn().is_none()` |
//! | the statement `S.spawn_into_stack();` | `let _ = S.spawn();` |
//!
//! Each form lowers to the bytes of the one it replaces. A site is written only where nothing
//! after it may read the object it leaves in the cursor ([`reads_cursor`]): no word spelling
//! the cursor (`stack_obj`, a `stack_slot` placement, any word spelling "stack"), no
//! primitive that acts on the cursor's object unnamed (`FindLocation`, `Rel::from_me()`, ..),
//! and no raw block follows it in its tree's body, nor anywhere in a loop around it (which may
//! come round to it again, its test too). A body declaring a guard (`on_drop`, `try_lock`),
//! whose glue runs at an exit after the site, is left alone. There `spawn_into_stack()` says
//! what the code relies on, the object in the cursor, and is kept. A statement must also be the
//! last thing its tree does before it returns a value that calls nothing (or ends): `let _ =`
//! drops the object, so nothing after it may act on the cursor's object without naming it. A
//! site in an inline helper (`fn` without a tree, which shares its caller's cursor) is left
//! alone. A called tree enters with the caller's cursor too; as for Wave 7G-2's
//! `.first().is_some()`, a call is not taken for a read.
//!
//! The sites are kept where the object builds the same bytes (both modes). The pass runs
//! before the final joins and lint fixes, which may take the shorter tests.

use super::let_branch_init::Source;
use super::*;
use sims_antics::v2::ast::{ObjectMember, V2Item, V2Stmt};
use sims_antics::v2::lexer::TokenKind as K;

/// The most builds [`Model::spawn_forms`] spends.
const SPAWN_FORM_BUILDS: usize = 8;

/// Each tree-like body of `ast` (a tree, a hook, a guard, an interaction's or a functional's
/// body): bodies whose frame has a stack object of its own. Inline helpers are left out.
fn tree_bodies(ast: &sims_antics::v2::ast::V2File) -> Vec<&[V2Stmt]> {
    fn guard(g: &Option<sims_antics::v2::ast::GuardDecl>) -> Option<&[V2Stmt]> {
        match g {
            Some(sims_antics::v2::ast::GuardDecl {
                kind: sims_antics::v2::ast::GuardBody::Block(body),
                ..
            }) => Some(body),
            _ => None,
        }
    }
    let mut out: Vec<&[V2Stmt]> = Vec::new();
    for item in &ast.items {
        let members = match item {
            V2Item::Object(obj) => &obj.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            match m {
                ObjectMember::Tree(t) => out.push(&t.body),
                ObjectMember::ImplObject(imp) => out.extend(imp.hooks.iter().map(|h| &h.body[..])),
                ObjectMember::Functional(f) => {
                    out.extend(guard(&f.guard));
                    out.push(&f.body);
                }
                ObjectMember::Interaction(i) => {
                    out.extend(guard(&i.guard));
                    out.push(&i.run_body);
                }
                _ => {}
            }
        }
    }
    out.retain(|b| !b.is_empty());
    out
}

/// The token ranges of each loop in `body` (its keyword or label to its body's `}`), nested
/// ones included: the whole loop, its test too, which runs again after its body. A loop whose
/// body's braces are not found reaches to `body_close`, the end of the tree's body.
fn loop_ranges(src: &Source, body: &[V2Stmt], body_close: usize, out: &mut Vec<(usize, usize)>) {
    for s in body {
        if let V2Stmt::While { body: inner, .. } | V2Stmt::ForEach { body: inner, .. } = s
            && let Some(at) = src.at(sims_antics::v2::specialize::stmt_span(s))
        {
            let close = inner
                .first()
                .and_then(|f| src.at(sims_antics::v2::specialize::stmt_span(f)))
                .and_then(|f| f.checked_sub(1))
                .filter(|&o| src.kind(o) == Some(&K::LBrace))
                .and_then(|o| src.pairs.get(&o).copied())
                .unwrap_or(body_close);
            out.push((at, close));
        }
        for b in sims_antics::v2::specialize::stmt_bodies(s) {
            loop_ranges(src, b, body_close, out);
        }
    }
}

/// The first `{` at bracket depth 0 from token `from`.
fn first_open(src: &Source, from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = from;
    loop {
        match src.kind(k)? {
            K::LParen | K::LBracket | K::HashBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 => return Some(k),
            K::Semicolon | K::Eof => return None,
            _ => {}
        }
        k += 1;
    }
}

/// The `(` matching the `)` at `close`, scanning back.
fn paren_open(src: &Source, close: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = close;
    loop {
        match src.kind(k)? {
            K::RParen => depth += 1,
            K::LParen => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
        k = k.checked_sub(1)?;
    }
}

/// The first token of the `CreateObject::new(..)` chain whose `.spawn_into_stack` is at
/// token `name` (`None` for another builder, a typed constructor or an unplain chain).
fn chain_start(src: &Source, name: usize) -> Option<usize> {
    let mut dot = name - 1;
    loop {
        let close = dot.checked_sub(1)?;
        if src.kind(close) != Some(&K::RParen) {
            return None;
        }
        let open = paren_open(src, close)?;
        let method = open.checked_sub(1)?;
        if !matches!(src.kind(method), Some(K::Ident(_))) {
            return None;
        }
        match src.kind(method.checked_sub(1)?)? {
            K::Dot => dot = method - 1,
            K::ColonColon => {
                let noun = method.checked_sub(2)?;
                return (src.is_ident(noun, "CreateObject") && src.is_ident(method, "new"))
                    .then_some(noun);
            }
            _ => return None,
        }
    }
}

/// The words of a primitive or builder that acts on the cursor's object without naming it
/// (`prim_schema`'s cursor targets and the placement that reads it), and of a guard whose
/// glue runs at an exit after the site, wherever it is declared.
const CURSOR_USES: &[&str] = &[
    "FindLocation",
    "from_me",
    "to_me",
    "PushInteraction",
    "Route",
    "GoToRelative",
    "look_towards",
    "notify_out_of_idle",
    "on_drop",
    "try_lock",
];

/// Whether the token range `from..to` may read the object the cursor holds: a word naming it
/// (`stack_obj`, a `stack_slot` / `StackAhead` placement, a `stack_object` tree, any word
/// spelling "stack"), a primitive that acts on it unnamed ([`CURSOR_USES`]), or a raw block.
fn reads_cursor(src: &Source, from: usize, to: usize) -> bool {
    (from..to).any(|k| match src.kind(k) {
        // A spawn moves the cursor; it reads nothing there.
        Some(K::Ident(w)) if w == "spawn_into_stack" => false,
        Some(K::Ident(w)) => {
            w.to_ascii_lowercase().contains("stack") || CURSOR_USES.contains(&w.as_str())
        }
        Some(K::RawBlock(_)) => true,
        _ => false,
    })
}

/// Whether nothing runs after the statement ending at the `;` token `semi` but a return of a
/// value that calls nothing, a `panic!()`, a literal tail or the end of the body closing at
/// `body_close`: the `else` arms after an enclosing `if` block are skipped.
fn ends_body(src: &Source, semi: usize, body_close: usize) -> bool {
    let mut q = semi + 1;
    loop {
        let Some(kind) = src.kind(q) else {
            return false;
        };
        match kind {
            K::RBrace if q == body_close => return true,
            K::RBrace => {
                q += 1;
                // The `else` arms of the `if` this block ends do not run after it.
                while src.is_ident(q, "else") {
                    let open = if src.is_ident(q + 1, "if") {
                        first_open(src, q + 1)
                    } else if src.kind(q + 1) == Some(&K::LBrace) {
                        Some(q + 1)
                    } else {
                        None
                    };
                    let Some(&close) = open.and_then(|o| src.pairs.get(&o)) else {
                        return false;
                    };
                    q = close + 1;
                }
            }
            // A `let .. else { .. };`'s end.
            K::Semicolon => q += 1,
            K::Ident(w) if w == "return" => {
                let mut e = q + 1;
                while let Some(k) = src.kind(e) {
                    match k {
                        K::Semicolon => break,
                        K::LParen | K::LBrace => return false,
                        K::Ident(n) if n.to_ascii_lowercase().contains("stack") => return false,
                        _ => e += 1,
                    }
                }
                return src.kind(e) == Some(&K::Semicolon);
            }
            K::Ident(w) if w == "panic" => return src.kind(q + 1) == Some(&K::Bang),
            K::Ident(w) if (w == "true" || w == "false") && src.kind(q + 1) == Some(&K::RBrace) => {
                q += 1;
            }
            _ => return false,
        }
    }
}

/// Each spawn of `text` written in its `Option` form ([`spawn_forms`](self)).
pub(super) fn spawn_form_rewrites(text: &str) -> Vec<Rewrite> {
    if !text.contains(".spawn_into_stack()") {
        return Vec::new();
    }
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let start = |k: usize| src.tokens[k].1.start;
    let end = |k: usize| src.tokens[k].1.end;
    let mut out = Vec::new();
    // A body two declarations share (one method under two `#[interaction]`s) is scanned once.
    let mut seen = std::collections::BTreeSet::new();
    for body in tree_bodies(&ast) {
        let Some(first) = src.at(sims_antics::v2::specialize::stmt_span(&body[0])) else {
            continue;
        };
        let Some(open) = first
            .checked_sub(1)
            .filter(|&o| src.kind(o) == Some(&K::LBrace))
        else {
            continue;
        };
        let Some(&close) = src.pairs.get(&open) else {
            continue;
        };
        // A guard's glue runs at an exit after the site, wherever the guard is declared.
        if !seen.insert(open)
            || (open..close).any(|k| src.is_ident(k, "on_drop") || src.is_ident(k, "try_lock"))
        {
            continue;
        }
        let mut loops = Vec::new();
        loop_ranges(&src, body, close, &mut loops);
        for k in open + 1..close {
            if !(src.is_ident(k, "spawn_into_stack")
                && src.kind(k - 1) == Some(&K::Dot)
                && src.kind(k + 1) == Some(&K::LParen)
                && src.kind(k + 2) == Some(&K::RParen))
            {
                continue;
            }
            let Some(a) = chain_start(&src, k) else {
                continue;
            };
            let negated = src.kind(a - 1) == Some(&K::Bang);
            let pre = if negated { a - 2 } else { a - 1 };
            let post = k + 3;
            let Some(post_kind) = src.kind(post) else {
                continue;
            };
            let after_stmt = matches!(src.kind(pre), Some(K::LBrace | K::Semicolon | K::RBrace));
            let statement = !negated && after_stmt && post_kind == &K::Semicolon;
            let test = (matches!(
                src.kind(pre),
                Some(K::AndAnd | K::OrOr | K::LParen | K::Comma | K::Assign)
            ) || ["if", "while", "return"]
                .iter()
                .any(|w| src.is_ident(pre, w)))
                && matches!(
                    post_kind,
                    K::LBrace | K::AndAnd | K::OrOr | K::RParen | K::Semicolon | K::Comma
                );
            // A tail: the whole value, or the last operand of a test that is.
            let tail = post_kind == &K::RBrace
                && (after_stmt || matches!(src.kind(pre), Some(K::AndAnd | K::OrOr)));
            if !(statement || test || tail) {
                continue;
            }
            // The object it leaves in the cursor is not read after it ([`reads_cursor`]), nor
            // in a loop around it.
            let in_loops: Vec<&(usize, usize)> = loops
                .iter()
                .filter(|(s, e)| (*s..=*e).contains(&k))
                .collect();
            if reads_cursor(&src, post, close)
                || in_loops.iter().any(|&&(s, e)| reads_cursor(&src, s, e))
            {
                continue;
            }
            if statement && (!in_loops.is_empty() || !ends_body(&src, post, close)) {
                continue;
            }
            let from = if negated { a - 1 } else { a };
            let chain = &text[start(a)..start(k)];
            if slice_has_comment(&text[start(from)..end(k + 2)]) {
                continue;
            }
            let written = if statement {
                format!("let _ = {chain}spawn()")
            } else if negated {
                format!("{chain}spawn().is_none()")
            } else {
                format!("{chain}spawn().is_some()")
            };
            out.push(Rewrite {
                range: start(from)..end(k + 2),
                text: written,
            });
        }
    }
    out.sort_by_key(|r| r.range.start);
    out
}

impl Model {
    /// The final `text` with each spawn [`spawn_form_rewrites`] finds in its `Option` form,
    /// where the object builds `recompiled`'s bytes: tried together, then in halves.
    pub(super) fn spawn_forms(&self, text: String, recompiled: &RecompiledFile) -> String {
        let found = spawn_form_rewrites(&text);
        if found.is_empty() {
            return text;
        }
        let ok = |batch: &[Rewrite]| {
            self.same_bytes(&apply_rewrites(&text, batch), &recompiled.iff_bytes)
        };
        let kept = keep_joint(&found, &ok, SPAWN_FORM_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_rewrites(&text, &kept)
        }
    }
}
