//! Guards, run handlers, functionals, interactions, advertisements, tree bodies and dead nodes.

use super::*;

impl Parser {
    fn parse_guard(&mut self, span: Span, allow_autonomous: bool) -> Result<GuardDecl> {
        let (receiver, sim_binding, autonomous_binding, ctx) =
            self.parse_guard_head(allow_autonomous)?;
        let kind = if self.eat(&TokenKind::FatArrow) {
            GuardBody::Expr(self.parse_expr()?)
        } else {
            GuardBody::Block(self.parse_fn_body(true)?)
        };
        Ok(GuardDecl {
            span,
            receiver,
            sim_binding,
            autonomous_binding,
            ctx,
            kind,
        })
    }

    /// A guard's parameters `(&self[, sim[, is_autonomous]][, contexts])`: its receiver, Sim
    /// and autonomy bindings and contexts. The autonomy binding may be written `name: bool`.
    pub(super) fn parse_guard_head(
        &mut self,
        allow_autonomous: bool,
    ) -> Result<(SelfReceiver, String, Option<String>, ContextSig)> {
        let mut sim_binding = "sim".to_owned();
        let mut autonomous_binding: Option<String> = None;
        if !self.eat(&TokenKind::LParen) {
            return Err(Error::at(
                self.span(),
                "'guard' requires an explicit '&self' or '&mut self' receiver: write 'guard(&self, sim) => ...' (or 'guard(&self) => ...')",
            ));
        }
        let recv_span = self.span();
        let receiver = match self.parse_self_receiver()? {
            Some((recv, _)) => recv,
            None => {
                return Err(Error::at(
                    recv_span,
                    "'guard' requires an explicit '&self' or '&mut self' receiver: write 'guard(&self, sim) => ...' (or 'guard(&mut self, sim) ...')",
                ));
            }
        };
        let mut ctx = ContextSig::default();
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            if !self.at_context_param() {
                sim_binding = self.expect_binding_ident("guard sim parameter")?.0;
                ctx.sim_access = self.parse_sim_annotation(&sim_binding)?;
                if self.eat(&TokenKind::Comma)
                    && self.peek().kind != TokenKind::RParen
                    && !self.at_context_param()
                {
                    let (auto_name, aspan) =
                        self.expect_binding_ident("guard is_autonomous parameter")?;
                    if !allow_autonomous {
                        return Err(Error::at(
                            aspan,
                            "functional guards do not support a second 'is_autonomous' parameter (only interaction guards do)",
                        ));
                    }
                    if auto_name == sim_binding {
                        return Err(Error::at(
                            aspan,
                            format!("duplicate guard parameter name '{auto_name}'"),
                        ));
                    }
                    autonomous_binding = Some(auto_name);
                    if self.eat(&TokenKind::Colon) {
                        let (ty, tspan) = self.expect_ident("'bool'")?;
                        if ty != "bool" {
                            return Err(Error::at(
                                tspan,
                                "a guard's autonomy parameter is a 'bool'",
                            ));
                        }
                    }
                    let _ = self.eat(&TokenKind::Comma);
                }
            }
            self.parse_handler_contexts(&mut ctx, "a guard")?;
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok((receiver, sim_binding, autonomous_binding, ctx))
    }

