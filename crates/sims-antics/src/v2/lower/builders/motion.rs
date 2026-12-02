//! Slot parameter words and the `Route`, `Snap` and `GoToRelative` builders.

use super::*;

impl<'a> TreeLowerer<'a> {
    // -------------------------------------------------------------------------
    // 2. Route
    // -------------------------------------------------------------------------

    /// The argument word `Snap::to(x)` / `Route::to(x)` reads its slot number from: `x` an
    /// argument word's name. A name that also names a routing slot (a `Slot` binding or an
    /// object slot) is that slot, as it was before parameters could name one.
    fn slot_arg_param_word(&self, expr: &V2Expr) -> Option<i64> {
        if let V2Expr::Ident(_, name) = expr
            && (matches!(self.lookup_var(name), Some(Binding::Slot(_)))
                || self.env.slots.contains_key(name))
        {
            return None;
        }
        self.param_word_index(expr)
    }

    /// The parameter word `index` that `Snap::to(name)` / `Route::to(name)` reads its slot
    /// number from, checked against the frame's arguments as `param[N]` is, and counted
    /// among the words the tree uses (a functional's header declares them).
    fn slot_param_word(&mut self, index: i64, span: Span) -> Result<u16> {
        match u16::try_from(index) {
            Ok(i) if usize::from(i) < self.frame_args => {
                self.note_param_word(usize::from(i));
                Ok(i)
            }
            _ => Err(Error::at(
                span,
                format!(
                    "param[{index}] is outside this tree's {} argument(s) (declare the parameter or pin '#[frame(args = N)]')",
                    self.frame_args
                ),
            )),
        }
    }

