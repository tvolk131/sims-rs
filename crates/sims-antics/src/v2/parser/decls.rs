//! Fns, ABI parameters and returns, `extern` libraries and modules, `bcon` tables, `#[bhav]` fns,
//! constants, templates and objects.

use super::*;

impl Parser {
    pub(super) fn parse_fn(
        &mut self,
        span: Span,
        is_pub: bool,
        allow_receiver: bool,
    ) -> Result<FnDecl> {
        self.bound_vars.clear();
        let (name, _) = self.expect_ident("function name")?;
        let (receiver, params) = self.parse_fn_params(true, allow_receiver)?;
        let return_type = if self.eat(&TokenKind::Arrow) {
            // `-> Option<T>`: a helper that returns `Some(value)` or `None` (v3.3 Wave 7A-1).
            if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Option")
                && self.peek_at(1).kind == TokenKind::Lt
            {
                let at = self.span();
                self.bump();
                self.bump();
                if self.peek().kind == TokenKind::LParen {
                    return Err(Error::at(
                        at,
                        "a helper cannot return an 'Option' tuple: return 'Option<T>' of one value, or make it a '#[bhav] fn' with '#[ret(temp = [..])]'",
                    ));
                }
                let inner = self.parse_type()?;
                self.expect(&TokenKind::Gt, "'>'")?;
                Some(V2Type::Option(Box::new(inner)))
            } else {
                Some(self.parse_type()?)
            }
        } else {
            None
        };
        let body = self.parse_fn_body(return_type.is_some())?;
        Ok(FnDecl {
            span,
            is_pub,
            name,
            receiver,
            params,
            return_type,
            body,
        })
    }