    /// Parses `(&mut self[, sim])` or `(&self[, sim])` on an `interaction` / `functional` `run` handler.
    /// Whether the next tokens open a context parameter (`lot: &Lot`).
    pub(super) fn at_context_param(&self) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(n) if Capability::from_param_name(n).is_some())
            && self.peek_at(1).kind == TokenKind::Colon
            && self.peek_at(2).kind == TokenKind::Amp
    }

    /// An optional `: Sim` / `: &Sim` / `: &mut Sim` after a handler's Sim parameter `name`.
    pub(super) fn parse_sim_annotation(&mut self, name: &str) -> Result<SimAccess> {
        let span = self.span();
        if !self.eat(&TokenKind::Colon) {
            if !crate::v2::legacy_syntax_allowed() {
                return Err(Error::at(span, retired_sim_value(name)));
            }
            return Ok(SimAccess::Value);
        }
        if let Some(access) = self.try_parse_sim_ref() {
            return Ok(access);
        }
        let (ty, span) = self.expect_ident("Sim parameter type")?;
        if ty != "Sim" {
            return Err(Error::at(
                span,
                format!(
                    "'{name}' is the handler's Sim: write '{name}: &Sim' or '{name}: &mut Sim'"
                ),
            ));
        }
        if !crate::v2::legacy_syntax_allowed() {
            return Err(Error::at(span, retired_sim_value(name)));
        }
        Ok(SimAccess::Value)
    }

    /// The trailing context parameters of a guard or `run` handler (`, lot: &Lot, world: &World`),
    /// after its receiver and Sim. `me` is refused: a handler runs as its object.
    pub(super) fn parse_handler_contexts(
        &mut self,
        ctx: &mut ContextSig,
        what: &str,
    ) -> Result<()> {
        while let Some(cp) = self.try_parse_context_param()? {
            let (n, ty) = (cp.cap.param_name(), cp.cap.type_name());
            if cp.cap == Capability::Actor {
                return Err(Error::at(
                    cp.span,
                    format!("{what} runs as its object and its Sim, so it takes no 'me: &{ty}'"),
                ));
            }
            if ctx.get(cp.cap).is_some() {
                return Err(Error::at(
                    cp.span,
                    format!("duplicate context parameter '{n}'"),
                ));
            }
            ctx.contexts.push(cp);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(())
    }

    pub(super) fn parse_run_handler_params(
        &mut self,
    ) -> Result<(SelfReceiver, String, ContextSig)> {
        if !self.eat(&TokenKind::LParen) {
            return Err(Error::at(
                self.span(),
                "'run' requires an explicit receiver: write 'run(&mut self, sim) { ... }' or 'run(&self, sim) { ... }'",
            ));
        }
        let recv_span = self.span();
        let receiver = match self.parse_self_receiver()? {
            Some((recv, _)) => recv,
            None => {
                return Err(Error::at(
                    recv_span,
                    "'run' requires an explicit receiver: write 'run(&mut self, sim) { ... }' or 'run(&self, sim) { ... }'",
                ));
            }
        };
        let mut sim_binding = "sim".to_owned();
        let mut ctx = ContextSig::default();
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            if !self.at_context_param() {
                sim_binding = self.expect_binding_ident("sim parameter name")?.0;
                ctx.sim_access = self.parse_sim_annotation(&sim_binding)?;
                let _ = self.eat(&TokenKind::Comma);
            }
            self.parse_handler_contexts(&mut ctx, "a 'run' handler")?;
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok((receiver, sim_binding, ctx))
    }

    pub(super) fn parse_functional_decl(
        &mut self,
        span: Span,
        pinned_id: Option<u16>,
        pinned_guard_id: Option<u16>,
    ) -> Result<FunctionalDecl> {
        let (kind, kind_span) = self.expect_ident("functional kind (e.g. 'prep', 'cook')")?;
        let (shorthand_recv, params) = if self.peek().kind == TokenKind::LParen {
            self.parse_fn_params(false, true)?
        } else {
            (SelfReceiver::None, Vec::new())
        };
        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.expect(&TokenKind::LBrace, "'{'")?;

        // Check if this uses structured fields (`score:` / `guard` / `run`) or shorthand body.
        let is_structured = self.is_ident("score")
            || self.is_ident("guard")
            || self.is_ident("run")
            || (self.peek().kind == TokenKind::RBrace && shorthand_recv == SelfReceiver::None);

        if !is_structured {
            if shorthand_recv == SelfReceiver::None {
                return Err(Error::at(
                    span,
                    format!(
                        "functional '{kind}' requires an explicit '&self' / '&mut self' receiver (write 'functional {kind}(&mut self, ...) {{ ... }}' or use 'run(&mut self, sim) {{ ... }}')"
                    ),
                ));
            }
            let mut body = Vec::new();
            while !self.eat(&TokenKind::RBrace) {
                body.push(self.parse_stmt()?);
            }
            return Ok(FunctionalDecl {
                span,
                kind,
                kind_span,
                params,
                return_type,
                score: None,
                pinned_id,
                pinned_guard_id,
                guard: None,
                run_receiver: shorthand_recv,
                sim_binding: "sim".to_owned(),
                run_ctx: ContextSig::default(),
                body,
            });
        }
        if shorthand_recv != SelfReceiver::None {
            return Err(Error::at(
                span,
                format!(
                    "put '{}' on 'guard(...)' / 'run(...)' inside functional '{kind}', not on the 'functional' header",
                    shorthand_recv.as_str()
                ),
            ));
        }

        let mut score = None;
        let mut guard = None;
        let mut run_receiver = SelfReceiver::MutRef;
        let mut sim_binding = "sim".to_owned();
        let mut run_ctx = ContextSig::default();
        let mut body: Option<Vec<V2Stmt>> = None;

        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("functional field ('score', 'guard', 'run')")?;
            match field.as_str() {
                "score" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    score = Some(self.parse_const_int_expr()?);
                    self.eat_member_terminator();
                }
                "guard" => {
                    if guard.is_some() {
                        return Err(Error::at(fspan, "duplicate 'guard' in functional block"));
                    }
                    guard = Some(self.parse_guard(fspan, false)?);
                    self.eat_member_terminator();
                }
                "run" => {
                    if body.is_some() {
                        return Err(Error::at(fspan, "duplicate 'run' in functional block"));
                    }
                    let (recv, sim_name, handler_ctx) = self.parse_run_handler_params()?;
                    run_receiver = recv;
                    sim_binding = sim_name;
                    run_ctx = handler_ctx;
                    body = Some(self.parse_block()?);
                    self.eat_member_terminator();
                }
                other => {
                    return Err(Error::at(
                        fspan,
                        format!(
                            "unknown functional field '{other}' (expected 'score', 'guard', or 'run')"
                        ),
                    ));
                }
            }
        }
        let body = body.ok_or_else(|| {
            Error::at(
                span,
                format!("functional '{kind}' requires a 'run(&mut self, sim) {{ ... }}' block"),
            )
        })?;
        Ok(FunctionalDecl {
            span,
            kind,
            kind_span,
            params,
            return_type,
            score,
            pinned_id,
            pinned_guard_id,
            guard,
            run_receiver,
            sim_binding,
            run_ctx,
            body,
        })
    }

    pub(super) fn parse_interaction_decl(
        &mut self,
        span: Span,
        pinned_id: Option<u16>,
        pinned_guard_id: Option<u16>,
    ) -> Result<InteractionDecl> {
        let (label, _) = self.expect_string("interaction label")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut autonomy = 50u32;
        let mut attenuation_code = 0u32;
        let mut attenuation = 0.02f32;
        let mut flags = 0u32;
        let mut flags2 = 0u32;
        let mut joining_index = -1i32;
        let mut advertises = Vec::new();
        let mut lock: Option<(Span, String)> = None;
        let mut guard = None;
        let mut run_receiver = SelfReceiver::MutRef;
        let mut sim_binding = "sim".to_owned();
        let mut run_ctx = ContextSig::default();
        let mut run_body: Option<Vec<V2Stmt>> = None;

        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("interaction field")?;
            match field.as_str() {
                "autonomy" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    autonomy = self.expect_u32("autonomy")?;
                    self.eat_member_terminator();
                }
                "attenuation_code" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    attenuation_code = self.expect_u32("attenuation_code")?;
                    self.eat_member_terminator();
                }
                "attenuation" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    attenuation = self.parse_signed_float("attenuation")?.0 as f32;
                    self.eat_member_terminator();
                }
                "flags" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    flags = self.expect_u32("interaction flags")?;
                    self.eat_member_terminator();
                }
                "flags2" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    flags2 = self.expect_u32("interaction flags2")?;
                    self.eat_member_terminator();
                }
                "joining_index" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    joining_index = self.expect_i32("joining_index")?;
                    self.eat_member_terminator();
                }
                "advertises" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    self.expect(&TokenKind::LBracket, "'['")?;
                    while !self.eat(&TokenKind::RBracket) {
                        advertises.push(self.parse_advertise_entry()?);
                        if !self.eat(&TokenKind::Comma) {
                            self.expect(&TokenKind::RBracket, "']'")?;
                            break;
                        }
                    }
                    self.eat_member_terminator();
                }
                "lock" => {
                    if lock.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'lock' in interaction '{label}'"),
                        ));
                    }
                    self.expect(&TokenKind::Colon, "':'")?;
                    let lspan = self.span();
                    let (base, bspan) = self.expect_ident("'self'")?;
                    if base != "self" {
                        return Err(Error::at(
                            bspan,
                            format!(
                                "interaction 'lock:' must target a bool state on 'self' (e.g. 'lock: self.occupied'), found '{base}'"
                            ),
                        ));
                    }
                    self.expect(&TokenKind::Dot, "'.'")?;
                    let (field_name, _) = self.expect_ident("state field name")?;
                    lock = Some((lspan, field_name));
                    self.eat_member_terminator();
                }
                "guard" => {
                    if guard.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'guard' in interaction '{label}'"),
                        ));
                    }
                    guard = Some(self.parse_guard(fspan, true)?);
                    self.eat_member_terminator();
                }
                "run" => {
                    if run_body.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'run' in interaction '{label}'"),
                        ));
                    }
                    let (recv, sim_name, handler_ctx) = self.parse_run_handler_params()?;
                    run_receiver = recv;
                    sim_binding = sim_name;
                    run_ctx = handler_ctx;
                    run_body = Some(self.parse_block()?);
                    self.eat_member_terminator();
                }
                other => {
                    return Err(Error::at(
                        fspan,
                        format!("unknown interaction field '{other}'"),
                    ));
                }
            }
        }
        let run_body = run_body.ok_or_else(|| {
            Error::at(
                span,
                format!("interaction '{label}' requires a 'run(&mut self, sim) {{ ... }}' block"),
            )
        })?;
        Ok(InteractionDecl {
            span,
            label,
            pinned_id,
            pinned_guard_id,
            autonomy,
            attenuation_code,
            attenuation,
            flags,
            flags2,
            joining_index,
            menu_id: None,
            advertises,
            lock,
            guard,
            run_receiver,
            sim_binding,
            run_ctx,
            run_body,
            method: None,
        })
    }

    pub(super) fn parse_advertise_entry(&mut self) -> Result<AdvertiseDecl> {
        let (mname, span) = self.expect_ident("motive name")?;
        let motive_index = usize::from(
            motive_by_name(&mname)
                .ok_or_else(|| Error::at(span, format!("unknown motive '{mname}'")))?,
        );
        let delta = self.parse_const_int_expr()?;
        let mut minimum = ConstIntExpr::Literal(-100);
        let mut personality = 0u16;
        if self.eat(&TokenKind::LParen) {
            while !self.eat(&TokenKind::RParen) {
                let (k, kspan) = self.expect_ident("advertise option ('min' or 'personality')")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match k.as_str() {
                    "min" => minimum = self.parse_const_int_expr()?,
                    "personality" => personality = self.expect_u16("personality")?,
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("unknown advertise option '{other}'"),
                        ));
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
        }
        Ok(AdvertiseDecl {
            span,
            motive_index,
            delta,
            minimum,
            personality,
        })
    }

    /// A tree's body (a `#[bhav] fn`'s or a lifecycle block's), parsed by `parse`, which may end
    /// in a `dead_nodes { .. }` block: its nodes go into the tree's `frame` (made if the tree
    /// has none).
    pub(super) fn parse_tree_body(
        &mut self,
        mut frame: Option<TreeFrame>,
        parse: impl FnOnce(&mut Self) -> Result<Vec<V2Stmt>>,
    ) -> Result<(Vec<V2Stmt>, Option<TreeFrame>)> {
        let saved = self.dead_nodes_depth.replace(self.depth + 1);
        let body = parse(self);
        self.dead_nodes_depth = saved;
        let body = body?;
        if let Some((span, dead)) = self.dead_nodes.take() {
            frame
                .get_or_insert(TreeFrame {
                    span,
                    footer_only: true,
                    ..TreeFrame::default()
                })
                .dead_nodes = dead;
        }
        Ok((body, frame))
    }

    /// `dead_nodes { N: op 0xXXXX(8 bytes) -> true: T, false: F; .. }`, at the end of a tree
    /// body, its closing `}` included: the original's nodes no branch reaches, kept as bytes
    /// ([`DeadNode`]). A branch is `true`, `false`, `error` or any byte.
    pub(super) fn parse_dead_nodes(&mut self) -> Result<(Span, Vec<DeadNode>)> {
        let span = self.bump().span; // 'dead_nodes'
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut dead = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let at = self.expect_byte("dead node number")?;
            self.expect(&TokenKind::Colon, "':'")?;
            let (op, ospan) = self.expect_ident("'op'")?;
            if op != "op" {
                return Err(Error::at(ospan, "expected 'op' after a dead node's number"));
            }
            let opcode = self.expect_u16("opcode")?;
            self.expect(&TokenKind::LParen, "'('")?;
            let mut operands = [0u8; 8];
            for (i, slot) in operands.iter_mut().enumerate() {
                *slot = self.expect_byte("operand byte")?;
                if i < 7 {
                    self.eat(&TokenKind::Comma);
                }
            }
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')' after 8 operand bytes")?;
            self.expect(&TokenKind::Arrow, "'->'")?;
            let on_true = self.dead_node_branch("true")?;
            self.expect(&TokenKind::Comma, "','")?;
            let on_false = self.dead_node_branch("false")?;
            self.expect(&TokenKind::Semicolon, "';' after a dead node")?;
            dead.push(DeadNode {
                at,
                opcode,
                operands,
                on_true,
                on_false,
            });
        }
        if dead.is_empty() {
            return Err(Error::at(
                span,
                "empty 'dead_nodes { }' block: list a node, or drop the block",
            ));
        }
        Ok((span, dead))
    }

    /// At a `dead_nodes { .. }` footer at the top level of the tree body being parsed.
    pub(super) fn at_dead_nodes_footer(&self) -> bool {
        self.dead_nodes_depth == Some(self.depth)
            && self.is_ident("dead_nodes")
            && self.peek_at(1).kind == TokenKind::LBrace
    }

    /// `true: T` / `false: F` of a dead node: `true`, `false`, `error` or any byte.
    fn dead_node_branch(&mut self, word: &str) -> Result<u8> {
        let (kw, span) = self.expect_ident(&format!("'{word}'"))?;
        if kw != word {
            return Err(Error::at(span, format!("expected '{word}:' branch")));
        }
        self.expect(&TokenKind::Colon, "':'")?;
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "error" => {
                self.bump();
                Ok(crate::lower::TARGET_ERROR)
            }
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(crate::lower::TARGET_TRUE)
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(crate::lower::TARGET_FALSE)
            }
            _ => self.expect_byte("dead node branch (a byte, 'true', 'false' or 'error')"),
        }
    }

    /// An integer 0..=255.
    fn expect_byte(&mut self, desc: &str) -> Result<u8> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Int(v) => u8::try_from(v)
                .map_err(|_| Error::at(tok.span, format!("{desc} {v} is not a byte (0..=255)"))),
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }
}
