//! Phase 1 zero-`temp` lifting passes over parsed `.antics` v2 source.
//!
//! Two tiers, both strictly verified by the decompiler before any rewrite is kept:
//!
//! 1. **Byte-identical passes** (run in `Model::polish`, active in both `strict` and
//!    `behavioral` modes, gated on `r.iff_bytes == recompiled.iff_bytes`):
//!    - Builtin temp-arg folding: `run_tree_by_name(..., args: [...])`,
//!      `generic_call(routine, args: [...])`, and `manage_inventory(..., owner:/count:/index:/neighbor:)`.
//!    - Call-site arg folding for already-parameterized `std::globals`, `extern`, and private
//!      trees (`temp[0] = e0; ...; f(temps)` -> `f(e0, ...)`).
//!    - `extern` (`semi_globals::*`, `more_globals::*`, local `globals::*`) `#[temp(k)]`
//!      parameter inference + call-site folding.
//!    - Private standalone `#[bhav]` parameter inference (`args = 1..=8` positional params and
//!      read-only `#[temp(k)]` params via zero-local `option_alias`) + call-site folding.
//!    - Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16` lifting on private helpers
//!      and `extern` functions + call-site folding (`dst = f()?;`, `if f()? <op> rhs`,
//!      `if let Some(v) = f() { ... }`, `let Some(v) = f() else { ... };`, `dst = f();`).
//!    - `distance_to(...)` condition folding (`temp[N] = distance_to(...); if temp[N] <op> rhs`
//!      -> `if distance_to(...) <op> rhs`) and `if/else` temp-assign expression folding
//!      (`temp[k] = if cond { a } else { b };`).
//!
//! 2. **Behavioral equivalence passes** (run in `finish_finalize_lift`, `behavioral` mode only,
//!    on already-`Equivalent` trees only, verified by `check_tree == Equivalent` with zero new
//!    lint diagnostics and zero `Identical -> Equivalent` regressions):
//!    - Intra-tree backward liveness on `temp[0..8]` (`exit_live = 0xFF`) for provably dead
//!      `temp[k]` live ranges: `random(range)` in conditions & assignments, single-use dead
//!      `temp[k]` expression folding, multi-use dead `temp[k]` local promotion (`let tmp = ...;`),
//!      `stack_obj = x;` hoisting across temp staging before a call, out-of-order builtin
//!      `args: [...]` folding, and dead all-literal positional `pass_temps` call folding.

use crate::error::Span;
use crate::v2::ast::{
    AbiParamSlot, CallArg, ExternFrame, ExternModDecl, ForEachIter, GuardBody, ObjectMember,
    ReturnAbi, TreeMemberDecl, V2AssignOp, V2BinOp, V2Expr, V2File, V2Item, V2Stmt, V2UnaryOp,
};
use crate::v2::lexer::{Token, TokenKind as K, tokenize};
use crate::v2::parser::parse_v2_file;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// A single byte-range source replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TextRewrite {
    pub(super) range: Range<usize>,
    pub(super) text: String,
}

/// Cached parsed AST and [`SourceIndex`] reused across consecutive zero-`temp` sub-passes.
///
/// Rebuilds only when the input source text actually changes, avoiding repeated lex/parse/index
/// work across no-op passes.
#[derive(Default)]
pub(super) struct ZeroTempCache {
    cached: Option<(V2File, SourceIndex)>,
    #[cfg(test)]
    builds: usize,
}

impl ZeroTempCache {
    fn get(&mut self, text: &str) -> Option<(&V2File, &SourceIndex)> {
        let hit = self
            .cached
            .as_ref()
            .is_some_and(|(_, idx)| idx.text == text);
        if !hit {
            let file = parse_v2_file(text).ok()?;
            let idx = SourceIndex::build(text)?;
            self.cached = Some((file, idx));
            #[cfg(test)]
            {
                self.builds += 1;
            }
        }
        self.cached.as_ref().map(|(f, i)| (f, i))
    }

    #[cfg(test)]
    pub(super) fn build_count(&self) -> usize {
        self.builds
    }
}

/// Precomputed token stream, line offsets, and matched delimiter pairs for one source file.
struct SourceIndex {
    text: String,
    tokens: Vec<Token>,
    line_starts: Vec<usize>,
    pairs: BTreeMap<usize, usize>,
    rev_pairs: BTreeMap<usize, usize>,
    words: BTreeSet<String>,
}

impl SourceIndex {
    fn build(text: &str) -> Option<Self> {
        let tokens = tokenize(text).ok()?;
        let mut line_starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        let mut pairs = BTreeMap::new();
        let mut rev_pairs = BTreeMap::new();
        let mut stack: Vec<(usize, u8)> = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            match t.kind {
                K::LBrace => stack.push((i, b'{')),
                K::LParen => stack.push((i, b'(')),
                K::LBracket | K::HashBracket => stack.push((i, b'[')),
                K::RBrace => {
                    let (open, b'{') = stack.pop()? else {
                        return None;
                    };
                    pairs.insert(open, i);
                    rev_pairs.insert(i, open);
                }
                K::RParen => {
                    let (open, b'(') = stack.pop()? else {
                        return None;
                    };
                    pairs.insert(open, i);
                    rev_pairs.insert(i, open);
                }
                K::RBracket => {
                    let (open, b'[') = stack.pop()? else {
                        return None;
                    };
                    pairs.insert(open, i);
                    rev_pairs.insert(i, open);
                }
                _ => {}
            }
        }
        let mut words = BTreeSet::new();
        for t in &tokens {
            match &t.kind {
                K::Ident(w) => {
                    words.insert(w.clone());
                }
                K::RawBlock(b) => {
                    for w in b.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                        if !w.is_empty() {
                            words.insert(w.to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        Some(Self {
            text: text.to_owned(),
            tokens,
            line_starts,
            pairs,
            rev_pairs,
            words,
        })
    }

    fn span_offset(&self, span: Span) -> Option<usize> {
        let line = span.line.checked_sub(1)?;
        let col = span.column.checked_sub(1)?;
        let off = self.line_starts.get(line)?.checked_add(col)?;
        (off <= self.text.len()).then_some(off)
    }

    fn tok_at(&self, span: Span) -> Option<usize> {
        let idx = self
            .tokens
            .partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
        let t = self.tokens.get(idx)?;
        (t.span.line == span.line && t.span.column == span.column).then_some(idx)
    }

    fn tok_start(&self, idx: usize) -> Option<usize> {
        self.span_offset(self.tokens.get(idx)?.span)
    }

    fn tok_end(&self, idx: usize) -> Option<usize> {
        let t = self.tokens.get(idx)?;
        let start = self.span_offset(t.span)?;
        let bytes = self.text.as_bytes();
        let rest = self.text.get(start..)?;
        let len = match &t.kind {
            K::Ident(w) => w.len(),
            K::Label(w) => 1 + w.len(),
            K::Int(_) => rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count(),
            K::Float(_) => {
                let mut i = 0;
                let rbytes = rest.as_bytes();
                let mut saw_dot = false;
                while i < rbytes.len() {
                    let b = rbytes[i];
                    if b.is_ascii_alphanumeric() || b == b'_' {
                        i += 1;
                    } else if b == b'.' && !saw_dot && rbytes.get(i + 1) != Some(&b'.') {
                        saw_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                i
            }
            K::Str(_) => {
                if bytes.get(start) != Some(&b'"') {
                    return None;
                }
                let mut i = start + 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        return Some(i + 1);
                    }
                    i += 1;
                }
                return None;
            }
            K::Color(_) => 7,
            K::RawBlock(_) => {
                // `raw { ... }` ends at the matching `}` (skipping strings and comments).
                let mut i = start;
                let mut depth = 0usize;
                let mut in_str = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    if in_str {
                        if b == b'\\' {
                            i += 2;
                            continue;
                        }
                        if b == b'"' {
                            in_str = false;
                        }
                        i += 1;
                        continue;
                    }
                    if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                        while i < bytes.len() && bytes[i] != b'\n' {
                            i += 1;
                        }
                        continue;
                    }
                    if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
                        i += 2;
                        while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                            i += 1;
                        }
                        i = (i + 2).min(bytes.len());
                        continue;
                    }
                    if b == b'"' {
                        in_str = true;
                        i += 1;
                        continue;
                    }
                    if b == b'{' {
                        depth += 1;
                    } else if b == b'}' {
                        depth = depth.checked_sub(1)?;
                        if depth == 0 {
                            return Some(i + 1);
                        }
                    }
                    i += 1;
                }
                return None;
            }
            K::LBrace
            | K::RBrace
            | K::LParen
            | K::RParen
            | K::LBracket
            | K::RBracket
            | K::Colon
            | K::Semicolon
            | K::Comma
            | K::Dot
            | K::Question
            | K::Lt
            | K::Gt
            | K::Bang
            | K::Plus
            | K::Minus
            | K::Star
            | K::Slash
            | K::Percent
            | K::Amp
            | K::Pipe
            | K::Caret => 1,
            K::Assign => {
                if rest.starts_with(":=") {
                    2
                } else {
                    1
                }
            }
            K::ColonColon
            | K::DotDot
            | K::HashBracket
            | K::Arrow
            | K::FatArrow
            | K::AndAnd
            | K::OrOr
            | K::EqEq
            | K::BangEq
            | K::LtEq
            | K::GtEq
            | K::PlusEq
            | K::MinusEq
            | K::StarEq
            | K::SlashEq
            | K::PercentEq
            | K::AmpEq
            | K::PipeEq
            | K::CaretEq => 2,
            K::DotDotEq => 3,
            K::Eof => 0,
        };
        Some(start + len)
    }

    /// Finds the exact `(start, end)` byte range of a `;`-terminated or `{}`-terminated statement.
    fn stmt_range(&self, stmt: &V2Stmt) -> Option<Range<usize>> {
        let mut start_idx = self.tok_at(stmt_span(stmt))?;
        // Include leading `'label:` and outer attributes like `#[slot(0)]` or `#[pad4(0x..)]`.
        loop {
            if start_idx >= 2
                && matches!(self.tokens[start_idx - 1].kind, K::Colon)
                && matches!(self.tokens[start_idx - 2].kind, K::Label(_))
            {
                start_idx -= 2;
                continue;
            }
            if start_idx > 0 && matches!(self.tokens[start_idx - 1].kind, K::RBracket) {
                let open = *self.rev_pairs.get(&(start_idx - 1))?;
                if matches!(self.tokens[open].kind, K::HashBracket) {
                    start_idx = open;
                    continue;
                }
            }
            break;
        }
        let start = self.tok_start(start_idx)?;
        match stmt {
            V2Stmt::Let { .. }
            | V2Stmt::LetUninit { .. }
            | V2Stmt::Assign { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
            | V2Stmt::Return { .. }
            | V2Stmt::ReturnError { .. }
            | V2Stmt::Expr { .. }
            | V2Stmt::LetSome { .. } => {
                let end_idx = self.find_stmt_semi(start_idx)?;
                Some(start..self.tok_end(end_idx)?)
            }
            V2Stmt::RawAir { .. } => {
                let end = self.tok_end(start_idx)?;
                Some(start..end)
            }
            V2Stmt::If { else_body, .. } | V2Stmt::IfLetSome { else_body, .. } => {
                let open = self.find_depth0_lbrace(start_idx)?;
                let mut close = *self.pairs.get(&open)?;
                if !else_body.is_empty() {
                    let mut cur = close + 1;
                    while matches!(self.tokens.get(cur).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
                    {
                        let next_open = self.find_depth0_lbrace(cur + 1)?;
                        close = *self.pairs.get(&next_open)?;
                        cur = close + 1;
                    }
                }
                Some(start..self.tok_end(close)?)
            }
            V2Stmt::While { .. }
            | V2Stmt::Block { .. }
            | V2Stmt::WithLock { .. }
            | V2Stmt::Defer { .. }
            | V2Stmt::Match { .. } => {
                let open = self.find_depth0_lbrace(start_idx)?;
                let close = *self.pairs.get(&open)?;
                Some(start..self.tok_end(close)?)
            }
            V2Stmt::ForEach { else_body, .. } => {
                let open = self.find_depth0_lbrace(start_idx)?;
                let mut close = *self.pairs.get(&open)?;
                if else_body.is_some()
                    && matches!(self.tokens.get(close + 1).map(|t| &t.kind), Some(K::Ident(w)) if w == "else")
                {
                    let next_open = self.find_depth0_lbrace(close + 2)?;
                    close = *self.pairs.get(&next_open)?;
                }
                Some(start..self.tok_end(close)?)
            }
        }
    }

    /// Byte offset of the `.` immediately before a method call whose span is `method_span`.
    fn method_dot_start(&self, method_span: Span) -> Option<usize> {
        let i = self.tok_at(method_span)?;
        if matches!(self.tokens[i].kind, K::Dot) {
            self.tok_start(i)
        } else if i > 0 && matches!(self.tokens[i - 1].kind, K::Dot) {
            self.tok_start(i - 1)
        } else {
            None
        }
    }

    fn find_stmt_semi(&self, mut i: usize) -> Option<usize> {
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                K::Semicolon => return Some(i),
                K::LBrace | K::LParen | K::LBracket | K::HashBracket => {
                    i = *self.pairs.get(&i)? + 1;
                }
                K::Eof => return None,
                _ => i += 1,
            }
        }
        None
    }

    fn find_depth0_lbrace(&self, mut i: usize) -> Option<usize> {
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                K::LBrace => return Some(i),
                K::LParen | K::LBracket | K::HashBracket => {
                    i = *self.pairs.get(&i)? + 1;
                }
                K::Semicolon | K::RBrace | K::Eof => return None,
                _ => i += 1,
            }
        }
        None
    }

    /// Finds `(lparen_idx, rparen_idx)` for a call expression whose span is `call_span`.
    /// `call_span` in `V2Expr::Call` is the `(` token, whereas in `V2Expr::MethodCall` it is the
    /// `.` or method identifier; scanning forward at depth 0 finds the call's `(`.
    fn call_parens(&self, call_span: Span) -> Option<(usize, usize)> {
        let mut i = self.tok_at(call_span)?;
        while i < self.tokens.len() {
            match self.tokens[i].kind {
                K::LParen => {
                    let close = *self.pairs.get(&i)?;
                    return Some((i, close));
                }
                K::LBracket => {
                    i = *self.pairs.get(&i)? + 1;
                }
                K::Semicolon | K::LBrace | K::RBrace | K::Eof => return None,
                _ => i += 1,
            }
        }
        None
    }

    /// Extracts `(temp_index, rhs_text, stmt_range)` if `stmt` is a plain `temp[k] = <rhs>;`
    /// (`k in 0..8`, no `pad4`, no comments).
    fn temp_set(&self, stmt: &V2Stmt) -> Option<(u8, String, Range<usize>)> {
        let V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            pad4: None,
            ..
        } = stmt
        else {
            return None;
        };
        let k = bare_temp_index(target)?;
        let range = self.stmt_range(stmt)?;
        if has_comment(&self.text[range.clone()]) {
            return None;
        }
        let mut i = self.tok_at(*span)?;
        let semi = self.find_stmt_semi(i)?;
        let mut eq_idx = None;
        while i < semi {
            match self.tokens[i].kind {
                K::Assign => {
                    eq_idx = Some(i);
                    break;
                }
                K::LParen | K::LBracket | K::LBrace => {
                    i = *self.pairs.get(&i)? + 1;
                }
                _ => i += 1,
            }
        }
        let eq_end = self.tok_end(eq_idx?)?;
        let semi_start = self.tok_start(semi)?;
        let rhs = self.text.get(eq_end..semi_start)?.trim().to_owned();
        if rhs.is_empty() {
            return None;
        }
        Some((k, rhs, range))
    }

    /// Byte range covering statements `stmts[first..=last]` plus trailing whitespace/newline up to
    /// the start of `next_stmt` so removing the prefix leaves clean indentation.
    fn prefix_delete_range(&self, first: &V2Stmt, next_stmt: &V2Stmt) -> Option<Range<usize>> {
        let r0 = self.stmt_range(first)?;
        let r_next = self.stmt_range(next_stmt)?;
        if r0.start >= r_next.start {
            return None;
        }
        let span_text = self.text.get(r0.start..r_next.start)?;
        if has_comment(span_text) {
            return None;
        }
        Some(r0.start..r_next.start)
    }

    /// Finds the byte range of an `fn` declaration's `(` .. `)` parameter list given the `fn`
    /// declaration's span (which may sit on an attribute before `fn` or on `fn` itself).
    fn fn_header_tokens(&self, decl_span: Span, fn_name: &str) -> Option<(usize, usize, usize)> {
        let mut i = self.tok_at(decl_span)?;
        while i < self.tokens.len() {
            if matches!(&self.tokens[i].kind, K::Ident(w) if w == "fn")
                && matches!(&self.tokens.get(i + 1)?.kind, K::Ident(n) if n == fn_name)
                && matches!(self.tokens.get(i + 2)?.kind, K::LParen)
            {
                let lparen = i + 2;
                let rparen = *self.pairs.get(&lparen)?;
                return Some((i, lparen, rparen));
            }
            if matches!(self.tokens[i].kind, K::HashBracket) {
                i = *self.pairs.get(&i)? + 1;
                continue;
            }
            if matches!(self.tokens[i].kind, K::Semicolon | K::LBrace | K::Eof) {
                return None;
            }
            i += 1;
        }
        None
    }

    /// Exact byte range of a `temp[k]` or `param[k]` `V2Expr::Index` expression.
    /// Note: `V2Expr::Index.span` sits on `[`, whereas `base.span()` sits on `temp`/`param`.
    fn index_expr_range(&self, e: &V2Expr) -> Option<Range<usize>> {
        let V2Expr::Index { base, .. } = e else {
            return None;
        };
        let ti = self.tok_at(base.span())?;
        if !matches!(self.tokens.get(ti + 1).map(|t| &t.kind), Some(K::LBracket))
            || !matches!(self.tokens.get(ti + 3).map(|t| &t.kind), Some(K::RBracket))
        {
            return None;
        }
        Some(self.tok_start(ti)?..self.tok_end(ti + 3)?)
    }

    /// Exact byte range of `temp[k]` / `param[k]` given the span of its `base` (`temp`/`param`) token.
    fn ident_index_range(&self, base_span: Span) -> Option<Range<usize>> {
        let ti = self.tok_at(base_span)?;
        if !matches!(self.tokens.get(ti + 1).map(|t| &t.kind), Some(K::LBracket))
            || !matches!(self.tokens.get(ti + 3).map(|t| &t.kind), Some(K::RBracket))
        {
            return None;
        }
        Some(self.tok_start(ti)?..self.tok_end(ti + 3)?)
    }

    /// Collects identifier words occurring inside a byte range (e.g. one tree's body).
    fn words_in_range(&self, range: Range<usize>) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for t in &self.tokens {
            let Some(off) = self.span_offset(t.span) else {
                continue;
            };
            if off < range.start {
                continue;
            }
            if off >= range.end {
                break;
            }
            match &t.kind {
                K::Ident(w) => {
                    out.insert(w.clone());
                }
                K::RawBlock(b) => {
                    for w in b.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                        if !w.is_empty() {
                            out.insert(w.to_owned());
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn fresh_name(&self, base: &str, extra_used: &BTreeSet<String>) -> String {
        if !self.words.contains(base) && !extra_used.contains(base) {
            return base.to_owned();
        }
        for n in 1..1000 {
            let cand = format!("{base}_{n}");
            if !self.words.contains(&cand) && !extra_used.contains(&cand) {
                return cand;
            }
        }
        format!("{base}_z")
    }

    fn fresh_name_avoiding(base: &str, avoid: &BTreeSet<String>) -> String {
        if !avoid.contains(base) {
            return base.to_owned();
        }
        for n in 1..1000 {
            let cand = format!("{base}_{n}");
            if !avoid.contains(&cand) {
                return cand;
            }
        }
        format!("{base}_z")
    }
}

fn stmt_span(s: &V2Stmt) -> Span {
    match s {
        V2Stmt::Let { span, .. }
        | V2Stmt::LetSome { span, .. }
        | V2Stmt::IfLetSome { span, .. }
        | V2Stmt::Assign { span, .. }
        | V2Stmt::WithLock { span, .. }
        | V2Stmt::Defer { span, .. }
        | V2Stmt::While { span, .. }
        | V2Stmt::ForEach { span, .. }
        | V2Stmt::Block { span, .. }
        | V2Stmt::If { span, .. }
        | V2Stmt::Match { span, .. }
        | V2Stmt::Break { span, .. }
        | V2Stmt::Continue { span, .. }
        | V2Stmt::Return { span, .. }
        | V2Stmt::ReturnError { span, .. }
        | V2Stmt::Expr { span, .. }
        | V2Stmt::RawAir { span, .. }
        | V2Stmt::LetUninit { span, .. } => *span,
    }
}

fn has_comment(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        if in_str {
            if b[i] == b'\\' {
                i += 2;
                continue;
            }
            if b[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"//") || b[i..].starts_with(b"/*") {
            return true;
        }
        i += 1;
    }
    false
}

/// If `cond` compares `temp[k]` against an expression not reading `temp[k]` (possibly negated
/// `!(...)` or at the head of a `&&` / `||` chain whose rest does not read `temp[k]`), returns
/// the `V2Expr` node of `temp[k]` to substitute.
fn find_cond_temp_use(cond: &V2Expr, k: u8) -> Option<&V2Expr> {
    let bit = 1u8 << k;
    match cond {
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => find_cond_temp_use(inner, k),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } if expr_temp_read_mask(rhs) & bit == 0 => find_cond_temp_use(lhs, k),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::Eq | V2BinOp::Ne | V2BinOp::Lt | V2BinOp::Le | V2BinOp::Gt | V2BinOp::Ge,
            rhs,
            ..
        } => {
            if bare_temp_index(lhs) == Some(k) && expr_temp_read_mask(rhs) & bit == 0 {
                Some(lhs.as_ref())
            } else if bare_temp_index(rhs) == Some(k) && expr_temp_read_mask(lhs) & bit == 0 {
                Some(rhs.as_ref())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// If `e` is `temp[k]` with `0 <= k < 8`, returns `Some(k as u8)`.
fn bare_temp_index(e: &V2Expr) -> Option<u8> {
    if let V2Expr::Index { base, index, .. } = e
        && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp")
        && let V2Expr::Int(_, k) = index.as_ref()
        && (0..8).contains(k)
    {
        u8::try_from(*k).ok()
    } else {
        None
    }
}

/// If `e` is `param[k]` with `0 <= k < 8`, returns `Some(k as u8)`.
fn bare_param_index(e: &V2Expr) -> Option<u8> {
    if let V2Expr::Index { base, index, .. } = e
        && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "param")
        && let V2Expr::Int(_, k) = index.as_ref()
        && (0..8).contains(k)
    {
        u8::try_from(*k).ok()
    } else {
        None
    }
}

/// Builtins whose VM primitive does NOT implicitly read `temp[0..8]` (only reads whatever
/// explicitly appears in their AST arguments). Builtins that may read caller temps in some modes
/// (`create_object`, `set_headline`, `find_best_object`, `reach`, `dialog`, `distance_to`) are
/// intentionally excluded so liveness stays conservative without relying solely on verifier
/// rejection.
fn is_temp_independent_builtin(name: &str) -> bool {
    matches!(
        name,
        "sleep"
            | "idle"
            | "animate"
            | "play_sound"
            | "stop_all_sounds"
            | "change_suit"
            | "refresh"
            | "set_motive_change"
            | "clear_motive_changes"
            | "route_to"
            | "snap"
            | "go_to_relative"
            | "special_effect"
            | "action_label"
            | "show_string"
            | "push_interaction"
            | "remove_object"
            | "destroy_self"
            | "find_location"
            | "set_to_next"
            | "look_towards"
            | "grab"
            | "drop"
            | "burn"
            | "breakpoint"
            | "notify_out_of_idle"
            | "lock"
            | "unlock"
            | "set_graphic"
            | "relationship"
            | "old_relationship"
            | "alter_budget"
            | "random"
            | "inc_lt"
            | "dec_gt"
            | "Some"
            | "test_sim_interacting_with"
            | "verify_object_id"
            | "is_type"
            | "has_bit"
            | "set_bit"
            | "clear_bit"
            | "set"
            | "clear"
            | "set_all"
            | "clear_all"
            | "contains"
            | "contains_all"
            | "contains_any"
            | "intersects"
            | "is_empty"
    )
}

/// Whether a compile-time noun builder chain's VM primitive does NOT implicitly read `temp[0..8]`.
fn is_temp_independent_builder(noun: &str) -> bool {
    matches!(
        noun,
        "Anim"
            | "Route"
            | "Snap"
            | "GoToRelative"
            | "Rel"
            | "PlaySound"
            | "SetToNext"
            | "PushInteraction"
            | "SpecialEffect"
            | "ChangeSuit"
            | "FindLocation"
            | "Breakpoint"
    )
}

/// Bitmask of `temp[0..8]` read anywhere inside `e` (conservative: sets all 8 bits on dynamic
/// `temp[idx]` or non-builtin calls).
fn expr_temp_read_mask(e: &V2Expr) -> u8 {
    match e {
        V2Expr::Index { base, index, .. } => {
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp") {
                if let V2Expr::Int(_, k) = index.as_ref()
                    && (0..8).contains(k)
                {
                    return 1u8 << (*k as u8);
                }
                return 0xFF;
            }
            expr_temp_read_mask(base) | expr_temp_read_mask(index)
        }
        V2Expr::Field { base, .. } => expr_temp_read_mask(base),
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => expr_temp_read_mask(inner),
        V2Expr::Binary { lhs, rhs, .. } => expr_temp_read_mask(lhs) | expr_temp_read_mask(rhs),
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
            .iter()
            .fold(0u8, |acc, it| acc | expr_temp_read_mask(it)),
        V2Expr::Call { callee, args, .. } => {
            if let V2Expr::Ident(_, fname) = callee.as_ref()
                && is_temp_independent_builtin(fname)
            {
                return args
                    .iter()
                    .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
            }
            0xFF
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                if is_temp_independent_builder(chain.noun) {
                    let mut mask = chain
                        .ctor_args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
                    for &(_, margs, _, _) in &chain.modifiers {
                        mask = margs
                            .iter()
                            .fold(mask, |acc, a| acc | expr_temp_read_mask(&a.value));
                    }
                    mask = chain
                        .terminal_args
                        .iter()
                        .fold(mask, |acc, a| acc | expr_temp_read_mask(&a.value));
                    return mask;
                }
                return 0xFF;
            }
            if is_temp_independent_builtin(method) {
                return expr_temp_read_mask(receiver)
                    | args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask(&a.value));
            }
            0xFF
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_temp_read_mask(cond)
                | expr_temp_read_mask(then_value)
                | expr_temp_read_mask(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => arms.iter().fold(expr_temp_read_mask(scrutinee), |acc, a| {
            acc | expr_temp_read_mask(&a.value)
        }),
        V2Expr::Block { .. } | V2Expr::Closure { .. } => 0xFF,
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => 0,
    }
}

/// Whether `e` might evaluate to a compile-time constant integer (so a positional call with ONLY
/// such arguments packs into literal call bytes instead of `temp[k] := ...; call(temps);`).
fn may_pack_as_literal(
    e: &V2Expr,
    const_names: &BTreeSet<String>,
    bcon_mods: &BTreeSet<String>,
) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => may_pack_as_literal(inner, const_names, bcon_mods),
        V2Expr::Ident(_, name) => const_names.contains(name),
        V2Expr::Path(_, segs) => segs.len() == 2 && bcon_mods.contains(&segs[0]),
        _ => false,
    }
}

/// Collects constant names and private `#[bcon] mod` names in the file.
fn collect_const_and_bcon_names(file: &V2File) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut consts = BTreeSet::new();
    let mut bcons = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                consts.insert(c.name.clone());
            }
            V2Item::Object(obj) => {
                for m in &obj.members {
                    match m {
                        ObjectMember::Const(c) => {
                            consts.insert(c.name.clone());
                        }
                        ObjectMember::Bcon(b) => {
                            bcons.insert(b.name.clone());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (consts, bcons)
}

/// Walks every statement slice in the file (every object tree, lifecycle hook, interaction, etc.).
fn for_each_stmt_list<'a>(file: &'a V2File, mut f: impl FnMut(&'a [V2Stmt])) {
    fn walk<'a>(stmts: &'a [V2Stmt], f: &mut impl FnMut(&'a [V2Stmt])) {
        f(stmts);
        for s in stmts {
            match s {
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(then_body, f);
                    walk(else_body, f);
                }
                V2Stmt::LetSome { else_body, .. } => walk(else_body, f),
                V2Stmt::While { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::WithLock { body, .. }
                | V2Stmt::Defer { body, .. } => walk(body, f),
                V2Stmt::Expr { expr, .. } => {
                    for b in crate::v2::specialize::closure_bodies(expr) {
                        walk(b, f);
                    }
                }
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    walk(body, f);
                    if let Some(eb) = else_body {
                        walk(eb, f);
                    }
                }
                V2Stmt::Match { arms, .. } => {
                    for a in arms {
                        walk(&a.body, f);
                    }
                }
                _ => {}
            }
        }
    }
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                match m {
                    ObjectMember::Tree(t) => walk(&t.body, &mut f),
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            walk(&h.body, &mut f);
                        }
                    }
                    ObjectMember::Fn(func) => walk(&func.body, &mut f),
                    ObjectMember::Interaction(it) => {
                        if let Some(g) = &it.guard
                            && let GuardBody::Block(stmts) = &g.kind
                        {
                            walk(stmts, &mut f);
                        }
                        walk(&it.run_body, &mut f);
                    }
                    ObjectMember::Functional(fun) => walk(&fun.body, &mut f),
                    _ => {}
                }
            }
        }
    }
}

