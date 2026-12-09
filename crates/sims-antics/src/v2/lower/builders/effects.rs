//! The `Inventory`, `Headline`, `SpecialEffect` and `ChangeSuit` builders.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 12. Inventory (Manage Inventory opcode 51)
    // -------------------------------------------------------------------------

    pub(super) fn format_inventory_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Inventory")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Inventory::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Inventory constructor 'Inventory::{}()' (expected 'new(op, kind, guid)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Inventory terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Inventory::run()",
        )?;
        let [op_arg, kind_arg, guid_arg] = expect_arity(
            chain.ctor_args,
            3,
            chain.ctor_span,
            "Inventory::new(op, kind, guid)",
        )?
        else {
            unreachable!()
        };
        let mut flags_arg: Option<&CallArg> = None;
        let mut inv_temp_args: Vec<(&str, &CallArg)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Inventory::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Inventory::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Inventory", "flags")?;
                }
                k @ ("owner" | "count" | "index" | "neighbor") => {
                    let [a] = expect_arity(args, 1, mspan, &format!("Inventory::{k}(val)"))? else {
                        unreachable!()
                    };
                    if inv_temp_args.iter().any(|(prev, _)| *prev == k) {
                        return Err(Error::at(
                            mspan,
                            format!("duplicate 'Inventory::{k}()' modifier"),
                        ));
                    }
                    inv_temp_args.push((k, a));
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Inventory modifier '.{other}()' (expected '.flags()', '.owner()', '.count()', '.index()', or '.neighbor()')"
                        ),
                    ));
                }
            }
        }
        self.check_prim_self_effect(
            "manage_inventory",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let op = self.eval_builtin_int(&op_arg.value, "Inventory op", 0, 255)?;
        let kind = self.eval_builtin_int(&kind_arg.value, "Inventory kind", 0, 255)?;
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Inventory flags", 0, 65535)?,
            None => 0,
        };
        let guid = self.resolve_guid_expr(&guid_arg.value)?;
        if !inv_temp_args.is_empty() {
            let mut pairs: Vec<(usize, &V2Expr, Span)> = Vec::with_capacity(inv_temp_args.len());
            for &(key, arg) in &inv_temp_args {
                let dst: usize = match key {
                    "owner" => {
                        if flags & 0x2000 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::owner() requires flags bit 0x2000 (OWNER_IN_TEMP_4)",
                            ));
                        }
                        4
                    }
                    "count" => {
                        if op > 2 || flags & 0x0002 == 0 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::count() requires op 0..=2 and flags bit 0x0002 (COUNT_IN_TEMP)",
                            ));
                        }
                        usize::try_from((flags >> 2) & 3).unwrap_or(0)
                    }
                    "index" => {
                        if op != 2 && op != 4 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::index() is only read by op 2 (remove at index) and op 4 (next token)",
                            ));
                        }
                        usize::try_from((flags >> 8) & 3).unwrap_or(0)
                    }
                    "neighbor" => {
                        if op != 5 && op != 6 {
                            return Err(Error::at(
                                arg.span,
                                "Inventory::neighbor() is only read by op 5 and op 6",
                            ));
                        }
                        0
                    }
                    _ => unreachable!(),
                };
                if pairs.iter().any(|(prev, _, _)| *prev == dst) {
                    return Err(Error::at(
                        arg.span,
                        format!(
                            "Inventory::{key}() writes temp[{dst}], which is already targeted by another modifier"
                        ),
                    ));
                }
                pairs.push((dst, &arg.value, arg.span));
            }
            self.stage_builtin_temp_pairs("Inventory", &pairs)?;
        }
        Ok(Call::new("manage_inventory")
            .key("op", op)
            .key("kind", kind)
            .key("flags", flags)
            .key("guid", Opnd::hex(guid, 8)))
    }

    // -------------------------------------------------------------------------
    // 13. Headline (Set Balloon/Headline opcode 32)
    // -------------------------------------------------------------------------

    pub(super) fn format_headline_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Headline")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Headline::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Headline constructor 'Headline::{}()' (expected 'new(kind, index)')",
                    chain.ctor
                ),
            ));
        }
        if !matches!(chain.terminal, "run" | "show") {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Headline terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Headline::run()",
        )?;
        let [kind_arg, index_arg] = expect_arity(
            chain.ctor_args,
            2,
            chain.ctor_span,
            "Headline::new(kind, index)",
        )?
        else {
            unreachable!()
        };
        let mut duration_arg: Option<&CallArg> = None;
        let mut options_arg: Option<&CallArg> = None;
        let mut backdrop_arg: Option<&CallArg> = None;
        let mut on_stack_obj = false;
        let mut local_arg: Option<&CallArg> = None;
        let mut add_index_at: Option<Span> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Headline::{m}()"))?;
            match m {
                "duration" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::duration(d)")? else {
                        unreachable!()
                    };
                    set_once(&mut duration_arg, a, mspan, "Headline", "duration")?;
                }
                "options" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::options(o)")? else {
                        unreachable!()
                    };
                    set_once(&mut options_arg, a, mspan, "Headline", "options")?;
                }
                "backdrop" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::backdrop(b)")? else {
                        unreachable!()
                    };
                    set_once(&mut backdrop_arg, a, mspan, "Headline", "backdrop")?;
                }
                "on_stack_obj" => {
                    let b = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Headline::on_stack_obj() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    on_stack_obj = b;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "Headline::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "Headline", "local")?;
                }
                // `.add_index(n)` at a statement the desugar stages it at (`temp[0] = n;`
                // before the statement) is left as the bit alone.
                crate::v2::temp_args::ADD_INDEX_STAGED => {
                    set_once(&mut add_index_at, mspan, mspan, "Headline", "add_index")?;
                }
                crate::v2::temp_args::ADD_INDEX => {
                    return Err(Error::at(
                        mspan,
                        "'Headline::add_index(n)' stages 'n' in 'temp[0]' before its statement: write the Headline, with one argument to '.add_index(n)', as an expression statement, a 'let', an assignment's value, an 'if's whole condition or a 'return's value",
                    ));
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Headline modifier '.{other}()' (expected '.duration()', '.options()', '.backdrop()', '.add_index()', '.on_stack_obj()', or '.local()')"
                        ),
                    ));
                }
            }
        }
        let eff = if on_stack_obj {
            PrimSelfEffect::MutatesStackObj
        } else {
            PrimSelfEffect::MutatesMe
        };
        self.check_prim_self_effect("set_headline", eff, chain.terminal_span)?;
        let kind = self.eval_builtin_int(&kind_arg.value, "Headline kind", 0, 255)?;
        let index = self.eval_builtin_int(&index_arg.value, "Headline index", 0, 255)?;
        let duration = match duration_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Headline duration", -32768, 32767)?,
            None => 0,
        };
        let mut options = match options_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Headline options", 0, 65535)?,
            None => 0,
        };
        // `.backdrop(b)` is the options word's low byte (`sims-vm` `primitives/headline.rs`:
        // 0, 1 and 2 pick a backdrop sprite, any other none).
        if let Some(a) = backdrop_arg {
            if options & 0xFF != 0 {
                return Err(Error::at(
                    a.span,
                    "Headline: the backdrop is set twice (by '.options()' bits 1..=8 and '.backdrop()')",
                ));
            }
            options |= self.eval_builtin_int(&a.value, "Headline backdrop", 0, 255)?;
        }
        // `.add_index(n)` adds `n` to the icon index at run time: the options word's
        // `HeadlineFlags::AddTemp0` bit (`sims-vm` `primitives/headline.rs`: 0x1000) adds
        // `temp[0]`, which the primitive reads as it runs, so the desugar stages `n` there
        // before the statement (`sims_antics::v2::temp_args`).
        if let Some(at) = add_index_at {
            if options & HEADLINE_ADD_TEMP0 != 0 {
                return Err(Error::at(
                    at,
                    "Headline: the index is added twice (by '.options()' bit 'HeadlineFlags::AddTemp0' and '.add_index()')",
                ));
            }
            options |= HEADLINE_ADD_TEMP0;
        }
        let call = Call::new("set_headline")
            .key("kind", kind)
            .key("index", index)
            .key("duration", duration)
            .key("options", options)
            .key("stack_obj", on_stack_obj);
        Ok(match local_arg {
            Some(a) => call.key("local", self.headline_local_arg(&a.value)?),
            None => call,
        })
    }

    /// The local `Headline::local(x)` names: an `i16` local, or (v3.3 Wave 7B-1) an object
    /// handle local. Kind 7 with index 2 shows the catalog picture of the object whose ID the
    /// local holds (`sims-vm` `primitives/headline.rs`, `picture_guid`: the frame's local word
    /// read as an object ID), so a local typed as an object is the honest spelling; the
    /// operand is the local's index either way.
    fn headline_local_arg(&self, expr: &V2Expr) -> Result<String> {
        if let V2Expr::Ident(_, name) = expr
            && let Some(Binding::Local { air_name, ty }) = self.lookup_var(name)
            && ty.is_object_handle()
        {
            return Ok(air_name.clone());
        }
        self.builtin_local_arg(expr, "Headline::local()")
    }

    // -------------------------------------------------------------------------
    // 14. SpecialEffect
    // -------------------------------------------------------------------------

    pub(super) fn format_special_effect_builder(&self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "SpecialEffect")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "SpecialEffect::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown SpecialEffect constructor 'SpecialEffect::{}()' (expected 'new(kind)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown SpecialEffect terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "SpecialEffect::run()",
        )?;
        let [kind_arg] = expect_arity(
            chain.ctor_args,
            1,
            chain.ctor_span,
            "SpecialEffect::new(kind)",
        )?
        else {
            unreachable!()
        };
        let mut duration_arg: Option<&CallArg> = None;
        let mut size_arg: Option<&CallArg> = None;
        let mut flags_arg: Option<&CallArg> = None;
        let mut str_index_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("SpecialEffect::{m}()"))?;
            match m {
                "duration" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::duration(d)")? else {
                        unreachable!()
                    };
                    set_once(&mut duration_arg, a, mspan, "SpecialEffect", "duration")?;
                }
                "size" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::size(s)")? else {
                        unreachable!()
                    };
                    set_once(&mut size_arg, a, mspan, "SpecialEffect", "size")?;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "SpecialEffect", "flags")?;
                }
                "str_index" => {
                    let [a] = expect_arity(args, 1, mspan, "SpecialEffect::str_index(i)")? else {
                        unreachable!()
                    };
                    set_once(&mut str_index_arg, a, mspan, "SpecialEffect", "str_index")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown SpecialEffect modifier '.{other}()' (expected '.duration()', '.size()', '.flags()', or '.str_index()')"
                        ),
                    ));
                }
            }
        }
        let duration = match duration_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect duration", -32768, 32767)?,
            None => 0,
        };
        let kind = self.eval_builtin_int(&kind_arg.value, "SpecialEffect kind", 0, 255)?;
        let size = match size_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect size", 0, 255)?,
            None => 0,
        };
        let flags = match flags_arg {
            Some(a) => {
                let f = self.eval_builtin_int(&a.value, "SpecialEffect flags", 0, 255)?;
                if f & 0x20 != 0 {
                    return Err(Error::at(
                        a.span,
                        "SpecialEffect flags 0x20 reads the duration from a local slot, which v2 cannot name",
                    ));
                }
                f
            }
            None => 0,
        };
        let str_index = match str_index_arg {
            Some(a) => self.eval_builtin_int(&a.value, "SpecialEffect str_index", 0, 255)?,
            None => 0,
        };
        Ok(Call::new("special_effect")
            .key("duration", duration)
            .key("kind", kind)
            .key("size", size)
            .key("flags", flags)
            .key("str_index", str_index))
    }

    // -------------------------------------------------------------------------
    // 15. ChangeSuit
    // -------------------------------------------------------------------------

    pub(super) fn format_change_suit_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "ChangeSuit")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "ChangeSuit::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown ChangeSuit terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "ChangeSuit::run()",
        )?;
        let remove = match chain.ctor {
            "wear" | "new" => false,
            "remove" => true,
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown ChangeSuit constructor 'ChangeSuit::{other}()' (expected 'wear(index, scope)' or 'remove(index, scope)')"
                    ),
                ));
            }
        };
        let [index_arg, scope_arg] = expect_arity(
            chain.ctor_args,
            2,
            chain.ctor_span,
            &format!("ChangeSuit::{}(index, scope)", chain.ctor),
        )?
        else {
            unreachable!()
        };
        if let Some(&(other, _, _, mspan)) = chain.modifiers.first() {
            return Err(Error::at(
                mspan,
                format!("unknown ChangeSuit modifier '.{other}()'"),
            ));
        }
        self.check_prim_self_effect(
            "change_suit",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let index = self.eval_builtin_int(&index_arg.value, "ChangeSuit index", 0, 255)?;
        let scope = self.eval_builtin_int(&scope_arg.value, "ChangeSuit scope", 0, 255)?;
        let call = Call::new("change_suit")
            .key("index", index)
            .key("scope", scope);
        Ok(if remove {
            call.key("remove", true)
        } else {
            call
        })
    }

    // -------------------------------------------------------------------------
    // 16. UiEffect (UI Effect opcode 34)
    // -------------------------------------------------------------------------

    /// `UiEffect::button(id)` / `::portrait(sim)` / `::relationship(sim)`, then
    /// `.highlight()`, then `.run()`: `ui_effect(mode: 0 | 1 | 2, target: x, flags: 0 | 1)`.
    /// The node reads its target itself, so an `i16` cell or an object handle is passed as
    /// the node's operand. The VM always takes the node's true exit, so `.run()` is a
    /// statement.
    pub(super) fn format_ui_effect_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "UiEffect")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "UiEffect::run()",
        )?;
        let mode = match chain.ctor {
            "button" => 0,
            "portrait" => 1,
            "relationship" => 2,
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown UiEffect constructor 'UiEffect::{other}()' (expected 'button(target)', 'portrait(target)' or 'relationship(target)')"
                    ),
                ));
            }
        };
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown UiEffect terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "UiEffect::run()",
        )?;
        let [target_arg] = expect_arity(
            chain.ctor_args,
            1,
            chain.ctor_span,
            &format!("UiEffect::{}(target)", chain.ctor),
        )?
        else {
            unreachable!()
        };
        let mut highlight = false;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("UiEffect::{m}()"))?;
            match m {
                "highlight" => {
                    highlight = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "UiEffect::highlight() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown UiEffect modifier '.{other}()' (expected '.highlight()')"),
                    ));
                }
            }
        }
        let (target, ty) = self.lower_value_expr(&target_arg.value)?;
        if !(i16_like(&ty) || ty.is_object_handle()) {
            return Err(Error::at(
                target_arg.span,
                format!(
                    "UiEffect target must be an i16 or an object handle, found '{}'",
                    self.env.display_value_type(&ty)
                ),
            ));
        }
        let flags = u8::from(highlight);
        Ok(Call::new("ui_effect")
            .key("mode", mode)
            .key("target", target)
            .key("flags", flags))
    }
}

/// The Headline options word's `HeadlineFlags::AddTemp0` bit: the icon index plus `temp[0]`.
const HEADLINE_ADD_TEMP0: i64 = 0x1000;
