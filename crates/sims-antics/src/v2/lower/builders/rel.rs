//! The `Rel` builder and its value form.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// `Rel::..column(c)` takes a relationship column: an integer constant, a variant of a
    /// `#[rel_row]` enum (`std::engine::RelColumn` is one), or a variant of a user enum. A
    /// constant of another `std` enum (`Direction::North`, `Direction::from_raw(3)`), or a
    /// bitflags constant, names something else, so it is refused; `c as i16` passes its number.
    ///
    /// A user enum without `#[rel_row]` (the file's own, or one it imports) still names
    /// columns, as it did before `#[rel_row]` (a file's own `RelColumn` stands for its own
    /// columns); requiring the attribute there is a follow-up
    /// (`docs/decisions/20261207-antics-v3-2-wave6b2-enums-and-names.md`).
    fn check_rel_column(&self, expr: &V2Expr) -> Result<()> {
        // The constant's type: a variant, a flags constant, or `T::from_raw(c)` (alone, or in a
        // `|` / `&` / `^` of flags), which is a `T` as much as a variant is.
        let ty = if let Some((key, _)) = self.try_eval_keyed_const_enum(expr)? {
            Some(ValueType::Enum(key))
        } else if let Some((key, _, _)) = self.try_eval_any_const_bitflag(expr)? {
            Some(ValueType::Bitflags(key))
        } else {
            self.engine_raw_const(expr)?.map(|(ty, _)| ty)
        };
        let other = match ty {
            Some(ValueType::Enum(key)) => match self.env.all_enums.get(&key) {
                Some(e) if !e.rel_row && key.starts_with("enum::std::") => {
                    Some(format!("enum '{}'", e.display_name))
                }
                _ => None,
            },
            Some(ty @ ValueType::Bitflags(_)) => {
                Some(format!("bitflags '{}'", self.env.display_value_type(&ty)))
            }
            _ => None,
        };
        match other {
            Some(what) => Err(Error::at(
                expr.span(),
                format!(
                    "'Rel::column(..)' takes a relationship column: a '#[rel_row]' enum's variant (such as 'RelColumn::Lifetime') or a number, not a constant of {what} (write 'as i16' to pass its number)"
                ),
            )),
            None => Ok(()),
        }
    }

    // -------------------------------------------------------------------------
    // 5. Rel (Relationship opcode 26 + OldRelationship opcode 24)
    // -------------------------------------------------------------------------

    pub(super) fn format_rel_builder(&mut self, chain: &BuilderChain<'_>) -> Result<Call> {
        reject_type_args(chain.ctor_type_args, chain.ctor_span, "Rel")?;
        reject_type_args(
            chain.terminal_type_args,
            chain.terminal_span,
            &format!("Rel::{}()", chain.terminal),
        )?;
        let (dir, other_arg): (u8, Option<&CallArg>) = match chain.ctor {
            "from_me" => {
                match chain.ctor_args {
                    [] => {}
                    [a] => {
                        if !matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                            return Err(Error::at(
                                a.span,
                                "Rel::from_me() targets 'stack_obj' (omit the argument or pass 'stack_obj')",
                            ));
                        }
                    }
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Rel::from_me() expects 0 arguments or 'stack_obj'",
                        ));
                    }
                }
                (0, None)
            }
            "to_me" => {
                match chain.ctor_args {
                    [] => {}
                    [a] => {
                        if !matches!(&a.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                            return Err(Error::at(
                                a.span,
                                "Rel::to_me() reads from 'stack_obj' (omit the argument or pass 'stack_obj')",
                            ));
                        }
                    }
                    _ => {
                        return Err(Error::at(
                            chain.ctor_span,
                            "Rel::to_me() expects 0 arguments or 'stack_obj'",
                        ));
                    }
                }
                (1, None)
            }
            "between" => {
                let [src, dst] = expect_arity(
                    chain.ctor_args,
                    2,
                    chain.ctor_span,
                    "Rel::between(src, dst)",
                )?
                else {
                    unreachable!()
                };
                if matches!(&src.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                    (2, Some(dst))
                } else if matches!(&dst.value, V2Expr::Ident(_, n) if n == "stack_obj") {
                    (3, Some(src))
                } else {
                    return Err(Error::at(
                        chain.ctor_span,
                        "Rel::between(src, dst) requires one argument to be 'stack_obj' (set 'stack_obj = ...;' first)",
                    ));
                }
            }
            other => {
                return Err(Error::at(
                    chain.ctor_span,
                    format!(
                        "unknown Rel constructor 'Rel::{other}()' (expected 'from_me', 'to_me', or 'between')"
                    ),
                ));
            }
        };

        let mut column_arg: Option<&CallArg> = None;
        let mut neighborhood = false;
        let mut legacy = false;
        let mut extra_flags_arg: Option<&CallArg> = None;
        let mut local_arg: Option<&CallArg> = other_arg;
        let mut explicit_local_arg: Option<&CallArg> = None;
        for &(m, args, targs, mspan) in &chain.modifiers {
            reject_type_args(targs, mspan, &format!("Rel::{m}()"))?;
            match m {
                "column" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::column(col)")? else {
                        unreachable!()
                    };
                    set_once(&mut column_arg, a, mspan, "Rel", "column")?;
                }
                "neighborhood" => {
                    expect_arity(args, 0, mspan, "Rel::neighborhood()")?;
                    if neighborhood {
                        return Err(Error::at(mspan, "duplicate 'Rel::neighborhood()' modifier"));
                    }
                    neighborhood = true;
                }
                "legacy" => {
                    expect_arity(args, 0, mspan, "Rel::legacy()")?;
                    if legacy {
                        return Err(Error::at(mspan, "duplicate 'Rel::legacy()' modifier"));
                    }
                    legacy = true;
                }
                "flags" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::flags(f)")? else {
                        unreachable!()
                    };
                    set_once(&mut extra_flags_arg, a, mspan, "Rel", "flags")?;
                }
                "local" => {
                    let [a] = expect_arity(args, 1, mspan, "Rel::local(var)")? else {
                        unreachable!()
                    };
                    set_once(&mut local_arg, a, mspan, "Rel", "local")?;
                    explicit_local_arg = Some(a);
                }
                other => {
                    return Err(Error::at(
                        mspan,
                        format!(
                            "unknown Rel modifier '.{other}()' (expected '.column()', '.neighborhood()', '.legacy()', '.flags()', or '.local()')"
                        ),
                    ));
                }
            }
        }

        let column = match column_arg {
            Some(a) => {
                self.check_rel_column(&a.value)?;
                self.eval_builtin_int(&a.value, "Rel column", 0, 255)?
            }
            None => 0,
        };
        let extra_flags = match extra_flags_arg {
            Some(a) => {
                let f = self.eval_builtin_int(&a.value, "Rel flags", 0, 255)?;
                if f & 0x01 != 0 {
                    return Err(Error::at(
                        a.span,
                        "Rel::flags() cannot set bit 0x01 (fail-if-missing); use '.try_get()' or '.try_set()' instead",
                    ));
                }
                if !legacy && f & 0x04 != 0 {
                    return Err(Error::at(
                        a.span,
                        "Rel::flags() cannot set bit 0x04 (write); use '.set()' or '.try_set()' instead",
                    ));
                }
                f
            }
            None => 0,
        };
        let (write, fail_if_missing, val_arg) = match chain.terminal {
            "get" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::get(&mut out)",
                )?
                else {
                    unreachable!()
                };
                (false, false, a)
            }
            "try_get" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::try_get(&mut out)",
                )?
                else {
                    unreachable!()
                };
                (false, true, a)
            }
            "set" => {
                let [a] =
                    expect_arity(chain.terminal_args, 1, chain.terminal_span, "Rel::set(val)")?
                else {
                    unreachable!()
                };
                (true, false, a)
            }
            "try_set" => {
                let [a] = expect_arity(
                    chain.terminal_args,
                    1,
                    chain.terminal_span,
                    "Rel::try_set(val)",
                )?
                else {
                    unreachable!()
                };
                (true, true, a)
            }
            other => {
                return Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown Rel terminal '.{other}()' (expected '.get()', '.try_get()', '.set()', or '.try_set()')"
                    ),
                ));
            }
        };

        if legacy {
            // Old Relationship (opcode 24): dir 2/3 always read param[0]; value goes through param[N].
            if let Some(larg) = explicit_local_arg {
                return Err(Error::at(
                    larg.span,
                    "Rel::legacy() (old_relationship) does not take '.local()'",
                ));
            }
            if let Some(oarg) = other_arg {
                let ok = self.builtin_param_index(&oarg.value)? == Some(0);
                if !ok {
                    return Err(Error::at(
                        oarg.span,
                        "Rel::between(...).legacy() always reads param[0] for directions 2 and 3; pass 'param[0]'",
                    ));
                }
            }
            let param_idx = if write {
                match self.builtin_param_index(&val_arg.value)? {
                    Some(idx) => i64::from(idx),
                    None => {
                        return Err(Error::at(
                            val_arg.span,
                            "Rel::legacy().set(...) expects a tree parameter (e.g. 'param[0]')",
                        ));
                    }
                }
            } else {
                let inner = require_mut_ref(val_arg, "Rel::legacy() output")?;
                if let V2Expr::Ident(ispan, name) = inner
                    && let Some(Binding::BhavParam { mutable: false, .. }) = self.lookup_var(name)
                {
                    return Err(Error::at(
                        *ispan,
                        format!(
                            "Rel::legacy().{}(): parameter '{name}' is immutable; declare it 'mut {name}' to write its word",
                            chain.terminal
                        ),
                    ));
                }
                match self.builtin_param_index(inner)? {
                    Some(idx) => i64::from(idx),
                    None => {
                        return Err(Error::at(
                            val_arg.span,
                            "Rel::legacy().get(&mut param[N]) expects '&mut param[N]'",
                        ));
                    }
                }
            };
            if !(-128..=127).contains(&param_idx) {
                return Err(Error::at(
                    val_arg.span,
                    format!("Rel::legacy() param index {param_idx} out of range -128..=127"),
                ));
            }
            if !write {
                // The read stores the value in the parameter word.
                self.forget_saved_self(&format!("param[{param_idx}]"));
            }
            let flags = extra_flags | i64::from(fail_if_missing) | if neighborhood { 2 } else { 0 };
            return Ok(Call::new("old_relationship")
                .key("write", write)
                .key("column", column)
                .key("param", param_idx)
                .key("dir", dir)
                .key("flags", flags));
        }

        let flags = extra_flags
            | i64::from(fail_if_missing)
            | if neighborhood { 2 } else { 0 }
            | if write { 4 } else { 0 };
        let value_air = if write {
            self.relationship_value_arg(&val_arg.value, true)?
        } else {
            let inner = require_mut_ref(val_arg, "Rel::get() / Rel::try_get()")?;
            let value = self.relationship_value_arg(inner, false)?;
            // The read stores the value there.
            self.forget_saved_self(&value);
            value
        };
        let mut call = Call::new("relationship")
            .key("column", column)
            .key("dir", dir)
            .key("flags", flags);
        if let Some(oarg) = local_arg {
            let loc = match &oarg.value {
                V2Expr::Ident(_, name) => match self.lookup_var(name) {
                    Some(Binding::Local { air_name, ty }) if ty.is_object_handle() => {
                        air_name.clone()
                    }
                    _ => self.builtin_local_arg(&oarg.value, "Rel local")?,
                },
                _ => self.builtin_local_arg(&oarg.value, "Rel local")?,
            };
            call = call.key("local", loc);
        }
        Ok(call.key("value", value_air))
    }

    /// Value-returning `Rel::...get() -> i16` (allocates a fresh local and returns its value).
    pub(super) fn lower_rel_value_builder(
        &mut self,
        chain: &BuilderChain<'_>,
    ) -> Result<(String, ValueType)> {
        if chain.modifiers.iter().any(|(m, _, _, _)| *m == "legacy") {
            return Err(Error::at(
                chain.terminal_span,
                "Rel::legacy().get() writes into a parameter; pass '&mut param[N]'",
            ));
        }
        let tmp = self.fresh("rel");
        self.emit_decl(&tmp);
        let synthetic_arg = CallArg {
            span: chain.terminal_span,
            value: V2Expr::MutRef {
                span: chain.terminal_span,
                inner: Box::new(V2Expr::Ident(chain.terminal_span, tmp.clone())),
            },
        };
        // Temporarily bind `tmp` as an i16 local so `format_rel_builder` resolves it directly.
        self.push_scope(ScopeFrame::block());
        self.bind_var(
            tmp.clone(),
            Binding::Local {
                air_name: tmp.clone(),
                ty: ValueType::I16,
            },
        );
        let synthetic = BuilderChain {
            noun: chain.noun,
            ctor: chain.ctor,
            ctor_span: chain.ctor_span,
            ctor_type_args: chain.ctor_type_args,
            ctor_args: chain.ctor_args,
            modifiers: chain.modifiers.clone(),
            terminal: "get",
            terminal_args: std::slice::from_ref(&synthetic_arg),
            terminal_type_args: chain.terminal_type_args,
            terminal_span: chain.terminal_span,
        };
        let res = self.format_rel_builder(&synthetic);
        let _ = self.pop_scope_and_run_cleanups();
        let prim = res?;
        self.emit_call(prim);
        Ok((tmp, ValueType::I16))
    }
}
