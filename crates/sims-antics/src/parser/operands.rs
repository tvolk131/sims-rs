//! Conditions, comparisons and operands.

use super::*;

impl Parser {
    pub(super) fn parse_condition(&mut self) -> Result<Condition> {
        // Parse consecutive `!` iteratively so deep negation chains cannot overflow the stack.
        let mut negated = false;
        while self.eat(&TokenKind::Bang) {
            negated = !negated;
        }
        let span = self.span();
        let base = if let TokenKind::Ident(ident) = &self.peek().kind {
            match ident.as_str() {
                "op" => {
                    let (op_span, opcode, operands) = self.parse_raw_op_head()?;
                    Condition::RawOp {
                        span: op_span,
                        opcode,
                        operands,
                    }
                }
                "call" => {
                    self.bump();
                    let (target, args, pass_temps) = self.parse_call_args_and_target()?;
                    Condition::Call {
                        span,
                        target,
                        args,
                        pass_temps,
                    }
                }
                "route"
                | "route_to"
                | "find_best_interaction"
                | "find_best_object"
                | "find_location"
                | "dialog"
                | "animate"
                | "snap"
                | "reach"
                | "set_to_next"
                | "play_sound"
                | "create_object"
                | "remove_object"
                | "make_new_character"
                | "run_functional_tree"
                | "show_string"
                | "look_towards"
                | "old_relationship"
                | "alter_budget"
                | "sleep"
                | "generic_call"
                | "random"
                | "burn"
                | "tutorial"
                | "get_distance_to"
                | "get_direction_to"
                | "breakpoint"
                | "expr"
                | "idle_for_input"
                | "stop_all_sounds"
                | "set_motive_change"
                | "clear_motive_changes"
                | "gosub_found_action"
                | "find_worst_motives"
                | "ui_effect"
                | "special_effect"
                | "grab"
                | "drop"
                | "change_suit"
                | "refresh"
                | "push_interaction"
                | "relationship"
                | "go_to_relative"
                | "run_tree_by_name"
                | "test_object_type"
                | "test_sim_interacting_with"
                | "set_headline"
                | "drop_onto"
                | "notify_idle"
                | "action_string"
                | "manage_inventory"
                    if self.peek_at(1).kind == TokenKind::LParen =>
                {
                    let prim = self.parse_primitive_call()?;
                    Condition::Primitive { span, prim }
                }
                _ => self.parse_compare_condition(span)?,
            }
        } else {
            self.parse_compare_condition(span)?
        };
        Ok(if negated {
            Condition::Not(Box::new(base))
        } else {
            base
        })
    }

    fn parse_compare_condition(&mut self, span: Span) -> Result<Condition> {
        let lhs_const = self.peek_const_name();
        let lhs = self.parse_operand()?;
        let op_tok = self.bump();
        // `inc_lt` and `dec_gt` write their left side.
        if let Some(name) = lhs_const
            && matches!(&op_tok.kind, TokenKind::Ident(s) if s == "inc_lt" || s == "dec_gt")
        {
            return Err(Error::at(
                span,
                format!("'{name}' is a constant, so it cannot be assigned"),
            ));
        }
        let op = match op_tok.kind {
            TokenKind::Gt => CompareOp::Gt,
            TokenKind::Lt => CompareOp::Lt,
            TokenKind::EqEq => CompareOp::Eq,
            TokenKind::GtEq => CompareOp::Ge,
            TokenKind::LtEq => CompareOp::Le,
            TokenKind::BangEq => CompareOp::Ne,
            TokenKind::Ident(s) if s == "flag_test" => CompareOp::FlagTest,
            TokenKind::Ident(s) if s == "inc_lt" => CompareOp::IncLt,
            TokenKind::Ident(s) if s == "dec_gt" => CompareOp::DecGt,
            other => {
                return Err(Error::at(
                    op_tok.span,
                    format!("expected comparison operator (<, <=, ==, !=, >, >=), found {other:?}"),
                ));
            }
        };
        let rhs = self.parse_operand()?;
        Ok(Condition::Compare { span, lhs, op, rhs })
    }

