//! Guards, run handlers, functionals, interactions, advertisements, tree bodies and dead nodes.

use super::*;

impl Parser {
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
            if !crate::v2::lift_syntax_allowed() {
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
        Err(Error::at(span, retired_sim_value(name)))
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
