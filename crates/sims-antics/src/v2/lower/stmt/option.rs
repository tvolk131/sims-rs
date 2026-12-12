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
            self.open_if(mir::Cond::cmp(&ret_flag, "!=", mir::Opnd::Int(0)));
            if let Some(saved) = restore_stack {
                self.emit_loop_stack_restore(saved);
            }
            self.emit(mir::Inst::brk(None));
            self.close();
        }
        Ok(())
    }

    /// The type a `{form} Some(name[: ann])` pattern binds for a result of type `inferred`.
    pub(super) fn some_binding_type(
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

    /// Whether `e` calls a tree returning `Option<T>` with `#[ret(temp = N)]`.
    pub(in crate::v2::lower) fn returns_option_value(&mut self, e: &V2Expr) -> Result<bool> {
        Ok(self
            .binding_callable(e)?
            .is_some_and(|(sig, ..)| matches!(sig.ret, ResolvedReturnAbi::OptionValue { .. })))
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
        // A hidden binding (`unwrap_or`'s, spelled with `<`) names its local by its letters.
        let letters: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let air_name = self.fresh(&format!("v_{letters}"));
        self.emit_let(&air_name, format!("temp[{temp}]"));
        self.record_option_alias(&air_name);
        self.bind_var(name.to_owned(), Binding::Local { air_name, ty });
    }

    /// The word `m.holder()` reads on a `Mutex<ObjectId>` field `m` (0 while free), when
    /// `init` is that call.
    fn mutex_holder_word(&mut self, init: &V2Expr) -> Result<Option<String>> {
        let Some((receiver, method, args, span, inner)) = self.mutex_method(init)? else {
            return Ok(None);
        };
        if method != "holder" {
            return Ok(None);
        }
        if inner != MutexInner::ObjectId {
            return Err(Error::at(
                span,
                "'holder()' is a 'Mutex<ObjectId>' method: a 'Mutex<()>' records no holder (test it with 'is_locked()')",
            ));
        }
        if !args.is_empty() {
            return Err(Error::at(span, "'holder()' takes no argument"));
        }
        let (lval, _) = self.resolve_mutex_place(receiver, "holder")?;
        let (word, _) = self.read_lvalue(&lval)?;
        Ok(Some(word))
    }

    /// `if let Some(h) = m.holder() { .. } else { .. }` on a `Mutex<ObjectId>` field `m`.
    /// Out of line (as [`Self::lower_let_holder`]) to keep [`Self::lower_if_let_some`]'s
    /// recursive frame small.
    #[inline(never)]
    fn lower_if_let_holder(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        then_body: &[V2Stmt],
        else_body: &[V2Stmt],
    ) -> Result<()> {
        let word = self.mutex_holder_word(init)?.expect("a holder() call");
        let ty = self.some_binding_type("if let", span, name, ty_ann, ValueType::ObjectId)?;
        let air_name = self.fresh(&format!("v_{name}"));
        self.emit_let(&air_name, word);
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        self.open_if(mir::Cond::cmp(&air_name, "!=", mir::Opnd::Int(0)));
        self.push_scope(ScopeFrame {
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        });
        self.bind_var(name.to_owned(), Binding::Local { air_name, ty });
        let r1 = self.lower_stmts(then_body);
        let p1 = self.pop_scope_and_run_cleanups();
        let after_then_stack_self = self.stack_obj_may_be_self;
        let after_then_cursor_moved = self.cursor_moved_here;
        if else_body.is_empty() {
            self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
            self.close();
            return r1.and(p1);
        }
        self.stack_obj_may_be_self = before_stack_self;
        self.cursor_moved_here = before_cursor_moved;
        self.open_else();
        self.push_scope(ScopeFrame {
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        });
        let r2 = self.lower_stmts(else_body);
        let p2 = self.pop_scope_and_run_cleanups();
        self.close();
        self.stack_obj_may_be_self |= after_then_stack_self;
        self.cursor_moved_here |= after_then_cursor_moved;
        r1.and(p1).and(r2).and(p2)
    }

    /// `let Some(h) = m.holder() else { .. };` on a `Mutex<ObjectId>` field `m`.
    #[inline(never)]
    fn lower_let_holder(
        &mut self,
        span: Span,
        name: &str,
        ty_ann: Option<&V2Type>,
        init: &V2Expr,
        else_body: &[V2Stmt],
    ) -> Result<()> {
        let word = self.mutex_holder_word(init)?.expect("a holder() call");
        let ty = self.some_binding_type("let", span, name, ty_ann, ValueType::ObjectId)?;
        let air_name = self.fresh(&format!("v_{name}"));
        self.emit_let(&air_name, word);
        let before_stack_self = self.stack_obj_may_be_self;
        let before_cursor_moved = self.cursor_moved_here;
        self.open_if(mir::Cond::cmp(&air_name, "==", mir::Opnd::Int(0)));
        self.push_scope(ScopeFrame {
            owner_glue_id: self.current_glue_id,
            ..ScopeFrame::block()
        });
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.close();
        self.stack_obj_may_be_self = before_stack_self;
        self.cursor_moved_here = before_cursor_moved;
        r.and(p)?;
        self.bind_var(name.to_owned(), Binding::Local { air_name, ty });
        Ok(())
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
        self.emit_try_fail_branch_restore(&call, saved.as_deref(), cspan, true)?;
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
        self.open_if(mir::Cond::negate(call));
        if let Some(s) = saved {
            self.stack_op(mir::StackObjOp::Set(s));
        }
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.close();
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
        if let OptionPattern::Single(name, ty_ann) = pattern
            && self
                .mutex_method(init)?
                .is_some_and(|(_, m, ..)| m == "holder")
        {
            return self.lower_if_let_holder(span, name, ty_ann, init, then_body, else_body);
        }
        if let Some(ty) = self.option_helper_some_type(init)? {
            let OptionPattern::Single(name, ty_ann) = pattern else {
                return Err(Error::at(span, TUPLE_BINDING_CALL));
            };
            return self
                .lower_if_let_option_helper(span, name, ty_ann, init, ty, then_body, else_body);
        }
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
            self.emit_let(&ok, mir::Opnd::Int(0));
            self.open_if(&call);
            self.emit_store(&ok, ":=", "1");
            self.close();
            self.stack_op(mir::StackObjOp::Set(s));
            self.open_if(mir::Cond::cmp(&ok, "!=", mir::Opnd::Int(0)));
        } else {
            self.open_if(&call);
        }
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
        if else_body.is_empty() {
            self.stack_obj_may_be_self = before_stack_self || after_then_stack_self;
            self.cursor_moved_here = before_cursor_moved || after_then_cursor_moved;
            self.close();
            return r1.and(p1);
        }
        self.stack_obj_may_be_self = before_stack_self;
        self.cursor_moved_here = before_cursor_moved;
        self.open_else();
        self.push_scope(ScopeFrame::block());
        let r2 = self.lower_stmts(else_body);
        let p2 = self.pop_scope_and_run_cleanups();
        let after_else_stack_self = self.stack_obj_may_be_self;
        let after_else_cursor_moved = self.cursor_moved_here;
        self.close();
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
        // `let Some(h) = m.holder() else { .. };` on a `Mutex<ObjectId>`: the holder's ID, or
        // the `else` while the mutex is free.
        if self
            .mutex_method(init)?
            .is_some_and(|(_, m, ..)| m == "holder")
        {
            return self.lower_let_holder(span, name, ty_ann, init, else_body);
        }
        // `let Some(v) = self.pick(..) else { .. };` on a `-> Option<T>` helper: `v` is the
        // local the helper's `Some` stored, from here on.
        if let Some(ty) = self.option_helper_some_type(init)? {
            let ty = self.some_binding_type("let", span, name, ty_ann, ty)?;
            let not_some = V2Expr::Unary {
                span,
                op: V2UnaryOp::Not,
                inner: Box::new(init.clone()),
            };
            let slot = self.with_option_slot(&ty, |c| {
                c.lower_desugared_stmt(&V2Stmt::If {
                    span,
                    cond: not_some,
                    then_body: else_body.to_vec(),
                    else_body: Vec::new(),
                })
            })?;
            self.bind_var(name.to_owned(), Binding::Local { air_name: slot, ty });
            return Ok(());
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
            self.emit_let(&air_name, "temp[0]");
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
            self.open_if(mir::Cond::negate(prim_air));
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.close();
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
            self.emit_let(&found_var, mir::Opnd::Int(0));
            let saved_stack_obj = self.save_stack_obj_for_move();
            self.open_if(plan.prim);
            self.stack_op(mir::StackObjOp::Save(&raw_var));
            self.emit_let(&cand_var, mir::Opnd::Int(0));
            let best_var = if allow_fallback && score_field.is_some() {
                let b = self.fresh("fbo_best");
                self.emit_let(&b, mir::Opnd::Int(0));
                Some(b)
            } else {
                None
            };
            self.open_while(
                None,
                format!(
                    "set_to_next(guid, {:#010x}, dest: {cand_var})",
                    schema.lead_guid
                ),
            );
            self.open_if(mir::Cond::cmp(&cand_var, "==", &raw_var));
            self.emit_store(&found_var, ":=", &cand_var);
            self.emit(mir::Inst::brk(None));
            self.close();
            if allow_fallback {
                self.stack_op(mir::StackObjOp::Set(&cand_var));
                self.open_if(mir::Cond::cmp("stack.in_use", "==", mir::Opnd::Int(0)));
                self.open_if(mir::Cond::negate(mir::Cond::cmp(
                    "stack.data[8]",
                    "flag_test",
                    mir::Opnd::Int(10),
                )));
                let mut extra_blocks = 0usize;
                if (plan.flags & 4) != 0 {
                    self.open_if(mir::Cond::cmp("stack.room", "==", "my.room"));
                    extra_blocks += 1;
                }
                if let FunctionalGuardSummary::AttrBool {
                    attr_index,
                    expect_true,
                } = guard_summary
                {
                    let cond = mir::Cond::cmp(
                        mir::Opnd::stack_attr(attr_index),
                        if expect_true { "!=" } else { "==" },
                        mir::Opnd::Int(0),
                    );
                    self.open_if(&cond);
                    extra_blocks += 1;
                }
                if let (Some(sf), Some(bvar)) = (score_field.as_deref(), &best_var) {
                    self.open_if(mir::Cond::cmp(sf, "!=", mir::Opnd::Int(0)));
                    self.open_if(mir::Cond::cmp(&found_var, "==", mir::Opnd::Int(0)));
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.else_if(mir::Cond::cmp(sf, ">", bvar));
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.emit_store(bvar, ":=", sf);
                    self.close();
                    self.close();
                } else {
                    self.open_if(mir::Cond::cmp(&found_var, "==", mir::Opnd::Int(0)));
                    self.emit_store(&found_var, ":=", &cand_var);
                    self.close();
                }
                for _ in 0..extra_blocks {
                    self.close();
                }
                self.close();
                self.close();
            }
            self.close();

            // Multi-tile object support: if the VM's winner was a non-lead tile of T, accept it too.
            for &tile_guid in &schema.tile_guids {
                if tile_guid == schema.lead_guid {
                    continue;
                }
                let tchk = self.fresh("fbo_tile");
                self.open_if(mir::Cond::cmp(&found_var, "!=", &raw_var));
                self.emit_let(&tchk, mir::Opnd::Int(0));
                self.open_while(
                    None,
                    format!("set_to_next(guid, {tile_guid:#010x}, dest: {tchk})"),
                );
                self.open_if(mir::Cond::cmp(&tchk, "==", &raw_var));
                self.emit_store(&found_var, ":=", &raw_var);
                self.emit(mir::Inst::brk(None));
                self.close();
                self.close();
                self.close();
            }
            self.close();

            self.open_if(mir::Cond::cmp(&found_var, "==", mir::Opnd::Int(0)));
            self.emit_restore_stack_obj(saved_stack_obj.as_deref());
            self.push_scope(ScopeFrame::block());
            let r = self.lower_stmts(else_body);
            let p = self.pop_scope_and_run_cleanups();
            self.close();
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
                (plan.prim, ValueType::ObjectId)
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
        self.open_if(mir::Cond::negate(prim_air));
        self.emit_restore_stack_obj(saved_stack_obj.as_deref());
        self.push_scope(ScopeFrame::block());
        let r = self.lower_stmts(else_body);
        let p = self.pop_scope_and_run_cleanups();
        self.close();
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

/// The `Option` adapters a call returning `Option<T>` takes (`f(..).unwrap_or(0)`).
pub(in crate::v2) const OPTION_ADAPTERS: [&str; 4] =
    ["unwrap_or", "unwrap_or_else", "is_some", "is_none"];

/// `recv.method(args)` when `method` is an `Option` adapter: its span, receiver, method and
/// arguments (`None` if it has type arguments, which no adapter takes; the caller reports it).
fn option_adapter(e: &V2Expr) -> Option<(Span, &V2Expr, &str, &[CallArg], bool)> {
    let V2Expr::MethodCall {
        span,
        receiver,
        method,
        type_args,
        args,
    } = e
    else {
        return None;
    };
    // Only a call's result takes an adapter: `self.is_some(sim)` is the object's own method.
    // A literal has no methods, so it keeps the adapter's diagnostic.
    let receiver_ok = matches!(
        receiver.without_unsafe(),
        V2Expr::Call { .. } | V2Expr::MethodCall { .. }
    ) || is_literal(receiver);
    if !receiver_ok {
        return None;
    }
    OPTION_ADAPTERS.contains(&method.as_str()).then_some((
        *span,
        &**receiver,
        method.as_str(),
        args.as_slice(),
        !type_args.is_empty(),
    ))
}

/// Whether `e` is `.unwrap_or(..)` or `.unwrap_or_else(..)` (well formed or not).
pub(in crate::v2::lower) fn is_unwrap_adapter(e: &V2Expr) -> bool {
    option_adapter(e).is_some_and(|(_, _, m, _, _)| m.starts_with("unwrap_or"))
}

/// The hidden name an `unwrap_or` binds its destination and its `Some` value to (no
/// identifier is spelled with `<`).
const UNWRAP_DEST: &str = "<unwrap_or dest>";
const UNWRAP_SOME: &str = "<unwrap_or some>";
const UNWRAP_VALUE: &str = "<unwrap_or value>";

/// Whether `e` holds anything with an effect of its own that the lowered `unwrap_or`, whose
/// default is evaluated only on `None`, would skip where Rust runs it (after the call, as
/// here): a call, a `?`, a block, a closure, or a `/` or `%` that may trap.
fn has_effects(e: &V2Expr) -> bool {
    let mut found = false;
    crate::v2::specialize::visit_expr(e, &mut |x| {
        found |= matches!(
            x,
            V2Expr::Call { .. }
                | V2Expr::MethodCall { .. }
                | V2Expr::Try { .. }
                | V2Expr::Block { .. }
                | V2Expr::Closure { .. }
                | V2Expr::Binary {
                    op: V2BinOp::Div | V2BinOp::Mod,
                    ..
                }
        );
    });
    found
}

/// A literal: an integer (negated or not) or a `bool`.
fn is_literal(e: &V2Expr) -> bool {
    match e {
        V2Expr::Int(..) | V2Expr::Bool(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(**inner, V2Expr::Int(..)),
        _ => false,
    }
}

/// Whether the statement's own expressions (and its closures' tests) hold an `Option` test
/// (`.is_some()` / `.is_none()`).
fn holds_option_test(s: &V2Stmt) -> bool {
    let mut found = false;
    for e in crate::v2::specialize::stmt_exprs(s) {
        crate::v2::specialize::visit_expr(e, &mut |x| {
            if let Some((_, _, m, _, _)) = option_adapter(x) {
                found |= m.starts_with("is_");
            }
            if let V2Expr::Closure { body, .. } = x {
                found |= body.iter().any(holds_option_test);
            }
        });
    }
    found
}

impl TreeLowerer<'_> {
    /// The `Some` type of an `Option` adapter's receiver, checked: a call to a tree returning
    /// `Option<..>` or to a `-> Option<T>` helper, with no type arguments on the adapter. The
    /// type is required for `T` adapters (`unwrap_or`); a tuple `Option` (`None` here) takes
    /// only the tests.
    fn option_adapter_call(
        &mut self,
        span: Span,
        receiver: &V2Expr,
        method: &str,
        has_type_args: bool,
        value: bool,
    ) -> Result<Option<ValueType>> {
        if has_type_args {
            return Err(Error::at(
                span,
                format!("'.{method}()' takes no type arguments"),
            ));
        }
        if crate::v2::cursor::first_find(receiver).is_some() {
            return Err(Error::at(span, crate::v2::cursor::FIRST_USES));
        }
        if crate::v2::cursor::spawn_find(receiver) {
            return Err(Error::at(span, crate::v2::cursor::SPAWN_USES));
        }
        if crate::v2::cursor::set_find(receiver).is_some() {
            return Err(Error::at(span, crate::v2::cursor::FIND_USES));
        }
        if let Some(ty) = self.option_helper_some_type(receiver)? {
            return Ok(Some(ty));
        }
        let parens = if value { "(..)" } else { "()" };
        let needs = if value {
            "'Option<T>' with '#[ret(temp = N)]'"
        } else {
            "'Option<..>'"
        };
        let Some(call) = self.binding_callable(receiver)? else {
            return Err(Error::at(
                span,
                format!(
                    "'.{method}{parens}' needs a call to a tree or helper returning {needs} (bind other values with 'if let' / 'let Some(v) = .. else {{ .. }}')"
                ),
            ));
        };
        match &call.0.ret {
            ResolvedReturnAbi::OptionValue { ty, .. } => Ok(Some(ty.clone())),
            ResolvedReturnAbi::OptionTuple { .. } if !value => Ok(None),
            _ => Err(Error::at(
                span,
                format!(
                    "'.{method}{parens}' needs a call returning {needs}, but {} does not",
                    call.0.display
                ),
            )),
        }
    }

    /// The default an `unwrap_or(d)` / `unwrap_or_else(|| d)` gives on `None`.
    fn unwrap_default<'b>(
        &self,
        span: Span,
        method: &str,
        args: &'b [CallArg],
    ) -> Result<&'b V2Expr> {
        let [arg] = args else {
            return Err(Error::at(
                span,
                format!("'.{method}(..)' takes one argument"),
            ));
        };
        if method == "unwrap_or" {
            if has_effects(&arg.value) {
                return Err(Error::at(
                    arg.span,
                    "'.unwrap_or(..)' always evaluates its default: one that calls, divides (it may trap) or holds '?', a block or a closure is spelled '.unwrap_or_else(|| ..)', which runs it only on 'None'",
                ));
            }
            return Ok(&arg.value);
        }
        match &arg.value {
            V2Expr::Closure { param, body, .. } if param.is_empty() => match body.as_slice() {
                [V2Stmt::Expr { expr, .. }] => Ok(expr),
                _ => Err(Error::at(
                    arg.span,
                    "'.unwrap_or_else(|| ..)' takes a closure whose body is one value expression",
                )),
            },
            _ => Err(Error::at(
                arg.span,
                "'.unwrap_or_else(..)' takes a closure with no parameters ('|| value')",
            )),
        }
    }

    /// `f(..).unwrap_or(d)` / `.unwrap_or_else(|| d)` written into `target` with `op`: exactly
    /// `if let Some(v) = f(..) { target op= v; } else { target op= d; }`. `fresh`: `target` is
    /// a local nothing has read yet (a new `let` or scratch), so a literal `unwrap_or` default
    /// may be stored before the call. `None` if `e` is no `unwrap_or`; else the `Some` type.
    pub(in crate::v2::lower) fn try_lower_unwrap_into(
        &mut self,
        e: &V2Expr,
        target: &V2Expr,
        op: V2AssignOp,
        fresh: bool,
    ) -> Result<Option<ValueType>> {
        let Some((span, receiver, method, args, has_type_args)) = option_adapter(e) else {
            return Ok(None);
        };
        if !method.starts_with("unwrap_or") {
            return Ok(None);
        }
        let ty = self
            .option_adapter_call(span, receiver, method, has_type_args, true)?
            .expect("checked a value Option");
        let default = self.unwrap_default(span, method, args)?;
        let assign = |value: V2Expr| {
            vec![V2Stmt::Assign {
                span,
                target: target.clone(),
                op,
                value,
                pad4: None,
            }]
        };
        let some = assign(V2Expr::Ident(span, UNWRAP_SOME.to_owned()));
        if fresh && method == "unwrap_or" && op == V2AssignOp::Set && is_literal(default) {
            // A literal default stored in a new local, which the call cannot read, is stored
            // first: `let mut x = d; if let Some(v) = f(..) { x = v; }`, as one writes it.
            self.lower_stmts(&assign(default.clone()))?;
            self.lower_if_let_some(
                span,
                OptionPattern::Single(UNWRAP_SOME, None),
                receiver,
                &some,
                &[],
            )?;
        } else {
            self.lower_if_let_some(
                span,
                OptionPattern::Single(UNWRAP_SOME, None),
                receiver,
                &some,
                &assign(default.clone()),
            )?;
        }
        Ok(Some(ty))
    }

    /// `f(..).unwrap_or(d)` written into the local `dest` (declared already; `fresh` as for
    /// [`Self::try_lower_unwrap_into`]). `None` if `e` is no `unwrap_or`; else the `Some` type.
    pub(in crate::v2::lower) fn try_lower_unwrap_into_local(
        &mut self,
        e: &V2Expr,
        dest: &str,
        fresh: bool,
    ) -> Result<Option<ValueType>> {
        if !is_unwrap_adapter(e) {
            return Ok(None);
        }
        let Some((span, receiver, method, _, has_type_args)) = option_adapter(e) else {
            return Ok(None);
        };
        let ty = self
            .option_adapter_call(span, receiver, method, has_type_args, true)?
            .expect("checked a value Option");
        self.push_scope(ScopeFrame::block());
        self.bind_var(
            UNWRAP_DEST.to_owned(),
            Binding::Local {
                air_name: dest.to_owned(),
                ty: ty.clone(),
            },
        );
        let r = self.try_lower_unwrap_into(
            e,
            &V2Expr::Ident(span, UNWRAP_DEST.to_owned()),
            V2AssignOp::Set,
            fresh,
        );
        let p = self.pop_scope_and_run_cleanups();
        let ty = r?;
        p?;
        Ok(ty)
    }

    /// `place op= f(..).unwrap_or(d);`. A plain `i16` local is written in each branch, as
    /// `if let Some(v) = f(..) { x = v; } else { x = d; }` writes it. Any other place takes
    /// the value computed first, as `let v = f(..).unwrap_or(d); place op= v;` does, so the
    /// call runs before the store (and its cursor bookkeeping).
    pub(in crate::v2::lower) fn lower_unwrap_assign(
        &mut self,
        span: Span,
        target: &V2Expr,
        op: V2AssignOp,
        value: &V2Expr,
    ) -> Result<()> {
        let plain_i16_local = matches!(target, V2Expr::Ident(_, name)
            if matches!(self.lookup_var(name), Some(Binding::Local { air_name, ty: ValueType::I16 })
                if !air_name.contains(['.', '[', '('])));
        if op == V2AssignOp::Set && plain_i16_local {
            let val_ty = self
                .try_lower_unwrap_into(value, target, op, false)?
                .expect("an unwrap adapter");
            if !types_compatible_for_assign(&ValueType::I16, &val_ty) {
                return Err(Error::at(
                    span,
                    format!(
                        "cannot assign '{}' expression to 'i16' target",
                        self.env.display_value_type(&val_ty)
                    ),
                ));
            }
            return Ok(());
        }
        let dest = self.fresh("__unwrap");
        self.emit_decl(&dest);
        let ty = self
            .try_lower_unwrap_into_local(value, &dest, true)?
            .expect("an unwrap adapter");
        self.push_scope(ScopeFrame::block());
        self.bind_var(
            UNWRAP_VALUE.to_owned(),
            Binding::Local { air_name: dest, ty },
        );
        let r = self.lower_stmt(&V2Stmt::Assign {
            span,
            target: target.clone(),
            op,
            value: V2Expr::Ident(span, UNWRAP_VALUE.to_owned()),
            pad4: None,
        });
        let p = self.pop_scope_and_run_cleanups();
        r.and(p)
    }

    /// `stmt` with each `f(..).is_some()` in its own expressions (and its closures' tests)
    /// tested as the condition `f(..)` and each `f(..).is_none()` as `!f(..)`: a call
    /// returning `Option` tests its `Some` exit. Where a value is wanted (`let b = ..`, an
    /// argument, a comparison) the test is `if f(..) { true } else { false }`. `None` if the
    /// statement holds none.
    pub(in crate::v2::lower) fn rewrite_option_tests(
        &mut self,
        stmt: &V2Stmt,
    ) -> Result<Option<V2Stmt>> {
        if !holds_option_test(stmt) {
            return Ok(None);
        }
        let mut out = stmt.clone();
        self.rewrite_option_test_stmt(&mut out)?;
        Ok(Some(out))
    }

    fn rewrite_option_test_stmt(&mut self, s: &mut V2Stmt) -> Result<()> {
        // A condition, a `return` (of a `bool`; any other type refuses one) and an
        // expression statement (`assert!`) test; the rest want a value.
        let cond = matches!(
            s,
            V2Stmt::If { .. } | V2Stmt::While { .. } | V2Stmt::Return { .. } | V2Stmt::Expr { .. }
        );
        for e in crate::v2::cursor::stmt_exprs_mut(s) {
            self.rewrite_option_test_expr(e, cond)?;
        }
        // `f(..).is_none();` alone runs the call, as `f(..).is_some();` does.
        if let V2Stmt::Expr { expr, .. } = s
            && let V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } = expr
        {
            let call = std::mem::replace(&mut **inner, V2Expr::Int(Span::default(), 0));
            *expr = call;
        }
        Ok(())
    }

    /// `cond`: whether `e` is tested (a condition, or an operand of `&&`, `||` or `!` in one).
    fn rewrite_option_test_expr(&mut self, e: &mut V2Expr, cond: bool) -> Result<()> {
        if let Some((span, receiver, method, args, has_type_args)) = option_adapter(e)
            && method.starts_with("is_")
        {
            if !args.is_empty() {
                return Err(Error::at(span, format!("'.{method}()' takes no arguments")));
            }
            self.option_adapter_call(span, receiver, method, has_type_args, false)?;
            let none = method == "is_none";
            let V2Expr::MethodCall { receiver, .. } = std::mem::replace(e, V2Expr::Int(span, 0))
            else {
                unreachable!("an adapter is a method call");
            };
            let mut call = *receiver;
            self.rewrite_option_test_expr(&mut call, false)?;
            *e = if !cond {
                V2Expr::If {
                    span,
                    cond: Box::new(call),
                    then_value: Box::new(V2Expr::Bool(span, !none)),
                    else_value: Box::new(V2Expr::Bool(span, none)),
                }
            } else if none {
                V2Expr::Unary {
                    span,
                    op: V2UnaryOp::Not,
                    inner: Box::new(call),
                }
            } else {
                call
            };
            return Ok(());
        }
        match e {
            V2Expr::Try {
                span,
                inner,
                assert,
            } => {
                if !*assert
                    && option_adapter(inner).is_some_and(|(_, _, m, _, _)| m.starts_with("is_"))
                {
                    return Err(Error::at(
                        *span,
                        "'?' takes a call returning 'Option' or 'bool', not a test of one: write 'f(..)?'",
                    ));
                }
                // `assert!(f(..).is_some())` asserts the call, as `assert!(f(..))` does.
                self.rewrite_option_test_expr(inner, *assert)?;
            }
            V2Expr::Call { callee, args, .. } => {
                self.rewrite_option_test_expr(callee, false)?;
                for a in args {
                    self.rewrite_option_test_expr(&mut a.value, false)?;
                }
            }
            V2Expr::MethodCall { receiver, args, .. } => {
                self.rewrite_option_test_expr(receiver, false)?;
                for a in args {
                    self.rewrite_option_test_expr(&mut a.value, false)?;
                }
            }
            V2Expr::Closure { param, body, .. } => {
                // An iterator combinator's test, or `unwrap_or_else(|| value)`'s value.
                let test = !param.is_empty();
                for s in body {
                    for x in crate::v2::cursor::stmt_exprs_mut(s) {
                        self.rewrite_option_test_expr(x, test)?;
                    }
                }
            }
            V2Expr::Binary {
                op: V2BinOp::And | V2BinOp::Or,
                lhs,
                rhs,
                ..
            } => {
                self.rewrite_option_test_expr(lhs, true)?;
                self.rewrite_option_test_expr(rhs, true)?;
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => self.rewrite_option_test_expr(inner, true)?,
            V2Expr::If {
                cond: c,
                then_value,
                else_value,
                ..
            } => {
                // The arms are values, whatever the `if` is.
                self.rewrite_option_test_expr(c, true)?;
                self.rewrite_option_test_expr(then_value, false)?;
                self.rewrite_option_test_expr(else_value, false)?;
            }
            other => {
                for c in crate::v2::cursor::children_mut(other) {
                    self.rewrite_option_test_expr(c, false)?;
                }
            }
        }
        Ok(())
    }
}
