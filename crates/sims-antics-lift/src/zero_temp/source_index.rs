//! The token index over a parsed file: spans, statement ranges, call parentheses, temp sets and
//! fresh names.

use super::*;

impl SourceIndex {
    pub(super) fn build(text: &str) -> Option<Self> {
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

    pub(super) fn span_offset(&self, span: Span) -> Option<usize> {
        let line = span.line.checked_sub(1)?;
        let col = span.column.checked_sub(1)?;
        let off = self.line_starts.get(line)?.checked_add(col)?;
        (off <= self.text.len()).then_some(off)
    }

    pub(super) fn tok_at(&self, span: Span) -> Option<usize> {
        let idx = self
            .tokens
            .partition_point(|t| (t.span.line, t.span.column) < (span.line, span.column));
        let t = self.tokens.get(idx)?;
        (t.span.line == span.line && t.span.column == span.column).then_some(idx)
    }

    pub(super) fn tok_start(&self, idx: usize) -> Option<usize> {
        self.span_offset(self.tokens.get(idx)?.span)
    }

    pub(super) fn tok_end(&self, idx: usize) -> Option<usize> {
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
    pub(super) fn stmt_range(&self, stmt: &V2Stmt) -> Option<Range<usize>> {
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
            // Guards (Wave 6D-1) are not lifted yet: no exact range, so nothing is rewritten.
            V2Stmt::Guard { .. } | V2Stmt::Release { .. } => None,
        }
    }

    /// Byte offset of the `.` immediately before a method call whose span is `method_span`.
    pub(super) fn method_dot_start(&self, method_span: Span) -> Option<usize> {
        let i = self.tok_at(method_span)?;
        if matches!(self.tokens[i].kind, K::Dot) {
            self.tok_start(i)
        } else if i > 0 && matches!(self.tokens[i - 1].kind, K::Dot) {
            self.tok_start(i - 1)
        } else {
            None
        }
    }

    pub(super) fn find_stmt_semi(&self, mut i: usize) -> Option<usize> {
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

    pub(super) fn find_depth0_lbrace(&self, mut i: usize) -> Option<usize> {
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
    pub(super) fn call_parens(&self, call_span: Span) -> Option<(usize, usize)> {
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
    pub(super) fn temp_set(&self, stmt: &V2Stmt) -> Option<(u8, String, Range<usize>)> {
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
    pub(super) fn prefix_delete_range(
        &self,
        first: &V2Stmt,
        next_stmt: &V2Stmt,
    ) -> Option<Range<usize>> {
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
    pub(super) fn fn_header_tokens(
        &self,
        decl_span: Span,
        fn_name: &str,
    ) -> Option<(usize, usize, usize)> {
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
    pub(super) fn index_expr_range(&self, e: &V2Expr) -> Option<Range<usize>> {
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
    pub(super) fn ident_index_range(&self, base_span: Span) -> Option<Range<usize>> {
        let ti = self.tok_at(base_span)?;
        if !matches!(self.tokens.get(ti + 1).map(|t| &t.kind), Some(K::LBracket))
            || !matches!(self.tokens.get(ti + 3).map(|t| &t.kind), Some(K::RBracket))
        {
            return None;
        }
        Some(self.tok_start(ti)?..self.tok_end(ti + 3)?)
    }

    /// Collects identifier words occurring inside a byte range (e.g. one tree's body).
    pub(super) fn words_in_range(&self, range: Range<usize>) -> BTreeSet<String> {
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

    pub(super) fn fresh_name(&self, base: &str, extra_used: &BTreeSet<String>) -> String {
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

    pub(super) fn fresh_name_avoiding(base: &str, avoid: &BTreeSet<String>) -> String {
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
