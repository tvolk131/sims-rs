//! Blocks, constant bindings, statements, bit assignments and `let`.

use super::*;

/// The error for a `;` or an operator after an `unsafe { .. }` block that starts a statement.
const UNSAFE_BLOCK_ENDS_STMT: &str = "an 'unsafe { .. }' block of statements ends its \
     statement, as in Rust: no ';' or operator follows its '}'. For a value, write all of it \
     inside one 'unsafe { .. }' ('unsafe { a + b }'), or wrap the block in parentheses \
     ('(unsafe { a }) + b')";

/// A token that can only continue a value, never start a statement: after an `unsafe { .. }`
/// block among a block's statements it was always an error.
fn continues_value(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Semicolon
            | TokenKind::Dot
            | TokenKind::DotDot
            | TokenKind::DotDotEq
            | TokenKind::Question
            | TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::LtEq
            | TokenKind::GtEq
            | TokenKind::Lt
            | TokenKind::Gt
            | TokenKind::Assign
            | TokenKind::PlusEq
            | TokenKind::MinusEq
            | TokenKind::StarEq
            | TokenKind::SlashEq
            | TokenKind::PercentEq
            | TokenKind::AmpEq
            | TokenKind::PipeEq
            | TokenKind::CaretEq
            | TokenKind::Plus
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::Pipe
            | TokenKind::Caret
    )
}

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Vec<V2Stmt>> {
        // `#[stack_obj]` on a statement does not reach the statements of its blocks.
        self.unpinned(Self::parse_block_stmts)
    }

    fn parse_block_stmts(&mut self) -> Result<Vec<V2Stmt>> {
        let span = self.expect(&TokenKind::LBrace, "'{'")?;
        self.enter_nesting(span)?;
        let mut items = Vec::new();
        let mut binds = false;
        let consts_in_scope = self.block_consts.len();
        // A `let` of this block goes out of scope at its end.
        let vars_in_scope = self.bound_vars.clone();
        let tails_from = (self.tails.len(), self.arm_tails.len());
        // The last item as written is a statement: a tail in it may end the block.
        let mut ends_in_stmt = false;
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
                ends_in_stmt = false;
                match self.parse_const_binding() {
                    Ok(b) => items.push(BlockItem::Bind(b)),
                    Err(e) => break Err(e),
                }
                continue;
            }
            let stmt = self.parse_stmt();
            // In a block, the next statement starts after it: an arm's `}` may be followed by
            // its next pattern (`+1 =>`, `..0 =>`), so this is checked here, not in `parse_stmt`.
            if matches!(
                stmt,
                Ok(V2Stmt::Block {
                    is_unsafe: true,
                    ..
                })
            ) && continues_value(&self.peek().kind)
            {
                break Err(Error::at(self.span(), UNSAFE_BLOCK_ENDS_STMT));
            }
            match stmt {
                // The lowering parse spells an `unsafe { }` block that declares nothing as
                // its statements, which build the same nodes: the cursor desugar then sees
                // each of them, as it would unwrapped.
                Ok(V2Stmt::Block {
                    body,
                    is_unsafe: true,
                    ..
                }) if self.erase_unsafe_exprs && !declares(&body) => {
                    ends_in_stmt = !body.is_empty();
                    items.extend(body.into_iter().map(BlockItem::Stmt));
                }
                Ok(s) => {
                    ends_in_stmt = true;
                    let mut stmts = Vec::new();
                    super::branches::push_stmt(&mut stmts, s);
                    items.extend(stmts.into_iter().map(BlockItem::Stmt));
                }
                Err(e) => break Err(e),
            }
        };
        self.leave_nesting();
        self.block_consts.truncate(consts_in_scope);
        self.bound_vars = vars_in_scope;
        res?;
        if !ends_in_stmt {
            let tails = self.tails.get(tails_from.0..).unwrap_or_default();
            let arm_tails = self.arm_tails.get(tails_from.1..).unwrap_or_default();
            let left: Vec<Span> = tails.iter().chain(arm_tails).copied().collect();
            self.nonfinal_tails.extend(left);
        }
        let flat = if binds {
            specialize::expand_block(items)?
        } else {
            items
                .into_iter()
                .map(|i| match i {
                    BlockItem::Stmt(s) => s,
                    BlockItem::Bind(_) => unreachable!("no bindings"),
                })
                .collect()
        };
        nest_guards(flat)
    }

    /// `on_drop(|| {` opening a `let` value.
    pub(super) fn at_on_drop(&self) -> bool {
        self.is_ident("on_drop")
            && self.peek_at(1).kind == TokenKind::LParen
            && self.peek_at(2).kind == TokenKind::OrOr
    }

    /// `on_drop(|| { body })`: the closure's body (a block: the glue is statements).
    pub(super) fn parse_on_drop(&mut self) -> Result<Vec<V2Stmt>> {
        self.bump(); // 'on_drop'
        self.bump(); // '('
        let bar = self.bump().span; // '||'
        if self.peek().kind != TokenKind::LBrace {
            return Err(Error::at(
                bar,
                "'on_drop' takes a closure with a block body ('on_drop(|| { .. })')",
            ));
        }
        let body = self.parse_block()?;
        self.expect(&TokenKind::RParen, "')'")?;
        check_on_drop_glue(&body, 0, &mut Vec::new())?;
        Ok(body)
    }

    /// `unsafe { expr }` ending its block (a tail value, as in Rust: `fn f(&self) -> bool {
    /// unsafe { local[0] == 1 } }`), not an `unsafe { .. }` statement block: its braces hold
    /// one expression (no `;` directly inside, and it does not open with a statement keyword
    /// or a raw block) and the block's `}` (or the tree's `dead_nodes` footer) follows. A statement block holding only a bare expression was
    /// refused (`expected ';'`), so no statement block parses differently.
    fn at_unsafe_tail(&self) -> bool {
        self.unsafe_expr_close().is_some_and(|k| {
            // The block's `}`, or the tree's `dead_nodes { .. }` footer.
            let next = &self.peek_at(k + 1).kind;
            *next == TokenKind::RBrace
                || (self.dead_nodes_depth == Some(self.depth)
                    && matches!(next, TokenKind::Ident(w) if w == "dead_nodes")
                    && self.peek_at(k + 2).kind == TokenKind::LBrace)
        })
    }

    /// `unsafe { expr }?;` or `unsafe { expr };`: an expression statement whose `unsafe { }`
    /// holds one expression (as [`Self::at_unsafe_tail`] reads it) and is followed by `?`
    /// (v3.2 Wave 6G-1, for `unsafe { call_with_temps!(self.f(sim)) }?;`) or by its `;` (v3.3
    /// Wave 9D-1, as Rust reads `unsafe { f() };`: the statement `(unsafe { f() });`). A
    /// statement block followed by `?` or `;` was refused, so no statement block parses
    /// differently.
    fn at_unsafe_try(&self) -> bool {
        self.unsafe_expr_close().is_some_and(|k| {
            matches!(
                self.peek_at(k + 1).kind,
                TokenKind::Question | TokenKind::Semicolon
            )
        })
    }

    /// At `unsafe {`, the offset of its `}` when the braces hold one expression: no `;`
    /// directly inside, and no statement keyword or raw block opening them.
    fn unsafe_expr_close(&self) -> Option<usize> {
        let opens_stmt = match &self.peek_at(2).kind {
            // `panic!` / `assert!` open a statement; `panic` / `assert` alone are names.
            TokenKind::Ident(kw)
                if matches!(kw.as_str(), "panic" | "assert" | "assert_eq" | "assert_ne") =>
            {
                self.peek_at(3).kind == TokenKind::Bang
            }
            // The removed `defer { .. }` / `with lock(..) { .. }` statements reach their removal
            // errors as statements; `defer` / `with` alone are names.
            TokenKind::Ident(kw) if kw == "defer" => self.peek_at(3).kind == TokenKind::LBrace,
            TokenKind::Ident(kw) if kw == "with" => {
                matches!(&self.peek_at(3).kind, TokenKind::Ident(w) if w == "lock")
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
            return None;
        }
        let mut depth = 0usize;
        let mut k = 1;
        loop {
            match &self.peek_at(k).kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                TokenKind::Semicolon if depth == 1 => return None,
                TokenKind::Eof => return None,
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
                "with" if matches!(&self.peek_at(1).kind, TokenKind::Ident(w) if w == "lock") => {
                    return Err(Error::at(span, WITH_LOCK_REMOVED));
                }
                "unsafe"
                    if self.peek_at(1).kind == TokenKind::LBrace
                        && !self.at_unsafe_tail()
                        && !self.at_unsafe_try() =>
                {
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
                "defer" if self.peek_at(1).kind == TokenKind::LBrace => {
                    return Err(Error::at(span, DEFER_REMOVED));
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

    /// The binding inside `Some(..)`: `name [: T]`, `mut name [: T]`, or a tuple pattern.
    pub(super) fn parse_some_binding(&mut self) -> Result<SomeBinding> {
        if self.peek().kind == TokenKind::LParen {
            return Ok(SomeBinding {
                name: String::new(),
                tuple: Some(self.parse_tuple_binding()?),
                ty: None,
                is_mut: false,
            });
        }
        let mut_span = self.span();
        // `mut` is the modifier when a pattern follows it: `Some(mut)` and `Some(mut: T)` bind
        // a variable named `mut`, as they did before the modifier.
        let is_mut = self.is_ident("mut")
            && !matches!(self.peek_at(1).kind, TokenKind::RParen | TokenKind::Colon);
        if is_mut {
            self.bump();
        }
        if is_mut && self.peek().kind == TokenKind::LParen {
            return Err(Error::at(
                mut_span,
                "'mut' goes on a name ('Some(mut v)'), not on a tuple pattern",
            ));
        }
        let (name, name_span) = self.expect_binding_ident("binding name")?;
        if is_mut && name == "_" {
            return Err(Error::at(
                name_span,
                "'Some(mut _)' has nothing to mutate: '_' binds no variable",
            ));
        }
        let ty = if self.eat(&TokenKind::Colon) {
            let at = self.span();
            let ty = self.parse_type()?;
            if matches!(ty, V2Type::MutRef(_)) {
                return Err(Error::at(
                    at,
                    format!(
                        "a 'Some(..)' pattern binds a value or a cursor handle, not a reference: write 'Some(mut {name}: T)' to write the binding"
                    ),
                ));
            }
            Some(ty)
        } else {
            None
        };
        Ok(SomeBinding {
            name,
            tuple: None,
            ty,
            is_mut,
        })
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
            let binding = self.parse_some_binding()?;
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
            return let_some_stmt(span, binding, init, else_body);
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
                is_mut: false,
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
            if self.at_on_drop() {
                return Err(Error::at(wild, GUARD_UNDERSCORE));
            }
            let init = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            if is_try_lock(&init) {
                return Err(Error::at(wild, GUARD_UNDERSCORE));
            }
            return Ok(V2Stmt::Let {
                span,
                name: "_".to_owned(),
                tuple: None,
                ty: None,
                init,
                slot: None,
                temp: None,
                is_mut: false,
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
                is_mut,
            });
        }
        self.expect(&TokenKind::Assign, "'='")?;
        if self.at_on_drop() {
            return self.parse_on_drop_let(span, name, is_mut, ty);
        }
        let init = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        let_stmt(span, name, is_mut, ty, init)
    }

    /// The rest of `let g = on_drop(|| { .. });` once `=` is eaten. Out of line (with
    /// [`let_stmt`] and [`let_some_stmt`]) so the guard's temporaries do not grow
    /// [`Self::parse_let_stmt`]'s frame, which nested `let x = if .. { let y = .. }` recurse
    /// through.
    #[inline(never)]
    fn parse_on_drop_let(
        &mut self,
        span: Span,
        name: String,
        is_mut: bool,
        ty: Option<V2Type>,
    ) -> Result<V2Stmt> {
        let body = self.parse_on_drop()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        reject_guard_mut_or_type(span, is_mut, ty.as_ref())?;
        Ok(V2Stmt::Guard {
            span,
            name,
            init: GuardInit::OnDrop { body },
            body: Vec::new(),
        })
    }
}

/// The binding of a `Some(..)` pattern ([`Parser::parse_some_binding`]): one name (its type
/// and `mut` optional), or the names of a tuple pattern.
pub(super) struct SomeBinding {
    pub(super) name: String,
    pub(super) tuple: Option<Vec<String>>,
    pub(super) ty: Option<V2Type>,
    pub(super) is_mut: bool,
}

impl SomeBinding {
    /// The name, tuple and type a [`V2Stmt::LetSome`] / [`V2Stmt::IfLetSome`] records for this
    /// binding of `init`'s value. `Some(mut o)` binding a cursor handle (`Some(mut o: Object)`,
    /// or `Some(mut o)` of a `SetToNext::..first()`, `SetToNext::..find(..)` or
    /// `CreateObject::new(..)..spawn()`, whose `Some` is an `Object`) records the type `&mut Object`, which no pattern spells
    /// ([`Parser::parse_some_binding`]): the mutable handle `v2::cursor` binds, which may be
    /// assigned or stepped as a `let mut o: Object` may. A value binding is a local the body may write either way, so
    /// its `mut` changes nothing.
    pub(super) fn into_parts(self, init: &V2Expr) -> (String, Option<Vec<String>>, Option<V2Type>) {
        let handle = match &self.ty {
            Some(V2Type::Object) => true,
            None => {
                crate::v2::cursor::object_option(init)
                    || crate::v2::cursor::set_find(init).is_some()
            }
            Some(_) => false,
        };
        let ty = if self.is_mut && handle {
            Some(V2Type::MutRef(Box::new(V2Type::Object)))
        } else {
            self.ty
        };
        (self.name, self.tuple, ty)
    }
}

/// `let Some(name) = init else { else_body };`: a `try_lock` guard when `init` is
/// `place.try_lock(..)`, else a [`V2Stmt::LetSome`].
#[inline(never)]
pub(super) fn let_some_stmt(
    span: Span,
    binding: SomeBinding,
    init: V2Expr,
    else_body: Vec<V2Stmt>,
) -> Result<V2Stmt> {
    if let Some((place, holder)) = try_lock_call(&init)? {
        let name = guard_binding(span, &binding)?;
        return Ok(V2Stmt::Guard {
            span,
            name,
            init: GuardInit::TryLock {
                place,
                holder,
                on_locked: OnLocked::Else(else_body),
            },
            body: Vec::new(),
        });
    }
    let (name, tuple, ty) = binding.into_parts(&init);
    Ok(V2Stmt::LetSome {
        span,
        name,
        tuple,
        ty,
        init,
        else_body,
    })
}

/// `let [mut] name[: ty] = init;`: a `try_lock()?` guard, or a plain [`V2Stmt::Let`].
#[inline(never)]
fn let_stmt(
    span: Span,
    name: String,
    is_mut: bool,
    ty: Option<V2Type>,
    init: V2Expr,
) -> Result<V2Stmt> {
    if let V2Expr::Try {
        inner,
        assert: false,
        ..
    } = &init
        && let Some((place, holder)) = try_lock_call(inner)?
    {
        reject_guard_mut_or_type(span, is_mut, ty.as_ref())?;
        return Ok(V2Stmt::Guard {
            span,
            name,
            init: GuardInit::TryLock {
                place,
                holder,
                on_locked: OnLocked::Try,
            },
            body: Vec::new(),
        });
    }
    if is_try_lock(&init) {
        return Err(Error::at(
            init.span(),
            format!(
                "'try_lock()' returns 'Option<MutexGuard<T>>': bind the guard with 'let Some({name}) = ...try_lock() else {{ .. }};', 'let {name} = ...try_lock()?;' or 'if let Some({name}) = ...try_lock() {{ .. }}'"
            ),
        ));
    }
    Ok(V2Stmt::Let {
        span,
        name,
        tuple: None,
        ty,
        init,
        slot: None,
        temp: None,
        is_mut,
    })
}

/// Whether `body` binds a name for the rest of its list or runs a guard's glue at its end.
pub(super) fn declares(body: &[V2Stmt]) -> bool {
    body.iter().any(|s| {
        matches!(
            s,
            V2Stmt::Let { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::LetUninit { .. }
                | V2Stmt::Guard { .. }
        )
    })
}

/// `with lock(place) { .. }` is gone (v3.2 Wave 6D-2B): a `Mutex<()>` guard says the same.
const WITH_LOCK_REMOVED: &str = "'with lock(..) { .. }' was removed: make the field a 'Mutex<()>' and take it for the rest of the block ('let Some(_guard) = self.occupied.try_lock() else { return false; };')";

/// `defer { .. }` is gone (v3.2 Wave 6D-2B): an `on_drop` guard says the same.
const DEFER_REMOVED: &str = "'defer { .. }' was removed: bind an 'on_drop' guard for the rest of the block ('let _cleanup = on_drop(|| { .. });')";

/// `let _ = ...try_lock()..` / `let _ = on_drop(..)`: Rust drops a value bound to `_` at once.
const GUARD_UNDERSCORE: &str = "'_' binds no guard, so it would be dropped at once (the lock released, the closure run): name it ('_g') to keep it to the end of its block";

/// Whether `e` is a `....try_lock(..)` call (with or without `?`).
fn is_try_lock(e: &V2Expr) -> bool {
    match e {
        V2Expr::Try { inner, .. } => is_try_lock(inner),
        V2Expr::MethodCall {
            method, receiver, ..
        } => method == "try_lock" && is_field_place(receiver),
        _ => false,
    }
}

/// Whether `e` is a field (`self.occupied`, `o.occupied`), the only place a `Mutex<T>` lives,
/// or an indexed word (`o.attr[0]`), which lowering refuses as no mutex: `.try_lock(..)` on
/// anything else (`self.try_lock(sim)`) calls a method of that name.
fn is_field_place(e: &V2Expr) -> bool {
    matches!(e, V2Expr::Field { .. } | V2Expr::Index { .. })
}

/// A `try_lock` call's mutex place and holder, as [`GuardInit::TryLock`] holds them.
pub(super) type TryLockParts = (Box<V2Expr>, Option<Box<V2Expr>>);

/// `place.try_lock()` / `place.try_lock(holder)` on a field: the mutex place and the holder.
pub(super) fn try_lock_call(e: &V2Expr) -> Result<Option<TryLockParts>> {
    let V2Expr::MethodCall {
        span,
        receiver,
        method,
        type_args,
        args,
    } = e
    else {
        return Ok(None);
    };
    if method != "try_lock" || !is_field_place(receiver) {
        return Ok(None);
    }
    if !type_args.is_empty() || args.len() > 1 {
        return Err(Error::at(
            *span,
            "'try_lock' takes no argument on a 'Mutex<()>' and the holder's ID on a 'Mutex<ObjectId>' ('try_lock(sim.id)')",
        ));
    }
    Ok(Some((
        receiver.clone(),
        args.first().map(|a| Box::new(a.value.clone())),
    )))
}

/// The one name a `let Some(name) = ...try_lock() else { .. }` binds.
pub(super) fn guard_binding(span: Span, binding: &SomeBinding) -> Result<String> {
    let SomeBinding {
        name,
        tuple,
        ty,
        is_mut,
    } = binding;
    reject_guard_mut_or_type(span, *is_mut, None)?;
    if tuple.is_some() || ty.is_some() {
        return Err(Error::at(
            span,
            "a guard binds one name and takes no type ('let Some(_g) = self.occupied.try_lock() else { .. };')",
        ));
    }
    if name == "_" {
        return Err(Error::at(span, GUARD_UNDERSCORE));
    }
    Ok(name.to_owned())
}

/// A guard is never assigned and is typed by its init.
fn reject_guard_mut_or_type(span: Span, is_mut: bool, ty: Option<&V2Type>) -> Result<()> {
    if is_mut {
        return Err(Error::at(
            span,
            "a guard is never assigned, so it takes no 'mut' ('drop(g)' and 'g.defuse()' consume it)",
        ));
    }
    if ty.is_some() {
        return Err(Error::at(
            span,
            "a guard takes no type: its init gives it ('MutexGuard' from 'try_lock', 'ScopeGuard' from 'on_drop')",
        ));
    }
    Ok(())
}

/// Nests the statements after each `let` guard in `stmts` into that guard's scope
/// ([`V2Stmt::Guard::body`]), then marks each guard's `drop(g)` / `g.defuse()`
/// ([`V2Stmt::Release`]) and refuses any other use of its name.
fn nest_guards(stmts: Vec<V2Stmt>) -> Result<Vec<V2Stmt>> {
    if !stmts.iter().any(|s| matches!(s, V2Stmt::Guard { .. })) {
        return Ok(stmts);
    }
    let mut rest: Vec<V2Stmt> = Vec::new();
    for s in stmts.into_iter().rev() {
        match s {
            V2Stmt::Guard {
                span,
                name,
                init,
                body,
            } if scopes_rest(&init) => {
                debug_assert!(body.is_empty());
                rest.reverse();
                let mut body = rest;
                mark_guard_uses(&mut body, &name, is_mutex(&init), false)?;
                rest = vec![V2Stmt::Guard {
                    span,
                    name,
                    init,
                    body,
                }];
            }
            V2Stmt::Guard {
                span,
                name,
                init,
                mut body,
            } => {
                // `if let Some(g) = place.try_lock() { body }` scopes its own block.
                mark_guard_uses(&mut body, &name, true, false)?;
                rest.push(V2Stmt::Guard {
                    span,
                    name,
                    init,
                    body,
                });
            }
            other => rest.push(other),
        }
    }
    rest.reverse();
    Ok(rest)
}

/// Whether the guard `init` takes is a `MutexGuard`.
fn is_mutex(init: &GuardInit) -> bool {
    matches!(init, GuardInit::TryLock { .. })
}

/// Whether a guard's scope is the rest of its block (every `let` form), not a block of its own
/// (`if let`).
fn scopes_rest(init: &GuardInit) -> bool {
    !matches!(
        init,
        GuardInit::TryLock {
            on_locked: OnLocked::IfLet(_),
            ..
        }
    )
}

/// Turns the guard `name`'s `drop(name);` / `name.defuse();` statements in `body` into
/// [`V2Stmt::Release`] (`nested` below the top level of its scope), and refuses any other
/// mention of the name: a guard is no value, so it is never read, assigned, passed, returned or
/// bound again in its scope.
fn mark_guard_uses(body: &mut [V2Stmt], name: &str, mutex: bool, nested: bool) -> Result<()> {
    for s in body.iter_mut() {
        if let V2Stmt::Expr { span, expr } = s
            && let Some(defuse) = release_of(expr, name)?
        {
            *s = V2Stmt::Release {
                span: *span,
                name: name.to_owned(),
                defuse,
                nested,
                mutex,
            };
            continue;
        }
        let rebinds = match &*s {
            V2Stmt::Let { name: n, tuple, .. }
            | V2Stmt::LetSome { name: n, tuple, .. }
            | V2Stmt::IfLetSome { name: n, tuple, .. } => {
                n == name || tuple.as_ref().is_some_and(|t| t.iter().any(|x| x == name))
            }
            V2Stmt::LetUninit { name: n, .. } | V2Stmt::Guard { name: n, .. } => n == name,
            V2Stmt::ForEach { binding, .. } => binding == name,
            _ => false,
        };
        if rebinds {
            return Err(Error::at(
                specialize::stmt_span(s),
                format!(
                    "'{name}' names a guard for the rest of its block: bind another name (a guard's name is not reused in its scope)"
                ),
            ));
        }
        for e in specialize::stmt_exprs(s) {
            reject_guard_mention(e, name)?;
        }
        match s {
            // The statements after a `let` guard are still the top level of this scope.
            V2Stmt::Guard {
                init, body: inner, ..
            } => {
                match init {
                    GuardInit::TryLock {
                        on_locked: OnLocked::Else(b) | OnLocked::IfLet(b),
                        ..
                    } => mark_guard_uses(b, name, mutex, true)?,
                    GuardInit::TryLock { .. } => {}
                    // An `on_drop` body runs at its own guard's exits: no outer guard is
                    // released (or named) there.
                    GuardInit::OnDrop { body } => reject_in_stmts(body, name)?,
                }
                let inner_nested = nested || !scopes_rest(init);
                mark_guard_uses(inner, name, mutex, inner_nested)?;
            }
            other => {
                for b in other.bodies_mut() {
                    mark_guard_uses(b, name, mutex, true)?;
                }
            }
        }
    }
    Ok(())
}

/// An `on_drop` closure's body runs as its guard's scope ends, on whichever exit: nothing in
/// it may leave it (`return`, `?`, `assert!`, `panic!()`, a `break` / `continue` to a loop
/// or block outside it), jump by a raw edge, or open a scope with exits of its own (a
/// guard). Checked here so a glue no exit emits (one `defuse`d on every path) is checked
/// too. `loops`: the closure's loops around `list`; `labels`: its labels in scope.
fn check_on_drop_glue(list: &[V2Stmt], loops: usize, labels: &mut Vec<String>) -> Result<()> {
    const WHY: &str = "an 'on_drop' closure runs as its scope ends";
    for s in list {
        let refused = match s {
            V2Stmt::Return { .. } => Some("'return' cannot leave".to_owned()),
            V2Stmt::ReturnError { via, .. } => Some(format!("'{}' cannot leave", via.spelling())),
            V2Stmt::Break { label: None, .. } if loops == 0 => {
                Some("'break' cannot leave".to_owned())
            }
            V2Stmt::Continue { label: None, .. } if loops == 0 => {
                Some("'continue' cannot leave".to_owned())
            }
            V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. }
                if !labels.contains(l) =>
            {
                Some(format!("a jump to '{l} cannot leave"))
            }
            V2Stmt::RawAir { .. } => Some("'raw { .. }' is not allowed in".to_owned()),
            V2Stmt::Guard { .. } => Some("a guard cannot be taken in".to_owned()),
            _ => None,
        };
        if let Some(what) = refused {
            return Err(Error::at(
                specialize::stmt_span(s),
                format!("{what} an 'on_drop' closure: {WHY}"),
            ));
        }
        let mut err = None;
        for e in specialize::stmt_exprs(s) {
            crate::v2::analysis::walk_expr(e, &mut |x| match x {
                V2Expr::Try { span, assert, .. } if err.is_none() => {
                    let what = if *assert { "assert!" } else { "?" };
                    err = Some(Error::at(
                        *span,
                        format!("'{what}' cannot leave an 'on_drop' closure: {WHY}"),
                    ));
                }
                _ => {}
            });
        }
        if let Some(err) = err {
            return Err(err);
        }
        let (inner_loops, label) = match s {
            V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => {
                (loops + 1, label.clone())
            }
            V2Stmt::Block { label, .. } if !label.is_empty() => (loops, Some(label.clone())),
            _ => (loops, None),
        };
        labels.extend(label.iter().cloned());
        for b in crate::v2::analysis::flow::nested_lists(s) {
            // A `for` loop's `else` block runs after the loop, outside it.
            let is_for_else = matches!(s, V2Stmt::ForEach { else_body: Some(e), .. }
                if std::ptr::eq(e.as_slice(), b));
            let depth = if is_for_else { loops } else { inner_loops };
            check_on_drop_glue(b, depth, labels)?;
        }
        labels.truncate(labels.len() - usize::from(label.is_some()));
    }
    Ok(())
}

/// `drop(name)` (`Some(false)`) or `name.defuse()` (`Some(true)`).
fn release_of(expr: &V2Expr, name: &str) -> Result<Option<bool>> {
    let is_name = |e: &V2Expr| matches!(e, V2Expr::Ident(_, n) if n == name);
    match expr {
        V2Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), V2Expr::Ident(_, f) if f == "drop")
                && args.len() == 1
                && is_name(&args[0].value) =>
        {
            Ok(Some(false))
        }
        V2Expr::MethodCall {
            span,
            receiver,
            method,
            args,
            ..
        } if is_name(receiver) && method == "defuse" => {
            if !args.is_empty() {
                return Err(Error::at(*span, "'defuse()' takes no argument"));
            }
            Ok(Some(true))
        }
        _ => Ok(None),
    }
}

/// Refuses a mention of the guard `name` inside `e` (or a closure in it).
fn reject_guard_mention(e: &V2Expr, name: &str) -> Result<()> {
    let mut found: Option<Span> = None;
    specialize::visit_expr(e, &mut |x| {
        if let V2Expr::Ident(at, n) = x
            && n == name
        {
            found.get_or_insert(*at);
        }
    });
    if let Some(at) = found {
        return Err(Error::at(
            at,
            format!(
                "'{name}' is a guard, not a value: it stays in its block until the block ends, 'drop({name});' or '{name}.defuse();' (a guard cannot be read, assigned, passed or returned)"
            ),
        ));
    }
    for body in specialize::closure_bodies(e)
        .into_iter()
        .chain(specialize::init_blocks(e))
    {
        reject_in_stmts(body, name)?;
    }
    Ok(())
}

/// Refuses every mention of the guard `name` in `stmts`, at any depth (a closure's or a
/// diverging expression block's statements, where no release is taken).
fn reject_in_stmts(stmts: &[V2Stmt], name: &str) -> Result<()> {
    for s in stmts {
        if let V2Stmt::Release { span, name: n, .. } = s
            && n == name
        {
            return Err(Error::at(
                *span,
                format!("'{name}' cannot be released inside a closure or an expression block"),
            ));
        }
        for e in specialize::stmt_exprs(s) {
            reject_guard_mention(e, name)?;
        }
        for b in specialize::stmt_bodies(s) {
            reject_in_stmts(b, name)?;
        }
    }
    Ok(())
}
