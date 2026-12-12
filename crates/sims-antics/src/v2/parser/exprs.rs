//! Expressions: binary, unary, prefix, postfix, calls, primaries, tuples and arrays.

use super::*;

impl Parser {
    pub(super) fn parse_expr(&mut self) -> Result<V2Expr> {
        self.parse_expr_from(1)
    }

    /// An expression whose binary operators bind at least as tightly as `min_prec`
    /// ([`Self::peek_bin_op`]): `3` reads a `let` chain's scrutinee, which ends before `&&` and
    /// `||` as in Rust 2024.
    fn parse_expr_from(&mut self, min_prec: u8) -> Result<V2Expr> {
        let start = self.pos;
        let expr = self.parse_bin_expr(min_prec)?;
        if let Some(syntax) = &mut self.syntax {
            syntax.ranges.push((expr.span(), start, self.pos - 1));
        }
        Ok(expr)
    }

    /// In a header, `unsafe {` may still be a binding followed by the body. If parsing
    /// it as an expression doesn't leave a body opener, retry with that last name bare.
    pub(super) fn parse_expr_before_block(&mut self) -> Result<V2Expr> {
        self.parse_expr_before_block_from(1)
    }

    /// [`Self::parse_expr_before_block`] for an expression whose operators bind at least as
    /// tightly as `min_prec` ([`Self::parse_expr_from`]). Inside a `let` chain
    /// ([`Self::let_chain_depth`]) the expression may also end at the `&&` / `||` after it.
    pub(super) fn parse_expr_before_block_from(&mut self, min_prec: u8) -> Result<V2Expr> {
        let saved = (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
        let syntax = self.syntax_checkpoint();
        let outer = self.block_boundary.replace((self.depth, None));
        let parsed = self.parse_expr_from(min_prec);
        let candidate = self.block_boundary.take().and_then(|(_, pos)| pos);
        self.block_boundary = outer;
        let at_boundary = self.peek().kind == TokenKind::LBrace
            || self.is_ident("cancel_on_abort")
            || (self.let_chain_depth.is_some()
                && matches!(self.peek().kind, TokenKind::AndAnd | TokenKind::OrOr));
        if let Some(pos) = candidate
            && (parsed.is_err() || !at_boundary)
        {
            (self.pos, self.depth, _, _) = saved;
            self.tails.truncate(saved.2);
            self.arm_tails.truncate(saved.3);
            self.restore_expr_syntax(syntax);
            let previous = self.bare_unsafe_at.replace(pos);
            let result = self.parse_expr_from(min_prec);
            self.bare_unsafe_at = previous;
            return result;
        }
        parsed
    }

    pub(super) fn syntax_checkpoint(&self) -> Option<(usize, usize)> {
        self.syntax
            .as_ref()
            .map(|s| (s.ranges.len(), s.unsafe_braces.len()))
    }

    pub(super) fn restore_expr_syntax(&mut self, checkpoint: Option<(usize, usize)>) {
        if let (Some(syntax), Some((ranges, openers))) = (&mut self.syntax, checkpoint) {
            syntax.ranges.truncate(ranges);
            syntax.unsafe_braces.truncate(openers);
        }
    }

    /// Parses binary expressions using precedence climbing so deeply parenthesized expressions
    /// do not stack 8 recursive-descent frames per `(` in unoptimized debug builds.
    fn parse_bin_expr(&mut self, min_prec: u8) -> Result<V2Expr> {
        let mut lhs = self.parse_unary_expr()?;
        let mut chain = 0usize;
        let mut max_prec = u8::MAX;
        while let Some((op, prec)) = Self::peek_bin_op(&self.peek().kind) {
            if prec < min_prec || prec > max_prec {
                break;
            }
            // `cond && let Some(v) = ..`: the `&&` joins the links of an `if`'s `let` chain.
            if self.let_chain_depth == Some(self.depth) && self.at_let_some_from(1) {
                match op {
                    V2BinOp::And => break,
                    V2BinOp::Or => {
                        return Err(Error::at(self.span(), super::branches::LET_CHAIN_OR));
                    }
                    _ => {}
                }
            }
            let span = self.bump().span;
            if prec != 3 {
                chain += 1;
                if self.depth + chain > MAX_NESTING_DEPTH {
                    return Err(expr_nesting_err(span));
                }
            }
            let rhs = self.parse_bin_expr(prec + 1)?;
            lhs = V2Expr::Binary {
                span,
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
            // Comparison operators (precedence 3) are non-associative.
            max_prec = if prec == 3 { 2 } else { prec };
        }
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "flag_test") {
            return Err(Error::at(
                self.span(),
                "the infix 'flag_test' operator was removed: use 'lhs.has_bit(rhs)' instead",
            ));
        }
        Ok(lhs)
    }

    fn peek_bin_op(kind: &TokenKind) -> Option<(V2BinOp, u8)> {
        match kind {
            TokenKind::OrOr => Some((V2BinOp::Or, 1)),
            TokenKind::AndAnd => Some((V2BinOp::And, 2)),
            TokenKind::EqEq => Some((V2BinOp::Eq, 3)),
            TokenKind::BangEq => Some((V2BinOp::Ne, 3)),
            TokenKind::Lt => Some((V2BinOp::Lt, 3)),
            TokenKind::LtEq => Some((V2BinOp::Le, 3)),
            TokenKind::Gt => Some((V2BinOp::Gt, 3)),
            TokenKind::GtEq => Some((V2BinOp::Ge, 3)),
            TokenKind::Pipe => Some((V2BinOp::BitOr, 4)),
            TokenKind::Caret => Some((V2BinOp::BitXor, 5)),
            TokenKind::Amp => Some((V2BinOp::BitAnd, 6)),
            TokenKind::Plus => Some((V2BinOp::Add, 7)),
            TokenKind::Minus => Some((V2BinOp::Sub, 7)),
            TokenKind::Star => Some((V2BinOp::Mul, 8)),
            TokenKind::Slash => Some((V2BinOp::Div, 8)),
            TokenKind::Percent => Some((V2BinOp::Mod, 8)),
            _ => None,
        }
    }

    /// A prefix-unary expression followed by any number of `as i16` casts. As in Rust, `as`
    /// binds looser than the prefix operators (`-x as i16` is `(-x) as i16`) and tighter than
    /// every binary operator.
    fn parse_unary_expr(&mut self) -> Result<V2Expr> {
        let mut expr = self.parse_prefix_expr()?;
        // Each cast nests the expression one level deeper, so it counts toward the limit.
        let mut casts = 0;
        while matches!(&self.peek().kind, TokenKind::Ident(s) if s == "as") {
            let span = self.span();
            self.bump();
            self.enter_nesting(span)?;
            casts += 1;
            if !self.eat_ident("i16") {
                return Err(Error::at(
                    self.span(),
                    "expected 'i16' after 'as' (only 'as i16' casts are supported; use 'T::from_raw(..)' to build an enum or bitflags value)",
                ));
            }
            // `x as i16 as i16` is `x as i16`: a chain adds one node, however long.
            if !matches!(
                expr,
                V2Expr::Unary {
                    op: V2UnaryOp::AsI16,
                    ..
                }
            ) {
                expr = V2Expr::Unary {
                    span,
                    op: V2UnaryOp::AsI16,
                    inner: Box::new(expr),
                };
            }
        }
        for _ in 0..casts {
            self.leave_nesting();
        }
        Ok(expr)
    }

    fn parse_prefix_expr(&mut self) -> Result<V2Expr> {
        let span = self.span();
        match self.peek().kind {
            TokenKind::Bang => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Unary {
                    span,
                    op: V2UnaryOp::Not,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Minus => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Unary {
                    span,
                    op: V2UnaryOp::Neg,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Star => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Deref {
                    span,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Amp => {
                self.bump();
                if !self.eat_ident("mut") {
                    return Err(Error::at(
                        span,
                        "expected '&mut <place>' for mutable reference argument",
                    ));
                }
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::MutRef {
                    span,
                    inner: Box::new(inner?),
                })
            }
            _ => self.parse_postfix_expr(),
        }
    }

    fn parse_turbofish_type_args(&mut self) -> Result<Vec<V2Type>> {
        self.expect(&TokenKind::ColonColon, "'::'")?;
        self.expect(&TokenKind::Lt, "'<'")?;
        let mut types = Vec::new();
        while !self.eat(&TokenKind::Gt) {
            types.push(self.parse_type()?);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::Gt, "'>'")?;
                break;
            }
        }
        if types.is_empty() {
            return Err(Error::at(
                self.span(),
                "turbofish '::<...>' requires at least one type argument",
            ));
        }
        Ok(types)
    }

    fn parse_postfix_expr(&mut self) -> Result<V2Expr> {
        let mut expr = self.parse_primary_expr()?;
        let mut chain = 0usize;
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    let (field, _) = self.expect_ident("field or method name")?;
                    if self.peek().kind == TokenKind::ColonColon
                        && self.peek_at(1).kind == TokenKind::Lt
                    {
                        if field == "has_bit" {
                            return Err(Error::at(
                                span,
                                "'.has_bit(bit)' does not take type arguments",
                            ));
                        }
                        let type_args = self.parse_turbofish_type_args()?;
                        let args = if FLAG_LIST_METHODS.contains(&field.as_str()) {
                            self.parse_flag_list_args(&field)?
                        } else {
                            self.parse_call_args(field == "unwrap_or_else")?
                        };
                        refuse_play_events(span, &field, &args)?;
                        expr = V2Expr::MethodCall {
                            span,
                            receiver: Box::new(expr),
                            method: field,
                            type_args,
                            args,
                        };
                        self.pin_first_destination(&mut expr);
                    } else if self.peek().kind == TokenKind::LParen {
                        let args = if FLAG_LIST_METHODS.contains(&field.as_str()) {
                            self.parse_flag_list_args(&field)?
                        } else {
                            self.parse_call_args(field == "unwrap_or_else")?
                        };
                        refuse_play_events(span, &field, &args)?;
                        if field == "has_bit" {
                            let [arg] = args.as_slice() else {
                                return Err(Error::at(
                                    span,
                                    "'.has_bit(bit)' takes exactly 1 positional argument",
                                ));
                            };
                            expr = V2Expr::Binary {
                                span,
                                lhs: Box::new(expr),
                                op: V2BinOp::FlagTest,
                                rhs: Box::new(arg.value.clone()),
                            };
                        } else {
                            expr = V2Expr::MethodCall {
                                span,
                                receiver: Box::new(expr),
                                method: field,
                                type_args: Vec::new(),
                                args,
                            };
                            self.take_find_test_tail(&expr)?;
                            self.pin_first_destination(&mut expr);
                        }
                    } else if matches!(&expr, V2Expr::Ident(_, w) if w == "world") {
                        // `world.hour` is the engine global it names: `global[0]`.
                        let Some(index) = world_global(&field) else {
                            return Err(unknown_world_global_err(span, &field));
                        };
                        expr = V2Expr::Index {
                            span,
                            base: Box::new(V2Expr::Ident(span, "global".to_owned())),
                            index: Box::new(V2Expr::Int(span, i64::from(index))),
                        };
                    } else {
                        expr = V2Expr::Field {
                            span,
                            base: Box::new(expr),
                            field,
                        };
                    }
                }
                TokenKind::ColonColon if self.peek_at(1).kind == TokenKind::Lt => {
                    let span = self.span();
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    refuse_staged_temps(&expr)?;
                    let type_args = self.parse_turbofish_type_args()?;
                    let args = self.parse_call_args(false)?;
                    expr = V2Expr::Call {
                        span,
                        callee: Box::new(expr),
                        type_args,
                        args,
                    };
                }
                TokenKind::LBracket => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    self.enter_nesting(span)?;
                    let index = self.parse_expr();
                    self.leave_nesting();
                    let index = index?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    // The compile parse marks an argument word named by number inside
                    // `unsafe { }`, whose wrapper it erases.
                    if self.erase_unsafe_exprs
                        && self.unsafe_depth > 0
                        && let V2Expr::Ident(at, b) = &mut expr
                        && b == "param"
                    {
                        at.column = crate::v2::ast::UNSAFE_PARAM_COLUMN;
                    }
                    expr = V2Expr::Index {
                        span,
                        base: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                TokenKind::Question => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    expr = V2Expr::Try {
                        span,
                        inner: Box::new(expr),
                        assert: false,
                    };
                }
                TokenKind::LParen => {
                    let span = self.span();
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    refuse_staged_temps(&expr)?;
                    let args = self.parse_call_args(false)?;
                    expr = V2Expr::Call {
                        span,
                        callee: Box::new(expr),
                        type_args: Vec::new(),
                        args,
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    /// Parses the `([A, B, ..])` argument of a bitflags list method (`set_all`, `clear_all`,
    /// `contains_all`, `contains_any`). The list is a parse-level form: each element becomes a
    /// positional argument of the method call, and `[..]` is accepted nowhere else.
    fn parse_flag_list_args(&mut self, method: &str) -> Result<Vec<CallArg>> {
        let open_span = self.expect(&TokenKind::LParen, "'('")?;
        if self.peek().kind != TokenKind::LBracket {
            return Err(Error::at(
                self.span(),
                format!("'.{method}(...)' takes a bracketed list of flags: '.{method}([A, B])'"),
            ));
        }
        self.bump(); // '['
        self.enter_nesting(open_span)?;
        let mut args = Vec::new();
        let res = loop {
            if self.eat(&TokenKind::RBracket) {
                break Ok(());
            }
            let aspan = self.span();
            // The list folds into a union nested one level per flag, so it shares the
            // nesting limit a written-out union has.
            if args.len() == MAX_NESTING_DEPTH {
                break Err(Error::at(
                    aspan,
                    format!("'.{method}([..])' lists more than {MAX_NESTING_DEPTH} flags"),
                ));
            }
            match self.parse_expr() {
                Ok(value) => args.push(CallArg { span: aspan, value }),
                Err(e) => break Err(e),
            }
            if !self.eat(&TokenKind::Comma) {
                break self.expect(&TokenKind::RBracket, "']'").map(|_| ());
            }
        };
        self.leave_nesting();
        res?;
        if self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                format!("'.{method}(...)' takes exactly one argument: the list of flags"),
            ));
        }
        self.bump(); // ')'
        Ok(args)
    }

