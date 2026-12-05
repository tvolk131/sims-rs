//! Inline return propagation, `if let Some` and `let Some ... else`.

use super::*;

pub(super) enum OptionPattern<'a> {
    Single(&'a str, Option<&'a V2Type>),
    Tuple(&'a [String]),
}

type BindingCall<'a> = (CallableSig, Span, &'a [CallArg], bool);

const TUPLE_BINDING_CALL: &str =
    "tuple destructuring requires a call returning 'Option<(...)>' with '#[ret(temp = [..])]'";
const TUPLE_LET_CALL: &str = "'let (..) = ..' requires a multi-return call followed by '?'";

impl<'a> TreeLowerer<'a> {
    /// `restore_stack` as for [`Self::emit_cancel_propagation`].
    pub(in crate::v2::lower) fn emit_inline_fn_return_propagation(
        &mut self,
        restore_stack: Option<Option<&str>>,
    ) -> Result<()> {
        if let Some(ret_flag) = self
            .active_inline_fn
            .as_ref()
            .and_then(|active| active.ret_flag.clone())
        {
            // If we're still inside an outer loop inside the inline fn (Wait: the inline fn's
            // own wrapper loop is at `fn_scope_depth`!), breaking out of an inner loop needs to
            // propagate upward until we exit the wrapper loop.
            self.line(format!("if {ret_flag} != 0 {{"));
            self.em.indent();
            if let Some(saved) = restore_stack {
                self.emit_loop_stack_restore(saved);
            }
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
        }
        Ok(())
    }

    /// The type a `{form} Some(name[: ann])` pattern binds for a result of type `inferred`.
    fn some_binding_type(
        &self,
        form: &str,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        inferred: ValueType,
    ) -> Result<ValueType> {
        let Some(ann) = ty_ann else {
            return Ok(inferred);
        };
        let expected =
            self.env
                .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
        if !types_compatible_for_assign(&expected, &inferred) {
            return Err(Error::at(
                span,
                format!(
                    "'{form} Some({name}: {})' does not match '{}' result",
                    self.env.display_value_type(&expected),
                    self.env.display_value_type(&inferred)
                ),
            ));
        }
        Ok(expected)
    }