/// Extracts the single head call expression of a statement where prepending temp staging BEFORE the
/// statement runs identically to staging inside the call (NEVER `while` conditions!).
fn head_call_expr(stmt: &V2Stmt) -> Option<&V2Expr> {
    fn unwrap_call(e: &V2Expr) -> Option<&V2Expr> {
        match e {
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => Some(e),
            V2Expr::Try { inner, .. } => unwrap_call(inner),
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => unwrap_call(inner),
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                ..
            } => unwrap_call(lhs),
            _ => None,
        }
    }
    match stmt {
        V2Stmt::Expr { expr, .. } => unwrap_call(expr),
        V2Stmt::Let { name, init, .. } if name == "_" => unwrap_call(init),
        V2Stmt::If { cond, .. } => unwrap_call(cond),
        V2Stmt::Return {
            value: Some(val), ..
        } => unwrap_call(val),
        _ => None,
    }
}

/// Evaluates a tiny constant integer expression (`123`, `-5`, `0x10`) for `manage_inventory` op/flags.
fn eval_lit_i64(e: &V2Expr) -> Option<i64> {
    match e {
        V2Expr::Int(_, v) => Some(*v),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => eval_lit_i64(inner).map(|v| -v),
        _ => None,
    }
}

/// Collects the maximal contiguous temp-assignment prefix ending immediately before `stmts[call_idx]`
/// such that all temp indices are distinct and no later RHS reads an earlier-written temp in the
/// prefix. Returned in statement order `(stmt_idx, temp_k, rhs_text, rhs_expr)`.
fn trailing_temp_prefix<'a>(
    idx: &SourceIndex,
    stmts: &'a [V2Stmt],
    call_idx: usize,
) -> Vec<(usize, u8, String, &'a V2Expr)> {
    let mut rev: Vec<(usize, u8, String, &'a V2Expr)> = Vec::new();
    let mut seen_mask = 0u8;
    let mut j = call_idx;
    while j > 0 && rev.len() < 8 {
        j -= 1;
        let Some((k, rhs_text, _)) = idx.temp_set(&stmts[j]) else {
            break;
        };
        let V2Stmt::Assign { value, .. } = &stmts[j] else {
            break;
        };
        if seen_mask & (1u8 << k) != 0 {
            break;
        }
        // Check that no LATER statement already in `rev` reads `temp[k]`.
        if rev
            .iter()
            .any(|(_, _, _, later_expr)| expr_temp_read_mask(later_expr) & (1u8 << k) != 0)
        {
            break;
        }
        seen_mask |= 1u8 << k;
        rev.push((j, k, rhs_text, value));
    }
    rev.reverse();
    rev
}

/// Filters out overlapping rewrites (keeping earlier non-overlapping ones).
fn non_overlapping(mut rewrites: Vec<TextRewrite>) -> Vec<TextRewrite> {
    rewrites.retain(|r| r.range.start <= r.range.end);
    rewrites.sort_by_key(|r| (r.range.start, r.range.end));
    let mut out: Vec<TextRewrite> = Vec::with_capacity(rewrites.len());
    for r in rewrites {
        if let Some(prev) = out.last()
            && (r.range.start < prev.range.end
                || (prev.range.is_empty() && r.range.start == prev.range.start))
        {
            continue;
        }
        out.push(r);
    }
    out
}

// ============================================================================
// Pass 1A: Builtin temp-arg folding (run_tree_by_name, generic_call, manage_inventory)
// ============================================================================

/// Finds byte-identical builtin temp-arg folding rewrites (`run_tree_by_name(..., args: [...])`,
/// `generic_call(routine, args: [...])`, `manage_inventory(..., owner:/count:/index:/neighbor:)`).
#[cfg(test)]
pub(super) fn builtin_temp_arg_rewrites(text: &str) -> Vec<TextRewrite> {
    builtin_temp_arg_rewrites_with_cache(text, &mut ZeroTempCache::default())
}

pub(super) fn builtin_temp_arg_rewrites_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 1..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let prefix = trailing_temp_prefix(idx, stmts, call_idx);
            if prefix.is_empty() {
                continue;
            }
            if let V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } = call_expr
                && type_args.is_empty()
                && matches!(callee.as_ref(), V2Expr::Ident(_, fname) if fname == "generic_call")
                && args.len() == 1
                && let Some((lparen, rparen)) = idx.call_parens(*span)
                && let Some(rparen_start) = idx.tok_start(rparen)
                && let Some(lparen_end) = idx.tok_end(lparen)
                && rparen_start >= lparen_end
            {
                let mut best_start = None;
                for start in 0..prefix.len() {
                    let slice = &prefix[start..];
                    if slice
                        .iter()
                        .enumerate()
                        .all(|(pos, (_, k, _, _))| usize::from(*k) == pos)
                    {
                        best_start = Some(start);
                        break;
                    }
                }
                let Some(start) = best_start else {
                    continue;
                };
                let matched = &prefix[start..];
                let Some(del_range) =
                    idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                else {
                    continue;
                };
                let Some(call_stmt_range) = idx.stmt_range(&stmts[call_idx]) else {
                    continue;
                };
                if has_comment(&text[del_range.start..call_stmt_range.end]) {
                    continue;
                }
                let arg_list: Vec<&str> =
                    matched.iter().map(|(_, _, rhs, _)| rhs.as_str()).collect();
                let mut new_text = text[del_range.end..rparen_start].to_owned();
                new_text.push_str(&format!(", [{}]", arg_list.join(", ")));
                out.push(TextRewrite {
                    range: del_range.start..rparen_start,
                    text: new_text,
                });
                continue;
            }
            let Some(chain) = crate::v2::lower::extract_builder_chain(call_expr) else {
                continue;
            };
            let Some(dot_start) = idx.method_dot_start(chain.terminal_span) else {
                continue;
            };
            match (chain.noun, chain.terminal) {
                ("RunTreeByName", "run") => {
                    if chain.modifiers.iter().any(|&(m, _, _, _)| m == "args") {
                        continue;
                    }
                    let mut best_start = None;
                    for start in 0..prefix.len() {
                        let slice = &prefix[start..];
                        if slice
                            .iter()
                            .enumerate()
                            .all(|(pos, (_, k, _, _))| usize::from(*k) == pos)
                        {
                            best_start = Some(start);
                            break;
                        }
                    }
                    let Some(start) = best_start else {
                        continue;
                    };
                    let matched = &prefix[start..];
                    let Some(del_range) =
                        idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                    else {
                        continue;
                    };
                    let Some(call_stmt_range) = idx.stmt_range(&stmts[call_idx]) else {
                        continue;
                    };
                    if has_comment(&text[del_range.start..call_stmt_range.end])
                        || dot_start < del_range.end
                    {
                        continue;
                    }
                    let arg_list: Vec<&str> =
                        matched.iter().map(|(_, _, rhs, _)| rhs.as_str()).collect();
                    let mut new_text = text[del_range.end..dot_start].to_owned();
                    new_text.push_str(&format!(".args([{}])", arg_list.join(", ")));
                    out.push(TextRewrite {
                        range: del_range.start..dot_start,
                        text: new_text,
                    });
                }
                ("Inventory", "run") => {
                    if chain
                        .modifiers
                        .iter()
                        .any(|&(m, _, _, _)| matches!(m, "owner" | "count" | "index" | "neighbor"))
                    {
                        continue;
                    }
                    let op = match chain.ctor {
                        "count" => 0,
                        "add" => 1,
                        "remove" => 2,
                        "clear" => 3,
                        "get_by_index" => 4,
                        "add_token" => 5,
                        "remove_token" => 6,
                        "new" | "op" => match chain.ctor_args.first().map(|a| &a.value) {
                            Some(V2Expr::Path(_, segs))
                                if segs.len() == 2 && segs[0] == "InventoryOp" =>
                            {
                                match segs[1].as_str() {
                                    "Count" => 0,
                                    "Add" => 1,
                                    "Remove" => 2,
                                    "Clear" => 3,
                                    "GetByIndex" => 4,
                                    "AddToken" => 5,
                                    "RemoveToken" => 6,
                                    _ => continue,
                                }
                            }
                            Some(v) => eval_lit_i64(v).unwrap_or(0),
                            None => 0,
                        },
                        _ => continue,
                    };
                    let flags = chain
                        .modifiers
                        .iter()
                        .find(|&&(m, _, _, _)| m == "flags")
                        .and_then(|&(_, margs, _, _)| margs.first())
                        .and_then(|a| eval_lit_i64(&a.value))
                        .unwrap_or(0);
                    let mut slot_names: BTreeMap<u8, &'static str> = BTreeMap::new();
                    let mut ambiguous: BTreeSet<u8> = BTreeSet::new();
                    let mut add_slot = |t: u8, name: &'static str| {
                        if slot_names.insert(t, name).is_some() {
                            ambiguous.insert(t);
                        }
                    };
                    if flags & 0x2000 != 0 {
                        add_slot(4, "owner");
                    }
                    if (0..=2).contains(&op) && flags & 0x0002 != 0 {
                        add_slot(((flags >> 2) & 3) as u8, "count");
                    }
                    if op == 2 || op == 4 {
                        add_slot(((flags >> 8) & 3) as u8, "index");
                    }
                    if op == 5 || op == 6 {
                        add_slot(0, "neighbor");
                    }
                    for t in ambiguous {
                        slot_names.remove(&t);
                    }
                    if slot_names.is_empty() {
                        continue;
                    }
                    let mut start = prefix.len();
                    while start > 0 && slot_names.contains_key(&prefix[start - 1].1) {
                        start -= 1;
                    }
                    if start == prefix.len() {
                        continue;
                    }
                    let matched = &prefix[start..];
                    let Some(del_range) =
                        idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
                    else {
                        continue;
                    };
                    if dot_start < del_range.end {
                        continue;
                    }
                    let mut new_text = text[del_range.end..dot_start].to_owned();
                    for (_, k, rhs, _) in matched {
                        new_text.push_str(&format!(".{}({rhs})", slot_names[k]));
                    }
                    out.push(TextRewrite {
                        range: del_range.start..dot_start,
                        text: new_text,
                    });
                }
                _ => {}
            }
        }
    });
    non_overlapping(out)
}

// ============================================================================
// Pass 1B-i: Call-site arg folding for ALREADY-parameterized calls `f(temps)`
// ============================================================================

/// Target of a call expression (for matching call sites to declarations).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum CallKey {
    Extern { module: String, name: String },
    Private(String),
}

fn classify_call<'a>(
    e: &'a V2Expr,
    private_names: &BTreeSet<String>,
) -> Option<(CallKey, Span, &'a [CallArg], bool)> {
    match e {
        V2Expr::Call {
            span,
            callee,
            type_args,
            args,
        } if type_args.is_empty() => match callee.as_ref() {
            V2Expr::Path(_, segs) if segs.len() == 2 => Some((
                CallKey::Extern {
                    module: segs[0].clone(),
                    name: segs[1].clone(),
                },
                *span,
                args.as_slice(),
                false,
            )),
            V2Expr::Ident(_, name) if private_names.contains(name) => Some((
                CallKey::Private(name.clone()),
                *span,
                args.as_slice(),
                false,
            )),
            _ => None,
        },
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            type_args,
            args,
        } if type_args.is_empty()
            && matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self" || r == "stack_obj")
            && private_names.contains(method) =>
        {
            Some((
                CallKey::Private(method.clone()),
                *span,
                args.as_slice(),
                true,
            ))
        }
        _ => None,
    }
}

/// Checks whether a call's argument list is a bare `(temps)` or `(sim, temps)` pass-through.
/// Returns `Some(has_sim_prefix)` if so.
fn is_temps_call_args(args: &[CallArg]) -> Option<bool> {
    match args {
        [a] if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") => Some(false),
        [s, a]
            if matches!(&s.value, V2Expr::Ident(_, w) if w == "sim")
                && matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// Checks whether a call's argument list is empty `()` or `(sim)`.
/// Returns `Some(has_sim_prefix)` if so.
fn is_zero_arg_call(args: &[CallArg]) -> Option<bool> {
    match args {
        [] => Some(false),
        [s] if matches!(&s.value, V2Expr::Ident(_, w) if w == "sim") => Some(true),
        _ => None,
    }
}

/// Collects all private standalone `#[bhav]` tree declarations in the object.
fn collect_private_trees(file: &V2File) -> Vec<&TreeMemberDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                if let ObjectMember::Tree(t) = m {
                    out.push(t);
                }
            }
        }
    }
    out
}

/// Collects all `extern mod` blocks in the file.
fn collect_extern_mods(file: &V2File) -> Vec<&ExternModDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::ExternMod(em) => out.push(em),
            V2Item::Object(obj) => {
                for m in &obj.members {
                    if let ObjectMember::ExternMod(em) = m {
                        out.push(em);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Collects all declared callables with their parameter slots (`Vec<AbiParamSlot>`).
fn collect_declared_params(
    file: &V2File,
    std_globals: &BTreeMap<&'static str, usize>,
) -> BTreeMap<CallKey, Vec<AbiParamSlot>> {
    let mut map = BTreeMap::new();
    let uses_std_globals = file
        .uses
        .iter()
        .any(|u| u.module_path == ["std", "globals"]);
    if uses_std_globals {
        for (&name, &arity) in std_globals {
            if arity > 0 {
                map.insert(
                    CallKey::Extern {
                        module: "globals".to_owned(),
                        name: name.to_owned(),
                    },
                    vec![AbiParamSlot::Positional; arity],
                );
            }
        }
    }
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            if !f.params.is_empty() {
                map.insert(
                    CallKey::Extern {
                        module: em.name.clone(),
                        name: f.name.clone(),
                    },
                    f.params.iter().map(|p| p.slot).collect(),
                );
            }
        }
    }
    for t in collect_private_trees(file) {
        if !t.params.is_empty() {
            map.insert(
                CallKey::Private(t.ident.clone()),
                t.params.iter().map(|p| p.slot).collect(),
            );
        }
    }
    map
}

/// Maps `AbiParamSlot` list to the exact expected temp slot indices `Vec<u8>`.
fn param_temp_slots(slots: &[AbiParamSlot]) -> Vec<u8> {
    let mut pos = 0u8;
    let mut out = Vec::with_capacity(slots.len());
    for &s in slots {
        match s {
            AbiParamSlot::Positional => {
                out.push(pos);
                pos += 1;
            }
            AbiParamSlot::Temp(k) => out.push(k),
        }
    }
    out
}

/// Folds `temp[k0] = e0; ...; callee([sim,] temps)` into `callee([sim,] e0, ...)` for callables
/// that ALREADY declare parameters, when lowering produces byte-identical temp staging.
pub(super) fn existing_param_call_arg_rewrites_with_cache(
    text: &str,
    std_globals: &BTreeMap<&'static str, usize>,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let (consts, bcons) = collect_const_and_bcon_names(file);
    let private_names: BTreeSet<String> = collect_private_trees(file)
        .into_iter()
        .map(|t| t.ident.clone())
        .collect();
    let declared = collect_declared_params(file, std_globals);
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 1..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((key, call_span, args, _is_method)) = classify_call(call_expr, &private_names)
            else {
                continue;
            };
            let Some(has_sim) = is_temps_call_args(args) else {
                continue;
            };
            let Some(slots) = declared.get(&key) else {
                continue;
            };
            let expected = param_temp_slots(slots);
            if expected.is_empty() {
                continue;
            }
            let prefix = trailing_temp_prefix(idx, stmts, call_idx);
            if prefix.len() < expected.len() {
                continue;
            }
            let matched = &prefix[prefix.len() - expected.len()..];
            if !matched
                .iter()
                .zip(&expected)
                .all(|((_, k, _, _), exp)| k == exp)
            {
                continue;
            }
            // If there are 1..=4 positional params and ALL positional args pack as literals,
            // calling `f(c0, ...)` would emit a literal call instead of `temp[k] := ...; call(temps)`,
            // changing BHAV bytes. Skip those in Stage 1 (Stage 2 handles dead ones in behavioral).
            let pos_indices: Vec<usize> = slots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| (*s == AbiParamSlot::Positional).then_some(i))
                .collect();
            if (1..=4).contains(&pos_indices.len())
                && pos_indices
                    .iter()
                    .all(|&i| may_pack_as_literal(matched[i].3, &consts, &bcons))
            {
                continue;
            }
            let Some(del_range) = idx.prefix_delete_range(&stmts[matched[0].0], &stmts[call_idx])
            else {
                continue;
            };
            let Some((lparen, rparen)) = idx.call_parens(call_span) else {
                continue;
            };
            let Some(lparen_end) = idx.tok_end(lparen) else {
                continue;
            };
            let Some(rparen_start) = idx.tok_start(rparen) else {
                continue;
            };
            let arg_text = matched
                .iter()
                .map(|(_, _, rhs, _)| rhs.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let new_args = if has_sim {
                format!("sim, {arg_text}")
            } else {
                arg_text
            };
            let mut combined = text[del_range.end..lparen_end].to_owned();
            combined.push_str(&new_args);
            out.push(TextRewrite {
                range: del_range.start..rparen_start,
                text: combined,
            });
        }
    });
    non_overlapping(out)
}

// ============================================================================
// Pass 1B-ii: `extern` 0-param fns -> `#[temp(k)]` params + call-site folding
// ============================================================================

/// Whether `e` stages into `temp[k]` with a single store even when `copy_staging` is active.
fn is_atomic_stage_expr(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(..) | V2Expr::Field { .. })
        }
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(..) | V2Expr::Field { .. })
                && matches!(index.as_ref(), V2Expr::Int(..) | V2Expr::Ident(..))
        }
        _ => false,
    }
}

