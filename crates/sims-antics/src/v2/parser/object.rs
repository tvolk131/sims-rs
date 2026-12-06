//! Object members, `impl` object blocks, variants and object constants.

use super::*;

impl Parser {
    pub(super) fn parse_object_members(&mut self) -> Result<Vec<ObjectMember>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut members = Vec::new();
        let mut seen_impl_object = false;
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            self.parse_object_member(&attrs, &mut members, &mut seen_impl_object, false)?;
        }
        Ok(members)
    }

    /// One member of an `object` or `template` body (or, with `v3`, of a v3.0 `impl` or
    /// `trait` block, which takes no `state`, meta field, `impl Object`, `interaction`,
    /// `functional`, `multi_tile` or `variant` member: those are struct fields, associated
    /// consts of `impl Object for`, and attributes on methods), after its attributes.
    pub(super) fn parse_object_member(
        &mut self,
        attrs: &ItemAttrs,
        members: &mut Vec<ObjectMember>,
        seen_impl_object: &mut bool,
        v3: bool,
    ) -> Result<()> {
        {
            let span = self.span();
            let pub_span = self.span();
            let is_pub = self.eat_ident("pub");
            let (kw, kw_span) = self.expect_ident("object or template member")?;
            let pinned_id = attrs.id.map(|(_, id)| id);
            let pinned_guard_id = attrs.guard_id.map(|(_, id)| id);
            if v3 {
                let moved = match kw.as_str() {
                    "state" => Some("a field of the object's 'struct'"),
                    "impl" => Some("a top-level 'impl Object for Name { .. }' block"),
                    "interaction" => {
                        Some("an '#[interaction(\"Label\", ..)]' attribute on a method")
                    }
                    "functional" => Some("a '#[functional(kind, ..)]' attribute on a method"),
                    "multi_tile" | "variant" => Some(
                        "an associated const of 'impl Object for Name' ('MASTER_ID', 'TILES', 'VARIANTS')",
                    ),
                    meta if is_meta_field_name(meta) => Some(
                        "an associated const of 'impl Object for Name' ('const GUID: u32 = ..;')",
                    ),
                    _ => None,
                };
                if let Some(instead) = moved {
                    return Err(Error::at(
                        kw_span,
                        format!(
                            "'{kw}' is not a member of a v3 'impl' or 'trait' block: write {instead}"
                        ),
                    ));
                }
            }
            match kw.as_str() {
                "enum" => attrs.only(&["bitflags"], "an 'enum'")?,
                "init" | "main" | "load" | "reset" | "cleanup" => {
                    let target_fn = if kw == "main" { "run" } else { kw.as_str() };
                    return Err(Error::at(
                        kw_span,
                        format!(
                            "standalone '{kw} {{ ... }}' was removed: move it into 'impl Object {{ fn {target_fn}(&mut self) {{ ... }} }}'"
                        ),
                    ));
                }
                "impl" => {
                    if let Some((_, aspan)) = attrs.present.first() {
                        return Err(Error::at(
                            *aspan,
                            "attributes go on each 'fn' inside 'impl Object { ... }', not on 'impl Object' itself",
                        ));
                    }
                }
                "functional" | "interaction" => {
                    attrs.only(&["id", "guard_id"], &format!("'{kw}'"))?;
                }
                "fn" => {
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
                    } else {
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
                    }
                }
                "state" => attrs.only(&["slot"], "a 'state' field")?,
                "const" => {
                    if attrs.strings.is_some() {
                        attrs.only(&["strings", "mac_resource"], "a '#[strings]' const")?;
                    } else if let Some(mspan) = attrs.mac_resource {
                        return Err(Error::at(
                            mspan,
                            "'#[mac_resource]' is only allowed on a '#[strings(..)] const' declaration",
                        ));
                    } else {
                        attrs.only(&[], "'const'")?;
                    }
                }
                "mod" => {
                    attrs.only(&["bcon"], "a local BCON 'mod'")?;
                    if attrs.bcon_table.is_none() {
                        return Err(Error::at(
                            attrs
                                .bcon_bare
                                .or(attrs.address.map(|(s, _)| s))
                                .unwrap_or(kw_span),
                            "a local BCON 'mod' requires '#[bcon(id = N[, label = \"...\"])]'",
                        ));
                    }
                }
                "extern" => {
                    attrs.only(&["bcon"], "an 'extern mod'")?;
                    if let Some(bt) = &attrs.bcon_table {
                        return Err(Error::at(
                            bt.span,
                            "use bare '#[bcon]' (without arguments) on 'extern mod'",
                        ));
                    }
                    if let Some((aspan, _)) = attrs.address {
                        return Err(Error::at(
                            aspan,
                            "use bare '#[bcon]' (without arguments) on 'extern mod'",
                        ));
                    }
                }
                "bcon" => return Err(Error::at(kw_span, REMOVED_BCON)),
                "strings" => return Err(Error::at(kw_span, REMOVED_STRINGS)),
                "sound" => return Err(Error::at(kw_span, REMOVED_SOUND)),
                "slot" => return Err(Error::at(kw_span, REMOVED_SLOT)),
                "param" => return Err(Error::at(kw_span, REMOVED_PARAM)),
                "tree" => {
                    return Err(Error::at(
                        kw_span,
                        "the 'tree' keyword was removed: a standalone BHAV is '#[bhav] fn name(..) { .. }' \
                         (label, id and header go in the attribute: '#[bhav(id = N, label = \"Name\")]')",
                    ));
                }
                _ => attrs.only(&[], &format!("'{kw}'"))?,
            }

            if is_pub {
                let allowed_pub = matches!(kw.as_str(), "fn" if attrs.bhav.is_none())
                    || (kw == "mod" && attrs.bcon_table.is_some())
                    || (kw == "extern" && attrs.bcon_bare.is_some())
                    || (kw == "const" && attrs.strings.is_some());
                if !allowed_pub {
                    return Err(Error::at(
                        pub_span,
                        "only 'fn', '#[bcon(..)] mod', '#[bcon] extern mod', or '#[strings(..)] const' inside objects/templates can follow 'pub'",
                    ));
                }
            }

            match kw.as_str() {
                "const" if let Some(sattr) = &attrs.strings => {
                    members.push(ObjectMember::Strings(self.parse_strings_decl(
                        kw_span,
                        sattr,
                        attrs.mac_resource,
                    )?));
                }
                "const" => {
                    members.push(self.parse_object_const_member(kw_span)?);
                }
                "state" => {
                    if self.peek().kind == TokenKind::LBrace {
                        return Err(Error::at(
                            kw_span,
                            "nested 'state { ... }' blocks are not allowed in .antics v2; \
                             declare flat top-level 'state name: bool = false;' items instead",
                        ));
                    }
                    members.push(ObjectMember::State(
                        self.parse_state_decl(kw_span, attrs.slot)?,
                    ));
                }
                "enum" if attrs.bitflags.is_some() => {
                    members.push(ObjectMember::Bitflags(self.parse_bitflags(kw_span, false)?));
                }
                "enum" => {
                    members.push(ObjectMember::Enum(self.parse_enum(kw_span, false)?));
                }
                "bitflags" => {
                    members.push(ObjectMember::Bitflags(self.parse_bitflags(kw_span, false)?));
                }
                "impl" => {
                    if *seen_impl_object {
                        return Err(Error::at(
                            kw_span,
                            "duplicate 'impl Object' block: place all lifecycle hooks ('init', 'run', 'load', 'reset', 'cleanup') inside a single 'impl Object { ... }' block",
                        ));
                    }
                    *seen_impl_object = true;
                    members.push(ObjectMember::ImplObject(
                        self.parse_impl_object_block(kw_span)?,
                    ));
                }
                "functional" => {
                    members.push(ObjectMember::Functional(self.parse_functional_decl(
                        kw_span,
                        pinned_id,
                        pinned_guard_id,
                    )?));
                }
                "interaction" => {
                    members.push(ObjectMember::Interaction(self.parse_interaction_decl(
                        kw_span,
                        pinned_id,
                        pinned_guard_id,
                    )?));
                }
                "fn" if attrs.bhav.is_some() => {
                    // Taken before the body, whose own attributes would replace them.
                    let (entries, callbacks) = self.take_table_entries()?;
                    let mut tree = self.parse_bhav_fn(kw_span, attrs)?;
                    if let Some(span) = attrs.inherit {
                        if tree.sim_binding.is_some() {
                            return Err(Error::at(
                                span,
                                "'context = inherit' cannot declare a Sim parameter",
                            ));
                        }
                        tree.inherit_context = true;
                    }
                    tree.interactions = entries;
                    tree.callbacks = callbacks;
                    members.push(ObjectMember::Tree(tree));
                }
                "fn" => {
                    members.push(ObjectMember::Fn(self.parse_fn(kw_span, is_pub, true)?));
                }
                "mod" => {
                    let battr = attrs.bcon_table.as_ref().expect("checked above");
                    members.push(ObjectMember::Bcon(self.parse_bcon_table(kw_span, battr)?));
                }
                "extern" => {
                    let library = self.parse_extern_library()?;
                    let (what, wspan) = self.expect_ident("'mod' after 'extern'")?;
                    match what.as_str() {
                        "mod" if attrs.bcon_bare.is_some() => {
                            if library.is_some() {
                                return Err(Error::at(wspan, EXTERN_LIBRARY_ON_BCON));
                            }
                            members.push(ObjectMember::ExternBcon(
                                self.parse_extern_bcon(kw_span, is_pub)?,
                            ));
                        }
                        "mod" => members.push(ObjectMember::ExternMod(
                            self.parse_extern_mod(kw_span, false, library)?,
                        )),
                        "bcon" => return Err(Error::at(wspan, REMOVED_EXTERN_BCON)),
                        other => {
                            return Err(Error::at(
                                wspan,
                                format!("expected 'mod' after 'extern', found '{other}'"),
                            ));
                        }
                    }
                }
                "multi_tile" => {
                    self.parse_multi_tile_block(kw_span, members)?;
                }
                "variant" if matches!(self.peek().kind, TokenKind::Str(_)) => {
                    members.push(ObjectMember::Variant(self.parse_variant_decl(kw_span)?));
                }
                meta_key if is_meta_field_name(meta_key) => {
                    members.push(ObjectMember::Meta(
                        self.parse_meta_field(meta_key, kw_span)?,
                    ));
                }
                other => {
                    if matches!(self.peek().kind, TokenKind::Colon | TokenKind::Assign) {
                        return Err(Error::at(
                            kw_span,
                            format!(
                                "bare template parameter binding '{other}: ...' was removed: override template constants with 'const {other} = ...;' (or 'const {other}: i16 = ...;' / 'const {other}: bool = ...;')"
                            ),
                        ));
                    }
                    return Err(Error::at(
                        span,
                        format!("unexpected member '{other}' in object or template body"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Parses the built-in `impl Object { fn init(&mut self) { ... } fn run(&mut self) { ... } ... }` block.
    fn parse_impl_object_block(&mut self, impl_span: Span) -> Result<ImplObjectDecl> {
        let (target, tspan) = self.expect_ident("'Object' after 'impl'")?;
        if target != "Object" {
            return Err(Error::at(
                tspan,
                format!(
                    "only the built-in 'impl Object {{ ... }}' lifecycle block is supported in .antics v2, found 'impl {target}'"
                ),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{' after 'impl Object'")?;
        let mut hooks = Vec::new();
        let mut seen_kinds = BTreeSet::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            hooks.push(self.parse_lifecycle_hook(&attrs, &mut seen_kinds)?);
        }
        Ok(ImplObjectDecl {
            span: impl_span,
            hooks,
        })
    }

    /// One lifecycle hook `fn init|run|load|reset|cleanup(&mut self[, contexts]) [-> bool] {..}`
    /// after its attributes, at its `fn`.
    pub(super) fn parse_lifecycle_hook(
        &mut self,
        attrs: &ItemAttrs,
        seen_kinds: &mut BTreeSet<LifecycleKind>,
    ) -> Result<LifecycleBlock> {
        {
            if self.is_ident("pub") {
                return Err(Error::at(
                    self.span(),
                    "lifecycle hooks inside 'impl Object' cannot be 'pub'",
                ));
            }
            let (kw, kw_span) = self.expect_ident("'fn' inside 'impl Object'")?;
            if kw != "fn" {
                return Err(Error::at(
                    kw_span,
                    format!(
                        "expected 'fn' lifecycle hook inside 'impl Object {{ ... }}', found '{kw}'"
                    ),
                ));
            }
            let (name, nspan) = self
                .expect_ident("lifecycle hook name ('init', 'run', 'load', 'reset', 'cleanup')")?;
            if name == "main" {
                return Err(Error::at(
                    nspan,
                    "'fn main' inside 'impl Object' was renamed to 'fn run': write 'fn run(&mut self) { ... }'",
                ));
            }
            let kind = match name.as_str() {
                "init" => LifecycleKind::Init,
                "run" => LifecycleKind::Run,
                "load" => LifecycleKind::Load,
                "reset" => LifecycleKind::Reset,
                "cleanup" => LifecycleKind::Cleanup,
                other => {
                    return Err(Error::at(
                        nspan,
                        format!(
                            "unknown lifecycle hook '{other}' in 'impl Object' (expected 'init', 'run', 'load', 'reset', or 'cleanup'; define helper methods directly inside the object or template body)"
                        ),
                    ));
                }
            };
            if !seen_kinds.insert(kind) {
                return Err(Error::at(
                    nspan,
                    format!("duplicate lifecycle hook '{name}' in 'impl Object'"),
                ));
            }
            let what = format!("'fn {name}' in 'impl Object'");
            attrs.only(&["id", "frame", "bhav"], &what)?;
            if let Some(span) = attrs
                .inherit
                .or(attrs.ret_temp.map(|(s, _)| s))
                .or(attrs.ret_tuple_temps.as_ref().map(|(s, _)| *s))
            {
                return Err(Error::at(
                    span,
                    format!(
                        "{what} takes only the BHAV id, label and header fields ('#[bhav(id = N, label = \"..\", locals = L, ..)]')"
                    ),
                ));
            }
            let params_span = self.span();
            self.expect(&TokenKind::LParen, "'('")?;
            let receiver = match self.parse_self_receiver()? {
                Some((recv, _)) => recv,
                None => {
                    return Err(Error::at(
                        params_span,
                        format!(
                            "lifecycle hook '{name}' inside 'impl Object' requires an explicit receiver: write 'fn {name}(&mut self) {{ ... }}' or 'fn {name}(&self) {{ ... }}'"
                        ),
                    ));
                }
            };
            let mut ctx = ContextSig::default();
            while self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                let Some(cp) = self.try_parse_context_param()? else {
                    return Err(Error::at(
                        self.span(),
                        format!(
                            "lifecycle hook '{name}' takes only '&self' or '&mut self' and context parameters ('lot: &Lot', 'world: &mut World', ..)"
                        ),
                    ));
                };
                if cp.cap == Capability::Actor {
                    return Err(Error::at(
                        cp.span,
                        format!("lifecycle hook '{name}' runs as its object, so it takes no 'me'"),
                    ));
                }
                if ctx.get(cp.cap).is_some() {
                    return Err(Error::at(
                        cp.span,
                        format!("duplicate context parameter '{}'", cp.cap.param_name()),
                    ));
                }
                ctx.contexts.push(cp);
            }
            if !self.eat(&TokenKind::RParen) {
                return Err(Error::at(
                    self.span(),
                    format!("lifecycle hook '{name}' takes only '&self' or '&mut self'"),
                ));
            }
            let returns_bool = if self.eat(&TokenKind::Arrow) {
                let ret_span = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::Bool {
                    return Err(Error::at(
                        ret_span,
                        format!(
                            "lifecycle hook '{name}' can only return 'bool' (found '{}')",
                            ty.display_name()
                        ),
                    ));
                }
                true
            } else {
                false
            };
            let pinned_id = attrs.id.map(|(_, id)| id);
            self.bound_vars.clear();
            // `#[bhav(label = "..")]` names the hook's tree: it rides in the frame, which one
            // block of a composed hook may carry.
            let mut header = attrs.frame.clone();
            if let Some((span, label)) = &attrs.label {
                header
                    .get_or_insert(TreeFrame {
                        span: *span,
                        ..TreeFrame::default()
                    })
                    .label = Some(label.clone());
            }
            let (body, frame) = self.parse_tree_body(header, |p| p.parse_fn_body(returns_bool))?;
            Ok(LifecycleBlock {
                span: kw_span,
                kind,
                receiver,
                ctx,
                returns_bool,
                pinned_id,
                frame,
                body,
            })
        }
    }

    /// `variant "Name" { guid: ..., price: ..., init: name, main: name, description: "..." }`
    fn parse_variant_decl(&mut self, span: Span) -> Result<VariantDecl> {
        let (name, _) = self.expect_string("variant catalog name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut decl = VariantDecl {
            span,
            name,
            guid: None,
            price: None,
            description: None,
            init: None,
            main: None,
        };
        self.parse_variant_fields(&mut decl, false)?;
        self.eat_member_terminator();
        Ok(decl)
    }

    /// A variant's fields up to its closing `}`; with `named`, the first is `name: ".."`
    /// (`Variant { name: "..", guid: .., .. }` in `VARIANTS`).
    pub(super) fn parse_variant_fields(
        &mut self,
        decl: &mut VariantDecl,
        named: bool,
    ) -> Result<()> {
        if named {
            let (key, kspan) = self.expect_ident("'name'")?;
            if key != "name" {
                return Err(Error::at(
                    kspan,
                    "a 'Variant { .. }' starts with its catalog name: 'name: \"..\"'",
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            decl.name = self.expect_string("variant catalog name")?.0;
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                return Ok(());
            }
        }
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("variant field")?;
            self.expect(&TokenKind::Colon, "':'")?;
            let dup = match key.as_str() {
                "guid" => decl
                    .guid
                    .replace((kspan, self.parse_guid_value("variant guid")?))
                    .is_some(),
                "price" => {
                    let (v, vspan) = self.parse_signed_int("variant price")?;
                    decl.price.replace((vspan, v)).is_some()
                }
                "description" => decl
                    .description
                    .replace(self.expect_string("variant description")?.0)
                    .is_some(),
                "init" | "main" => {
                    let (ident, ispan) = self.expect_ident("standalone #[bhav] fn name")?;
                    let slot = if key == "init" {
                        &mut decl.init
                    } else {
                        &mut decl.main
                    };
                    slot.replace((ispan, ident)).is_some()
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!(
                            "unknown variant field '{other}' (expected guid, price, description, init, or main)"
                        ),
                    ));
                }
            };
            if dup {
                return Err(Error::at(kspan, format!("duplicate variant field '{key}'")));
            }
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        Ok(())
    }

    pub(super) fn eat_member_terminator(&mut self) {
        let _ = self.eat(&TokenKind::Semicolon) || self.eat(&TokenKind::Comma);
    }

    /// Parses an object/template `const` member (excluding `#[strings(...)] const`, which is
    /// dispatched separately):
    /// - `const NAME: Sound = Sound::preset(...) | Sound::fwav(...);`
    /// - `const NAME: Slot = Slot::routing(...) | Slot::container(...) | Slot { ... };`
    /// - `const NAME: i16 [= val];` / `const NAME: bool [= val];`
    /// - `const NAME = true | false;` (untyped bool template constant override)
    /// - `const NAME = <int>;` (compile-time integer constant or untyped i16 template override)
    fn parse_object_const_member(&mut self, span: Span) -> Result<ObjectMember> {
        let (name, name_span) = self.expect_ident("constant name")?;
        if name == "self" {
            return Err(Error::at(
                name_span,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        if self.eat(&TokenKind::Colon) {
            let (ty_name, ty_span) =
                self.expect_ident("constant type ('i16', 'bool', 'Sound', or 'Slot')")?;
            match ty_name.as_str() {
                "Sound" => {
                    if !self.eat(&TokenKind::Assign) {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "sound constant '{name}' requires an initializer ('= Sound::preset(...)' or '= Sound::fwav(...)')"
                            ),
                        ));
                    }
                    let decl = self.parse_sound_rhs(span, name)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Sound(decl));
                }
                "Slot" => {
                    if !self.eat(&TokenKind::Assign) {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "slot constant '{name}' requires an initializer ('= Slot::routing(...)', '= Slot::container(...)', or '= Slot {{ ... }}')"
                            ),
                        ));
                    }
                    let decl = self.parse_slot_rhs(span, name)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Slot(decl));
                }
                "i16" | "bool" => {
                    if name == "stack_obj" {
                        return Err(Error::at(
                            name_span,
                            "'stack_obj' is the frame's stack object and cannot name a constant",
                        ));
                    }
                    let ty = if ty_name == "i16" {
                        ParamType::I16
                    } else {
                        ParamType::Bool
                    };
                    self.item_consts.insert(
                        name.clone(),
                        if ty == ParamType::I16 { "i16" } else { "bool" },
                    );
                    let default = if self.eat(&TokenKind::Assign) {
                        let val = self.parse_param_value()?;
                        match (ty, val) {
                            (ParamType::I16, ParamValue::I16(_))
                            | (ParamType::Bool, ParamValue::Bool(_)) => {}
                            (ParamType::I16, ParamValue::Bool(_)) => {
                                return Err(Error::at(
                                    span,
                                    format!(
                                        "const '{name}' declared as i16 cannot have a bool value"
                                    ),
                                ));
                            }
                            (ParamType::Bool, ParamValue::I16(_)) => {
                                return Err(Error::at(
                                    span,
                                    format!(
                                        "const '{name}' declared as bool cannot have an integer value"
                                    ),
                                ));
                            }
                        }
                        Some(val)
                    } else {
                        None
                    };
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Param(ParamDecl {
                        span,
                        name,
                        ty,
                        default,
                    }));
                }
                other => {
                    return Err(Error::at(
                        ty_span,
                        format!(
                            "const '{name}' has unsupported type '{other}' (expected 'i16', 'bool', 'Sound', or 'Slot')"
                        ),
                    ));
                }
            }
        }
        self.expect(&TokenKind::Assign, "'=' or ':'")?;
        if self.is_ident("Sound") {
            return Err(Error::at(
                self.span(),
                format!(
                    "sound constant '{name}' requires type annotation ': Sound' ('const {name}: Sound = Sound::...;')"
                ),
            ));
        }
        if self.is_ident("Slot") {
            return Err(Error::at(
                self.span(),
                format!(
                    "slot constant '{name}' requires type annotation ': Slot' ('const {name}: Slot = Slot::...;')"
                ),
            ));
        }
        if self.is_ident("true") || self.is_ident("false") {
            if name == "stack_obj" {
                return Err(Error::at(
                    name_span,
                    "'stack_obj' is the frame's stack object and cannot name a constant",
                ));
            }
            let b = self.is_ident("true");
            self.bump();
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(ObjectMember::ParamAssign(ParamAssignDecl {
                span,
                name,
                value: ParamValue::Bool(b),
            }));
        }
        let (value, vspan) = self.parse_signed_int("constant value")?;
        if !(i64::from(i16::MIN)..=i64::from(u32::MAX)).contains(&value) {
            return Err(Error::at(
                vspan,
                format!("constant {value} must be an i16 or a 32-bit GUID"),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        self.item_consts.insert(name.clone(), "i16");
        Ok(ObjectMember::Const(ConstDecl {
            span,
            is_pub: false,
            name,
            value,
        }))
    }

    fn parse_param_value(&mut self) -> Result<ParamValue> {
        let span = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(ParamValue::Bool(true))
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(ParamValue::Bool(false))
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                let v = self.expect_i16("i16 parameter value")?;
                Ok(ParamValue::I16(v))
            }
            other => Err(Error::at(
                span,
                format!("expected i16 or bool parameter value, found {other:?}"),
            )),
        }
    }
}