    /// `SetToNext::..find(|o| { ..; test })`: the closure's block ends in its test, a tail
    /// expression the block's value (v3.4 Wave 10D-1, [`crate::v2::cursor::FIND`]), which is
    /// then no tail a function body must take.
    fn take_find_test_tail(&mut self, expr: &V2Expr) -> Result<()> {
        let Some((_, _, [arg])) = crate::v2::cursor::set_find(expr) else {
            return Ok(());
        };
        let V2Expr::Closure { span, body, .. } = &arg.value else {
            return Ok(());
        };
        if !self.block_closures.contains(span) {
            return Ok(());
        }
        match body.last() {
            Some(V2Stmt::Expr { span, .. })
                if self.tails.contains(span) && !self.nonfinal_tails.contains(span) =>
            {
                self.tails.retain(|t| t != span);
                Ok(())
            }
            _ => Err(Error::at(
                *span,
                "the closure of 'SetToNext::..find(..)' ends in the test each object must pass, written without ';' ('|o| { let r = o.room; r == 2 }'; an 'if' or 'match' test goes in parentheses: '|o| { (if o.room == 2 { true } else { false }) }')",
            )),
        }
    }

    /// `bare_closure`: whether a closure with no parameter (`|| value`) may be passed, as
    /// `.unwrap_or_else(..)`'s default only.
    fn parse_call_args(&mut self, bare_closure: bool) -> Result<Vec<CallArg>> {
        let open_span = self.expect(&TokenKind::LParen, "'('")?;
        self.enter_nesting(open_span)?;
        let mut args = Vec::new();
        let res = loop {
            if self.eat(&TokenKind::RParen) {
                break Ok(args);
            }
            let aspan = self.span();
            let parsed = if matches!(&self.peek().kind, TokenKind::Ident(_))
                && self.peek_at(1).kind == TokenKind::Colon
            {
                let name = match &self.peek().kind {
                    TokenKind::Ident(n) => n.clone(),
                    _ => unreachable!(),
                };
                Err(Error::at(
                    aspan,
                    format!(
                        "named call argument '{name}: ...' is not supported in .antics v2; use positional arguments or a builder method"
                    ),
                ))
            } else if self.peek().kind == TokenKind::LBracket {
                let bspan = self.bump().span;
                self.enter_nesting(bspan)?;
                let arr = self.parse_array_expr(bspan);
                self.leave_nesting();
                arr
            } else if self.peek().kind == TokenKind::OrOr {
                // `|| value`: a closure with no parameter (`.unwrap_or_else(|| d)`'s default),
                // one value expression.
                let cspan = self.bump().span;
                if !bare_closure {
                    Err(Error::at(
                        cspan,
                        "a closure with no parameter ('|| value') is '.unwrap_or_else(..)''s default only",
                    ))
                } else if self.peek().kind == TokenKind::LBrace {
                    Err(Error::at(
                        self.span(),
                        "a closure with no parameter is one value expression ('|| value'), not a block",
                    ))
                } else {
                    let espan = self.span();
                    self.unpinned(Self::parse_expr).map(|expr| V2Expr::Closure {
                        span: aspan,
                        param: String::new(),
                        body: vec![V2Stmt::Expr { span: espan, expr }],
                    })
                }
            } else if self.eat(&TokenKind::Pipe) {
                // The closure's parameter is bound in its body only.
                let vars_in_scope = self.bound_vars.clone();
                let closure = (|| -> Result<V2Expr> {
                    let (param, _) = self.expect_binding_ident("closure parameter name")?;
                    self.expect(&TokenKind::Pipe, "'|'")?;
                    // `|p| test`: an iterator combinator's test, the closure's one expression.
                    let body = if self.peek().kind == TokenKind::LBrace {
                        self.block_closures.push(aspan);
                        self.parse_block()?
                    } else {
                        let espan = self.span();
                        let expr = self.unpinned(Self::parse_expr)?;
                        vec![V2Stmt::Expr { span: espan, expr }]
                    };
                    Ok(V2Expr::Closure {
                        span: aspan,
                        param,
                        body,
                    })
                })();
                self.bound_vars = vars_in_scope;
                closure
            } else {
                self.parse_expr()
            };
            match parsed {
                Ok(value) => args.push(CallArg { span: aspan, value }),
                Err(e) => break Err(e),
            }
            if !self.eat(&TokenKind::Comma) {
                if let Err(e) = self.expect(&TokenKind::RParen, "')'") {
                    break Err(e);
                }
                break Ok(args);
            }
        };
        self.leave_nesting();
        res
    }