/// Infers `#[temp(k)]` parameters for 0-param `extern` functions (`semi_globals::*`,
/// `more_globals::*`, local `globals::*`) and folds every matching call site (rewriting
/// non-matching call sites to `(temps)`). One rewrite group per `extern fn`.
pub(super) fn extern_temp_param_groups_with_cache(
    text: &str,
    atomic_only: bool,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let private_names: BTreeSet<String> = collect_private_trees(file)
        .into_iter()
        .map(|t| t.ident.clone())
        .collect();

    // Candidate extern fns whose declared frame width fits in 8 temps:
    // - 0-param extern fns (`fn f() -> bool;`), OR
    // - positional-only extern fns (`fn f(arg_0: i16, ...) -> bool;`) whose EVERY call site in the
    //   file uses `(temps)` (no inline-arg call sites), so converting them to `#[temp(k)]` folds
    //   all-literal, BCON, and subset-arity call sites byte-identically!
    let mut candidates: BTreeMap<CallKey, (Span, String, bool)> = BTreeMap::new();
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            let has_pos_only =
                !f.params.is_empty() && f.params.iter().all(|p| p.slot == AbiParamSlot::Positional);
            if !f.params.is_empty() && !has_pos_only {
                continue;
            }
            if matches!(f.frame, Some(ExternFrame::Args(n)) if n > 8) {
                continue;
            }
            candidates.insert(
                CallKey::Extern {
                    module: em.name.clone(),
                    name: f.name.clone(),
                },
                (f.span, f.name.clone(), has_pos_only),
            );
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }

    // Collect EVERY call expression to each candidate (including nested expressions, while conds,
    // etc.) so we rewrite EVERY call site consistently!
    struct SiteInfo {
        call_span: Span,
        prefix_items: Vec<(usize, u8, String, bool)>,
        call_stmt_start: Option<usize>,
        eligible_args: bool,
    }
    let mut sites: BTreeMap<CallKey, Vec<SiteInfo>> = BTreeMap::new();

    // First, walk statement lists to capture head calls with their trailing temp prefixes.
    let mut head_call_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
    for_each_stmt_list(file, |stmts| {
        for call_idx in 0..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((key, call_span, args, _)) = classify_call(call_expr, &private_names) else {
                continue;
            };
            let Some(&(_, _, has_pos_only)) = candidates.get(&key) else {
                continue;
            };
            head_call_spans.insert((call_span.line, call_span.column));
            let eligible_args = if has_pos_only {
                is_temps_call_args(args) == Some(false)
            } else {
                args.is_empty()
            };
            let call_stmt_start = idx.stmt_range(&stmts[call_idx]).map(|r| r.start);
            let prefix = if eligible_args && call_idx > 0 {
                trailing_temp_prefix(idx, stmts, call_idx)
                    .into_iter()
                    .filter_map(|(si, k, rhs, rhs_expr)| {
                        let start = idx.stmt_range(&stmts[si])?.start;
                        Some((start, k, rhs, is_atomic_stage_expr(rhs_expr)))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            sites.entry(key).or_default().push(SiteInfo {
                call_span,
                prefix_items: prefix,
                call_stmt_start,
                eligible_args,
            });
        }
    });

    // Also find any OTHER call expression to candidates (inside sub-expressions, `while` conds,
    // etc.) so they get `(temps)` instead of a compile error (or disqualify `has_pos_only` if
    // any call site passes inline args)!
    fn walk_expr_calls(
        e: &V2Expr,
        private_names: &BTreeSet<String>,
        candidates: &BTreeMap<CallKey, (Span, String, bool)>,
        head_spans: &BTreeSet<(usize, usize)>,
        sites: &mut BTreeMap<CallKey, Vec<SiteInfo>>,
    ) {
        if let Some((key, call_span, args, _)) = classify_call(e, private_names)
            && let Some(&(_, _, has_pos_only)) = candidates.get(&key)
            && !head_spans.contains(&(call_span.line, call_span.column))
        {
            let eligible_args = if has_pos_only {
                is_temps_call_args(args) == Some(false)
            } else {
                args.is_empty()
            };
            sites.entry(key).or_default().push(SiteInfo {
                call_span,
                prefix_items: Vec::new(),
                call_stmt_start: None,
                eligible_args,
            });
        }
        match e {
            V2Expr::Field { base, .. } => {
                walk_expr_calls(base, private_names, candidates, head_spans, sites);
            }
            V2Expr::Index { base, index, .. } => {
                walk_expr_calls(base, private_names, candidates, head_spans, sites);
                walk_expr_calls(index, private_names, candidates, head_spans, sites);
            }
            V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. } => {
                walk_expr_calls(inner, private_names, candidates, head_spans, sites);
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                walk_expr_calls(lhs, private_names, candidates, head_spans, sites);
                walk_expr_calls(rhs, private_names, candidates, head_spans, sites);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    walk_expr_calls(it, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                walk_expr_calls(callee, private_names, candidates, head_spans, sites);
                for a in args {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                walk_expr_calls(receiver, private_names, candidates, head_spans, sites);
                for a in args {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                walk_expr_calls(cond, private_names, candidates, head_spans, sites);
                walk_expr_calls(then_value, private_names, candidates, head_spans, sites);
                walk_expr_calls(else_value, private_names, candidates, head_spans, sites);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                walk_expr_calls(scrutinee, private_names, candidates, head_spans, sites);
                for a in arms {
                    walk_expr_calls(&a.value, private_names, candidates, head_spans, sites);
                }
            }
            _ => {}
        }
    }
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            for e in stmt_direct_exprs(s) {
                walk_expr_calls(e, &private_names, &candidates, &head_call_spans, &mut sites);
            }
        }
    });
    let mut groups = Vec::new();
    for (key, (decl_span, fn_name, _)) in candidates {
        let Some(call_sites) = sites.get(&key) else {
            continue;
        };
        if !call_sites.iter().all(|s| s.eligible_args) {
            continue;
        }
        // Score every candidate suffix tuple `ks` by total temp writes eliminated across sites.
        let mut tuple_scores: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
        for site in call_sites {
            if site.prefix_items.is_empty() {
                continue;
            }
            // Consider all trailing suffixes of this site's prefix.
            for start in 0..site.prefix_items.len() {
                let ks: Vec<u8> = site.prefix_items[start..]
                    .iter()
                    .map(|(_, k, _, _)| *k)
                    .collect();
                *tuple_scores.entry(ks.clone()).or_default() += ks.len();
            }
        }
        let Some((best_ks, best_score)) = tuple_scores
            .into_iter()
            .max_by_key(|(ks, score)| (*score, ks.len()))
        else {
            continue;
        };
        if best_score == 0 || best_ks.is_empty() {
            continue;
        }
        let Some((_, lparen, rparen)) = idx.fn_header_tokens(decl_span, &fn_name) else {
            continue;
        };
        let Some(lparen_end) = idx.tok_end(lparen) else {
            continue;
        };
        let Some(rparen_start) = idx.tok_start(rparen) else {
            continue;
        };
        let param_decl = best_ks
            .iter()
            .map(|k| format!("#[temp({k})] arg_{k}: i16"))
            .collect::<Vec<_>>()
            .join(", ");
        let build_group = |atomic_only: bool| -> Option<(Vec<TextRewrite>, usize, bool)> {
            let mut group = vec![TextRewrite {
                range: lparen_end..rparen_start,
                text: param_decl.clone(),
            }];
            let mut folded_count = 0usize;
            let mut had_non_atomic = false;
            for site in call_sites {
                let (clp, crp) = idx.call_parens(site.call_span)?;
                let clp_end = idx.tok_end(clp)?;
                let crp_start = idx.tok_start(crp)?;
                if site.prefix_items.len() >= best_ks.len()
                    && let Some(call_stmt_start) = site.call_stmt_start
                {
                    let suffix = &site.prefix_items[site.prefix_items.len() - best_ks.len()..];
                    let all_atomic = suffix.iter().all(|(_, _, _, atom)| *atom);
                    if suffix
                        .iter()
                        .zip(&best_ks)
                        .all(|((_, k, _, _), exp)| k == exp)
                        && !has_comment(&text[suffix[0].0..call_stmt_start])
                    {
                        if !all_atomic {
                            had_non_atomic = true;
                        }
                        if !atomic_only || all_atomic {
                            let arg_list = suffix
                                .iter()
                                .map(|(_, _, rhs, _)| rhs.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let mut combined = text[call_stmt_start..clp_end].to_owned();
                            combined.push_str(&arg_list);
                            group.push(TextRewrite {
                                range: suffix[0].0..crp_start,
                                text: combined,
                            });
                            folded_count += 1;
                            continue;
                        }
                    }
                }
                group.push(TextRewrite {
                    range: clp_end..crp_start,
                    text: "temps".to_owned(),
                });
            }
            Some((non_overlapping(group), folded_count, had_non_atomic))
        };
        if let Some((dedup, folded, had_non_atomic)) = build_group(atomic_only)
            && folded > 0
            && dedup.len() > 1
            && (!atomic_only || had_non_atomic)
        {
            groups.push(dedup);
        }
    }
    groups
}

/// Returns direct child expressions of a statement (non-recursive over nested statements).
fn stmt_direct_exprs(s: &V2Stmt) -> Vec<&V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => vec![init],
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::WithLock { lock_expr, .. } => vec![lock_expr],
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

// ============================================================================
// Pass 1C: Private standalone `#[bhav]` parameter inference (`args=1..=8` & read-only `#[temp(k)]`)
// ============================================================================

/// Scans a tree body for reads/writes of `temp[0..8]` and `param[0..8]`, plus raw block safety.
/// Also tracks `leading_temp_reads`: reads of `temp[k]` occurring at the top of the tree strictly
/// before any write, call, raw block, or control-flow clobber of `temp[k]` (so `option_alias`
/// aliases `#[temp(k)]` in place with 0 locals even if `temp[k]` is written later in the tree).
struct BodySlotUsage {
    temp_reads: [Vec<Span>; 8],
    leading_temp_reads: [Vec<Span>; 8],
    leading_stopped: u8,
    temp_written: u8,
    temp_in_raw: bool,
    param_reads: [Vec<Span>; 8],
    param_written: u8,
    param_in_raw: bool,
    has_sleep_or_animate: bool,
    has_temp_passthrough: bool,
}

impl BodySlotUsage {
    fn scan(body: &[V2Stmt]) -> Self {
        let mut u = Self {
            temp_reads: std::array::from_fn(|_| Vec::new()),
            leading_temp_reads: std::array::from_fn(|_| Vec::new()),
            leading_stopped: 0,
            temp_written: 0,
            temp_in_raw: false,
            param_reads: std::array::from_fn(|_| Vec::new()),
            param_written: 0,
            param_in_raw: false,
            has_sleep_or_animate: false,
            has_temp_passthrough: false,
        };
        u.walk_stmts(body, true);
        u
    }

    fn walk_stmts(&mut self, stmts: &[V2Stmt], top_level: bool) {
        for s in stmts {
            match s {
                V2Stmt::Let { init, .. } => self.walk_expr(init, top_level),
                V2Stmt::LetUninit { .. } => {}
                V2Stmt::LetSome {
                    init, else_body, ..
                } => {
                    self.walk_expr(init, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::IfLetSome {
                    init,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.walk_expr(init, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(then_body, false);
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::Assign {
                    target, op, value, ..
                } => {
                    // Evaluate RHS before target write so `temp[0] = temp[0] + 1` or `slot = temp[0]`
                    // records the read before marking `temp[k]` written.
                    self.walk_expr(value, top_level);
                    if let Some(k) = bare_temp_index(target) {
                        if *op != V2AssignOp::Set
                            && let V2Expr::Index { base, .. } = target
                        {
                            self.temp_reads[usize::from(k)].push(base.span());
                        }
                        self.temp_written |= 1u8 << k;
                        self.leading_stopped |= 1u8 << k;
                    } else if let Some(k) = bare_param_index(target) {
                        self.param_written |= 1u8 << k;
                    } else {
                        self.walk_expr(target, top_level);
                    }
                }
                V2Stmt::WithLock {
                    lock_expr, body, ..
                } => {
                    self.walk_expr(lock_expr, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                }
                V2Stmt::Defer { body, .. } | V2Stmt::Block { body, .. } => {
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                }
                V2Stmt::While { cond, body, .. } => {
                    self.leading_stopped = 0xFF;
                    self.walk_expr(cond, false);
                    self.walk_stmts(body, false);
                }
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                    if let Some(eb) = else_body {
                        self.walk_stmts(eb, false);
                    }
                }
                V2Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.walk_expr(cond, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(then_body, false);
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    self.walk_expr(scrutinee, top_level);
                    self.leading_stopped = 0xFF;
                    for a in arms {
                        self.walk_stmts(&a.body, false);
                    }
                }
                V2Stmt::Return { value: Some(v), .. } => {
                    self.walk_expr(v, top_level);
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::Return { value: None, .. } | V2Stmt::ReturnError { .. } => {
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::Expr { expr, .. } => {
                    self.walk_expr(expr, top_level);
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::RawAir { code, .. } => {
                    self.leading_stopped = 0xFF;
                    if code.contains("temp") {
                        self.temp_in_raw = true;
                    }
                    if code.contains("param") {
                        self.param_in_raw = true;
                    }
                    if code.contains("animate") || code.contains("sleep") || code.contains("idle") {
                        self.has_sleep_or_animate = true;
                    }
                }
                _ => {
                    self.leading_stopped = 0xFF;
                }
            }
        }
    }

    fn mark_write_target(&mut self, e: &V2Expr) {
        if let Some(k) = bare_temp_index(e) {
            self.temp_written |= 1u8 << k;
            self.leading_stopped |= 1u8 << k;
        } else if let Some(k) = bare_param_index(e) {
            self.param_written |= 1u8 << k;
        } else {
            self.walk_expr(e, false);
        }
    }

    fn walk_expr(&mut self, e: &V2Expr, top_level: bool) {
        if let Some(k) = bare_temp_index(e)
            && let V2Expr::Index { base, .. } = e
        {
            self.temp_reads[usize::from(k)].push(base.span());
            if top_level && (self.leading_stopped & (1u8 << k)) == 0 {
                self.leading_temp_reads[usize::from(k)].push(base.span());
            }
            return;
        }
        if let Some(k) = bare_param_index(e)
            && let V2Expr::Index { base, .. } = e
        {
            self.param_reads[usize::from(k)].push(base.span());
            return;
        }
        match e {
            V2Expr::Index { base, index, .. } => {
                if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp") {
                    self.temp_written = 0xFF;
                    self.leading_stopped = 0xFF;
                } else if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "param") {
                    self.param_written = 0xFF;
                } else {
                    self.walk_expr(base, top_level);
                }
                self.walk_expr(index, top_level);
            }
            V2Expr::MutRef { inner, .. } => self.mark_write_target(inner),
            V2Expr::Field { base, .. } => self.walk_expr(base, top_level),
            V2Expr::Deref { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. } => self.walk_expr(inner, top_level),
            V2Expr::Binary { lhs, rhs, .. } => {
                self.walk_expr(lhs, top_level);
                self.walk_expr(rhs, top_level);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    self.walk_expr(it, top_level);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    if fname == "generic_call" && args.len() < 2 {
                        self.has_temp_passthrough = true;
                    }
                    if matches!(
                        fname.as_str(),
                        "sleep"
                            | "idle"
                            | "animate"
                            | "restore_motive_tracked"
                            | "restore_two_motives_tracked"
                            | "repair_by_progress"
                    ) {
                        self.has_sleep_or_animate = true;
                    }
                }
                self.walk_expr(callee, false);
                for a in args {
                    if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") {
                        self.has_temp_passthrough = true;
                    }
                    self.walk_expr(&a.value, false);
                }
                self.leading_stopped = 0xFF;
            }
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                    if chain.noun == "Anim" {
                        self.has_sleep_or_animate = true;
                    }
                    if chain.noun == "RunTreeByName"
                        && !chain.modifiers.iter().any(|&(m, _, _, _)| m == "args")
                    {
                        self.has_temp_passthrough = true;
                    }
                    if chain.modifiers.iter().any(|&(m, _, _, _)| m == "param") {
                        self.param_written = 0xFF;
                    }
                }
                if matches!(
                    method.as_str(),
                    "set_bit" | "clear_bit" | "set" | "clear" | "set_all" | "clear_all"
                ) {
                    self.mark_write_target(receiver);
                } else {
                    self.walk_expr(receiver, top_level);
                }
                for a in args {
                    if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") {
                        self.has_temp_passthrough = true;
                    }
                    self.walk_expr(&a.value, top_level);
                }
                if !matches!(
                    method.as_str(),
                    "has_bit" | "contains" | "intersects" | "is_empty"
                ) {
                    self.leading_stopped = 0xFF;
                }
            }
            V2Expr::Closure { body, .. } => {
                self.leading_stopped = 0xFF;
                self.has_sleep_or_animate = true;
                self.walk_stmts(body, false);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.walk_expr(cond, top_level);
                self.walk_expr(then_value, false);
                self.walk_expr(else_value, false);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.walk_expr(scrutinee, top_level);
                for a in arms {
                    self.walk_expr(&a.value, false);
                }
            }
            _ => {}
        }
    }
}

/// Infers read-only `#[temp(k)]` parameters (and `args = 1..=8` positional parameters) on private
/// standalone `#[bhav]` trees and folds matching call sites. One rewrite group per private tree.
/// When `atomic_only` is true, only folds call sites whose staged expressions are atomic
/// (`is_atomic_stage_expr`), leaving compound expressions as `(temps)` for Stage 2 behavioral
/// folding when callers use `copy_staging`.
pub(super) fn private_param_groups_with_cache(
    text: &str,
    atomic_only: bool,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let (consts, bcons) = collect_const_and_bcon_names(file);
    let trees = collect_private_trees(file);
    let private_names: BTreeSet<String> = trees.iter().map(|t| t.ident.clone()).collect();

    // Collect all call sites to private trees across the file.
    struct PrivSite<'a> {
        call_span: Span,
        args: &'a [CallArg],
        prefix_items: Vec<(usize, u8, String, &'a V2Expr)>,
        call_stmt_start: Option<usize>,
    }
    let mut sites: BTreeMap<String, Vec<PrivSite<'_>>> = BTreeMap::new();
    let mut head_spans: BTreeSet<(usize, usize)> = BTreeSet::new();

    for_each_stmt_list(file, |stmts| {
        for call_idx in 0..stmts.len() {
            let Some(call_expr) = head_call_expr(&stmts[call_idx]) else {
                continue;
            };
            let Some((CallKey::Private(name), call_span, args, _)) =
                classify_call(call_expr, &private_names)
            else {
                continue;
            };
            head_spans.insert((call_span.line, call_span.column));
            let call_stmt_start = idx.stmt_range(&stmts[call_idx]).map(|r| r.start);
            let prefix_items = if call_idx > 0 {
                trailing_temp_prefix(idx, stmts, call_idx)
                    .into_iter()
                    .filter_map(|(si, k, rhs, e)| {
                        let start = idx.stmt_range(&stmts[si])?.start;
                        Some((start, k, rhs, e))
                    })
                    .collect()
            } else {
                Vec::new()
            };
            sites.entry(name).or_default().push(PrivSite {
                call_span,
                args,
                prefix_items,
                call_stmt_start,
            });
        }
    });

    fn walk_other_priv_calls<'a>(
        e: &'a V2Expr,
        private_names: &BTreeSet<String>,
        head_spans: &BTreeSet<(usize, usize)>,
        sites: &mut BTreeMap<String, Vec<PrivSite<'a>>>,
    ) {
        if let Some((CallKey::Private(name), call_span, args, _)) = classify_call(e, private_names)
            && !head_spans.contains(&(call_span.line, call_span.column))
        {
            sites.entry(name).or_default().push(PrivSite {
                call_span,
                args,
                prefix_items: Vec::new(),
                call_stmt_start: None,
            });
        }
        match e {
            V2Expr::Field { base, .. } => {
                walk_other_priv_calls(base, private_names, head_spans, sites)
            }
            V2Expr::Index { base, index, .. } => {
                walk_other_priv_calls(base, private_names, head_spans, sites);
                walk_other_priv_calls(index, private_names, head_spans, sites);
            }
            V2Expr::Deref { inner, .. }
            | V2Expr::MutRef { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. } => {
                walk_other_priv_calls(inner, private_names, head_spans, sites)
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                walk_other_priv_calls(lhs, private_names, head_spans, sites);
                walk_other_priv_calls(rhs, private_names, head_spans, sites);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    walk_other_priv_calls(it, private_names, head_spans, sites);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                walk_other_priv_calls(callee, private_names, head_spans, sites);
                for a in args {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                walk_other_priv_calls(receiver, private_names, head_spans, sites);
                for a in args {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                walk_other_priv_calls(cond, private_names, head_spans, sites);
                walk_other_priv_calls(then_value, private_names, head_spans, sites);
                walk_other_priv_calls(else_value, private_names, head_spans, sites);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                walk_other_priv_calls(scrutinee, private_names, head_spans, sites);
                for a in arms {
                    walk_other_priv_calls(&a.value, private_names, head_spans, sites);
                }
            }
            _ => {}
        }
    }
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            for e in stmt_direct_exprs(s) {
                walk_other_priv_calls(e, &private_names, &head_spans, &mut sites);
            }
        }
    });

    // Also skip variant init/main trees (cannot take parameters).
    let mut variant_trees = BTreeSet::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                if let ObjectMember::Variant(v) = m {
                    if let Some((_, n)) = &v.init {
                        variant_trees.insert(n.clone());
                    }
                    if let Some((_, n)) = &v.main {
                        variant_trees.insert(n.clone());
                    }
                }
            }
        }
    }

    let mut groups = Vec::new();
    for t in trees {
        if variant_trees.contains(&t.ident) {
            continue;
        }
        if let Some(frame) = &t.frame
            && (frame.empty
                || frame.kind.is_some_and(|k| k != 0)
                || frame.args.is_some_and(|a| a > 8))
        {
            continue;
        }
        if t.body.is_empty() || t.body.iter().all(|s| matches!(s, V2Stmt::RawAir { .. })) {
            continue;
        }
        let existing_pos = t
            .params
            .iter()
            .filter(|p| p.slot == AbiParamSlot::Positional)
            .count();
        let existing_temp_mask = t.params.iter().fold(0u8, |acc, p| match p.slot {
            AbiParamSlot::Temp(k) if k < 8 => acc | (1u8 << k),
            _ => acc,
        });
        let frame_args = t
            .frame
            .as_ref()
            .and_then(|f| f.args)
            .map_or(existing_pos, usize::from);
        let usage = BodySlotUsage::scan(&t.body);
        let call_sites = sites.get(&t.ident).map(Vec::as_slice).unwrap_or(&[]);

        // Case A: `#[bhav(..., args = A)]` (`1..=8`) with `existing_pos == 0` AND at least one
        // call site with matching `temp[0..K]` prefix (`1 <= K <= A`, where `K` is the declared
        // param count — either `frame_args` or the highest actually used `param[i] + 1`).
        if existing_pos == 0 && (1..=8).contains(&frame_args) && t.params.is_empty() {
            let max_used = (0..frame_args)
                .rev()
                .find(|&i| {
                    !usage.param_reads[i].is_empty() || (usage.param_written & (1u8 << i)) != 0
                })
                .map_or(frame_args, |i| i + 1);
            let target_arity = [frame_args, max_used].into_iter().find(|&k| {
                k > 0
                    && call_sites.iter().any(|site| {
                        is_zero_arg_call(site.args).is_some() && site.prefix_items.len() >= k && {
                            let suffix = &site.prefix_items[site.prefix_items.len() - k..];
                            suffix
                                .iter()
                                .enumerate()
                                .all(|(pos, (_, tk, _, _))| usize::from(*tk) == pos)
                                && (k > 4
                                    || suffix.iter().any(|(_, _, _, e)| {
                                        !may_pack_as_literal(e, &consts, &bcons)
                                    }))
                        }
                    })
            });
            if let Some(decl_arity) = target_arity
                && let Some((_, lparen, rparen)) = idx.fn_header_tokens(t.span, &t.ident)
                && let (Some(lp_end), Some(rp_start)) = (idx.tok_end(lparen), idx.tok_start(rparen))
            {
                let mut avoid: BTreeSet<String> = consts.iter().chain(&bcons).cloned().collect();
                if let Some(body_open) = idx.find_depth0_lbrace(rparen + 1)
                    && let Some(&body_close) = idx.pairs.get(&body_open)
                    && let (Some(bs), Some(be)) =
                        (idx.tok_start(body_open), idx.tok_end(body_close))
                {
                    avoid.extend(idx.words_in_range(bs..be));
                }
                let mut group = Vec::new();
                let mut param_decls = Vec::new();
                for i in 0..decl_arity {
                    let can_name = !usage.param_in_raw
                        && (usage.param_written & (1u8 << i)) == 0
                        && !usage.param_reads[i].is_empty()
                        && !(i == 0 && usage.has_sleep_or_animate);
                    if can_name {
                        let pname = SourceIndex::fresh_name_avoiding(&format!("arg_{i}"), &avoid);
                        avoid.insert(pname.clone());
                        param_decls.push(format!("{pname}: i16"));
                        for &rspan in &usage.param_reads[i] {
                            if let Some(r) = idx.ident_index_range(rspan) {
                                group.push(TextRewrite {
                                    range: r,
                                    text: pname.clone(),
                                });
                            }
                        }
                    } else {
                        let pname = SourceIndex::fresh_name_avoiding(&format!("_arg_{i}"), &avoid);
                        avoid.insert(pname.clone());
                        param_decls.push(format!("{pname}: i16"));
                    }
                }
                let has_existing_header_params = !text[lp_end..rp_start].trim().is_empty();
                let sep = if has_existing_header_params { ", " } else { "" };
                group.push(TextRewrite {
                    range: rp_start..rp_start,
                    text: format!("{sep}{}", param_decls.join(", ")),
                });
                let mut ok = true;
                let mut folded_count = 0usize;
                let mut had_non_atomic = false;
                for site in call_sites {
                    let Some(has_sim) = is_zero_arg_call(site.args) else {
                        ok = false;
                        break;
                    };
                    let Some((clp, crp)) = idx.call_parens(site.call_span) else {
                        ok = false;
                        break;
                    };
                    let (Some(clp_end), Some(crp_start)) = (idx.tok_end(clp), idx.tok_start(crp))
                    else {
                        ok = false;
                        break;
                    };
                    if site.prefix_items.len() >= decl_arity
                        && let Some(call_stmt_start) = site.call_stmt_start
                    {
                        let suffix = &site.prefix_items[site.prefix_items.len() - decl_arity..];
                        let matches_order = suffix
                            .iter()
                            .enumerate()
                            .all(|(pos, (_, k, _, _))| usize::from(*k) == pos);
                        let stages_temps = decl_arity > 4
                            || suffix
                                .iter()
                                .any(|(_, _, _, e)| !may_pack_as_literal(e, &consts, &bcons));
                        if matches_order
                            && stages_temps
                            && !has_comment(&text[suffix[0].0..call_stmt_start])
                        {
                            let all_atomic =
                                suffix.iter().all(|(_, _, _, e)| is_atomic_stage_expr(e));
                            if !all_atomic {
                                had_non_atomic = true;
                            }
                            if !atomic_only || all_atomic {
                                let arg_text = suffix
                                    .iter()
                                    .map(|(_, _, rhs, _)| rhs.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let new_args = if has_sim {
                                    format!("sim, {arg_text}")
                                } else {
                                    arg_text
                                };
                                let mut combined = text[call_stmt_start..clp_end].to_owned();
                                combined.push_str(&new_args);
                                group.push(TextRewrite {
                                    range: suffix[0].0..crp_start,
                                    text: combined,
                                });
                                folded_count += 1;
                                continue;
                            }
                        }
                    }
                    let new_args = if has_sim { "sim, temps" } else { "temps" };
                    group.push(TextRewrite {
                        range: clp_end..crp_start,
                        text: new_args.to_owned(),
                    });
                }
                if ok && folded_count > 0 && (!atomic_only || had_non_atomic) {
                    groups.push(non_overlapping(group));
                    continue;
                }
            }
        }

        // Case B & Case C: `#[temp(k)]` parameters inferred ONLY when at least one direct call
        // site in the file stages `temp[k] = ...;` immediately before calling `t`:
        // - Case B (`t.params.is_empty()`): every call site is `()` / `(sim)`; allows slots `k`
        //   read as `temp[k]` (read-only / leading-read) OR `k < frame_args` read as `param[k]`.
        // - Case C (positional-only `t.params`, body does not reference param names): every call
        //   site is `(temps)` / `(sim, temps)` -> converts `(arg_0: i16, ...)` into
        //   `(#[temp(k)] _arg_k: i16, ...)` so all-literal, BCON, and subset-arity call sites
        //   fold byte-identically!
        let replace_pos_only = !t.params.is_empty()
            && existing_temp_mask == 0
            && t.params.iter().all(|p| p.slot == AbiParamSlot::Positional);
        if (!t.params.is_empty() && !replace_pos_only) || call_sites.is_empty() {
            continue;
        }
        let all_sites_match = if replace_pos_only {
            call_sites
                .iter()
                .all(|s| is_temps_call_args(s.args).is_some())
        } else {
            call_sites
                .iter()
                .all(|s| is_zero_arg_call(s.args).is_some())
        };
        if !all_sites_match {
            continue;
        }
        let Some((_, lparen, rparen)) = idx.fn_header_tokens(t.span, &t.ident) else {
            continue;
        };
        let (Some(lp_end), Some(rp_start)) = (idx.tok_end(lparen), idx.tok_start(rparen)) else {
            continue;
        };
        let mut body_words = BTreeSet::new();
        if let Some(body_open) = idx.find_depth0_lbrace(rparen + 1)
            && let Some(&body_close) = idx.pairs.get(&body_open)
            && let (Some(bs), Some(be)) = (idx.tok_start(body_open), idx.tok_end(body_close))
        {
            body_words = idx.words_in_range(bs..be);
        }
        if replace_pos_only && t.params.iter().any(|p| body_words.contains(&p.name)) {
            continue;
        }
        // Only consider slots `k` that `t`'s body actually reads as inputs (`temp[k]` or
        // `param[k]` for `k < frame_args`), so unrelated caller `temp[k] = ...;` statements before
        // a call to a temp-free helper are never misattributed as parameters.
        // Exception: when `t` is a temp-forwarding wrapper (`run_tree_by_name` / `generic_call`
        // without `args:` or a `temps`-forwarding call) and EVERY direct call site stages the
        // same non-empty trailing temp suffix `ks`, infer those pass-through `#[temp(k)]` slots.
        let mut eligible_mask = 0u8;
        let max_param = frame_args.min(8);
        for k in 0..8usize {
            let bit = 1u8 << (k as u8);
            let reads_param_k =
                k < max_param && (!usage.param_reads[k].is_empty() || usage.param_in_raw);
            let reads_temp_k = !usage.temp_in_raw
                && (((usage.temp_written & bit) == 0 && !usage.temp_reads[k].is_empty())
                    || !usage.leading_temp_reads[k].is_empty());
            if reads_param_k || reads_temp_k {
                eligible_mask |= bit;
            }
        }
        let ro_slots: Vec<u8> = if eligible_mask != 0 {
            // Score every candidate trailing suffix `ks` of caller-staged temps where every `k` is
            // in `eligible_mask`.
            let mut tuple_scores: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
            for site in call_sites {
                if site.prefix_items.is_empty() {
                    continue;
                }
                for start in 0..site.prefix_items.len() {
                    let suffix = &site.prefix_items[start..];
                    if suffix
                        .iter()
                        .all(|(_, k, _, _)| (eligible_mask & (1u8 << *k)) != 0)
                    {
                        let ks: Vec<u8> = suffix.iter().map(|(_, k, _, _)| *k).collect();
                        *tuple_scores.entry(ks.clone()).or_default() += ks.len();
                    }
                }
            }
            let Some((best_ks, best_score)) = tuple_scores
                .into_iter()
                .max_by_key(|(ks, score)| (*score, ks.len()))
            else {
                continue;
            };
            if best_score == 0 || best_ks.is_empty() {
                continue;
            }
            best_ks
        } else if usage.has_temp_passthrough
            && call_sites.iter().all(|s| !s.prefix_items.is_empty())
        {
            // Longest trailing temp-slot suffix shared by ALL call sites.
            let min_len = call_sites
                .iter()
                .map(|s| s.prefix_items.len())
                .min()
                .unwrap_or(0);
            let mut common_rev = Vec::new();
            for back in 1..=min_len {
                let first_k = call_sites[0].prefix_items[call_sites[0].prefix_items.len() - back].1;
                if call_sites
                    .iter()
                    .all(|s| s.prefix_items[s.prefix_items.len() - back].1 == first_k)
                {
                    common_rev.push(first_k);
                } else {
                    break;
                }
            }
            common_rev.reverse();
            if common_rev.is_empty() {
                continue;
            }
            common_rev
        } else {
            continue;
        };
        let mut avoid: BTreeSet<String> = consts.iter().chain(&bcons).cloned().collect();
        avoid.extend(body_words);
        let mut group = Vec::new();
        let mut param_decls = Vec::new();
        for &k in &ro_slots {
            let bit = 1u8 << k;
            let ku = usize::from(k);
            let spans: &[Span] = if usage.temp_in_raw {
                &[]
            } else if (usage.temp_written & bit) == 0 && !usage.temp_reads[ku].is_empty() {
                &usage.temp_reads[ku]
            } else if !usage.leading_temp_reads[ku].is_empty() {
                &usage.leading_temp_reads[ku]
            } else {
                &[]
            };
            let base_name = if spans.is_empty() {
                format!("_arg_{k}")
            } else {
                format!("t{k}")
            };
            let pname = SourceIndex::fresh_name_avoiding(&base_name, &avoid);
            avoid.insert(pname.clone());
            param_decls.push(format!("#[temp({k})] {pname}: i16"));
            for &rspan in spans {
                if let Some(r) = idx.ident_index_range(rspan) {
                    group.push(TextRewrite {
                        range: r,
                        text: pname.clone(),
                    });
                }
            }
        }
        if replace_pos_only {
            let Some(first_p) = t.params.first() else {
                continue;
            };
            let Some(first_start) = idx.span_offset(first_p.span) else {
                continue;
            };
            if first_start < lp_end || first_start > rp_start {
                continue;
            }
            group.push(TextRewrite {
                range: first_start..rp_start,
                text: param_decls.join(", "),
            });
        } else {
            let has_existing_header_params = !text[lp_end..rp_start].trim().is_empty();
            let sep = if has_existing_header_params { ", " } else { "" };
            group.push(TextRewrite {
                range: rp_start..rp_start,
                text: format!("{sep}{}", param_decls.join(", ")),
            });
        }

        let mut ok = true;
        let mut folded_count = 0usize;
        let mut had_non_atomic = false;
        for site in call_sites {
            let has_sim_opt = if replace_pos_only {
                is_temps_call_args(site.args)
            } else {
                is_zero_arg_call(site.args)
            };
            let Some(has_sim) = has_sim_opt else {
                ok = false;
                break;
            };
            let Some((clp, crp)) = idx.call_parens(site.call_span) else {
                ok = false;
                break;
            };
            let (Some(clp_end), Some(crp_start)) = (idx.tok_end(clp), idx.tok_start(crp)) else {
                ok = false;
                break;
            };
            if site.prefix_items.len() >= ro_slots.len()
                && let Some(call_stmt_start) = site.call_stmt_start
            {
                let suffix = &site.prefix_items[site.prefix_items.len() - ro_slots.len()..];
                if suffix
                    .iter()
                    .zip(&ro_slots)
                    .all(|((_, k, _, _), exp)| k == exp)
                    && !has_comment(&text[suffix[0].0..call_stmt_start])
                {
                    let all_atomic = suffix.iter().all(|(_, _, _, e)| is_atomic_stage_expr(e));
                    if !all_atomic {
                        had_non_atomic = true;
                    }
                    if !atomic_only || all_atomic {
                        let arg_text = suffix
                            .iter()
                            .map(|(_, _, rhs, _)| rhs.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let new_args = if has_sim {
                            format!("sim, {arg_text}")
                        } else {
                            arg_text
                        };
                        let mut combined = text[call_stmt_start..clp_end].to_owned();
                        combined.push_str(&new_args);
                        group.push(TextRewrite {
                            range: suffix[0].0..crp_start,
                            text: combined,
                        });
                        folded_count += 1;
                        continue;
                    }
                }
            }
            if !replace_pos_only {
                let new_args = if has_sim { "sim, temps" } else { "temps" };
                group.push(TextRewrite {
                    range: clp_end..crp_start,
                    text: new_args.to_owned(),
                });
            }
        }
        if !ok || folded_count == 0 || (atomic_only && !had_non_atomic) {
            continue;
        }
        groups.push(non_overlapping(group));
    }
    groups
}

// ============================================================================
// Pass 1D: Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16`
//          on private helpers & `extern` fns + call-site folding
// ============================================================================

/// Checks whether a statement slice writes `temp[ret_k]` anywhere (assign, compound assign,
/// `random_into`, or `relationship` read).
fn body_writes_temp_k(stmts: &[V2Stmt], ret_k: u8) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Assign { target, .. } => bare_temp_index(target) == Some(ret_k),
        V2Stmt::Expr { expr, .. } => {
            let call = match expr {
                V2Expr::Try { inner, .. } => inner.as_ref(),
                other => other,
            };
            if let V2Expr::Call { callee, args, .. } = call
                && matches!(callee.as_ref(), V2Expr::Ident(_, n) if matches!(n.as_str(), "random" | "distance_to"))
                && args.len() == 2
                && let V2Expr::MutRef { inner, .. } = &args[0].value
                && bare_temp_index(inner) == Some(ret_k)
            {
                return true;
            }
            if let Some(chain) = crate::v2::lower::extract_builder_chain(call)
                && matches!(
                    (chain.noun, chain.terminal),
                    ("Rel", "get" | "try_get") | ("Distance", "into")
                )
                && let [a] = chain.terminal_args
                && let V2Expr::MutRef { inner, .. } = &a.value
                && bare_temp_index(inner) == Some(ret_k)
            {
                return true;
            }
            crate::v2::specialize::closure_bodies(expr)
                .into_iter()
                .any(|b| body_writes_temp_k(b, ret_k))
        }
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => body_writes_temp_k(then_body, ret_k) || body_writes_temp_k(else_body, ret_k),
        V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. }
        | V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. } => body_writes_temp_k(body, ret_k),
        V2Stmt::LetSome { else_body, .. } => body_writes_temp_k(else_body, ret_k),
        V2Stmt::ForEach {
            body, else_body, ..
        } => {
            body_writes_temp_k(body, ret_k)
                || else_body
                    .as_ref()
                    .is_some_and(|eb| body_writes_temp_k(eb, ret_k))
        }
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_writes_temp_k(&a.body, ret_k)),
        _ => false,
    })
}