    pub(super) fn format_route_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Route")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "Route::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Route terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Route::run()")?;
        let (source, slot_idx) = match chain.ctor {
            "to" => {
                let [a] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Route::to(slot)")?
                else {
                    unreachable!()
                };
                // A parameter (`Route::to(arg_1)`) holds the slot number: source 0 reads it
                // from that word, as `Route::to_param(1)` does.
                match self.slot_arg_param_word(&a.value) {
                    Some(i) => (0i64, self.slot_param_word(i, a.value.span())?),
                    None => (1i64, self.resolve_slot_expr(&a.value)?),
                }
            }
            "to_global" => {
                let [a] = expect_arity(
                    chain.ctor_args,
                    1,
                    chain.ctor_span,
                    "Route::to_global(slot)",
                )?
                else {
                    unreachable!()
                };
                (2i64, self.resolve_slot_expr(&a.value)?)
            }
            "to_param" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Route::to_param(slot)")?
                else {
                    unreachable!()
                };
                (0i64, self.resolve_slot_expr(&a.value)?)
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Route constructor 'Route::{other}()' (expected 'to', 'to_global', or 'to_param')"
                    ),
                ));
            }
        };
        let mut flags_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Route::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Route::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Route", "flags")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Route modifier '.{other}()' (expected '.flags()')"),
                    ));
                }
            }
        }
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Route flags", 0, 255)?,
            None => 0,
        };
        let mut out = format!("route_to({slot_idx}");
        if flags != 0 {
            out.push_str(&format!(", flags: {flags}"));
        }
        if source != 1 {
            out.push_str(&format!(", source: {source}"));
        }
        out.push(')');
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 3. Snap
    // -------------------------------------------------------------------------

    pub(super) fn format_snap_builder(&mut self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Snap")?;
        reject_type_args(chain.terminal_type_args, chain.terminal_span, "Snap::run()")?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown Snap terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(chain.terminal_args, 0, chain.terminal_span, "Snap::run()")?;
        self.check_prim_self_effect("snap", PrimSelfEffect::MutatesBoth, chain.terminal_span)?;
        let (mode, slot_idx) = match chain.ctor {
            "to" => {
                let [a] = expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to(slot)")?
                else {
                    unreachable!()
                };
                // A parameter (`Snap::to(arg_1)`) holds the slot number: mode 0 reads it from
                // that word, as `Snap::to_param(1)` does.
                match self.slot_arg_param_word(&a.value) {
                    Some(i) => (0i64, self.slot_param_word(i, a.value.span())?),
                    None => (3i64, self.resolve_slot_expr(&a.value)?),
                }
            }
            "to_global" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to_global(slot)")?
                else {
                    unreachable!()
                };
                (4i64, self.resolve_slot_expr(&a.value)?)
            }
            "to_param" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "Snap::to_param(slot)")?
                else {
                    unreachable!()
                };
                (0i64, self.resolve_slot_expr(&a.value)?)
            }
            "into_container" => {
                let slot = match chain.ctor_args {
                    [] => 0u16,
                    [a] => self.resolve_slot_expr(&a.value)?,
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Snap::into_container() expects 0 or 1 slot argument",
                        ));
                    }
                };
                (1i64, slot)
            }
            "in_front" => {
                let slot = match chain.ctor_args {
                    [] => 0u16,
                    [a] => self.resolve_slot_expr(&a.value)?,
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Snap::in_front() expects 0 or 1 slot argument",
                        ));
                    }
                };
                (2i64, slot)
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Snap constructor 'Snap::{other}()' (expected 'to', 'to_global', 'to_param', 'into_container', or 'in_front')"
                    ),
                ));
            }
        };
        let mut flags_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Snap::{m}()"))?;
            match m {
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Snap::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut flags_arg, a, mspan, "Snap", "flags")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!("unknown Snap modifier '.{other}()' (expected '.flags()')"),
                    ));
                }
            }
        }
        let flags = match flags_arg {
            Some(a) => self.eval_builtin_int(&a.value, "Snap flags", 0, 255)?,
            None => 0,
        };
        let mut out = format!("snap({slot_idx}");
        if flags != 0 {
            out.push_str(&format!(", flags: {flags}"));
        }
        if mode != 3 {
            out.push_str(&format!(", mode: {mode}"));
        }
        out.push(')');
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // 4. GoToRelative
    // -------------------------------------------------------------------------

    pub(super) fn format_go_to_relative_builder(&self, chain: &BuilderChain<'_>) -> Result<String> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "GoToRelative")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            "GoToRelative::run()",
        )?;
        if chain.terminal != "run" {
            return Err(Error::at(
                chain.terminal_span,
                format!(
                    "unknown GoToRelative terminal '.{}()' (expected '.run()')",
                    chain.terminal
                ),
            ));
        }
        expect_arity(
            chain.terminal_args,
            0,
            chain.terminal_span,
            "GoToRelative::run()",
        )?;
        let location = match chain.ctor {
            "at" => {
                let [a] =
                    expect_arity(chain.ctor_args, 1, chain.ctor_span, "GoToRelative::at(loc)")?
                else {
                    unreachable!()
                };
                self.eval_builtin_int(&a.value, "GoToRelative location", -128, 127)?
            }
            "in_front" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::in_front()",
                )?;
                0
            }
            "behind" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::behind()",
                )?;
                4
            }
            "anywhere_near" => {
                expect_arity(
                    chain.ctor_args,
                    0,
                    chain.ctor_span,
                    "GoToRelative::anywhere_near()",
                )?;
                -1
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown GoToRelative constructor 'GoToRelative::{other}()' (expected 'at', 'in_front', 'behind', or 'anywhere_near')"
                    ),
                ));
            }
        };
        let mut facing_arg: Option<&CallArg> = None;
        let mut options_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("GoToRelative::{m}()"))?;
            match m {
                "facing" => {
                    let [a] = expect_arity(args, 1, mspan, "GoToRelative::facing(dir)")? else {
                        unreachable!()
                    };
                    set_once(&mut facing_arg, a, mspan, "GoToRelative", "facing")?;
                }
                "options" | "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "GoToRelative::options(flags)")? else {
                        unreachable!()
                    };
                    set_once(&mut options_arg, a, mspan, "GoToRelative", "options")?;
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown GoToRelative modifier '.{other}()' (expected '.facing()' or '.options()')"
                        ),
                    ));
                }
            }
        }
        let facing = match facing_arg {
            Some(a) => self.eval_builtin_int(&a.value, "GoToRelative facing", 0, 255)?,
            None => 0,
        };
        let options = match options_arg {
            Some(a) => self.eval_builtin_int(&a.value, "GoToRelative options", 0, 255)?,
            None => 0,
        };
        Ok(format!(
            "go_to_relative(location: {location}, facing: {facing}, options: {options})"
        ))
    }
}