    fn parse_primary_expr(&mut self) -> Result<V2Expr> {
        let start = self.pos;
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(v) => {
                self.bump();
                Ok(V2Expr::Int(tok.span, v))
            }
            TokenKind::Str(s) => {
                self.bump();
                Ok(V2Expr::Str(tok.span, s))
            }
            TokenKind::Ident(s) => {
                self.bump();
                match s.as_str() {
                    "true" => Ok(V2Expr::Bool(tok.span, true)),
                    "false" => Ok(V2Expr::Bool(tok.span, false)),
                    "_" => Err(Error::at(
                        tok.span,
                        "'_' is not a value: it only discards one ('let _ = expr;')",
                    )),
                    "assert" if self.peek().kind == TokenKind::Bang => Err(Error::at(
                        tok.span,
                        "'assert!(cond)' is not a value: it is a statement ('assert!(cond);')",
                    )),
                    "assert_eq" | "assert_ne" if self.peek().kind == TokenKind::Bang => {
                        Err(Error::at(
                            tok.span,
                            format!(
                                "'{s}!(left, right)' is not a value: it is a statement ('{s}!(left, right);')"
                            ),
                        ))
                    }
                    "panic" if self.peek().kind == TokenKind::Bang => Err(Error::at(
                        tok.span,
                        "'panic!()' is not a value: it is a statement ('panic!();') or a diverging branch ('else { panic!() }', '_ => panic!(),')",
                    )),
                    crate::v2::temp_args::CALL_WITH_TEMPS
                        if self.peek().kind == TokenKind::Bang =>
                    {
                        self.parse_call_with_temps(tok.span)
                    }
                    "unsafe"
                        if self.peek().kind == TokenKind::LBrace
                            && self.bare_unsafe_at != Some(start) =>
                    {
                        if let Some((depth, candidate)) = &mut self.block_boundary
                            && *depth == self.depth
                        {
                            *candidate = Some(start);
                        }
                        self.bump();
                        self.enter_nesting(tok.span)?;
                        self.unsafe_depth += 1;
                        let inner = self.parse_expr();
                        self.unsafe_depth -= 1;
                        self.leave_nesting();
                        let inner = inner?;
                        self.expect(&TokenKind::RBrace, "'}' after unsafe expression")?;
                        if let Some(syntax) = &mut self.syntax {
                            syntax.unsafe_braces.push((start + 1, self.pos - 1));
                        }
                        if self.erase_unsafe_exprs {
                            Ok(inner)
                        } else {
                            Ok(V2Expr::Unsafe {
                                span: tok.span,
                                inner: Box::new(inner),
                            })
                        }
                    }
                    "match" => self.parse_match_expr(tok.span),
                    "if" => self.parse_if_expr(tok.span),
                    _ => {
                        if self.peek().kind == TokenKind::ColonColon
                            && self.peek_at(1).kind != TokenKind::Lt
                        {
                            let mut segs = vec![s];
                            while self.peek().kind == TokenKind::ColonColon
                                && self.peek_at(1).kind != TokenKind::Lt
                            {
                                self.bump();
                                let (seg, _) = self.expect_ident("path segment")?;
                                segs.push(seg);
                            }
                            Ok(V2Expr::Path(tok.span, segs))
                        } else {
                            Ok(V2Expr::Ident(tok.span, s))
                        }
                    }
                }
            }
            TokenKind::LParen => {
                self.bump();
                self.enter_nesting(tok.span)?;
                let res = self.parse_paren_or_tuple_expr(tok.span);
                self.leave_nesting();
                res
            }
            other => Err(Error::at(
                tok.span,
                format!("expected expression, found {other:?}"),
            )),
        }
    }

    /// `call_with_temps!(<call>)`, its name already read: the call with the pass-through
    /// marker ([`crate::v2::temp_args::WITH_TEMPS`]) as its last argument. Only inside
    /// `unsafe { }`, and only around a call that passes no `temps` of its own.
    fn parse_call_with_temps(&mut self, span: Span) -> Result<V2Expr> {
        use crate::v2::temp_args::{is_staged_temps, is_with_temps_marker, with_temps_marker};
        if self.unsafe_depth == 0 {
            return Err(Error::at(
                span,
                "'call_with_temps!(..)' is only allowed inside 'unsafe { }': it passes the caller's raw 'temp[0]'..'temp[7]' as the callee's arguments, bypassing its parameter list",
            ));
        }
        self.expect(&TokenKind::Bang, "'!'")?;
        self.expect(&TokenKind::LParen, "'(' after 'call_with_temps!'")?;
        // Refused by token: the compile parse erases an `unsafe { }` wrapper, and the call
        // would pass in one parse and not in another.
        if matches!(&self.peek().kind, TokenKind::Ident(w) if w == "unsafe") {
            return Err(Error::at(
                self.span(),
                "'call_with_temps!(..)' takes the call itself, already inside its own 'unsafe { }': write 'unsafe { call_with_temps!(g::f()) }'",
            ));
        }
        self.enter_nesting(span)?;
        let inner = self.parse_expr();
        self.leave_nesting();
        let mut inner = inner?;
        if self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                "'call_with_temps!(..)' takes one call ('call_with_temps!(self.f(sim))'), and nothing after it",
            ));
        }
        self.bump();
        let args = match &mut inner {
            V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } => args,
            V2Expr::Try { span: at, .. } => {
                return Err(Error::at(
                    *at,
                    "'?' goes after 'call_with_temps!(..)', not inside it: 'call_with_temps!(self.f(sim))?'",
                ));
            }
            other => {
                return Err(Error::at(
                    other.span(),
                    "'call_with_temps!(..)' takes a call of a tree or an 'extern mod' fn ('call_with_temps!(self.f(sim))', 'call_with_temps!(g::f())'), not another expression",
                ));
            }
        };
        if args.iter().any(|a| is_with_temps_marker(&a.value)) {
            return Err(Error::at(
                span,
                "'call_with_temps!(..)' is written once around a call",
            ));
        }
        // A bare `temps` may be a binding (a Sim handle, a cursor handle): lowering tells it
        // from the pass-through once the Sim and cursor arguments are taken out.
        if let Some(a) = args.iter().find(|a| is_staged_temps(&a.value)) {
            return Err(Error::at(
                a.span,
                "'call_with_temps!(..)' already passes the caller's temps: drop the call's 'temps' argument",
            ));
        }
        args.push(with_temps_marker(span));
        Ok(inner)
    }

    fn parse_paren_or_tuple_expr(&mut self, span: Span) -> Result<V2Expr> {
        let first = self.parse_expr()?;
        if self.eat(&TokenKind::Comma) {
            let mut elems = vec![first];
            while !self.eat(&TokenKind::RParen) {
                elems.push(self.parse_expr()?);
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
            Ok(V2Expr::Tuple(span, elems))
        } else {
            self.expect(&TokenKind::RParen, "')'")?;
            Ok(first)
        }
    }

    fn parse_array_expr(&mut self, span: Span) -> Result<V2Expr> {
        let mut elems = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            elems.push(self.parse_expr()?);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        Ok(V2Expr::Array(span, elems))
    }
}