/// Checks whether a private tree's body returns a value in `temp[ret_k]` on EVERY `return true;`
/// (and fallthrough if reachable). Returns `Some((has_return_false, body_rewrites))`.
fn analyze_private_ret_temp_k(
    idx: &SourceIndex,
    body: &[V2Stmt],
    ret_k: u8,
    as_option: bool,
) -> Option<(bool, Vec<TextRewrite>)> {
    if !body_writes_temp_k(body, ret_k) {
        return None;
    }
    struct RetWalk<'a> {
        idx: &'a SourceIndex,
        ret_k: u8,
        as_option: bool,
        has_false: bool,
        has_value_ret: bool,
        rewrites: Vec<TextRewrite>,
    }

    impl RetWalk<'_> {
        fn walk(&mut self, stmts: &[V2Stmt], is_tail: bool) -> bool {
            for (i, s) in stmts.iter().enumerate() {
                let last = i + 1 == stmts.len();
                match s {
                    V2Stmt::Return {
                        value: Some(V2Expr::Bool(_, true)),
                        ..
                    } => {
                        let Some(ret_range) = self.idx.stmt_range(s) else {
                            return false;
                        };
                        self.has_value_ret = true;
                        if i > 0
                            && let Some((k, rhs, set_range)) = self.idx.temp_set(&stmts[i - 1])
                            && k == self.ret_k
                            && !has_comment(&self.idx.text[set_range.start..ret_range.end])
                        {
                            let rep = if self.as_option {
                                format!("return Some({rhs});")
                            } else {
                                format!("return {rhs};")
                            };
                            self.rewrites.push(TextRewrite {
                                range: set_range.start..ret_range.end,
                                text: rep,
                            });
                            return true;
                        }
                        let rep = if self.as_option {
                            format!("return Some(temp[{}]);", self.ret_k)
                        } else {
                            format!("return temp[{}];", self.ret_k)
                        };
                        self.rewrites.push(TextRewrite {
                            range: ret_range,
                            text: rep,
                        });
                        return true;
                    }
                    V2Stmt::Return {
                        value: Some(V2Expr::Bool(_, false)),
                        ..
                    } => {
                        if !self.as_option {
                            return false;
                        }
                        let Some(ret_range) = self.idx.stmt_range(s) else {
                            return false;
                        };
                        self.has_false = true;
                        self.rewrites.push(TextRewrite {
                            range: ret_range,
                            text: "return None;".to_owned(),
                        });
                        return true;
                    }
                    V2Stmt::Return { .. } => return false,
                    V2Stmt::ReturnError { .. } => return true,
                    V2Stmt::RawAir { .. } => return false,
                    V2Stmt::If {
                        then_body,
                        else_body,
                        ..
                    }
                    | V2Stmt::IfLetSome {
                        then_body,
                        else_body,
                        ..
                    } => {
                        let tail_branch = is_tail && last;
                        if !self.walk(then_body, tail_branch && !else_body.is_empty()) {
                            return false;
                        }
                        if !else_body.is_empty() && !self.walk(else_body, tail_branch) {
                            return false;
                        }
                    }
                    V2Stmt::LetSome { else_body, .. } => {
                        if !self.walk(else_body, false) {
                            return false;
                        }
                    }
                    V2Stmt::While { body, .. }
                    | V2Stmt::Block { body, .. }
                    | V2Stmt::WithLock { body, .. }
                    | V2Stmt::Defer { body, .. } => {
                        if !self.walk(body, false) {
                            return false;
                        }
                    }
                    V2Stmt::Expr { expr, .. } => {
                        for b in crate::v2::specialize::closure_bodies(expr) {
                            if !self.walk(b, false) {
                                return false;
                            }
                        }
                    }
                    V2Stmt::ForEach {
                        body, else_body, ..
                    } => {
                        if !self.walk(body, false) {
                            return false;
                        }
                        if let Some(eb) = else_body
                            && !self.walk(eb, false)
                        {
                            return false;
                        }
                    }
                    V2Stmt::Match { arms, .. } => {
                        for a in arms {
                            if !self.walk(&a.body, is_tail && last) {
                                return false;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if is_tail {
                let Some(last_stmt) = stmts.last() else {
                    return false;
                };
                if stmt_always_exits(last_stmt) {
                    return true;
                }
                let Some((k, rhs, set_range)) = self.idx.temp_set(last_stmt) else {
                    return false;
                };
                if k != self.ret_k {
                    return false;
                }
                self.has_value_ret = true;
                let rep = if self.as_option {
                    format!("return Some({rhs});")
                } else {
                    format!("return {rhs};")
                };
                self.rewrites.push(TextRewrite {
                    range: set_range,
                    text: rep,
                });
            }
            true
        }
    }

    let mut w = RetWalk {
        idx,
        ret_k,
        as_option,
        has_false: false,
        has_value_ret: false,
        rewrites: Vec::new(),
    };
    if w.walk(body, true) && w.has_value_ret {
        Some((w.has_false, w.rewrites))
    } else {
        None
    }
}

fn stmt_always_exits(s: &V2Stmt) -> bool {
    match s {
        V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => {
            !else_body.is_empty()
                && then_body.last().is_some_and(stmt_always_exits)
                && else_body.last().is_some_and(stmt_always_exits)
        }
        V2Stmt::Match { arms, .. } => {
            !arms.is_empty()
                && arms
                    .iter()
                    .all(|a| a.body.last().is_some_and(stmt_always_exits))
        }
        _ => false,
    }
}

/// Checks if a statement list uses a call's `temp[ret_k]` result immediately after a call site `call_idx`,
/// producing call-site rewrites:
/// - `f()?; dst = temp[ret_k];` -> `dst = f()?;`
/// - `f()?; if temp[ret_k] <op> rhs {` -> `if f()? <op> rhs {`
/// - `let _ = f(); dst = temp[ret_k];` (when `!is_option`) -> `dst = f();`
/// - `if f() { ... temp[ret_k] ... }` (when `is_option`) -> `if let Some(v) = f() { ... v ... }`
/// - `if !f() { <diverge> } ... temp[ret_k] ...` (when `is_option`) -> `let Some(v) = f() else { <diverge> }; ... v ...`
fn fold_value_call_site(
    idx: &SourceIndex,
    stmts: &[V2Stmt],
    call_idx: usize,
    ret_k: u8,
    is_option: bool,
    val_name: &str,
) -> Option<Vec<TextRewrite>> {
    let text = idx.text.as_str();
    let stmt = &stmts[call_idx];
    let stmt_range = idx.stmt_range(stmt)?;
    let ret_bit = 1u8 << ret_k;

    // Pattern 1: `call()?;` (or `let _ = call();` / bare `call();` when `!is_option`) followed by
    // `dst = temp[ret_k];` or `if temp[ret_k] <op> rhs {`
    let call_text_for_expr = match stmt {
        V2Stmt::Expr {
            expr: V2Expr::Try { .. },
            ..
        } if is_option => {
            let s = text[stmt_range.clone()].trim().strip_suffix(';')?.trim();
            Some(s.to_owned())
        }
        V2Stmt::Expr {
            expr: V2Expr::Call { .. } | V2Expr::MethodCall { .. },
            ..
        } if !is_option => {
            let s = text[stmt_range.clone()].trim().strip_suffix(';')?.trim();
            Some(s.to_owned())
        }
        V2Stmt::Let { name, .. } if name == "_" && !is_option => {
            let s = text[stmt_range.clone()]
                .trim()
                .strip_prefix("let _ =")?
                .trim()
                .strip_suffix(';')?
                .trim();
            Some(s.to_owned())
        }
        _ => None,
    };
    if let Some(call_txt) = call_text_for_expr
        && call_idx + 1 < stmts.len()
    {
        let next = &stmts[call_idx + 1];
        let next_range = idx.stmt_range(next)?;
        if !has_comment(&text[stmt_range.start..next_range.end]) {
            // 1a: `dst = temp[ret_k];` (or `dst += temp[ret_k];`, etc.)
            if let V2Stmt::Assign {
                target,
                value,
                pad4: None,
                ..
            } = next
                && bare_temp_index(value) == Some(ret_k)
                && bare_temp_index(target) != Some(ret_k)
                && expr_temp_read_mask(target) & ret_bit == 0
                && let Some(vr) = idx.index_expr_range(value)
            {
                let mut combined = text[next_range.start..vr.start].to_owned();
                combined.push_str(&call_txt);
                combined.push_str(&text[vr.end..next_range.end]);
                return Some(vec![TextRewrite {
                    range: stmt_range.start..next_range.end,
                    text: combined,
                }]);
            }
            // 1b: `if temp[ret_k] <op> rhs {` (or `!(...)` / `&&` / `||`)
            if let V2Stmt::If { cond, .. } = next
                && let Some(temp_node) = find_cond_temp_use(cond, ret_k)
                && let Some(tr) = idx.index_expr_range(temp_node)
                && let Some(lbrace) = idx.find_depth0_lbrace(idx.tok_at(stmt_span(next))?)
                && let Some(lb_end) = idx.tok_end(lbrace)
                && !has_comment(&text[stmt_range.start..lb_end])
            {
                let mut combined = text[next_range.start..tr.start].to_owned();
                combined.push_str(&call_txt);
                combined.push_str(&text[tr.end..lb_end]);
                return Some(vec![TextRewrite {
                    range: stmt_range.start..lb_end,
                    text: combined,
                }]);
            }
        }
    }

    // Pattern 2 (Option only): `if call(...) { ... temp[ret_k] ... }` -> `if let Some(val) = call(...) { ... val ... }`
    if is_option
        && let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = stmt
    {
        let if_tok = idx.tok_at(*span)?;
        let open_brace = idx.find_depth0_lbrace(if_tok)?;
        let close_brace = *idx.pairs.get(&open_brace)?;
        let open_start = idx.tok_start(open_brace)?;
        let if_start = idx.tok_start(if_tok)?;
        match cond {
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => {
                let reads = leading_temp_k_reads_in_tokens(idx, open_brace + 1, close_brace, ret_k);
                if !reads.is_empty() && !has_comment(&text[if_start..open_start]) {
                    let call_src = text[if_start + 2..open_start].trim();
                    let mut rws = vec![TextRewrite {
                        range: if_start..open_start,
                        text: format!("if let Some({val_name}) = {call_src} "),
                    }];
                    for r in reads {
                        rws.push(TextRewrite {
                            range: r,
                            text: val_name.to_owned(),
                        });
                    }
                    return Some(rws);
                }
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } if matches!(
                inner.as_ref(),
                V2Expr::Call { .. } | V2Expr::MethodCall { .. }
            ) && else_body.is_empty()
                && then_body.last().is_some_and(|s| {
                    matches!(
                        s,
                        V2Stmt::Return { .. }
                            | V2Stmt::ReturnError { .. }
                            | V2Stmt::Break { .. }
                            | V2Stmt::Continue { .. }
                    )
                }) =>
            {
                let close_end = idx.tok_end(close_brace)?;
                // Find the enclosing block's closing `}` to scan trailing reads of `temp[ret_k]`.
                let mut block_end_tok = close_brace + 1;
                let mut depth = 0usize;
                while block_end_tok < idx.tokens.len() {
                    match idx.tokens[block_end_tok].kind {
                        K::LBrace => depth += 1,
                        K::RBrace if depth == 0 => break,
                        K::RBrace => depth -= 1,
                        K::Eof => break,
                        _ => {}
                    }
                    block_end_tok += 1;
                }
                let reads =
                    leading_temp_k_reads_in_tokens(idx, close_brace + 1, block_end_tok, ret_k);
                if !reads.is_empty() && !has_comment(&text[if_start..open_start]) {
                    let cond_src = text[if_start + 2..open_start].trim();
                    let call_src = cond_src.strip_prefix('!')?.trim();
                    let mut rws = vec![
                        TextRewrite {
                            range: if_start..open_start,
                            text: format!("let Some({val_name}) = {call_src} else "),
                        },
                        TextRewrite {
                            range: close_end..close_end,
                            text: ";".to_owned(),
                        },
                    ];
                    for r in reads {
                        rws.push(TextRewrite {
                            range: r,
                            text: val_name.to_owned(),
                        });
                    }
                    return Some(rws);
                }
            }
            _ => {}
        }
    }
    None
}

/// Scans tokens `start..end` (within one block) for read-only `temp[ret_k]` occurrences up to
/// the first call, raw block, or write to any temp (matching `if_let_spellings`).
fn leading_temp_k_reads_in_tokens(
    idx: &SourceIndex,
    mut k: usize,
    end: usize,
    ret_k: u8,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    while k < end {
        match &idx.tokens[k].kind {
            K::LBrace => depth += 1,
            K::RBrace if depth == 0 => break,
            K::RBrace => depth -= 1,
            K::RawBlock(_) => break,
            K::Ident(_) if matches!(idx.tokens.get(k + 1).map(|t| &t.kind), Some(K::LParen)) => {
                break;
            }
            _ => {}
        }
        let is_temp = matches!(&idx.tokens[k].kind, K::Ident(w) if w == "temp")
            && matches!(idx.tokens.get(k + 1).map(|t| &t.kind), Some(K::LBracket))
            && matches!(idx.tokens.get(k + 2).map(|t| &t.kind), Some(K::Int(_)))
            && matches!(idx.tokens.get(k + 3).map(|t| &t.kind), Some(K::RBracket));
        if !is_temp {
            k += 1;
            continue;
        }
        let written = matches!(
            idx.tokens.get(k + 4).map(|t| &t.kind),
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
                    | K::Dot
            )
        ) || (k > 0
            && matches!(
                idx.tokens[k - 1].kind,
                K::Amp | K::Ident(_) if matches!(&idx.tokens[k - 1].kind, K::Amp)
                    || matches!(&idx.tokens[k - 1].kind, K::Ident(w) if w == "mut")
            ));
        if written {
            break;
        }
        if matches!(idx.tokens[k + 2].kind, K::Int(v) if v == i64::from(ret_k))
            && let (Some(a), Some(b)) = (idx.tok_start(k), idx.tok_end(k + 3))
        {
            out.push(a..b);
        }
        k += 4;
    }
    out
}

/// Lifts value-returning `#[ret(temp = k)] -> Option<i16>` / `-> i16` (`k in 0..8`) on private
/// standalone `#[bhav]` helpers and `extern` functions, folding call sites in the same group.
pub(super) fn value_return_groups_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let trees = collect_private_trees(file);
    let private_names: BTreeSet<String> = trees.iter().map(|t| t.ident.clone()).collect();
    let val_name = idx.fresh_name("val", &BTreeSet::new());

    // Track how each callable is used across the file (is it used in bool/try/return-bool position?).
    let mut used_as_bool_or_try: BTreeSet<CallKey> = BTreeSet::new();
    let mut used_in_return: BTreeSet<CallKey> = BTreeSet::new();
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            match s {
                V2Stmt::If { cond, .. } | V2Stmt::While { cond, .. } => {
                    if let Some(ce) = head_call_expr(&V2Stmt::If {
                        span: stmt_span(s),
                        cond: cond.clone(),
                        then_body: Vec::new(),
                        else_body: Vec::new(),
                    }) && let Some((key, _, _, _)) = classify_call(ce, &private_names)
                    {
                        used_as_bool_or_try.insert(key);
                    }
                }
                V2Stmt::Expr {
                    expr: V2Expr::Try { inner, .. },
                    ..
                } => {
                    if let Some((key, _, _, _)) = classify_call(inner, &private_names) {
                        used_as_bool_or_try.insert(key);
                    }
                }
                V2Stmt::Return {
                    value: Some(val), ..
                } => {
                    let inner = match val {
                        V2Expr::Unary {
                            op: V2UnaryOp::Not,
                            inner,
                            ..
                        } => inner.as_ref(),
                        other => other,
                    };
                    if let Some((key, _, _, _)) = classify_call(inner, &private_names) {
                        used_as_bool_or_try.insert(key.clone());
                        used_in_return.insert(key);
                    }
                }
                _ => {}
            }
        }
    });

    let mut groups = Vec::new();

    // Part 1: Private standalone `#[bhav]` helpers (check `ret_k = 0..8`, preferring `0`).
    for t in &trees {
        if !matches!(t.ret, ReturnAbi::Void | ReturnAbi::Bool) {
            continue;
        }
        if let Some(frame) = &t.frame
            && (frame.empty || frame.kind.is_some_and(|k| k != 0))
        {
            continue;
        }
        if t.body.is_empty() || t.body.iter().all(|s| matches!(s, V2Stmt::RawAir { .. })) {
            continue;
        }
        let key = CallKey::Private(t.ident.clone());
        if used_in_return.contains(&key) {
            continue;
        }
        let Some((fn_tok, _, rparen)) = idx.fn_header_tokens(t.span, &t.ident) else {
            continue;
        };
        let Some(fn_start) = idx.tok_start(fn_tok) else {
            continue;
        };
        let Some(rp_end) = idx.tok_end(rparen) else {
            continue;
        };
        let Some(body_open) = idx.find_depth0_lbrace(rparen + 1) else {
            continue;
        };
        let Some(body_open_start) = idx.tok_start(body_open) else {
            continue;
        };
        for ret_k in 0u8..8 {
            // Try `-> i16` first if never used as bool/`?`, else `-> Option<i16>`.
            let try_option = used_as_bool_or_try.contains(&key)
                || analyze_private_ret_temp_k(idx, &t.body, ret_k, false).is_none();
            let Some((_, body_rws)) = analyze_private_ret_temp_k(idx, &t.body, ret_k, try_option)
            else {
                continue;
            };
            // Only lift a private helper to `#[ret(temp = k)]` when at least one call site in the
            // file reads its `temp[k]` return value.
            let mut site_rws = Vec::new();
            for_each_stmt_list(file, |stmts| {
                for call_idx in 0..stmts.len() {
                    let Some(ce) = head_call_expr(&stmts[call_idx]) else {
                        continue;
                    };
                    if let Some((ck, _, _, _)) = classify_call(ce, &private_names)
                        && ck == key
                        && let Some(rws) =
                            fold_value_call_site(idx, stmts, call_idx, ret_k, try_option, &val_name)
                    {
                        site_rws.extend(rws);
                    }
                }
            });
            if site_rws.is_empty() {
                continue;
            }
            let ret_ty = if try_option { "Option<i16>" } else { "i16" };
            let mut group = vec![
                TextRewrite {
                    range: fn_start..fn_start,
                    text: format!("#[ret(temp = {ret_k})] "),
                },
                TextRewrite {
                    range: rp_end..body_open_start,
                    text: format!(" -> {ret_ty} "),
                },
            ];
            group.extend(body_rws);
            group.extend(site_rws);
            groups.push(non_overlapping(group));
            break;
        }
    }

    // Part 2: `extern` functions declared `-> bool;` whose call sites read `temp[k]`.
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            if f.ret != ReturnAbi::Bool {
                continue;
            }
            let key = CallKey::Extern {
                module: em.name.clone(),
                name: f.name.clone(),
            };
            if used_in_return.contains(&key) {
                continue;
            }
            let Some((fn_tok, _, rparen)) = idx.fn_header_tokens(f.span, &f.name) else {
                continue;
            };
            let Some(fn_start) = idx.tok_start(fn_tok) else {
                continue;
            };
            let Some(rp_end) = idx.tok_end(rparen) else {
                continue;
            };
            let Some(semi) = idx.find_stmt_semi(rparen + 1) else {
                continue;
            };
            let Some(semi_start) = idx.tok_start(semi) else {
                continue;
            };
            for ret_k in 0u8..8 {
                let mut site_rws = Vec::new();
                for_each_stmt_list(file, |stmts| {
                    for call_idx in 0..stmts.len() {
                        let Some(ce) = head_call_expr(&stmts[call_idx]) else {
                            continue;
                        };
                        if let Some((ck, _, _, _)) = classify_call(ce, &private_names)
                            && ck == key
                            && let Some(rws) =
                                fold_value_call_site(idx, stmts, call_idx, ret_k, true, &val_name)
                        {
                            site_rws.extend(rws);
                        }
                    }
                });
                if site_rws.is_empty() {
                    continue;
                }
                let mut group = vec![
                    TextRewrite {
                        range: fn_start..fn_start,
                        text: format!("#[ret(temp = {ret_k})] "),
                    },
                    TextRewrite {
                        range: rp_end..semi_start,
                        text: " -> Option<i16>".to_owned(),
                    },
                ];
                group.extend(site_rws);
                groups.push(non_overlapping(group));
                break;
            }
        }
    }

    groups
}

