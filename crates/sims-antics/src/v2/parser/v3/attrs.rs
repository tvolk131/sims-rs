//! Method attributes: parsing `#[callback]`/`#[interaction]`/functional attributes and turning them into table entries.

use super::*;

impl Parser {
    /// The arguments of `#[interaction(..)]` / `#[functional(..)]`, after its name.
    pub(in crate::v2::parser) fn parse_method_attr(
        &mut self,
        span: Span,
        name: &str,
    ) -> Result<MethodAttr> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut seen = BTreeSet::new();
        let mut key_of = |p: &mut Self| -> Result<Option<(String, Span)>> {
            if !p.eat(&TokenKind::Comma) || p.peek().kind == TokenKind::RParen {
                p.expect(&TokenKind::RParen, "')'")?;
                return Ok(None);
            }
            let (key, kspan) = p.expect_ident("attribute argument name")?;
            if !seen.insert(key.clone()) {
                return Err(Error::at(kspan, format!("duplicate '{key}'")));
            }
            p.expect(&TokenKind::Assign, "'='")?;
            Ok(Some((key, kspan)))
        };
        // `guard = Self::name` or `guard = N`.
        let guard_ref = |p: &mut Self| -> Result<GuardRef> {
            Ok(if let TokenKind::Int(_) = p.peek().kind {
                let gspan = p.span();
                GuardRef::Id(gspan, p.expect_u16("guard tree id")?)
            } else {
                let (gspan, m) = p.parse_self_method_ref()?;
                GuardRef::Method(gspan, m)
            })
        };
        if name == "callback" {
            let sspan = self.span();
            let slot = (sspan, self.expect_u16("callback-table entry number")?);
            let mut attr = CallbackAttr {
                span,
                slot,
                guard: None,
            };
            while let Some((key, kspan)) = key_of(self)? {
                match key.as_str() {
                    "guard" => attr.guard = Some(guard_ref(self)?),
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("unknown '#[callback]' argument '{other}' (expected 'guard')"),
                        ));
                    }
                }
            }
            return Ok(MethodAttr::Callback(attr));
        }
        if name == "functional" {
            let (kind, kind_span) = self.expect_ident("functional kind (e.g. 'prep', 'cook')")?;
            let mut attr = FunctionalAttr {
                span,
                kind,
                kind_span,
                score: None,
                guard: None,
                id: None,
                guard_id: None,
            };
            while let Some((key, kspan)) = key_of(self)? {
                match key.as_str() {
                    "score" => attr.score = Some(self.parse_const_int_expr()?),
                    "guard" => attr.guard = Some(guard_ref(self)?),
                    "id" => attr.id = Some((kspan, self.expect_u16("BHAV id")?)),
                    "guard_id" => attr.guard_id = Some((kspan, self.expect_u16("guard BHAV id")?)),
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!(
                                "unknown '#[functional]' argument '{other}' (expected 'score', 'guard', 'id' or 'guard_id')"
                            ),
                        ));
                    }
                }
            }
            return Ok(MethodAttr::Functional(attr));
        }
        let (label, _) = self.expect_string("interaction label")?;
        let mut attr = InteractionAttr {
            span,
            label,
            autonomy: 50,
            attenuation_code: 0,
            attenuation: 0.02,
            flags: 0,
            flags2: 0,
            joining_index: -1,
            menu_id: None,
            advertises: Vec::new(),
            guard: None,
            id: None,
            guard_id: None,
            index: None,
            action: None,
        };
        while let Some((key, kspan)) = key_of(self)? {
            match key.as_str() {
                "autonomy" => attr.autonomy = self.expect_u32("autonomy")?,
                "attenuation_code" => {
                    attr.attenuation_code = self.expect_u32("attenuation_code")?
                }
                "attenuation" => {
                    attr.attenuation = self.parse_signed_float("attenuation")?.0 as f32;
                }
                "flags" => attr.flags = self.expect_u32("interaction flags")?,
                "flags2" => attr.flags2 = self.expect_u32("interaction flags2")?,
                "joining_index" => attr.joining_index = self.expect_i32("joining_index")?,
                "menu_id" => {
                    let mspan = self.span();
                    attr.menu_id = Some((mspan, self.expect_u16("menu_id")?));
                }
                "advertises" => {
                    self.expect(&TokenKind::LBracket, "'['")?;
                    while !self.eat(&TokenKind::RBracket) {
                        attr.advertises.push(self.parse_advertise_entry()?);
                        if !self.eat(&TokenKind::Comma) {
                            self.expect(&TokenKind::RBracket, "']'")?;
                            break;
                        }
                    }
                }
                "lock" => return Err(Error::at(kspan, LOCK_ARG_REMOVED)),
                "guard" => attr.guard = Some(guard_ref(self)?),
                "id" => attr.id = Some((kspan, self.expect_u16("BHAV id")?)),
                "guard_id" => attr.guard_id = Some((kspan, self.expect_u16("guard BHAV id")?)),
                "index" => attr.index = Some((kspan, self.expect_u16("table index")?)),
                "action" => {
                    let aspan = self.span();
                    attr.action = Some(if let TokenKind::Int(_) = self.peek().kind {
                        TableAction::Id(aspan, self.expect_u16("action tree id")?)
                    } else {
                        let (module, _) = self.expect_ident("'module::name' or a tree id")?;
                        self.expect(&TokenKind::ColonColon, "'::'")?;
                        let (name, _) = self.expect_ident("library tree name")?;
                        TableAction::Path(aspan, module, name)
                    });
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!("unknown '#[interaction]' argument '{other}'"),
                    ));
                }
            }
        }
        Ok(MethodAttr::Interaction(attr))
    }

    /// `Self::name`.
    fn parse_self_method_ref(&mut self) -> Result<(Span, String)> {
        let span = self.span();
        if !(self.eat_ident("Self") && self.eat(&TokenKind::ColonColon)) {
            return Err(Error::at(
                span,
                "expected a method of the object: 'Self::name'",
            ));
        }
        let (name, _) = self.expect_ident("method name")?;
        Ok((span, name))
    }
}