/// v3.2 Wave 6G-3 retired `f(.., temps(..))` (see [`crate::v2::temp_args`]): a call of the bare
/// name `temps` is refused where it is read, so `fmt`, `lint` and a `check` that lowers
/// nothing refuse it too, unless the lifter's guard is held. A bare call `temps(..)` named that
/// form before, never an item, so no other call is refused.
fn refuse_staged_temps(callee: &V2Expr) -> Result<()> {
    match callee {
        V2Expr::Ident(at, n)
            if n == crate::v2::temp_args::TEMPS
                && !crate::v2::temp_args::pass_through_allowed() =>
        {
            Err(crate::v2::temp_args::retired_staged(*at))
        }
        _ => Ok(()),
    }
}

/// v3.0 retired `X.play_events(|event| { .. })`: refused where it is read, so `fmt`, `lint`
/// and a `check` that lowers nothing refuse it too.
fn refuse_play_events(span: Span, method: &str, args: &[CallArg]) -> Result<()> {
    if method != "play_events"
        || !args
            .iter()
            .any(|a| matches!(a.value, V2Expr::Closure { .. }))
    {
        return Ok(());
    }
    Err(Error::at(
        span,
        "v3.0 retired 'Anim::...play_events(|event| { .. })': loop over the animation's events with 'for event in Anim::...event_param() { .. }'",
    ))
}