// ============================================================================
// Pass 1E: `distance_to` condition folding + `if/else` temp-assign expression folding
// ============================================================================

/// Folds:
/// 1. `temp[N] = distance_to(...); if temp[N] <op> rhs {` -> `if distance_to(...) <op> rhs {`
/// 2. `if cond { temp[k] = a; } else { temp[k] = b; }` -> `temp[k] = if cond { a } else { b };`
#[cfg(test)]
pub(super) fn distance_and_if_expr_rewrites(text: &str) -> Vec<TextRewrite> {
    distance_and_if_expr_rewrites_with_cache(text, &mut ZeroTempCache::default())
}

pub(super) fn distance_and_if_expr_rewrites_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for_each_stmt_list(file, |stmts| {
        for i in 0..stmts.len() {
            // 1E-i: `temp[N] = distance_to(...);` followed by `if temp[N] <op> rhs {`
            // (including `!(...)` and `&&`/`||`).
            if i + 1 < stmts.len()
                && let Some((k, rhs_text, set_range)) = idx.temp_set(&stmts[i])
                && rhs_text.starts_with("distance_to(")
                && let V2Stmt::If {
                    span: if_span,
                    cond,
                    ..
                } = &stmts[i + 1]
                && let Some(temp_node) = find_cond_temp_use(cond, k)
                && let Some(tr) = idx.index_expr_range(temp_node)
                && let Some(if_tok) = idx.tok_at(*if_span)
                && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                && let Some(if_start) = idx.tok_start(if_tok)
                && let Some(lb_end) = idx.tok_end(lbrace)
                && !has_comment(&text[set_range.start..lb_end])
            {
                let mut combined = text[if_start..tr.start].to_owned();
                combined.push_str(&rhs_text);
                combined.push_str(&text[tr.end..lb_end]);
                out.push(TextRewrite {
                    range: set_range.start..lb_end,
                    text: combined,
                });
                continue;
            }

            // 1E-ii: Multi-step compound arithmetic chain into `temp[k]`:
            // `temp[k] = a; temp[k] <op1>= b1; temp[k] <op2>= b2; ...`
            // -> `temp[k] = ((a <op1> b1) <op2> b2)...;` (byte-identical via `lower_arith_into_dest`!).
            if i + 1 < stmts.len()
                && let Some((k, a_text, set_range)) = idx.temp_set(&stmts[i])
                && !a_text.starts_with("if ")
                && !a_text.starts_with("match ")
                && !a_text.starts_with("distance_to(")
            {
                let mut expr_acc = a_text;
                let mut end_byte = set_range.end;
                let mut steps = 0usize;
                let mut j = i + 1;
                while j < stmts.len() {
                    let V2Stmt::Assign {
                        target,
                        op,
                        value,
                        pad4: None,
                        ..
                    } = &stmts[j]
                    else {
                        break;
                    };
                    if bare_temp_index(target) != Some(k)
                        || expr_temp_read_mask(value) & (1u8 << k) != 0
                    {
                        break;
                    }
                    let Some(bin_op) = (match op {
                        V2AssignOp::Add => Some("+"),
                        V2AssignOp::Sub => Some("-"),
                        V2AssignOp::Mul => Some("*"),
                        V2AssignOp::Div => Some("/"),
                        V2AssignOp::Mod => Some("%"),
                        V2AssignOp::BitAnd => Some("&"),
                        V2AssignOp::BitOr => Some("|"),
                        V2AssignOp::BitXor => Some("^"),
                        _ => None,
                    }) else {
                        break;
                    };
                    let Some(next_range) = idx.stmt_range(&stmts[j]) else {
                        break;
                    };
                    if has_comment(&text[set_range.start..next_range.end]) {
                        break;
                    }
                    let Some(mut ti) = idx.tok_at(stmt_span(&stmts[j])) else {
                        break;
                    };
                    let Some(semi) = idx.find_stmt_semi(ti) else {
                        break;
                    };
                    let mut op_tok = None;
                    while ti < semi {
                        if matches!(
                            idx.tokens[ti].kind,
                            K::PlusEq
                                | K::MinusEq
                                | K::StarEq
                                | K::SlashEq
                                | K::PercentEq
                                | K::AmpEq
                                | K::PipeEq
                                | K::CaretEq
                        ) {
                            op_tok = Some(ti);
                            break;
                        }
                        ti += 1;
                    }
                    let Some(ot) = op_tok else {
                        break;
                    };
                    let (Some(oe), Some(ss)) = (idx.tok_end(ot), idx.tok_start(semi)) else {
                        break;
                    };
                    let b_text = text[oe..ss].trim();
                    let a_wrapped = if expr_acc.contains(' ') {
                        format!("({expr_acc})")
                    } else {
                        expr_acc
                    };
                    let b_wrapped = if b_text.contains(' ') {
                        format!("({b_text})")
                    } else {
                        b_text.to_owned()
                    };
                    expr_acc = format!("{a_wrapped} {bin_op} {b_wrapped}");
                    end_byte = next_range.end;
                    steps += 1;
                    j += 1;
                }
                if steps > 0 {
                    out.push(TextRewrite {
                        range: set_range.start..end_byte,
                        text: format!("temp[{k}] = {expr_acc};"),
                    });
                    continue;
                }
            }

            // 1E-iii: `if c1 { temp[k] = a1; } else if c2 { temp[k] = a2; } else { temp[k] = a3; }`
            // -> `temp[k] = if c1 { a1 } else if c2 { a2 } else { a3 };`
            if let Some(rw) = fold_if_else_temp_chain(idx, &stmts[i]) {
                out.push(rw);
                continue;
            }
            // 1E-iv: exhaustive `match x { p1 => { temp[k] = a1; } ... _ => { temp[k] = an; } }`
            // -> `temp[k] = match x { p1 => a1, ..., _ => an };`
            if let Some(rw) = fold_match_temp_chain(idx, &stmts[i]) {
                out.push(rw);
            }
        }
    });
    non_overlapping(out)
}

/// Folds an arbitrary `if c1 { temp[k] = a1; } else if c2 { temp[k] = a2; } else { temp[k] = a3; }`
/// chain (same `k` in every arm, no comments) into `temp[k] = if c1 { a1 } else if c2 { a2 } else { a3 };`.
fn fold_if_else_temp_chain(idx: &SourceIndex, stmt: &V2Stmt) -> Option<TextRewrite> {
    let if_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[if_range.clone()]) {
        return None;
    }
    let mut arms: Vec<(String, String)> = Vec::new();
    let mut target_k: Option<u8> = None;
    let mut cur = stmt;
    let else_val: String;
    loop {
        let V2Stmt::If {
            span: if_span,
            then_body,
            else_body,
            ..
        } = cur
        else {
            return None;
        };
        if then_body.len() != 1 || else_body.len() != 1 {
            return None;
        }
        let (k, a_text, _) = idx.temp_set(&then_body[0])?;
        if let Some(prev) = target_k {
            if prev != k {
                return None;
            }
        } else {
            target_k = Some(k);
        }
        let if_tok = idx.tok_at(*if_span)?;
        let lbrace = idx.find_depth0_lbrace(if_tok)?;
        let if_start = idx.tok_start(if_tok)?;
        let lb_start = idx.tok_start(lbrace)?;
        let cond_text = idx.text[if_start + 2..lb_start].trim().to_owned();
        arms.push((cond_text, a_text));
        if matches!(else_body[0], V2Stmt::If { .. }) {
            cur = &else_body[0];
        } else {
            let (ek, b_text, _) = idx.temp_set(&else_body[0])?;
            if target_k != Some(ek) {
                return None;
            }
            else_val = b_text;
            break;
        }
    }
    let k = target_k?;
    let mut out = format!("temp[{k}] = ");
    for (i, (c, v)) in arms.into_iter().enumerate() {
        if i > 0 {
            out.push_str(" else ");
        }
        out.push_str(&format!("if {c} {{ {v} }}"));
    }
    out.push_str(&format!(" else {{ {else_val} }};"));
    Some(TextRewrite {
        range: if_range,
        text: out,
    })
}

/// Folds an exhaustive `match scrut { p1 => { temp[k] = a1; }, ..., _ => { temp[k] = an; } }`
/// (every arm assigns the same `temp[k]`, last arm is `_`, no comments) into
/// `temp[k] = match scrut { p1 => a1, ..., _ => an };`.
fn fold_match_temp_chain(idx: &SourceIndex, stmt: &V2Stmt) -> Option<TextRewrite> {
    let V2Stmt::Match { span, arms, .. } = stmt else {
        return None;
    };
    if arms.len() < 2 {
        return None;
    }
    let m_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[m_range.clone()]) {
        return None;
    }
    let m_tok = idx.tok_at(*span)?;
    let lbrace = idx.find_depth0_lbrace(m_tok)?;
    let scrut_start = idx.tok_end(m_tok)?;
    let scrut_end = idx.tok_start(lbrace)?;
    let scrut_text = idx.text[scrut_start..scrut_end].trim();
    let mut target_k: Option<u8> = None;
    let mut has_wildcard = false;
    let mut arm_texts: Vec<String> = Vec::with_capacity(arms.len());
    for arm in arms {
        if arm.body.len() != 1 {
            return None;
        }
        let (k, rhs, _) = idx.temp_set(&arm.body[0])?;
        if let Some(prev) = target_k {
            if prev != k {
                return None;
            }
        } else {
            target_k = Some(k);
        }
        let pat_tok = idx.tok_at(arm.span)?;
        let mut cur = pat_tok;
        let mut arrow = None;
        while cur < idx.tokens.len() {
            if matches!(idx.tokens[cur].kind, K::FatArrow) {
                arrow = Some(cur);
                break;
            }
            if matches!(idx.tokens[cur].kind, K::LBrace | K::RBrace | K::Eof) {
                return None;
            }
            cur += 1;
        }
        let pat_start = idx.tok_start(pat_tok)?;
        let pat_end = idx.tok_start(arrow?)?;
        let pat_text = idx.text[pat_start..pat_end].trim();
        if pat_text == "_" {
            has_wildcard = true;
        }
        arm_texts.push(format!("{pat_text} => {rhs},"));
    }
    if !has_wildcard {
        return None;
    }
    let k = target_k?;
    Some(TextRewrite {
        range: m_range,
        text: format!(
            "temp[{k}] = match {scrut_text} {{ {} }};",
            arm_texts.join(" ")
        ),
    })
}

// ============================================================================
// Stage 2: Behavioral-Mode Equivalence-Verified Dead-Temp Elimination
// ============================================================================

/// A candidate behavioral rewrite tied to its owning BHAV tree ID.
#[derive(Debug, Clone)]
pub(super) struct BehavioralTempEdit {
    pub(super) range: Range<usize>,
    pub(super) text: String,
    /// True when this edit introduces a new local slot (`let tmp_k`, `random(...)`,
    /// `distance_to(...)`), requiring any pinned `locals = N` in `#[bhav(...)]`/`#[frame(...)]`
    /// to be unpinned.
    pub(super) needs_local: bool,
}

/// Checks if `stmt` is `random_into(temp[k], <range>)[?];` and returns `(k, range_expr, range_text, stmt_range)`.
fn match_random_into_temp<'a>(
    idx: &SourceIndex,
    stmt: &'a V2Stmt,
) -> Option<(u8, &'a V2Expr, String, Range<usize>)> {
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let call = match expr {
        V2Expr::Try { inner, .. } => inner.as_ref(),
        other => other,
    };
    let V2Expr::Call {
        span,
        callee,
        type_args,
        args,
    } = call
    else {
        return None;
    };
    if !type_args.is_empty()
        || !matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
        || args.len() != 2
    {
        return None;
    }
    let V2Expr::MutRef { inner, .. } = &args[0].value else {
        return None;
    };
    let k = bare_temp_index(inner)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    let (lparen, rparen) = idx.call_parens(*span)?;
    let rparen_start = idx.tok_start(rparen)?;
    // Find comma separating arg 0 and arg 1 inside `random_into(temp[k], <range>)`.
    let mut i = lparen + 1;
    let mut comma_idx = None;
    while i < rparen {
        match idx.tokens[i].kind {
            K::Comma => {
                comma_idx = Some(i);
                break;
            }
            K::LParen | K::LBracket | K::LBrace => {
                i = *idx.pairs.get(&i)? + 1;
            }
            _ => i += 1,
        }
    }
    let comma_end = idx.tok_end(comma_idx?)?;
    let range_text = idx.text.get(comma_end..rparen_start)?.trim().to_owned();
    if range_text.is_empty() {
        return None;
    }
    Some((k, &args[1].value, range_text, stmt_range))
}

/// Loop-aware backward liveness context for `temp[0..8]`.
#[derive(Clone, Copy)]
struct LiveCtx {
    live_out: u8,
    exit_live: u8,
    /// When the tree has `#[ret(temp = k)]` (value return in `temp[k]`), `return Some(e)` /
    /// `return e` overwrites `temp[k]` before returning.
    ret_temp: Option<u8>,
    break_live: u8,
    cont_live: u8,
    loop_depth: u8,
}

impl LiveCtx {
    const fn for_tree(exit_live: u8, ret_temp: Option<u8>) -> Self {
        Self {
            live_out: exit_live,
            exit_live,
            ret_temp,
            break_live: 0xFF,
            cont_live: 0xFF,
            loop_depth: 0,
        }
    }

    const fn with_out(self, live_out: u8) -> Self {
        Self { live_out, ..self }
    }
}

/// Resolves a `V2Expr::Call` callee to a known BHAV ID (`private_ids`, `extern_ids`, or
/// `std_global_ids`) so Stage 2 can look up `callee_temp_effects`.
fn resolve_callee_id(callee: &V2Expr, env: &BehBlockEnv<'_>) -> Option<u16> {
    match callee {
        V2Expr::Ident(_, fname) => env
            .private_ids
            .get(fname)
            .copied()
            .or_else(|| env.std_global_ids.get(fname.as_str()).copied()),
        V2Expr::Path(_, segs) if segs.len() == 2 => env
            .extern_ids
            .get(&(segs[0].clone(), segs[1].clone()))
            .copied()
            .or_else(|| {
                (segs[0] == "globals")
                    .then(|| env.std_global_ids.get(segs[1].as_str()).copied())
                    .flatten()
            }),
        _ => None,
    }
}