    /// Parses a BHAV-call ABI parameter list `([&self | &mut self,] [sim: Sim,] a: i16, #[temp(1)] b: i16, ...)`.
    /// When `allow_sim` is set, a leading `name: Sim` (after any `&self` / `&mut self` receiver)
    /// binds the Sim-on-object context.
    fn parse_abi_params(
        &mut self,
        what: &str,
        allow_sim: bool,
        allow_receiver: bool,
    ) -> Result<(SelfReceiver, Option<String>, ContextSig, Vec<AbiParam>)> {
        // Only a tree with a body (`allow_sim`) has parameter words of its own to assign.
        let allow_mut = allow_sim;
        self.expect(&TokenKind::LParen, "'('")?;
        let mut receiver = SelfReceiver::None;
        let mut sim_binding = None;
        let mut ctx = ContextSig::default();
        let mut params: Vec<AbiParam> = Vec::new();
        let mut seen_names = BTreeSet::new();
        let mut seen_temps: BTreeSet<u8> = BTreeSet::new();
        let mut seen_stack_obj = false;
        let mut at_start = true;
        let mut first_non_recv = true;
        while !self.eat(&TokenKind::RParen) {
            if let Some((recv, rspan)) = self.parse_self_receiver()? {
                if !at_start {
                    return Err(Error::at(
                        rspan,
                        format!("'{}' must be the first parameter of {what}", recv.as_str()),
                    ));
                }
                if !allow_receiver {
                    return Err(Error::at(
                        rspan,
                        format!("{what} cannot take '{}'", recv.as_str()),
                    ));
                }
                receiver = recv;
                at_start = false;
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
                continue;
            }
            at_start = false;
            if let Some(cp) = self.try_parse_context_param()? {
                let (n, ty) = (cp.cap.param_name(), cp.cap.type_name());
                if !params.is_empty() {
                    return Err(Error::at(
                        cp.span,
                        format!(
                            "context parameter '{n}: &{ty}' must come before the value parameters of {what}"
                        ),
                    ));
                }
                if ctx.get(cp.cap).is_some() || !seen_names.insert(n.to_owned()) {
                    return Err(Error::at(
                        cp.span,
                        format!("duplicate context parameter '{n}'"),
                    ));
                }
                if cp.cap == Capability::Actor && !ctx.contexts.is_empty() {
                    return Err(Error::at(
                        cp.span,
                        format!("'me: &{ty}' must be the first parameter of {what}"),
                    ));
                }
                if cp.cap == Capability::Actor
                    && (receiver != SelfReceiver::None || sim_binding.is_some())
                {
                    return Err(Error::at(
                        cp.span,
                        format!(
                            "'me: &{ty}' runs {what} as its caller's runner (it replaces 'context = inherit'), so it takes no receiver or Sim parameter"
                        ),
                    ));
                }
                ctx.contexts.push(cp);
                first_non_recv = false;
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
                continue;
            }
            let attrs = self.parse_item_attrs()?;
            let mut_span = self.span();
            let is_mut = self.eat_ident("mut");
            let (name, span) = self.expect_binding_ident("parameter name")?;
            attrs.only(&["temp", "stack_obj"], &format!("parameter '{name}'"))?;
            if is_mut && !allow_mut {
                return Err(Error::at(
                    mut_span,
                    format!(
                        "{what} has no body, so its parameter '{name}' cannot be 'mut' (a 'mut' parameter is the callee's own copy of the argument)"
                    ),
                ));
            }
            // `_` names nothing, so it may stand for any number of unused words.
            if name != "_" && !seen_names.insert(name.clone()) {
                return Err(Error::at(
                    span,
                    format!("duplicate parameter name '{name}'"),
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let sim_ref = self.try_parse_sim_ref();
            let ty = match sim_ref {
                Some(_) => V2Type::Sim,
                None => self.parse_type()?,
            };
            if is_mut && matches!(ty, V2Type::Sim | V2Type::MutRef(_)) {
                return Err(Error::at(
                    mut_span,
                    format!(
                        "parameter '{name}: {}' cannot be 'mut': only a value parameter has a word of its own to assign",
                        ty.display_name()
                    ),
                ));
            }
            if ty == V2Type::Sim {
                if let Some(sspan) = attrs.stack_obj {
                    return Err(Error::at(
                        sspan,
                        format!(
                            "'{name}: Sim' selects the frame context and takes no '#[stack_obj]' (the stack object is an 'Object': '#[stack_obj] o: Object')"
                        ),
                    ));
                }
                if let Some((tspan, _)) = attrs.temp {
                    return Err(Error::at(
                        tspan,
                        format!(
                            "'{name}: Sim' selects the frame context and takes no '#[temp(N)]'"
                        ),
                    ));
                }
                if !(allow_sim && first_non_recv) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'{name}: Sim' is only allowed as the first parameter (after '&self' / '&mut self') of a '#[bhav] fn' (it selects the Sim-on-object context)"
                        ),
                    ));
                }
                if sim_ref.is_none() && !crate::v2::lift_syntax_allowed() {
                    return Err(Error::at(span, retired_sim_value(&name)));
                }
                ctx.sim_access = sim_ref.unwrap_or_default();
                sim_binding = Some(name);
            } else {
                let slot = if let Some(sspan) = attrs.stack_obj {
                    // `mut` makes it a mutable cursor handle: the body may assign it
                    // (`o = E;`) or step it (`SetToNext::..step(&mut o)`) (`v2::cursor`).
                    if attrs.temp.is_some() || ty != V2Type::Object {
                        return Err(Error::at(
                            sspan,
                            format!(
                                "'#[stack_obj]' parameter '{name}' is written '#[stack_obj] {name}: Object' (the object the caller's cursor holds; no '#[temp(N)]'), or '#[stack_obj] mut {name}: Object' to assign or step it"
                            ),
                        ));
                    }
                    if std::mem::replace(&mut seen_stack_obj, true) {
                        return Err(Error::at(
                            sspan,
                            format!("{what} takes at most one '#[stack_obj]' parameter"),
                        ));
                    }
                    AbiParamSlot::StackObj
                } else if let Some((_, t)) = attrs.temp {
                    if !seen_temps.insert(t) {
                        return Err(Error::at(
                            span,
                            format!(
                                "duplicate '#[temp({t})]' binding for parameter '{name}' in {what}"
                            ),
                        ));
                    }
                    AbiParamSlot::Temp(t)
                } else {
                    AbiParamSlot::Positional
                };
                if self.peek().kind == TokenKind::Assign {
                    return Err(Error::at(
                        span,
                        format!("{what} parameter '{name}' cannot have a default value"),
                    ));
                }
                params.push(AbiParam {
                    span,
                    name,
                    ty,
                    slot,
                    is_mut,
                });
            }
            first_non_recv = false;
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RParen, "')'")?;
                break;
            }
        }
        Ok((receiver, sim_binding, ctx, params))
    }

    /// Parses an optional `-> bool | -> Result | -> T | -> Result<T> | -> Option<T>` ABI. A value
    /// result (`-> T`, `-> Result<T>`, `-> Option<T>`) names the temporary the callee leaves it in with `ret_temp`
    /// (`#[ret(temp = N)]` or `#[bhav(ret_temp = N)]`).
    fn parse_return_abi(&mut self, what: &str, attrs: &ItemAttrs) -> Result<ReturnAbi> {
        if let Some((span, temps)) = &attrs.ret_tuple_temps {
            if !self.eat(&TokenKind::Arrow)
                || !self.eat_ident("Option")
                || !self.eat(&TokenKind::Lt)
                || !self.eat(&TokenKind::LParen)
            {
                return Err(Error::at(
                    *span,
                    "a list of return temps requires '-> Option<(T0, T1, ...)>'",
                ));
            }
            let mut types = Vec::new();
            while !self.eat(&TokenKind::RParen) {
                types.push(self.parse_type()?);
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
            self.expect(&TokenKind::Gt, "'>'")?;
            if types.len() != temps.len() {
                return Err(Error::at(
                    *span,
                    format!(
                        "return tuple arity {} does not match {} temps",
                        types.len(),
                        temps.len()
                    ),
                ));
            }
            return Ok(ReturnAbi::OptionTuple {
                fields: types.into_iter().zip(temps.iter().copied()).collect(),
            });
        }
        let ret_temp = attrs.ret_temp;
        let no_value = |ret: ReturnAbi| match ret_temp {
            Some((span, _)) => Err(Error::at(
                span,
                format!("{what} returns no value, so it takes no '#[ret(temp = N)]'"),
            )),
            None => Ok(ret),
        };
        if !self.eat(&TokenKind::Arrow) {
            return no_value(ReturnAbi::Void);
        }
        let rspan = self.span();
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Result") {
            self.bump();
            if !self.eat(&TokenKind::Lt) {
                return no_value(ReturnAbi::Result);
            }
            let ty = self.parse_type()?;
            self.expect(&TokenKind::Gt, "'>'")?;
            let Some((_, temp)) = ret_temp else {
                return Err(Error::at(
                    rspan,
                    format!(
                        "{what} 'Result<{}>' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                        ty.display_name()
                    ),
                ));
            };
            return Ok(ReturnAbi::ResultValue { ty, temp });
        }
        // `-> Option<T>`: a true/false answer that carries a value in `temp[N]` when true.
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Option")
            && self.peek_at(1).kind == TokenKind::Lt
        {
            self.bump();
            self.bump();
            if self.peek().kind == TokenKind::LParen {
                return Err(Error::at(
                    rspan,
                    "an Option tuple return requires '#[ret(temp = [..])]'",
                ));
            }
            let ty = self.parse_type()?;
            self.expect(&TokenKind::Gt, "'>'")?;
            let Some((_, temp)) = ret_temp else {
                return Err(Error::at(
                    rspan,
                    format!(
                        "{what} 'Option<{}>' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                        ty.display_name()
                    ),
                ));
            };
            return Ok(ReturnAbi::Value {
                ty,
                temp,
                option: true,
            });
        }
        let ty = self.parse_type()?;
        if let Some((_, temp)) = ret_temp {
            return Ok(ReturnAbi::Value {
                ty,
                temp,
                option: false,
            });
        }
        if ty == V2Type::Bool {
            return Ok(ReturnAbi::Bool);
        }
        Err(Error::at(
            rspan,
            format!(
                "{what} '-> {}' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                ty.display_name()
            ),
        ))
    }

    /// The semi-global library of `extern "Lib" mod`, after `extern`.
    pub(super) fn parse_extern_library(&mut self) -> Result<Option<(String, Span)>> {
        if !matches!(self.peek().kind, TokenKind::Str(_)) {
            return Ok(None);
        }
        let (name, span) = self.expect_string("semi-global library name")?;
        crate::compile::check_semi_global_name(&name).map_err(|e| Error::at(span, e))?;
        Ok(Some((name, span)))
    }

    /// Parses `extern ["Lib"] mod name { #[id(N)] fn f(...) [-> Abi]; ... }` (after `extern
    /// ["Lib"] mod`).
    pub(super) fn parse_extern_mod(
        &mut self,
        span: Span,
        is_pub: bool,
        library: Option<(String, Span)>,
    ) -> Result<ExternModDecl> {
        let (name, _) = self.expect_ident("extern mod name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fns: Vec<ExternFnDecl> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let fspan = self.span();
            let (frame_attrs, attrs): (Vec<Attr>, Vec<Attr>) = self
                .parse_attrs()?
                .into_iter()
                .partition(|a| a.name == "frame");
            let attrs = ItemAttrs::collect(attrs)?;
            attrs.only(&["id", "ret", "frame"], "an extern fn")?;
            let frame = extern_frame(frame_attrs)?;
            if let Some((ispan, v)) = attrs.id
                && !(256..=4095).contains(&v)
                && v < 8192
            {
                return Err(Error::at(
                    ispan,
                    format!(
                        "extern BHAV #[id({v})] must be a global (256..=4095) or semi-global (8192..) tree"
                    ),
                ));
            }
            if let (Some((lib, _)), Some((ispan, v))) = (&library, attrs.id)
                && v < 8192
            {
                return Err(Error::at(
                    ispan,
                    format!(
                        "'extern \"{lib}\" mod' declares semi-global trees (8192..), but #[id({v})] is a global tree, the same for every object: declare it in an 'extern mod' without a library"
                    ),
                ));
            }
            let (kw, kspan) = self.expect_ident("'fn' inside extern mod")?;
            if kw != "fn" {
                return Err(Error::at(
                    kspan,
                    format!("expected 'fn' inside 'extern mod {name}', found '{kw}'"),
                ));
            }
            let (fname, nspan) = self.expect_ident("extern fn name")?;
            let Some((_, id)) = attrs.id else {
                return Err(Error::at(
                    nspan,
                    format!("extern fn '{name}::{fname}' requires an '#[id(N)]' BHAV attribute"),
                ));
            };
            if fns.iter().any(|f| f.name == fname) {
                return Err(Error::at(
                    nspan,
                    format!("duplicate extern fn '{fname}' in 'extern mod {name}'"),
                ));
            }
            let what = format!("extern fn '{name}::{fname}'");
            let (_, _, ctx, params) = self.parse_abi_params(&what, false, false)?;
            let ret = self.parse_return_abi(&what, &attrs)?;
            self.expect(&TokenKind::Semicolon, "';' after extern fn signature")?;
            if let Some((fspan, ExternFrame::Args(n))) = frame {
                let positional = params
                    .iter()
                    .filter(|p| p.slot == AbiParamSlot::Positional)
                    .count();
                if positional > usize::from(n) {
                    return Err(Error::at(
                        fspan,
                        format!(
                            "{what} declares {positional} positional parameters, more than its '#[frame(args = {n})]'"
                        ),
                    ));
                }
            }
            fns.push(ExternFnDecl {
                span: fspan,
                id,
                name: fname,
                ctx,
                params,
                ret,
                frame: frame.map(|(_, f)| f),
            });
        }
        Ok(ExternModDecl {
            span,
            is_pub,
            name,
            library: library.map(|(lib, _)| lib),
            fns,
        })
    }

    /// Parses `#[bcon] [pub] extern mod name { #[addr(<address>)] const entry[: i16]; ... }`.
    pub(super) fn parse_extern_bcon(&mut self, span: Span, is_pub: bool) -> Result<ExternBconDecl> {
        let (name, name_span) = self.expect_ident("extern BCON mod name")?;
        if name == "world" {
            return Err(Error::at(
                name_span,
                "'world' names the engine globals ('world.hour') and cannot name a BCON mod",
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut entries: Vec<ExternBconEntry> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            attrs.only(&["addr", "bcon"], "a '#[bcon] extern mod' entry")?;
            if let Some(bspan) = attrs.bcon_bare {
                return Err(Error::at(
                    bspan,
                    "expected '#[bcon(<chunk id>, <entry>)]' or '#[addr(<address>)]' on a '#[bcon] extern mod' entry",
                ));
            }
            if let Some(bt) = &attrs.bcon_table {
                return Err(Error::at(
                    bt.span,
                    "expected '#[bcon(<chunk id>, <entry>)]' or '#[addr(<address>)]' on a '#[bcon] extern mod' entry",
                ));
            }
            let kw_span = self.span();
            if !self.eat_ident("const") {
                return Err(Error::at(
                    kw_span,
                    "only 'const <name>: i16;' entries are allowed inside '#[bcon] extern mod'",
                ));
            }
            let (ename, espan) = self.expect_ident("extern BCON const name")?;
            if entries.iter().any(|e| e.name == ename) {
                return Err(Error::at(
                    espan,
                    format!("duplicate entry '{ename}' in '#[bcon] extern mod {name}'"),
                ));
            }
            if self.eat(&TokenKind::Colon) {
                let tspan = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::I16 {
                    return Err(Error::at(
                        tspan,
                        "'#[bcon] extern mod' constants must have type 'i16'",
                    ));
                }
            }
            if self.peek().kind == TokenKind::Assign {
                return Err(Error::at(
                    self.span(),
                    "'#[bcon] extern mod' constants cannot have an initializer value (use '#[bcon(id = N)] mod' for a local table)",
                ));
            }
            let Some((_, address)) = attrs.address else {
                return Err(Error::at(
                    espan,
                    format!(
                        "extern BCON const '{ename}' needs its constant address: '#[bcon(<chunk id>, <entry>)] const {ename}: i16;' or '#[addr(<address>)] const {ename}: i16;'"
                    ),
                ));
            };
            self.expect(&TokenKind::Semicolon, "';'")?;
            entries.push(ExternBconEntry {
                span: espan,
                name: ename,
                address,
            });
        }
        Ok(ExternBconDecl {
            span,
            is_pub,
            name,
            entries,
        })
    }

    /// Parses a private `#[bcon(id = <id>[, label = "<Label>"])] mod Name { const entry[: i16] = value; ... }` table member.
    pub(super) fn parse_bcon_table(
        &mut self,
        span: Span,
        attr: &BconTableAttr,
    ) -> Result<BconTableDecl> {
        let (name, name_span) = self.expect_ident("BCON mod name")?;
        if name == "world" || snake_case_ident(&name) == "world" {
            return Err(Error::at(
                name_span,
                "'world' names the engine globals ('world.hour') and cannot name a BCON mod",
            ));
        }
        let label = attr.label.clone().unwrap_or_else(|| name.clone());
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut entries: Vec<(Span, String, i16)> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let item_span = self.span();
            if self.peek().kind == TokenKind::HashBracket {
                return Err(Error::at(
                    item_span,
                    "entries inside '#[bcon(..)] mod' take no attributes (only 'const <name>: i16 = <value>;' is allowed)",
                ));
            }
            if !self.eat_ident("const") {
                return Err(Error::at(
                    item_span,
                    "only 'const <name>: i16 = <value>;' items are allowed inside '#[bcon(..)] mod'",
                ));
            }
            let (ename, espan) = self.expect_ident("BCON const name")?;
            if self.eat(&TokenKind::Colon) {
                let tspan = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::I16 {
                    return Err(Error::at(
                        tspan,
                        "'#[bcon(..)] mod' constants must have type 'i16'",
                    ));
                }
            }
            self.expect(&TokenKind::Assign, "'='")?;
            let val = self.expect_i16("BCON constant value")?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            entries.push((espan, ename, val));
        }
        Ok(BconTableDecl {
            span,
            id: attr.id,
            name,
            label,
            entries,
        })
    }

    /// Parses `name(&mut self, ...) [-> Abi] { ... }` after the `fn` of a `#[bhav] fn`.
    pub(super) fn parse_bhav_fn(
        &mut self,
        span: Span,
        attrs: &ItemAttrs,
    ) -> Result<TreeMemberDecl> {
        self.bound_vars.clear();
        let (ident, _) = self.expect_ident("BHAV function name")?;
        let label = attrs
            .label
            .as_ref()
            .map_or_else(|| ident.clone(), |(_, l)| l.clone());
        let what = format!("'#[bhav] fn {ident}'");
        if self.peek().kind != TokenKind::LParen {
            return Err(Error::at(
                self.span(),
                format!("expected '(' after {what} (write '(&mut self)' or '(&self)')"),
            ));
        }
        let is_inherit = attrs.inherit.is_some();
        let params_span = self.span();
        let (receiver, sim_binding, ctx, params) =
            self.parse_abi_params(&what, true, !is_inherit)?;
        let me = ctx.get(Capability::Actor).map(|c| c.span);
        if let (Some(span), Some(_)) = (me, attrs.inherit) {
            return Err(Error::at(
                span,
                format!(
                    "'me' already runs {what} as its caller's runner: drop 'context = inherit'"
                ),
            ));
        }
        if !is_inherit && me.is_none() && receiver == SelfReceiver::None {
            return Err(Error::at(
                params_span,
                format!(
                    "{what} requires an explicit '&self' or '&mut self' receiver (write 'fn {ident}(&mut self, ...)' or 'fn {ident}(&self, ...)', or 'me: &mut Actor' for a tree that runs as its caller's runner)"
                ),
            ));
        }
        let ret = self.parse_return_abi(&what, attrs)?;
        let (body, frame) = self.parse_tree_body(attrs.frame.clone(), |p| {
            p.parse_fn_body(ret != ReturnAbi::Void)
        })?;
        Ok(TreeMemberDecl {
            span,
            pinned_id: attrs.id.map(|(_, id)| id),
            ident,
            label,
            receiver,
            sim_binding,
            inherit_context: me.is_some(),
            ctx,
            params,
            ret,
            body,
            frame,
            cursor_param: false,
            interactions: Vec::new(),
            callbacks: Vec::new(),
            is_pub: false,
        })
    }

    /// A `#[test] fn` from its `fn` (`pub`, at `span`, already read): `fn name([&self |
    /// &mut self[, sim: &Sim | sim: &mut Sim]][, lot / world / neighborhood contexts])
    /// [-> bool] { .. }` (v3.2 Wave 6E-1, [`TestDecl`]). `owner` is the struct of the
    /// inherent `impl` it is in.
    pub(super) fn parse_test_fn(
        &mut self,
        span: Span,
        is_pub: bool,
        attrs: &ItemAttrs,
        owner: Option<String>,
    ) -> Result<TestDecl> {
        let test_span = attrs.test.unwrap_or(span);
        // `#[bhav]`, `#[interaction]`, `#[functional]`, `#[callback]` and the rest are refused
        // here: a test is a tree of its own that only the test runner runs.
        attrs.only(&["test", "should_panic"], "a '#[test] fn'")?;
        if is_pub {
            return Err(Error::at(
                span,
                "a '#[test] fn' is not 'pub': only a test build runs it",
            ));
        }
        let kw_span = self.bump().span; // `fn`
        self.bound_vars.clear();
        let (ident, ident_span) = self.expect_ident("test function name")?;
        if self.tests.iter().any(|t| t.name == ident) {
            return Err(Error::at(ident_span, format!("duplicate test '{ident}'")));
        }
        let what = format!("'#[test] fn {ident}'");
        if self.peek().kind != TokenKind::LParen {
            return Err(Error::at(
                self.span(),
                format!(
                    "expected '(' after {what} (write 'fn {ident}()', 'fn {ident}(&mut self)' or 'fn {ident}(&mut self, sim: &mut Sim)')"
                ),
            ));
        }
        let params_span = self.span();
        let (receiver, sim_binding, ctx, params) = self.parse_abi_params(&what, true, true)?;
        if let Some(p) = params.first() {
            return Err(Error::at(
                p.span,
                format!(
                    "{what} takes no value parameters, since the test runner passes none (it takes '&self' or '&mut self', a 'sim: &mut Sim' to run as, and the 'lot', 'world' and 'neighborhood' contexts)"
                ),
            ));
        }
        if let Some(c) = ctx
            .contexts
            .iter()
            .find(|c| matches!(c.cap, Capability::Actor | Capability::Advert))
        {
            return Err(Error::at(
                c.span,
                format!(
                    "{what} cannot take '{}: &{}': a test runs on its object (as a Sim with 'sim'), and declares only the 'lot', 'world' and 'neighborhood' contexts",
                    c.cap.param_name(),
                    c.cap.type_name()
                ),
            ));
        }
        if sim_binding.is_some() && receiver == SelfReceiver::None {
            return Err(Error::at(
                params_span,
                format!(
                    "{what} runs as a Sim on its object, so it takes '&self' or '&mut self' first ('fn {ident}(&mut self, sim: &mut Sim)')"
                ),
            ));
        }
        let ret = if self.eat(&TokenKind::Arrow) {
            let ret_span = self.span();
            let ty = self.parse_type()?;
            if ty != V2Type::Bool {
                return Err(Error::at(
                    ret_span,
                    format!(
                        "a '#[test] fn' returns nothing or 'bool' (whether it passed), not '{}'",
                        ty.display_name()
                    ),
                ));
            }
            if let Some(sp) = attrs.should_panic {
                return Err(Error::at(
                    sp,
                    format!(
                        "a '#[should_panic]' test passes only through the error exit, so it returns nothing (drop '-> bool' from {what})"
                    ),
                ));
            }
            ReturnAbi::Bool
        } else {
            ReturnAbi::Void
        };
        let (body, frame) =
            self.parse_tree_body(None, |p| p.parse_fn_body(ret != ReturnAbi::Void))?;
        if let Some(f) = &frame {
            return Err(Error::at(
                f.span,
                format!("{what} takes no 'dead_nodes' footer"),
            ));
        }
        let tree_name = TestDecl::tree_name(&ident);
        Ok(TestDecl {
            span: test_span,
            owner,
            should_panic: attrs.should_panic.is_some(),
            name: ident,
            tree: TreeMemberDecl {
                span: kw_span,
                pinned_id: None,
                label: tree_name.clone(),
                ident: tree_name,
                receiver,
                sim_binding,
                // Without `sim` the runner runs it as the object (`CompiledTest::needs_sim`),
                // with or without a receiver.
                inherit_context: false,
                ctx,
                params,
                ret,
                body,
                frame: None,
                cursor_param: false,
                interactions: Vec::new(),
                callbacks: Vec::new(),
                is_pub: false,
            },
        })
    }

    /// Parses `NAME = <integer>;` after `const`.
    pub(super) fn parse_const(&mut self, span: Span, is_pub: bool) -> Result<ConstDecl> {
        let (name, nspan) = self.expect_ident("constant name")?;
        if name == "self" {
            return Err(Error::at(
                nspan,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        // `const NAME[: i16 | u16 | u32] = N;`: the type, as in Rust, bounds the value.
        let ty = if self.eat(&TokenKind::Colon) {
            let tspan = self.span();
            if self.peek().kind == TokenKind::Amp {
                return Err(Error::at(
                    tspan,
                    "a top-level 'const' is an integer ('i16', 'u16' or 'u32'); a '&str' constant is an object's ('const NAME: &str = ..;' in its 'impl')",
                ));
            }
            let (ty, tspan) = self.expect_ident("constant type ('i16', 'u16' or 'u32')")?;
            let range = match ty.as_str() {
                "i16" => i64::from(i16::MIN)..=i64::from(i16::MAX),
                "u16" => 0..=i64::from(u16::MAX),
                "u32" => 0..=i64::from(u32::MAX),
                _ => {
                    return Err(Error::at(
                        tspan,
                        format!(
                            "a top-level 'const' is an 'i16', 'u16' or 'u32' (a GUID), not '{ty}'"
                        ),
                    ));
                }
            };
            Some((ty, range))
        } else {
            None
        };
        self.expect(&TokenKind::Assign, "'='")?;
        let (value, vspan) = self.parse_signed_int("constant value")?;
        if let Some((ty, range)) = &ty {
            if !range.contains(&value) {
                return Err(Error::at(
                    vspan,
                    format!("constant {value} does not fit its type '{ty}'"),
                ));
            }
        } else if !(i64::from(i16::MIN)..=i64::from(u32::MAX)).contains(&value) {
            return Err(Error::at(
                vspan,
                format!("constant {value} must be an i16 or a 32-bit GUID"),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        self.item_consts.insert(name.clone(), "i16");
        Ok(ConstDecl {
            span,
            is_pub,
            name,
            value,
        })
    }
}