/// An `#[interaction(..)]` on a `#[bhav] fn` as the table entry it is.
/// A `#[functional(kind, ..)]` or `#[callback(N, ..)]` on a `#[bhav] fn`: the callback-table
/// entry it registers (the tree is the action; a functional method's `score`, `id` and
/// `guard_id` describe code this one does not write).
pub(super) fn callback_entry(a: MethodAttr) -> Result<CallbackEntryDecl> {
    let (span, slot, guard) = match a {
        MethodAttr::Interaction(i) => {
            return Err(Error::at(i.span, "an interaction is not a callback entry"));
        }
        MethodAttr::Callback(c) => (c.span, CallbackSlotRef::Index(c.slot.0, c.slot.1), c.guard),
        MethodAttr::Functional(f) => {
            for (what, span) in [
                ("score", f.score.as_ref().map(|_| f.span)),
                ("id", f.id.map(|i| i.0)),
                ("guard_id", f.guard_id.map(|i| i.0)),
            ] {
                if let Some(span) = span {
                    return Err(Error::at(
                        span,
                        format!(
                            "'{what}' is for a functional method; on a '#[bhav] fn' the tree is the function's and its id is the tree's"
                        ),
                    ));
                }
            }
            (f.span, CallbackSlotRef::Kind(f.kind_span, f.kind), f.guard)
        }
    };
    if let Some(GuardRef::Id(gspan, id)) = &guard
        && (4096..8192).contains(id)
    {
        return Err(Error::at(
            *gspan,
            format!(
                "'guard = {id}' is in the object's private range: a tree of the object is named by its method ('guard = Self::name')"
            ),
        ));
    }
    Ok(CallbackEntryDecl {
        span,
        slot,
        guard: guard.map(|g| match g {
            GuardRef::Method(s, m) => TableGuard::Tree(s, m),
            GuardRef::Id(s, id) => TableGuard::Id(s, id),
        }),
    })
}

pub(super) fn table_entry(a: InteractionAttr) -> Result<TableEntryDecl> {
    for (what, span) in [
        ("id", a.id.map(|i| i.0)),
        ("guard_id", a.guard_id.map(|i| i.0)),
    ] {
        if let Some(span) = span {
            return Err(Error::at(
                span,
                format!(
                    "'{what}' is for an interaction method; on a '#[bhav] fn' the tree is the action and its id is the tree's"
                ),
            ));
        }
    }
    if let Some(GuardRef::Id(gspan, id)) = &a.guard
        && (4096..8192).contains(id)
    {
        return Err(Error::at(
            *gspan,
            format!(
                "'guard = {id}' is in the object's private range: a tree of the object is named by its method ('guard = Self::name')"
            ),
        ));
    }
    if let Some(TableAction::Id(aspan, id)) = &a.action
        && !(256..4096).contains(id)
        && *id < 8192
    {
        return Err(Error::at(
            *aspan,
            format!(
                "'action = {id}' is not a library tree (global 256..=4095, semi-global 8192..): an entry whose action is a tree of the object goes on that '#[bhav] fn'"
            ),
        ));
    }
    Ok(TableEntryDecl {
        span: a.span,
        label: a.label,
        guard: a.guard.map(|g| match g {
            GuardRef::Method(s, m) => TableGuard::Tree(s, m),
            GuardRef::Id(s, id) => TableGuard::Id(s, id),
        }),
        autonomy: a.autonomy,
        attenuation_code: a.attenuation_code,
        attenuation: a.attenuation,
        flags: a.flags,
        flags2: a.flags2,
        joining_index: a.joining_index,
        menu_id: a.menu_id,
        advertises: a.advertises,
        index: a.index,
        action: a.action,
    })
}