/// Stage-2-aware `expr_temp_read_mask`: uses known `callee_temp_effects` for private and
/// trusted library calls (when not passing temps directly), and models `set_headline` /
/// `alter_budget`.
fn expr_temp_read_mask_env(e: &V2Expr, env: &BehBlockEnv<'_>) -> u8 {
    match e {
        V2Expr::Index { base, index, .. } => {
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp") {
                if let V2Expr::Int(_, k) = index.as_ref()
                    && (0..8).contains(k)
                {
                    return 1u8 << (*k as u8);
                }
                return 0xFF;
            }
            expr_temp_read_mask_env(base, env) | expr_temp_read_mask_env(index, env)
        }
        V2Expr::Field { base, .. } => expr_temp_read_mask_env(base, env),
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => expr_temp_read_mask_env(inner, env),
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_temp_read_mask_env(lhs, env) | expr_temp_read_mask_env(rhs, env)
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
            .iter()
            .fold(0u8, |acc, it| acc | expr_temp_read_mask_env(it, env)),
        V2Expr::Call { callee, args, .. } => {
            let arg_reads = || {
                args.iter()
                    .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
            };
            if let V2Expr::Ident(_, fname) = callee.as_ref()
                && (is_temp_independent_builtin(fname) || fname == "alter_budget")
            {
                return arg_reads();
            }
            if let Some(cid) = resolve_callee_id(callee, env)
                && let Some(&(mr, _)) = env.callee_temp_effects.get(&cid)
                && is_temps_call_args(args).is_none()
            {
                return mr | arg_reads();
            }
            0xFF
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args,
            ..
        } => {
            if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                let chain_arg_reads = || {
                    let mut mask = chain
                        .ctor_args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env));
                    for &(_, margs, _, _) in &chain.modifiers {
                        mask = margs
                            .iter()
                            .fold(mask, |acc, a| acc | expr_temp_read_mask_env(&a.value, env));
                    }
                    chain
                        .terminal_args
                        .iter()
                        .fold(mask, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
                };
                if is_temp_independent_builder(chain.noun) {
                    return chain_arg_reads();
                }
                if chain.noun == "Headline" {
                    let reads_t0 = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                        m == "options"
                            && margs
                                .first()
                                .and_then(|a| eval_lit_i64(&a.value))
                                .is_none_or(|v| (v & 0x1000) != 0)
                    });
                    return chain_arg_reads() | if reads_t0 { 1 } else { 0 };
                }
                return 0xFF;
            }
            let arg_reads = || {
                expr_temp_read_mask_env(receiver, env)
                    | args
                        .iter()
                        .fold(0u8, |acc, a| acc | expr_temp_read_mask_env(&a.value, env))
            };
            if is_temp_independent_builtin(method) {
                return arg_reads();
            }
            if let Some(&cid) = env.private_ids.get(method)
                && let Some(&(mr, _)) = env.callee_temp_effects.get(&cid)
                && is_temps_call_args(args).is_none()
            {
                return mr | arg_reads();
            }
            0xFF
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_temp_read_mask_env(cond, env)
                | expr_temp_read_mask_env(then_value, env)
                | expr_temp_read_mask_env(else_value, env)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => arms
            .iter()
            .fold(expr_temp_read_mask_env(scrutinee, env), |acc, a| {
                acc | expr_temp_read_mask_env(&a.value, env)
            }),
        V2Expr::Block { .. } | V2Expr::Closure { .. } => 0xFF,
        V2Expr::Int(..)
        | V2Expr::Bool(..)
        | V2Expr::Str(..)
        | V2Expr::Ident(..)
        | V2Expr::Path(..) => 0,
    }
}

/// Conservative loop-aware backward liveness of `temp[0..8]` across a statement slice.
/// Returns `(live_in, live_after)` where `live_after[i]` is the bitmask of temps live right
/// AFTER `stmts[i]` finishes.
fn backward_temp_liveness_ctx(
    stmts: &[V2Stmt],
    ctx: LiveCtx,
    env: &BehBlockEnv<'_>,
) -> (u8, Vec<u8>) {
    let mut live_after = vec![0u8; stmts.len()];
    let mut live = ctx.live_out;
    for i in (0..stmts.len()).rev() {
        live_after[i] = live;
        live = stmt_temp_live_in_ctx(&stmts[i], ctx.with_out(live), env);
    }
    (live, live_after)
}

/// Conservative check for whether evaluating `expr` may fault at runtime (in which case
/// `verify/live.rs` observes all 8 `temp[0..8]` registers at `Exit::PrimitiveFault` /
/// `Exit::Trap`, so a preceding edit that stopped writing `temp[k]` will be rejected).
fn expr_may_fault_for_filter(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) | V2Expr::Ident(..) => false,
        V2Expr::Path(..) => false,
        V2Expr::Unary { inner, .. } => expr_may_fault_for_filter(inner),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            if matches!(op, V2BinOp::Div | V2BinOp::Mod)
                && !eval_lit_i64(rhs).is_some_and(|v| v != 0)
            {
                return true;
            }
            expr_may_fault_for_filter(lhs) || expr_may_fault_for_filter(rhs)
        }
        V2Expr::Field { base, field, .. } => match base.as_ref() {
            V2Expr::Ident(_, b) if b == "self" => {
                // `self.id` and guaranteed `self.attr_*` / state fields do not fault on `me`.
                // Conservatively treat `self.person` / `self.motive` / `self.skill` as may-fault.
                matches!(
                    field.as_str(),
                    "person" | "motive" | "skill" | "personality" | "motives" | "skills"
                )
            }
            _ => true,
        },
        V2Expr::Index { base, index, .. } => {
            if bare_temp_index(e).is_some() || bare_param_index(e).is_some() {
                return false;
            }
            if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "local")
                && eval_lit_i64(index).is_some()
            {
                return false;
            }
            if let V2Expr::Field {
                base: fb, field, ..
            } = base.as_ref()
                && matches!(fb.as_ref(), V2Expr::Ident(_, b) if b == "self")
                && field == "data"
                && eval_lit_i64(index).is_some_and(|i| (0..72).contains(&i) && i != 38)
            {
                return false;
            }
            true
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_may_fault_for_filter(cond)
                || expr_may_fault_for_filter(then_value)
                || expr_may_fault_for_filter(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_may_fault_for_filter(scrutinee)
                || arms.iter().any(|a| expr_may_fault_for_filter(&a.value))
        }
        _ => true,
    }
}

/// If `expr` is `distance_to(...)` or `Distance::to(...)...get()/into(...)`, returns the temp
/// register `0..8` it writes (`0` by default, or `n` when `.temp(n)` is specified).
fn distance_to_written_temp(expr: &V2Expr) -> Option<u8> {
    if let V2Expr::Call { callee, .. } = expr
        && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "distance_to")
    {
        return Some(0);
    }
    if let Some(chain) = crate::v2::lower::extract_builder_chain(expr)
        && chain.noun == "Distance"
    {
        return match chain
            .modifiers
            .iter()
            .find(|&&(m, _, _, _)| m == "temp")
            .and_then(|&(_, margs, _, _)| margs.first())
        {
            None => Some(0),
            Some(a) => eval_lit_i64(&a.value).and_then(|v| (0..8).contains(&v).then_some(v as u8)),
        };
    }
    None
}

fn stmt_temp_live_in_ctx(s: &V2Stmt, ctx: LiveCtx, env: &BehBlockEnv<'_>) -> u8 {
    let live_out = ctx.live_out;
    match s {
        V2Stmt::Assign {
            target, op, value, ..
        } => {
            let op_may_fault = matches!(op, V2AssignOp::Div | V2AssignOp::Mod)
                && !eval_lit_i64(value).is_some_and(|v| v != 0);
            if op_may_fault || expr_may_fault_for_filter(target) || expr_may_fault_for_filter(value)
            {
                return 0xFF;
            }
            if let Some(k) = bare_temp_index(target) {
                let bit = 1u8 << k;
                if *op == V2AssignOp::Set {
                    (live_out & !bit) | expr_temp_read_mask_env(value, env)
                } else {
                    live_out | bit | expr_temp_read_mask_env(value, env)
                }
            } else {
                live_out
                    | expr_temp_read_mask_env(target, env)
                    | expr_temp_read_mask_env(value, env)
            }
        }
        V2Stmt::Expr { expr, .. } => {
            let call = match expr {
                V2Expr::Try { inner, .. } => inner.as_ref(),
                other => other,
            };
            if let V2Expr::Call { callee, args, .. } = call
                && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "random")
                && args.len() == 2
                && let V2Expr::MutRef { inner, .. } = &args[0].value
                && let Some(k) = bare_temp_index(inner)
                && eval_lit_i64(&args[1].value).is_some_and(|v| v != 0)
            {
                return live_out & !(1u8 << k);
            }
            // Any other expression statement (calls, primitives, relationship, etc.) may fault,
            // and `verify/live.rs` observes all 8 temps (`0xFF`) at fault exits.
            0xFF
        }
        V2Stmt::Let { init, .. } => {
            if expr_may_fault_for_filter(init) {
                0xFF
            } else {
                live_out | expr_temp_read_mask_env(init, env)
            }
        }
        V2Stmt::LetUninit { .. } => live_out,
        V2Stmt::Return { value, .. } => {
            if value.as_ref().is_some_and(expr_may_fault_for_filter) {
                return 0xFF;
            }
            let kill = match (value.is_some(), ctx.ret_temp) {
                (true, Some(k)) if k < 8 => 1u8 << k,
                _ => 0,
            };
            (ctx.exit_live & !kill)
                | value
                    .as_ref()
                    .map_or(0, |e| expr_temp_read_mask_env(e, env))
        }
        V2Stmt::ReturnError { .. } => 0xFF,
        V2Stmt::Break { label: None, .. } => ctx.break_live,
        V2Stmt::Continue { label: None, .. } => ctx.cont_live,
        V2Stmt::Break { label: Some(_), .. } | V2Stmt::Continue { label: Some(_), .. } => 0xFF,
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            if expr_may_fault_for_filter(cond) {
                return 0xFF;
            }
            let (lt, _) = backward_temp_liveness_ctx(then_body, ctx, env);
            let (le, _) = backward_temp_liveness_ctx(else_body, ctx, env);
            expr_temp_read_mask_env(cond, env) | lt | le
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            if expr_may_fault_for_filter(scrutinee) {
                return 0xFF;
            }
            let mut acc = expr_temp_read_mask_env(scrutinee, env);
            for a in arms {
                let (la, _) = backward_temp_liveness_ctx(&a.body, ctx, env);
                acc |= la;
            }
            acc
        }
        V2Stmt::While {
            cond, body, label, ..
        } => {
            if ctx.loop_depth >= 2 || expr_may_fault_for_filter(cond) {
                return 0xFF;
            }
            let cond_reads = expr_temp_read_mask_env(cond, env);
            let is_infinite = matches!(cond, V2Expr::Bool(_, true));
            let base_out = if is_infinite { 0 } else { live_out };
            let break_target = if label.is_some() { 0xFF } else { live_out };
            let mut loop_in = cond_reads | base_out;
            for _ in 0..2 {
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: ctx.loop_depth + 1,
                };
                let (body_in, _) = backward_temp_liveness_ctx(body, bctx, env);
                let next = cond_reads | base_out | body_in;
                if next == loop_in {
                    break;
                }
                loop_in = next;
            }
            loop_in
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            label,
            ..
        } => {
            if ctx.loop_depth >= 2 {
                return 0xFF;
            }
            let (iter_reads, iter_counter) = match iter {
                ForEachIter::ObjectsByGuid(e) => (expr_temp_read_mask_env(e, env), 0u8),
                ForEachIter::Range {
                    start, end, temp, ..
                } => {
                    let reads =
                        expr_temp_read_mask_env(start, env) | expr_temp_read_mask_env(end, env);
                    let counter = temp.filter(|&k| k < 8).map_or(0u8, |k| 1u8 << k);
                    (reads, counter)
                }
                _ => (0u8, 0u8),
            };
            let else_in = else_body
                .as_ref()
                .map_or(live_out, |eb| backward_temp_liveness_ctx(eb, ctx, env).0);
            let break_target = if label.is_some() { 0xFF } else { live_out };
            let mut loop_in = iter_reads | iter_counter | else_in;
            for _ in 0..2 {
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: ctx.loop_depth + 1,
                };
                let (body_in, _) = backward_temp_liveness_ctx(body, bctx, env);
                let next = iter_reads | iter_counter | else_in | body_in;
                if next == loop_in {
                    break;
                }
                loop_in = next;
            }
            loop_in
        }
        V2Stmt::Block { body, .. } => {
            let bctx = LiveCtx {
                live_out,
                exit_live: ctx.exit_live,
                ret_temp: ctx.ret_temp,
                break_live: live_out | ctx.break_live,
                cont_live: ctx.cont_live,
                loop_depth: ctx.loop_depth,
            };
            backward_temp_liveness_ctx(body, bctx, env).0
        }
        _ => 0xFF,
    }
}

/// Checks if `stmt` is `stack_obj = <rhs>;` (not reading any temp in `mask`).
fn is_pure_stack_obj_assign(
    stmt: &V2Stmt,
    idx: &SourceIndex,
) -> Option<(Range<usize>, String, u8)> {
    let V2Stmt::Assign {
        target,
        op: V2AssignOp::Set,
        value,
        pad4: None,
        ..
    } = stmt
    else {
        return None;
    };
    if !matches!(target, V2Expr::Ident(_, n) if n == "stack_obj") {
        return None;
    }
    let range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[range.clone()]) {
        return None;
    }
    Some((
        range.clone(),
        idx.text[range].to_owned(),
        expr_temp_read_mask(value),
    ))
}

/// Whether `e` reads `stack_obj` or `self` (so hoisting `stack_obj = x;` past `e` would change `e`).
fn expr_reads_stack_obj_or_self(e: &V2Expr) -> bool {
    match e {
        V2Expr::Ident(_, n) => n == "stack_obj" || n == "self" || n == "stack",
        V2Expr::Field { base, .. } => expr_reads_stack_obj_or_self(base),
        V2Expr::Index { base, index, .. } => {
            expr_reads_stack_obj_or_self(base) || expr_reads_stack_obj_or_self(index)
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Try { inner, .. } => expr_reads_stack_obj_or_self(inner),
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_reads_stack_obj_or_self(lhs) || expr_reads_stack_obj_or_self(rhs)
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().any(expr_reads_stack_obj_or_self)
        }
        V2Expr::Call { .. } | V2Expr::MethodCall { .. } | V2Expr::Block { .. } => true,
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_reads_stack_obj_or_self(cond)
                || expr_reads_stack_obj_or_self(then_value)
                || expr_reads_stack_obj_or_self(else_value)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_reads_stack_obj_or_self(scrutinee)
                || arms.iter().any(|a| expr_reads_stack_obj_or_self(&a.value))
        }
        _ => false,
    }
}

/// Whether a statement list already declares any local (`let` / `let Some`).
fn body_has_let(stmts: &[V2Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Let { .. } | V2Stmt::LetUninit { .. } | V2Stmt::LetSome { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => body_has_let(then_body) || body_has_let(else_body),
        V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. }
        | V2Stmt::WithLock { body, .. }
        | V2Stmt::Defer { body, .. } => body_has_let(body),
        V2Stmt::Expr { expr, .. } => crate::v2::specialize::closure_bodies(expr)
            .into_iter()
            .any(body_has_let),
        V2Stmt::ForEach {
            body, else_body, ..
        } => body_has_let(body) || else_body.as_ref().is_some_and(|e| body_has_let(e)),
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_has_let(&a.body)),
        _ => false,
    })
}

/// Whether introducing a new `let` local in this tree preserves the verifier's frame-shape
/// invariant (`args > 0 || locals > 0`, or non-`Main` tree with `allow_locals_from_zero`)
/// and is allowed by the BHAV format.
fn tree_can_add_local(
    params: &[crate::v2::ast::AbiParam],
    frame: Option<&crate::v2::ast::TreeFrame>,
    body: &[V2Stmt],
    allow_from_zero: bool,
) -> bool {
    if frame.and_then(|f| f.format) == Some(0x8000) {
        return false;
    }
    if allow_from_zero && frame.and_then(|f| f.kind) != Some(4) {
        return true;
    }
    let has_pos_arg = params
        .iter()
        .any(|p| matches!(p.slot, AbiParamSlot::Positional))
        || frame.and_then(|f| f.args).is_some_and(|a| a > 0);
    let has_local = frame.and_then(|f| f.locals).is_some_and(|l| l > 0) || body_has_let(body);
    has_pos_arg || has_local
}

/// Parenthesizes `rhs_text` when `expr` could shift operator precedence if pasted into a
/// comparison or compound assignment.
fn wrap_expr_for_paste(expr: &V2Expr, rhs_text: &str) -> String {
    match expr {
        V2Expr::Binary { .. } | V2Expr::Unary { .. } | V2Expr::If { .. } | V2Expr::Match { .. } => {
            format!("({rhs_text})")
        }
        _ => rhs_text.to_owned(),
    }
}

struct RelReadStmt {
    temp: u8,
    val_range: Range<usize>,
    stmt_range: Range<usize>,
    fail_if_missing: bool,
    is_try: bool,
}

/// Matches a statement `relationship(..., value: temp[k])[?];` in read mode (`flags & 4 == 0`).
fn match_relationship_read_stmt(idx: &SourceIndex, stmt: &V2Stmt) -> Option<RelReadStmt> {
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let (call, is_try) = match expr {
        V2Expr::Try { inner, .. } => (inner.as_ref(), true),
        other => (other, false),
    };
    let (temp, val_range, fail_if_missing) = match_relationship_read_expr(idx, call)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    Some(RelReadStmt {
        temp,
        val_range,
        stmt_range,
        fail_if_missing,
        is_try,
    })
}

/// Matches an expression `Rel::...get(&mut temp[k])` or `Rel::...try_get(&mut temp[k])`.
/// Returns `(k, val_temp_range, fail_if_missing)`.
fn match_relationship_read_expr(
    idx: &SourceIndex,
    expr: &V2Expr,
) -> Option<(u8, Range<usize>, bool)> {
    let chain = crate::v2::lower::extract_builder_chain(expr)?;
    if chain.noun != "Rel" || !matches!(chain.terminal, "get" | "try_get") {
        return None;
    }
    let [val_arg] = chain.terminal_args else {
        return None;
    };
    let V2Expr::MutRef { inner, .. } = &val_arg.value else {
        return None;
    };
    let k = bare_temp_index(inner)?;
    let val_range = idx.index_expr_range(inner)?;
    Some((k, val_range, chain.terminal == "try_get"))
}

/// Matches a statement `Rel::...set(temp[k])[?];` or `Rel::...try_set(temp[k])[?];`.
/// Returns `(k, val_temp_range, stmt_range)`.
fn match_relationship_write_stmt(
    idx: &SourceIndex,
    stmt: &V2Stmt,
) -> Option<(u8, Range<usize>, Range<usize>)> {
    let V2Stmt::Expr { expr, .. } = stmt else {
        return None;
    };
    let call = match expr {
        V2Expr::Try { inner, .. } => inner.as_ref(),
        other => other,
    };
    let chain = crate::v2::lower::extract_builder_chain(call)?;
    if chain.noun != "Rel" || !matches!(chain.terminal, "set" | "try_set") {
        return None;
    }
    let [val_arg] = chain.terminal_args else {
        return None;
    };
    let k = bare_temp_index(&val_arg.value)?;
    let val_range = idx.index_expr_range(&val_arg.value)?;
    let stmt_range = idx.stmt_range(stmt)?;
    if has_comment(&idx.text[stmt_range.clone()]) {
        return None;
    }
    Some((k, val_range, stmt_range))
}

/// Whether `e` is a simple atomic operand directly accepted by `relationship(value: ...)`.
fn is_simple_relationship_value(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Field { base, .. } => matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "self"),
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(_, n) if matches!(n.as_str(), "param" | "local" | "my"))
                && matches!(index.as_ref(), V2Expr::Int(..))
        }
        _ => false,
    }
}

/// Shared read-only metadata passed down [`collect_behavioral_block_edits`].
struct BehBlockEnv<'a> {
    private_names: &'a BTreeSet<String>,
    private_ids: &'a BTreeMap<String, u16>,
    extern_ids: &'a BTreeMap<(String, String), u16>,
    std_global_ids: &'a BTreeMap<&'static str, u16>,
    callee_temp_effects: &'a BTreeMap<u16, (u8, u8)>,
    declared: &'a BTreeMap<CallKey, Vec<AbiParamSlot>>,
    can_add_local: bool,
}

/// Computes a rewrite removing `locals = N` from a tree's `#[bhav(...)]` / `#[frame(...)]`
/// attribute so behavioral Stage 2 edits that introduce new locals (`let tmp_k`, `random(...)`,
/// `distance_to(...)`) can allocate extra local slots cleanly.
fn header_unpin_locals_edit(idx: &SourceIndex, decl_span: Span) -> Option<BehavioralTempEdit> {
    // `decl_span` starts at `fn`, AFTER the item's `#[...]` attributes: walk backwards across
    // every preceding `#[...]` attribute attached to this declaration.
    let fn_tok = idx.tok_at(decl_span)?;
    let mut first_attr = fn_tok;
    while first_attr > 0 && matches!(idx.tokens[first_attr - 1].kind, K::RBracket) {
        let open = *idx.rev_pairs.get(&(first_attr - 1))?;
        if matches!(idx.tokens[open].kind, K::HashBracket) {
            first_attr = open;
            continue;
        }
        break;
    }
    let mut i = first_attr;
    while i < fn_tok {
        if matches!(idx.tokens[i].kind, K::HashBracket) {
            let close = *idx.pairs.get(&i)?;
            // Scan inside `#[...]` for `locals = <int>`.
            let mut j = i + 1;
            while j + 2 < close {
                if matches!(&idx.tokens[j].kind, K::Ident(w) if w == "locals")
                    && matches!(idx.tokens[j + 1].kind, K::Assign)
                    && matches!(idx.tokens[j + 2].kind, K::Int(_))
                {
                    let has_prev_comma = j > i + 1 && matches!(idx.tokens[j - 1].kind, K::Comma);
                    let has_next_comma =
                        j + 3 < close && matches!(idx.tokens[j + 3].kind, K::Comma);
                    // Standalone `#[frame(locals = N)]` -> delete the entire attribute.
                    if !has_prev_comma
                        && !has_next_comma
                        && matches!(&idx.tokens[i + 1].kind, K::Ident(w) if w == "frame")
                    {
                        let del_start = idx.tok_start(i)?;
                        let del_end = idx.tok_end(close)?;
                        return Some(BehavioralTempEdit {
                            range: del_start..del_end,
                            text: String::new(),
                            needs_local: false,
                        });
                    }
                    let del_start = if has_prev_comma {
                        idx.tok_start(j - 1)?
                    } else {
                        idx.tok_start(j)?
                    };
                    let del_end = if has_prev_comma {
                        idx.tok_end(j + 2)?
                    } else if has_next_comma {
                        idx.tok_end(j + 3)?
                    } else {
                        idx.tok_end(j + 2)?
                    };
                    return Some(BehavioralTempEdit {
                        range: del_start..del_end,
                        text: String::new(),
                        needs_local: false,
                    });
                }
                j += 1;
            }
            i = close + 1;
        } else {
            i += 1;
        }
    }
    None
}

