//! `collapsible_else_if`, `while_true`, guard and `if` chains, enum wildcards, dropped bool calls and loop exits.

use super::same_branches::and_operand;
use super::*;

/// One level of a `collapsible_if` nest ([`FileLinter::collapsible_if_step`]): the outer
/// `if`'s span and bounds, the inner `if` and its bounds, and the byte offsets of a temp
/// binding the outer level opens on ([`FileLinter::lead_decl`]).
type IfStep<'a> = (
    Span,
    IfBounds,
    &'a V2Stmt,
    IfBounds,
    Option<(usize, usize, usize)>,
);

/// The most atomic tests a guarded mixed `collapsible_if` join writes: one holding a
/// parenthesized `||` group (v3.3 Wave 7H-3). A join of `&&`s alone has no cap.
pub(super) const MAX_MIXED_JOIN_TESTS: usize = 5;

/// What the test `e` of one `collapsible_if` level adds to the join: its atomic tests and its
/// `||` groups, each a flat `||` of simple tests that the join writes parenthesized (a group
/// inside a group, `a && (b || (c && d))`, is never written). `None` for a test no join
/// takes: a `||` holding a `&&`, a negated compound, a test holding a block, `if`, `match`
/// or closure.
pub(super) fn join_terms(e: &V2Expr) -> Option<(usize, usize)> {
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And,
            rhs,
            ..
        } => {
            let (a, g) = join_terms(lhs)?;
            let (b, h) = join_terms(rhs)?;
            Some((a + b, g + h))
        }
        V2Expr::Binary {
            op: V2BinOp::Or, ..
        } => is_flat_logic_cond(e, V2BinOp::Or).then(|| (or_tests(e), 1)),
        _ => is_simple_logic_leaf(e).then_some((1, 0)),
    }
}

/// The tests of the flat `||` chain `e`.
fn or_tests(e: &V2Expr) -> usize {
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::Or,
            rhs,
            ..
        } => or_tests(lhs) + or_tests(rhs),
        _ => 1,
    }
}

/// Whether a join of `tests` atomic tests and `groups` parenthesized `||` groups reads
/// plainly: `&&`s alone, or one group among at most [`MAX_MIXED_JOIN_TESTS`] tests.
pub(super) fn join_reads_plainly(tests: usize, groups: usize) -> bool {
    groups == 0 || (groups == 1 && tests <= MAX_MIXED_JOIN_TESTS)
}

