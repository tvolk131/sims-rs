//! `let x: T;` and the `if` / `match` right after it that gives `x` its value on every arm,
//! written as the one `let` Rust would write: `let x = if c { a } else { b };` (v3.3 Wave 6I).
//!
//! The compiler lowers a `let` initialized by an `if` / `match` expression by writing each
//! branch's value straight into the binding (`let x;` emits no node), as it lowers the
//! statement form. So the fold builds the same bytes wherever nothing stages a copy; each one
//! is kept only where the object builds `recompiled`'s bytes, or (behavioral mode) where its
//! tree's proof holds.

use super::*;
use sims_antics::v2::ast::{ErrorExit, MatchArm, V2AssignOp, V2Expr, V2Stmt};
use sims_antics::v2::lexer::{Token, TokenKind as K};

/// The widest line a one-line `let x = if c { a } else { b };` may take (the inline
/// selectors' cap): a longer one is written an arm a line.
const MAX_ONE_LINE: usize = 100;

/// How deep an arm may hold an `if` / `match` of its own that assigns the binding on every
/// arm (`if a { if b { x = 1; } else { x = 2; } } else { x = 3; }`): one level.
const MAX_NEST: usize = 1;

/// Builds one round of [`Model::let_branch_inits`] may spend on byte trials.
const LET_BRANCH_BUILDS: usize = 24;

/// One fold of a `let x: T;` and the `if` / `match` after it into `let x = ..;`.
#[derive(Clone, Debug)]
pub(super) struct LetBranchInit {
    /// The `let` keyword through the closing `}` of the `if` / `match`, as the one `let`
    /// (`#[temp(k)]` / `#[slot(N)]` attributes stay where they are, before it).
    pub(super) rewrite: Rewrite,
    /// The same `let` keeping the declaration's `: T`, where [`Self::rewrite`] drops it.
    pub(super) annotated: Option<Rewrite>,
    /// The binding's name.
    pub(super) name: String,
}

/// A branch's value, as the fold writes it.
#[derive(Clone, Debug)]
enum Value {
    /// The right-hand side of the arm's `x = <expr>;`.
    Expr(String),
    /// A diverging statement (`return ..`, `break ..`, `continue ..`, `panic!()`), without
    /// its `;`.
    Exit(String),
    /// An `if` chain: each arm's test (`None` for the final `else`) and value.
    If(Vec<(Option<String>, Value)>),
    /// A `match`: its scrutinee, and each arm's pattern and value.
    Match(String, Vec<(String, Value)>),
}