/// Computes Stage 2 (behavioral equivalence) dead-temp and call-staging edits per eligible tree,
/// paired with an optional header edit removing `, locals = N` when the tree can safely add locals.
#[allow(clippy::too_many_arguments)]
pub(super) fn behavioral_temp_edits_with_cache(
    text: &str,
    eligible_trees: &BTreeSet<u16>,
    live_out_temps: &BTreeMap<u16, u8>,
    callee_temp_effects: &BTreeMap<u16, (u8, u8)>,
    allow_zero_trees: &BTreeSet<u16>,
    std_globals: &BTreeMap<&'static str, usize>,
    std_global_ids: &BTreeMap<&'static str, u16>,
    cache: &mut ZeroTempCache,
) -> BTreeMap<u16, (Option<BehavioralTempEdit>, Vec<BehavioralTempEdit>)> {
    let Some((file, idx)) = cache.get(text) else {
        return BTreeMap::new();
    };
    let priv_list = collect_private_trees(file);
    let private_names: BTreeSet<String> = priv_list.iter().map(|t| t.ident.clone()).collect();
    let private_ids: BTreeMap<String, u16> = priv_list
        .iter()
        .filter_map(|t| t.pinned_id.map(|id| (t.ident.clone(), id)))
        .collect();
    let mut extern_ids: BTreeMap<(String, String), u16> = BTreeMap::new();
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            extern_ids.insert((em.name.clone(), f.name.clone()), f.id);
        }
    }
    let declared = collect_declared_params(file, std_globals);

    let mut per_tree: BTreeMap<u16, (Option<BehavioralTempEdit>, Vec<BehavioralTempEdit>)> =
        BTreeMap::new();

    struct BehTreeBody<'a> {
        id: u16,
        decl_span: Span,
        body: &'a [V2Stmt],
        can_add_local: bool,
        ret_temp: Option<u8>,
    }

    // Find every object tree/hook along with its pinned BHAV ID, local-allocation ability,
    // and return temp slot (for `#[ret(temp = k)]`).
    let mut tree_bodies: Vec<BehTreeBody<'_>> = Vec::new();
    for item in &file.items {
        if let V2Item::Object(obj) = item {
            for m in &obj.members {
                match m {
                    ObjectMember::Tree(t) => {
                        if let Some(id) = t.pinned_id
                            && eligible_trees.contains(&id)
                        {
                            let can_add_local = tree_can_add_local(
                                &t.params,
                                t.frame.as_ref(),
                                &t.body,
                                allow_zero_trees.contains(&id),
                            );
                            let ret_temp = match t.ret {
                                ReturnAbi::Value { temp, .. } => Some(temp),
                                _ => None,
                            };
                            tree_bodies.push(BehTreeBody {
                                id,
                                decl_span: t.span,
                                body: &t.body,
                                can_add_local,
                                ret_temp,
                            });
                        }
                    }
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            if let Some(id) = h.pinned_id
                                && eligible_trees.contains(&id)
                            {
                                let can_add_local = tree_can_add_local(
                                    &[],
                                    h.frame.as_ref(),
                                    &h.body,
                                    allow_zero_trees.contains(&id),
                                );
                                tree_bodies.push(BehTreeBody {
                                    id,
                                    decl_span: h.span,
                                    body: &h.body,
                                    can_add_local,
                                    ret_temp: None,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for BehTreeBody {
        id: tree_id,
        decl_span,
        body,
        can_add_local,
        ret_temp,
    } in tree_bodies
    {
        let exit_live = live_out_temps.get(&tree_id).copied().unwrap_or(0xFF);
        let env = BehBlockEnv {
            private_names: &private_names,
            private_ids: &private_ids,
            extern_ids: &extern_ids,
            std_global_ids,
            callee_temp_effects,
            declared: &declared,
            can_add_local,
        };
        let mut edits = Vec::new();
        let mut used_tmp_names = BTreeSet::new();
        collect_behavioral_block_edits(
            idx,
            body,
            LiveCtx::for_tree(exit_live, ret_temp),
            &env,
            &mut used_tmp_names,
            &mut edits,
        );
        if !edits.is_empty() {
            // Keep valid, non-overlapping edits for this tree (including empty-range collisions).
            edits.retain(|e| e.range.start <= e.range.end && e.range.end <= text.len());
            edits.sort_by_key(|e| (e.range.start, e.range.end));
            let mut dedup: Vec<BehavioralTempEdit> = Vec::with_capacity(edits.len());
            for e in edits {
                if let Some(prev) = dedup.last() {
                    let overlaps = e.range.start < prev.range.end
                        || ((prev.range.is_empty() || e.range.is_empty())
                            && e.range.start == prev.range.start);
                    if overlaps {
                        continue;
                    }
                }
                dedup.push(e);
            }
            let header_unpin = can_add_local
                .then(|| header_unpin_locals_edit(idx, decl_span))
                .flatten();
            per_tree.insert(tree_id, (header_unpin, dedup));
        }
    }

    per_tree
}

fn collect_behavioral_block_edits(
    idx: &SourceIndex,
    stmts: &[V2Stmt],
    ctx: LiveCtx,
    env: &BehBlockEnv<'_>,
    used_tmp_names: &mut BTreeSet<String>,
    edits: &mut Vec<BehavioralTempEdit>,
) {
    let text = idx.text.as_str();
    let (_, live_after) = backward_temp_liveness_ctx(stmts, ctx, env);

    for i in 0..stmts.len() {
        // 2A: `random_into(temp[k], range)[?];` where `temp[k]` is dead after the next statement!
        if i + 1 < stmts.len()
            && let Some((k, _, range_text, rand_range)) = match_random_into_temp(idx, &stmts[i])
        {
            let bit = 1u8 << k;
            let dead_after_next = (live_after[i + 1] & bit) == 0;
            if dead_after_next {
                // 2A-i: `random_into(temp[k], range)?; dst = temp[k];`
                // -> `random_into(dst, range)?;` when `dst` is a tracked local/param, else
                //    `dst = random(range);` (allocates a local so `verify/live.rs` proves the
                //    `RandomDraw` + `Write(dst, Drawn)` sequence identical!).
                if let V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                    && bare_temp_index(value) == Some(k)
                    && bare_temp_index(target).is_none()
                    && expr_temp_read_mask_env(target, env) & bit == 0
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                    && let Some(eq_tok) = idx.tok_at(stmt_span(&stmts[i + 1]))
                    && let Some(semi) = idx.find_stmt_semi(eq_tok)
                {
                    let dst_is_local = matches!(target, V2Expr::Ident(..))
                        || matches!(
                            target,
                            V2Expr::Index { base, .. }
                                if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "local" || b == "param")
                        );
                    let mut eq_idx = None;
                    let mut c = eq_tok;
                    while c < semi {
                        if matches!(idx.tokens[c].kind, K::Assign) {
                            eq_idx = Some(c);
                            break;
                        }
                        c += 1;
                    }
                    if let Some(eq_start) = eq_idx.and_then(|e| idx.tok_start(e)) {
                        let dst_text = text[next_range.start..eq_start].trim();
                        if dst_is_local {
                            let is_try = matches!(
                                &stmts[i],
                                V2Stmt::Expr {
                                    expr: V2Expr::Try { .. },
                                    ..
                                }
                            );
                            let q = if is_try { "?" } else { "" };
                            edits.push(BehavioralTempEdit {
                                range: rand_range.start..next_range.end,
                                text: format!("random(&mut {dst_text}, {range_text}){q};"),
                                needs_local: false,
                            });
                            continue;
                        } else if env.can_add_local {
                            edits.push(BehavioralTempEdit {
                                range: rand_range.start..next_range.end,
                                text: format!("{dst_text} = random({range_text});"),
                                needs_local: true,
                            });
                            continue;
                        }
                    }
                }
                // 2A-ii: `random_into(temp[k], range)?; if temp[k] <op> rhs {`
                // -> `if random(range) <op> rhs {` (only when `temp[k]` is not read inside then/else!)
                if env.can_add_local
                    && let V2Stmt::If {
                        span: if_span,
                        cond,
                        then_body,
                        else_body,
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                {
                    let bctx = ctx.with_out(live_after[i + 1]);
                    let (lt, _) = backward_temp_liveness_ctx(then_body, bctx, env);
                    let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
                    if (lt | le) & bit == 0
                        && let Some(tr) = idx.index_expr_range(temp_node)
                        && let Some(if_tok) = idx.tok_at(*if_span)
                        && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                        && let (Some(if_start), Some(lb_end)) =
                            (idx.tok_start(if_tok), idx.tok_end(lbrace))
                        && !has_comment(&text[rand_range.start..lb_end])
                    {
                        let mut combined = text[if_start..tr.start].to_owned();
                        combined.push_str(&format!("random({range_text})"));
                        combined.push_str(&text[tr.end..lb_end]);
                        edits.push(BehavioralTempEdit {
                            range: rand_range.start..lb_end,
                            text: combined,
                            needs_local: true,
                        });
                        continue;
                    }
                }
                // 2A-iii: `random_into(temp[k], range)?; match temp[k] {` -> `match random(range) {`
                if env.can_add_local
                    && let V2Stmt::Match {
                        span: m_span,
                        scrutinee,
                        arms,
                    } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && arms.iter().all(|a| {
                        let (la, _) = backward_temp_liveness_ctx(
                            &a.body,
                            ctx.with_out(live_after[i + 1]),
                            env,
                        );
                        la & bit == 0
                    })
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[rand_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..lb_end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
                // 2A-iv: `random_into(temp[k], range)?; return temp[k] <op> rhs;`
                // -> `return random(range) <op> rhs;`
                if env.can_add_local
                    && let V2Stmt::Return {
                        value: Some(ret_expr),
                        ..
                    } = &stmts[i + 1]
                    && (ctx.exit_live & bit) == 0
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..next_range.end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
                // 2A-v: `random_into(temp[k], range)?; let/const X = if temp[k] <op> rhs { a } else { b };`
                // -> `let/const X = if random(range) <op> rhs { a } else { b };`
                if env.can_add_local
                    && let V2Stmt::Let {
                        init:
                            V2Expr::If {
                                cond,
                                then_value,
                                else_value,
                                ..
                            },
                        ..
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && (expr_temp_read_mask_env(then_value, env)
                        | expr_temp_read_mask_env(else_value, env))
                        & bit
                        == 0
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[rand_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&format!("random({range_text})"));
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rand_range.start..next_range.end,
                        text: combined,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2R-i: `relationship(..., value: temp[k])[?]; dst = temp[k];` (read mode)
        // -> `relationship(..., value: dst)[?];`
        if i + 1 < stmts.len()
            && let Some(RelReadStmt {
                temp: k,
                val_range,
                stmt_range: rel_range,
                fail_if_missing,
                is_try,
            }) = match_relationship_read_stmt(idx, &stmts[i])
            && (is_try || !fail_if_missing)
        {
            let bit = 1u8 << k;
            if (live_after[i + 1] & bit) == 0
                && let V2Stmt::Assign {
                    target,
                    op: V2AssignOp::Set,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                && bare_temp_index(value) == Some(k)
                && bare_temp_index(target).is_none()
                && expr_temp_read_mask_env(target, env) & bit == 0
                && is_simple_relationship_value(target)
                && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                && !has_comment(&text[rel_range.start..next_range.end])
                && let Some(eq_tok) = idx.tok_at(stmt_span(&stmts[i + 1]))
                && let Some(semi) = idx.find_stmt_semi(eq_tok)
            {
                let mut eq_idx = None;
                let mut c = eq_tok;
                while c < semi {
                    if matches!(idx.tokens[c].kind, K::Assign) {
                        eq_idx = Some(c);
                        break;
                    }
                    c += 1;
                }
                if let Some(eq_start) = eq_idx.and_then(|e| idx.tok_start(e)) {
                    let dst_text = text[next_range.start..eq_start].trim();
                    let mut combined = text[rel_range.start..val_range.start].to_owned();
                    combined.push_str(dst_text);
                    combined.push_str(&text[val_range.end..rel_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: rel_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
            }
        }

        // 2R-ii: `if relationship(..., value: temp[k]) { ... uses of temp[k] ... } [else { ... }]`
        // (read mode, `temp[k]` dead after the `if` and unread in `else_body`)
        // -> `let tmp_k: i16;\nif relationship(..., value: tmp_k) { ... tmp_k ... } [else { ... }]`
        if env.can_add_local
            && let V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } = &stmts[i]
            && let Some((k, val_range, _)) = match_relationship_read_expr(idx, cond)
        {
            let bit = 1u8 << k;
            let bctx = ctx.with_out(live_after[i]);
            let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
            if (live_after[i] & bit) == 0
                && (le & bit) == 0
                && !then_body
                    .iter()
                    .any(|s| stmt_blocks_temp_promo(s, k, bctx, env))
                && let Some(if_range) = idx.stmt_range(&stmts[i])
                && !has_comment(&text[if_range.clone()])
                && !edits
                    .iter()
                    .any(|e| e.range.start < if_range.end && if_range.start < e.range.end)
            {
                let then_uses = temp_token_ranges_in_span(idx, val_range.end, if_range.end, k);
                // Exclude any `temp[k]` occurrence inside `else_body` (already known dead there,
                // e.g. a fresh re-assignment in `else_body`).
                let else_start = else_body
                    .first()
                    .and_then(|s| idx.stmt_range(s))
                    .map_or(if_range.end, |r| r.start);
                let uses: Vec<Range<usize>> = then_uses
                    .into_iter()
                    .filter(|r| r.end <= else_start)
                    .collect();
                if !uses.is_empty() {
                    let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                    used_tmp_names.insert(var_name.clone());
                    let mut rewritten = format!("let {var_name}: i16;\n");
                    rewritten.push_str(&text[if_range.start..val_range.start]);
                    rewritten.push_str(&var_name);
                    let mut cursor = val_range.end;
                    for ur in uses {
                        rewritten.push_str(&text[cursor..ur.start]);
                        rewritten.push_str(&var_name);
                        cursor = ur.end;
                    }
                    rewritten.push_str(&text[cursor..if_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: if_range,
                        text: rewritten,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2R-iv: `if !relationship(..., value: temp[k]) { <diverge> } <uses of temp[k] until dead>`
        // -> `let tmp_k: i16;\nif !relationship(..., value: tmp_k) { <diverge> } <uses with tmp_k>`
        if env.can_add_local
            && i + 1 < stmts.len()
            && let V2Stmt::If {
                cond:
                    V2Expr::Unary {
                        op: V2UnaryOp::Not,
                        inner,
                        ..
                    },
                then_body,
                else_body,
                ..
            } = &stmts[i]
            && else_body.is_empty()
            && then_body.last().is_some_and(|s| {
                matches!(
                    s,
                    V2Stmt::Return { .. }
                        | V2Stmt::ReturnError { .. }
                        | V2Stmt::Break { .. }
                        | V2Stmt::Continue { .. }
                )
            })
            && let Some((k, val_range, _)) = match_relationship_read_expr(idx, inner)
        {
            let bit = 1u8 << k;
            let mut end_idx = None;
            for j in (i + 1)..stmts.len() {
                if stmt_blocks_temp_promo(&stmts[j], k, ctx.with_out(live_after[j]), env) {
                    break;
                }
                let redef_kills = idx.temp_set(&stmts[j]).is_some_and(|(tk, _, _)| {
                    tk == k
                        && matches!(
                            &stmts[j],
                            V2Stmt::Assign { value, .. }
                                if expr_temp_read_mask_env(value, env) & bit == 0
                        )
                });
                if redef_kills {
                    break;
                }
                if (live_after[j] & bit) == 0 {
                    end_idx = Some(j);
                    break;
                }
            }
            if let Some(end) = end_idx
                && let Some(if_range) = idx.stmt_range(&stmts[i])
                && let Some(end_range) = idx.stmt_range(&stmts[end])
                && !has_comment(&text[if_range.start..end_range.end])
                && !edits
                    .iter()
                    .any(|e| e.range.start < end_range.end && if_range.start < e.range.end)
            {
                let uses = temp_token_ranges_in_span(idx, if_range.end, end_range.end, k);
                if !uses.is_empty() {
                    let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                    used_tmp_names.insert(var_name.clone());
                    let mut rewritten = format!("let {var_name}: i16;\n");
                    rewritten.push_str(&text[if_range.start..val_range.start]);
                    rewritten.push_str(&var_name);
                    let mut cursor = val_range.end;
                    for ur in uses {
                        rewritten.push_str(&text[cursor..ur.start]);
                        rewritten.push_str(&var_name);
                        cursor = ur.end;
                    }
                    rewritten.push_str(&text[cursor..end_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: if_range.start..end_range.end,
                        text: rewritten,
                        needs_local: true,
                    });
                    continue;
                }
            }
        }

        // 2B & 2R-iii: Dead single-use `temp[k] = expr;` followed by:
        // - `relationship(..., write_flags, value: temp[k])[?];`
        // - `dst <op>= temp[k];`
        // - `if temp[k] <op> rhs {`
        // - `match temp[k] { ... }`
        // - `return temp[k] <op> rhs;`
        if i + 1 < stmts.len()
            && let Some((k, rhs_text, set_range)) = idx.temp_set(&stmts[i])
            && let V2Stmt::Assign {
                value: rhs_expr, ..
            } = &stmts[i]
        {
            let bit = 1u8 << k;
            let dist_in_place = distance_to_written_temp(rhs_expr) == Some(k);
            // `temp[k] = distance_to(...);` followed by `if`/`match`/`return`/`let-if` using
            // `temp[k]` lowers to the EXACT same `get_distance_to(temp[k])` without the redundant
            // `temp[k] := temp[k]` self-copy and with zero extra locals, even when `temp[k]` is
            // live after the statement or followed by potentially-faulting statements!
            if dist_in_place {
                if let V2Stmt::If {
                    span: if_span,
                    cond,
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(if_tok) = idx.tok_at(*if_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                    && let (Some(if_start), Some(lb_end)) =
                        (idx.tok_start(if_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[if_start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Match {
                    span: m_span,
                    scrutinee,
                    ..
                } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Return {
                    value: Some(ret_expr),
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                if let V2Stmt::Let {
                    init: V2Expr::If { cond, .. },
                    ..
                } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
            }
            if (live_after[i + 1] & bit) == 0 {
                // 2R-iii: `temp[k] = simple_expr; relationship(..., write_flags, value: temp[k])[?];`
                if is_simple_relationship_value(rhs_expr)
                    && let Some((rk, val_range, rel_range)) =
                        match_relationship_write_stmt(idx, &stmts[i + 1])
                    && rk == k
                    && !has_comment(&text[set_range.start..rel_range.end])
                {
                    let mut combined = text[rel_range.start..val_range.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[val_range.end..rel_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..rel_range.end,
                        text: combined,
                        needs_local: false,
                    });
                    continue;
                }
                let is_distance = rhs_text.starts_with("distance_to(");
                // 2B-i: `temp[k] = expr; dst <op>= temp[k];` -> `dst <op>= expr;`
                let inline_needs_local = is_distance || !is_atomic_stage_expr(rhs_expr);
                if let V2Stmt::Assign {
                    target,
                    op,
                    value,
                    pad4: None,
                    ..
                } = &stmts[i + 1]
                    && (!inline_needs_local || env.can_add_local)
                    && bare_temp_index(value) == Some(k)
                    && bare_temp_index(target) != Some(k)
                    && expr_temp_read_mask_env(target, env) & bit == 0
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                    && let Some(vr) = idx.index_expr_range(value)
                {
                    let pasted = if *op == V2AssignOp::Set {
                        rhs_text.clone()
                    } else {
                        wrap_expr_for_paste(rhs_expr, &rhs_text)
                    };
                    let mut combined = text[next_range.start..vr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[vr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: inline_needs_local,
                    });
                    continue;
                }
                // 2B-ii: `temp[k] = expr; if temp[k] <op> rhs {` -> `if expr <op> rhs {`
                if (!inline_needs_local || env.can_add_local)
                    && let V2Stmt::If {
                        span: if_span,
                        cond,
                        then_body,
                        else_body,
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                {
                    let bctx = ctx.with_out(live_after[i + 1]);
                    let (lt, _) = backward_temp_liveness_ctx(then_body, bctx, env);
                    let (le, _) = backward_temp_liveness_ctx(else_body, bctx, env);
                    if (lt | le) & bit == 0
                        && let Some(tr) = idx.index_expr_range(temp_node)
                        && let Some(if_tok) = idx.tok_at(*if_span)
                        && let Some(lbrace) = idx.find_depth0_lbrace(if_tok)
                        && let (Some(if_start), Some(lb_end)) =
                            (idx.tok_start(if_tok), idx.tok_end(lbrace))
                        && !has_comment(&text[set_range.start..lb_end])
                    {
                        let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                        let mut combined = text[if_start..tr.start].to_owned();
                        combined.push_str(&pasted);
                        combined.push_str(&text[tr.end..lb_end]);
                        edits.push(BehavioralTempEdit {
                            range: set_range.start..lb_end,
                            text: combined,
                            needs_local: inline_needs_local,
                        });
                        continue;
                    }
                }
                // 2B-iii: `temp[k] = expr; match temp[k] { ... }` -> `match expr { ... }`
                if (!inline_needs_local || env.can_add_local)
                    && let V2Stmt::Match {
                        span: m_span,
                        scrutinee,
                        arms,
                    } = &stmts[i + 1]
                    && bare_temp_index(scrutinee) == Some(k)
                    && arms.iter().all(|a| {
                        let (la, _) = backward_temp_liveness_ctx(
                            &a.body,
                            ctx.with_out(live_after[i + 1]),
                            env,
                        );
                        la & bit == 0
                    })
                    && let Some(sr) = idx.index_expr_range(scrutinee)
                    && let Some(m_tok) = idx.tok_at(*m_span)
                    && let Some(lbrace) = idx.find_depth0_lbrace(m_tok)
                    && let (Some(m_start), Some(lb_end)) =
                        (idx.tok_start(m_tok), idx.tok_end(lbrace))
                    && !has_comment(&text[set_range.start..lb_end])
                {
                    let mut combined = text[m_start..sr.start].to_owned();
                    combined.push_str(&rhs_text);
                    combined.push_str(&text[sr.end..lb_end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..lb_end,
                        text: combined,
                        needs_local: inline_needs_local,
                    });
                    continue;
                }
                // 2B-iv: `temp[k] = expr; return temp[k] <op> rhs;` -> `return expr <op> rhs;`
                if (!is_distance || env.can_add_local)
                    && let V2Stmt::Return {
                        value: Some(ret_expr),
                        ..
                    } = &stmts[i + 1]
                    && (ctx.exit_live & bit) == 0
                    && let Some(temp_node) = find_cond_temp_use(ret_expr, k)
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: is_distance,
                    });
                    continue;
                }
                // 2B-v: `temp[k] = expr; let/const X = if temp[k] <op> rhs { a } else { b };`
                // -> `let/const X = if expr <op> rhs { a } else { b };`
                if (!is_distance || env.can_add_local)
                    && let V2Stmt::Let {
                        init:
                            V2Expr::If {
                                cond,
                                then_value,
                                else_value,
                                ..
                            },
                        ..
                    } = &stmts[i + 1]
                    && let Some(temp_node) = find_cond_temp_use(cond, k)
                    && (expr_temp_read_mask_env(then_value, env)
                        | expr_temp_read_mask_env(else_value, env))
                        & bit
                        == 0
                    && let Some(tr) = idx.index_expr_range(temp_node)
                    && let Some(next_range) = idx.stmt_range(&stmts[i + 1])
                    && !has_comment(&text[set_range.start..next_range.end])
                {
                    let pasted = wrap_expr_for_paste(rhs_expr, &rhs_text);
                    let mut combined = text[next_range.start..tr.start].to_owned();
                    combined.push_str(&pasted);
                    combined.push_str(&text[tr.end..next_range.end]);
                    edits.push(BehavioralTempEdit {
                        range: set_range.start..next_range.end,
                        text: combined,
                        needs_local: is_distance,
                    });
                    continue;
                }
            }
        }

        // 2D & 2E & 2F: Call-site folding in behavioral mode:
        // - All-literal positional `f(temps)` when `temp[0..k]` are dead after the call!
        // - `temp[0..k] = ...; stack_obj = target; ...; call(...)` -> `stack_obj = target; call(e0, ...)`!
        // - Out-of-order `run_tree_by_name` / `generic_call` `args: [...]`!
        if i >= 1
            && let Some(call_expr) = head_call_expr(&stmts[i])
        {
            // Scan backwards across `temp[k] = ...;` and at most one interleaved `stack_obj = <target>;`.
            let (prefix, hoisted_stack) = trailing_temp_prefix_with_stack_obj(idx, stmts, i);
            if !prefix.is_empty() {
                // Verify hoisting safety if `hoisted_stack` is present.
                let hoist_ok = match &hoisted_stack {
                    None => true,
                    Some((_, _, stext_mask, stack_pos)) => {
                        let written_before_stack = prefix
                            .iter()
                            .filter(|(pos, _, _, _)| pos < stack_pos)
                            .fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                        (stext_mask & written_before_stack) == 0
                            && prefix
                                .iter()
                                .filter(|(pos, _, _, _)| pos < stack_pos)
                                .all(|(_, _, _, e)| !expr_reads_stack_obj_or_self(e))
                    }
                };
                if hoist_ok {
                    // 2F: Out-of-order `generic_call` or `RunTreeByName::...run()` (or with hoisted `stack_obj`)
                    let fold_2f_target = if let V2Expr::Call {
                        span,
                        callee,
                        type_args,
                        args,
                    } = call_expr
                        && type_args.is_empty()
                        && matches!(callee.as_ref(), V2Expr::Ident(_, fname) if fname == "generic_call")
                        && args.len() == 1
                        && let Some((_, rparen)) = idx.call_parens(*span)
                        && let Some(rparen_start) = idx.tok_start(rparen)
                    {
                        Some((rparen_start, false))
                    } else if let Some(chain) = crate::v2::lower::extract_builder_chain(call_expr)
                        && chain.noun == "RunTreeByName"
                        && chain.terminal == "run"
                        && !chain.modifiers.iter().any(|&(m, _, _, _)| m == "args")
                        && let Some(dot_start) = idx.method_dot_start(chain.terminal_span)
                    {
                        Some((dot_start, true))
                    } else {
                        None
                    };
                    if let Some((insert_pos, is_builder)) = fold_2f_target {
                        // Check if any trailing suffix of `prefix` is a permutation of `0..m`.
                        let mut best = None;
                        for start in 0..prefix.len() {
                            let slice = &prefix[start..];
                            let m = slice.len();
                            let mask = slice.iter().fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                            if mask == ((1u16 << m) - 1) as u8 {
                                best = Some(start);
                                break;
                            }
                        }
                        if let Some(start) = best {
                            let matched = &prefix[start..];
                            let first_stmt_idx = match &hoisted_stack {
                                Some((_, _, _, spos)) if *spos < matched[0].0 => *spos,
                                _ => matched[0].0,
                            };
                            let has_hoisted = hoisted_stack
                                .as_ref()
                                .is_some_and(|(_, _, _, spos)| *spos > matched[0].0);
                            // Only emit if out of order OR hoisting `stack_obj` (Stage 1 already did in-order!).
                            let in_order = matched
                                .iter()
                                .enumerate()
                                .all(|(p, (_, k, _, _))| usize::from(*k) == p);
                            if (!in_order || has_hoisted)
                                && let Some(first_range) = idx.stmt_range(&stmts[first_stmt_idx])
                                && let Some(call_stmt_range) = idx.stmt_range(&stmts[i])
                                && insert_pos >= call_stmt_range.start
                                && !has_comment(&text[first_range.start..insert_pos])
                            {
                                let mut ordered = vec![String::new(); matched.len()];
                                for (_, k, rhs, _) in matched {
                                    ordered[usize::from(*k)] = rhs.clone();
                                }
                                let mut new_text = String::new();
                                if let Some((_, stext, _, spos)) = &hoisted_stack
                                    && *spos >= first_stmt_idx
                                {
                                    new_text.push_str(stext);
                                    new_text.push('\n');
                                }
                                new_text.push_str(&text[call_stmt_range.start..insert_pos]);
                                if is_builder {
                                    new_text.push_str(&format!(".args([{}])", ordered.join(", ")));
                                } else {
                                    new_text.push_str(&format!(", [{}]", ordered.join(", ")));
                                }
                                let needs_loc = matched.iter().any(|(_, _, _, e)| {
                                    matches!(
                                        e,
                                        V2Expr::Binary { .. }
                                            | V2Expr::If { .. }
                                            | V2Expr::Match { .. }
                                    )
                                });
                                edits.push(BehavioralTempEdit {
                                    range: first_range.start..insert_pos,
                                    text: new_text,
                                    needs_local: needs_loc,
                                });
                                continue;
                            }
                        }
                    }

                    // 2D & 2E: Parameterized `callee([sim,] temps)` call with dead temps,
                    // out-of-order non-constant staging (preserves exact final temp[0..k] values
                    // even when live-out!), or hoisted `stack_obj`.
                    if let Some((key, call_span, args, _)) =
                        classify_call(call_expr, env.private_names)
                        && let Some(has_sim) = is_temps_call_args(args)
                        && let Some(slots) = env.declared.get(&key)
                    {
                        let expected = param_temp_slots(slots);
                        if !expected.is_empty() && prefix.len() >= expected.len() {
                            let matched = &prefix[prefix.len() - expected.len()..];
                            let exp_mask = expected.iter().fold(0u8, |a, &k| a | (1u8 << k));
                            let got_mask =
                                matched.iter().fold(0u8, |a, (_, k, _, _)| a | (1u8 << k));
                            let has_temp_only =
                                slots.iter().all(|s| matches!(s, AbiParamSlot::Temp(_)));
                            let has_non_lit = matched.iter().any(|(_, _, _, e)| {
                                !matches!(e, V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Path(..))
                                    && !(matches!(
                                        e,
                                        V2Expr::Unary {
                                            op: V2UnaryOp::Neg,
                                            inner,
                                            ..
                                        } if matches!(inner.as_ref(), V2Expr::Int(..))
                                    ))
                            });
                            let reorders_safely = (has_non_lit || expected.len() > 4)
                                && matched.iter().all(|(_, _, _, e)| {
                                    (expr_temp_read_mask_env(e, env) & exp_mask) == 0
                                });
                            let first_stmt_idx = match &hoisted_stack {
                                Some((_, _, _, spos)) if *spos < matched[0].0 => *spos,
                                _ => matched[0].0,
                            };
                            let has_hoisted = hoisted_stack
                                .as_ref()
                                .is_some_and(|(_, _, _, spos)| *spos > matched[0].0);
                            if got_mask == exp_mask
                                && (has_temp_only || reorders_safely || has_hoisted)
                                && let Some(first_range) = idx.stmt_range(&stmts[first_stmt_idx])
                                && let Some(call_stmt_range) = idx.stmt_range(&stmts[i])
                                && let Some((clp, crp)) = idx.call_parens(call_span)
                                && let (Some(clp_end), Some(crp_start)) =
                                    (idx.tok_end(clp), idx.tok_start(crp))
                                && !has_comment(&text[first_range.start..crp_start])
                            {
                                let by_slot: BTreeMap<u8, &str> = matched
                                    .iter()
                                    .map(|(_, k, rhs, _)| (*k, rhs.as_str()))
                                    .collect();
                                let arg_text = expected
                                    .iter()
                                    .map(|k| by_slot[k])
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let new_args = if has_sim {
                                    format!("sim, {arg_text}")
                                } else {
                                    arg_text
                                };
                                let mut new_text = String::new();
                                if let Some((_, stext, _, spos)) = &hoisted_stack
                                    && *spos >= first_stmt_idx
                                {
                                    new_text.push_str(stext);
                                    new_text.push('\n');
                                }
                                new_text.push_str(&text[call_stmt_range.start..clp_end]);
                                new_text.push_str(&new_args);
                                edits.push(BehavioralTempEdit {
                                    range: first_range.start..crp_start,
                                    text: new_text,
                                    needs_local: has_non_lit,
                                });
                                continue;
                            }
                        }
                    }
                }
            }
        }
    }

    // 2C: Multi-use dead `temp[k]` live-range promotion to a local `let tmp_k = ...;`!
    // Matches `temp[k] = expr;`, `random_into(temp[k], range)[?];`, or read-mode
    // `relationship(..., value: temp[k])[?];` followed by statements in `i+1..=end` that
    // use/mutate `temp[k]` (with no blocking call/raw/exit) and end with `temp[k]` dead
    // (`live_after[end] & (1 << k) == 0`).
    if env.can_add_local {
        enum PromoStart {
            Assign(u8, String, Range<usize>),
            RelRead(u8, Range<usize>, Range<usize>),
        }
        let mut i = 0usize;
        while i < stmts.len() {
            let start_def: Option<PromoStart> = if let Some((k, rhs, r)) = idx.temp_set(&stmts[i]) {
                Some(PromoStart::Assign(k, rhs, r))
            } else if let Some((k, _, range_text, r)) = match_random_into_temp(idx, &stmts[i]) {
                Some(PromoStart::Assign(k, format!("random({range_text})"), r))
            } else if let Some(RelReadStmt {
                temp: k,
                val_range: vr,
                stmt_range: r,
                fail_if_missing,
                is_try,
            }) = match_relationship_read_stmt(idx, &stmts[i])
                && (is_try || !fail_if_missing)
            {
                Some(PromoStart::RelRead(k, vr, r))
            } else {
                None
            };
            if let Some(start) = start_def {
                let (k, def_range) = match &start {
                    PromoStart::Assign(k, _, r) | PromoStart::RelRead(k, _, r) => (*k, r.clone()),
                };
                let bit = 1u8 << k;
                // Find the earliest `end > i` where `temp[k]` is dead after `stmts[end]` and no
                // statement in `i+1..=end` blocks promoting `temp[k]`.
                let mut end_idx = None;
                for j in (i + 1)..stmts.len() {
                    if stmt_blocks_temp_promo(&stmts[j], k, ctx.with_out(live_after[j]), env) {
                        break;
                    }
                    // A fresh independent re-def of `temp[k]` starts a new live range; if
                    // `temp[k]` wasn't dead before it, it reads `temp[k]` on the RHS and IS
                    // part of the same live range!
                    let redef_kills = idx.temp_set(&stmts[j]).is_some_and(|(tk, _, _)| {
                        tk == k
                            && matches!(
                                &stmts[j],
                                V2Stmt::Assign { value, .. } if expr_temp_read_mask_env(value, env) & bit == 0
                            )
                    }) || match_random_into_temp(idx, &stmts[j]).is_some_and(
                        |(tk, _, _, _)| {
                            tk == k && expr_temp_read_mask_stmt(&stmts[j]) & bit == 0
                        },
                    );
                    if redef_kills {
                        break;
                    }
                    if (live_after[j] & bit) == 0 {
                        end_idx = Some(j);
                        break;
                    }
                }
                if let Some(end) = end_idx
                    && let Some(end_range) = idx.stmt_range(&stmts[end])
                    && !has_comment(&text[def_range.start..end_range.end])
                    && !edits
                        .iter()
                        .any(|e| e.range.start < end_range.end && def_range.start < e.range.end)
                {
                    let uses = temp_token_ranges_in_span(idx, def_range.end, end_range.end, k);
                    if !uses.is_empty() {
                        let var_name = idx.fresh_name(&format!("tmp_{k}"), used_tmp_names);
                        used_tmp_names.insert(var_name.clone());
                        let mut rewritten = match start {
                            PromoStart::Assign(_, init_expr, _) => {
                                format!("let {var_name} = {init_expr};")
                            }
                            PromoStart::RelRead(_, vr, r) => {
                                let mut s = format!("let {var_name}: i16;\n");
                                s.push_str(&text[r.start..vr.start]);
                                s.push_str(&var_name);
                                s.push_str(&text[vr.end..r.end]);
                                s
                            }
                        };
                        let mut cursor = def_range.end;
                        for ur in uses {
                            rewritten.push_str(&text[cursor..ur.start]);
                            rewritten.push_str(&var_name);
                            cursor = ur.end;
                        }
                        rewritten.push_str(&text[cursor..end_range.end]);
                        edits.push(BehavioralTempEdit {
                            range: def_range.start..end_range.end,
                            text: rewritten,
                            needs_local: true,
                        });
                        i = end + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    // Recurse into child blocks with exact loop-aware post-statement liveness.
    for (i, s) in stmts.iter().enumerate() {
        let post = live_after[i];
        let post_ctx = ctx.with_out(post);
        match s {
            V2Stmt::If {
                then_body,
                else_body,
                ..
            }
            | V2Stmt::IfLetSome {
                then_body,
                else_body,
                ..
            } => {
                collect_behavioral_block_edits(
                    idx,
                    then_body,
                    post_ctx,
                    env,
                    used_tmp_names,
                    edits,
                );
                collect_behavioral_block_edits(
                    idx,
                    else_body,
                    post_ctx,
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::LetSome { else_body, .. } => {
                collect_behavioral_block_edits(
                    idx,
                    else_body,
                    LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::While { body, label, .. } => {
                let loop_in = stmt_temp_live_in_ctx(s, post_ctx, env);
                let break_target = if label.is_some() { 0xFF } else { post };
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: 0,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
            }
            V2Stmt::ForEach {
                body,
                else_body,
                label,
                ..
            } => {
                let loop_in = stmt_temp_live_in_ctx(s, post_ctx, env);
                let break_target = if label.is_some() { 0xFF } else { post };
                let bctx = LiveCtx {
                    live_out: loop_in,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: break_target,
                    cont_live: loop_in,
                    loop_depth: 0,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
                if let Some(eb) = else_body {
                    collect_behavioral_block_edits(idx, eb, post_ctx, env, used_tmp_names, edits);
                }
            }
            V2Stmt::Block { body, .. } => {
                let bctx = LiveCtx {
                    live_out: post,
                    exit_live: ctx.exit_live,
                    ret_temp: ctx.ret_temp,
                    break_live: post | ctx.break_live,
                    cont_live: ctx.cont_live,
                    loop_depth: ctx.loop_depth,
                };
                collect_behavioral_block_edits(idx, body, bctx, env, used_tmp_names, edits);
            }
            V2Stmt::WithLock { body, .. } | V2Stmt::Defer { body, .. } => {
                collect_behavioral_block_edits(
                    idx,
                    body,
                    LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                    env,
                    used_tmp_names,
                    edits,
                );
            }
            V2Stmt::Expr { expr, .. } => {
                for b in crate::v2::specialize::closure_bodies(expr) {
                    collect_behavioral_block_edits(
                        idx,
                        b,
                        LiveCtx::for_tree(ctx.exit_live, ctx.ret_temp),
                        env,
                        used_tmp_names,
                        edits,
                    );
                }
            }
            V2Stmt::Match { arms, .. } => {
                for a in arms {
                    collect_behavioral_block_edits(
                        idx,
                        &a.body,
                        post_ctx,
                        env,
                        used_tmp_names,
                        edits,
                    );
                }
            }
            _ => {}
        }
    }
}

/// Scans backwards from `call_idx` collecting distinct `temp[k] = expr;` assignments plus
/// at most one interleaved `stack_obj = <rhs>;` assignment.
#[allow(clippy::type_complexity)]
fn trailing_temp_prefix_with_stack_obj<'a>(
    idx: &SourceIndex,
    stmts: &'a [V2Stmt],
    call_idx: usize,
) -> (
    Vec<(usize, u8, String, &'a V2Expr)>,
    Option<(Range<usize>, String, u8, usize)>,
) {
    let mut rev: Vec<(usize, u8, String, &'a V2Expr)> = Vec::new();
    let mut seen_mask = 0u8;
    let mut hoisted: Option<(Range<usize>, String, u8, usize)> = None;
    let mut j = call_idx;
    while j > 0 {
        j -= 1;
        if let Some((k, rhs_text, _)) = idx.temp_set(&stmts[j])
            && let V2Stmt::Assign { value, .. } = &stmts[j]
        {
            let bit = 1u8 << k;
            if seen_mask & bit != 0 {
                break;
            }
            seen_mask |= bit;
            rev.push((j, k, rhs_text, value));
            continue;
        }
        if hoisted.is_none()
            && let Some((sr, stext, smask)) = is_pure_stack_obj_assign(&stmts[j], idx)
        {
            hoisted = Some((sr, stext, smask, j));
            continue;
        }
        break;
    }
    rev.reverse();
    (rev, hoisted)
}

fn expr_temp_read_mask_stmt(s: &V2Stmt) -> u8 {
    match s {
        V2Stmt::Expr { expr, .. } => expr_temp_read_mask(expr),
        V2Stmt::Assign { value, .. } => expr_temp_read_mask(value),
        _ => 0xFF,
    }
}

/// Whether `s` may implicitly read or clobber `temp[k]` (preventing safe promotion of
/// `temp[k]` to a local variable across `s`).
fn stmt_blocks_temp_promo(s: &V2Stmt, k: u8, ctx: LiveCtx, env: &BehBlockEnv<'_>) -> bool {
    let bit = 1u8 << k;
    let callee_blocks = |callee: &V2Expr, args: &[CallArg]| -> bool {
        if let V2Expr::Ident(_, callee_name) = callee
            && (is_temp_independent_builtin(callee_name) || callee_name == "alter_budget")
        {
            return false;
        }
        if let Some(cid) = resolve_callee_id(callee, env)
            && let Some(&(mr, mw)) = env.callee_temp_effects.get(&cid)
            && is_temps_call_args(args).is_none()
            && ((mr | mw) & bit) == 0
        {
            return false;
        }
        true
    };
    let method_blocks = |method: &str, args: &[CallArg]| -> bool {
        if is_temp_independent_builtin(method) {
            return false;
        }
        if let Some(&cid) = env.private_ids.get(method)
            && let Some(&(mr, mw)) = env.callee_temp_effects.get(&cid)
            && is_temps_call_args(args).is_none()
            && ((mr | mw) & bit) == 0
        {
            return false;
        }
        true
    };
    let expr_blocks = |e: &V2Expr| -> bool {
        fn walk(
            e: &V2Expr,
            k: u8,
            callee_blocks: &dyn Fn(&V2Expr, &[CallArg]) -> bool,
            method_blocks: &dyn Fn(&str, &[CallArg]) -> bool,
        ) -> bool {
            match e {
                V2Expr::Call { callee, args, .. } => {
                    callee_blocks(callee, args)
                        || args
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::MethodCall {
                    receiver,
                    method,
                    args,
                    ..
                } => {
                    if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                        let builder_blocked = if is_temp_independent_builder(chain.noun) {
                            false
                        } else if chain.noun == "Headline" {
                            let reads_t0 = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                                m == "options"
                                    && margs
                                        .first()
                                        .and_then(|a| eval_lit_i64(&a.value))
                                        .is_none_or(|v| (v & 0x1000) != 0)
                            });
                            k == 0 && reads_t0
                        } else {
                            true
                        };
                        return builder_blocked
                            || chain
                                .ctor_args
                                .iter()
                                .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                            || chain.modifiers.iter().any(|&(_, margs, _, _)| {
                                margs
                                    .iter()
                                    .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                            })
                            || chain
                                .terminal_args
                                .iter()
                                .any(|a| walk(&a.value, k, callee_blocks, method_blocks));
                    }
                    method_blocks(method, args)
                        || walk(receiver, k, callee_blocks, method_blocks)
                        || args
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::Field { base, .. } => walk(base, k, callee_blocks, method_blocks),
                V2Expr::Index { base, index, .. } => {
                    walk(base, k, callee_blocks, method_blocks)
                        || walk(index, k, callee_blocks, method_blocks)
                }
                V2Expr::Deref { inner, .. }
                | V2Expr::MutRef { inner, .. }
                | V2Expr::Unary { inner, .. }
                | V2Expr::Try { inner, .. } => walk(inner, k, callee_blocks, method_blocks),
                V2Expr::Binary { lhs, rhs, .. } => {
                    walk(lhs, k, callee_blocks, method_blocks)
                        || walk(rhs, k, callee_blocks, method_blocks)
                }
                V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items
                    .iter()
                    .any(|x| walk(x, k, callee_blocks, method_blocks)),
                V2Expr::If {
                    cond,
                    then_value,
                    else_value,
                    ..
                } => {
                    walk(cond, k, callee_blocks, method_blocks)
                        || walk(then_value, k, callee_blocks, method_blocks)
                        || walk(else_value, k, callee_blocks, method_blocks)
                }
                V2Expr::Match {
                    scrutinee, arms, ..
                } => {
                    walk(scrutinee, k, callee_blocks, method_blocks)
                        || arms
                            .iter()
                            .any(|a| walk(&a.value, k, callee_blocks, method_blocks))
                }
                V2Expr::Block { .. } | V2Expr::Closure { .. } => true,
                _ => false,
            }
        }
        walk(e, k, &callee_blocks, &method_blocks)
    };
    match s {
        V2Stmt::RawAir { .. } | V2Stmt::ReturnError { .. } => true,
        V2Stmt::Return { value, .. } => {
            let ret_overwrites = value.is_some() && ctx.ret_temp == Some(k);
            (!ret_overwrites && (ctx.exit_live & bit) != 0)
                || value.as_ref().is_some_and(expr_blocks)
        }
        V2Stmt::Break { label: None, .. } => (ctx.break_live & bit) != 0,
        V2Stmt::Continue { label: None, .. } => (ctx.cont_live & bit) != 0,
        V2Stmt::Break { label: Some(_), .. } | V2Stmt::Continue { label: Some(_), .. } => true,
        V2Stmt::Assign { target, value, .. } => expr_blocks(target) || expr_blocks(value),
        V2Stmt::Let { init, .. } => expr_blocks(init),
        V2Stmt::LetUninit { .. } => false,
        V2Stmt::Expr { expr, .. } => expr_blocks(expr),
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_blocks(cond)
                || then_body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
                || else_body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
        }
        V2Stmt::While {
            cond, body, label, ..
        } => {
            let bctx = LiveCtx {
                break_live: if label.is_some() { 0xFF } else { ctx.live_out },
                ..ctx
            };
            expr_blocks(cond)
                || body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, bctx, env))
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            label,
            ..
        } => {
            let iter_blocked = match iter {
                ForEachIter::ObjectsByGuid(e) => expr_blocks(e),
                ForEachIter::Range {
                    start, end, temp, ..
                } => temp.is_some_and(|tk| tk == k) || expr_blocks(start) || expr_blocks(end),
                _ => false,
            };
            let bctx = LiveCtx {
                break_live: if label.is_some() { 0xFF } else { ctx.live_out },
                ..ctx
            };
            iter_blocked
                || body
                    .iter()
                    .any(|st| stmt_blocks_temp_promo(st, k, bctx, env))
                || else_body
                    .as_ref()
                    .is_some_and(|eb| eb.iter().any(|st| stmt_blocks_temp_promo(st, k, ctx, env)))
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_blocks(scrutinee)
                || arms.iter().any(|a| {
                    a.body
                        .iter()
                        .any(|st| stmt_blocks_temp_promo(st, k, ctx, env))
                })
        }
        V2Stmt::Block { body, .. } => body
            .iter()
            .any(|st| stmt_blocks_temp_promo(st, k, ctx, env)),
        _ => true,
    }
}

/// Finds all exact `temp[k]` token byte ranges within byte span `start..end`.
fn temp_token_ranges_in_span(
    idx: &SourceIndex,
    start: usize,
    end: usize,
    k: u8,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 3 < idx.tokens.len() {
        let Some(off) = idx.tok_start(i) else {
            i += 1;
            continue;
        };
        if off < start {
            i += 1;
            continue;
        }
        if off >= end {
            break;
        }
        if matches!(&idx.tokens[i].kind, K::Ident(w) if w == "temp")
            && matches!(idx.tokens[i + 1].kind, K::LBracket)
            && matches!(idx.tokens[i + 2].kind, K::Int(v) if v == i64::from(k))
            && matches!(idx.tokens[i + 3].kind, K::RBracket)
            && let Some(e) = idx.tok_end(i + 3)
            && e <= end
        {
            out.push(off..e);
            i += 4;
            continue;
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn zero_temp_cache_reuses_parse_across_unchanged_passes_and_rebuilds_on_change() {
        let src = r#"object "Widget" {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        temp[0] = 5;
        play_sound("beep");
        return;
    }
}
"#;
        let mut cache = ZeroTempCache::default();
        assert_eq!(cache.build_count(), 0);

        let r1 = builtin_temp_arg_rewrites_with_cache(src, &mut cache);
        assert_eq!(cache.build_count(), 1);
        assert_eq!(r1, builtin_temp_arg_rewrites(src));

        let r2 = distance_and_if_expr_rewrites_with_cache(src, &mut cache);
        assert_eq!(
            cache.build_count(),
            1,
            "second pass on identical source must reuse cached AST + SourceIndex"
        );
        assert_eq!(r2, distance_and_if_expr_rewrites(src));

        let mutated = src.replace("temp[0] = 5;", "temp[0] = 6;");
        let r3 = builtin_temp_arg_rewrites_with_cache(&mutated, &mut cache);
        assert_eq!(
            cache.build_count(),
            2,
            "mutated source must invalidate and rebuild cache"
        );
        assert_eq!(r3, builtin_temp_arg_rewrites(&mutated));
    }
}
