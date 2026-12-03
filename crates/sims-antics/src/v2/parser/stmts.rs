//! Blocks, constant bindings, statements, bit assignments and `let`.

use super::*;

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Vec<V2Stmt>> {
        let span = self.expect(&TokenKind::LBrace, "'{'")?;
        self.enter_nesting(span)?;
        let mut items = Vec::new();
        let mut binds = false;
        let res = loop {
            if self.eat(&TokenKind::RBrace) {
                break Ok(());
            }
            if self.peek().kind == TokenKind::Eof {
                break Err(Error::at(span, "unterminated '{ ... }' block"));
            }
            if self.is_ident("dead_nodes") && self.peek_at(1).kind == TokenKind::LBrace {
                let dspan = self.span();
                if self.dead_nodes_depth != Some(self.depth) {
                    break Err(Error::at(
                        dspan,
                        "a 'dead_nodes { .. }' block goes only at the end of a tree's body (a \
                         '#[bhav] fn' or a lifecycle block), not in a nested block or a helper fn",
                    ));
                }
                match self.parse_dead_nodes() {
                    Ok(dead) => self.dead_nodes = Some(dead),
                    Err(e) => break Err(e),
                }
                if !self.eat(&TokenKind::RBrace) {
                    break Err(Error::at(
                        self.span(),
                        "a 'dead_nodes { .. }' block must end its tree's body: nothing may \
                         follow it",
                    ));
                }
                break Ok(());
            }
            if self.at_const_binding() {
                binds = true;
                match self.parse_const_binding() {
                    Ok(b) => items.push(BlockItem::Bind(b)),
                    Err(e) => break Err(e),
                }
                continue;
            }
            match self.parse_stmt() {
                Ok(s) => items.push(BlockItem::Stmt(s)),
                Err(e) => break Err(e),
            }
        };
        self.leave_nesting();
        res?;
        if !binds {
            return Ok(items
                .into_iter()
                .map(|i| match i {
                    BlockItem::Stmt(s) => s,
                    BlockItem::Bind(_) => unreachable!("no bindings"),
                })
                .collect());
        }
        specialize::expand_block(items)
    }

    /// `const NAME = ..` or `const (A, B) = ..` inside a block.
    fn at_const_binding(&self) -> bool {
        self.is_ident("const")
            && matches!(
                (&self.peek_at(1).kind, &self.peek_at(2).kind),
                (TokenKind::Ident(_), TokenKind::Assign) | (TokenKind::LParen, _)
            )
    }

    /// `const NAME = <selector>;` / `const (A, B) = <selector>;`, where the selector is a
    /// `match` or an `if` chain whose arms yield compile-time operands or leave the block (see
    /// [`specialize`]).
    fn parse_const_binding(&mut self) -> Result<ConstBinding> {
        let span = self.bump().span; // 'const'
        let (names, tuple) = if self.eat(&TokenKind::LParen) {
            let mut names = Vec::new();
            loop {
                let (n, s) = self.expect_ident("bound name")?;
                reject_world_binding(&n, s)?;
                names.push((s, n));
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                if self.peek().kind == TokenKind::RParen {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "')'")?;
            if names.len() < 2 {
                return Err(Error::at(
                    span,
                    "a tuple const binding names at least two values",
                ));
            }
            (names, true)
        } else {
            let (n, s) = self.expect_ident("bound name")?;
            reject_world_binding(&n, s)?;
            (vec![(s, n)], false)
        };
        self.expect(&TokenKind::Assign, "'='")?;
        let sel_span = self.span();
        let selector = if self.eat_ident("match") {
            self.parse_binding_match(sel_span)?
        } else if self.eat_ident("if") {
            self.parse_binding_if(sel_span)?
        } else {
            return Err(Error::at(
                sel_span,
                "a const binding inside a block chooses its value with 'match' or 'if' (a plain constant belongs at object or file scope)",
            ));
        };
        self.expect(&TokenKind::Semicolon, "';'")?;
        let binding = ConstBinding {
            span,
            names,
            tuple,
            selector,
        };
        // Names are substituted where they are used, so a yielded name must mean the same
        // value there as at the test: a variable could have changed in between.
        if let Some((yspan, n)) = specialize::yielded_idents_at(&binding)
            .into_iter()
            .find(|(_, n)| self.bound_vars.contains(n))
        {
            return Err(Error::at(
                yspan,
                format!(
                    "a const binding yields compile-time operands, and '{n}' is a variable; \
                     use a 'let' with 'match' or 'if' for a run-time value"
                ),
            ));
        }
        Ok(binding)
    }

    fn parse_binding_match(&mut self, span: Span) -> Result<Selector> {
        self.enter_nesting(span)?;
        let res = (|| {
            let scrutinee = self.parse_expr()?;
            let open_span = self.expect(&TokenKind::LBrace, "'{'")?;
            let mut arms = Vec::new();
            loop {
                if self.eat(&TokenKind::RBrace) {
                    break;
                }
                if self.peek().kind == TokenKind::Eof {
                    return Err(Error::at(open_span, "unterminated 'match { ... }' block"));
                }
                let arm_span = self.span();
                let pattern = self.parse_match_pattern()?;
                self.expect(&TokenKind::FatArrow, "'=>'")?;
                let arm = self.parse_binding_arm(true)?;
                arms.push((arm_span, pattern, arm));
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBrace, "',' or '}'")?;
                    break;
                }
            }
            if arms.is_empty() {
                return Err(Error::at(span, "'match' must have at least one arm"));
            }
            Ok(Selector::Match {
                span,
                scrutinee,
                arms,
            })
        })();
        self.leave_nesting();
        res
    }

    fn parse_binding_if(&mut self, span: Span) -> Result<Selector> {
        self.enter_nesting(span)?;
        let res = (|| {
            let mut arms = Vec::new();
            let mut arm_span = span;
            loop {
                let cond = self.parse_expr()?;
                let arm = self.parse_binding_arm(false)?;
                arms.push((arm_span, cond, arm));
                if !self.eat_ident("else") {
                    return Err(Error::at(
                        span,
                        "a const binding 'if' needs an 'else' (every path binds the names or leaves the block)",
                    ));
                }
                if self.is_ident("if") {
                    arm_span = self.bump().span;
                    continue;
                }
                let else_arm = self.parse_binding_arm(false)?;
                return Ok(Selector::If {
                    arms,
                    else_arm: Box::new(else_arm),
                });
            }
        })();
        self.leave_nesting();
        res
    }

    /// One arm of a binding: a value or tuple (`v`, `(a, b)`; braced as `{ v }` in an `if`),
    /// `break` / `continue` / `return ..` (in a `match`), or a block that leaves (`{ ..; return
    /// false; }`).
    fn parse_binding_arm(&mut self, in_match: bool) -> Result<Arm> {
        let span = self.span();
        if self.peek().kind == TokenKind::LBrace {
            // `{ value }` or a block of statements.
            let (saved_pos, saved_depth, saved_tails, saved_arm_tails) =
                (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
            self.bump();
            let starts_stmt = matches!(
                &self.peek().kind,
                TokenKind::Ident(k) if matches!(k.as_str(), "break" | "continue" | "return" | "let" | "if" | "match" | "while" | "loop" | "for" | "repeat" | "with" | "defer" | "animate")
            ) || matches!(
                self.peek().kind,
                TokenKind::RawBlock(_) | TokenKind::Label(_)
            );
            if !starts_stmt
                && let Ok(value) = self.parse_expr()
                && self.eat(&TokenKind::RBrace)
            {
                return Ok(values_arm(span, value));
            }
            self.pos = saved_pos;
            self.depth = saved_depth;
            self.tails.truncate(saved_tails);
            self.arm_tails.truncate(saved_arm_tails);
            return Ok(Arm::Diverge(self.parse_block()?));
        }
        if !in_match {
            return Err(Error::at(span, "expected '{' after the condition"));
        }
        if let Some(stmt) = self.parse_bare_exit()? {
            return Ok(Arm::Diverge(vec![stmt]));
        }
        Ok(values_arm(span, self.parse_expr()?))
    }

    pub(super) fn parse_stmt(&mut self) -> Result<V2Stmt> {
        let span = self.span();
        if let TokenKind::RawBlock(code) = &self.peek().kind {
            let code = code.clone();
            self.bump();
            return Ok(V2Stmt::RawAir { span, code });
        }
        if self.at_const_binding() {
            return Err(Error::at(
                span,
                "a const binding must be a statement of a '{ ... }' block (its region is the statements after it)",
            ));
        }
        if self.peek().kind == TokenKind::HashBracket {
            return self.parse_attr_stmt(span);
        }
        if matches!(self.peek().kind, TokenKind::Label(_)) {
            return self.parse_labelled_stmt(span);
        }
        if let Some(stmt) = self.parse_panic_macro()? {
            // `panic!();`, or `{ .. panic!() }` as a block's last statement (Rust's tail form),
            // which a tree's `dead_nodes { .. }` footer may follow.
            if self.peek().kind != TokenKind::RBrace && !self.at_dead_nodes_footer() {
                self.expect(&TokenKind::Semicolon, "';'")?;
            }
            return Ok(stmt);
        }
        if let TokenKind::Ident(kw) = &self.peek().kind {
            match kw.as_str() {
                "let" => return self.parse_let_stmt(span),
                "with" => return self.parse_with_lock_stmt(span),
                "defer" => {
                    self.bump();
                    let body = self.parse_block()?;
                    return Ok(V2Stmt::Defer { span, body });
                }
                "repeat" if self.at_removed_repeat_stmt() => {
                    return Err(Error::at(span, REMOVED_REPEAT));
                }
                "while" => return self.parse_while_stmt(span),
                "loop" if self.peek_at(1).kind == TokenKind::LBrace => {
                    return self.parse_loop_stmt(span);
                }
                "for" => return self.parse_for_stmt(span),
                "if" => return self.parse_if_stmt(span),
                "match" => return self.parse_match_stmt(span),
                "break" => {
                    self.bump();
                    let label = self.parse_jump_label();
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Break { span, label });
                }
                "continue" => {
                    self.bump();
                    let label = self.parse_jump_label();
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Continue { span, label });
                }
                "return" => {
                    self.bump();
                    if self.eat(&TokenKind::Semicolon) {
                        return Ok(V2Stmt::Return {
                            span,
                            value: None,
                            bare_error: false,
                        });
                    }
                    let bare_error =
                        self.is_ident("error") && self.peek_at(1).kind == TokenKind::Semicolon;
                    let expr = self.parse_expr()?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Return {
                        span,
                        value: Some(expr),
                        bare_error,
                    });
                }
                _ => {}
            }
        }

        // Parse expression or assignment statement.
        let lhs = self.parse_expr()?;
        if let TokenKind::Ident(op) = &self.peek().kind
            && matches!(op.as_str(), "flag_set" | "flag_clear")
        {
            let replacement = if op == "flag_set" {
                "lhs.set_bit(rhs);"
            } else {
                "lhs.clear_bit(rhs);"
            };
            return Err(Error::at(
                self.span(),
                format!("the infix '{op}' operator was removed: use '{replacement}' instead"),
            ));
        }
        if let Some(op) = self.try_eat_assign_op() {
            let value = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(V2Stmt::Assign {
                span,
                target: lhs,
                op,
                value,
                pad4: None,
            });
        }
        if let Some(stmt) = Self::try_bit_assign_stmt(span, &lhs)? {
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(stmt);
        }
        if self.peek().kind == TokenKind::RBrace || self.at_dead_nodes_footer() {
            // A tail expression if it ends a value-returning function body (else an error at
            // the end of the file). A tree body's `dead_nodes { .. }` footer is no statement,
            // so a tail may stand before it.
            self.tails.push(span);
        } else {
            self.expect(&TokenKind::Semicolon, "';'")?;
        }
        Ok(V2Stmt::Expr { span, expr: lhs })
    }

    /// Converts `target.set_bit(bit)` / `target.clear_bit(bit)` in statement position into
    /// `V2Stmt::Assign { op: FlagSet | FlagClear }`.
    pub(super) fn try_bit_assign_stmt(span: Span, expr: &V2Expr) -> Result<Option<V2Stmt>> {
        let V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } = expr
        else {
            return Ok(None);
        };
        if !matches!(method.as_str(), "set_bit" | "clear_bit") {
            return Ok(None);
        }
        if !type_args.is_empty() {
            return Err(Error::at(
                *mspan,
                format!("'.{method}(bit)' does not take type arguments"),
            ));
        }
        let [arg] = args.as_slice() else {
            return Err(Error::at(
                *mspan,
                format!("'.{method}(bit)' takes exactly 1 positional argument"),
            ));
        };
        let op = if method == "set_bit" {
            V2AssignOp::FlagSet
        } else {
            V2AssignOp::FlagClear
        };
        Ok(Some(V2Stmt::Assign {
            span,
            target: (**receiver).clone(),
            op,
            value: arg.value.clone(),
            pad4: None,
        }))
    }

    pub(super) fn try_eat_assign_op(&mut self) -> Option<V2AssignOp> {
        let op = match &self.peek().kind {
            TokenKind::Assign => V2AssignOp::Set,
            TokenKind::PlusEq => V2AssignOp::Add,
            TokenKind::MinusEq => V2AssignOp::Sub,
            TokenKind::StarEq => V2AssignOp::Mul,
            TokenKind::SlashEq => V2AssignOp::Div,
            TokenKind::PercentEq => V2AssignOp::Mod,
            TokenKind::AmpEq => V2AssignOp::BitAnd,
            TokenKind::PipeEq => V2AssignOp::BitOr,
            TokenKind::CaretEq => V2AssignOp::BitXor,
            _ => return None,
        };
        self.bump();
        Some(op)
    }

    pub(super) fn parse_let_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'let'
        // `let Some(name [: Type]) = expr else { ... };`
        if self.eat_ident("Some") {
            self.expect(&TokenKind::LParen, "'('")?;
            let (name, _) = self.expect_binding_ident("binding name")?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::RParen, "')'")?;
            self.expect(&TokenKind::Assign, "'='")?;
            let init = self.parse_expr()?;
            if !self.eat_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "expected 'else { ... }' after 'let Some(...) = ...'",
                ));
            }
            let else_body = self.parse_block()?;
            self.eat(&TokenKind::Semicolon);
            return Ok(V2Stmt::LetSome {
                span,
                name,
                ty,
                init,
                else_body,
            });
        }

        let is_mut = self.eat_ident("mut");
        if self.is_ident("_") {
            // `let _ = expr;`: evaluate and discard; `_` binds nothing.
            let wild = self.span();
            self.bump();
            if is_mut {
                return Err(Error::at(
                    wild,
                    "'let mut _' has nothing to mutate: '_' binds no variable (write 'let _ = expr;')",
                ));
            }
            if self.peek().kind == TokenKind::Colon {
                return Err(Error::at(
                    self.span(),
                    "'let _' takes no type: '_' binds no variable (write 'let _ = expr;')",
                ));
            }
            if self.peek().kind != TokenKind::Assign {
                return Err(Error::at(
                    self.span(),
                    "'let _' needs a value to discard ('let _ = expr;')",
                ));
            }
            self.bump();
            let init = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(V2Stmt::Let {
                span,
                name: "_".to_owned(),
                ty: None,
                init,
                slot: None,
            });
        }
        let (name, _) = self.expect_binding_ident("variable name")?;
        let ty = if self.eat(&TokenKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        if self.peek().kind == TokenKind::Semicolon {
            let Some(ty) = ty else {
                return Err(Error::at(
                    span,
                    format!("uninitialized 'let {name};' needs a type ('let {name}: i16;')"),
                ));
            };
            self.bump();
            return Ok(V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot: None,
                param: None,
            });
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let init = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(V2Stmt::Let {
            span,
            name,
            ty,
            init,
            slot: None,
        })
    }
}