impl Value {
    /// The values the fold writes, at every depth.
    fn exprs<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Expr(e) => out.push(e),
            Self::Exit(_) => {}
            Self::If(arms) => arms.iter().for_each(|(_, v)| v.exprs(out)),
            Self::Match(_, arms) => arms.iter().for_each(|(_, v)| v.exprs(out)),
        }
    }

    /// Every test, scrutinee and pattern the fold writes, at every depth.
    fn heads<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Expr(_) | Self::Exit(_) => {}
            Self::If(arms) => {
                for (c, v) in arms {
                    out.extend(c.as_deref());
                    v.heads(out);
                }
            }
            Self::Match(s, arms) => {
                out.push(s);
                for (p, v) in arms {
                    out.push(p);
                    v.heads(out);
                }
            }
        }
    }

    /// The `if c { a } else { b }` this value is in one line, where it is an `if` with two
    /// plain values whose pieces the formatter keeps on one line (no `{`, `}` or `;`).
    fn one_line(&self) -> Option<String> {
        let Self::If(arms) = self else {
            return None;
        };
        let [(Some(c), Self::Expr(a)), (None, Self::Expr(b))] = arms.as_slice() else {
            return None;
        };
        if [c, a, b].iter().any(|p| p.contains(['{', '}', ';'])) {
            return None;
        }
        Some(format!("if {c} {{ {a} }} else {{ {b} }}"))
    }

    /// The value written an arm a line, its first line after `= ` and the rest at `indent`.
    fn multi_line(&self, indent: &str) -> String {
        let inner = format!("{indent}    ");
        let arm = |v: &Value| match v {
            Self::Expr(e) => e.clone(),
            Self::Exit(x) => format!("{x};"),
            nested => nested.multi_line(&inner),
        };
        match self {
            Self::Expr(e) => e.clone(),
            Self::Exit(x) => x.clone(),
            Self::If(arms) => {
                let mut out = String::new();
                for (k, (c, v)) in arms.iter().enumerate() {
                    match (k, c) {
                        (0, Some(c)) => out.push_str(&format!("if {c} {{\n")),
                        (_, Some(c)) => out.push_str(&format!("{indent}}} else if {c} {{\n")),
                        (_, None) => out.push_str(&format!("{indent}}} else {{\n")),
                    }
                    out.push_str(&format!("{inner}{}\n", arm(v)));
                }
                out.push_str(&format!("{indent}}}"));
                out
            }
            Self::Match(s, arms) => {
                let mut out = format!("match {s} {{\n");
                for (k, (p, v)) in arms.iter().enumerate() {
                    let value = match v {
                        Self::Expr(e) | Self::Exit(e) => e.clone(),
                        nested => nested.multi_line(&inner),
                    };
                    let comma = if k + 1 == arms.len() { "" } else { "," };
                    out.push_str(&format!("{inner}{p} => {value}{comma}\n"));
                }
                out.push_str(&format!("{indent}}}"));
                out
            }
        }
    }
}

/// The file's tokens with their byte ranges, and what the fold reads of them.
pub(super) struct Source<'a> {
    pub(super) text: &'a str,
    pub(super) tokens: Vec<(Token, std::ops::Range<usize>)>,
    /// For each `{` token, the index of its `}`.
    pub(super) pairs: BTreeMap<usize, usize>,
}

impl<'a> Source<'a> {
    pub(super) fn new(text: &'a str) -> Option<Self> {
        let tokens = sims_antics::v2::lexer::tokenize_byte_ranges(text).ok()?;
        let plain: Vec<Token> = tokens.iter().map(|(t, _)| t.clone()).collect();
        let pairs = matching_braces(&plain)?;
        Some(Self {
            text,
            tokens,
            pairs,
        })
    }

    pub(super) fn kind(&self, k: usize) -> Option<&K> {
        self.tokens.get(k).map(|(t, _)| &t.kind)
    }

    pub(super) fn is_ident(&self, k: usize, w: &str) -> bool {
        matches!(self.kind(k), Some(K::Ident(n)) if n == w)
    }

    /// The index of the token starting at `span`.
    pub(super) fn at(&self, span: sims_antics::Span) -> Option<usize> {
        let k = self
            .tokens
            .partition_point(|(t, _)| (t.span.line, t.span.column) < (span.line, span.column));
        (self.tokens.get(k)?.0.span == span).then_some(k)
    }

    /// The source between tokens `from` (included) and `to` (excluded), trimmed: `None` where
    /// it is empty, spans lines or holds a comment.
    pub(super) fn piece(&self, from: usize, to: usize) -> Option<String> {
        if from >= to {
            return None;
        }
        let start = self.tokens.get(from)?.1.start;
        let end = self.tokens.get(to - 1)?.1.end;
        let s = self.text.get(start..end)?.trim();
        (!s.is_empty() && !s.contains('\n') && !slice_has_comment(s)).then(|| s.to_owned())
    }

    /// Whether the source between tokens `from` and `to` (excluded) holds a comment.
    pub(super) fn gap_has_comment(&self, from: usize, to: usize) -> bool {
        let (Some(a), Some(b)) = (self.tokens.get(from), self.tokens.get(to)) else {
            return true;
        };
        self.text
            .get(a.1.end..b.1.start)
            .is_none_or(slice_has_comment)
    }

