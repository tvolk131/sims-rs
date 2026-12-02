//! Primitive arguments (string and local references, function indices, modes, operand pads, temp slots and other parameters), and assignment statements.

use super::*;

impl Parser {
    pub(super) fn parse_string_ref(&mut self, description: &str) -> Result<StringRef> {
        match &self.peek().kind {
            TokenKind::Int(_) => Ok(StringRef::Index(self.expect_u8(description)?)),
            TokenKind::Ident(s) if s == "str" => {
                self.bump();
                self.expect(&TokenKind::Dot, "'.'")?;
                let (name, _) = self.expect_ident("string entry name")?;
                Ok(StringRef::Named(name))
            }
            // A named integer constant (`K`, `Table.entry`) is the index; a tree local is none.
            TokenKind::Ident(_) if self.peek_const_name().is_some() => {
                let name = self.peek_const_name().expect("checked");
                let span = self.span();
                for _ in 0..if name.contains('.') { 3 } else { 1 } {
                    self.bump();
                }
                match self.consts.get(&name) {
                    Some(&ConstValue::Int(v)) => u8::try_from(v)
                        .map(StringRef::Index)
                        .map_err(|_| Error::at(span, format!("{description} {v} out of u8 range"))),
                    _ => Err(Error::at(
                        span,
                        format!("expected {description}: constant '{name}' is not an integer"),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected {description} (u8 or str.<name>), found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_local_ref(&mut self, description: &str) -> Result<LocalRef> {
        match &self.peek().kind {
            TokenKind::Int(_) => Ok(LocalRef::Index(self.expect_u8(description)?)),
            TokenKind::Ident(s) if s == "local" && self.peek_at(1).kind == TokenKind::LBracket => {
                self.bump();
                self.expect(&TokenKind::LBracket, "'['")?;
                let idx = self.expect_u8(description)?;
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok(LocalRef::Index(idx))
            }
            TokenKind::Ident(_) => {
                let (name, span) = self.expect_ident(description)?;
                // A named integer constant is the local's index; a tree local wins.
                if !self.tree_locals.contains(&name)
                    && let Some(&ConstValue::Int(v)) = self.consts.get(&name)
                {
                    return u8::try_from(v).map(LocalRef::Index).map_err(|_| {
                        Error::at(span, format!("{description} {v} out of 0..=255 range"))
                    });
                }
                Ok(LocalRef::Named(name))
            }
            other => Err(Error::at(
                self.span(),
                format!("expected {description}, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_function_index(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u16("function index"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                if name == "category4" {
                    return Ok(CATEGORY_FUNCTION);
                }
                if let Some(kind) = function_kind(&name) {
                    return Ok(kind.function);
                }
                Err(Error::at(span, unknown_function_kind(&name)))
            }
            other => Err(Error::at(
                self.span(),
                format!("expected function index or name, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_set_to_next_mode(&mut self) -> Result<u8> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u8("set_to_next mode"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "all" => Ok(0),
                    "person" => Ok(1),
                    "non_person" => Ok(2),
                    "part" | "tile" => Ok(3),
                    "guid" => Ok(4),
                    "neighbor" => Ok(5),
                    "category" => Ok(6),
                    "neighbor_guid" => Ok(7),
                    "on_tile" => Ok(8),
                    "beside" => Ok(9),
                    "career" => Ok(10),
                    "family" => Ok(12),
                    other => Err(Error::at(
                        span,
                        format!("unknown set_to_next mode '{other}'"),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected set_to_next mode, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_create_mode(&mut self) -> Result<u8> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u8("create_object mode"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "ahead" => Ok(0),
                    "my_slot" => Ok(1),
                    "stack_ahead" => Ok(3),
                    "stack_slot" => Ok(4),
                    "here" => Ok(5),
                    "off_lot" => Ok(6),
                    "param_pos" => Ok(7),
                    "local_pos" => Ok(8),
                    "turned" => Ok(9),
                    // Container slots 2 and 3 of the running object, and 2, 3 and 4 of the
                    // stack object (`sims-vm` `primitives/create.rs`, modes 10 to 14). Mode 2
                    // is `my_slot`'s place too (slot 0) and keeps its number.
                    "my_slot_2" => Ok(10),
                    "my_slot_3" => Ok(11),
                    "stack_slot_2" => Ok(12),
                    "stack_slot_3" => Ok(13),
                    "stack_slot_4" => Ok(14),
                    other => Err(Error::at(
                        span,
                        format!("unknown create_object mode '{other}'"),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected create_object mode, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_dialog_kind(&mut self) -> Result<u8> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u8("dialog kind"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "ok" | "message" => Ok(0),
                    "yes_no" => Ok(1),
                    "yes_no_cancel" | "three_choice" => Ok(2),
                    "text_entry" => Ok(3),
                    other => Err(Error::at(span, format!("unknown dialog kind '{other}'"))),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected dialog kind, found {other:?}"),
            )),
        }
    }

    /// Parses the arguments of `prim(...)` up to (not including) `)`: positional values
    /// first, bound in order to the keys in `positional`, then `key: value` pairs.
    /// `arg` parses the value for one key and returns `false` if it does not know the key.
    pub(super) fn parse_args(
        &mut self,
        prim: &str,
        positional: &[&str],
        mut arg: impl FnMut(&mut Self, &str) -> Result<bool>,
    ) -> Result<()> {
        let mut next_positional = 0;
        let mut saw_named = false;
        while self.peek().kind != TokenKind::RParen {
            let (key, key_span) = if matches!(&self.peek().kind, TokenKind::Ident(_))
                && self.peek_at(1).kind == TokenKind::Colon
            {
                saw_named = true;
                let named = self.expect_ident(&format!("{prim} option"))?;
                self.expect(&TokenKind::Colon, "':'")?;
                named
            } else {
                if saw_named {
                    return Err(Error::at(
                        self.span(),
                        format!("positional argument cannot follow named arguments in {prim}()"),
                    ));
                }
                let Some(&key) = positional.get(next_positional) else {
                    return Err(Error::at(
                        self.span(),
                        format!("too many positional arguments to {prim}()"),
                    ));
                };
                next_positional += 1;
                (key.to_owned(), self.span())
            };
            if !arg(self, &key)? {
                return Err(Error::at(
                    key_span,
                    format!("unknown {prim} parameter '{key}'"),
                ));
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(())
    }
}

impl Parser {
    /// `pad 0xNN` or `pad(i: 0xNN, ...)` after a primitive call (the `pad` is eaten).
    pub(super) fn parse_operand_pad(&mut self) -> Result<OperandPad> {
        if !self.eat(&TokenKind::LParen) {
            return Ok(OperandPad::Fill(self.expect_u8("pad byte value")?));
        }
        let mut bytes = Vec::new();
        loop {
            let index = self.expect_u8("pad byte index")?;
            self.expect(&TokenKind::Colon, "':'")?;
            bytes.push((index, self.expect_u8("pad byte value")?));
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(OperandPad::Bytes(bytes))
    }

    pub(super) fn parse_temp_slot(&mut self, span: Span) -> Result<u8> {
        let op = self.parse_operand()?;
        let OperandRef::Direct(direct) = op else {
            return Err(Error::at(
                span,
                "expected temp slot (temp[0..=7] or integer 0..=7)",
            ));
        };
        if !matches!(direct.scope, 7 | 8) || !(0..=7).contains(&direct.index) {
            return Err(Error::at(
                span,
                format!(
                    "temp slot {} out of valid 0..=7 range (expected temp[0..=7] or 0..=7)",
                    direct.index
                ),
            ));
        }
        Ok(direct.index as u8)
    }

    pub(super) fn parse_i8_param(&mut self, description: &str) -> Result<i8> {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "param")
            && self.peek_at(1).kind == TokenKind::LBracket
        {
            self.bump();
            let idx = self.parse_bracket_index()?;
            i8::try_from(idx).map_err(|_| {
                Error::at(
                    self.span(),
                    format!("{description} index {idx} out of i8 range"),
                )
            })
        } else {
            self.expect_i8(description)
        }
    }

    pub(super) fn parse_i16_param(&mut self, description: &str) -> Result<i16> {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "param")
            && self.peek_at(1).kind == TokenKind::LBracket
        {
            self.bump();
            self.parse_bracket_index()
        } else {
            self.expect_i16(description)
        }
    }

    pub(super) fn parse_refresh_target(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u16("refresh target"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "me" | "self" => Ok(0),
                    "stack_obj" => Ok(1),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown refresh target '{other}' (expected me, stack_obj, 0, or 1)"
                        ),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected refresh target, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_slot_spec(&mut self) -> Result<SlotSpec> {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "param")
            && self.peek_at(1).kind == TokenKind::LBracket
        {
            self.bump();
            let idx = self.parse_bracket_index()?;
            Ok(SlotSpec::Param(idx))
        } else {
            Ok(SlotSpec::Literal(self.expect_i16("slot index")?))
        }
    }

    pub(super) fn parse_route_source(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u16("route source"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "param" => Ok(0),
                    "object" | "slot" => Ok(1),
                    "global" => Ok(2),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown route source '{other}' (expected param, object, global, or 0..=2)"
                        ),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected route source, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_snap_mode(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u16("snap mode"),
            TokenKind::Ident(s) => {
                let name = s.clone();
                let span = self.span();
                self.bump();
                match name.as_str() {
                    "param" => Ok(0),
                    "object" | "container" => Ok(1),
                    "front" => Ok(2),
                    "slot" => Ok(3),
                    "global" => Ok(4),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown snap mode '{other}' (expected param, object, front, slot, global, or 0..=4)"
                        ),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected snap mode, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_bool(&mut self) -> Result<bool> {
        let (ident, span) = self.expect_ident("boolean ('true' or 'false')")?;
        match ident.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            other => Err(Error::at(
                span,
                format!("expected boolean, found '{other}'"),
            )),
        }
    }

    pub(super) fn parse_motive_id(&mut self) -> Result<u8> {
        match &self.peek().kind {
            TokenKind::Int(_) => self.expect_u8("motive id"),
            TokenKind::Ident(name) => {
                let span = self.span();
                let name = name.clone();
                self.bump();
                motive_by_name(&name)
                    .ok_or_else(|| Error::at(span, format!("unknown motive '{name}'")))
            }
            other => Err(Error::at(
                self.span(),
                format!("expected motive name or id, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_any_expr_op(&mut self) -> Result<u8> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Gt => Ok(0),
            TokenKind::Lt => Ok(1),
            TokenKind::EqEq => Ok(2),
            TokenKind::PlusEq => Ok(3),
            TokenKind::MinusEq => Ok(4),
            TokenKind::Assign => Ok(5),
            TokenKind::StarEq => Ok(6),
            TokenKind::SlashEq => Ok(7),
            TokenKind::PercentEq => Ok(12),
            TokenKind::AmpEq => Ok(13),
            TokenKind::GtEq => Ok(14),
            TokenKind::LtEq => Ok(15),
            TokenKind::BangEq => Ok(16),
            TokenKind::PipeEq => Ok(18),
            TokenKind::CaretEq => Ok(19),
            TokenKind::Ident(s) => match s.as_str() {
                "flag_test" => Ok(8),
                "flag_set" => Ok(9),
                "flag_clear" => Ok(10),
                "inc_lt" => Ok(11),
                "dec_gt" => Ok(17),
                "sqrt" => Ok(20),
                other => Err(Error::at(
                    tok.span,
                    format!("unknown expression operator '{other}'"),
                )),
            },
            other => Err(Error::at(
                tok.span,
                format!("expected expression operator, found {other:?}"),
            )),
        }
    }

    /// The named constant (`NAME` or `Table.entry`) the next operand spells, if any.
    pub(super) fn peek_const_name(&self) -> Option<String> {
        let TokenKind::Ident(name) = &self.peek().kind else {
            return None;
        };
        if self.tree_locals.contains(name) {
            return None;
        }
        if self.peek_at(1).kind == TokenKind::Dot
            && let TokenKind::Ident(entry) = &self.peek_at(2).kind
            && self.consts.contains_key(&format!("{name}.{entry}"))
        {
            return Some(format!("{name}.{entry}"));
        }
        self.consts.contains_key(name).then(|| name.clone())
    }

    fn const_target_error(&self, name: &str) -> Error {
        Error::at(
            self.span(),
            format!("'{name}' is a constant, so it cannot be assigned"),
        )
    }

    /// An operand the primitive writes (an assignment's or `expr`'s left side, a destination):
    /// a named constant there is an error, since constants are read-only.
    pub(super) fn parse_target_operand(&mut self) -> Result<OperandRef> {
        if let Some(name) = self.peek_const_name() {
            return Err(self.const_target_error(&name));
        }
        self.parse_operand()
    }

    pub(super) fn parse_assign_stmt(&mut self) -> Result<Stmt> {
        let span = self.span();
        let lhs = self.parse_target_operand()?;
        let op_tok = self.bump();
        let op = match op_tok.kind {
            TokenKind::Assign => AssignOp::Set,
            TokenKind::PlusEq => AssignOp::Add,
            TokenKind::MinusEq => AssignOp::Sub,
            TokenKind::StarEq => AssignOp::Mul,
            TokenKind::SlashEq => AssignOp::Div,
            TokenKind::PercentEq => AssignOp::Mod,
            TokenKind::AmpEq => AssignOp::BitAnd,
            TokenKind::PipeEq => AssignOp::BitOr,
            TokenKind::CaretEq => AssignOp::BitXor,
            TokenKind::Ident(s) if s == "flag_set" => AssignOp::FlagSet,
            TokenKind::Ident(s) if s == "flag_clear" => AssignOp::FlagClear,
            TokenKind::Ident(s) if s == "sqrt" => AssignOp::Sqrt,
            other => {
                return Err(Error::at(
                    op_tok.span,
                    format!("expected assignment operator (:=, +=, -=, ...), found {other:?}"),
                ));
            }
        };
        let rhs = self.parse_operand()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(Stmt::Assign { span, lhs, op, rhs })
    }
}
