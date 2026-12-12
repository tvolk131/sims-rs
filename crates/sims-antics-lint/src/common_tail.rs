//! `hoist_common_tail`: an `if` / `else if` / `else` chain or `match` whose every branch
//! ends in the same statement (`return X;`, `x = 0;`, `break;`, a tail `X`), instead of that
//! statement once after it (v3.3 Wave 7D-2: any such statement, anywhere in a block).

use super::*;

/// What a branch of a chain ends in, for [`FileLinter::hoist_common_tail`].
enum BranchEnd {
    /// The shared statement, on the line `from..to` of the source.
    Tail { from: usize, to: usize },
    /// A statement that leaves the chain (`return ..`, `break ..`, `continue ..`,
    /// `panic!()`) other than the shared one: no path through the branch reaches what
    /// follows the chain, so the branch keeps its statements.
    Leaves,
}

impl FileLinter<'_> {
    /// `hoist_common_tail`: `s`, an `if` chain ending in `else { }` or a `match` with a `_`
    /// arm whose branches end in the same one-line statement `T` (an assignment, a call,
    /// `return ..`, `break ..`, `continue ..`, `panic!()`; at a body's tail, `tail`, also the
    /// tail value `X`), written with `T` once after it: each branch loses its last line, an
    /// `else` left empty goes, and a `match` arm left empty is `{}`. A branch may instead
    /// end in another statement that leaves the chain (`return`, `break`, `continue`,
    /// `panic!()`): it never reaches `T` after the chain, so it keeps its statements. Every
    /// path that ran `T` at a branch's end runs it right after the chain instead, so the
    /// rewrite does what the chain did; it is reported only where it builds the same bytes
    /// (the rewrite is the fix).
    ///
    /// A one-line arm `pat => { T }` (v3.3 Wave 9E-1's layout) is read as its expanded layout
    /// is, and left `pat => {}` (v3.4 Wave 10B-1); so is a brace-less arm `pat => S,` (v3.4
    /// Wave 10D-2), whose bare exit or assignment `S` is the statement `S;` and whose
    /// expression is the arm's value (never hoisted).
    ///
    /// Left alone: a chain that does not start its line, a `T` that shares its line (other
    /// than a one-line arm's) or has a comment on the line above it, a `T` naming a binding a
    /// branch declares (`let`, a guard, a `match` arm's name: after the chain it would name
    /// another binding or none), a `let` (or any statement opening a block), a bare `return;`
    /// at a body's tail (a `needless_return`), and a branch other than a `match` arm or the
    /// last `else` left with nothing (`if c {}` says nothing).
    pub(super) fn hoist_common_tail(&mut self, s: &V2Stmt, tail: bool) {
        // Nothing moves within a guard's scope (`on_drop`, `try_lock`).
        if self.in_guard > 0 {
            return;
        }
        let Some(bodies) = chain_branches(s) else {
            return;
        };
        // A `match` with only a `_` arm is not a chain.
        if bodies.len() < 2 {
            return;
        }
        let is_match = matches!(s, V2Stmt::Match { .. });
        // The names a branch binds for its own statements: a `T` naming one is that branch's.
        let mut local: BTreeSet<&str> = BTreeSet::new();
        if let V2Stmt::Match { arms, .. } = s {
            for arm in arms {
                pattern_names(&arm.pattern, &mut local);
            }
        }
        for body in &bodies {
            for st in body.iter() {
                local.extend(st.binding_names().map(String::as_str));
                if let V2Stmt::Guard { name, .. } = st {
                    local.insert(name);
                }
            }
        }
        // Each branch's last statement: its own line and text where it has one and may be
        // hoisted, and whether it leaves the chain.
        struct Last<'s> {
            line: Option<(usize, usize, String)>,
            leaves: bool,
            stmt: &'s V2Stmt,
        }
        let mut lasts: Vec<Last> = Vec::new();
        for body in &bodies {
            let Some(last) = body.last() else {
                return;
            };
            // A one-line arm's statement (`pat => { S }`, v3.3 Wave 9E-1's layout) shares its
            // line with the arm's head: its own span is what moves.
            let one_line_arm = is_match && body.len() == 1;
            let line = self
                .own_line(last)
                .or_else(|| one_line_arm.then(|| self.arm_line(last)).flatten())
                .filter(|(_, _, text)| hoistable(last, text, tail));
            lasts.push(Last {
                line,
                leaves: leaves_chain(last),
                stmt: last,
            });
        }
        // `T`: the text the most branches end in, the first such on a tie; every other
        // branch must leave the chain.
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for l in &lasts {
            if let Some((_, _, t)) = &l.line {
                match counts.iter_mut().find(|(c, _)| c == t) {
                    Some((_, n)) => *n += 1,
                    None => counts.push((t, 1)),
                }
            }
        }
        let Some(&(tail_text, tails)) = counts.iter().rev().max_by_key(|(_, n)| *n) else {
            return;
        };
        // At least two branches share it.
        if tails < 2 {
            return;
        }
        let tail_text = tail_text.to_owned();
        let mut ends: Vec<BranchEnd> = Vec::new();
        let mut shared: Option<(&V2Stmt, usize)> = None;
        // `if c { T } else { B; T }`, written `if !c { B } T`.
        let mut invert = false;
        for (k, (l, body)) in lasts.iter().zip(&bodies).enumerate() {
            match &l.line {
                Some((from, to, t)) if *t == tail_text => {
                    // Only a `match` arm or the last `else` may be left empty; the `then` of
                    // a plain `if c { T } else { B; T }` goes with its test inverted.
                    if body.len() == 1 && !is_match && k + 1 != bodies.len() {
                        if !self.invert_tails || k != 0 || bodies.len() != 2 || bodies[1].len() < 2
                        {
                            return;
                        }
                        invert = true;
                    }
                    ends.push(BranchEnd::Tail {
                        from: *from,
                        to: *to,
                    });
                    shared.get_or_insert((l.stmt, *to));
                }
                _ if l.leaves => ends.push(BranchEnd::Leaves),
                _ => return,
            }
        }
        // `T` names no binding a branch declares, nor a block `const` (one a branch declares
        // would stand for another value after the chain; the parser has already put in the
        // values, so the names are judged as written).
        if shared.is_some_and(|(st, to)| {
            self.line_idents(st, to)
                .iter()
                .any(|n| local.contains(n) || self.block_const_names.contains(*n))
        }) {
            return;
        }
        let Some(at) = self.token_at(stmt_span(s)) else {
            return;
        };
        // An `if`'s block is the first `{` after its test: a test holding a block of its own
        // (`if x == unsafe { .. } {`) is read wrong, so the `then` body must sit in it.
        if let V2Stmt::If { then_body, .. } = s {
            let inside = self.head_brace(at).is_some_and(|open| {
                let first = then_body
                    .first()
                    .and_then(|st| self.token_at(stmt_span(st)));
                let close = self.closing_brace(open);
                first.is_some_and(|f| f > open && close.is_some_and(|c| f < c))
            });
            if !inside {
                return;
            }
        }
        // A `match`'s arms are the first `{` after its scrutinee: one holding a block of its
        // own (`match unsafe { .. }` with the arms' `{` on the next line) is read wrong, so
        // every arm must sit in it.
        if is_match {
            let inside = self.head_brace(at).is_some_and(|open| {
                let close = self.closing_brace(open);
                bodies.iter().filter_map(|b| b.first()).all(|st| {
                    self.token_at(stmt_span(st))
                        .is_some_and(|f| f > open && close.is_some_and(|c| f < c))
                })
            });
            if !inside {
                return;
            }
        }
        let Some(start) = self.offset(self.tokens[at].span) else {
            return;
        };
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        if self.source[line_start..start].trim() != "" {
            return;
        }
        // An `else if` written over two lines (`} else` / `if ..`) is the tail of the chain
        // above, not a chain of its own: what follows it is not what follows its branches.
        if at > 0 && matches!(&self.tokens[at - 1].kind, TokenKind::Ident(w) if w == "else") {
            return;
        }
        // Nor is the chain a brace-less arm's (`pat =>` / `match ..`): the statement hoisted
        // after it would be a second statement in an arm that takes one.
        if at > 0 && self.tokens[at - 1].kind == TokenKind::FatArrow {
            return;
        }
        let pad = " ".repeat(start - line_start);
        let close = if is_match {
            self.head_brace(at)
                .and_then(|open| self.closing_brace(open))
        } else {
            syntax::if_chain_end(self.tokens, at)
        };
        let Some(end) = close.and_then(|c| self.offset(self.tokens[c].span)) else {
            return;
        };
        // The chain's `}` ends its line. One that does not closes a block in a test
        // (`if unsafe { .. } == 1 {`), read as the chain's: such a chain is left alone.
        if !self.source[end + 1..].starts_with('\n') {
            return;
        }
        let hoisted = format!("\n{pad}{tail_text}");
        let mut edits = Vec::new();
        if invert {
            // The test `!c`, as plain as `c` itself.
            let V2Stmt::If { cond, .. } = s else {
                return;
            };
            let Some(test) = self.inverted_test(cond, at) else {
                return;
            };
            edits.push(test);
        }
        let mut inserted = false;
        for (k, (branch_end, body)) in ends.iter().zip(&bodies).enumerate() {
            let BranchEnd::Tail { from, to } = *branch_end else {
                continue;
            };
            if body.len() > 1 {
                edits.push(TextEdit {
                    start: from,
                    end: to + 1,
                    replacement: String::new(),
                });
                continue;
            }
            // A one-line arm (`pat => { T }`): `{ T }` is `{}`.
            if is_match
                && self.source[..from].ends_with("{ ")
                && self.source[to..].starts_with(" }")
            {
                edits.push(TextEdit {
                    start: from - 1,
                    end: to + 1,
                    replacement: String::new(),
                });
                continue;
            }
            // A brace-less arm (`pat => S,`): `S,` is `{}`.
            if is_match && self.source[..from].ends_with("=> ") {
                edits.push(TextEdit {
                    start: from,
                    end: to + usize::from(self.source[to..].starts_with(',')),
                    replacement: "{}".to_owned(),
                });
                continue;
            }
            // The branch held only the tail. Its `}` is on the next line.
            let brace = to + 1 + self.source[to + 1..].find('}').unwrap_or(0);
            if invert && k == 0 {
                // `if c {\n    T\n} else {` is `if !c {`: the `then` and the `else {` go,
                // the `else`'s statements left in the `if`.
                let gap = format!("\n{pad}}} else {{");
                if !self.source[..from].ends_with("{\n") || !self.source[to..].starts_with(&gap) {
                    return;
                }
                edits.push(TextEdit {
                    start: from - 1,
                    end: to + gap.len(),
                    replacement: String::new(),
                });
            } else if is_match {
                // `_ => {\n    X\n}` is `_ => {}`.
                if !self.source[..from].ends_with("{\n") {
                    return;
                }
                edits.push(TextEdit {
                    start: from - 1,
                    end: brace,
                    replacement: String::new(),
                });
            } else {
                // The last `else` (`} else {\n    X\n}`) goes, the tail in its place.
                let lead = " else {\n";
                if k + 1 != bodies.len() || !self.source[..from].ends_with(lead) || brace != end {
                    return;
                }
                edits.push(TextEdit {
                    start: from - lead.len(),
                    end: brace + 1,
                    replacement: hoisted.clone(),
                });
                inserted = true;
            }
        }
        if !inserted {
            edits.push(TextEdit {
                start: end + 1,
                end: end + 1,
                replacement: hoisted,
            });
        }
        let what = if is_match {
            "arm of this `match`"
        } else {
            "branch of this `if` chain"
        };
        // Its trial often builds other bytes (the original's duplicate nodes merge): built
        // after every other rule's, so it never takes a build one of them needs.
        self.secondary = true;
        self.propose(
            HOIST_COMMON_TAIL,
            stmt_span(s),
            format!("every {what} that goes on past it ends in `{tail_text}`"),
            format!("write `{tail_text}` once after it; it builds the same nodes"),
            tail_text.clone(),
            edits,
            None,
        );
        self.secondary = false;
    }

    /// The line `from..to` (its `\n` excluded) that statement `st` has to itself, with its
    /// text: `st` starts it after its indent, ends it, and the branch's `}` (`} else {` in a
    /// chain) opens the next line, with no comment on the line above it. `None` otherwise.
    /// An `unsafe { .. }` block holding one such statement counts as one line whatever its
    /// layout (v3.3 Wave 9D-1): written over three lines (`unsafe {` / `S` / `}`), `from..to`
    /// spans them and its text is the one-line `unsafe { S }` the formatter may print.
    fn own_line(&self, st: &V2Stmt) -> Option<(usize, usize, String)> {
        let at = self.offset(stmt_span(st))?;
        let from = self.source[..at].rfind('\n').map_or(0, |n| n + 1);
        let line_end = |at: usize| {
            self.source[at..]
                .find('\n')
                .map_or(self.source.len(), |n| at + n)
        };
        let mut to = line_end(at);
        if self.source[from..at].trim() != "" {
            return None;
        }
        let mut text = self.source[from..to].trim().to_owned();
        if text == "unsafe {"
            && let V2Stmt::Block {
                body,
                is_unsafe: true,
                ..
            } = st
            && let [inner] = body.as_slice()
        {
            // The statement's own line, then the block's `}` alone on the next.
            let (_, inner_to, inner_text) = self.statement_line(inner)?;
            let close_to = line_end((inner_to + 1).min(self.source.len()));
            if inner_to + 1 > self.source.len()
                || self.source[inner_to + 1..close_to].trim() != "}"
                || self.source[to + 1..inner_to].trim() != inner_text
            {
                return None;
            }
            to = close_to;
            text = format!("unsafe {{ {inner_text} }}");
        } else if !one_statement(&text) {
            return None;
        }
        if !self
            .source
            .get(to + 1..)
            .and_then(|rest| rest.lines().next())
            .is_some_and(|l| l.trim_start().starts_with('}'))
        {
            return None;
        }
        // A comment right above the statement (a line comment, or the end of a block
        // comment) speaks of it: it would stay in the branch.
        let above = self.source[..from.saturating_sub(1)]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if from > 0 && (has_comment(above) || above.contains("*/")) {
            return None;
        }
        Some((from, to, text))
    }

    /// The span `from..to` of statement `st`, the only statement of a one-line match arm
    /// (`pat => { S }` or `pat => { S },`, v3.3 Wave 9E-1's layout), with its text `S`: the
    /// arm's `{ ` comes right before `S`, and ` }` (with an optional `,`) ends the line after
    /// it. The line holds no comment, and no comment ends on the line above it (one there
    /// speaks of the arm). `None` otherwise.
    fn arm_line(&self, st: &V2Stmt) -> Option<(usize, usize, String)> {
        let at = self.offset(stmt_span(st))?;
        let from = self.source[..at].rfind('\n').map_or(0, |n| n + 1);
        let line_to = self.source[at..]
            .find('\n')
            .map_or(self.source.len(), |n| at + n);
        let head = &self.source[from..at];
        let rest = &self.source[at..line_to];
        if head.ends_with("=> ") {
            return self.braceless_arm_line(st, at, from, head, rest);
        }
        if !head.trim_end().ends_with("=> {") || !head.ends_with("{ ") {
            return None;
        }
        let text = rest
            .strip_suffix(" },")
            .or_else(|| rest.strip_suffix(" }"))?;
        if text.is_empty()
            || text != text.trim()
            || !one_statement(text)
            || code_has_brace(text)
            || has_comment(head)
            || has_comment(rest)
        {
            return None;
        }
        let above = self.source[..from.saturating_sub(1)]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if from > 0 && (has_comment(above) || above.contains("*/")) {
            return None;
        }
        Some((at, at + text.len(), text.to_owned()))
    }

    /// [`Self::arm_line`] for a brace-less arm `pat => S,` (or the last arm's `pat => S`, its
    /// `}` on the next line): `S`'s span, and its text as a statement (`S;`) for a bare exit or
    /// an assignment, or `S` itself for an expression (the arm's value). `at` is `S`'s offset,
    /// `from` its line's, `head` the line up to `S` and `rest` the line from it.
    fn braceless_arm_line(
        &self,
        st: &V2Stmt,
        at: usize,
        from: usize,
        head: &str,
        rest: &str,
    ) -> Option<(usize, usize, String)> {
        let text = match rest.strip_suffix(',') {
            Some(text) => text,
            None => {
                let next = self.source.get(at + rest.len() + 1..)?.lines().next()?;
                if !next.trim_start().starts_with('}') {
                    return None;
                }
                rest
            }
        };
        // `S` ends on its line: a `,` inside an argument list that goes on to the next
        // line is no arm's end.
        if text.is_empty()
            || text != text.trim()
            || text.ends_with(';')
            || !closes_its_delimiters(text)
            || !one_statement(text)
            || code_has_brace(text)
            || has_comment(head)
            || has_comment(rest)
        {
            return None;
        }
        let above = self.source[..from.saturating_sub(1)]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if from > 0 && (has_comment(above) || above.contains("*/")) {
            return None;
        }
        // An exit is the statement only as its keyword writes it: a bare value at a body's
        // tail (`0 => false,`) is an implicit `return`, and `false;` is no statement.
        let keyword = |k: &str| text == k || text.starts_with(&format!("{k} "));
        let statement = match st {
            V2Stmt::Expr { .. } => text.to_owned(),
            V2Stmt::Assign { .. } => format!("{text};"),
            V2Stmt::Return { .. } if keyword("return") => format!("{text};"),
            V2Stmt::Break { .. } if keyword("break") => format!("{text};"),
            V2Stmt::Continue { .. } if keyword("continue") => format!("{text};"),
            V2Stmt::ReturnError {
                via: ErrorExit::Panic,
                ..
            } if text.starts_with("panic!(") => format!("{text};"),
            _ => return None,
        };
        Some((at, at + text.len(), statement))
    }

    /// The line `from..to` statement `st` starts after its indent and ends, with its text.
    fn statement_line(&self, st: &V2Stmt) -> Option<(usize, usize, String)> {
        let at = self.offset(stmt_span(st))?;
        let from = self.source[..at].rfind('\n').map_or(0, |n| n + 1);
        let to = self.source[at..]
            .find('\n')
            .map_or(self.source.len(), |n| at + n);
        let text = self.source[from..to].trim();
        (self.source[from..at].trim() == "" && one_statement(text))
            .then(|| (from, to, text.to_owned()))
    }

    /// The edit writing `!cond` in place of `cond`, the test of the `if` whose first token
    /// is `at`, where `!cond` reads as plainly as `cond`: a comparison takes the opposite
    /// operator (`==` / `!=`, `<` / `>=`, `<=` / `>`), `!x` is `x` (a parenthesized `x`
    /// loses its parentheses), `x.is_some()` / `x.is_none()` swap, and a call, name, field
    /// or path `x` is `!x`. `None` for any other test (`a && b`, `a || b`: no De Morgan, no
    /// `!(..)`), an `if let`, or a test spread over lines or holding a comment.
    fn inverted_test(&self, cond: &V2Expr, at: usize) -> Option<TextEdit> {
        let open = self.head_brace(at)?;
        let toks = self.tokens.get(at + 1..open)?;
        if toks.is_empty()
            || toks.iter().any(|t| {
                matches!(&t.kind, TokenKind::Ident(w) if w == "let" || w == "if" || w == "match")
                    || matches!(t.kind, TokenKind::LBrace | TokenKind::RBrace)
            })
        {
            return None;
        }
        let from = self.offset(toks[0].span)?;
        let to = from
            + self
                .source
                .get(from..self.offset(self.tokens[open].span)?)?
                .trim_end()
                .len();
        let text = self.source.get(from..to)?;
        if text.contains('\n') || has_comment(text) {
            return None;
        }
        // The kinds of the tokens outside every group.
        let mut depth = 0i32;
        let mut top: Vec<(usize, &TokenKind)> = Vec::new();
        for (k, t) in toks.iter().enumerate() {
            match t.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth -= 1,
                _ if depth == 0 => top.push((k, &t.kind)),
                _ => {}
            }
        }
        let whole = |replacement: String| TextEdit {
            start: from,
            end: to,
            replacement,
        };
        match cond {
            V2Expr::Binary { op, .. } => {
                let flip = flipped(*op)?;
                let (old, new) = (binop_str(*op)?, binop_str(flip)?);
                // The one comparison outside the groups is the test's own operator.
                let ops: Vec<usize> = top
                    .iter()
                    .filter(|(_, kind)| {
                        matches!(
                            kind,
                            TokenKind::EqEq
                                | TokenKind::BangEq
                                | TokenKind::Lt
                                | TokenKind::LtEq
                                | TokenKind::Gt
                                | TokenKind::GtEq
                                | TokenKind::AndAnd
                                | TokenKind::OrOr
                        )
                    })
                    .map(|(k, _)| *k)
                    .collect();
                let [k] = ops.as_slice() else {
                    return None;
                };
                let start = self.offset(toks[*k].span)?;
                self.source[start..].starts_with(old).then(|| TextEdit {
                    start,
                    end: start + old.len(),
                    replacement: new.to_owned(),
                })
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not, ..
            } => {
                let inner = text.strip_prefix('!')?.trim_start();
                // `!(x)`: the group after the `!` is the whole operand (not `!(f)(a)`).
                let group = at + 2;
                let bare = match toks.get(1).map(|t| &t.kind) {
                    Some(TokenKind::LParen)
                        if syntax::group_close(
                            self.tokens,
                            group,
                            &TokenKind::LParen,
                            &TokenKind::RParen,
                        ) == Some(open - 1) =>
                    {
                        inner.strip_prefix('(')?.strip_suffix(')')?.trim()
                    }
                    _ => inner,
                };
                Some(whole(bare.to_owned()))
            }
            // `Option`'s predicates, where no method of the file's own takes their name.
            V2Expr::MethodCall { method, args, .. }
                if args.is_empty()
                    && (method == "is_some" || method == "is_none")
                    && !self.tokens.windows(2).any(|w| {
                        matches!(&w[0].kind, TokenKind::Ident(f) if f == "fn")
                            && matches!(&w[1].kind, TokenKind::Ident(n) if n == "is_some" || n == "is_none")
                    }) =>
            {
                let (old, new) = if method == "is_some" {
                    (".is_some()", ".is_none()")
                } else {
                    (".is_none()", ".is_some()")
                };
                let start = from + text.strip_suffix(old)?.len();
                Some(TextEdit {
                    start,
                    end: to,
                    replacement: new.to_owned(),
                })
            }
            V2Expr::Call { .. }
            | V2Expr::MethodCall { .. }
            | V2Expr::Ident(..)
            | V2Expr::Field { .. }
            | V2Expr::Path(..) => {
                // One operand: nothing outside the groups but names, `::` and `.`.
                top.iter()
                    .all(|(_, kind)| {
                        matches!(
                            kind,
                            TokenKind::Ident(_) | TokenKind::ColonColon | TokenKind::Dot
                        )
                    })
                    .then(|| whole(format!("!{text}")))
            }
            _ => None,
        }
    }

    /// The names on statement `st`'s lines, which end at `to` (its identifier tokens).
    fn line_idents(&self, st: &V2Stmt, to: usize) -> Vec<&str> {
        let span = stmt_span(st);
        let Some(first) = self.token_at(span) else {
            return Vec::new();
        };
        self.tokens[first..]
            .iter()
            .take_while(|t| self.offset(t.span).is_some_and(|o| o < to))
            .filter_map(|t| match &t.kind {
                TokenKind::Ident(n) => Some(n.as_str()),
                _ => None,
            })
            .collect()
    }
}