    /// The `{` opening the block after the head starting at token `from` (an `if`'s test, a
    /// `match`'s scrutinee): the first at bracket depth 0 that does not open an `unsafe { }`
    /// expression of the head.
    fn block_open(&self, from: usize) -> Option<usize> {
        let mut depth = 0i32;
        let mut k = from;
        while let Some(kind) = self.kind(k) {
            match kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth -= 1,
                K::LBrace if depth == 0 => {
                    if k > from && self.is_ident(k - 1, "unsafe") {
                        k = *self.pairs.get(&k)?;
                    } else {
                        return Some(k);
                    }
                }
                K::LBrace => k = *self.pairs.get(&k)?,
                K::RBrace | K::Semicolon | K::Eof => return None,
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// The end of the statement starting at token `from`: the index of its `;`, or of the
    /// `,` / unmatched `}` ending a bare `match` arm, at depth 0.
    pub(super) fn stmt_end(&self, from: usize) -> Option<usize> {
        let mut depth = 0i32;
        let mut k = from;
        while let Some(kind) = self.kind(k) {
            match kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth -= 1,
                K::LBrace => k = *self.pairs.get(&k)?,
                K::Semicolon | K::Comma if depth == 0 => return Some(k),
                K::RBrace if depth == 0 => return Some(k),
                K::Eof => return None,
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// Whether the source text `piece` names the binding `name` (a word not after `.` or
    /// `::` and not before `::`).
    pub(super) fn mentions(piece: &str, name: &str) -> bool {
        let Ok(toks) = sims_antics::v2::lexer::tokenize(piece) else {
            return true;
        };
        toks.iter().enumerate().any(|(k, t)| {
            matches!(&t.kind, K::Ident(n) if n == name)
                && (k == 0 || !matches!(toks[k - 1].kind, K::Dot | K::ColonColon))
                && !matches!(toks.get(k + 1).map(|t| &t.kind), Some(K::ColonColon))
        })
    }

    /// The value of a branch whose block is tokens `open`..=`close` (`None` for a bare
    /// `match` arm) and whose statements are `body`.
    fn arm(
        &self,
        body: &[V2Stmt],
        block: Option<(usize, usize)>,
        name: &str,
        depth: usize,
    ) -> Option<Value> {
        if let Some((open, close)) = block {
            let inner = self
                .text
                .get(self.tokens[open].1.end..self.tokens[close].1.start)?;
            if slice_has_comment(inner) {
                return None;
            }
        }
        let [stmt] = body else {
            return None;
        };
        // The parsed statement lies inside the block the tokens give: a binding named like a
        // keyword (`if unsafe { .. }`) cannot move the block onto another arm.
        let inside = |k: usize| block.is_none_or(|(open, close)| open < k && k < close);
        match stmt {
            V2Stmt::Assign {
                span,
                target: V2Expr::Ident(_, target),
                op: V2AssignOp::Set,
                pad4: None,
                ..
            } if target == name => {
                let t = self.at(*span).filter(|&t| inside(t))?;
                let eq = t + 1;
                if !matches!(self.kind(eq), Some(K::Assign))
                    || self.text.get(self.tokens[eq].1.clone()) != Some("=")
                {
                    return None;
                }
                let end = self.stmt_end(eq + 1)?;
                if block.is_some() && !matches!(self.kind(end), Some(K::Semicolon)) {
                    return None;
                }
                let value = self.piece(eq + 1, end)?;
                (!Self::mentions(&value, name)).then_some(Value::Expr(value))
            }
            V2Stmt::Return { span, .. }
            | V2Stmt::Break { span, .. }
            | V2Stmt::Continue { span, .. }
            | V2Stmt::ReturnError {
                span,
                via: ErrorExit::Panic,
            } => {
                let from = self.at(*span).filter(|&k| inside(k))?;
                let end = self.stmt_end(from)?;
                let exit = self.piece(from, end)?;
                (!Self::mentions(&exit, name)).then_some(Value::Exit(exit))
            }
            V2Stmt::If { .. } | V2Stmt::Match { .. } if depth < MAX_NEST => {
                // A nested statement fills its arm's block alone.
                let (open, close) = block?;
                let from = self.at(branch_span(stmt)?)?;
                let value = self.branch(stmt, name, depth + 1)?;
                let end = self.branch_end(stmt)?;
                (from == open + 1 && end + 1 == close).then_some(value)
            }
            _ => None,
        }
    }

    /// The index of the `}` closing the `if` chain / `match` statement `stmt`.
    pub(super) fn branch_end(&self, stmt: &V2Stmt) -> Option<usize> {
        let mut k = self.at(branch_span(stmt)?)?;
        loop {
            let open = self.block_open(k + 1)?;
            let close = *self.pairs.get(&open)?;
            if !self.is_ident(close + 1, "else") {
                return Some(close);
            }
            k = close + 1;
            if self.kind(k + 1) == Some(&K::LBrace) {
                return self.pairs.get(&(k + 1)).copied();
            }
        }
    }

    /// The value an `if` chain (with a final `else`) or `match` statement `stmt` gives `name`,
    /// where every arm is one assignment of it or one diverging statement.
    fn branch(&self, stmt: &V2Stmt, name: &str, depth: usize) -> Option<Value> {
        match stmt {
            V2Stmt::If {
                span,
                then_body,
                else_body,
                ..
            } => {
                let at = self.at(*span)?;
                if !self.is_ident(at, "if") {
                    return None;
                }
                let open = self.block_open(at + 1)?;
                let cond = self.piece(at + 1, open)?;
                let close = *self.pairs.get(&open)?;
                let then = self.arm(then_body, Some((open, close)), name, depth)?;
                let mut arms = vec![(Some(cond), then)];
                if !self.is_ident(close + 1, "else") || else_body.is_empty() {
                    // No `else`: some path leaves `name` unassigned.
                    return None;
                }
                if self.is_ident(close + 2, "if") {
                    let [nested @ V2Stmt::If { span: ns, .. }] = else_body.as_slice() else {
                        return None;
                    };
                    if self.at(*ns) != Some(close + 2) || self.gap_has_comment(close, close + 2) {
                        return None;
                    }
                    let Value::If(rest) = self.branch(nested, name, depth)? else {
                        return None;
                    };
                    arms.extend(rest);
                } else {
                    let open = close + 2;
                    if self.kind(open) != Some(&K::LBrace) || self.gap_has_comment(close, open) {
                        return None;
                    }
                    let close = *self.pairs.get(&open)?;
                    arms.push((None, self.arm(else_body, Some((open, close)), name, depth)?));
                }
                Some(Value::If(arms))
            }
            V2Stmt::Match { span, arms, .. } => {
                let at = self.at(*span)?;
                if !self.is_ident(at, "match") {
                    return None;
                }
                let open = self.block_open(at + 1)?;
                let scrutinee = self.piece(at + 1, open)?;
                let close = *self.pairs.get(&open)?;
                let mut out = Vec::with_capacity(arms.len());
                let mut prev = open;
                for MatchArm { span, body, .. } in arms {
                    let from = self.at(*span).filter(|&k| prev < k && k < close)?;
                    if self.gap_has_comment(prev, from) {
                        return None;
                    }
                    let arrow = (from..close).find(|&k| self.kind(k) == Some(&K::FatArrow))?;
                    let pattern = self.piece(from, arrow)?;
                    let (value, end) = if self.kind(arrow + 1) == Some(&K::LBrace) {
                        let bclose = *self.pairs.get(&(arrow + 1))?;
                        (
                            self.arm(body, Some((arrow + 1, bclose)), name, depth)?,
                            bclose,
                        )
                    } else {
                        let end = self.stmt_end(arrow + 1)?;
                        (self.arm(body, None, name, depth)?, end.saturating_sub(1))
                    };
                    out.push((pattern, value));
                    prev = if self.kind(end + 1) == Some(&K::Comma) {
                        end + 1
                    } else {
                        end
                    };
                }
                if out.len() < 2 || self.gap_has_comment(prev, close) {
                    return None;
                }
                Some(Value::Match(scrutinee, out))
            }
            _ => None,
        }
    }
}

/// Whether every value of `exprs` keeps the type the declaration's `: ty` gives the binding
/// without it: for `i16`, no value is a variant of an enum (a path whose type is not one of
/// the file's `mod` constant tables, whose entries are `i16`); for another type, every value
/// is one of its own variants (`T::V`).
fn annotation_needless(ty: &str, exprs: &[&str], tables: &BTreeSet<String>) -> bool {
    let path_type = |e: &str| -> Option<String> {
        let toks = sims_antics::v2::lexer::tokenize(e).ok()?;
        match toks.iter().map(|t| &t.kind).collect::<Vec<_>>().as_slice() {
            [K::Ident(a), K::ColonColon, K::Ident(_), K::Eof] => Some(a.clone()),
            _ => None,
        }
    };
    if ty == "i16" {
        exprs.iter().all(|e| {
            path_type(e).is_none_or(|a| tables.contains(&a) || !a.starts_with(char::is_uppercase))
        })
    } else {
        !exprs.is_empty() && exprs.iter().all(|e| path_type(e).as_deref() == Some(ty))
    }
}

/// Each `let [mut] x: T;` (a plain, `#[temp(k)]` or `#[slot(N)]` binding, never a
/// `#[param(N)]` one) followed in its block by an `if` chain ending in `else` or a `match`
/// whose every arm is the one statement `x = <expr>;` (an `<expr>` not naming `x`) or one
/// diverging statement (`return ..;`, `break ..;`, `continue ..;`, `panic!()`), at least one
/// of them an assignment, written as `let x = if .. { <expr> } ..;` / `let x = match .. { .. };`
/// (an arm may itself be such an `if` / `match`, one level deep). An arm with more statements
/// stays written out: an initializer holding side effects reads worse than the statements.
///
/// The fold drops `mut` (the lift's last pass gives back the `mut` a later write needs) and,
/// where every value keeps the declared type without it ([`annotation_needless`]), the `: T`.
/// Short two-arm `if`s take one line; the rest are written an arm a line.
fn let_branch_inits(text: &str) -> Vec<LetBranchInit> {
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let tables: BTreeSet<String> = src
        .tokens
        .windows(2)
        .filter_map(|w| match (&w[0].0.kind, &w[1].0.kind) {
            (K::Ident(m), K::Ident(n)) if m == "mod" => Some(n.clone()),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    for_each_ast_stmt_list(&ast, |stmts| {
        for pair in stmts.windows(2) {
            let [
                V2Stmt::LetUninit {
                    span,
                    name,
                    param: None,
                    ..
                },
                branch,
            ] = pair
            else {
                continue;
            };
            if !matches!(branch, V2Stmt::If { .. } | V2Stmt::Match { .. }) {
                continue;
            }
            if let Some(fold) = fold_one(&src, *span, name, branch, &tables) {
                out.push(fold);
            }
        }
    });
    out
}

/// The fold of the `let` at `span` declaring `name` and the `if` / `match` `branch` after it.
fn fold_one(
    src: &Source,
    span: sims_antics::Span,
    name: &str,
    branch: &V2Stmt,
    tables: &BTreeSet<String>,
) -> Option<LetBranchInit> {
    let first = src.at(span)?;
    // The `let` keyword (after any attributes), `mut`, the name, `:`, the type and `;`.
    let kw = (first..src.tokens.len()).find(|&k| src.is_ident(k, "let"))?;
    let name_at = if src.is_ident(kw + 1, "mut") {
        kw + 2
    } else {
        kw + 1
    };
    if !src.is_ident(name_at, name) || src.kind(name_at + 1) != Some(&K::Colon) {
        return None;
    }
    let semi = src.stmt_end(name_at + 2)?;
    if src.kind(semi) != Some(&K::Semicolon) {
        return None;
    }
    let ty = src.piece(name_at + 2, semi)?;
    let at = src.at(branch_span(branch)?)?;
    if at != semi + 1 || src.gap_has_comment(semi, at) {
        return None;
    }
    let value = src.branch(branch, name, 0)?;
    let mut exprs = Vec::new();
    value.exprs(&mut exprs);
    let mut heads = Vec::new();
    value.heads(&mut heads);
    if exprs.is_empty() || heads.iter().any(|h| Source::mentions(h, name)) {
        return None;
    }
    let end = src.branch_end(branch)?;
    let start = src.tokens[kw].1.start;
    let line_start = src.text[..start].rfind('\n').map_or(0, |n| n + 1);
    // The line's indent; an attribute may share the line (`#[slot(0)] let ..`).
    let prefix = &src.text[line_start..start];
    let indent = &prefix[..prefix.len() - prefix.trim_start_matches(' ').len()];
    if !src.text[line_start + indent.len()..start]
        .split_whitespace()
        .all(|w| w.starts_with("#[") && w.ends_with(']'))
    {
        return None;
    }
    let write = |annotation: &str| -> String {
        let head = format!("let {name}{annotation} = ");
        match value.one_line() {
            // With its `;`, at most `MAX_ONE_LINE` wide.
            Some(line) if prefix.len() + head.len() + line.len() < MAX_ONE_LINE => {
                format!("{head}{line};")
            }
            _ => format!("{head}{};", value.multi_line(indent)),
        }
    };
    let range = start..src.tokens[end].1.end;
    // The fold rewrites the whole range: a comment anywhere in it (`if a /* .. */ {`,
    // `let x /* .. */: i16;`) would be lost.
    if slice_has_comment(&src.text[range.clone()]) {
        return None;
    }
    let annotated = Rewrite {
        range: range.clone(),
        text: write(&format!(": {ty}")),
    };
    Some(if annotation_needless(&ty, &exprs, tables) {
        LetBranchInit {
            rewrite: Rewrite {
                range,
                text: write(""),
            },
            annotated: Some(annotated),
            name: name.to_owned(),
        }
    } else {
        LetBranchInit {
            rewrite: annotated,
            annotated: None,
            name: name.to_owned(),
        }
    })
}

/// The span of the `if` / `match` statement `stmt`.
fn branch_span(stmt: &V2Stmt) -> Option<sims_antics::Span> {
    match stmt {
        V2Stmt::If { span, .. } | V2Stmt::Match { span, .. } => Some(*span),
        _ => None,
    }
}

/// The byte offsets of the `let` keywords in `text` that the mutability rule asks `mut` of
/// (`sims_antics::v2::analysis::file_mutability_violations`, as [`polish::with_needed_mut`]
/// reads them); `None` where `text` does not parse.
pub(super) fn lets_needing_mut(text: &str) -> Option<BTreeSet<usize>> {
    let file = sims_antics::v2::parser::parse_v2_file(text).ok()?;
    let tokens = sims_antics::v2::lexer::tokenize_byte_ranges(text).ok()?;
    let lets = sims_antics::v2::analysis::file_mutability_violations(&file)
        .into_iter()
        .filter_map(|v| {
            // A pinned `let` starts at its attributes: `#[temp(0)] let x: i16;`.
            let first = tokens.iter().position(|(t, _)| t.span == v.let_span)?;
            let kw = tokens[first..]
                .iter()
                .position(|(t, _)| matches!(&t.kind, K::Ident(w) if w == "let"))?;
            Some(tokens[first + kw].1.start)
        })
        .collect();
    Some(lets)
}

/// The folds [`let_branch_inits`] finds in `text`, each with `mut` where the mutability rule
/// asks it of the folded `let` (the binding written again after its `if` / `match`).
pub(super) fn proposed_folds(text: &str) -> Vec<LetBranchInit> {
    with_needed_muts(text, let_branch_inits(text))
}

/// The `folds` whose text parses, each with `mut` where the mutability rule asks it of the
/// folded `let` (the binding written again after its `if` / `match`). Each is judged with
/// only itself applied: a binding's `mut` turns on its own writes alone, and a fold that does
/// not parse cannot cost the others theirs.
fn with_needed_muts(text: &str, folds: Vec<LetBranchInit>) -> Vec<LetBranchInit> {
    folds
        .into_iter()
        .filter_map(|mut f| {
            let one = apply_rewrites(text, std::slice::from_ref(&f.rewrite));
            if lets_needing_mut(&one)?.contains(&f.rewrite.range.start) {
                for r in std::iter::once(&mut f.rewrite).chain(f.annotated.as_mut()) {
                    r.text = r.text.replacen("let ", "let mut ", 1);
                }
            }
            Some(f)
        })
        .collect()
}

impl Model {
    /// The final `text` with each `let x: T;` and the `if` / `match` after it that assigns
    /// `x` on every arm written as `let x = if .. ;` / `let x = match .. ;`
    /// ([`let_branch_inits`]), each kept where the object still builds `recompiled`'s bytes
    /// and no lint rule that gates the lift's rewrites reports more (both modes): first as
    /// written, then (where that is refused) keeping the declaration's `: T`. In behavioral
    /// mode a fold that builds other bytes is kept as [`Self::behavioral_fixes`] keeps a
    /// rewrite (its tree proven to behave as before). Last of the statement passes, after the
    /// temp bindings name their `#[temp(k)] let`s.
    pub(super) fn let_branch_inits(
        &self,
        mut text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !text.contains("let ") {
            return (text, recompiled, checks);
        }
        for annotated in [false, true] {
            if sims_antics::v2::trial_exhausted() {
                return (text, recompiled, checks);
            }
            let mut todo = proposed_folds(&text);
            if annotated {
                // The folds refused as written, keeping their `: T`.
                todo = todo
                    .into_iter()
                    .filter_map(|f| {
                        Some(LetBranchInit {
                            rewrite: f.annotated?,
                            annotated: None,
                            name: f.name,
                        })
                    })
                    .collect();
            }
            if todo.is_empty() {
                continue;
            }
            let base = text.clone();
            let ok = |folds: &[LetBranchInit]| {
                let rws: Vec<Rewrite> = folds.iter().map(|f| f.rewrite.clone()).collect();
                let t = apply_rewrites(&base, &rws);
                self.same_bytes(&t, &recompiled.iff_bytes) && idioms::lint_counts_kept(&base, &t)
            };
            let kept = keep_joint(&todo, &ok, LET_BRANCH_BUILDS);
            let rws: Vec<Rewrite> = kept.into_iter().map(|f| f.rewrite).collect();
            text = apply_rewrites(&base, &rws);
        }
        if !self.behavioral || sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        // Behavioral: the folds no byte trial kept, each proven in its tree.
        let fixes: Vec<sims_antics_lint::LintFix> = proposed_folds(&text)
            .into_iter()
            .map(|f| sims_antics_lint::LintFix {
                edits: vec![sims_antics_lint::TextEdit {
                    start: f.rewrite.range.start,
                    end: f.rewrite.range.end,
                    replacement: f.rewrite.text,
                }],
                imports: Vec::new(),
                applicability: sims_antics_lint::Applicability::MachineApplicable,
            })
            .collect();
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }
}