impl FileLinter<'_> {
    /// `collapsible_else_if`: `else { if .. }`, an `else` block holding one `if` and
    /// nothing else, where `else if ..` says the same. `inner` is the `if` the `else` holds.
    ///
    /// The parser reads both spellings to the same tree, so the AST cannot tell them apart:
    /// the tokens around `inner` do. Reported only when the `if` and its `else` chain are
    /// the whole block, and no comment sits where the collapse drops text (between `else`,
    /// `{` and `if`, or between the chain's last `}` and the block's `}`).
    pub(super) fn collapsible_else_if(&mut self, inner: Span) {
        let toks = self.tokens;
        if self.else_named {
            return;
        }
        let at =
            toks.partition_point(|t| (t.span.line, t.span.column) < (inner.line, inner.column));
        if at < 2 || !is_kw(toks.get(at), "if") {
            return;
        }
        let (open, else_at) = (at - 1, at - 2);
        if toks[open].kind != TokenKind::LBrace || !is_kw(toks.get(else_at), "else") {
            return;
        }
        let Some(end) = if_chain_end(toks, at) else {
            return;
        };
        let close = end + 1;
        if toks.get(close).map(|t| &t.kind) != Some(&TokenKind::RBrace) {
            return;
        }
        let offset = |i: usize| self.offset(toks[i].span);
        let (Some(e), Some(o), Some(f), Some(x), Some(c)) = (
            offset(else_at),
            offset(open),
            offset(at),
            offset(end),
            offset(close),
        ) else {
            return;
        };
        let blank = |from: usize, to: usize| {
            from <= to
                && self
                    .source
                    .get(from..to)
                    .is_some_and(|gap| gap.trim().is_empty())
        };
        if !(blank(e + 4, o) && blank(o + 1, f) && blank(x + 1, c)) {
            return;
        }
        let fix = (self.source.get(e..e + 4) == Some("else")
            && self.source.get(o..=o) == Some("{")
            && self.source.get(x..=x) == Some("}")
            && self.source.get(c..=c) == Some("}")
            && e + 4 <= f
            && x <= c)
            .then(|| LintFix {
                edits: vec![
                    TextEdit {
                        start: e + 4,
                        end: f,
                        replacement: " ".to_owned(),
                    },
                    TextEdit {
                        start: x + 1,
                        end: c + 1,
                        replacement: String::new(),
                    },
                ],
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        self.emit_with_fix(
            COLLAPSIBLE_ELSE_IF,
            toks[else_at].span,
            "this `else` block holds only an `if`".to_owned(),
            Some(
                "write `else if ..`: drop the `else` block's braces; it parses to the same tree"
                    .to_owned(),
            ),
            None,
            None,
            fix,
        );
    }

    /// Exact byte edit turning `while true` (or `while (true)`) at `span` into `loop`.
    pub(super) fn while_true_fix(&self, span: Span) -> Option<LintFix> {
        let toks = self.tokens;
        let at = self.token_at(span)?;
        if !is_kw(toks.get(at), "while") {
            return None;
        }
        let w_start = self.offset(toks[at].span)?;
        if self.source.get(w_start..w_start + 5) != Some("while") {
            return None;
        }
        let end = if is_kw(toks.get(at + 1), "true") {
            let t_start = self.offset(toks[at + 1].span)?;
            if self.source.get(t_start..t_start + 4) != Some("true") {
                return None;
            }
            t_start + 4
        } else if toks.get(at + 1).map(|t| &t.kind) == Some(&TokenKind::LParen)
            && is_kw(toks.get(at + 2), "true")
            && toks.get(at + 3).map(|t| &t.kind) == Some(&TokenKind::RParen)
        {
            let rp = self.offset(toks[at + 3].span)?;
            if self.source.get(rp..=rp) != Some(")") {
                return None;
            }
            rp + 1
        } else {
            return None;
        };
        if self.source.get(w_start..end).is_none_or(has_comment) {
            return None;
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start: w_start,
                end,
                replacement: "loop".to_owned(),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }

    /// Byte bounds `(if_start, cond_start, body_open, body_close)` of a plain `if <cond> { .. }`
    /// statement with no trailing `else` token (including an empty `else {}`).
    fn plain_if_bounds(&self, span: Span) -> Option<(usize, usize, usize, usize)> {
        let toks = self.tokens;
        let at = toks.partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
        if !is_kw(toks.get(at), "if") {
            return None;
        }
        let mut depth = 0i32;
        let mut open_idx = None;
        for (k, t) in toks.iter().enumerate().skip(at + 1) {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                TokenKind::LBrace if depth == 0 => {
                    open_idx = Some(k);
                    break;
                }
                TokenKind::RBrace | TokenKind::Semicolon | TokenKind::Eof => return None,
                _ => {}
            }
        }
        let open_idx = open_idx?;
        let close_idx = *self.brace_pairs.get(&open_idx)?;
        if is_kw(toks.get(close_idx + 1), "else") {
            return None;
        }
        let if_start = self.offset(toks[at].span)?;
        let cond_start = if_start + 2;
        let body_open = self.offset(toks[open_idx].span)?;
        let body_close = self.offset(toks[close_idx].span)?;
        (cond_start <= body_open && body_open < body_close)
            .then_some((if_start, cond_start, body_open, body_close))
    }

    /// `collapsible_guard_chain`: consecutive sibling `if c1 { X } if c2 { X } ...` where `X`
    /// is the same unconditionally diverging jump (`return true;`, `return false;`, `break;`,
    /// `continue;`, `break 'lbl;`, `continue 'lbl;`), with no intervening comments or attributes,
    /// and homogeneous `||`-flattenable conditions that compile to the exact same bytes.
    pub(super) fn collapsible_guard_chains(&mut self, list: &[V2Stmt], elif: bool) {
        let mut i = usize::from(elif);
        while i < list.len() {
            let Some((first_span, first_jump, first_if, first_cond, first_open, first_close)) =
                self.guard_chain_item(&list[i])
            else {
                i += 1;
                continue;
            };
            let mut prev_close = first_close;
            let mut conds = vec![self.source[first_cond..first_open].trim()];
            let mut count = 1usize;
            while i + count < list.len() {
                let Some((_, next_jump, next_if, next_cond, next_open, next_close)) =
                    self.guard_chain_item(&list[i + count])
                else {
                    break;
                };
                if next_jump != first_jump {
                    break;
                }
                if !self
                    .source
                    .get(prev_close + 1..next_if)
                    .is_some_and(|gap| gap.trim().is_empty())
                {
                    break;
                }
                conds.push(self.source[next_cond..next_open].trim());
                prev_close = next_close;
                count += 1;
            }
            if count >= 2 {
                let combined = conds.join(" || ");
                let first_body = &self.source[first_open..=first_close];
                let replacement = format!("if {combined} {first_body}");
                let jump_text = first_jump.display();
                self.secondary = true;
                self.propose(
                    COLLAPSIBLE_GUARD_CHAIN,
                    first_span,
                    format!("{count} consecutive `if` guards share the same `{jump_text}` body"),
                    format!("combine their conditions with `||`: `if c1 || c2 {{ {jump_text} }}`"),
                    format!("if {combined} {{ {jump_text} }}"),
                    vec![TextEdit {
                        start: first_if,
                        end: prev_close + 1,
                        replacement,
                    }],
                    None,
                );
                self.secondary = false;
                i += count;
            } else {
                i += 1;
            }
        }
    }

    fn guard_chain_item<'a>(
        &self,
        s: &'a V2Stmt,
    ) -> Option<(Span, GuardJump<'a>, usize, usize, usize, usize)> {
        let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = s
        else {
            return None;
        };
        if !else_body.is_empty() || then_body.len() != 1 || self.in_cancel_loop > 0 {
            return None;
        }
        let jump = guard_jump(&then_body[0])?;
        if matches!(jump, GuardJump::Break(_) | GuardJump::Continue(_))
            && (self.body_has_glue || self.in_block > 0)
        {
            return None;
        }
        if !is_flat_logic_cond(cond, V2BinOp::Or) {
            return None;
        }
        let (if_start, cond_start, body_open, body_close) = self.plain_if_bounds(*span)?;
        if self
            .source
            .get(cond_start..body_open)
            .is_none_or(has_comment)
            || self
                .source
                .get(body_open + 1..body_close)
                .is_none_or(has_comment)
        {
            return None;
        }
        Some((*span, jump, if_start, cond_start, body_open, body_close))
    }

    /// Whether `s` and its single inner statement form an eligible `if a { if b { .. } }` pair
    /// (no `else`, no comments/attributes between headers or closing braces, homogeneous `&&`
    /// conditions). Used both to walk contiguous eligible chains and to suppress duplicate
    /// warnings on inner levels of a 3+-deep nest. Either level may be an `if let`, a link of
    /// the Rust 2024 `let` chain the pair joins to ([`Self::let_link`]). With `lead`, the outer
    /// level may open on a temp binding's declaration, `#[temp(k)] let [mut] x: i16;`, given
    /// back as its byte offsets ([`Self::lead_decl`]) for the join to write before the joined
    /// `if`.
    fn collapsible_if_step<'a>(&self, s: &'a V2Stmt, lead: bool) -> Option<IfStep<'a>> {
        let (V2Stmt::If {
            span: outer_span,
            then_body,
            else_body: outer_else,
            ..
        }
        | V2Stmt::IfLetSome {
            span: outer_span,
            then_body,
            else_body: outer_else,
            ..
        }) = s
        else {
            return None;
        };
        let (decl, inner) = match &then_body[..] {
            [inner] if outer_else.is_empty() => (None, inner),
            [decl, inner] if lead && outer_else.is_empty() => (Some(decl), inner),
            _ => return None,
        };
        let (V2Stmt::If {
            span: inner_span,
            else_body: inner_else,
            ..
        }
        | V2Stmt::IfLetSome {
            span: inner_span,
            else_body: inner_else,
            ..
        }) = inner
        else {
            return None;
        };
        if !inner_else.is_empty() || !self.chain_link(s) || !self.chain_link(inner) {
            return None;
        }
        let outer_bounds = self.plain_if_bounds(*outer_span)?;
        let inner_bounds = self.plain_if_bounds(*inner_span)?;
        let (_, outer_cond_start, outer_open, outer_close) = outer_bounds;
        let (inner_if, inner_cond_start, inner_open, inner_close) = inner_bounds;
        let blank = |from: usize, to: usize| {
            from <= to
                && self
                    .source
                    .get(from..to)
                    .is_some_and(|gap| gap.trim().is_empty())
        };
        let decl = match decl {
            Some(decl) => Some(self.lead_decl(decl, *outer_span, outer_open)?),
            None => None,
        };
        let (gap_to, gap_from) = decl.map_or((inner_if, outer_open + 1), |(at, _, end)| (at, end));
        if !(blank(outer_open + 1, gap_to)
            && blank(gap_from, inner_if)
            && blank(inner_close + 1, outer_close)
            && self
                .source
                .get(outer_cond_start..outer_open)
                .is_some_and(|s| !has_comment(s))
            && self
                .source
                .get(inner_cond_start..inner_open)
                .is_some_and(|s| !has_comment(s)))
        {
            return None;
        }
        Some((*outer_span, outer_bounds, inner, inner_bounds, decl))
    }

    /// The byte offsets of `decl`'s attribute, its `let` and its end (past the `;`), the
    /// declaration a `collapsible_if` level opens on, when the join may write it before the
    /// joined `if` (`outer`, its body opening at byte `outer_open`): an uninitialized temp
    /// binding,
    /// `#[temp(k)] let [mut] x: i16;` spelled plainly, whose name nothing else in reach of
    /// its new scope spells. The binding then covers the joined test, whose read on the right
    /// of `&&` the compiler takes (v3.3 Wave 7J-1), and no name meets another.
    fn lead_decl(
        &self,
        decl: &V2Stmt,
        outer: Span,
        outer_open: usize,
    ) -> Option<(usize, usize, usize)> {
        let V2Stmt::LetUninit {
            span,
            name,
            ty: V2Type::I16,
            slot: None,
            param: None,
            temp: Some(k),
            ..
        } = decl
        else {
            return None;
        };
        // Its span opens on the attribute.
        let toks = self.tokens;
        let first_tok = self.token_at(*span)?;
        let semi = toks[first_tok..]
            .iter()
            .position(|t| t.kind == TokenKind::Semicolon)?
            + first_tok;
        let at = (first_tok..semi).find(|&i| is_kw(toks.get(i), "let"))?;
        let start = self.offset(*span)?;
        let let_start = self.offset(toks[at].span)?;
        if self.source.get(start..let_start)?.trim_end() != format!("#[temp({k})]") {
            return None;
        }
        // `outer` opens a statement of a braced block, with nothing (a comment, a lint
        // directive, an attribute) before it that the moved declaration would come under.
        let first = self.token_at(outer)?;
        let before = toks.get(first.checked_sub(1)?)?;
        if !matches!(
            before.kind,
            TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
        ) || !self
            .source
            .get(self.offset(before.span)? + 1..self.offset(toks[first].span)?)
            .is_some_and(|gap| gap.trim().is_empty())
        {
            return None;
        }
        let outer_open =
            (first..toks.len()).find(|&i| self.offset(toks[i].span) == Some(outer_open))?;
        let outer_close = *self.brace_pairs.get(&outer_open)?;
        let enclosing = |at: usize| {
            let mut depth = 0usize;
            (0..at).rev().find(|&i| match toks[i].kind {
                TokenKind::RBrace => {
                    depth += 1;
                    false
                }
                TokenKind::LBrace if depth == 0 => true,
                TokenKind::LBrace => {
                    depth -= 1;
                    false
                }
                _ => false,
            })
        };
        // The block holding `outer` (the moved binding's scope runs from `outer` to its `}`),
        // and the `fn` whose body holds it, from its header on.
        let open = enclosing(first)?;
        let close = *self.brace_pairs.get(&open)?;
        let mut body = open;
        let header = loop {
            let header = (0..body)
                .rev()
                .find(|&i| {
                    matches!(
                        toks[i].kind,
                        TokenKind::LBrace | TokenKind::RBrace | TokenKind::Semicolon
                    )
                })
                .map_or(0, |i| i + 1);
            if (header..body).any(|i| is_kw(toks.get(i), "fn")) {
                break header;
            }
            body = enclosing(body)?;
        };
        let end = *self.brace_pairs.get(&body)?;
        // Another spelling of the name in the member (but `outer`'s own body, which holds the
        // declaration and its reads) must sit in braces wholly before or after that scope: one
        // in the header (a parameter), in `outer`'s test (`if let Some(x) = ..`), in the block
        // or in a block around it would meet the moved binding.
        let mut stack: Vec<usize> = Vec::new();
        for i in header..=end {
            match toks[i].kind {
                TokenKind::LBrace => stack.push(i),
                TokenKind::RBrace => {
                    stack.pop();
                }
                TokenKind::Ident(ref w)
                    if w == name
                        && !(outer_open..=outer_close).contains(&i)
                        && !matches!(toks[i - 1].kind, TokenKind::Dot | TokenKind::ColonColon) =>
                {
                    let apart = stack.last().is_some_and(|&o| {
                        self.brace_pairs.get(&o).is_some_and(|&c| c < first) || o > close
                    });
                    if !apart {
                        return None;
                    }
                }
                _ => {}
            }
        }
        Some((start, let_start, self.offset(toks[semi].span)? + 1))
    }

    /// Whether the `if` `s` may be a level [`Self::collapsible_if`] joins: a test of `&&`s
    /// alone, or an `if let` that may be a `let` chain link ([`Self::let_link`]). Outside the
    /// lift's early modes (`mixed_ifs`), also a test holding a `||` group ([`join_terms`]).
    fn chain_link(&self, s: &V2Stmt) -> bool {
        match s {
            V2Stmt::If { cond, .. } => {
                join_terms(cond).is_some_and(|(_, groups)| groups == 0 || self.mixed_ifs)
            }
            V2Stmt::IfLetSome { span, .. } => {
                let Some(at) = self.token_at(*span) else {
                    return false;
                };
                let toks = self.tokens;
                let mut depth = 0usize;
                let open = (at + 1..toks.len()).find(|&k| match toks[k].kind {
                    TokenKind::LParen | TokenKind::LBracket => {
                        depth += 1;
                        false
                    }
                    TokenKind::RParen | TokenKind::RBracket => {
                        depth = depth.saturating_sub(1);
                        false
                    }
                    TokenKind::LBrace => depth == 0,
                    _ => false,
                });
                open.is_some_and(|open| self.let_link(s, at, open))
            }
            _ => false,
        }
    }

    /// `collapsible_if`: `if a { if b { X } }` (or a deeper contiguous nest) with no `else`,
    /// no intervening comments or attributes, and homogeneous `&&`-flattenable conditions that
    /// compile to the exact same bytes. An `if let` level joins as a Rust 2024 `let` chain link:
    /// `if a { if let Some(v) = f() { X } }` is `if a && let Some(v) = f() { X }`, and
    /// `if let Some(v) = f() { if b { X } }` is `if let Some(v) = f() && b { X }` (the parser
    /// spells a chain without `else` as the nest itself). Outside the lift's early modes, a
    /// level whose test is (or holds) a flat `||` group joins too, the group parenthesized
    /// (v3.3 Wave 7H-3): `if a { if b || c { X } }` is `if a && (b || c) { X }` and
    /// `if a || b { if c { X } }` is `if (a || b) && c { X }`. Such a join writes one group
    /// at most, among at most [`MAX_MIXED_JOIN_TESTS`] tests ([`join_reads_plainly`]); a
    /// deeper level past that stays nested. Inner levels of a chain are proposed independently
    /// and suppressed in `keep_pending` only when a covering outer `collapsible_if` passes
    /// `same_bytes` verification.
    pub(super) fn collapsible_if(&mut self, s: &V2Stmt) {
        let Some((outer_span, outer_bounds, mut cur, mut last_bounds, decl)) =
            self.collapsible_if_step(s, true)
        else {
            return;
        };
        let (outer_if, _, _, outer_close) = outer_bounds;
        let (Some(first), Some(second)) = (
            self.join_operand(s, outer_bounds),
            self.join_operand(cur, last_bounds),
        ) else {
            return;
        };
        let (mut tests, mut groups) = (first.1 + second.1, first.2 + second.2);
        if !join_reads_plainly(tests, groups) {
            return;
        }
        let mut conds = vec![first.0, second.0];
        // A deeper level joins while the whole test still reads plainly; the levels past it
        // stay nested in the joined `if`.
        while let Some((_, _, next, next_bounds, _)) = self.collapsible_if_step(cur, false) {
            let Some((text, t, g)) = self.join_operand(next, next_bounds) else {
                break;
            };
            if !join_reads_plainly(tests + t, groups + g) {
                break;
            }
            (tests, groups) = (tests + t, groups + g);
            conds.push(text);
            cur = next;
            last_bounds = next_bounds;
        }
        let combined = conds.join(" && ");
        // A declaration the outer level opens on goes before the joined `if`, on its own line.
        let head = match decl {
            Some((attr, at, end)) => {
                let line = self.source[..outer_if].rfind('\n').map_or(0, |n| n + 1);
                let indent = &self.source[line..outer_if];
                if !indent.trim().is_empty() {
                    return;
                }
                let (attr, decl) = (self.source[attr..at].trim_end(), &self.source[at..end]);
                let nl = if self.source[..outer_if].ends_with(&format!("\r\n{indent}")) {
                    "\r\n"
                } else {
                    "\n"
                };
                format!("{attr}{nl}{indent}{decl}{nl}{indent}if {combined} ")
            }
            None => format!("if {combined} "),
        };
        let (_, _, last_open, last_close) = last_bounds;
        self.secondary = true;
        self.propose(
            COLLAPSIBLE_IF,
            outer_span,
            "this `if` block holds only another `if`".to_owned(),
            "combine both conditions with `&&`: `if a && b { .. }` (a `||` test joins \
             parenthesized, `if a && (b || c) { .. }`; an `if let` joins as a `let` chain link, \
             `if a && let Some(v) = f() { .. }`)"
                .to_owned(),
            format!("if {combined} {{ .. }}"),
            vec![
                TextEdit {
                    start: outer_if,
                    end: last_open,
                    replacement: head,
                },
                TextEdit {
                    start: last_close + 1,
                    end: outer_close + 1,
                    replacement: String::new(),
                },
            ],
            None,
        );
        self.secondary = false;
    }

    /// The text the `if` level `s` (bounds `bounds`) writes in a `collapsible_if` join, with
    /// its atomic tests and `||` groups ([`join_terms`]): a test whose top level is `||`
    /// parenthesized ([`and_operand`]); an `if let`'s `let Some(..) = f()` link, one test.
    fn join_operand(&self, s: &V2Stmt, bounds: IfBounds) -> Option<(String, usize, usize)> {
        let (_, cond_start, open, _) = bounds;
        let text = self.source.get(cond_start..open)?.trim();
        match s {
            V2Stmt::If { cond, .. } => {
                let (tests, groups) = join_terms(cond)?;
                Some((and_operand(text, cond), tests, groups))
            }
            _ => Some((text.to_owned(), 1, 0)),
        }
    }

    pub(super) fn enum_wildcard(&mut self, pats: &[&MatchPattern]) {
        let Some(wild) = pats.iter().find_map(|p| match p {
            MatchPattern::Wildcard(s) => Some(*s),
            _ => None,
        }) else {
            return;
        };
        // Every alternative of an OR-pattern (`Mode::Low | Mode::High`) names its variant.
        fn alternatives<'p>(p: &'p MatchPattern, out: &mut Vec<&'p MatchPattern>) {
            match p {
                MatchPattern::Or(_, alts) => alts.iter().for_each(|a| alternatives(a, out)),
                other => out.push(other),
            }
        }
        let mut flat = Vec::new();
        for p in pats {
            match p {
                MatchPattern::Wildcard(_) => {}
                other => alternatives(other, &mut flat),
            }
        }
        let mut enum_name: Option<&str> = None;
        let mut named = BTreeSet::new();
        for p in flat {
            match p {
                MatchPattern::Path(_, segs) if segs.len() == 2 => {
                    if enum_name.is_some_and(|e| e != segs[0]) {
                        return;
                    }
                    enum_name = Some(&segs[0]);
                    named.insert(segs[1].as_str());
                }
                _ => return,
            }
        }
        let Some(name) = enum_name else {
            return;
        };
        let Some(Some(variants)) = self.enums.get(name) else {
            return;
        };
        if named.iter().any(|n| !variants.iter().any(|v| v == n)) {
            return;
        }
        let missing: Vec<&String> = variants
            .iter()
            .filter(|v| !named.contains(v.as_str()))
            .collect();
        match missing.as_slice() {
            [] => self.emit(
                ENUM_WILDCARD_ALL_COVERED,
                wild,
                format!("every variant of `{name}` is already matched, so this `_` arm only runs for an out-of-range value"),
                Some("remove the `_` arm".to_owned()),
                None,
                Some("to handle out-of-range raw values on purpose, type the value `i16` instead of the enum".to_owned()),
            ),
            [one] => self.emit(
                ENUM_WILDCARD_SINGLE_VARIANT,
                wild,
                format!("this `_` arm stands for exactly one variant, `{name}::{one}`"),
                Some(format!("name it, so a variant added later is not silently caught: `{name}::{one} => ...`")),
                Some(format!("{name}::{one}")),
                None,
            ),
            _ => {}
        }
    }

    pub(super) fn dropped_bool_call(&mut self, span: Span, expr: &V2Expr) {
        let (name, kind) = match expr {
            // A call handing out `&mut` locals is made for those writes; its result is
            // often redundant with them.
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. }
                if args
                    .iter()
                    .any(|a| matches!(a.value, V2Expr::MutRef { .. })) =>
            {
                return;
            }
            V2Expr::Call { callee, .. } => match self.call_kind(callee) {
                Some(k) => k,
                None => return,
            },
            // The help spells the receiver: `is_type` alone is no callable.
            V2Expr::MethodCall {
                receiver, method, ..
            } if method == "is_type" => {
                fn dotted(e: &V2Expr) -> Option<String> {
                    match e {
                        V2Expr::Ident(_, r) => Some(r.clone()),
                        V2Expr::Field { base, field, .. } => {
                            Some(format!("{}.{field}", dotted(base)?))
                        }
                        _ => None,
                    }
                }
                let receiver = dotted(receiver).unwrap_or_else(|| "<object>".to_owned());
                (format!("{receiver}.is_type"), RetKind::Bool)
            }
            V2Expr::MethodCall {
                receiver, method, ..
            } if is_ident(receiver, "self")
                && !matches!(
                    method.as_str(),
                    "run_functional"
                        | "play_sound"
                        | "stop_all_sounds"
                        | "refresh"
                        | "debit_funds"
                        | "credit_funds"
                        | "push_interaction"
                        | "remove"
                        | "set"
                        | "clear"
                        | "set_all"
                        | "clear_all"
                        | "contains"
                        | "contains_all"
                        | "contains_any"
                        | "has_bit"
                        | "set_bit"
                        | "clear_bit"
                ) =>
            {
                match self.symbols.returns.get(method).copied().flatten() {
                    Some(k) => (format!("self.{method}"), k),
                    None => return,
                }
            }
            _ => return,
        };
        let help = match kind {
            RetKind::Result => format!(
                "propagate the failure with `{name}(..)?;`, test it with `if !{name}(..) {{ ... }}`, or drop it on purpose with `let _ = {name}(..);`"
            ),
            RetKind::Bool => format!(
                "test it: `if {name}(..) {{ ... }}`, return it, or drop it on purpose with `let _ = {name}(..);`"
            ),
            RetKind::Other => return,
        };
        self.warn(
            DROPPED_BOOL_CALL,
            span,
            format!(
                "the {} result of `{name}` is dropped",
                if kind == RetKind::Result {
                    "`Result`"
                } else {
                    "`bool`"
                }
            ),
            Some(help),
        );
    }

    pub(super) fn loop_exits_or_yields(&self, label: Option<&str>, body: &[V2Stmt]) -> bool {
        if jumps_out_of_loop(body, label, self.raw_edges) {
            return true;
        }
        // The statements control can reach: a dead `idle(1);` does not yield.
        let mut live: Vec<&V2Stmt> = Vec::new();
        fn reach<'a>(list: &'a [V2Stmt], raw_edges: bool, out: &mut Vec<&'a V2Stmt>) {
            for (i, s) in list.iter().enumerate() {
                out.push(s);
                for b in stmt_blocks(s) {
                    reach(b, raw_edges, out);
                }
                if ends_list(list, i, raw_edges) {
                    break;
                }
            }
        }
        reach(body, self.raw_edges, &mut live);
        let yields = |e: &V2Expr| match e {
            V2Expr::Try { .. } => true,
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => {
                    // A user's only when some file of the set declares the name and, outside
                    // a template, this body can call it: a helper of the name in another
                    // object hides no builtin. An unknown scope (a glob, an imported
                    // template) stays as wide as the file set. In a template any name may
                    // be a user's, since an object in another file may extend it.
                    let user =
                        self.symbols.user_defined(n) && (self.in_template || self.user_fn(n));
                    user || !NON_YIELDING_CALLS.contains(&n.as_str())
                }
                V2Expr::Path(_, segs)
                    if segs.len() == 2 && sims_antics::v2::lower::is_builder_noun(&segs[0]) =>
                {
                    matches!(
                        segs[0].as_str(),
                        "Anim"
                            | "Route"
                            | "Snap"
                            | "GoToRelative"
                            | "Dialog"
                            | "CreateObject"
                            | "RunTreeByName"
                    )
                }
                _ => true,
            },
            V2Expr::MethodCall { method, .. } => {
                if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(e) {
                    matches!(
                        chain.noun,
                        "Anim"
                            | "Route"
                            | "Snap"
                            | "GoToRelative"
                            | "Dialog"
                            | "CreateObject"
                            | "RunTreeByName"
                    )
                } else {
                    !NON_YIELDING_METHODS.contains(&method.as_str())
                }
            }
            _ => false,
        };
        live.into_iter().any(|s| {
            let mut found = matches!(
                s,
                V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } | V2Stmt::RawAir { .. }
            );
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| found |= yields(x));
            }
            found
        })
    }
}