    pub(super) fn parse_bracket_index(&mut self) -> Result<i16> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let index = self.expect_i16("operand index")?;
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok(index)
    }

    pub(super) fn parse_operand(&mut self) -> Result<OperandRef> {
        let tok = self.peek().clone();
        match &tok.kind {
            TokenKind::Int(_) => {
                let val = self.expect_i16("integer literal")?;
                Ok(OperandRef::Direct(Operand::literal(val)))
            }
            TokenKind::Ident(root) => {
                let root = root.clone();
                let span = tok.span;
                self.bump();
                match root.as_str() {
                    "literal" => {
                        self.expect(&TokenKind::LParen, "'('")?;
                        let v = self.expect_i16("literal value")?;
                        self.expect(&TokenKind::RParen, "')'")?;
                        Ok(OperandRef::Direct(Operand::literal(v)))
                    }
                    "scope" => {
                        self.expect(&TokenKind::LParen, "'('")?;
                        let s = self.expect_u8("scope id")?;
                        self.expect(&TokenKind::Comma, "','")?;
                        let i = self.expect_i16("scope index")?;
                        self.expect(&TokenKind::RParen, "')'")?;
                        Ok(OperandRef::Direct(Operand::new(s, i)))
                    }
                    "global" => Ok(OperandRef::Direct(Operand::new(
                        6,
                        self.parse_bracket_index()?,
                    ))),
                    "temp" => Ok(OperandRef::Direct(Operand::new(
                        8,
                        self.parse_bracket_index()?,
                    ))),
                    "param" => Ok(OperandRef::Direct(Operand::new(
                        9,
                        self.parse_bracket_index()?,
                    ))),
                    "stack_obj" => Ok(OperandRef::Direct(Operand::new(10, 0))),
                    "local" => Ok(OperandRef::Direct(Operand::new(
                        25,
                        self.parse_bracket_index()?,
                    ))),
                    "bcon" | "const" => {
                        if self.eat(&TokenKind::Dot) {
                            let (name, _) = self.expect_ident("BCON constant name")?;
                            return Ok(OperandRef::NamedBcon(name));
                        }
                        self.expect(&TokenKind::LBracket, "'[' or '.'")?;
                        let first = self.expect_i16("constant index")?;
                        let index = if self.eat(&TokenKind::Colon) || self.eat(&TokenKind::Comma) {
                            let entry = self.expect_u8("constant entry index")?;
                            // sims-vm resolves BCON addresses as table = addr >> 7 (0..=191),
                            // entry = addr & 127 (0..=127).
                            let table = u16::try_from(first)
                                .ok()
                                .filter(|&t| t <= 191)
                                .ok_or_else(|| {
                                    Error::at(
                                        span,
                                        format!("BCON table index {first} out of 0..=191 range"),
                                    )
                                })?;
                            if entry > 127 {
                                return Err(Error::at(
                                    span,
                                    format!("BCON entry index {entry} out of 0..=127 range"),
                                ));
                            }
                            ((table << 7) | u16::from(entry)) as i16
                        } else {
                            first
                        };
                        self.expect(&TokenKind::RBracket, "']'")?;
                        Ok(OperandRef::Direct(Operand::new(26, index)))
                    }
                    "str" => {
                        self.expect(&TokenKind::Dot, "'.'")?;
                        let (name, _) = self.expect_ident("string entry name")?;
                        Ok(OperandRef::NamedStr(name))
                    }
                    "my" => self.parse_scoped_member(span, true).map(OperandRef::Direct),
                    "stack" => self
                        .parse_scoped_member(span, false)
                        .map(OperandRef::Direct),
                    other if is_reserved_ident(other) => {
                        Err(Error::at(span, format!("unexpected keyword '{other}'")))
                    }
                    other if !self.tree_locals.contains(other) => {
                        // A named constant: `Table.entry` first, then a bare name.
                        if self.peek().kind == TokenKind::Dot
                            && let TokenKind::Ident(entry) = &self.peek_at(1).kind
                            && let Some(&value) = self.consts.get(&format!("{other}.{entry}"))
                        {
                            self.bump();
                            self.bump();
                            return const_operand(value, span);
                        }
                        match self.consts.get(other) {
                            Some(&value) => const_operand(value, span),
                            None => Ok(OperandRef::NamedLocal(other.to_owned())),
                        }
                    }
                    other => Ok(OperandRef::NamedLocal(other.to_owned())),
                }
            }
            other => Err(Error::at(
                tok.span,
                format!("expected operand, found {other:?}"),
            )),
        }
    }

    fn parse_scoped_member(&mut self, span: Span, is_my: bool) -> Result<Operand> {
        self.expect(&TokenKind::Dot, "'.'")?;
        let (field, fspan) = self.expect_ident(
            "member name (attr, data, motive, person, skill, slot, temp, id, in_use, room, prep_score, cook_score)",
        )?;
        match field.as_str() {
            "attr" => Ok(Operand::new(
                if is_my { 0 } else { 1 },
                self.parse_bracket_index()?,
            )),
            "data" => Ok(Operand::new(
                if is_my { 3 } else { 4 },
                self.parse_bracket_index()?,
            )),
            "id" => Ok(Operand::new(if is_my { 3 } else { 4 }, 11)),
            "in_use" => Ok(Operand::new(if is_my { 3 } else { 4 }, 25)),
            "room" => Ok(Operand::new(if is_my { 3 } else { 4 }, 29)),
            "prep_score" => Ok(Operand::new(if is_my { 3 } else { 4 }, 31)),
            "cook_score" => Ok(Operand::new(if is_my { 3 } else { 4 }, 32)),
            "temp" if !is_my => Ok(Operand::new(13, self.parse_bracket_index()?)),
            "slot" => Ok(Operand::new(
                if is_my { 20 } else { 16 },
                self.parse_bracket_index()?,
            )),
            "person" => {
                let scope = if is_my { 18 } else { 19 };
                if self.eat(&TokenKind::Dot) {
                    let (sname, sspan) = self.expect_ident("person data field name")?;
                    let id = person_field_by_name(&sname).ok_or_else(|| {
                        Error::at(sspan, format!("unknown person data field '{sname}'"))
                    })?;
                    Ok(Operand::new(scope, i16::from(id)))
                } else {
                    Ok(Operand::new(scope, self.parse_bracket_index()?))
                }
            }
            "priority" => Ok(Operand::new(if is_my { 18 } else { 19 }, 33)),
            "skill" => {
                let scope = if is_my { 18 } else { 19 };
                self.expect(&TokenKind::Dot, "'.'")?;
                let (sname, sspan) = self.expect_ident("skill name")?;
                let id = skill_by_name(&sname)
                    .ok_or_else(|| Error::at(sspan, format!("unknown skill '{sname}'")))?;
                Ok(Operand::new(scope, i16::from(id)))
            }
            "motive" => {
                let scope = if is_my { 14 } else { 15 };
                if self.eat(&TokenKind::Dot) {
                    let (mname, mspan) = self.expect_ident("motive name")?;
                    let id = motive_by_name(&mname)
                        .ok_or_else(|| Error::at(mspan, format!("unknown motive '{mname}'")))?;
                    Ok(Operand::new(scope, i16::from(id)))
                } else {
                    Ok(Operand::new(scope, self.parse_bracket_index()?))
                }
            }
            other => Err(Error::at(
                fspan,
                format!(
                    "unknown {} member '{other}' (started at {span})",
                    if is_my { "my" } else { "stack" }
                ),
            )),
        }
    }
}
