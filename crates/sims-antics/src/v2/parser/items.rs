//! The file and its items: `use`, `enum`, `bitflags`, types, receivers and fn parameters.

use super::*;

impl Parser {
    pub(super) fn parse_file(&mut self) -> Result<V2File> {
        let mut uses = Vec::new();
        let mut items = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            let span = self.span();
            let attrs = self.parse_item_attrs()?;
            if self.eat_ident("use") {
                attrs.only(&[], "a 'use' declaration")?;
                uses.push(self.parse_use(span)?);
                continue;
            }
            let is_pub = self.eat_ident("pub");
            if attrs.test.is_some() && self.is_ident("fn") {
                let test = self.parse_test_fn(span, is_pub, &attrs, None)?;
                self.tests.push(test);
                continue;
            }
            if self.is_ident("fn") {
                attrs.only(&["inline"], "a top-level 'fn' (an inline helper)")?;
            } else if self.is_ident("extern") {
                attrs.only(&["bcon"], "a top-level 'extern mod'")?;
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
            } else if self.is_ident("mod") {
                return Err(Error::at(
                    self.span(),
                    "'#[bcon(..)] mod' is only allowed inside an object's 'impl Name' or a 'trait' (use '#[bcon] extern mod' at top level)",
                ));
            } else if attrs.strings.is_some() {
                return Err(Error::at(
                    attrs.strings.as_ref().unwrap().span,
                    "'#[strings(..)] const' is only allowed inside an object's 'impl Name' or a 'trait'",
                ));
            } else if self.is_ident("struct") {
                attrs.only(&["derive"], "a 'struct'")?;
            } else if self.is_ident("enum") {
                attrs.only(&["bitflags", "rel_row"], "an 'enum'")?;
                refuse_bitflags_rel_row(&attrs)?;
            } else if self.is_ident("impl") {
                attrs.only(&["interaction"], "an 'impl' block")?;
            } else {
                attrs.only(&[], "a top-level item")?;
            }
            let (kw, kw_span) = self.expect_ident(
                "top-level item ('use', 'const', 'fn', 'struct', 'impl', 'trait', 'enum', 'extern')",
            )?;
            match kw.as_str() {
                "extern" => {
                    let library = self.parse_extern_library()?;
                    let (what, wspan) = self.expect_ident("'mod' after 'extern'")?;
                    match what.as_str() {
                        "mod" if attrs.bcon_bare.is_some() => {
                            if library.is_some() {
                                return Err(Error::at(wspan, EXTERN_LIBRARY_ON_BCON));
                            }
                            items
                                .push(V2Item::ExternBcon(self.parse_extern_bcon(kw_span, is_pub)?));
                        }
                        "mod" => items.push(V2Item::ExternMod(
                            self.parse_extern_mod(kw_span, is_pub, library)?,
                        )),
                        "bcon" => {
                            return Err(Error::at(wspan, REMOVED_EXTERN_BCON));
                        }
                        other => {
                            return Err(Error::at(
                                wspan,
                                format!("expected 'mod' after 'extern', found '{other}'"),
                            ));
                        }
                    }
                }
                "bcon" => return Err(Error::at(kw_span, REMOVED_BCON)),
                "strings" => return Err(Error::at(kw_span, REMOVED_STRINGS)),
                "sound" => return Err(Error::at(kw_span, REMOVED_SOUND)),
                "slot" => return Err(Error::at(kw_span, REMOVED_SLOT)),
                "param" => return Err(Error::at(kw_span, REMOVED_PARAM)),
                "const" => items.push(V2Item::Const(self.parse_const(kw_span, is_pub)?)),
                "fn" => items.push(V2Item::Fn(self.parse_fn(kw_span, is_pub, false)?)),
                "template" => return Err(Error::at(kw_span, RETIRED_TEMPLATE)),
                "enum" if attrs.bitflags.is_some() => {
                    items.push(V2Item::Bitflags(self.parse_bitflags(kw_span, is_pub)?));
                }
                "enum" => items.push(V2Item::Enum(self.parse_enum(
                    kw_span,
                    is_pub,
                    attrs.rel_row.is_some(),
                )?)),
                "struct" => {
                    if is_pub {
                        return Err(Error::at(
                            span,
                            "an object's 'struct' is not 'pub' (objects are importable by type name)",
                        ));
                    }
                    self.parse_struct(kw_span, &attrs, items.len())?;
                }
                "trait" => items.push(V2Item::Template(self.parse_trait(kw_span, is_pub)?)),
                "bitflags" => return Err(Error::at(kw_span, RETIRED_BITFLAGS)),
                "object" => return Err(Error::at(kw_span, RETIRED_OBJECT)),
                "impl" => {
                    if is_pub {
                        return Err(Error::at(span, "an 'impl' block is not 'pub'"));
                    }
                    self.parse_impl_block(kw_span)?;
                }
                other => {
                    return Err(Error::at(
                        kw_span,
                        format!(
                            "unexpected top-level keyword '{other}' in .antics v2 file \
                             (expected 'use', 'pub', 'const', 'fn', 'struct', 'impl', 'trait', 'enum' or 'extern')"
                        ),
                    ));
                }
            }
        }
        // The v3 items' deferred bodies parse in `finish_v3`: check the tails after them.
        self.finish_v3(&mut items)?;
        if let Some(&span) = self.tails.first() {
            return Err(Error::at(span, super::MISSING_SEMICOLON));
        }
        Ok(V2File {
            uses,
            items,
            tests: std::mem::take(&mut self.tests),
        })
    }

    /// A function body; with `value`, a last expression without `;` is its `return`.
    pub(super) fn parse_fn_body(&mut self, value: bool) -> Result<Vec<V2Stmt>> {
        let mut body = self.parse_block()?;
        if value {
            // Spans are dropped from the tail lists only after the whole body is converted:
            // a statement split per arm of an inline `match` / `if` operand is copied into
            // each arm, so one tail can end several copies.
            let mut used = Vec::new();
            self.tails_to_returns(&mut body, &mut used);
            self.tails.retain(|t| !used.contains(t));
            self.arm_tails.retain(|t| !used.contains(t));
        }
        Ok(body)
    }

    /// Turns the tail expression ending `body` into `return <expr>;`, looking through a final
    /// `if` / `match` statement into each of its branches (`if a > b { a } else { b }`,
    /// `match a { 0 => 1, _ => 2 }`) and into a final `unsafe { ..; value }` block. Each
    /// converted span is pushed to `used`.
    fn tails_to_returns(&self, body: &mut Vec<V2Stmt>, used: &mut Vec<Span>) {
        match body.last_mut() {
            Some(last @ V2Stmt::Expr { .. }) => {
                if let V2Stmt::Expr { span, .. } = last
                    && self.tails.contains(span)
                    && !self.nonfinal_tails.contains(span)
                {
                    used.push(*span);
                    tail_to_return(last);
                }
            }
            Some(
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                },
            ) => {
                self.tails_to_returns(then_body, used);
                self.tails_to_returns(else_body, used);
            }
            // A guard's scope ends its block; an `if let` guard's `else` is the other branch.
            Some(V2Stmt::Guard { init, body, .. }) => {
                self.tails_to_returns(body, used);
                if let GuardInit::TryLock {
                    on_locked: OnLocked::IfLet(else_body),
                    ..
                } = init
                {
                    self.tails_to_returns(else_body, used);
                }
            }
            // `unsafe { ..; value }` ending the body: its last expression is the body's value,
            // as in Rust. `return value;` in its place compiles the same, so the value is read
            // before the block's guards drop.
            Some(V2Stmt::Block {
                body,
                is_unsafe: true,
                ..
            }) => self.tails_to_returns(body, used),
            // A `let` chain with an `else` (`if a && let Some(v) = f() { x } else { y }`): the
            // `then` body ends the innermost link and the `else` body ends the block, each
            // before the chain's `break` if it has one, which a tail's `return` leaves dead.
            Some(V2Stmt::Block {
                label,
                body,
                is_unsafe: false,
                ..
            }) if crate::v2::ast::is_let_chain_label(label) => {
                if body.is_empty() {
                    return;
                }
                let mut else_body = body.split_off(1);
                self.tail_before_break(&mut else_body, label, used);
                body.extend(else_body);
                if let Some(then_body) = let_chain_then_body(&mut body[0]) {
                    self.tail_before_break(then_body, label, used);
                }
            }
            Some(V2Stmt::Match { arms, .. }) => {
                for arm in arms {
                    // A bare arm (`0 => 1,`) is the arm's value.
                    if let [last @ V2Stmt::Expr { .. }] = arm.body.as_mut_slice()
                        && let V2Stmt::Expr { span, .. } = last
                        && self.arm_tails.contains(span)
                        && !self.nonfinal_tails.contains(span)
                    {
                        used.push(*span);
                        tail_to_return(last);
                    } else {
                        self.tails_to_returns(&mut arm.body, used);
                    }
                }
            }
            _ => {}
        }
        // A chain whose arms both end in a tail's `return` now leaves on its own.
        if let Some(last) = body.pop() {
            super::branches::push_stmt(body, last);
        }
    }

    /// [`Self::tails_to_returns`] on an arm of a `let` chain that may end in the chain's
    /// `break 'label;`: the tail before it is converted, and the `break` is kept only if
    /// control still reaches it.
    fn tail_before_break(&self, list: &mut Vec<V2Stmt>, label: &str, used: &mut Vec<Span>) {
        let brk = match list.last() {
            Some(V2Stmt::Break { label: Some(l), .. }) if l == label => list.pop(),
            _ => None,
        };
        self.tails_to_returns(list, used);
        if let Some(brk) = brk
            && !list.iter().any(crate::v2::analysis::flow::stmt_leaves)
        {
            list.push(brk);
        }
    }

    /// The `as alias` after an imported item, if any. The name it binds may not be `self`,
    /// which always names the running object.
    fn parse_use_alias(&mut self, item: &str, item_span: Span) -> Result<Option<String>> {
        let (alias, span) = if self.eat_ident("as") {
            let (alias, span) = self.expect_ident("import alias")?;
            (Some(alias), span)
        } else {
            (None, item_span)
        };
        if alias.as_deref().unwrap_or(item) == "self" {
            return Err(Error::at(
                span,
                "'self' always names the running object and cannot be imported as a name; \
                 choose another alias",
            ));
        }
        Ok(alias)
    }

    fn parse_use(&mut self, span: Span) -> Result<UseDecl> {
        let mut segs = Vec::new();
        let (first, _) = self.expect_ident("module path segment")?;
        segs.push(first);
        let mut items = Vec::new();

        while self.eat(&TokenKind::ColonColon) {
            if self.peek().kind == TokenKind::Star {
                // `use pack::module::*;`: every `pub` item (local items shadow them).
                let star = self.bump().span;
                items.push(UseItem {
                    span: star,
                    name: "*".to_owned(),
                    alias: None,
                });
                break;
            }
            if self.eat(&TokenKind::LBrace) {
                while !self.eat(&TokenKind::RBrace) {
                    let (name, ispan) = self.expect_ident("imported item name")?;
                    let alias = self.parse_use_alias(&name, ispan)?;
                    items.push(UseItem {
                        span: ispan,
                        name,
                        alias,
                    });
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBrace, "'}'")?;
                        break;
                    }
                }
                break;
            }
            let (seg, seg_span) = self.expect_ident("module or item name")?;
            if self.peek().kind == TokenKind::ColonColon {
                segs.push(seg);
            } else {
                let alias = self.parse_use_alias(&seg, seg_span)?;
                items.push(UseItem {
                    span: seg_span,
                    name: seg,
                    alias,
                });
                break;
            }
        }

        self.expect(&TokenKind::Semicolon, "';'")?;
        if segs.len() < 2 || items.is_empty() {
            return Err(Error::at(
                span,
                "use import must specify at least '<pack>::<module>::<Item>'",
            ));
        }
        Ok(UseDecl {
            span,
            module_path: segs,
            items,
        })
    }

    /// Parses an `enum` after its keyword. With `rel_row` (`#[rel_row]`), its variants name
    /// columns of a relationship row: each discriminant is a column, `0..=255`.
    pub(super) fn parse_enum(
        &mut self,
        span: Span,
        is_pub: bool,
        rel_row: bool,
    ) -> Result<EnumDecl> {
        let (name, nspan) = self.expect_ident("enum name")?;
        if crate::v2::ast::is_reserved_type_name(&name)
            && !(self.std_module && crate::v2::ast::is_std_prelude_type_name(&name))
        {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants = Vec::new();
        let mut seen = BTreeSet::new();
        let mut seen_vals = BTreeSet::new();
        let mut next_val: i32 = 0;
        while !self.eat(&TokenKind::RBrace) {
            let (vname, vspan) = self.expect_ident("enum variant name")?;
            if !seen.insert(vname.clone()) {
                return Err(Error::at(
                    vspan,
                    format!("duplicate variant '{vname}' in enum '{name}'"),
                ));
            }
            let value = if self.eat(&TokenKind::Assign) {
                let v = self.expect_i16("enum discriminant")?;
                next_val = i32::from(v) + 1;
                v
            } else {
                let v = i16::try_from(next_val).map_err(|_| {
                    Error::at(
                        vspan,
                        format!("enum '{name}' variant '{vname}' discriminant overflows i16"),
                    )
                })?;
                next_val += 1;
                v
            };
            if rel_row && !(0..=255).contains(&value) {
                return Err(Error::at(
                    vspan,
                    format!(
                        "'#[rel_row]' enum '{name}' variant '{vname}' is column {value}, but a relationship column is 0..=255"
                    ),
                ));
            }
            if !seen_vals.insert(value) {
                return Err(Error::at(
                    vspan,
                    format!("duplicate discriminant value {value} in enum '{name}'"),
                ));
            }
            variants.push(EnumVariant {
                span: vspan,
                name: vname,
                value,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.eat(&TokenKind::Semicolon);
        if variants.is_empty() {
            return Err(Error::at(
                span,
                format!("enum '{name}' must declare at least one variant"),
            ));
        }
        Ok(EnumDecl {
            span,
            is_pub,
            name,
            variants,
            rel_row,
        })
    }

    pub(super) fn parse_bitflags(&mut self, span: Span, is_pub: bool) -> Result<BitflagsDecl> {
        let (name, nspan) = self.expect_ident("bitflags name")?;
        if crate::v2::ast::is_reserved_type_name(&name)
            && !(self.std_module && crate::v2::ast::is_std_prelude_type_name(&name))
        {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut flags = Vec::new();
        let mut seen = BTreeSet::new();
        let mut seen_bits = BTreeSet::new();
        let mut next_bit: u16 = 1;
        while !self.eat(&TokenKind::RBrace) {
            let (fname, fspan) = self.expect_ident("bitflag name")?;
            if fname == "None" {
                return Err(Error::at(
                    fspan,
                    format!("'None' is reserved for the empty bitmask (0) on bitflags '{name}'"),
                ));
            }
            if !seen.insert(fname.clone()) {
                return Err(Error::at(
                    fspan,
                    format!("duplicate flag '{fname}' in bitflags '{name}'"),
                ));
            }
            let bit_u16 = if self.eat(&TokenKind::Assign) {
                let b = self.expect_u16("1-based bitflag index (1..=16)")?;
                next_bit = b.saturating_add(1);
                b
            } else {
                let b = next_bit;
                next_bit = next_bit.saturating_add(1);
                b
            };
            if !(1..=16).contains(&bit_u16) {
                return Err(Error::at(
                    fspan,
                    format!(
                        "bitflags '{name}::{fname}' bit index {bit_u16} must be in 1..=16 \
                         (SimAntics 1-based bit positions)"
                    ),
                ));
            }
            if !seen_bits.insert(bit_u16) {
                return Err(Error::at(
                    fspan,
                    format!("duplicate bit index {bit_u16} in bitflags '{name}'"),
                ));
            }
            flags.push(BitflagVariant {
                span: fspan,
                name: fname,
                bit: bit_u16 as u8,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.eat(&TokenKind::Semicolon);
        if flags.is_empty() {
            return Err(Error::at(
                span,
                format!("bitflags '{name}' must declare at least one flag"),
            ));
        }
        Ok(BitflagsDecl {
            span,
            is_pub,
            name,
            flags,
        })
    }

    /// A zero-slot context parameter `name: &[mut] Type` (v3 Stage 1), when the next tokens
    /// are one: a context name (`me`, `lot`, `world`, `neighborhood`, `advert`), `:` and `&`.
    pub(super) fn try_parse_context_param(&mut self) -> Result<Option<ContextParam>> {
        let TokenKind::Ident(name) = &self.peek().kind else {
            return Ok(None);
        };
        let Some(cap) = Capability::from_param_name(name) else {
            return Ok(None);
        };
        if self.peek_at(1).kind != TokenKind::Colon || self.peek_at(2).kind != TokenKind::Amp {
            return Ok(None);
        }
        let span = self.span();
        self.bump(); // name
        self.bump(); // ':'
        self.bump(); // '&'
        let mutable = self.eat_ident("mut");
        let (ty, tspan) = self.expect_ident("context type")?;
        if Capability::from_type_name(&ty) != Some(cap) {
            let (n, t) = (cap.param_name(), cap.type_name());
            return Err(Error::at(
                tspan,
                format!("'{n}' is the {t} context parameter: write '{n}: &{t}' or '{n}: &mut {t}'"),
            ));
        }
        Ok(Some(ContextParam { span, cap, mutable }))
    }

    /// `&Sim` / `&mut Sim` after a Sim parameter's `:`, consumed.
    pub(super) fn try_parse_sim_ref(&mut self) -> Option<SimAccess> {
        if self.peek().kind != TokenKind::Amp {
            return None;
        }
        let is = |p: &Self, k: usize, w: &str| matches!(&p.peek_at(k).kind, TokenKind::Ident(s) if s == w);
        if is(self, 1, "Sim") {
            self.bump();
            self.bump();
            Some(SimAccess::Ref)
        } else if is(self, 1, "mut") && is(self, 2, "Sim") {
            self.bump();
            self.bump();
            self.bump();
            Some(SimAccess::MutRef)
        } else {
            None
        }
    }

    pub(super) fn parse_type(&mut self) -> Result<V2Type> {
        let span = self.span();
        let after_amp =
            usize::from(matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "mut"));
        if self.peek().kind == TokenKind::Amp
            && let TokenKind::Ident(ty) = &self.peek_at(1 + after_amp).kind
        {
            if ty == "Sim" {
                return Err(Error::at(
                    span,
                    "'&Sim' / '&mut Sim' is only the type of a tree's Sim parameter ('sim: &Sim')",
                ));
            }
            // `&mut Lot` stays a reference to a user type of that name, as in v2; `&Lot` (no
            // `mut`, which v2 never took) can only be a misnamed context.
            if after_amp == 0
                && let Some(cap) = Capability::from_type_name(ty)
            {
                let (n, t) = (cap.param_name(), cap.type_name());
                return Err(Error::at(
                    span,
                    format!(
                        "'&{t}' is the type of a context parameter, which is always named '{n}' ('{n}: &{t}')"
                    ),
                ));
            }
        }
        if self.eat(&TokenKind::Amp) {
            if !self.eat_ident("mut") {
                return Err(Error::at(
                    span,
                    "only mutable references '&mut <type>' are supported",
                ));
            }
            self.enter_nesting(span)?;
            let inner = self.parse_type();
            self.leave_nesting();
            let inner = inner?;
            match inner {
                V2Type::Bool | V2Type::I16 | V2Type::ObjectId | V2Type::Named(_) => {
                    return Ok(V2Type::MutRef(Box::new(inner)));
                }
                other => {
                    return Err(Error::at(
                        span,
                        format!(
                            "cannot take '&mut' of type '{}' (supported: bool, i16, ObjectId, enum, bitflags)",
                            other.display_name()
                        ),
                    ));
                }
            }
        }
        let (name, _nspan) = self.expect_ident("type name")?;
        match name.as_str() {
            "i16" => Ok(V2Type::I16),
            "bool" => Ok(V2Type::Bool),
            "Sim" => Ok(V2Type::Sim),
            "Object" => Ok(V2Type::Object),
            "ObjectId" => Ok(V2Type::ObjectId),
            "Motive" => Ok(V2Type::Motive),
            "Skill" => Ok(V2Type::Skill),
            "Sound" => Ok(V2Type::Sound),
            "Slot" => Ok(V2Type::Slot),
            "Guid" => Ok(V2Type::Guid),
            other => Ok(V2Type::Named(other.to_owned())),
        }
    }

    /// Parses an explicit `&self` or `&mut self` receiver at the start of a parameter list.
    /// Rejects by-value `self` / `mut self` with a crisp diagnostic.
    pub(super) fn parse_self_receiver(&mut self) -> Result<Option<(SelfReceiver, Span)>> {
        if self.peek().kind == TokenKind::Amp {
            let amp_span = self.span();
            let is_mut_self = matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "mut")
                && matches!(&self.peek_at(2).kind, TokenKind::Ident(s) if s == "self");
            let is_ref_self = matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "self");
            if is_mut_self {
                self.bump(); // '&'
                self.bump(); // 'mut'
                self.bump(); // 'self'
                return Ok(Some((SelfReceiver::MutRef, amp_span)));
            }
            if is_ref_self {
                self.bump(); // '&'
                self.bump(); // 'self'
                return Ok(Some((SelfReceiver::Ref, amp_span)));
            }
        }
        if self.is_ident("self")
            && matches!(self.peek_at(1).kind, TokenKind::Comma | TokenKind::RParen)
        {
            return Err(Error::at(
                self.span(),
                "by-value 'self' receiver is not supported: write '&self' or '&mut self'",
            ));
        }
        if self.is_ident("mut")
            && matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "self")
            && matches!(self.peek_at(2).kind, TokenKind::Comma | TokenKind::RParen)
        {
            return Err(Error::at(
                self.span(),
                "by-value 'mut self' receiver is not supported: write '&mut self'",
            ));
        }
        Ok(None)
    }

    pub(super) fn parse_fn_params(
        &mut self,
        allow_defaults: bool,
        allow_receiver: bool,
    ) -> Result<(SelfReceiver, Vec<FnParam>)> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut receiver = SelfReceiver::None;
        let mut params = Vec::new();
        let mut seen_names = BTreeSet::new();
        let mut seen_default = false;
        let mut first = true;
        while !self.eat(&TokenKind::RParen) {
            if let Some((recv, rspan)) = self.parse_self_receiver()? {
                if !first {
                    return Err(Error::at(
                        rspan,
                        format!("'{}' must be the first parameter", recv.as_str()),
                    ));
                }
                if !allow_receiver {
                    return Err(Error::at(
                        rspan,
                        format!(
                            "'{}' receiver is only allowed on methods inside an object's 'impl Name' or a 'trait'",
                            recv.as_str()
                        ),
                    ));
                }
                receiver = recv;
                first = false;
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
                continue;
            }
            first = false;
            let const_span = self.span();
            let is_const = self.eat_ident("const");
            if is_const && !allow_defaults {
                return Err(Error::at(
                    const_span,
                    "functional parameters cannot be 'const' (only inline 'fn' helpers specialize on constant arguments)",
                ));
            }
            if self.is_ident("mut") {
                return Err(Error::at(
                    self.span(),
                    if allow_defaults {
                        "an inline 'fn' helper's parameter cannot be 'mut': it names the caller's operand, so copy it into a 'let' (or take '&mut' to write the caller's place)"
                    } else {
                        "a functional's parameter cannot be 'mut': it has no word of its own to assign"
                    },
                ));
            }
            let (name, span) = self.expect_binding_ident("parameter name")?;
            // `_` names nothing, so it may stand for any number of unused words.
            if name != "_" && !seen_names.insert(name.clone()) {
                return Err(Error::at(
                    span,
                    format!("duplicate parameter name '{name}'"),
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            // An inline helper's Sim is the caller's, and takes the caller's spelling: v3.0
            // writes `sim: &Sim` / `sim: &mut Sim`, v2's by-value `sim: Sim` is retired.
            let ty_span = self.span();
            let ty = if let Some(access) = self.try_parse_sim_ref() {
                // Passing a Sim to a helper counts as changing it (the context check takes the
                // runner as a value to escape), so `&Sim` would promise what nothing checks.
                if access == SimAccess::Ref {
                    return Err(Error::at(
                        ty_span,
                        format!(
                            "an inline 'fn' helper's Sim is '{name}: &mut Sim': its caller passes its Sim on, which counts as changing it"
                        ),
                    ));
                }
                V2Type::Sim
            } else {
                let ty = self.parse_type()?;
                if ty == V2Type::Sim {
                    return Err(Error::at(ty_span, retired_sim_value(&name)));
                }
                ty
            };
            if is_const && !matches!(ty, V2Type::I16 | V2Type::Bool | V2Type::Named(_)) {
                return Err(Error::at(
                    span,
                    format!(
                        "const parameter '{name}' must be i16, bool, or an enum or bitflags type"
                    ),
                ));
            }
            let default = if self.eat(&TokenKind::Assign) {
                if !allow_defaults {
                    return Err(Error::at(
                        span,
                        format!("functional parameter '{name}' cannot have a default value"),
                    ));
                }
                if matches!(ty, V2Type::MutRef(_)) {
                    return Err(Error::at(
                        span,
                        format!("'&mut' parameter '{name}' cannot have a default value"),
                    ));
                }
                seen_default = true;
                Some(self.parse_expr()?)
            } else {
                if seen_default {
                    return Err(Error::at(
                        span,
                        format!(
                            "required parameter '{name}' cannot follow a parameter with a default value"
                        ),
                    ));
                }
                None
            };
            params.push(FnParam {
                span,
                is_const,
                name,
                ty,
                default,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RParen, "')'")?;
                break;
            }
        }
        Ok((receiver, params))
    }
}

/// Refuses `#[rel_row]` beside `#[bitflags]`: a column enum names column numbers, not bits.
pub(super) fn refuse_bitflags_rel_row(attrs: &ItemAttrs) -> Result<()> {
    match (attrs.bitflags, attrs.rel_row) {
        (Some(_), Some(span)) => Err(Error::at(
            span,
            "'#[rel_row]' names relationship columns, so it does not go with '#[bitflags]'",
        )),
        _ => Ok(()),
    }
}

/// The `then` body of the `let` chain nested in `chain`: the body of its innermost link. A
/// chain with an `else` ends that body in a jump (`break` to the chain's block, or the body's
/// own), so no `then` body there is one lone `if`.
fn let_chain_then_body(chain: &mut V2Stmt) -> Option<&mut Vec<V2Stmt>> {
    let (V2Stmt::If { then_body, .. } | V2Stmt::IfLetSome { then_body, .. }) = chain else {
        return None;
    };
    if matches!(
        then_body.as_slice(),
        [V2Stmt::If { .. } | V2Stmt::IfLetSome { .. }]
    ) {
        return let_chain_then_body(&mut then_body[0]);
    }
    Some(then_body)
}