/// Whether `text`, a line, is one whole statement: its braces close on it, and it holds no
/// comment.
/// Whether `text` has a `{` outside its string literals (a block of its own).
fn code_has_brace(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'{' => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// Whether every `(`, `[` and `{` of `text` (outside its string literals) closes in it, and
/// nothing closes that it does not open.
fn closes_its_delimiters(text: &str) -> bool {
    let b = text.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                let Some(d) = depth.checked_sub(1) else {
                    return false;
                };
                depth = d;
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

fn one_statement(text: &str) -> bool {
    text.matches('{').count() == text.matches('}').count() && !has_comment(text)
}

/// Whether `last`, a branch's last statement written `text` on a line of its own, may be
/// hoisted: a plain statement ending in `;` (an assignment, a call, `return ..;`, `break`,
/// `continue`, `panic!()`), a one-line `unsafe { .. }`, or at a body's tail (`tail`) the tail
/// value `X`. Never a `let` (its binding would outlive the branch), a guard's `drop`, a raw
/// block, or a statement opening a block of its own; nor, at a body's tail, a bare `return;`.
fn hoistable(last: &V2Stmt, text: &str, tail: bool) -> bool {
    match last {
        V2Stmt::Return {
            value,
            bare_error: false,
            ..
        } => {
            if text.ends_with(';') {
                value.is_some() || !tail
            } else {
                value.is_some() && tail
            }
        }
        V2Stmt::Assign { .. }
        | V2Stmt::Expr { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::ReturnError {
            via: ErrorExit::Panic,
            ..
        } => text.ends_with(';'),
        V2Stmt::Block {
            is_unsafe: true, ..
        } => text.starts_with("unsafe {") && text.ends_with('}'),
        _ => false,
    }
}

/// Whether statement `st` always leaves the chain it ends a branch of: `return`, `break`,
/// `continue` or `panic!()`.
fn leaves_chain(st: &V2Stmt) -> bool {
    matches!(
        st,
        V2Stmt::Return { .. }
            | V2Stmt::Break { .. }
            | V2Stmt::Continue { .. }
            | V2Stmt::ReturnError {
                via: ErrorExit::Panic,
                ..
            }
    )
}

/// The plain names in `pattern` (`Ident` arms, which name a constant; treated as names a
/// tail may not read across the chain).
fn pattern_names<'a>(pattern: &'a MatchPattern, out: &mut BTreeSet<&'a str>) {
    match pattern {
        MatchPattern::Ident(_, n) => {
            out.insert(n);
        }
        MatchPattern::Or(_, alts) => alts.iter().for_each(|p| pattern_names(p, out)),
        _ => {}
    }
}

/// The branches of a chain `s` that every path through runs one of: an `if` / `else if`
/// chain's bodies ending in a non-empty `else`, or the arm bodies of a `match` with a `_` arm.
fn chain_branches(s: &V2Stmt) -> Option<Vec<&[V2Stmt]>> {
    match s {
        V2Stmt::Match { arms, .. } => arms
            .iter()
            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
            .then(|| arms.iter().map(|a| a.body.as_slice()).collect()),
        V2Stmt::If { .. } => {
            let mut out = Vec::new();
            let mut cur = s;
            loop {
                let V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                } = cur
                else {
                    return None;
                };
                out.push(then_body.as_slice());
                match else_body.as_slice() {
                    [] => return None,
                    [next @ V2Stmt::If { .. }] => cur = next,
                    [V2Stmt::IfLetSome { .. }] => return None,
                    rest => {
                        out.push(rest);
                        return Some(out);
                    }
                }
            }
        }
        _ => None,
    }
}
