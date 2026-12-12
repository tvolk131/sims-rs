//! v3.3 Wave 7G-2: a search for the first object of a kind written as an `Option<Object>`.
//!
//! The lift finds "the first object of a kind on the lot" as the engine does: a cursor reset
//! (`let mut obj: Object = 0;`, or `stack_obj = 0;` where no handle names the cursor) and a
//! `SetToNext` step right after it. Wave 7G-1 gave the front end `SetToNext::X(..).first()`,
//! the same two nodes, and this pass writes it:
//!
//! | Before | After |
//! | --- | --- |
//! | `let mut obj: Object = 0; if S.step(&mut obj) [&& c] { .. obj .. }` | `if let Some(obj) = S.first() [&& c] { .. }` |
//! | `let mut obj: Object = 0; if !S.step(&mut obj) { return ..; } .. obj ..` | `let Some(obj) = S.first() else { return ..; };` |
//! | `.. if !S.step(&mut obj) { panic!(); } ..` (a tree) / `{ return None; }` (an `Option` helper) | `let obj = S.first()?;` or `S.first()?;` |
//! | a test whose object is not read: `if`, `return`, a tail, a `let` value | `S.first().is_some()` / `.is_none()` |
//! | `obj = 0; loop { if !S.step(&mut obj) { E } B* if T { break; } } .. obj ..` | `let Some(obj) = S.find(\|obj\| T) else { E };` (`{ B* T }` with statements) |
//!
//! `Some(mut obj)` (and `let mut obj = ..?`) where the handle is written or stepped in its
//! scope. The step names its destination (`.step(&mut obj)`, the flag `0x80`) at every handle
//! site, so the byte-identical spelling pins it with `#[stack_obj]` on the statement; a site
//! reset by `stack_obj = 0;` that steps with `.step()` needs no attribute.
//!
//! - **Behavioral** mode first tries each site without `#[stack_obj]` (the step's default
//!   destination is the cursor too) and with the pure initializations between the reset and
//!   the step moved above it, kept where the tree's proof holds.
//! - **Both modes** then write the sites left with `#[stack_obj]`, kept where the object
//!   builds the same bytes.
//!
//! The search for the first object passing a test (v3.4 Wave 10D-2, the form Wave 10D-1
//! opened) is pinned alone: a reset handle, its step leaving through a diverging `E` that
//! holds no raw code and no bare `break` or `continue` (it runs inside the search's loop), and
//! the loop's statements `B*` and test `T` reading the handle but never writing it, the
//! cursor, or leaving (`return`, `?`, `panic!()`, `break`, `continue`, raw code).
//!
//! A handle declared as the cursor itself (`let mut obj: Object = unsafe { stack_obj };`, no
//! node) whose every other mention a site rewrites loses its declaration with the site (v3.4
//! Wave 11B-1): the test it leaves (`S.first().is_none()`) names no handle, and the lint would
//! warn the declaration unused.
//!
//! A pinned site is kept only where `narrow_contexts` proposes no fewer `&` contexts (in a tree
//! taking the cursor as a `#[stack_obj]` parameter it reads the attribute's `stack_obj` as a
//! use of the object; v3.3 Wave 7H-2 made it skip the attribute elsewhere). An `unsafe { }` block a site leaves
//! naming no raw register is unwrapped with it. The pass
//! is kept only where the file reaches the cursor through no more `unsafe` blocks and no more
//! raw `stack_obj` words than before ([`super::arith_lets::raw_cursor_uses`]).

use super::let_branch_init::Source;
use super::*;
use sims_antics::v2::ast::{ObjectMember, V2AssignOp, V2Expr, V2Item, V2Stmt, V2Type};
use sims_antics::v2::lexer::TokenKind as K;

/// Builds one byte-checked round of [`Model::first_finds`] may spend.
const FIRST_BUILDS: usize = 24;
/// The rounds of each spelling (a site's handle may be read by the next site until it is written).
const FIRST_ROUNDS: usize = 3;

/// The cursor's register.
const CURSOR: &str = "stack_obj";

/// How a statement list's body exits on `?` (Wave 7G-1's `TryExit`): a tree's error exit, or
/// a helper's `None` (`Option` helpers) / a refusal (other helpers).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TryKind {
    Tree,
    OptionHelper,
    OtherHelper,
}