    fn binding_callable<'b>(&mut self, init: &'b V2Expr) -> Result<Option<BindingCall<'b>>> {
        match init {
            V2Expr::Call {
                span,
                callee,
                type_args,
                args,
            } if type_args.is_empty() => Ok(self
                .resolve_callable(callee, *span)?
                .map(|sig| (sig, *span, args.as_slice(), false))),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                type_args,
                args,
            } if type_args.is_empty() && !is_self_builtin_method(method) => Ok(self
                .resolve_method_callable(receiver, method, *span)?
                .map(|(sig, wrap)| (sig, *span, args.as_slice(), wrap))),
            _ => Ok(None),
        }
    }

    fn tuple_binding_fields<'b>(
        &self,
        span: Span,
        names: &'b [String],
        sig: &CallableSig,
    ) -> Result<Vec<(&'b str, ValueType, u8)>> {
        let ResolvedReturnAbi::OptionTuple { fields } = &sig.ret else {
            return Err(Error::at(
                span,
                format!("{TUPLE_BINDING_CALL}, but {} does not", sig.display),
            ));
        };
        if names.len() != fields.len() {
            return Err(Error::at(
                span,
                format!(
                    "tuple pattern arity {} does not match return arity {}",
                    names.len(),
                    fields.len()
                ),
            ));
        }
        Ok(names
            .iter()
            .zip(fields)
            .filter(|(name, _)| name.as_str() != "_")
            .map(|(name, (ty, temp))| (name.as_str(), ty.clone(), *temp))
            .collect())
    }

    fn bind_option_temp(&mut self, name: &str, ty: ValueType, temp: u8) {
        let air_name = self.fresh(&format!("v_{name}"));
        self.emit_let(&air_name, &format!("temp[{temp}]"));
        self.record_option_alias(&air_name);
        self.bind_var(name.to_owned(), Binding::Local { air_name, ty });
    }

    pub(super) fn lower_tuple_let(
        &mut self,
        span: Span,
        names: &[String],
        init: &V2Expr,
    ) -> Result<()> {
        let V2Expr::Try { inner, .. } = init else {
            return Err(Error::at(span, TUPLE_LET_CALL));
        };
        let Some((sig, cspan, args, wrap)) = self.binding_callable(inner)? else {
            return Err(Error::at(span, TUPLE_LET_CALL));
        };
        let bindings = self.tuple_binding_fields(span, names, &sig)?;
        let call = self.prepare_callable_call(&sig, args, cspan)?;
        let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
        self.emit_try_fail_branch_restore(&call, saved.as_deref(), cspan)?;
        for (name, ty, temp) in bindings {
            self.bind_option_temp(name, ty, temp);
        }
        Ok(())
    }

    pub(super) fn lower_tuple_let_some(
        &mut self,
        span: Span,
        names: &[String],
        init: &V2Expr,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        if !stmts_unconditionally_diverge(
            else_body,
            self.env,
            &self.owner_module,
            self.in_object_scope,
        ) {
            return Err(Error::at(
                span,
                "'let Some((..)) = ... else { ... }' else-block must diverge (end with return, break, or continue)",
            ));
        }
        let Some((sig, cspan, args, wrap)) = self.binding_callable(init)? else {
            return Err(Error::at(span, TUPLE_BINDING_CALL));
        };
        let bindings = self.tuple_binding_fields(span, names, &sig)?;
        let call = self.prepare_callable_call(&sig, args, cspan)?;
        let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
        self.emit_option_else(&call, saved.as_deref(), else_body)?;
        for (name, ty, temp) in bindings {
            self.bind_option_temp(name, ty, temp);
        }
        Ok(())
    }

    fn emit_option_else(
        &mut self,
        call: &str,
        saved: Option<&str>,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        self.line(format!("if !{call} {{"));
        self.em.indent();
        if let Some(s) = saved {
            self.stack_op(mir::StackObjOp::Set(s));
        }
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.em.dedent();
        self.line("}".to_owned());
        if let Some(s) = saved {
            self.stack_op(mir::StackObjOp::Set(s));
        }
        r.and(p)
    }

    /// `if let Some(v) = f(..) { .. } else { .. }` on a `#[ret(temp = N)] -> Option<T>` tree:
    /// the call's true exit binds `v` to `temp[N]` for the then block only, and its false exit
    /// runs the else block. The same nodes and locals as `let Some(v) = f(..) else { .. }`.
    pub(super) fn lower_if_let_some(
        &mut self,
        span: Span,
        pattern: OptionPattern<'_>,
        init: &V2Expr,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        let Some((sig, cspan, args, wrap)) = self.binding_callable(init)? else {
            return Err(Error::at(
                span,
                match pattern {
                    OptionPattern::Single(..) => IF_LET_NEEDS_OPTION_TREE,
                    OptionPattern::Tuple(_) => TUPLE_BINDING_CALL,
                },
            ));
        };
        let bindings = match pattern {
            OptionPattern::Tuple(names) => self.tuple_binding_fields(span, names, &sig)?,
            OptionPattern::Single(name, ty_ann) => {
                let ResolvedReturnAbi::OptionValue { ty, temp } = &sig.ret else {
                    return Err(Error::at(
                        span,
                        format!(
                            "'if let Some({name}) = ..' needs a call returning 'Option<T>' with '#[ret(temp = N)]', but {} does not",
                            sig.display
                        ),
                    ));
                };
                let ty = self.some_binding_type("if let", span, name, ty_ann, ty.clone())?;
                vec![(name, ty, *temp)]
            }
        };
        let call = self.prepare_callable_call(&sig, args, cspan)?;
        let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
        if let Some(s) = &saved {
            let ok = self.fresh("opt_ok");
            self.line(format!("let {ok} = 0;"));
            self.line(format!("if {call} {{"));
            self.em.indent();
            self.emit_store(&ok, ":=", "1");
            self.em.dedent();
            self.line("}".to_owned());
            self.stack_op(mir::StackObjOp::Set(s));
            self.line(format!("if {ok} != 0 {{"));
        } else {
            self.line(format!("if {call} {{"));
        }
        self.em.indent();
        self.push_scope(ScopeFrame::block());
        for (name, ty, temp) in bindings {
            self.bind_option_temp(name, ty, temp);
        }
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        let r1 = self.lower_stmts(then_body);
        let p1 = self.pop_scope_and_run_cleanups();
        let after_then_stack_self = self.stack_obj_may_be_self;
        let after_then_cursor_moved = self.cursor_moved_here;
        self.em.dedent();
        if else_body.is_empty() {
            self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
            self.line("}".to_owned());
            return r1.and(p1);
        }
        self.stack_obj_may_be_self = before_stack_self;
        self.cursor_moved_here = before_cursor_moved;
        self.line("} else {".to_owned());
        self.em.indent();
        self.push_scope(ScopeFrame::block());
        let r2 = self.lower_stmts(else_body);
        let p2 = self.pop_scope_and_run_cleanups();
        let after_else_stack_self = self.stack_obj_may_be_self;
        let after_else_cursor_moved = self.cursor_moved_here;
        self.em.dedent();
        self.line("}".to_owned());
        self.stack_obj_may_be_self = after_then_stack_self || after_else_stack_self;
        self.cursor_moved_here = after_then_cursor_moved || after_else_cursor_moved;
        r1.and(p1).and(r2).and(p2)
    }

    pub(in crate::v2::lower) fn lower_let_some(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        if !stmts_unconditionally_diverge(
            else_body,
            self.env,
            &self.owner_module,
            self.in_object_scope,
        ) {
            return Err(Error::at(
                span,
                format!(
                    "'let Some({name}) = ... else {{ ... }}' else-block must diverge (end with return, break, or continue)"
                ),
            ));
        }
        // Form 1: `let Some(val) = obj.run_functional[_with_icon](kind [, args...]) else { ... };`
        if let V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } = init
            && matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            )
        {
            let change_icon = method == "run_functional_with_icon";
            let (ret_ty, saved_stack_obj) = self.emit_run_functional_let_some(
                receiver,
                type_args,
                args,
                *mspan,
                name,
                ty_ann,
                else_body,
                change_icon,
            )?;
            let air_name = self.fresh(&format!("v_{name}"));
            self.line(format!("let {air_name} = temp[0];"));
            self.emit_stack_restore(&saved_stack_obj);
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: ret_ty,
                },
            );
            return Ok(());
        }

        // Form 2: `let Some(obj) = CreateObject::new(GUID)...spawn() else { ... };`
        //      or `let Some(obj) = CreateObject::typed::<T>()...spawn() else { ... };`
        if let Some(chain) = self.extract_unshadowed_builder(init)
            && chain.noun == "CreateObject"
        {
            if chain.terminal == "spawn_into_stack" {
                return Err(Error::at(
                    chain.terminal_span,
                    "test CreateObject::...spawn_into_stack() as a condition to keep its result in stack_obj",
                ));
            }
            if chain.terminal != "spawn" {
                return Err(Error::at(
                    chain.terminal_span,
                    format!(
                        "unknown CreateObject terminal '.{}()' in 'let Some(...) = ... else {{ ... }}' (expected '.spawn()')",
                        chain.terminal
                    ),
                ));
            }
            if !chain.terminal_type_args.is_empty() {
                return Err(Error::at(
                    chain.terminal_span,
                    "CreateObject::spawn() does not accept type arguments (use CreateObject::typed::<T>())",
                ));
            }
            if !chain.terminal_args.is_empty() {
                return Err(Error::at(
                    chain.terminal_span,
                    "CreateObject::spawn() takes no arguments",
                ));
            }
            let (prim_air, inferred_ty) = self.format_create_object_builder(&chain)?;
            let final_ty = self.some_binding_type("let", span, name, ty_ann, inferred_ty)?;
            let saved_stack_obj = self.save_stack_obj_for_move();
            self.line(format!("if !{prim_air} {{"));
            self.em.indent();
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.em.dedent();
            self.line("}".to_owned());
            r.and(p)?;

            let air_name = self.fresh(&format!("v_{name}"));
            self.stack_op(mir::StackObjOp::Save(&air_name));
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name,
                    ty: final_ty,
                },
            );
            return Ok(());
        }

        // Form 3: `let Some(v) = f(..) else { ... };` or `let Some(v) = self.f(..) else { ... };`
        // on a `#[ret(temp = N)] -> Option<T>` tree: the call's false exit runs the else block,
        // and `v` is the value its true exit left in `temp[N]`.
        if let Some((sig, cspan, args, wrap)) = self.binding_callable(init)? {
            let ResolvedReturnAbi::OptionValue { ty, temp } = &sig.ret else {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}) = ..' needs a call returning 'Option<T>' with '#[ret(temp = N)]', but {} does not",
                        sig.display
                    ),
                ));
            };
            let temp = *temp;
            let final_ty = self.some_binding_type("let", span, name, ty_ann, ty.clone())?;
            let call = self.prepare_callable_call(&sig, args, cspan)?;
            let saved = self.begin_self_cursor_call(&sig, wrap, cspan)?;
            self.emit_option_else(&call, saved.as_deref(), else_body)?;
            self.bind_option_temp(name, final_ty, temp);
            return Ok(());
        }

        // Form 4: `let Some(obj) = find_best_object[::<T>](...) else { ... };`
        let V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } = init
        else {
            return Err(Error::at(
                span,
                "'let Some(x) = ... else { ... }' requires find_best_object(...), CreateObject::...spawn(), obj.run_functional(...), or a call returning 'Option<T>'",
            ));
        };
        let V2Expr::Ident(_, fname) = callee.as_ref() else {
            return Err(Error::at(
                span,
                "'let Some(x) = ... else { ... }' requires find_best_object(...), CreateObject::...spawn(), obj.run_functional(...), or a call returning 'Option<T>'",
            ));
        };

        // Typed `find_best_object::<T>(kind [, flags: f])`: runtime-checked against T's GUIDs so
        // a higher-scoring foreign object can NEVER be bound as T, AND a lower-scoring T is still
        // found via fallback `set_to_next(guid, T::lead_guid)` scan!
        if fname == "find_best_object" && !type_args.is_empty() {
            let plan = self.parse_find_best_object(type_args, args, span)?;
            let schema = plan
                .typed_schema
                .expect("non-empty type_args yields schema");
            let inferred_ty = ValueType::ObjectRef(schema.canonical_key.clone());
            let final_ty = if let Some(ann) = ty_ann {
                let expected = self.env.resolve_value_type(
                    ann,
                    &self.owner_module,
                    self.in_object_scope,
                    span,
                )?;
                if !types_compatible_for_assign(&expected, &inferred_ty) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'let Some({name}: {})' does not match '{}' result",
                            self.env.display_value_type(&expected),
                            self.env.display_value_type(&inferred_ty)
                        ),
                    ));
                }
                expected
            } else {
                inferred_ty
            };

            let found_var = self.fresh(&format!("v_{name}"));
            let raw_var = self.fresh("fbo_raw");
            let cand_var = self.fresh("fbo_cand");
            // The fallback skips a candidate whose score word (the one Find Best Object reads
            // for the kind) is 0, as the primitive does; any other score is eligible.
            let score_field = match plan.kind_name.as_str() {
                "prep" => Some("stack.prep_score".to_owned()),
                "cook" => Some("stack.cook_score".to_owned()),
                kind => match crate::parser::function_kind(kind).map(|k| k.search) {
                    Some(crate::parser::FunctionSearch::Score(word)) => {
                        Some(format!("stack.data[{word}]"))
                    }
                    _ => None,
                },
            };
            let guard_summary = schema
                .functionals
                .get(&plan.kind_name)
                .map_or(FunctionalGuardSummary::Complex, |s| s.guard);
            let allow_fallback = !matches!(guard_summary, FunctionalGuardSummary::Complex);
            self.line(format!("let {found_var} = 0;"));
            let saved_stack_obj = self.save_stack_obj_for_move();
            self.line(format!("if {} {{", plan.prim_air));
            self.em.indent();
            self.stack_op(mir::StackObjOp::Save(&raw_var));
            self.line(format!("let {cand_var} = 0;"));
            let best_var = if allow_fallback && score_field.is_some() {
                let b = self.fresh("fbo_best");
                self.line(format!("let {b} = 0;"));
                Some(b)
            } else {
                None
            };
            self.line(format!(
                "while set_to_next(guid, {:#010x}, dest: {cand_var}) {{",
                schema.lead_guid
            ));
            self.em.indent();
            self.line(format!("if {cand_var} == {raw_var} {{"));
            self.em.indent();
            self.emit_store(&found_var, ":=", &cand_var);
            self.line("break;".to_owned());
            self.em.dedent();
            self.line("}".to_owned());
            if allow_fallback {
                self.stack_op(mir::StackObjOp::Set(&cand_var));
                self.line("if stack.in_use == 0 {".to_owned());
                self.em.indent();
                self.line("if !stack.data[8] flag_test 10 {".to_owned());
                self.em.indent();
                let mut extra_blocks = 0usize;
                if (plan.flags & 4) != 0 {
                    self.line("if stack.room == my.room {".to_owned());
                    self.em.indent();
                    extra_blocks += 1;
                }
                if let FunctionalGuardSummary::AttrBool {
                    attr_index,
                    expect_true,
                } = guard_summary
                {
                    let cond = if expect_true {
                        format!("stack.attr[{attr_index}] != 0")
                    } else {
                        format!("stack.attr[{attr_index}] == 0")
                    };
                    self.line(format!("if {cond} {{"));
                    self.em.indent();
                    extra_blocks += 1;
                }
                if let (Some(sf), Some(bvar)) = (score_field.as_deref(), &best_var) {
                    self.line(format!("if {sf} != 0 {{"));
                    self.em.indent();
                    self.line(format!("if {found_var} == 0 {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.em.dedent();
                    self.line(format!("}} else if {sf} > {bvar} {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                } else {
                    self.line(format!("if {found_var} == 0 {{"));
                    self.em.indent();
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                for _ in 0..extra_blocks {
                    self.em.dedent();
                    self.line("}".to_owned());
                }
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
            }
            self.em.dedent();
            self.line("}".to_owned());

            // Multi-tile object support: if the VM's winner was a non-lead tile of T, accept it too.
            for &tile_guid in &schema.tile_guids {
                if tile_guid == schema.lead_guid {
                    continue;
                }
                let tchk = self.fresh("fbo_tile");
                self.line(format!("if {found_var} != {raw_var} {{"));
                self.em.indent();
                self.line(format!("let {tchk} = 0;"));
                self.line(format!(
                    "while set_to_next(guid, {tile_guid:#010x}, dest: {tchk}) {{"
                ));
                self.em.indent();
                self.line(format!("if {tchk} == {raw_var} {{"));
                self.em.indent();
                self.emit_store(&found_var, ":=", &raw_var);
                self.line("break;".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
                self.em.dedent();
                self.line("}".to_owned());
            }
            self.em.dedent();
            self.line("}".to_owned());

            self.line(format!("if {found_var} == 0 {{"));
            self.em.indent();
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.em.dedent();
            self.line("}".to_owned());
            r.and(p)?;

            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            if schema.canonical_key == self.env.self_object_key {
                self.record_self_alias(&found_var);
            }
            self.bind_var(
                name.to_owned(),
                Binding::Local {
                    air_name: found_var,
                    ty: final_ty,
                },
            );
            return Ok(());
        }

        let (prim_air, inferred_ty) = match fname.as_str() {
            "find_best_object" => {
                let plan = self.parse_find_best_object(type_args, args, span)?;
                (plan.prim_air, ValueType::ObjectId)
            }
            other => {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}) = {other}(...)' is not supported (expected 'find_best_object', 'CreateObject::...spawn()', 'obj.run_functional', or a call returning 'Option<T>')"
                    ),
                ));
            }
        };
        let final_ty = if let Some(ann) = ty_ann {
            let expected =
                self.env
                    .resolve_value_type(ann, &self.owner_module, self.in_object_scope, span)?;
            if !types_compatible_for_assign(&expected, &inferred_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "'let Some({name}: {})' does not match '{}' result",
                        self.env.display_value_type(&expected),
                        self.env.display_value_type(&inferred_ty)
                    ),
                ));
            }
            expected
        } else {
            inferred_ty
        };

        let saved_stack_obj = self.save_stack_obj_for_move();
        self.line(format!("if !{prim_air} {{"));
        self.em.indent();
        self.emit_restore_stack_obj(saved_stack_obj.as_deref());
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.em.dedent();
        self.line("}".to_owned());
        r.and(p)?;

        let air_name = self.fresh(&format!("v_{name}"));
        self.stack_op(mir::StackObjOp::Save(&air_name));
        self.emit_restore_stack_obj(saved_stack_obj.as_deref());
        self.bind_var(
            name.to_owned(),
            Binding::Local {
                air_name,
                ty: final_ty,
            },
        );
        Ok(())
    }
}
