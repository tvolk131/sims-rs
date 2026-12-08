//! Blocks, constant bindings, statements, bit assignments and `let`.

use super::*;

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Vec<V2Stmt>> {
        let span = self.expect(&TokenKind::LBrace, "'{'")?;
        self.enter_nesting(span)?;
        let mut items = Vec::new();
        let mut binds = false;
        let consts_in_scope = self.block_consts.len();
        // A `let` of this block goes out of scope at its end.
        let vars_in_scope = self.bound_vars.clone();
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
                // The lowering parse spells an `unsafe { }` block that declares nothing as
                // its statements, which build the same nodes: the cursor desugar then sees
                // each of them, as it would unwrapped.
                Ok(V2Stmt::Block {
                    body,
                    is_unsafe: true,
                    ..
                }) if self.erase_unsafe_exprs && !declares(&body) => {
                    items.extend(body.into_iter().map(BlockItem::Stmt));
                }
                Ok(s) => items.push(BlockItem::Stmt(s)),
                Err(e) => break Err(e),
            }
        };
        self.leave_nesting();
        self.block_consts.truncate(consts_in_scope);
        self.bound_vars = vars_in_scope;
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

    /// `unsafe { expr }` ending its block (a tail value, as in Rust: `fn f(&self) -> bool {
    /// unsafe { local[0] == 1 } }`), not an `unsafe { .. }` statement block: its braces hold
    /// one expression (no `;` directly inside, and it does not open with a statement keyword
    /// or a raw block) and the block's `}` (or the tree's `dead_nodes` footer) follows. A statement block holding only a bare expression was
    /// refused (`expected ';'`), so no statement block parses differently.
    fn at_unsafe_tail(&self) -> bool {
        let opens_stmt = match &self.peek_at(2).kind {
            // `panic!` / `assert!` open a statement; `panic` / `assert` alone are names.
            TokenKind::Ident(kw) if matches!(kw.as_str(), "panic" | "assert") => {
                self.peek_at(3).kind == TokenKind::Bang
            }
            TokenKind::Ident(kw) => matches!(
                kw.as_str(),
                "let"
                    | "const"
                    | "if"
                    | "match"
                    | "while"
                    | "loop"
                    | "for"
                    | "raw"
                    | "unsafe"
                    | "defer"
                    | "with"
                    | "return"
                    | "break"
                    | "continue"
            ),
            TokenKind::RBrace
            | TokenKind::LBrace
            | TokenKind::HashBracket
            | TokenKind::Label(_)
            | TokenKind::RawBlock(_)
            | TokenKind::Eof => true,
            _ => false,
        };
        if opens_stmt {
            return false;
        }
        let mut depth = 0usize;
        let mut k = 1;
        loop {
            match &self.peek_at(k).kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        // The block's `}`, or the tree's `dead_nodes { .. }` footer.
                        let next = &self.peek_at(k + 1).kind;
                        return *next == TokenKind::RBrace
                            || (self.dead_nodes_depth == Some(self.depth)
                                && matches!(next, TokenKind::Ident(w) if w == "dead_nodes")
                                && self.peek_at(k + 2).kind == TokenKind::LBrace);
                    }
                }
                TokenKind::Semicolon if depth == 1 => return false,
                TokenKind::Eof => return false,
                _ => {}
            }
            k += 1;
        }
    }

    /// `const NAME = ..` or `const (A, B) = ..` inside a block.
    fn at_const_binding(&self) -> bool {
        self.is_ident("const")
            && matches!(
                (&self.peek_at(1).kind, &self.peek_at(2).kind),
                (TokenKind::Ident(_), TokenKind::Assign | TokenKind::Colon)
                    | (TokenKind::LParen, _)
            )
    }

    /// `const NAME[: i16 | bool] = <compile-time operand>;` inside a block (see
    /// [`specialize`]). A run-time `if` / `match` selector, which `.antics` before v2.36 took
    /// here, is refused: as in Rust, a value chosen at run time is a `let`.
    fn parse_const_binding(&mut self) -> Result<ConstBinding> {
        let span = self.bump().span; // 'const'
        if self.peek().kind == TokenKind::LParen {
            return Err(Error::at(
                span,
                "a 'const' binds one name to a compile-time constant; a tuple of values chosen at run time is a 'let' per value (or write the branches out)",
            ));
        }
        let (n, s) = self.expect_ident("constant name")?;
        reject_world_binding(&n, s)?;
        let ty: Option<&'static str> = if self.eat(&TokenKind::Colon) {
            let (ty, ty_span) = self.expect_ident("constant type ('i16' or 'bool')")?;
            match ty.as_str() {
                "i16" => Some("i16"),
                "bool" => Some("bool"),
                _ => {
                    return Err(Error::at(
                        ty_span,
                        format!("a 'const' inside a block is an 'i16' or a 'bool', not '{ty}'"),
                    ));
                }
            }
        } else {
            None
        };
        self.expect(&TokenKind::Assign, "'='")?;
        let sel_span = self.span();
        if self.is_ident("if") || self.is_ident("match") {
            return Err(Error::at(
                sel_span,
                format!(
                    "a 'const' takes a compile-time constant, not a value chosen at run time; \
                     write 'let {n} = ..' (or the branches out)"
                ),
            ));
        }
        let value = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        // The value's type, where it is known here: a literal's, or another block `const`'s.
        let value_ty = match value.without_unsafe() {
            V2Expr::Bool(..) => Some("bool"),
            V2Expr::Int(..) | V2Expr::Unary { .. } => Some("i16"),
            V2Expr::Ident(_, m) => match self.block_consts.iter().rev().find(|(k, _)| k == m) {
                Some(&(_, t)) => t,
                None => {
                    self.item_const_read = true;
                    self.item_consts.get(m).copied()
                }
            },
            _ => None,
        };
        // A typed `const` is a value; a register bank (`const bank = temp;`) is an alias,
        // which has no type, and a bank's words are read at run time.
        if let (Some(t), V2Expr::Ident(_, m)) = (ty, value.without_unsafe())
            && value_ty.is_none()
            && matches!(
                m.as_str(),
                "temp"
                    | "temps"
                    | "local"
                    | "param"
                    | "self"
                    | "me"
                    | "my"
                    | "sim"
                    | "world"
                    | "bcon"
            )
        {
            return Err(Error::at(
                value.span(),
                format!(
                    "const '{n}' declared as {t} cannot name '{m}', which is read at run time; use a 'let'"
                ),
            ));
        }
        match (ty, value_ty) {
            (Some("i16"), Some("bool")) => {
                return Err(Error::at(
                    value.span(),
                    format!("const '{n}' declared as i16 cannot have a bool value"),
                ));
            }
            (Some("bool"), Some("i16")) => {
                return Err(Error::at(
                    value.span(),
                    format!("const '{n}' declared as bool cannot have an integer value"),
                ));
            }
            _ => {}
        }
        self.block_consts.push((n.clone(), ty.or(value_ty)));
        let binding = ConstBinding {
            span,
            name: (s, n),
            value,
        };
        // The value is substituted where the name is used, so a name it reads must mean the
        // same value there: a variable could have changed in between.
        if let Some((yspan, n)) = specialize::yielded_idents_at(&binding)
            .into_iter()
            .find(|(_, n)| self.bound_vars.contains(n))
        {
            return Err(Error::at(
                yspan,
                format!(
                    "a 'const' takes a compile-time constant, and '{n}' is a variable; use a 'let'"
                ),
            ));
        }
        Ok(binding)
    }

    pub(super) fn parse_stmt(&mut self) -> Result<V2Stmt> {
        let span = self.span();
        if let TokenKind::RawBlock(code) = &self.peek().kind {
            let code = crate::v2::ast::RawCode::from(code.as_str());
            self.bump();
            return Ok(V2Stmt::RawAir { span, code });
        }
        if self.at_const_binding() {
            return Err(Error::at(
                span,
                "a 'const' must be a statement of a '{ ... }' block (it names a value for the statements after it)",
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
        if let Some(stmt) = self.parse_assert_macro()? {
            // `assert!(cond);`, or a block's last statement before its `}` (as `panic!()`).
            if self.peek().kind != TokenKind::RBrace && !self.at_dead_nodes_footer() {
                self.expect(&TokenKind::Semicolon, "';'")?;
            }
            return Ok(stmt);
        }
        if let TokenKind::Ident(kw) = &self.peek().kind {
            match kw.as_str() {
                "let" => return self.parse_let_stmt(span),
                "with" => return self.parse_with_lock_stmt(span),
                "unsafe" if self.peek_at(1).kind == TokenKind::LBrace && !self.at_unsafe_tail() => {
                    self.bump();
                    self.unsafe_depth += 1;
                    let body = self.parse_block();
                    self.unsafe_depth -= 1;
                    let body = body?;
                    return Ok(V2Stmt::Block {
                        span,
                        label: String::new(),
                        body,
                        is_unsafe: true,
                    });
                }
                "defer" => {
                    self.bump();
                    let body = self.parse_block()?;
                    return Ok(V2Stmt::Defer { span, body });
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

    pub(super) fn parse_some_binding(
        &mut self,
    ) -> Result<(String, Option<Vec<String>>, Option<V2Type>)> {
        if self.peek().kind == TokenKind::LParen {
            return Ok((String::new(), Some(self.parse_tuple_binding()?), None));
        }
        let (name, _) = self.expect_binding_ident("binding name")?;
        let ty = if self.eat(&TokenKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        Ok((name, None, ty))
    }

    fn parse_tuple_binding(&mut self) -> Result<Vec<String>> {
        let span = self.span();
        self.expect(&TokenKind::LParen, "'('")?;
        let mut names = Vec::new();
        while !self.eat(&TokenKind::RParen) {
            let name = if self.eat_ident("_") {
                "_".to_owned()
            } else {
                let (name, at) = self.expect_binding_ident("tuple binding name")?;
                if names.contains(&name) {
                    return Err(Error::at(at, format!("duplicate tuple binding '{name}'")));
                }
                name
            };
            names.push(name);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RParen, "')'")?;
                break;
            }
        }
        if !(2..=8).contains(&names.len()) {
            return Err(Error::at(span, "tuple pattern needs 2 to 8 elements"));
        }
        Ok(names)
    }

    pub(super) fn parse_let_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'let'
        // `let Some(name [: Type]) = expr else { ... };`
        if self.eat_ident("Some") {
            self.expect(&TokenKind::LParen, "'('")?;
            let (name, tuple, ty) = self.parse_some_binding()?;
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
                tuple,
                ty,
                init,
                else_body,
            });
        }

        if self.peek().kind == TokenKind::LParen {
            let tuple = self.parse_tuple_binding()?;
            self.expect(&TokenKind::Assign, "'='")?;
            let init = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(V2Stmt::Let {
                span,
                name: String::new(),
                tuple: Some(tuple),
                ty: None,
                init,
                slot: None,
                temp: None,
                mut_handle: false,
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
                tuple: None,
                ty: None,
                init,
                slot: None,
                temp: None,
                mut_handle: false,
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
                temp: None,
            });
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let init = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        // Only a cursor handle's `mut` is recorded (see `V2Stmt::Let::mut_handle`).
        let mut_handle = is_mut && ty == Some(V2Type::Object);
        Ok(V2Stmt::Let {
            span,
            name,
            tuple: None,
            ty,
            init,
            slot: None,
            temp: None,
            mut_handle,
        })
    }
}

/// Whether `body` binds a name for the rest of its list or runs a `defer` at its end.
fn declares(body: &[V2Stmt]) -> bool {
    body.iter().any(|s| {
        matches!(
            s,
            V2Stmt::Let { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::LetUninit { .. }
                | V2Stmt::Defer { .. }
        )
    })
}
