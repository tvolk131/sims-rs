//! v3 `impl` members: collecting pending methods, functional and guard methods, and resolving them.

use super::*;

impl Parser {
    /// The members of an inherent `impl` block after its `{` (an incremental trial's slice
    /// of one): the trees, inline helpers and other members, in source order.
    pub(in crate::v2::parser) fn parse_impl_members(&mut self) -> Result<Vec<ObjectMember>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let pending = self.parse_v3_members(BlockKind::Impl)?;
        self.resolve_pending(vec![pending], "Self")
    }

    /// The members of an `impl` or `trait` block up to its `}`.
    pub(super) fn parse_v3_members(&mut self, block: BlockKind) -> Result<Vec<Pending>> {
        let mut out = Vec::new();
        let mut hooks: Vec<LifecycleBlock> = Vec::new();
        let mut hooks_at: Option<(usize, Span)> = None;
        let mut seen_kinds = BTreeSet::new();

        let mut seen_meta = BTreeSet::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            let method_attrs = std::mem::take(&mut self.method_attrs);
            let at_fn = self.is_ident("fn")
                || (self.is_ident("pub")
                    && matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "fn"));
            if !at_fn
                && block == BlockKind::Trait
                && self.is_ident("const")
                && matches!(&self.peek_at(1).kind, TokenKind::Ident(k)
                    if !matches!(k.as_str(), "NAME" | "VARIANTS")
                        && OBJECT_CONSTS.iter().any(|(c, _, _)| c == k))
            {
                attrs.only(&[], "a trait's catalog const")?;
                let kspan = self.bump().span;
                let (key, key_span) = self.expect_ident("associated const name")?;
                if !seen_meta.insert(key.clone()) {
                    return Err(Error::at(key_span, format!("duplicate const '{key}'")));
                }
                let mut name = None;
                self.parse_object_const(kspan, &key, key_span, &mut name, &mut out)?;
                self.expect(&TokenKind::Semicolon, "';'")?;
                continue;
            }
            if at_fn && attrs.test.is_some() {
                if block != BlockKind::Impl {
                    return Err(Error::at(
                        attrs.test.unwrap_or_else(|| self.span()),
                        TEST_PLACE,
                    ));
                }
                let span = self.span();
                let is_pub = self.eat_ident("pub");
                let owner = self.impl_owner.clone();
                let test = self.parse_test_fn(span, is_pub, &attrs, owner)?;
                self.tests.push(test);
                continue;
            }
            if !at_fn {
                if !method_attrs.is_empty() {
                    return Err(Error::at(
                        attrs
                            .interactions
                            .first()
                            .copied()
                            .or(attrs.functional.first().copied())
                            .or(attrs.callbacks.first().copied())
                            .unwrap_or_else(|| self.span()),
                        "'#[interaction]' and '#[functional]' go on a method",
                    ));
                }
                let mut members = Vec::new();
                self.parse_object_member(&attrs, &mut members)?;
                out.extend(members.into_iter().map(|m| Pending::Member(Box::new(m))));
                continue;
            }
            let span = self.span();
            let is_pub = self.eat_ident("pub");
            let kw_span = self.bump().span;
            let name = match &self.peek().kind {
                TokenKind::Ident(n) => n.clone(),
                _ => return Err(Error::at(self.span(), "expected a function name")),
            };
            let interactions: Vec<InteractionAttr> = method_attrs
                .iter()
                .filter_map(|a| match a {
                    MethodAttr::Interaction(i) => Some(i.clone()),
                    _ => None,
                })
                .collect();
            // On a `#[bhav] fn`, its callback-table entries; on a plain method, its one
            // functional.
            let registrations: Vec<MethodAttr> = method_attrs
                .iter()
                .filter(|a| !matches!(a, MethodAttr::Interaction(_)))
                .cloned()
                .collect();
            let functional = registrations.iter().find_map(|a| match a {
                MethodAttr::Functional(f) => Some(f.clone()),
                _ => None,
            });
            if (!interactions.is_empty() || !registrations.is_empty()) && is_pub {
                return Err(Error::at(
                    span,
                    "an interaction or functional method is not 'pub'",
                ));
            }
            if block == BlockKind::Trait
                && is_hook_name(&name)
                && !is_pub
                && interactions.is_empty()
                && registrations.is_empty()
            {
                // Back to the `fn`: the hook parser reads it.
                self.pos -= 1;
                hooks.push(self.parse_lifecycle_hook(&attrs, &mut seen_kinds)?);
                hooks_at.get_or_insert((out.len(), span));
                continue;
            }
            if attrs.bhav.is_some() {
                attrs.only(
                    &[
                        "bhav",
                        "id",
                        "frame",
                        "context",
                        "ret",
                        "interaction",
                        "functional",
                        "callback",
                    ],
                    "a '#[bhav] fn'",
                )?;
                // `pub` marks a tree another object may run by name (`RunTreeByName`): a
                // method of the struct's own `impl Name`, never a trait's.
                if is_pub && block != BlockKind::Impl {
                    return Err(Error::at(
                        span,
                        "only a method of an inherent 'impl Name' block is 'pub' (a trait's methods are not)",
                    ));
                }
                let mut tree = self.parse_bhav_fn(kw_span, &attrs)?;
                tree.is_pub = is_pub;
                if let Some(ispan) = attrs.inherit {
                    if tree.sim_binding.is_some() {
                        return Err(Error::at(
                            ispan,
                            "'context = inherit' cannot declare a Sim parameter",
                        ));
                    }
                    tree.inherit_context = true;
                }
                for a in interactions {
                    if let Some(TableAction::Path(aspan, ..) | TableAction::Id(aspan, _)) =
                        &a.action
                    {
                        return Err(Error::at(
                            *aspan,
                            "on a '#[bhav] fn' the tree is the entry's action: an entry whose action is a library tree goes on the 'impl Name' block",
                        ));
                    }
                    tree.interactions.push(table_entry(a)?);
                }
                for a in registrations {
                    tree.callbacks.push(callback_entry(a)?);
                }
                out.push(Pending::Member(Box::new(ObjectMember::Tree(tree))));
                continue;
            }
            if let Some(MethodAttr::Callback(c)) = registrations
                .iter()
                .find(|a| matches!(a, MethodAttr::Callback(_)))
            {
                return Err(Error::at(
                    c.span,
                    "'#[callback(N)]' registers a '#[bhav] fn' (a functional method is '#[functional(kind)]')",
                ));
            }
            if functional.is_some() && !interactions.is_empty() {
                return Err(Error::at(
                    span,
                    "a method is an interaction or a functional, not both",
                ));
            }
            if registrations.len() > 1 {
                return Err(Error::at(
                    span,
                    "a functional method runs one function (a '#[bhav] fn' may register several)",
                ));
            }
            if let Some(f) = functional {
                attrs.only(&["functional"], "a functional method")?;
                let (decl, guard) = self.parse_functional_method(f)?;
                out.push(Pending::Functional(
                    Box::new(decl),
                    (name.clone(), kw_span),
                    guard,
                ));
                continue;
            }
            if !interactions.is_empty() {
                attrs.only(&["interaction"], "an interaction method")?;
                self.bump();
                let (run_receiver, sim_binding, run_ctx) = self.parse_run_handler_params()?;
                let returns_bool = if self.eat(&TokenKind::Arrow) {
                    let ret_span = self.span();
                    let ty = self.parse_type()?;
                    if ty != V2Type::Bool {
                        return Err(Error::at(
                            ret_span,
                            format!(
                                "an interaction method returns 'bool' (whether the action succeeded) or nothing, not '{}'",
                                ty.display_name()
                            ),
                        ));
                    }
                    true
                } else {
                    false
                };
                self.bound_vars.clear();
                let run_body = self.parse_fn_body(returns_bool)?;
                for a in interactions {
                    if let Some((ispan, _)) = a.index {
                        return Err(Error::at(
                            ispan,
                            "'index' is for the entries on a '#[bhav] fn' (a method's interactions keep their order)",
                        ));
                    }
                    if let Some(TableAction::Path(aspan, ..) | TableAction::Id(aspan, _)) =
                        &a.action
                    {
                        return Err(Error::at(
                            *aspan,
                            "an interaction method is the entry's action: an entry whose action is a library tree goes on the 'impl Name' block",
                        ));
                    }
                    let guard = match a.guard {
                        None => None,
                        Some(GuardRef::Method(gspan, m)) => Some((gspan, m)),
                        Some(GuardRef::Id(gspan, _)) => {
                            return Err(Error::at(
                                gspan,
                                "a method's interaction names its guard method ('guard = Self::name'); a tree by number guards only an entry on a '#[bhav] fn'",
                            ));
                        }
                    };
                    let decl = InteractionDecl {
                        span: a.span,
                        label: a.label,
                        pinned_id: a.id.map(|(_, v)| v),
                        pinned_guard_id: a.guard_id.map(|(_, v)| v),
                        autonomy: a.autonomy,
                        attenuation_code: a.attenuation_code,
                        attenuation: a.attenuation,
                        flags: a.flags,
                        flags2: a.flags2,
                        joining_index: a.joining_index,
                        menu_id: a.menu_id,
                        advertises: a.advertises,
                        guard: None,
                        run_receiver,
                        sim_binding: sim_binding.clone(),
                        run_ctx: run_ctx.clone(),
                        run_body: run_body.clone(),
                        returns_bool,
                        method: Some((name.clone(), kw_span)),
                    };
                    out.push(Pending::Interaction(Box::new(decl), guard));
                }
                continue;
            }
            if let Some((name, aspan)) = attrs
                .present
                .iter()
                .find(|(n, _)| matches!(n.as_str(), "id" | "frame" | "context" | "ret"))
            {
                return Err(Error::at(
                    *aspan,
                    format!(
                        "'#[{name}]' describes a BHAV chunk: mark the fn '#[bhav]' (a plain 'fn' is an inline helper)"
                    ),
                ));
            }
            attrs.only(&["inline"], "an inline 'fn'")?;
            let pos = self.pos;
            self.skip_fn()?;
            out.push(Pending::Fn {
                pos,
                span: kw_span,
                name,
                is_pub,
            });
        }
        if let Some((at, span)) = hooks_at {
            out.insert(
                at,
                Pending::Member(Box::new(ObjectMember::ImplObject(ImplObjectDecl {
                    span,
                    hooks,
                }))),
            );
        }
        Ok(out)
    }

    /// Skips a `fn` from its name to the `}` closing its body.
    fn skip_fn(&mut self) -> Result<()> {
        let start = self.span();
        let mut depth = 0usize;
        loop {
            let tok = self.bump();
            match tok.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth = depth.saturating_sub(1),
                TokenKind::LBrace if depth == 0 => break,
                TokenKind::Eof => return Err(Error::at(start, "unterminated 'fn'")),
                _ => {}
            }
        }
        let mut braces = 1usize;
        while braces > 0 {
            match self.bump().kind {
                TokenKind::LBrace => braces += 1,
                TokenKind::RBrace => braces -= 1,
                TokenKind::Eof => return Err(Error::at(start, "unterminated 'fn' body")),
                _ => {}
            }
        }
        Ok(())
    }

    /// A `#[functional(kind, ..)]` method at its name: `fn name(&mut self[, sim][,
    /// contexts][, params]) [-> T] { .. }`.
    fn parse_functional_method(
        &mut self,
        f: FunctionalAttr,
    ) -> Result<(FunctionalDecl, Option<(Span, String)>)> {
        self.bump();
        let recv_span = self.span();
        self.expect(&TokenKind::LParen, "'('")?;
        let Some((run_receiver, _)) = self.parse_self_receiver()? else {
            return Err(Error::at(
                recv_span,
                "a functional method takes '&self' or '&mut self' first",
            ));
        };
        let mut sim_binding = "sim".to_owned();
        let mut run_ctx = ContextSig::default();
        let mut params = Vec::new();
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            let sim_next = matches!(&self.peek().kind, TokenKind::Ident(_))
                && !self.at_context_param()
                && (matches!(self.peek_at(1).kind, TokenKind::Comma | TokenKind::RParen)
                    || (self.peek_at(1).kind == TokenKind::Colon
                        && (matches!(&self.peek_at(2).kind, TokenKind::Ident(s) if s == "Sim")
                            || (self.peek_at(2).kind == TokenKind::Amp
                                && (matches!(&self.peek_at(3).kind, TokenKind::Ident(s) if s == "Sim")
                                    || matches!(&self.peek_at(4).kind, TokenKind::Ident(s) if s == "Sim"))))));
            if sim_next {
                sim_binding = self.expect_binding_ident("sim parameter name")?.0;
                run_ctx.sim_access = self.parse_sim_annotation(&sim_binding)?;
                let _ = self.eat(&TokenKind::Comma);
            }
            self.parse_handler_contexts(&mut run_ctx, "a functional")?;
            while self.peek().kind != TokenKind::RParen {
                let (pname, pspan) = self.expect_binding_ident("parameter name")?;
                self.expect(&TokenKind::Colon, "':'")?;
                let ty = self.parse_type()?;
                if self.peek().kind == TokenKind::Assign {
                    return Err(Error::at(
                        self.span(),
                        format!("functional parameter '{pname}' cannot have a default value"),
                    ));
                }
                params.push(FnParam {
                    span: pspan,
                    is_const: false,
                    name: pname,
                    ty,
                    default: None,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.bound_vars.clear();
        let body = self.parse_fn_body(return_type.is_some())?;
        Ok((
            FunctionalDecl {
                span: f.span,
                kind: f.kind,
                kind_span: f.kind_span,
                params,
                return_type,
                score: f.score,
                pinned_id: f.id.map(|(_, v)| v),
                pinned_guard_id: f.guard_id.map(|(_, v)| v),
                guard: None,
                run_receiver,
                sim_binding,
                run_ctx,
                body,
            },
            match f.guard {
                None => None,
                Some(GuardRef::Method(s, m)) => Some((s, m)),
                Some(GuardRef::Id(gspan, _)) => {
                    return Err(Error::at(
                        gspan,
                        "a functional method names its guard method ('guard = Self::name'); a tree by number guards only a '#[bhav] fn''s entry",
                    ));
                }
            },
        ))
    }

    /// Reads the plain methods of a struct's blocks (or a trait's) and fills each
    /// interaction's and functional's guard from the method it names.
    pub(super) fn resolve_pending(
        &mut self,
        blocks: Vec<Vec<Pending>>,
        owner: &str,
    ) -> Result<Vec<ObjectMember>> {
        let mut guard_names = BTreeSet::new();
        for p in blocks.iter().flatten() {
            if let Pending::Interaction(_, Some((_, g))) | Pending::Functional(_, _, Some((_, g))) =
                p
            {
                guard_names.insert(g.clone());
            }
        }
        // One name, one method across the blocks (a method's several `#[interaction]`s are
        // one declaration).
        let mut declared: BTreeMap<&str, Span> = BTreeMap::new();
        for p in blocks.iter().flatten() {
            let (name, span) = match p {
                Pending::Interaction(decl, _) => match &decl.method {
                    Some((name, span)) => (name.as_str(), *span),
                    None => continue,
                },
                Pending::Fn { name, span, .. } => (name.as_str(), *span),
                Pending::Member(m) => match m.as_ref() {
                    ObjectMember::Tree(t) => (t.ident.as_str(), t.span),
                    _ => continue,
                },
                Pending::Functional(_, (name, span), _) => (name.as_str(), *span),
            };
            if declared.insert(name, span).is_some_and(|prev| prev != span) {
                return Err(Error::at(span, format!("duplicate method '{name}'")));
            }
        }
        let resume = self.pos;
        let mut guards: BTreeMap<String, GuardDecl> = BTreeMap::new();
        let mut members: Vec<Option<ObjectMember>> = Vec::new();
        let mut later: Vec<(usize, Pending)> = Vec::new();
        for p in blocks.into_iter().flatten() {
            match p {
                Pending::Member(m) => members.push(Some(*m)),
                Pending::Fn {
                    pos,
                    span,
                    name,
                    is_pub,
                } => {
                    self.pos = pos;
                    if guard_names.contains(&name) {
                        if is_pub {
                            return Err(Error::at(
                                span,
                                format!("guard method '{name}' is not 'pub'"),
                            ));
                        }
                        let guard = self.parse_guard_method(span)?;
                        if guards.insert(name.clone(), guard).is_some() {
                            return Err(Error::at(span, format!("duplicate method '{name}'")));
                        }
                    } else {
                        members.push(Some(ObjectMember::Fn(self.parse_fn(span, is_pub, true)?)));
                    }
                }
                other => {
                    later.push((members.len(), other));
                    members.push(None);
                }
            }
        }
        self.pos = resume;
        let guard_of = |g: Option<(Span, String)>| -> Result<Option<GuardDecl>> {
            match g {
                None => Ok(None),
                Some((gspan, name)) => guards.get(&name).cloned().map(Some).ok_or_else(|| {
                    Error::at(
                        gspan,
                        format!("'guard = Self::{name}' names no method of '{owner}'"),
                    )
                }),
            }
        };
        for (at, p) in later {
            members[at] = Some(match p {
                Pending::Interaction(mut decl, g) => {
                    decl.guard = guard_of(g)?;
                    ObjectMember::Interaction(*decl)
                }
                Pending::Functional(mut decl, _, g) => {
                    decl.guard = guard_of(g)?;
                    if let Some(guard) = decl
                        .guard
                        .as_ref()
                        .filter(|g| g.autonomous_binding.is_some())
                    {
                        return Err(Error::at(
                            guard.span,
                            "functional guards do not support a second 'is_autonomous' parameter (only interaction guards do)",
                        ));
                    }
                    ObjectMember::Functional(*decl)
                }
                Pending::Member(_) | Pending::Fn { .. } => unreachable!("placed above"),
            });
        }
        Ok(members.into_iter().flatten().collect())
    }

    /// A guard method at its name: `fn name(&self[, sim[, is_autonomous: bool]][,
    /// contexts]) -> bool { .. }`. A body that is one value is the guard's expression.
    fn parse_guard_method(&mut self, span: Span) -> Result<GuardDecl> {
        self.bound_vars.clear();
        let _ = self.expect_ident("guard method name")?;
        let (receiver, sim_binding, autonomous_binding, ctx) = self.parse_guard_head(true)?;
        let rspan = self.span();
        if !(self.eat(&TokenKind::Arrow) && self.eat_ident("bool")) {
            return Err(Error::at(rspan, "a guard method returns 'bool': '-> bool'"));
        }
        let mut body = self.parse_fn_body(true)?;
        let kind = match body.as_slice() {
            [
                V2Stmt::Return {
                    value: Some(e),
                    bare_error: false,
                    ..
                },
            ] if !crate::v2::cursor::mentions_first(e) => {
                let Some(V2Stmt::Return { value: Some(e), .. }) = body.pop() else {
                    unreachable!("matched above")
                };
                GuardBody::Expr(e)
            }
            _ => GuardBody::Block(body),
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
}
