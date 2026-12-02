//! Blocks and statements: `let`, raw ops, dead nodes, branches, targets, `if`, `while`, `return`, `idle` and calls.

use super::*;

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Vec<Stmt>> {
        let span = self.expect(&TokenKind::LBrace, "'{'")?;
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(Error::at(
                span,
                format!("block nesting exceeds maximum depth of {MAX_NESTING_DEPTH}"),
            ));
        }
        self.depth += 1;
        let mut stmts = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            if self.peek().kind == TokenKind::Eof {
                self.depth -= 1;
                return Err(Error::at(self.span(), "unexpected EOF inside block"));
            }
            if matches!(&self.peek().kind, TokenKind::Ident(kw) if kw == "const")
                && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
            {
                if let Err(err) = self.parse_const_decl() {
                    self.depth -= 1;
                    return Err(err);
                }
                continue;
            }
            match self.parse_stmt() {
                Ok(stmt) => stmts.push(stmt),
                Err(err) => {
                    self.depth -= 1;
                    return Err(err);
                }
            }
        }
        self.depth -= 1;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::LoopLabel(name) => {
                let label = name.clone();
                self.bump();
                self.expect(&TokenKind::Colon, "':' after a loop label")?;
                match &self.peek().kind {
                    TokenKind::Ident(kw) if kw == "while" => self.parse_while(Some(label)),
                    TokenKind::LBrace => {
                        let body = self.parse_block()?;
                        Ok(Stmt::Block {
                            span: tok.span,
                            label,
                            body,
                        })
                    }
                    _ => Err(Error::at(
                        self.span(),
                        format!(
                            "a label '{label}: goes only on a 'while' loop or a '{{ .. }}' block"
                        ),
                    )),
                }
            }
            TokenKind::Label(name) => {
                let name = name.clone();
                let span = tok.span;
                self.bump();
                self.expect(&TokenKind::Colon, "':' after label")?;
                Ok(Stmt::Label { span, name })
            }
            TokenKind::Ident(ident) => {
                // Support bare label syntax `name:` as well as `@name:`.
                if self.peek_at(1).kind == TokenKind::Colon {
                    let name = ident.clone();
                    let span = tok.span;
                    self.bump();
                    self.bump();
                    return Ok(Stmt::Label { span, name });
                }
                match ident.as_str() {
                    "op" => self.parse_raw_op(),
                    "let" => self.parse_let_stmt(),
                    "local" if self.peek_at(1).kind != TokenKind::LBracket => self.parse_let_stmt(),
                    "if" => self.parse_if(),
                    "while" => self.parse_while(None),
                    "break" => {
                        self.bump();
                        let label = self.parse_jump_label();
                        self.expect(&TokenKind::Semicolon, "';'")?;
                        Ok(Stmt::Break {
                            span: tok.span,
                            label,
                        })
                    }
                    "continue" => {
                        self.bump();
                        let label = self.parse_jump_label();
                        self.expect(&TokenKind::Semicolon, "';'")?;
                        Ok(Stmt::Continue {
                            span: tok.span,
                            label,
                        })
                    }
                    "return" => self.parse_return(),
                    "idle" => self.parse_idle(),
                    "call" | "subroutine" => self.parse_call_stmt(),
                    "sleep"
                    | "generic_call"
                    | "expr"
                    | "find_best_interaction"
                    | "grab"
                    | "drop"
                    | "change_suit"
                    | "refresh"
                    | "random"
                    | "burn"
                    | "tutorial"
                    | "get_distance_to"
                    | "get_direction_to"
                    | "push_interaction"
                    | "find_best_object"
                    | "breakpoint"
                    | "find_location"
                    | "idle_for_input"
                    | "remove_object"
                    | "make_new_character"
                    | "run_functional_tree"
                    | "show_string"
                    | "look_towards"
                    | "play_sound"
                    | "old_relationship"
                    | "alter_budget"
                    | "relationship"
                    | "go_to_relative"
                    | "run_tree_by_name"
                    | "stop_all_sounds"
                    | "set_motive_change"
                    | "clear_motive_changes"
                    | "gosub_found_action"
                    | "set_to_next"
                    | "test_object_type"
                    | "find_worst_motives"
                    | "ui_effect"
                    | "special_effect"
                    | "dialog"
                    | "test_sim_interacting_with"
                    | "set_headline"
                    | "create_object"
                    | "drop_onto"
                    | "animate"
                    | "route"
                    | "route_to"
                    | "snap"
                    | "reach"
                    | "notify_idle"
                    | "action_string"
                    | "manage_inventory"
                        if self.peek_at(1).kind == TokenKind::LParen =>
                    {
                        self.parse_primitive_stmt()
                    }
                    _ => self.parse_assign_stmt(),
                }
            }
            other => Err(Error::at(
                tok.span,
                format!("unexpected token {other:?} at start of statement"),
            )),
        }
    }

    fn parse_let_stmt(&mut self) -> Result<Stmt> {
        let (_, span) = self.expect_ident("'let' or 'local'")?;
        let (name, nspan) = self.expect_ident("local variable name")?;
        if is_reserved_ident(&name) {
            return Err(Error::at(
                nspan,
                format!("cannot use reserved keyword '{name}' as a local variable name"),
            ));
        }
        let init = if self.eat(&TokenKind::Assign) {
            Some(self.parse_operand()?)
        } else {
            None
        };
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Let { span, name, init })
    }

    /// `[n, n, ..]`, a trailing comma allowed.
    pub(super) fn parse_u16_list(&mut self, what: &str) -> Result<Vec<u16>> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let mut list = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            list.push(self.expect_u16(what)?);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        Ok(list)
    }

    pub(super) fn parse_raw_op_head(&mut self) -> Result<(Span, u16, [u8; 8])> {
        let (_, span) = self.expect_ident("'op'")?;
        let opcode = self.expect_u16("opcode")?;
        self.expect(&TokenKind::LParen, "'('")?;
        let mut operands = [0u8; 8];
        for (i, slot) in operands.iter_mut().enumerate() {
            *slot = self.expect_u8("operand byte")?;
            if i < 7 {
                // Accept both comma-separated `(0x01, 0x02, ...)` and space-separated `(0x01 0x02 ...)`.
                self.eat(&TokenKind::Comma);
            }
        }
        self.eat(&TokenKind::Comma);
        self.expect(&TokenKind::RParen, "')'")?;
        Ok((span, opcode, operands))
    }

    /// One `dead_nodes` entry, without its `;`: `N: op 0xXXXX(8 bytes) -> true: T, false: F`.
    /// A branch is `true`, `false`, `error` or any byte: nothing runs the node, so its bytes are
    /// kept as they are ([`crate::node_order::DeadNode`]).
    pub(super) fn parse_dead_node(&mut self) -> Result<crate::node_order::DeadNode> {
        let at = self.expect_u8("dead node number")?;
        self.expect(&TokenKind::Colon, "':'")?;
        let (_, opcode, operands) = self.parse_raw_op_head()?;
        self.expect(&TokenKind::Arrow, "'->'")?;
        let branch = |parser: &mut Self, word: &str| -> Result<u8> {
            let (kw, span) = parser.expect_ident(&format!("'{word}'"))?;
            if kw != word {
                return Err(Error::at(span, format!("expected '{word}:' branch")));
            }
            parser.expect(&TokenKind::Colon, "':'")?;
            let tok = parser.bump();
            match tok.kind {
                TokenKind::Ident(s) if s == "error" => Ok(crate::lower::TARGET_ERROR),
                TokenKind::Ident(s) if s == "true" => Ok(crate::lower::TARGET_TRUE),
                TokenKind::Ident(s) if s == "false" => Ok(crate::lower::TARGET_FALSE),
                TokenKind::Int(v) => u8::try_from(v).map_err(|_| {
                    Error::at(
                        tok.span,
                        format!("dead node branch {v} is not a byte (0..=255)"),
                    )
                }),
                other => Err(Error::at(
                    tok.span,
                    format!(
                        "expected a dead node branch (a byte, 'true', 'false' or 'error'), found \
                         {other:?}"
                    ),
                )),
            }
        };
        let on_true = branch(self, "true")?;
        self.expect(&TokenKind::Comma, "','")?;
        let on_false = branch(self, "false")?;
        Ok(crate::node_order::DeadNode {
            at,
            opcode,
            operands,
            on_true,
            on_false,
        })
    }

    fn parse_raw_op(&mut self) -> Result<Stmt> {
        let (span, opcode, operands) = self.parse_raw_op_head()?;
        let branches = self.parse_optional_branches()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        match branches {
            Some(branches) => Ok(Stmt::RawOp {
                span,
                opcode,
                operands,
                branches,
            }),
            None => Ok(Stmt::InlineRawOp {
                span,
                opcode,
                operands,
            }),
        }
    }

    fn parse_branches(&mut self) -> Result<Branches> {
        self.expect(&TokenKind::Arrow, "'->'")?;
        let (first_kw, fspan) = self.expect_ident("'true'")?;
        if first_kw != "true" {
            return Err(Error::at(fspan, "expected 'true:' branch after '->'"));
        }
        self.expect(&TokenKind::Colon, "':'")?;
        let on_true = self.parse_target()?;
        self.expect(&TokenKind::Comma, "','")?;
        let (second_kw, sspan) = self.expect_ident("'false'")?;
        if second_kw != "false" {
            return Err(Error::at(sspan, "expected 'false:' branch"));
        }
        self.expect(&TokenKind::Colon, "':'")?;
        let on_false = self.parse_target()?;
        Ok(Branches { on_true, on_false })
    }

    fn parse_optional_branches(&mut self) -> Result<Option<Branches>> {
        if self.peek().kind == TokenKind::Arrow {
            Ok(Some(self.parse_branches()?))
        } else {
            Ok(None)
        }
    }

    fn parse_target(&mut self) -> Result<Target> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Label(name) => Ok(Target::Label(name)),
            TokenKind::Ident(s) => match s.as_str() {
                "true" => Ok(Target::ReturnTrue),
                "false" => Ok(Target::ReturnFalse),
                "error" => Ok(Target::Error),
                "raw" if self.eat(&TokenKind::LParen) => {
                    let b = self.expect_u8("raw branch target")?;
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(Target::Raw(b))
                }
                _ => Ok(Target::Label(s)),
            },
            TokenKind::Int(v) => match v {
                253 => Ok(Target::Error),
                254 => Ok(Target::ReturnTrue),
                255 => Ok(Target::ReturnFalse),
                0..=250 => Ok(Target::Node(v as u8)),
                _ => Err(Error::at(
                    tok.span,
                    format!(
                        "invalid branch target {v} (valid: 0..=250, 253=error, 254=true, 255=false)"
                    ),
                )),
            },
            other => Err(Error::at(
                tok.span,
                format!("expected branch target, found {other:?}"),
            )),
        }
    }

    /// An `if`: its blocks count one nesting level each (as every `{ .. }` does), and so does
    /// each `else if`, which nests the parser one level deeper without a block of its own.
    fn parse_if(&mut self) -> Result<Stmt> {
        let (_, span) = self.expect_ident("'if'")?;
        let cond = self.parse_condition()?;
        let then_body = self.parse_block()?;
        let else_body = if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "else") {
            self.bump();
            if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "if") {
                if self.depth >= MAX_NESTING_DEPTH {
                    return Err(Error::at(
                        self.span(),
                        format!("conditional nesting exceeds maximum depth of {MAX_NESTING_DEPTH}"),
                    ));
                }
                self.depth += 1;
                let chained = self.parse_if();
                self.depth -= 1;
                vec![chained?]
            } else {
                self.parse_block()?
            }
        } else {
            Vec::new()
        };
        Ok(Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        })
    }

    /// The optional `'label` of a `break` / `continue`.
    fn parse_jump_label(&mut self) -> Option<String> {
        if let TokenKind::LoopLabel(name) = &self.peek().kind {
            let name = name.clone();
            self.bump();
            Some(name)
        } else {
            None
        }
    }

    /// A `while`: its body block counts the nesting level.
    fn parse_while(&mut self, label: Option<String>) -> Result<Stmt> {
        let (_, span) = self.expect_ident("'while'")?;
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "true")
            && self.peek_at(1).kind == TokenKind::LBrace
        {
            self.bump();
            let body = self.parse_block()?;
            return Ok(Stmt::Loop { span, body, label });
        }
        let cond = self.parse_condition()?;
        let body = self.parse_block()?;
        Ok(Stmt::While {
            span,
            cond,
            body,
            label,
        })
    }

    fn parse_return(&mut self) -> Result<Stmt> {
        let (_, span) = self.expect_ident("'return'")?;
        let target = match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Target::ReturnTrue
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Target::ReturnFalse
            }
            TokenKind::Ident(s) if s == "error" => {
                self.bump();
                Target::Error
            }
            other => {
                return Err(Error::at(
                    self.span(),
                    format!("expected 'true', 'false', or 'error' after 'return', found {other:?}"),
                ));
            }
        };
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Return { span, target })
    }

    fn parse_idle(&mut self) -> Result<Stmt> {
        let (_, span) = self.expect_ident("'idle'")?;
        self.expect(&TokenKind::LParen, "'('")?;
        let ticks = self.parse_operand()?;
        self.expect(&TokenKind::RParen, "')'")?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Idle { span, ticks })
    }

    pub(super) fn parse_call_args_and_target(&mut self) -> Result<(CallTarget, Vec<i16>, bool)> {
        let target = match &self.peek().kind {
            TokenKind::Int(_) => CallTarget::Id(self.expect_u16("tree id")?),
            TokenKind::Str(s) => {
                let name = s.clone();
                self.bump();
                CallTarget::Name(name)
            }
            TokenKind::Ident(s) => {
                let name = s.clone();
                self.bump();
                CallTarget::Name(name)
            }
            other => {
                return Err(Error::at(
                    self.span(),
                    format!("expected tree id or name in call, found {other:?}"),
                ));
            }
        };
        let mut args = Vec::new();
        let mut pass_temps = false;
        if self.eat(&TokenKind::LParen) {
            while !self.eat(&TokenKind::RParen) {
                if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "temps") {
                    let tspan = self.span();
                    if !args.is_empty() {
                        return Err(Error::at(
                            tspan,
                            "'temps' cannot be mixed with literal call arguments",
                        ));
                    }
                    self.bump();
                    pass_temps = true;
                    self.expect(&TokenKind::RParen, "')' after 'temps'")?;
                    break;
                }
                args.push(self.expect_i16("call argument")?);
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
        }
        Ok((target, args, pass_temps))
    }

    fn parse_call_stmt(&mut self) -> Result<Stmt> {
        let (kw, span) = self.expect_ident("'call' or 'subroutine'")?;
        let (target, args, pass_temps) = if kw == "subroutine" && self.eat(&TokenKind::LParen) {
            let t = match &self.peek().kind {
                TokenKind::Int(_) => CallTarget::Id(self.expect_u16("subroutine id")?),
                TokenKind::Str(s) => {
                    let s = s.clone();
                    self.bump();
                    CallTarget::Name(s)
                }
                TokenKind::Ident(s) => {
                    let s = s.clone();
                    self.bump();
                    CallTarget::Name(s)
                }
                other => {
                    return Err(Error::at(
                        self.span(),
                        format!("expected subroutine id or name, found {other:?}"),
                    ));
                }
            };
            let mut args = Vec::new();
            let mut pass_temps = false;
            while self.eat(&TokenKind::Comma) {
                if pass_temps {
                    return Err(Error::at(
                        self.span(),
                        "'temps' cannot be followed by additional subroutine arguments",
                    ));
                }
                if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "temps") {
                    let tspan = self.span();
                    if !args.is_empty() {
                        return Err(Error::at(
                            tspan,
                            "'temps' cannot be mixed with literal subroutine arguments",
                        ));
                    }
                    self.bump();
                    pass_temps = true;
                    continue;
                }
                args.push(self.expect_i16("subroutine argument")?);
            }
            self.expect(&TokenKind::RParen, "')'")?;
            (t, args, pass_temps)
        } else {
            self.parse_call_args_and_target()?
        };
        let branches = self.parse_optional_branches()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Call {
            span,
            target,
            args,
            pass_temps,
            branches,
        })
    }

    fn parse_primitive_stmt(&mut self) -> Result<Stmt> {
        let span = self.span();
        let prim = self.parse_primitive_call()?;
        let branches = self.parse_optional_branches()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Primitive {
            span,
            prim,
            branches,
        })
    }
}