/// Each statement list of `file` and how a `?` in it exits.
fn for_each_list(file: &sims_antics::v2::ast::V2File, mut f: impl FnMut(&[V2Stmt], TryKind)) {
    fn walk(stmts: &[V2Stmt], kind: TryKind, f: &mut impl FnMut(&[V2Stmt], TryKind)) {
        f(stmts, kind);
        for s in stmts {
            for body in sims_antics::v2::specialize::stmt_bodies(s) {
                walk(body, kind, f);
            }
        }
    }
    let helper = |ret: &Option<V2Type>| match ret {
        Some(V2Type::Option(_)) => TryKind::OptionHelper,
        _ => TryKind::OtherHelper,
    };
    fn guard(g: &Option<sims_antics::v2::ast::GuardDecl>) -> Option<&[V2Stmt]> {
        match g {
            Some(sims_antics::v2::ast::GuardDecl {
                kind: sims_antics::v2::ast::GuardBody::Block(body),
                ..
            }) => Some(body),
            _ => None,
        }
    }
    for item in &file.items {
        match item {
            V2Item::Fn(func) => walk(&func.body, helper(&func.return_type), &mut f),
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Tree(t) => walk(&t.body, TryKind::Tree, &mut f),
                        ObjectMember::Fn(func) => {
                            walk(&func.body, helper(&func.return_type), &mut f);
                        }
                        ObjectMember::ImplObject(imp) => {
                            for b in &imp.hooks {
                                walk(&b.body, TryKind::Tree, &mut f);
                            }
                        }
                        ObjectMember::Functional(func) => {
                            if let Some(body) = guard(&func.guard) {
                                walk(body, TryKind::Tree, &mut f);
                            }
                            walk(&func.body, TryKind::Tree, &mut f);
                        }
                        ObjectMember::Interaction(i) => {
                            if let Some(body) = guard(&i.guard) {
                                walk(body, TryKind::Tree, &mut f);
                            }
                            walk(&i.run_body, TryKind::Tree, &mut f);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// How a site's search starts: the handle's `let`, or the cursor reset by register.
enum Reset {
    /// `let [mut] NAME: Object = 0;`, or `NAME = 0;` resetting a handle declared before.
    Handle(String),
    /// `stack_obj = 0;`, alone or as the only statement of an `unsafe { }` block.
    Cursor,
}

/// The reset statement `s` is, if any.
fn reset_of(s: &V2Stmt) -> Option<Reset> {
    let is_reset = |s: &V2Stmt| {
        matches!(s, V2Stmt::Assign {
            target: V2Expr::Ident(_, t),
            op: V2AssignOp::Set,
            value: V2Expr::Int(_, 0),
            pad4: None,
            ..
        } if t == CURSOR)
    };
    match s {
        V2Stmt::Let {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            init: V2Expr::Int(_, 0),
            slot: None,
            temp: None,
            ..
        } if name != CURSOR => Some(Reset::Handle(name.clone())),
        // `obj = 0;`: a handle declared before, reset again.
        V2Stmt::Assign {
            target: V2Expr::Ident(_, name),
            op: V2AssignOp::Set,
            value: V2Expr::Int(_, 0),
            pad4: None,
            ..
        } if name != CURSOR => Some(Reset::Handle(name.clone())),
        V2Stmt::Block {
            body,
            is_unsafe: true,
            ..
        } if matches!(body.as_slice(), [one] if is_reset(one)) => Some(Reset::Cursor),
        _ if is_reset(s) => Some(Reset::Cursor),
        _ => None,
    }
}

/// The handle a reset names.
fn handle_name(s: &V2Stmt) -> Option<&str> {
    match s {
        V2Stmt::Let { name, .. } => Some(name),
        V2Stmt::Assign {
            target: V2Expr::Ident(_, name),
            ..
        } => Some(name),
        _ => None,
    }
}

/// A statement that reads and writes nothing but its own binding: `let [mut] x[: T] =
/// <constant>;`, `let x: T;` or `x = <constant>;` (never the cursor). Behavioral mode moves
/// these above a site's reset.
fn is_pure_init(s: &V2Stmt) -> bool {
    let constant = |e: &V2Expr| match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: sims_antics::v2::ast::V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        _ => false,
    };
    match s {
        V2Stmt::Let {
            tuple: None,
            temp: None,
            init,
            name,
            ..
        } => name != CURSOR && constant(init),
        V2Stmt::LetUninit { param: None, .. } => true,
        V2Stmt::Assign {
            target: V2Expr::Ident(_, n),
            op: V2AssignOp::Set,
            value,
            pad4: None,
            ..
        } => n != CURSOR && constant(value),
        _ => false,
    }
}

/// Whether `name` may name a cursor handle somewhere in `text`: declared `name: Object` (a
/// `let`, a parameter, a pattern), bound by `Some(name)` / `Some(mut name)` or by a walk.
fn may_be_handle(text: &str, name: &str) -> bool {
    [
        format!("{name}: Object"),
        format!("Some({name})"),
        format!("Some(mut {name})"),
        format!("for {name} in"),
    ]
    .iter()
    .any(|p| text.contains(p.as_str()))
}

/// The span a statement's first token starts at, for the kinds a site reads.
fn span_of(s: &V2Stmt) -> Option<sims_antics::Span> {
    match s {
        V2Stmt::Let { span, .. }
        | V2Stmt::LetUninit { span, .. }
        | V2Stmt::Assign { span, .. }
        | V2Stmt::Block { span, .. }
        | V2Stmt::If { span, .. }
        | V2Stmt::Return { span, .. }
        | V2Stmt::Expr { span, .. } => Some(*span),
        _ => None,
    }
}

/// The first token of `s` when it declares `name` again (`let [mut] name[: T] [= v];`) with a
/// value that does not read the old binding: the old one is dead from there.
fn redeclares(src: &Source, s: &V2Stmt, name: &str) -> Option<usize> {
    let (V2Stmt::Let { name: n, .. } | V2Stmt::LetUninit { name: n, .. }) = s else {
        return None;
    };
    if n != name {
        return None;
    }
    let mut at = src.at(span_of(s)?)?;
    // Past its attributes (`#[slot(N)]`).
    while src.kind(at) == Some(&K::HashBracket) {
        at = (at..src.tokens.len()).find(|&t| src.kind(t) == Some(&K::RBracket))? + 1;
    }
    let end = src.stmt_end(at)?;
    let eq = (at..end).find(|&k| src.kind(k) == Some(&K::Assign));
    match eq {
        Some(eq) if names_in(src, eq + 1, end, name) => None,
        _ => Some(at),
    }
}

/// Whether a block whose statements are `body` always leaves: its last statement is a
/// `return`, an error exit, a `break` or a `continue`.
fn diverges(body: &[V2Stmt]) -> bool {
    matches!(
        body.last(),
        Some(
            V2Stmt::Return { .. }
                | V2Stmt::ReturnError { .. }
                | V2Stmt::Break { .. }
                | V2Stmt::Continue { .. }
        )
    )
}

/// The `{` opening the block after the head starting at token `from` (an `if`'s test): the
/// first at bracket depth 0 that does not open an `unsafe { }` expression of the head.
fn block_open(src: &Source, from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = from;
    while let Some(kind) = src.kind(k) {
        match kind {
            K::LParen | K::LBracket | K::HashBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 && !(k > from && src.is_ident(k - 1, "unsafe")) => {
                return Some(k);
            }
            K::LBrace => k = *src.pairs.get(&k)?,
            K::RBrace | K::Semicolon | K::Eof => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

/// The `}` closing the block the token at `from` is in.
fn block_close(src: &Source, from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = from;
    while let Some(kind) = src.kind(k) {
        match kind {
            K::LParen | K::LBracket | K::HashBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace => k = *src.pairs.get(&k)?,
            K::RBrace if depth == 0 => return Some(k),
            K::Eof => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

/// The `)` matching the `(` at `open`.
fn paren_close(src: &Source, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = open;
    while let Some(kind) = src.kind(k) {
        match kind {
            K::LParen => depth += 1,
            K::RParen => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            K::Eof => return None,
            _ => {}
        }
        k += 1;
    }
    None
}

/// The tokens of `if` statement starting at `at`: its then-block's `{` and `}`, and the last
/// token of the statement (the `}` of its last `else` block, or the then-block's).
fn if_blocks(src: &Source, at: usize) -> Option<(usize, usize, usize)> {
    let open = block_open(src, at + 1)?;
    let close = *src.pairs.get(&open)?;
    let mut end = close;
    while src.is_ident(end + 1, "else") {
        if src.kind(end + 2) == Some(&K::LBrace) {
            end = *src.pairs.get(&(end + 2))?;
        } else if src.is_ident(end + 2, "if") {
            let o = block_open(src, end + 3)?;
            end = *src.pairs.get(&o)?;
        } else {
            return None;
        }
    }
    Some((open, close, end))
}

/// Whether a token of `src` in `from..to` names `name` (a word not after `.` or `::` and not
/// before `::`), or is a raw block whose `.air` names it.
fn names_in(src: &Source, from: usize, to: usize, name: &str) -> bool {
    (from..to).any(|k| {
        if let Some(K::RawBlock(code)) = src.kind(k) {
            return sims_antics::v2::analysis::ast_walk::raw_names(code, name);
        }
        src.is_ident(k, name)
            && (k == 0 || !matches!(src.kind(k - 1), Some(K::Dot | K::ColonColon)))
            && src.kind(k + 1) != Some(&K::ColonColon)
    })
}

/// Whether a token of `src` in `from..to` writes `name`: assigns it (`name = ..`,
/// `name op= ..`) or passes it by `&mut` (a step).
fn writes_in(src: &Source, from: usize, to: usize, name: &str) -> bool {
    let assigns = |k: usize| {
        matches!(
            src.kind(k),
            Some(
                K::Assign
                    | K::PlusEq
                    | K::MinusEq
                    | K::StarEq
                    | K::SlashEq
                    | K::PercentEq
                    | K::AmpEq
                    | K::PipeEq
                    | K::CaretEq
            )
        )
    };
    let by_mut =
        |k: usize| k >= 2 && src.is_ident(k - 1, "mut") && src.kind(k - 2) == Some(&K::Amp);
    (from..to).any(|k| {
        if !src.is_ident(k, name)
            || k > 0 && matches!(src.kind(k - 1), Some(K::Dot | K::ColonColon))
        {
            return false;
        }
        // `(name) = ..`, `&mut (name)`: a place in parentheses (not a call's or a pattern's,
        // `Some(name) = ..`).
        let parens =
            k >= 1 && src.kind(k - 1) == Some(&K::LParen) && src.kind(k + 1) == Some(&K::RParen);
        let call = k >= 2 && matches!(src.kind(k - 2), Some(K::Ident(_)));
        assigns(k + 1) || by_mut(k) || parens && (!call && assigns(k + 2) || by_mut(k - 1))
    })
}

/// A `SetToNext` step at token `at`: `SetToNext::X(..)[.m(..)]*.step(ARGS)`. Returns the
/// token of the `.` before `step`, its `)` and the name its `&mut` argument passes (`None`
/// for `.step()`).
fn step_at(src: &Source, at: usize) -> Option<(usize, usize, Option<String>)> {
    if !src.is_ident(at, "SetToNext") || src.kind(at + 1) != Some(&K::ColonColon) {
        return None;
    }
    let mut k = at + 2;
    loop {
        // `ident ( .. )`
        let Some(K::Ident(method)) = src.kind(k) else {
            return None;
        };
        if src.kind(k + 1) != Some(&K::LParen) {
            return None;
        }
        let close = paren_close(src, k + 1)?;
        if method == "step" && src.kind(k - 1) == Some(&K::Dot) {
            let arg = match close - (k + 1) {
                1 => None,
                4 if src.kind(k + 2) == Some(&K::Amp) && src.is_ident(k + 3, "mut") => {
                    let Some(K::Ident(n)) = src.kind(k + 4) else {
                        return None;
                    };
                    Some(n.clone())
                }
                _ => return None,
            };
            return Some((k - 1, close, arg));
        }
        if src.kind(close + 1) != Some(&K::Dot) {
            return None;
        }
        k = close + 2;
    }
}

/// How a rewritten site spells the step's destination.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Spelling {
    /// `#[stack_obj]` on the statement wherever the step names its destination: the bytes
    /// the step built (both modes).
    Pinned,
    /// No attribute, the pure initializations between the reset and the step moved above the
    /// reset: other bytes, the same behaviour (behavioral mode, each tree proven).
    Plain,
}

/// One site's rewrite: its edits, in order of position.
#[derive(Clone, Debug)]
pub(super) struct FirstFind {
    pub(super) edits: Vec<Rewrite>,
}

impl FirstFind {
    fn as_fix(&self) -> sims_antics_lint::LintFix {
        sims_antics_lint::LintFix {
            edits: self
                .edits
                .iter()
                .map(|r| sims_antics_lint::TextEdit {
                    start: r.range.start,
                    end: r.range.end,
                    replacement: r.text.clone(),
                })
                .collect(),
            imports: Vec::new(),
            applicability: sims_antics_lint::Applicability::MachineApplicable,
        }
    }
}

/// The indentation of the line holding byte `at`, and the text before `at` on it.
fn line_prefix(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    &text[start..at]
}

/// The site whose reset is `stmts[i]`, spelled as `spelling` asks.
fn site_at(
    src: &Source,
    stmts: &[V2Stmt],
    i: usize,
    kind: TryKind,
    spelling: Spelling,
) -> Option<FirstFind> {
    let reset = reset_of(&stmts[i])?;
    let r0 = src.at(span_of(&stmts[i])?)?;
    // The reset starts a statement of its own line (no attribute before it).
    if r0 > 0 && !matches!(src.kind(r0 - 1), Some(K::Semicolon | K::LBrace | K::RBrace)) {
        return None;
    }
    let r_end = match (&reset, src.kind(r0)) {
        (Reset::Handle(_), _) => src.stmt_end(r0)?,
        (Reset::Cursor, Some(K::Ident(w))) if w == "unsafe" => {
            let open = r0 + 1;
            (src.kind(open) == Some(&K::LBrace) && open + 5 == *src.pairs.get(&open)?)
                .then_some(open + 5)?
        }
        (Reset::Cursor, _) => src.stmt_end(r0)?,
    };
    // The pure initializations between it and the target (behavioral spelling only).
    let mut prev = r_end;
    let mut j = i + 1;
    let mut inits: Option<(usize, usize)> = None;
    // The uninitialized `let`s among them: one the target assigns stays (`let_branch_inits`
    // folds `let x: T; if c { x = a; } else { x = b; }` into `let x = if ..;` after this pass).
    let mut uninit: Vec<&str> = Vec::new();
    if spelling == Spelling::Plain {
        while let Some(s) = stmts.get(j).filter(|s| is_pure_init(s)) {
            let k = src.at(span_of(s)?)?;
            // Its attributes (`#[slot(N)]`) go with it.
            let mut a = prev + 1;
            while src.kind(a) == Some(&K::HashBracket) {
                a = (a..src.tokens.len()).find(|&t| src.kind(t) == Some(&K::RBracket))? + 1;
            }
            // (A statement's span starts at its attribute or at its word.)
            if a != k && prev + 1 != k {
                return None;
            }
            let end = src.stmt_end(a)?;
            if src.kind(end) != Some(&K::Semicolon) {
                return None;
            }
            // A handle names the cursor: writing one moves it.
            let declares_handle = matches!(
                s,
                V2Stmt::Let {
                    ty: Some(V2Type::Object),
                    ..
                } | V2Stmt::LetUninit {
                    ty: V2Type::Object,
                    ..
                }
            );
            if declares_handle
                || matches!(s, V2Stmt::Assign { target: V2Expr::Ident(_, n), .. }
                    if Some(n.as_str()) == handle_name(&stmts[i]) || may_be_handle(src.text, n))
            {
                return None;
            }
            if let V2Stmt::LetUninit { name, .. } = s {
                uninit.push(name);
            }
            inits = Some((inits.map_or(prev + 1, |(a, _)| a), end));
            prev = end;
            j += 1;
        }
    }
    // The target starts right after (no attribute of its own); an expression's span is its
    // operator's, so the token decides.
    let target = stmts.get(j)?;
    let t0 = prev + 1;
    if src.gap_has_comment(r0, t0) {
        return None;
    }
    // A search loop: `S.find(|obj| T)` (pinned, nothing between the reset and the loop).
    if let V2Stmt::While {
        body, label: None, ..
    } = target
    {
        return (spelling == Spelling::Pinned && inits.is_none() && src.is_ident(t0, "loop"))
            .then(|| find_site(src, &stmts[j + 1..], &reset, r0, t0, body))
            .flatten();
    }
    if let Some((a, b)) = inits
        && (src.gap_has_comment(r0, a)
            || slice_has_comment(&src.text[src.tokens[a].1.start..src.tokens[b].1.end]))
    {
        return None;
    }
    let name = match &reset {
        Reset::Handle(n) => n.clone(),
        Reset::Cursor => CURSOR.to_owned(),
    };
    // A tail expression parses as a `return` without the word.
    let tail = matches!(target, V2Stmt::Expr { .. })
        || matches!(target, V2Stmt::Return { value: Some(_), .. } if !src.is_ident(t0, "return"));
    // The statement's prefix before its first operand.
    let op0 = match target {
        _ if tail => t0,
        V2Stmt::If { .. } if src.is_ident(t0, "if") => t0 + 1,
        V2Stmt::Return { value: Some(_), .. } => t0 + 1,
        V2Stmt::Let {
            tuple: None,
            slot: None,
            temp: None,
            ty: None,
            ..
        } if src.is_ident(t0, "let") => {
            let n = if src.is_ident(t0 + 1, "mut") {
                t0 + 2
            } else {
                t0 + 1
            };
            (src.kind(n + 1) == Some(&K::Assign)).then_some(n + 2)?
        }
        _ => return None,
    };
    let negated = src.kind(op0) == Some(&K::Bang);
    let s0 = if negated { op0 + 1 } else { op0 };
    let (dot, close, arg) = step_at(src, s0)?;
    // The step's destination is the handle (or, reset by register, the cursor).
    let pinned = match (&reset, arg.as_deref()) {
        (Reset::Handle(n), Some(a)) if a == n => true,
        (Reset::Cursor, Some(CURSOR)) => true,
        (Reset::Cursor, None) => false,
        _ => return None,
    };
    let chain = &src.text[src.tokens[s0].1.start..src.tokens[dot].1.start];
    let next = src.kind(close + 1)?;
    // The step is a whole operand: an `if`'s block, `&&`, `||` or the statement's end follow.
    if !matches!(
        next,
        K::AndAnd | K::OrOr | K::LBrace | K::Semicolon | K::RBrace
    ) {
        return None;
    }
    // The statement's end, and the then-block of an `if`.
    let (end, blocks) = match target {
        V2Stmt::If { .. } => {
            let (open, then_close, end) = if_blocks(src, t0)?;
            (end, Some((open, then_close)))
        }
        _ if tail => {
            // A tail alone (a dropped result is not a test).
            let end = src.stmt_end(t0)?;
            (
                (src.kind(end) == Some(&K::RBrace)).then_some(end - 1)?,
                None,
            )
        }
        _ => {
            let end = src.stmt_end(t0)?;
            ((src.kind(end) == Some(&K::Semicolon)).then_some(end)?, None)
        }
    };
    if uninit.iter().any(|n| writes_in(src, t0, end + 1, n)) {
        return None;
    }
    // The rest of the block, up to a `let` that declares the handle again (a new binding).
    let rest_of_block = match stmts[j + 1..]
        .iter()
        .find_map(|s| redeclares(src, s, &name))
    {
        Some(at) => at,
        None => block_close(src, end + 1)?,
    };
    let after = names_in(src, end + 1, rest_of_block, &name);
    let handle = matches!(reset, Reset::Handle(_));
    let attr = if pinned && spelling == Spelling::Pinned {
        "#[stack_obj]\n"
    } else {
        ""
    };
    let indent = line_prefix(src.text, src.tokens[r0].1.start);
    if !indent.chars().all(|c| c == ' ') {
        return None;
    }
    let mut lead = String::new();
    if let Some((a, b)) = inits {
        lead.push_str(&src.text[src.tokens[a].1.start..src.tokens[b].1.end]);
        lead.push('\n');
        lead.push_str(indent);
    }
    if !attr.is_empty() {
        lead.push_str(attr);
        lead.push_str(indent);
    }
    let start = src.tokens[r0].1.start;
    // The text of the target from its first token to its first operand.
    let prefix = &src.text[src.tokens[t0].1.start..src.tokens[op0].1.start];
    let head_edit = |operand: String, through: usize| Rewrite {
        range: start..src.tokens[through].1.end,
        text: format!("{lead}{prefix}{operand}"),
    };
    let test = || {
        let operand = format!(
            "{chain}.first().{}()",
            if negated { "is_none" } else { "is_some" }
        );
        Some(FirstFind {
            edits: vec![head_edit(operand, close)],
        })
    };
    let Some((open, then_close)) = blocks else {
        // `return`, a tail, a `let` value: a test whose object nothing reads.
        if !handle || !(after || names_in(src, close + 1, end + 1, &name)) {
            return test();
        }
        return None;
    };
    let V2Stmt::If {
        then_body,
        else_body,
        ..
    } = target
    else {
        return None;
    };
    let in_cond = names_in(src, close + 1, open, &name);
    let in_then = names_in(src, open, then_close, &name);
    let in_else = names_in(src, then_close + 1, end + 1, &name);
    if !handle || !(after || in_cond || in_then || in_else) {
        return test();
    }
    if !negated {
        // `if let Some(obj) = S.first() [&& c] { .. }`: the object is read in the test after
        // it or in the block, and nowhere else. A `let` chain takes `&&` alone.
        let or = (close + 1..open).any(|k| src.kind(k) == Some(&K::OrOr));
        if after || in_else || or || !matches!(next, K::AndAnd | K::LBrace) {
            return None;
        }
        let m = if writes_in(src, close + 1, then_close, &name) {
            "mut "
        } else {
            ""
        };
        return Some(FirstFind {
            edits: vec![head_edit(
                format!("let Some({m}{name}) = {chain}.first()"),
                close,
            )],
        });
    }
    // `if !S.step(&mut obj) { leave } .. obj ..`: the object is read after the statement.
    if in_cond || in_then || in_else || !matches!(next, K::LBrace)
        // An `else`, even an empty one, has no place in a `let .. else`.
        || !else_body.is_empty()
        || end != then_close
    {
        return None;
    }
    if !diverges(then_body) {
        return None;
    }
    let m = if writes_in(src, end + 1, rest_of_block, &name) {
        "mut "
    } else {
        ""
    };
    // `?`: the leave is what `?` does on an `Option` in this body.
    let tries = match (kind, then_body.as_slice()) {
        (TryKind::Tree, [V2Stmt::ReturnError { .. }]) => true,
        (
            TryKind::OptionHelper,
            [
                V2Stmt::Return {
                    value: Some(V2Expr::Ident(_, n)),
                    ..
                },
            ],
        ) => n == "None",
        _ => false,
    };
    if tries && !src.gap_has_comment(open, then_close) {
        return Some(FirstFind {
            edits: vec![Rewrite {
                range: start..src.tokens[then_close].1.end,
                text: format!("{lead}let {m}{name} = {chain}.first()?;"),
            }],
        });
    }
    let let_else = Rewrite {
        range: start..src.tokens[close].1.end,
        text: format!("{lead}let Some({m}{name}) = {chain}.first() else"),
    };
    let semi = src.tokens[then_close].1.end;
    Some(FirstFind {
        edits: vec![
            let_else,
            Rewrite {
                range: semi..semi,
                text: ";".to_owned(),
            },
        ],
    })
}

/// Whether a token of `src` in `from..to` leaves the code it is in or reaches past it: a
/// `return`, `?`, `panic!()`, `break`, `continue` or raw code.
fn leaves_in(src: &Source, from: usize, to: usize) -> bool {
    (from..to).any(|k| match src.kind(k) {
        Some(K::RawBlock(_) | K::Question) => true,
        Some(K::Ident(w)) => ["return", "panic", "break", "continue"].contains(&w.as_str()),
        _ => false,
    })
}

/// The search site whose reset (of the handle `reset` names) starts at token `r0` and whose
/// `loop` (with statements `body`) starts at token `t0`, `after` the statements following
/// it: `name = 0; loop { if !S.step(&mut name) { E } B* if T { break; } }` written
/// `#[stack_obj] let Some(name) = S.find(|name| T) else { E };`, or with
/// `|name| { B* T }` where `B*` is not empty. `Some(mut name)` where the rest of the block
/// writes the handle.
fn find_site(
    src: &Source,
    after: &[V2Stmt],
    reset: &Reset,
    r0: usize,
    t0: usize,
    body: &[V2Stmt],
) -> Option<FirstFind> {
    let Reset::Handle(name) = reset else {
        return None;
    };
    let [
        V2Stmt::If {
            then_body,
            else_body,
            ..
        },
        middle @ ..,
        last @ V2Stmt::If {
            then_body: test_body,
            else_body: test_else,
            ..
        },
    ] = body
    else {
        return None;
    };
    if !else_body.is_empty()
        || !diverges(then_body)
        || !test_else.is_empty()
        || !matches!(test_body.as_slice(), [V2Stmt::Break { label: None, .. }])
        || middle.iter().any(|s| span_of(s).is_none())
    {
        return None;
    }
    let open = t0 + 1;
    if src.kind(open) != Some(&K::LBrace) {
        return None;
    }
    let close = *src.pairs.get(&open)?;
    // `if !S.step(&mut name) { E }`
    if !src.is_ident(open + 1, "if") || src.kind(open + 2) != Some(&K::Bang) {
        return None;
    }
    let (dot, step_close, arg) = step_at(src, open + 3)?;
    if arg.as_deref() != Some(name.as_str()) {
        return None;
    }
    let e_open = step_close + 1;
    if src.kind(e_open) != Some(&K::LBrace) {
        return None;
    }
    let e_close = *src.pairs.get(&e_open)?;
    // `if T { break; }`, the loop's last statement.
    let t_if = src.at(span_of(last)?)?;
    if !src.is_ident(t_if, "if") || src.is_ident(t_if + 1, "let") {
        return None;
    }
    let t_open = block_open(src, t_if + 1)?;
    let t_close = *src.pairs.get(&t_open)?;
    if t_close + 1 != close
        || !src.is_ident(t_open + 1, "break")
        || src.kind(t_open + 2) != Some(&K::Semicolon)
        || t_open + 3 != t_close
    {
        return None;
    }
    // `E` runs inside the search's loop, holds no raw code and reads no handle; the
    // statements and the test neither leave, nor write the handle or the cursor.
    if names_in(src, e_open, e_close, name)
        || (e_open..e_close).any(|k| matches!(src.kind(k), Some(K::RawBlock(_))))
        || (e_open..e_close).any(|k| {
            (src.is_ident(k, "break") || src.is_ident(k, "continue"))
                && !matches!(src.kind(k + 1), Some(K::Label(_)))
        })
        || leaves_in(src, e_close + 1, t_open)
        || writes_in(src, e_close + 1, t_open, name)
        || names_in(src, e_close + 1, t_open, CURSOR)
        || src.gap_has_comment(r0, close)
    {
        return None;
    }
    let text = src.text;
    let tok = |k: usize| src.tokens[k].1.clone();
    let chain = &text[tok(open + 3).start..tok(dot).start];
    let test = text[tok(t_if + 1).start..tok(t_open).start].trim();
    let closure = if middle.is_empty() {
        test.to_owned()
    } else {
        format!(
            "{{\n{}\n{test}\n}}",
            text[tok(e_close + 1).start..tok(t_if).start].trim()
        )
    };
    let leave = &text[tok(e_open).start..tok(e_close).end];
    // The rest of the block, up to a `let` that declares the handle again.
    let rest_of_block = match after.iter().find_map(|s| redeclares(src, s, name)) {
        Some(at) => at,
        None => block_close(src, close + 1)?,
    };
    let m = if writes_in(src, close + 1, rest_of_block, name) {
        "mut "
    } else {
        ""
    };
    let indent = line_prefix(text, tok(r0).start);
    if !indent.chars().all(|c| c == ' ') {
        return None;
    }
    Some(FirstFind {
        edits: vec![Rewrite {
            range: tok(r0).start..tok(close).end,
            text: format!(
                "#[stack_obj]\n{indent}let Some({m}{name}) = {chain}.find(|{name}| {closure}) else {leave};"
            ),
        }],
    })
}

/// Each site of `text` ([`site_at`]) spelled as `spelling` asks.
pub(super) fn first_find_sites(text: &str, spelling: Spelling) -> Vec<FirstFind> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_list(&ast, |stmts, kind| {
        for i in 0..stmts.len() {
            if let Some(site) = site_at(&src, stmts, i, kind, spelling) {
                out.push(site);
            }
        }
    });
    // A comment in any text an edit replaces would be lost.
    out.retain(|s| {
        s.edits
            .iter()
            .all(|e| !slice_has_comment(&text[e.range.clone()]))
    });
    out.sort_by_key(|s| s.edits[0].range.start);
    // Sites never overlap ([`site_at`] edits a reset, its target's head and a `;` after a
    // block), but a nested one inside another's edited head would.
    let mut last_end = 0;
    out.retain(|s| {
        let ok = s.edits[0].range.start >= last_end;
        if ok {
            last_end = s.edits[0].range.end;
        }
        ok
    });
    // A handle declared as the cursor itself that a site leaves unnamed: its declaration goes
    // with the site (v3.4 Wave 11B-1), or the lint warns it unused. The site's edit holds every
    // mention and writes none, and no site's edit reaches the declaration's line.
    for (name, decl, mentions) in cursor_handle_decls(&ast, &src) {
        let overlaps =
            |r: &std::ops::Range<usize>| r.start < decl.range.end && decl.range.start < r.end;
        if out
            .iter()
            .flat_map(|s| &s.edits)
            .any(|e| overlaps(&e.range))
        {
            continue;
        }
        if let Some(site) = out.iter_mut().find(|s| {
            s.edits.len() == 1
                && !mentions.is_empty()
                && mentions.iter().all(|at| s.edits[0].range.contains(at))
                && !super::plan::names_word(&s.edits[0].text, &name)
        }) {
            site.edits.push(decl);
        }
    }
    out
}

/// Each `let [mut] NAME: Object = unsafe { stack_obj };` of `file` (a handle naming the cursor
/// itself, which builds no node) alone on one line with no comment: `NAME`, the edit dropping
/// that line, and the byte offsets where `NAME` is named in the declaration's scope (the rest
/// of its block, up to a `let` declaring it again). A declaration whose scope names it in raw
/// code is left out.
fn cursor_handle_decls(
    file: &sims_antics::v2::ast::V2File,
    src: &Source,
) -> Vec<(String, Rewrite, Vec<usize>)> {
    let mut out = Vec::new();
    for_each_list(file, |stmts, _| {
        for (i, s) in stmts.iter().enumerate() {
            let V2Stmt::Let {
                name,
                tuple: None,
                ty: Some(V2Type::Object),
                slot: None,
                temp: None,
                ..
            } = s
            else {
                continue;
            };
            if let Some((decl, mentions)) = cursor_handle_decl(src, s, name, &stmts[i + 1..]) {
                out.push((name.clone(), decl, mentions));
            }
        }
    });
    out
}

/// [`cursor_handle_decls`] for the declaration `s` of `name`, `after` the statements after it.
fn cursor_handle_decl(
    src: &Source,
    s: &V2Stmt,
    name: &str,
    after: &[V2Stmt],
) -> Option<(Rewrite, Vec<usize>)> {
    let at = src.at(span_of(s)?)?;
    let n = if src.is_ident(at + 1, "mut") {
        at + 2
    } else {
        at + 1
    };
    let shape = src.is_ident(at, "let")
        && src.is_ident(n, name)
        && src.kind(n + 1) == Some(&K::Colon)
        && src.is_ident(n + 2, "Object")
        && src.kind(n + 3) == Some(&K::Assign)
        && src.is_ident(n + 4, "unsafe")
        && src.kind(n + 5) == Some(&K::LBrace)
        && src.is_ident(n + 6, CURSOR)
        && src.kind(n + 7) == Some(&K::RBrace)
        && src.kind(n + 8) == Some(&K::Semicolon);
    if !shape {
        return None;
    }
    let semi = n + 8;
    // Alone on one line: no attribute or statement before it, nothing after, and no comment.
    let start = src.tokens[at].1.start;
    let line_start = src.text[..start].rfind('\n').map_or(0, |p| p + 1);
    let end = src.tokens[semi].1.end;
    let line_end = src.text[end..].find('\n').map(|p| end + p + 1)?;
    if !src.text[line_start..start].chars().all(|c| c == ' ')
        || !src.text[end..line_end].trim().is_empty()
        || src.text[start..end].contains('\n')
        || slice_has_comment(&src.text[line_start..line_end])
    {
        return None;
    }
    let scope_end = match after.iter().find_map(|s| redeclares(src, s, name)) {
        Some(at) => at,
        None => block_close(src, semi + 1)?,
    };
    let mut mentions = Vec::new();
    for k in semi + 1..scope_end {
        if let Some(K::RawBlock(code)) = src.kind(k)
            && sims_antics::v2::analysis::ast_walk::raw_names(code, name)
        {
            return None;
        }
        if names_in(src, k, k + 1, name) {
            mentions.push(src.tokens[k].1.start);
        }
    }
    Some((
        Rewrite {
            range: line_start..line_end,
            text: String::new(),
        },
        mentions,
    ))
}

/// `text` with each `unsafe { }` block that holds one of the sites written at byte offsets
/// `at` and names no raw register any more unwrapped (the `unused_unsafe` fix): the register a
/// step named was its reason.
pub(super) fn unwrap_emptied_unsafe(text: String, at: &[usize]) -> String {
    let Ok(diags) = lint_memo::lint_full(&text) else {
        return text;
    };
    let mut edits = Vec::new();
    for fix in diags
        .into_iter()
        .filter(|d| d.rule == sims_antics_lint::UNUSED_UNSAFE)
        .filter_map(|d| d.fix)
    {
        let (Some(a), Some(b)) = (fix.edits.first(), fix.edits.last()) else {
            continue;
        };
        if at.iter().any(|&p| (a.start..b.end).contains(&p))
            && text
                .get(a.start..b.end)
                .is_some_and(|t| t.contains(".first()") || t.contains(".find(|"))
        {
            edits.extend(fix.edits.into_iter().map(|e| Rewrite {
                range: e.start..e.end,
                text: e.replacement,
            }));
        }
    }
    edits.sort_by_key(|e| (e.range.start, e.range.end));
    if edits.is_empty() || edits.windows(2).any(|w| w[0].range.end > w[1].range.start) {
        return text;
    }
    apply_rewrites(&text, &edits)
}

/// Where each of `sites` starts once all their edits are applied to the text they were found in.
fn landed(sites: &[FirstFind]) -> Vec<usize> {
    let edits: Vec<&Rewrite> = sites.iter().flat_map(|s| &s.edits).collect();
    sites
        .iter()
        .map(|s| {
            let p = s.edits[0].range.start;
            edits
                .iter()
                .filter(|e| e.range.end <= p && e.range.start < p)
                .fold(p, |q, e| q + e.text.len() - e.range.len())
        })
        .collect()
}

/// Behavioral mode's candidates: each site [`first_find_sites`] proposes without the attribute,
/// with the `unsafe { }` block it leaves naming no raw register unwrapped in the same fix (as
/// one edit over the changed text), so the tree's lint gate sees no new `unused_unsafe`.
pub(super) fn plain_fixes(text: &str) -> Vec<sims_antics_lint::LintFix> {
    first_find_sites(text, Spelling::Plain)
        .into_iter()
        .map(|site| {
            let written = apply_rewrites(text, &site.edits);
            // Where the site starts once written: a declaration it drops may come before it.
            let unwrapped =
                unwrap_emptied_unsafe(written.clone(), &landed(std::slice::from_ref(&site)));
            if unwrapped == written {
                return site.as_fix();
            }
            // The one edit from `text` to `unwrapped`: what lies between their common ends.
            let (a, b) = (text.as_bytes(), unwrapped.as_bytes());
            let mut pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            while !text.is_char_boundary(pre) || !unwrapped.is_char_boundary(pre) {
                pre -= 1;
            }
            let room = a.len().min(b.len()) - pre;
            let mut suf = (a.iter().rev().zip(b.iter().rev()))
                .take(room)
                .take_while(|(x, y)| x == y)
                .count();
            while !text.is_char_boundary(a.len() - suf)
                || !unwrapped.is_char_boundary(b.len() - suf)
            {
                suf -= 1;
            }
            FirstFind {
                edits: vec![Rewrite {
                    range: pre..a.len() - suf,
                    text: unwrapped[pre..b.len() - suf].to_owned(),
                }],
            }
            .as_fix()
        })
        .collect()
}

/// The `mut` of each `Some(mut NAME) = ...first()` pattern whose scope no longer writes `NAME`
/// (a later round wrote the re-reset and step that moved it), as edits dropping it. The scope
/// is an `if let`'s test after it and its block, or the rest of a `let .. else`'s block.
pub(super) fn needless_some_mut(text: &str) -> Vec<Rewrite> {
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for k in 0..src.tokens.len() {
        let pattern = src.is_ident(k, "let")
            && src.is_ident(k + 1, "Some")
            && src.kind(k + 2) == Some(&K::LParen)
            && src.is_ident(k + 3, "mut")
            && src.kind(k + 5) == Some(&K::RParen)
            && src.kind(k + 6) == Some(&K::Assign);
        let Some(K::Ident(name)) = src.kind(k + 4).filter(|_| pattern) else {
            continue;
        };
        let if_let = k > 0 && src.is_ident(k - 1, "if");
        // The value's end: the `if`'s block, or the `else` of a `let .. else`.
        let Some(value_end) = (if if_let {
            block_open(&src, k)
        } else {
            (k + 7..src.tokens.len()).find(|&t| {
                src.is_ident(t, "else") || matches!(src.kind(t), Some(K::Semicolon | K::Eof))
            })
        }) else {
            continue;
        };
        let first = (k + 7..value_end).any(|t| {
            src.kind(t - 1) == Some(&K::Dot)
                && src.kind(t + 1) == Some(&K::LParen)
                && (src.is_ident(t, "first") && src.kind(t + 2) == Some(&K::RParen)
                    || src.is_ident(t, "find"))
        });
        let scope_end = if if_let {
            src.pairs.get(&value_end).copied()
        } else if src.is_ident(value_end, "else") && src.kind(value_end + 1) == Some(&K::LBrace) {
            // The rest of the block after the `else { .. };`.
            (src.pairs.get(&(value_end + 1))).and_then(|&close| block_close(&src, close + 1))
        } else {
            None
        };
        if let Some(end) = scope_end
            && first
            && !writes_in(&src, k + 6, end, name)
        {
            let (a, b) = (src.tokens[k + 3].1.start, src.tokens[k + 4].1.start);
            if slice_has_comment(&text[a..b]) {
                continue;
            }
            out.push(Rewrite {
                range: a..b,
                text: String::new(),
            });
        }
    }
    out
}

/// How many `&mut` receivers and contexts `narrow_contexts` proposes as `&` in `text`. In a
/// tree taking the cursor as a `#[stack_obj]` parameter the rule reads the attribute's
/// `stack_obj` as a use of the object, so a pinned site there may keep a receiver `&mut self`
/// that the reset and the step left narrowable.
pub(super) fn narrowings(text: &str) -> Option<usize> {
    sims_antics_lint::lint_v2_narrow_contexts(text, "decompiled.antics")
        .ok()
        .map(|d| {
            d.iter()
                .filter(|d| d.rule == sims_antics_lint::NARROW_CONTEXTS)
                .count()
        })
}

impl Model {
    /// The final `text` with each search for the first object of a kind written with
    /// `SetToNext::X(..).first()` ([`first_find_sites`], v3.3 Wave 7G-2): in behavioral mode
    /// first without `#[stack_obj]` and with the pure initializations before the step moved
    /// above the reset, kept where each tree's proof holds; then (both modes) with
    /// `#[stack_obj]`, kept where the object builds `recompiled`'s bytes and no lint rule that
    /// gates the lift's rewrites reports more. The whole pass is undone where the file then
    /// reaches the cursor through more `unsafe` blocks or raw `stack_obj` words.
    pub(super) fn first_finds(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !text.contains("SetToNext::") || !text.contains(".step(") {
            return (text, recompiled, checks);
        }
        let (before, checks_before) = (text.clone(), checks.clone());
        let (mut text, mut recompiled, mut checks) = (text, recompiled, checks);
        // Rounds: a site whose handle a later site read (`obj = 0;` and its step) is one once
        // that site is written.
        if self.behavioral {
            for _ in 0..FIRST_ROUNDS {
                let fixes = plain_fixes(&text);
                if fixes.is_empty() {
                    break;
                }
                let prior = text.clone();
                (text, recompiled, checks) =
                    self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false);
                if text == prior || sims_antics::v2::trial_exhausted() {
                    break;
                }
            }
        }
        for _ in 0..FIRST_ROUNDS {
            if sims_antics::v2::trial_exhausted() {
                break;
            }
            let todo = first_find_sites(&text, Spelling::Pinned);
            if todo.is_empty() {
                break;
            }
            let base = text.clone();
            let narrowed = narrowings(&base);
            let ok = |sites: &[FirstFind]| {
                let rws: Vec<Rewrite> =
                    sites.iter().flat_map(|s| s.edits.iter().cloned()).collect();
                let t = unwrap_emptied_unsafe(apply_rewrites(&base, &rws), &landed(sites));
                self.same_bytes(&t, &recompiled.iff_bytes)
                    && idioms::lint_counts_kept(&base, &t)
                    && narrowed.is_none_or(|n| narrowings(&t).is_some_and(|m| m >= n))
            };
            let kept = keep_joint(&todo, &ok, FIRST_BUILDS);
            if kept.is_empty() {
                break;
            }
            let at = landed(&kept);
            let rws: Vec<Rewrite> = kept.into_iter().flat_map(|s| s.edits).collect();
            text = unwrap_emptied_unsafe(apply_rewrites(&base, &rws), &at);
        }
        // A `mut` a later round left needless (the same bytes).
        let needless = needless_some_mut(&text);
        if !needless.is_empty() {
            let t = apply_rewrites(&text, &needless);
            if self.same_bytes(&t, &recompiled.iff_bytes) {
                text = t;
            }
        }
        let raw = super::arith_lets::raw_cursor_uses;
        let ((bu, br), (au, ar)) = (raw(&before), raw(&text));
        if (au > bu || ar > br)
            && let Ok(base) = self.compile(&before)
        {
            return (before, base, checks_before);
        }
        (text, recompiled, checks)
    }
}
