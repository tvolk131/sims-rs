//! The `FindLocation`, `Reach`, `Breakpoint` and `Distance` builders.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 16. FindLocation
    // -------------------------------------------------------------------------

    pub(super) fn format_find_location_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "FindLocation")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "FindLocation::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown FindLocation constructor 'FindLocation::{}()' (expected 'new(mode)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown FindLocation terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "FindLocation::run()",
        )?;
        let [mode_arg] = expect_arity(
            chain.ctor_args,
            1,
            chain.ctor_span,
            "FindLocation::new(mode)",
        )?
        else {
            unreachable!()
        };
        let mut flags_arg: Option<&CallArg> = None;
        let mut local_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("FindLocation::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "FindLocation::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "FindLocation", "flags")?;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "FindLocation::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "FindLocation", "local")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown FindLocation modifier '.{other}()' (expected '.flags()' or '.local()')"
                        ),
                    ));
                }
            }
        }
        self.check_prim_self_effect(
            "find_location",
            PrimSelfEffect::MutatesMe,
            chain.terminal_span,
        )?;
        let mode = self.eval_builtin_int(&mode_arg.value, "FindLocation mode", 0, 255)?;
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "FindLocation flags", 0, 255)?,
            None => 0,
        };
        let mut parts = vec![format!("mode: {mode}"), format!("flags: {flags}")];
        if let Some(a) = local_arg {
            let loc = self.builtin_local_arg(&a.value, "FindLocation::local()")?;
            parts.push(format!("local: {loc}"));
        }
        Ok(format!("find_location({})", parts.join(", ")))
    }

    // -------------------------------------------------------------------------
    // 17. Reach
    // -------------------------------------------------------------------------

    pub(super) fn format_reach_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Reach")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Reach::run()",
        )?;
        if chain.ctor != "new" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Reach constructor 'Reach::{}()' (expected 'new(mode)')",
                    chain.ctor
                ),
            ));
        }
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Reach terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Reach::run()")?;
        let [mode_arg] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Reach::new(mode)")?
        else {
            unreachable!()
        };
        let mut moves = false;
        let mut slot_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Reach::{m}()"))?;
            match m {
                "moves" => {
                    let b = match args {
                        [] => true,
                        [a] => self.eval_const_bool_required(&a.value, a.span)?,
                        _ => {
                            return Err(Error::at(
                                mspan,
                                "Reach::moves() expects 0 arguments or 1 bool",
                            ));
                        }
                    };
                    moves = b;
                }
                "slot" => {
                    let [a] = expect_arity(args, 1, mspan, "Reach::slot(param)")? else {
                        unreachable!()
                    };
                    set_once(&mut slot_arg, a, mspan, "Reach", "slot")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Reach modifier '.{other}()' (expected '.moves()' or '.slot()')"
                        ),
                    ));
                }
            }
        }
        let mode = self.eval_builtin_int(&mode_arg.value, "Reach mode", -32768, 32767)?;
        let mut parts = vec![format!("mode: {mode}"), format!("moves: {moves}")];
        match (mode == 1, slot_arg) {
            (true, Some(a)) => {
                let Some(idx) = self.builtin_param_index(&a.value)? else {
                    return Err(Error::at(
                        a.span,
                        "Reach::slot() expects a tree parameter (a parameter variable or 'param[N]')",
                    ));
                };
                parts.push(format!("param: {idx}"));
            }
            (true, None) => {
                return Err(Error::at(
                    chain.terminal_span,
                    "Reach::new(1) reads the slot from a parameter; chain '.slot(param)'",
                ));
            }
            (false, Some(a)) => {
                return Err(Error::at(a.span, "Reach reads '.slot()' only in mode 1"));
            }
            (false, None) => {}
        }
        Ok(format!("reach({})", parts.join(", ")))
    }

    // -------------------------------------------------------------------------
    // 18. Breakpoint
    // -------------------------------------------------------------------------

    pub(super) fn format_breakpoint_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Breakpoint")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Breakpoint::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Breakpoint terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Breakpoint::run()",
        )?;
        let base = match chain.ctor {
            "new" => {
                expect_arity(chain.ctor_args, 0, chain.ctor_span, "Breakpoint::new()")?;
                "breakpoint()".to_owned()
            }
            "invalid_scope" => {
                let [scope_arg, index_arg] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Breakpoint::invalid_scope(scope, index)",
                )?
                else {
                    unreachable!()
                };
                let scope = self.eval_builtin_int(
                    &scope_arg.value,
                    "Breakpoint invalid_scope",
                    256,
                    65535,
                )?;
                let index =
                    self.eval_builtin_int(&index_arg.value, "Breakpoint index", -32768, 32767)?;
                format!("breakpoint(invalid_scope: {scope:#06x}, index: {index})")
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Breakpoint constructor 'Breakpoint::{other}()' (expected 'new()' or 'invalid_scope(scope, index)')"
                    ),
                ));
            }
        };
        let mut pads: Vec<(u8, u8)> = Vec::new();
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Breakpoint::{m}()"))?;
            match m {
                "pad" => {
                    self.collect_pad_modifier("Breakpoint", args, mspan, &[0, 1, 2, 3], &mut pads)?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Breakpoint modifier '.{other}()' (expected '.pad()')"),
                    ));
                }
            }
        }
        let pad_suffix = format_pad_suffix(&mut pads);
        Ok(format!("{base}{pad_suffix}"))
    }

    // -------------------------------------------------------------------------
    // 19. Distance
    // -------------------------------------------------------------------------

    pub(in crate::v2::lower) fn lower_distance_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<(String, ValueType)> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Distance")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Distance::get()",
        )?;
        if chain.ctor != "to" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Distance constructor 'Distance::{}()' (expected 'Distance::to(target)')",
                    chain.ctor
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "Distance::get()",
        )?;
        let [target_arg] =
            expect_arity(chain.ctor_args, 1, chain.ctor_span, "Distance::to(target)")?
        else {
            unreachable!()
        };
        let mut from_arg: Option<&CallArg> = None;
        let mut temp_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Distance::{m}()"))?;
            match m {
                "from" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::from(obj)")? else {
                        unreachable!()
                    };
                    set_once(&mut from_arg, a, mspan, "Distance", "from")?;
                }
                "temp" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::temp(n)")? else {
                        unreachable!()
                    };
                    set_once(&mut temp_arg, a, mspan, "Distance", "temp")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Distance modifier '.{other}()' (expected '.from()' or '.temp()')"
                        ),
                    ));
                }
            }
        }
        self.lower_distance_core(target_arg, from_arg, temp_arg)
    }

    pub(super) fn lower_distance_into(
        &mut self,
        chain: &BuilderChain<'_>,
        out_arg: &CallArg,
    ) -> Result<()> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Distance")?;
        if chain.ctor != "to" {
            return Err(Error::at(
                chain.ctor_span,
                format!(
                    "unknown Distance constructor 'Distance::{}()' (expected 'Distance::to(target)')",
                    chain.ctor
                ),
            ));
        }
        let [target_arg] =
            expect_arity(chain.ctor_args, 1, chain.ctor_span, "Distance::to(target)")?
        else {
            unreachable!()
        };
        let mut from_arg: Option<&CallArg> = None;
        let mut temp_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Distance::{m}()"))?;
            match m {
                "from" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::from(obj)")? else {
                        unreachable!()
                    };
                    set_once(&mut from_arg, a, mspan, "Distance", "from")?;
                }
                "temp" => {
                    let [a] = expect_arity(args, 1, mspan, "Distance::temp(n)")? else {
                        unreachable!()
                    };
                    set_once(&mut temp_arg, a, mspan, "Distance", "temp")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Distance modifier '.{other}()' (expected '.from()' or '.temp()')"
                        ),
                    ));
                }
            }
        }
        self.lower_distance_into_place(out_arg, target_arg, from_arg, temp_arg)
    }
}
