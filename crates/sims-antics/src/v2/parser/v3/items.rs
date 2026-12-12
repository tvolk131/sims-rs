//! v3 items: `struct`, `impl` blocks, object consts, `Default` bodies and `trait` declarations.

use super::*;

impl Parser {
    /// `struct Name { field: Type, .. }` after `struct`.
    pub(in crate::v2::parser) fn parse_struct(
        &mut self,
        span: Span,
        attrs: &ItemAttrs,
        at: usize,
    ) -> Result<()> {
        let (name, nspan) = self.expect_ident("struct name")?;
        if crate::v2::ast::is_reserved_type_name(&name) {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        if self.v3.structs.iter().any(|s| s.name == name) {
            return Err(Error::at(nspan, format!("duplicate struct '{name}'")));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields: Vec<Field> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let fattrs = self.parse_item_attrs()?;
            fattrs.only(&[], "a struct field")?;
            let (fname, fspan) = self.expect_ident("field name")?;
            if fields.iter().any(|f| f.name == fname) {
                return Err(Error::at(fspan, format!("duplicate field '{fname}'")));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = if self.eat(&TokenKind::LBracket) {
                let tspan = self.span();
                let ok = self.eat_ident("i16") && self.eat(&TokenKind::Semicolon);
                if !ok || !fname.starts_with('_') {
                    return Err(Error::at(
                        tspan,
                        "only a padding field ('_name: [i16; K]') has an array type",
                    ));
                }
                let n = self.expect_u16("padding length")?;
                self.expect(&TokenKind::RBracket, "']'")?;
                if n == 0 {
                    return Err(Error::at(fspan, "a padding field reserves at least 1 slot"));
                }
                FieldTy::Pad(n)
            } else {
                let (tname, tspan) =
                    self.expect_ident("field type ('bool', 'i16', 'ObjectId', enum, or bitflags)")?;
                if fname.starts_with('_') {
                    if tname != "i16" {
                        return Err(Error::at(
                            tspan,
                            "a padding field ('_name') is 'i16' or '[i16; K]'",
                        ));
                    }
                    FieldTy::Pad(1)
                } else if tname == "Mutex" {
                    FieldTy::State(StateType::Mutex(self.parse_mutex_inner(tspan)?))
                } else {
                    FieldTy::State(match tname.as_str() {
                        "bool" => StateType::Bool,
                        "i16" => StateType::I16,
                        "ObjectId" => StateType::ObjectId,
                        other => StateType::Named(other.to_owned()),
                    })
                }
            };
            fields.push(Field {
                span: fspan,
                name: fname,
                ty,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        if let Some(f) = fields.last()
            && matches!(f.ty, FieldTy::Pad(_))
        {
            return Err(Error::at(
                f.span,
                "a padding field reserves slots between fields: it is never the last field",
            ));
        }
        self.v3.structs.push(StructDecl {
            span,
            name,
            derive_default: attrs.derive_default,
            fields,
            at,
        });
        Ok(())
    }

    /// The `<()>` / `<ObjectId>` after a field type `Mutex`.
    fn parse_mutex_inner(&mut self, tspan: Span) -> Result<MutexInner> {
        const WHAT: &str = "a 'Mutex' field is 'Mutex<()>' (held or free) or 'Mutex<ObjectId>' (free, or the holder's ID)";
        if !self.eat(&TokenKind::Lt) {
            return Err(Error::at(tspan, WHAT));
        }
        let inner = if self.eat(&TokenKind::LParen) {
            self.expect(&TokenKind::RParen, "')'")?;
            MutexInner::Unit
        } else if self.eat_ident("ObjectId") {
            MutexInner::ObjectId
        } else {
            return Err(Error::at(self.span(), WHAT));
        };
        if !self.eat(&TokenKind::Gt) {
            return Err(Error::at(self.span(), WHAT));
        }
        Ok(inner)
    }

    /// `impl Name { .. }`, `impl Default for Name { .. }`, `impl Object for Name { .. }` or
    /// `impl Trait for Name { .. }`, after `impl`.
    pub(in crate::v2::parser) fn parse_impl_block(&mut self, span: Span) -> Result<()> {
        // `#[interaction(.., action = ..)]` on the block: entries with a library action.
        let attrs = std::mem::take(&mut self.method_attrs);
        let (first, fspan) = self.expect_ident("type or trait name after 'impl'")?;
        let (kind, target, target_span) = if self.eat_ident("for") {
            let (target, tspan) = self.expect_ident("struct name after 'for'")?;
            let kind = match first.as_str() {
                "Default" => {
                    let values = self.parse_default_body()?;
                    self.v3.defaults.push(DefaultImpl {
                        span,
                        target,
                        target_span: tspan,
                        values,
                    });
                    return Ok(());
                }
                "Object" => ImplKind::Object(None),
                _ => ImplKind::Trait(first, fspan),
            };
            (kind, target, tspan)
        } else {
            if first == "Object" {
                return Err(Error::at(
                    fspan,
                    "a bare 'impl Object { .. }' is not an item: an object's lifecycle hooks go in 'impl Object for Name { .. }'",
                ));
            }
            (ImplKind::Inherent, first, fspan)
        };
        let mut entries = Vec::new();
        for a in attrs {
            let MethodAttr::Interaction(a) = a else {
                return Err(Error::at(
                    span,
                    "an 'impl' block takes only '#[interaction(.., action = ..)]' (a callback entry goes on its tree's '#[bhav] fn')",
                ));
            };
            if !matches!(kind, ImplKind::Inherent) {
                return Err(Error::at(
                    a.span,
                    "an interaction with a library action goes on the object's inherent 'impl Name' block",
                ));
            }
            if a.action.is_none() {
                return Err(Error::at(
                    a.span,
                    "an '#[interaction]' on an 'impl' block names its action ('action = globals::name' or 'action = N'); an entry whose action is a tree of the object goes on that '#[bhav] fn'",
                ));
            }
            entries.push(table_entry(a)?);
        }
        let mut block = ImplBlock {
            span,
            target,
            target_span,
            kind,
            members: Vec::new(),
            entries,
        };
        self.expect(&TokenKind::LBrace, "'{'")?;
        if let ImplKind::Object(name) = &mut block.kind {
            let mut hooks = Vec::new();
            let mut seen_kinds = BTreeSet::new();
            let mut seen = BTreeSet::new();
            while !self.eat(&TokenKind::RBrace) {
                let attrs = self.parse_item_attrs()?;
                if self.is_ident("const") {
                    attrs.only(&[], "an 'impl Object for' const")?;
                    let kspan = self.bump().span;
                    let (key, key_span) = self.expect_ident("associated const name")?;
                    if !seen.insert(key.clone()) {
                        return Err(Error::at(key_span, format!("duplicate const '{key}'")));
                    }
                    self.parse_object_const(kspan, &key, key_span, name, &mut block.members)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                } else if let Some(tspan) = attrs.test {
                    return Err(Error::at(tspan, TEST_PLACE));
                } else if self.is_ident("fn") || self.is_ident("pub") {
                    // The hook parser refuses `pub`: the trait's methods are not.
                    hooks.push(self.parse_lifecycle_hook(&attrs, &mut seen_kinds)?);
                } else {
                    return Err(Error::at(
                        self.span(),
                        "'impl Object for' holds the catalog consts ('const GUID: u32 = ..;') and the lifecycle hooks ('fn init(&mut self) { .. }')",
                    ));
                }
            }
            if !hooks.is_empty() {
                block
                    .members
                    .push(Pending::Member(Box::new(ObjectMember::ImplObject(
                        ImplObjectDecl { span, hooks },
                    ))));
            }
        } else {
            let kind = if matches!(block.kind, ImplKind::Trait(..)) {
                BlockKind::TraitImpl
            } else {
                BlockKind::Impl
            };
            let owner = matches!(block.kind, ImplKind::Inherent).then(|| block.target.clone());
            let outer = std::mem::replace(&mut self.impl_owner, owner);
            let members = self.parse_v3_members(kind);
            self.impl_owner = outer;
            block.members = members?;
        }
        self.v3.impls.push(block);
        Ok(())
    }

    /// An `impl Object` catalog const after its name: `: Type = value;` (the `;` is left).
    /// `NAME` sets `name`; the others push their v2 member to `members`.
    pub(super) fn parse_object_const(
        &mut self,
        kspan: Span,
        key: &str,
        key_span: Span,
        name: &mut Option<String>,
        members: &mut Vec<Pending>,
    ) -> Result<()> {
        let Some(&(_, ty, field)) = OBJECT_CONSTS.iter().find(|(k, _, _)| *k == key) else {
            return Err(Error::at(
                key_span,
                format!(
                    "'{key}' is no 'impl Object' const (expected {})",
                    OBJECT_CONSTS
                        .iter()
                        .map(|(k, _, _)| *k)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        };
        self.expect(&TokenKind::Colon, "':'")?;
        self.expect_type_text(ty, key)?;
        self.expect(&TokenKind::Assign, "'='")?;
        match key {
            "NAME" => *name = Some(self.expect_string("object display name")?.0),
            "VARIANTS" => {
                self.expect(&TokenKind::Amp, "'&'")?;
                self.expect(&TokenKind::LBracket, "'['")?;
                while !self.eat(&TokenKind::RBracket) {
                    let vspan = self.span();
                    if !self.eat_ident("Variant") {
                        return Err(Error::at(vspan, "expected 'Variant { .. }'"));
                    }
                    self.expect(&TokenKind::LBrace, "'{'")?;
                    let mut decl = VariantDecl {
                        span: vspan,
                        name: String::new(),
                        guid: None,
                        price: None,
                        description: None,
                        init: None,
                        main: None,
                    };
                    self.parse_variant_fields(&mut decl, true)?;
                    members.push(Pending::Member(Box::new(ObjectMember::Variant(decl))));
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
            }
            "SOUNDS" => {
                // The FWAV chunks the object carries that no code names (an animation's
                // events play them by name): each a `Sound` with its WAV name, and no
                // constant of its own.
                self.expect(&TokenKind::Amp, "'&'")?;
                self.expect(&TokenKind::LBracket, "'['")?;
                let mut index = 0usize;
                while !self.eat(&TokenKind::RBracket) {
                    let sspan = self.span();
                    let decl = self.parse_sound_rhs(sspan, format!("SOUNDS[{index}]"))?;
                    if decl.wav_name.is_none() {
                        return Err(Error::at(
                            sspan,
                            "a 'SOUNDS' entry names its WAV ('Sound::fwav(N, \"name\")')",
                        ));
                    }
                    index += 1;
                    members.push(Pending::Member(Box::new(ObjectMember::Sound(decl))));
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
            }
            "CATEGORY" if self.is_ident("Category") => {
                self.bump();
                self.expect(&TokenKind::ColonColon, "'::'")?;
                let (v, vspan) = self.expect_ident("category")?;
                let Some(&(_, n)) = CATEGORIES.iter().find(|(c, _)| *c == v) else {
                    return Err(Error::at(
                        vspan,
                        format!(
                            "unknown category 'Category::{v}' (expected {})",
                            CATEGORIES
                                .iter()
                                .map(|(c, _)| *c)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                };
                members.push(Pending::Member(Box::new(ObjectMember::Meta(MetaField {
                    span: kspan,
                    kind: MetaFieldKind::Category(n),
                }))));
            }
            _ => {
                if matches!(key, "GRAPHICS" | "TILES") {
                    self.expect(&TokenKind::Amp, "'&'")?;
                }
                let kind = self.parse_meta_value(field)?;
                members.push(Pending::Member(Box::new(ObjectMember::Meta(MetaField {
                    span: kspan,
                    kind,
                }))));
            }
        }
        Ok(())
    }

    /// The tokens of a type written exactly as `expected` (`&str`, `&[Sprite]`, `u16`).
    fn expect_type_text(&mut self, expected: &str, key: &str) -> Result<()> {
        let span = self.span();
        let mut text = String::new();
        while text.len() < expected.len() {
            match &self.peek().kind {
                TokenKind::Amp => text.push('&'),
                TokenKind::LBracket => text.push('['),
                TokenKind::RBracket => text.push(']'),
                TokenKind::Ident(s) => text.push_str(s),
                _ => break,
            }
            self.bump();
        }
        if text != expected {
            return Err(Error::at(span, format!("'{key}' has type '{expected}'")));
        }
        Ok(())
    }

    /// `{ fn default() -> Self { Self { field: value, .. } } }`.
    fn parse_default_body(&mut self) -> Result<Vec<(Span, String, StateInitValue)>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let span = self.span();
        let ok = self.eat_ident("fn")
            && self.eat_ident("default")
            && self.eat(&TokenKind::LParen)
            && self.eat(&TokenKind::RParen)
            && self.eat(&TokenKind::Arrow)
            && self.eat_ident("Self")
            && self.eat(&TokenKind::LBrace)
            && self.eat_ident("Self")
            && self.eat(&TokenKind::LBrace);
        if !ok {
            return Err(Error::at(
                span,
                "'impl Default' holds 'fn default() -> Self { Self { field: value, .. } }'",
            ));
        }
        let mut values: Vec<(Span, String, StateInitValue)> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("field name")?;
            if values.iter().any(|(_, f, _)| *f == field) {
                return Err(Error::at(fspan, format!("duplicate field '{field}'")));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let value = self_consts(self.parse_state_init_value()?);
            values.push((fspan, field, value));
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing 'fn default'")?;
        self.expect(&TokenKind::RBrace, "'}' closing 'impl Default'")?;
        Ok(values)
    }

    /// `[pub] trait Name: Object { .. }` after `trait`.
    pub(in crate::v2::parser) fn parse_trait(
        &mut self,
        span: Span,
        is_pub: bool,
    ) -> Result<TemplateDecl> {
        let (name, nspan) = self.expect_ident("trait name")?;
        if crate::v2::ast::is_reserved_type_name(&name) {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        let sspan = self.span();
        if !(self.eat(&TokenKind::Colon) && self.eat_ident("Object")) {
            return Err(Error::at(
                sspan,
                format!("an object trait extends 'Object': 'trait {name}: Object {{ .. }}'"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let pending = self.parse_v3_members(BlockKind::Trait)?;
        let members = self.resolve_pending(vec![pending], &name)?;
        Ok(TemplateDecl {
            span,
            is_pub,
            name,
            members,
        })
    }
}
