//! Attribute statements, param `let`, `loop`, labels, `while` and `for` ranges.

use super::*;

/// `cancel_on_abort` on a `while let` ([`Parser::parse_while_let`]).
const WHILE_LET_CANCEL: &str = "'cancel_on_abort' is not supported on a 'while let': write 'loop { let Some(v) = f() else { break; }; .. }' with the attribute on the 'loop'";

impl Parser {
    /// `#[slot(N)] let x ..;`: a `let` whose variable lives in frame word `local[N]`;
    /// `#[temp(N)] for i in a..b { .. }`: a range loop counting in `temp[N]`;
    /// `#[pad4(0xNN)] a = b;`: an assignment whose Expression node keeps operand byte 4.
    pub(super) fn parse_attr_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        let mut attrs = self.parse_item_attrs()?;
        attrs.only(
            &[
                "slot",
                "param",
                "temp",
                "pad4",
                "stack_obj",
                "cancel_on_abort",
            ],
            "a statement",
        )?;
        if let Some(attr_span) = attrs.cancel_on_abort.take() {
            if attrs.slot.is_some()
                || attrs.param.is_some()
                || attrs.pad4.is_some()
                || attrs.stack_obj.is_some()
            {
                return Err(Error::at(attr_span, CANCEL_ON_ABORT_TARGET));
            }
            let mut stmt = if attrs.temp.is_some() {
                self.parse_attr_stmt_with(span, attrs)?
            } else {
                self.parse_cancel_on_abort_loop()?
            };
            match &mut stmt {
                V2Stmt::While {
                    cancel_on_abort, ..
                }
                | V2Stmt::ForEach {
                    iter: ForEachIter::Range { .. },
                    cancel_on_abort,
                    ..
                } => {
                    if *cancel_on_abort {
                        return Err(Error::at(
                            attr_span,
                            "the loop is already 'cancel_on_abort': write '#[cancel_on_abort]' once",
                        ));
                    }
                    *cancel_on_abort = true;
                }
                _ => return Err(Error::at(attr_span, CANCEL_ON_ABORT_TARGET)),
            }
            return Ok(stmt);
        }
        self.parse_attr_stmt_with(span, attrs)
    }

    /// The loop after `#[cancel_on_abort]` (without `#[temp(N)]`): `while`, `loop`, a range
    /// `for`, or one of them labelled.
    fn parse_cancel_on_abort_loop(&mut self) -> Result<V2Stmt> {
        let at = self.span();
        if self.at_while_let() {
            return Err(Error::at(at, WHILE_LET_CANCEL));
        }
        match &self.peek().kind {
            TokenKind::Label(_) => self.parse_labelled_stmt(at),
            TokenKind::Ident(k) if k == "while" => self.parse_while_stmt(at),
            TokenKind::Ident(k) if k == "loop" && self.peek_at(1).kind == TokenKind::LBrace => {
                self.parse_loop_stmt(at)
            }
            TokenKind::Ident(k) if k == "for" => self.parse_for_stmt(at),
            _ => Err(Error::at(at, CANCEL_ON_ABORT_TARGET)),
        }
    }

    /// [`Self::parse_attr_stmt`] after its attributes, with `#[cancel_on_abort]` taken out.
    fn parse_attr_stmt_with(&mut self, span: Span, attrs: ItemAttrs) -> Result<V2Stmt> {
        if let Some(attr_span) = attrs.stack_obj {
            if attrs.slot.is_some()
                || attrs.param.is_some()
                || attrs.temp.is_some()
                || attrs.pad4.is_some()
            {
                return Err(Error::at(
                    attr_span,
                    "'#[stack_obj]' goes alone on a 'SetToNext' walk ('#[stack_obj] for o in SetToNext::..')",
                ));
            }
            return self.parse_stack_obj_walk(span, attr_span);
        }
        if let Some((param_span, n)) = attrs.param {
            if attrs.slot.is_some() || attrs.temp.is_some() || attrs.pad4.is_some() {
                return Err(Error::at(
                    param_span,
                    "'#[param(N)]' goes alone on a 'let': it cannot be combined with '#[slot]', '#[temp]' or '#[pad4]'",
                ));
            }
            if !crate::v2::lift_syntax_allowed() {
                return Err(Error::at(
                    param_span,
                    "v3.0 retired '#[param(N)] let': name the tree's argument words as its positional parameters ('fn f(&mut self, x: i16, mut y: i16)', '_: i16' for a word it skips), or read one in 'unsafe { param[N] }'",
                ));
            }
            return self.parse_param_let(span, param_span, n);
        }
        if let Some((pad_span, byte)) = attrs.pad4 {
            if attrs.slot.is_some() || attrs.temp.is_some() {
                return Err(Error::at(
                    pad_span,
                    "'#[pad4]' goes alone on an assignment: it cannot be combined with '#[slot]' or '#[temp]'",
                ));
            }
            let stmt_span = self.span();
            return match self.parse_stmt()? {
                V2Stmt::Assign {
                    span: _,
                    target,
                    op,
                    value,
                    pad4: None,
                } => Ok(V2Stmt::Assign {
                    span,
                    target,
                    op,
                    value,
                    pad4: Some(byte),
                }),
                _ => Err(Error::at(
                    stmt_span,
                    "'#[pad4(0xNN)]' must be followed by an assignment ('a = b;', 'a += b;', ..)",
                )),
            };
        }
        if let Some((temp_span, t)) = attrs.temp {
            if attrs.slot.is_some() {
                return Err(Error::at(
                    span,
                    "'#[slot]' and '#[temp]' cannot be combined",
                ));
            }
            if self.is_ident("let") {
                return self.parse_temp_let(span, temp_span, t);
            }
            // `#[temp(N)] 'label: for ..` names the loop too.
            let labelled = matches!(self.peek().kind, TokenKind::Label(_));
            let for_at = if labelled { 2 } else { 0 };
            if !matches!(&self.peek_at(for_at).kind, TokenKind::Ident(kw) if kw == "for") {
                return Err(Error::at(
                    self.span(),
                    "'#[temp(N)]' must be followed by a 'let' ('let x = ..;', 'let x: i16;') or a range loop ('for i in a..b { .. }')",
                ));
            }
            let for_span = self.span();
            let mut stmt = if labelled {
                self.parse_labelled_stmt(for_span)?
            } else {
                self.parse_for_stmt(for_span)?
            };
            let V2Stmt::ForEach {
                iter: ForEachIter::Range { temp, .. },
                ..
            } = &mut stmt
            else {
                return Err(Error::at(
                    temp_span,
                    "'#[temp(N)]' applies to range loops ('for i in a..b'), not object iterators",
                ));
            };
            *temp = Some(t);
            return Ok(stmt);
        }
        let Some((slot_span, n)) = attrs.slot else {
            return Err(Error::at(span, "expected '#[slot(N)] let ..'"));
        };
        let n = u8::try_from(n)
            .map_err(|_| Error::at(slot_span, format!("local slot {n} is out of range 0..=255")))?;
        if !matches!(&self.peek().kind, TokenKind::Ident(kw) if kw == "let") {
            return Err(Error::at(
                self.span(),
                "'#[slot(N)]' must be followed by a 'let' statement",
            ));
        }
        let let_span = self.span();
        match self.parse_let_stmt(let_span)? {
            V2Stmt::Let { name, .. } if name == "_" => Err(Error::at(
                slot_span,
                "'let _' binds no variable, so it has no slot to place",
            )),
            V2Stmt::Let {
                span: _,
                name,
                ty,
                init,
                slot: _,
                tuple: None,
                temp: _,
                is_mut,
            } => Ok(V2Stmt::Let {
                span,
                tuple: None,
                name,
                ty,
                init,
                slot: Some(n),
                temp: None,
                is_mut,
            }),
            V2Stmt::LetUninit {
                span: _,
                name,
                ty,
                is_mut,
                ..
            } => Ok(V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot: Some(n),
                param: None,
                temp: None,
                is_mut,
            }),
            _ => Err(Error::at(
                let_span,
                "'#[slot(N)]' applies to 'let x = ..;' and 'let x: T;', not 'let Some(..)'",
            )),
        }
    }

    /// `#[temp(N)] let [mut] name [: i16] = init;` or `#[temp(N)] let [mut] name: i16;`: the name
    /// is `temp[N]` itself for the rest of its block (`temp_bindings`).
    fn parse_temp_let(&mut self, span: Span, temp_span: Span, t: u8) -> Result<V2Stmt> {
        let let_span = self.span();
        match self.parse_let_stmt(let_span)? {
            V2Stmt::Let { name, .. } if name == "_" => Err(Error::at(
                temp_span,
                "'let _' binds no variable, so '#[temp(N)]' has nothing to name",
            )),
            V2Stmt::Let {
                name,
                ty,
                init,
                tuple: None,
                is_mut,
                ..
            } => Ok(V2Stmt::Let {
                span,
                tuple: None,
                name,
                ty,
                init,
                slot: None,
                temp: Some(t),
                is_mut,
            }),
            V2Stmt::LetUninit {
                name, ty, is_mut, ..
            } => Ok(V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot: None,
                param: None,
                temp: Some(t),
                is_mut,
            }),
            _ => Err(Error::at(
                let_span,
                "'#[temp(N)]' applies to 'let x = ..;' and 'let x: i16;', not 'let Some(..)' or a tuple",
            )),
        }
    }

    /// `#[stack_obj] ['label:] for o in SetToNext::..(..) { .. }`: a `SetToNext` walk whose
    /// step names its destination (`.step(&mut stack_obj)`). On another statement, the
    /// `SetToNext::..first()`s of the statement's own expressions step so
    /// ([`Self::parse_stack_obj_first`]).
    fn parse_stack_obj_walk(&mut self, span: Span, attr_span: Span) -> Result<V2Stmt> {
        let labelled = matches!(self.peek().kind, TokenKind::Label(_));
        let for_at = if labelled { 2 } else { 0 };
        if !matches!(&self.peek_at(for_at).kind, TokenKind::Ident(kw) if kw == "for") {
            if labelled {
                return Err(Error::at(
                    self.span(),
                    "'#[stack_obj]' on a labelled statement must be followed by a 'SetToNext' walk ('for o in SetToNext::..(..) { .. }')",
                ));
            }
            return self.parse_stack_obj_first(attr_span);
        }
        let for_span = self.span();
        let mut stmt = if labelled {
            self.parse_labelled_stmt(for_span)?
        } else {
            self.parse_for_stmt(for_span)?
        };
        let V2Stmt::ForEach {
            span: stmt_span,
            iter: ForEachIter::SetToNext { dest, .. },
            ..
        } = &mut stmt
        else {
            return Err(Error::at(
                attr_span,
                "'#[stack_obj]' applies to 'SetToNext' walks ('for o in SetToNext::..(..)'), whose step it names the destination of",
            ));
        };
        *dest = true;
        *stmt_span = span;
        Ok(stmt)
    }

    /// `#[stack_obj] S`, `S` a statement other than a walk: each `SetToNext::..first()` of `S`'s
    /// own expressions (its condition, value or initializer; not those of its blocks or of an
    /// `else if`) steps with `.step(&mut stack_obj)`, as `#[stack_obj] for` steps. `S` takes at
    /// least one.
    fn parse_stack_obj_first(&mut self, attr_span: Span) -> Result<V2Stmt> {
        let outer = self.stack_obj_first.replace(0);
        let stmt = self.parse_stmt();
        let pinned = std::mem::replace(&mut self.stack_obj_first, outer);
        let stmt = stmt?;
        if pinned == Some(0) {
            return Err(Error::at(
                attr_span,
                "'#[stack_obj]' names the destination of a 'SetToNext' step: it goes on a walk ('#[stack_obj] for o in SetToNext::..(..) { .. }') or on a statement taking 'SetToNext::..(..).first()'",
            ));
        }
        Ok(stmt)
    }

    /// Runs `parse` with no `#[stack_obj]` pin: the attribute names the destination of the
    /// `first()`s its statement evaluates first, not of a block's, a match arm's, an
    /// `else if`'s or a closure's ([`Self::parse_stack_obj_first`]).
    pub(super) fn unpinned<T>(&mut self, parse: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let pinned = self.stack_obj_first.take();
        let out = parse(self);
        self.stack_obj_first = pinned;
        out
    }

    /// Under `#[stack_obj]` ([`Self::parse_stack_obj_first`]), spells `expr`, a method call
    /// just read, [`crate::v2::cursor::FIRST_STACK_OBJ`] when it is `SetToNext::..first()`, and
    /// [`crate::v2::cursor::FIND_STACK_OBJ`] when it is `SetToNext::..find(..)`.
    pub(super) fn pin_first_destination(&mut self, expr: &mut V2Expr) {
        let Some(count) = self.stack_obj_first.as_mut() else {
            return;
        };
        if crate::v2::cursor::first_find(expr).is_some_and(|(_, dest)| !dest)
            && let V2Expr::MethodCall { method, .. } = expr
        {
            crate::v2::cursor::FIRST_STACK_OBJ.clone_into(method);
            *count += 1;
        } else if crate::v2::cursor::set_find(expr).is_some_and(|(_, dest, _)| !dest)
            && let V2Expr::MethodCall { method, .. } = expr
        {
            crate::v2::cursor::FIND_STACK_OBJ.clone_into(method);
            *count += 1;
        }
    }

    /// `#[param(N)] let [mut] name: T;`: names the frame's argument word `param[N]`. It takes
    /// no value: the word holds what the caller passed (or whatever the body last wrote).
    fn parse_param_let(&mut self, span: Span, param_span: Span, n: i64) -> Result<V2Stmt> {
        let n = u8::try_from(n).map_err(|_| {
            Error::at(
                param_span,
                format!("parameter word {n} is out of range 0..=255"),
            )
        })?;
        if !self.is_ident("let") {
            return Err(Error::at(
                self.span(),
                "'#[param(N)]' must be followed by 'let [mut] name: T;'",
            ));
        }
        self.bump(); // 'let'
        let is_mut = self.eat_ident("mut");
        let (name, name_span) = self.expect_binding_ident("parameter binding name")?;
        if name == "_" {
            return Err(Error::at(
                name_span,
                "'let _' binds no variable, so '#[param(N)]' has nothing to name",
            ));
        }
        if !self.eat(&TokenKind::Colon) {
            return Err(Error::at(
                self.span(),
                format!("'#[param({n})] let {name}' needs a type ('let {name}: i16;')"),
            ));
        }
        let ty = self.parse_type()?;
        if self.peek().kind == TokenKind::Assign {
            return Err(Error::at(
                self.span(),
                format!(
                    "'#[param({n})] let {name}' names the caller's argument, so it takes no value: assign it in a statement of its own ('{name} = ..;')"
                ),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(V2Stmt::LetUninit {
            span,
            name,
            ty,
            slot: None,
            param: Some(n),
            temp: None,
            is_mut,
        })
    }

    /// `loop { .. }`: `while true` without a condition node.
    pub(super) fn parse_loop_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'loop'
        let body = self.parse_block()?;
        Ok(V2Stmt::While {
            span,
            cond: V2Expr::Bool(span, true),
            cancel_on_abort: false,
            body,
            label: None,
        })
    }

    /// The optional `'label` after `break` / `continue`.
    pub(super) fn parse_jump_label(&mut self) -> Option<String> {
        let TokenKind::Label(name) = &self.peek().kind else {
            return None;
        };
        let name = name.clone();
        self.bump();
        Some(name)
    }

    /// `'label: loop / while / for ..` (the loop keeps its keyword's span) or
    /// `'label: { .. }` (a block `break 'label;` leaves).
    pub(super) fn parse_labelled_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        let TokenKind::Label(name) = self.peek().kind.clone() else {
            return Err(Error::at(span, "expected a label ('name:')"));
        };
        self.bump();
        self.expect(&TokenKind::Colon, "':' after the label")?;
        if self.peek().kind == TokenKind::LBrace {
            let body = self.parse_block()?;
            return Ok(V2Stmt::Block {
                span,
                label: name,
                body,
                is_unsafe: false,
            });
        }
        let kw_span = self.span();
        let mut stmt = match &self.peek().kind {
            TokenKind::Ident(k) if k == "loop" && self.peek_at(1).kind == TokenKind::LBrace => {
                self.parse_loop_stmt(kw_span)?
            }
            TokenKind::Ident(k) if k == "while" => self.parse_while_stmt(kw_span)?,
            TokenKind::Ident(k) if k == "for" => self.parse_for_stmt(kw_span)?,
            _ => {
                return Err(Error::at(
                    kw_span,
                    format!(
                        "the label '{name} goes on a loop ('loop', 'while', 'for') or a \
                         block ('{{ .. }}')"
                    ),
                ));
            }
        };
        match &mut stmt {
            V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => *label = Some(name),
            _ => return Err(Error::at(kw_span, "expected a loop after the label")),
        }
        Ok(stmt)
    }

    pub(super) fn parse_while_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'while'
        if self.at_while_let_pattern_from(0) {
            return self.parse_while_let(span);
        }
        let cond = self.parse_expr_before_block()?;
        let cancel_on_abort = self.eat_ident("cancel_on_abort");
        let body = self.parse_block()?;
        Ok(V2Stmt::While {
            span,
            cond,
            cancel_on_abort,
            body,
            label: None,
        })
    }

    /// `while let Some(p) = init { body }` (v3.3 Wave 9B-1), after `while`: what Rust defines it
    /// as, `loop { let Some(p) = init else { break; }; body }`, spelled with the statements it
    /// means (as a `let` chain is, `branches.rs`), so every analysis and the lowering read it
    /// as they read that loop. `init` runs at the top of each pass, and `p` is bound for the
    /// pass's body only: `Some(o: Object)` of `find_best_object(..)` names the object each pass
    /// finds, under [`crate::v2::cursor`]'s rules for `let Some(o: Object) = .. else { .. };`.
    /// One `let` link only, no `try_lock` guard and no `cancel_on_abort`. The loop's span is
    /// the `let`'s, not `span` (the `while`'s), so a rule reading the source at a loop's span
    /// takes it for neither `while true` nor a `while` with a test (the lint's `while_true`).
    fn parse_while_let(&mut self, _span: Span) -> Result<V2Stmt> {
        let let_span = self.span();
        self.bump(); // 'let'
        if !self.eat_ident("Some") {
            return Err(Error::at(
                self.span(),
                "'while let' takes only the pattern 'Some(name)' ('while let Some(o: Object) = find_best_object(f) { .. }')",
            ));
        }
        // `p` is bound for the loop's passes only: the names in scope after the loop are
        // those before it, as after the `loop` it means.
        let vars_in_scope = self.bound_vars.clone();
        let parsed = self.parse_while_let_rest(let_span);
        self.bound_vars = vars_in_scope;
        parsed
    }

    /// [`Self::parse_while_let`] after `let Some`.
    fn parse_while_let_rest(&mut self, let_span: Span) -> Result<V2Stmt> {
        self.expect(&TokenKind::LParen, "'('")?;
        let binding = self.parse_some_binding()?;
        self.expect(&TokenKind::RParen, "')'")?;
        self.expect(&TokenKind::Assign, "'='")?;
        // As an `if let` link's, the scrutinee ends before `&&` / `||`, an `unsafe { .. }`
        // one's too, so a second link is named below.
        let outer = self.let_chain_depth.replace(self.depth);
        let init = self.parse_expr_before_block_from(3);
        self.let_chain_depth = outer;
        let init = init?;
        if matches!(self.peek().kind, TokenKind::AndAnd | TokenKind::OrOr) {
            return Err(Error::at(
                self.span(),
                "a 'while let' takes one 'let Some(..)' link: test the rest in its body ('while let Some(v) = f() { if !c { break; } .. }')",
            ));
        }
        if self.is_ident("cancel_on_abort") {
            return Err(Error::at(self.span(), WHILE_LET_CANCEL));
        }
        if stmts::try_lock_call(init.without_unsafe())?.is_some() {
            return Err(Error::at(
                let_span,
                "a 'try_lock' guard cannot be a 'while let' pattern: take it in 'if let Some(g) = place.try_lock() { .. }' inside the loop",
            ));
        }
        let body = self.parse_block()?;
        let head = stmts::let_some_stmt(
            let_span,
            binding,
            init,
            vec![V2Stmt::Break {
                span: let_span,
                label: None,
            }],
        )?;
        Ok(V2Stmt::While {
            span: let_span,
            cond: V2Expr::Bool(let_span, true),
            cancel_on_abort: false,
            body: std::iter::once(head).chain(body).collect(),
            label: None,
        })
    }

    /// Whether the statement ahead is a `while let` loop, labelled or not
    /// ([`Self::parse_while_let`]).
    fn at_while_let(&self) -> bool {
        let at = if matches!(self.peek().kind, TokenKind::Label(_)) {
            2
        } else {
            0
        };
        matches!(&self.peek_at(at).kind, TokenKind::Ident(k) if k == "while")
            && self.at_while_let_pattern_from(at + 1)
    }

    /// Whether the tokens from `offset` on are `let`, a pattern and `=`: a name or path
    /// (`Some`, `None`, `x`, `a::B`) with an optional `( .. )`, or a `( .. )`, then `=`. Only
    /// that opens a `while let`, so a condition reading a variable or helper named `let`
    /// (`while let() { .. }`, `while let as i16 > 0 { .. }`) is still a condition, and a
    /// pattern other than `Some(..)` is still named by [`Self::parse_while_let`]'s error.
    fn at_while_let_pattern_from(&self, offset: usize) -> bool {
        if !matches!(&self.peek_at(offset).kind, TokenKind::Ident(k) if k == "let") {
            return false;
        }
        let mut at = offset + 1;
        if matches!(self.peek_at(at).kind, TokenKind::Ident(_)) {
            at += 1;
            while self.peek_at(at).kind == TokenKind::ColonColon
                && matches!(self.peek_at(at + 1).kind, TokenKind::Ident(_))
            {
                at += 2;
            }
        } else if self.peek_at(at).kind != TokenKind::LParen {
            return false;
        }
        if self.peek_at(at).kind == TokenKind::LParen {
            let mut depth = 0usize;
            loop {
                match self.peek_at(at).kind {
                    TokenKind::LParen => depth += 1,
                    TokenKind::RParen => {
                        depth -= 1;
                        if depth == 0 {
                            at += 1;
                            break;
                        }
                    }
                    TokenKind::Eof
                    | TokenKind::LBrace
                    | TokenKind::RBrace
                    | TokenKind::Semicolon => {
                        return false;
                    }
                    _ => {}
                }
                at += 1;
            }
        }
        self.peek_at(at).kind == TokenKind::Assign
    }

    pub(super) fn parse_for_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'for'
        if self.peek().kind == TokenKind::LParen {
            return Err(Error::at(
                self.span(),
                "destructuring patterns like 'for (i, x) in ...' are not supported in .antics: bind a single identifier ('for i in a..b { ... }')",
            ));
        }
        let mut_at = self.span();
        let is_mut = self.eat_ident("mut");
        let (binding, _) = self.expect_binding_ident("loop variable name")?;
        if !self.eat_ident("in") {
            return Err(Error::at(self.span(), "expected 'in' in 'for' loop"));
        }
        let ispan = self.span();
        let anim_at = self.pos;
        let anim = if self.is_ident("Anim") && self.peek_at(1).kind == TokenKind::ColonColon {
            let chain = self.parse_expr()?;
            // `Anim::X as i16..10` is a range over a user `Anim` enum's value.
            if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
                self.pos = anim_at;
                None
            } else {
                Some(chain)
            }
        } else {
            None
        };
        if is_mut && !(self.is_ident("SetToNext") && self.peek_at(1).kind == TokenKind::ColonColon)
        {
            return Err(Error::at(
                mut_at,
                "'for mut' binds a mutable cursor handle, so it walks 'SetToNext::X(..)' only: bind a 'let mut' copy in the body to change another loop's value",
            ));
        }
        if is_mut && binding == "_" {
            return Err(Error::at(
                mut_at,
                "'for mut _' binds nothing to reassign: write 'for _ in ..'",
            ));
        }
        if let Some(chain) = anim {
            if self.is_ident("cancel_on_abort") {
                return Err(Error::at(
                    self.span(),
                    "'cancel_on_abort' is only supported on 'while' and range 'for' loops, not an animation's events",
                ));
            }
            let body = self.parse_block()?;
            if self.is_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "'for ... else' requires an object iterator",
                ));
            }
            return Ok(V2Stmt::ForEach {
                span,
                binding,
                iter: ForEachIter::Anim(chain),
                cancel_on_abort: false,
                body,
                else_body: None,
                label: None,
            });
        }
        if self.is_ident("SetToNext") && self.peek_at(1).kind == TokenKind::ColonColon {
            let chain = self.parse_expr()?;
            check_set_to_next_walk(&chain)?;
            if self.is_ident("cancel_on_abort") {
                return Err(Error::at(
                    self.span(),
                    "'cancel_on_abort' is only supported on 'while' and range 'for' loops, not a 'SetToNext' walk",
                ));
            }
            let body = self.parse_block()?;
            if self.is_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "'for ... else' does not take a 'SetToNext' walk: write the code after the loop, and leave it with 'return' (or a 'break' to an enclosing labelled block) to skip that code",
                ));
            }
            return Ok(V2Stmt::ForEach {
                span,
                binding,
                iter: ForEachIter::SetToNext {
                    chain,
                    dest: false,
                    is_mut,
                },
                cancel_on_abort: false,
                body,
                else_body: None,
                label: None,
            });
        }
        if let Some(iter) = self.try_parse_range_iter()? {
            let cancel_on_abort = self.eat_ident("cancel_on_abort");
            let body = self.parse_block()?;
            if self.eat_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "'for ... else' requires an object iterator",
                ));
            }
            return Ok(V2Stmt::ForEach {
                span,
                binding,
                iter,
                cancel_on_abort,
                body,
                else_body: None,
                label: None,
            });
        }
        let (src, _) = self
            .expect_ident("iterator ('a..b', 'objects_by_guid', 'objects_of', 'lot', or 'self')")?;
        let iter = match src.as_str() {
            "objects_by_guid" => {
                self.expect(&TokenKind::LParen, "'('")?;
                let guid = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::ObjectsByGuid(guid)
            }
            "lot" => {
                self.expect(&TokenKind::Dot, "'.'")?;
                let (m, mspan) = self.expect_ident("'sims' or 'objects'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                match m.as_str() {
                    "sims" => ForEachIter::LotSims,
                    "objects" => ForEachIter::LotObjects,
                    other => {
                        return Err(Error::at(
                            mspan,
                            format!(
                                "unknown lot iterator 'lot.{other}()' (expected 'lot.sims()' or 'lot.objects()')"
                            ),
                        ));
                    }
                }
            }
            "objects_of" => {
                self.expect(&TokenKind::ColonColon, "'::'")?;
                self.expect(&TokenKind::Lt, "'<'")?;
                let (object_type, ospan) = self.expect_ident("object type name")?;
                self.expect(&TokenKind::Gt, "'>'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::ObjectsOf {
                    span: ospan,
                    object_type,
                }
            }
            "self" => {
                self.expect(&TokenKind::Dot, "'.'")?;
                let (m, mspan) = self.expect_ident("'parts'")?;
                if m != "parts" {
                    return Err(Error::at(
                        mspan,
                        format!("unknown self iterator 'self.{m}()' (expected 'self.parts()')"),
                    ));
                }
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::SelfParts
            }
            other => {
                return Err(Error::at(
                    ispan,
                    format!(
                        "unsupported 'for' iterator '{other}' (expected 'a..b', 'objects_of::<Type>()', 'objects_by_guid(0x...)', 'lot.sims()', 'lot.objects()', 'self.parts()', or a 'SetToNext::..' walk)"
                    ),
                ));
            }
        };
        // `.take(n)`: at most `n` of the iterator's objects.
        let iter = if self.peek().kind == TokenKind::Dot
            && matches!(&self.peek_at(1).kind, TokenKind::Ident(m) if m == "take")
        {
            self.bump();
            self.bump();
            self.expect(&TokenKind::LParen, "'(' after 'take'")?;
            let count = self.parse_expr()?;
            self.expect(&TokenKind::RParen, "')'")?;
            ForEachIter::Take {
                inner: Box::new(iter),
                count,
            }
        } else {
            iter
        };
        if self.peek().kind == TokenKind::Dot {
            let dspan = self.span();
            self.bump();
            if let TokenKind::Ident(m) = &self.peek().kind {
                return Err(Error::at(
                    self.span(),
                    format!(
                        "iterator adapter '.{m}(...)' is not supported on object iterators in .antics"
                    ),
                ));
            }
            return Err(Error::at(
                dspan,
                "iterator adapters are not supported on object iterators in .antics",
            ));
        }
        if self.is_ident("cancel_on_abort") {
            return Err(Error::at(
                self.span(),
                "'cancel_on_abort' is only supported on 'while' and range 'for' loops, not object iterators",
            ));
        }
        let body = self.parse_block()?;
        let else_body = if self.eat_ident("else") {
            if matches!(iter, ForEachIter::Take { .. }) {
                return Err(Error::at(
                    self.span(),
                    "'for ... else' does not take '.take(n)': the loop may stop before the iterator ends",
                ));
            }
            Some(self.parse_block()?)
        } else {
            None
        };
        Ok(V2Stmt::ForEach {
            span,
            binding,
            iter,
            cancel_on_abort: false,
            body,
            else_body,
            label: None,
        })
    }

    /// Formats a clear diagnostic for an unsupported range iterator adapter.
    fn unsupported_range_adapter_error(m: &str, mspan: Span) -> Error {
        match m {
            "step_by" => Error::at(
                mspan,
                "range adapter '.step_by(...)' is not supported in .antics: only '.rev()' is supported on ranges; use a 'while' loop with an explicit step instead",
            ),
            "enumerate" => Error::at(
                mspan,
                "iterator adapter '.enumerate()' is not supported in .antics: only '.rev()' is supported on ranges; track an explicit counter with 'let i = 0;' instead",
            ),
            _ => Error::at(
                mspan,
                format!(
                    "iterator adapter '.{m}(...)' is not supported in .antics: only '.rev()' is supported on ranges ('for i in (a..b).rev() {{ ... }}')"
                ),
            ),
        }
    }

    /// Parses `a..b`, `a..=b`, or `(a..b).rev()` when the iterator is a range (anything other
    /// than the built-in object iterators).
    fn try_parse_range_iter(&mut self) -> Result<Option<ForEachIter>> {
        if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
            return Err(Error::at(
                self.span(),
                "open-start ranges ('..n' / '..=n') are not supported in 'for' loops: specify an explicit start bound ('for i in 0..n { ... }')",
            ));
        }
        if self.peek().kind == TokenKind::LBracket
            || (self.peek().kind == TokenKind::Amp && self.peek_at(1).kind == TokenKind::LBracket)
        {
            return Err(Error::at(
                self.span(),
                "iterating over array/slice literals ('[...]' / '&[...]') is not supported in .antics: use an integer range ('for i in 0..n { ... }') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
            ));
        }
        if self.peek().kind == TokenKind::Amp {
            return Err(Error::at(
                self.span(),
                "iterating over references ('&...') is not supported in .antics: use an integer range ('for i in 0..n { ... }') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
            ));
        }
        if self.peek().kind == TokenKind::LParen {
            // `(a..b).rev()`, or a range whose start is parenthesized (`(n + 1)..m`).
            // Once the start is followed by `..`/`..=` inside the parentheses, this is the
            // reversed form and its errors are reported as such.
            let (saved_pos, saved_depth) = (self.pos, self.depth);
            self.bump();
            if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
                return Err(Error::at(
                    self.span(),
                    "open-start ranges ('..n' / '..=n') are not supported in 'for' loops: specify an explicit start bound ('for i in (0..n).rev() { ... }')",
                ));
            }
            let rev = match self.parse_expr() {
                Ok(start)
                    if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) =>
                {
                    let dot_span = self.span();
                    let inclusive = self.eat(&TokenKind::DotDotEq);
                    if !inclusive {
                        self.bump();
                    }
                    if self.peek().kind == TokenKind::RParen {
                        return Err(Error::at(
                            dot_span,
                            "open-ended range 'a..' is not supported in 'for' loops: specify an explicit end bound ('for i in (a..b).rev() { ... }')",
                        ));
                    }
                    let end = self.parse_expr()?;
                    Some((start, end, inclusive))
                }
                _ => None,
            };
            if let Some((start, end, inclusive)) = rev {
                self.expect(&TokenKind::RParen, "')'")?;
                if !self.eat(&TokenKind::Dot) {
                    return Err(Error::at(
                        self.span(),
                        "parenthesized range '(a..b)' is only used with '.rev()': write 'for i in a..b { ... }' or 'for i in (a..b).rev() { ... }'",
                    ));
                }
                let (m, mspan) = self.expect_ident("'rev'")?;
                if m != "rev" {
                    return Err(Self::unsupported_range_adapter_error(&m, mspan));
                }
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                if self.peek().kind == TokenKind::Dot {
                    let dspan = self.span();
                    self.bump();
                    if let TokenKind::Ident(chain) = &self.peek().kind {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "chained range adapter '.{chain}(...)' after '.rev()' is not supported in .antics: only '(a..b).rev()' and '(a..=b).rev()' are supported"
                            ),
                        ));
                    }
                    return Err(Error::at(
                        dspan,
                        "chained range adapters after '.rev()' are not supported in .antics",
                    ));
                }
                return Ok(Some(ForEachIter::Range {
                    start,
                    end,
                    inclusive,
                    rev: true,
                    temp: None,
                }));
            }
            self.pos = saved_pos;
            self.depth = saved_depth;
        }
        // The builtin iterators, by their call syntax: `objects_by_guid(...)`, `objects_of::<T>()`,
        // and the method forms `lot.sims()`, `lot.objects()`, `self.parts()` (another `lot.x()`
        // or `self.x()` gets the iterator diagnostic). Anything else, such as `self.count..3` or
        // a local named `objects_by_guid`, is a range start.
        let is_method_call = |p: &Self| {
            p.peek_at(1).kind == TokenKind::Dot
                && matches!(p.peek_at(2).kind, TokenKind::Ident(_))
                && p.peek_at(3).kind == TokenKind::LParen
        };
        let builtin = match &self.peek().kind {
            TokenKind::Ident(s) => match s.as_str() {
                "objects_by_guid" => self.peek_at(1).kind == TokenKind::LParen,
                "objects_of" => self.peek_at(1).kind == TokenKind::ColonColon,
                "lot" | "self" => is_method_call(self),
                _ => false,
            },
            _ => false,
        };
        if builtin {
            return Ok(None);
        }
        let (start, end, inclusive) = self.parse_range_bounds()?;
        Ok(Some(ForEachIter::Range {
            start,
            end,
            inclusive,
            rev: false,
            temp: None,
        }))
    }

    fn is_unsupported_for_iter_method(name: &str) -> bool {
        matches!(
            name,
            "iter"
                | "into_iter"
                | "iter_mut"
                | "enumerate"
                | "step_by"
                | "take"
                | "skip"
                | "filter"
                | "map"
                | "flat_map"
                | "filter_map"
                | "rev"
                | "zip"
                | "chain"
                | "fold"
                | "cloned"
                | "copied"
                | "cycle"
                | "peekable"
        )
    }

    /// Scans tokens starting at `from` up to the next `{`, `;`, or `Eof` for an unsupported Rust
    /// iterator method/adapter call `.method(`. Used when `parse_expr()` fails on closure syntax
    /// such as `values.iter().map(|x| x)` or `values.filter(|x| x > 0)`.
    fn find_unsupported_iter_method_ahead(&self, from: usize) -> Option<(String, Span)> {
        let mut i = from;
        while i < self.tokens.len() {
            match &self.tokens[i].kind {
                TokenKind::LBrace | TokenKind::Semicolon | TokenKind::Eof => break,
                TokenKind::Dot => {
                    if let (Some(mid), Some(lp)) = (self.tokens.get(i + 1), self.tokens.get(i + 2))
                        && let TokenKind::Ident(m) = &mid.kind
                        && lp.kind == TokenKind::LParen
                        && Self::is_unsupported_for_iter_method(m)
                    {
                        return Some((m.clone(), mid.span));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// The first unsupported Rust iterator method of the chain `e` (`values.iter().map(..)`
    /// names `.iter`), if any.
    fn first_unsupported_iter_method(e: &V2Expr) -> Option<&V2Expr> {
        let mut found = None;
        let mut at = e;
        while let V2Expr::MethodCall {
            receiver, method, ..
        } = at
        {
            if Self::is_unsupported_for_iter_method(method) {
                found = Some(at);
            }
            at = receiver;
        }
        found
    }

    fn parse_range_bounds(&mut self) -> Result<(V2Expr, V2Expr, bool)> {
        let start_pos = self.pos;
        let start = match self.parse_expr() {
            Ok(e) => e,
            Err(e) => {
                if let Some((method, span)) = self.find_unsupported_iter_method_ahead(start_pos) {
                    return Err(Error::at(
                        span,
                        format!(
                            "iterator method '.{method}(...)' is not supported in 'for' loops: use an integer range ('a..b', 'a..=b', '(a..b).rev()') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                        ),
                    ));
                }
                return Err(e);
            }
        };
        let inclusive = if self.eat(&TokenKind::DotDotEq) {
            true
        } else if self.eat(&TokenKind::DotDot) {
            false
        } else {
            return Err(
                match (Self::first_unsupported_iter_method(&start), &start) {
                    (Some(V2Expr::MethodCall { span, method, .. }), _) => Error::at(
                        *span,
                        format!(
                            "iterator method '.{method}(...)' is not supported in 'for' loops: use an integer range ('a..b', 'a..=b', '(a..b).rev()') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                        ),
                    ),
                    (_, V2Expr::Ident(id_span, name)) => Error::at(
                        *id_span,
                        format!(
                            "unsupported 'for' iterator '{name}': .antics 'for' loops only iterate integer ranges ('a..b', 'a..=b', '(a..b).rev()') or built-in object iterators ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                        ),
                    ),
                    _ => Error::at(
                        self.span(),
                        "expected '..' or '..=' in 'for' range loop (supported iterators: 'a..b', 'a..=b', '(a..b).rev()', 'objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
                    ),
                },
            );
        };
        if self.peek().kind == TokenKind::LBrace {
            return Err(Error::at(
                self.span(),
                "open-ended range 'a..' is not supported in 'for' loops: specify an explicit end bound ('for i in a..b { ... }') or use 'loop { ... }' / 'while ... { ... }'",
            ));
        }
        let end_pos = self.pos;
        let end = match self.parse_expr_before_block() {
            Ok(e) => e,
            Err(e) => {
                if let Some((method, span)) = self.find_unsupported_iter_method_ahead(end_pos) {
                    return Err(Self::unsupported_range_adapter_error(&method, span));
                }
                return Err(e);
            }
        };
        if let V2Expr::MethodCall { span, method, .. } = &end {
            if method == "rev" {
                return Err(Error::at(
                    *span,
                    "range adapter '.rev()' requires parentheses around the range: write 'for i in (a..b).rev() { ... }'",
                ));
            }
            if Self::is_unsupported_for_iter_method(method) {
                return Err(Self::unsupported_range_adapter_error(method, *span));
            }
        }
        Ok((start, end, inclusive))
    }
}

/// Checks a `for` loop's `SetToNext::X(..)[.modifier(..)]` chain: the loop writes the step
/// itself, and walks every object the step finds.
fn check_set_to_next_walk(chain: &V2Expr) -> Result<()> {
    let mut cur = chain;
    loop {
        match cur {
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                ..
            } => {
                match method.as_str() {
                    "step" => {
                        return Err(Error::at(
                            *span,
                            "a 'SetToNext' walk steps by itself: write 'for o in SetToNext::..(..)' without '.step()'",
                        ));
                    }
                    "take" => {
                        return Err(Error::at(
                            *span,
                            "'.take(n)' is not supported on a 'SetToNext' walk: count in the body and 'break'",
                        ));
                    }
                    _ => {}
                }
                cur = receiver;
            }
            V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "SetToNext") =>
            {
                return Ok(());
            }
            other => {
                return Err(Error::at(
                    other.span(),
                    "expected a 'SetToNext::mode(..)' walk ('SetToNext::person()', 'SetToNext::guid(G)', ..)",
                ));
            }
        }
    }
}
