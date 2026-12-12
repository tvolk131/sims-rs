//! Variable bindings, and the `self` / receiver checks: readable, mutable, aliases and saved selves.

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(in crate::v2::lower) fn bind_var(&mut self, name: String, binding: Binding) {
        if let Some(top) = self.var_scopes.last_mut()
            && let Some(old) = top.insert(name.clone(), binding)
            && matches!(&old, Binding::Local { air_name, .. } if air_name.starts_with("__slot"))
        {
            // An `on_drop` closure registered before the shadowing still uses the old `#[slot]` variable,
            // so its frame word stays taken until the scope ends. The key is no identifier, so
            // only the slot conflict check in `local_air_name` sees it.
            let mut k = 0;
            while top.contains_key(&format!("{name}#shadowed{k}")) {
                k += 1;
            }
            top.insert(format!("{name}#shadowed{k}"), old);
        }
    }

    pub(in crate::v2::lower) fn lookup_var(&self, name: &str) -> Option<&Binding> {
        for scope in self.var_scopes.iter().rev() {
            if let Some(b) = scope.get(name) {
                return Some(b);
            }
        }
        None
    }

    pub(in crate::v2::lower) fn bind_func_param(
        &mut self,
        name: &str,
        idx: usize,
        ty: &V2Type,
        span: Span,
    ) -> Result<()> {
        let vty = self
            .env
            .resolve_value_type(ty, &self.owner_module, self.in_object_scope, span)
            .map_err(|_| {
                Error::at(
                    span,
                    format!(
                        "functional parameter '{name}' has unsupported type '{}' (expected i16, bool, ObjectId, enum, bitflags, or object type)",
                        ty.display_name()
                    ),
                )
            })?;
        self.positional_params.insert(idx, (name.to_owned(), false));
        self.bind_var(
            name.to_owned(),
            Binding::BhavParam {
                index: idx,
                ty: vty,
                mutable: false,
            },
        );
        Ok(())
    }

    pub(in crate::v2::lower) fn is_sim_ident(&self, name: &str) -> bool {
        matches!(self.lookup_var(name), Some(Binding::SimHandle))
    }

    pub(in crate::v2::lower) fn is_frame_me(&self, name: &str) -> bool {
        name == "me" && self.lookup_var(name).is_none()
    }

    /// The running object's handle for its own cells and fields: the Sim handle, or the frame's
    /// `me` where it may be a Sim (in an interaction the Sim is `me`; in a `context = inherit`
    /// tree `me` is whichever object runs it). Both lower to `my.` cells. In an object's own
    /// tree `me` is the object, which has no Sim fields: only its raw cells
    /// ([`Self::is_frame_me`]) apply there, and a `bcon me` table keeps its name.
    pub(in crate::v2::lower) fn is_my_ident(&self, name: &str) -> bool {
        self.is_sim_ident(name)
            || (self.is_frame_me(name)
                && (self.inherit_tree || matches!(self.tree_ctx, TreeContext::SimOnObject { .. }))
                && !self
                    .env
                    .is_bcon_table_name(&self.owner_module, name, self.in_object_scope))
    }

    /// Whether `name` is the frame's `me` in an object's own tree (no Sim binding, no
    /// `context = inherit`, no lifecycle hook), where [`Self::is_my_ident`] does not hold.
    /// `me` there is whichever object runs the tree's frame: the object itself, or a Sim
    /// running it as an interaction the lift writes without a `sim` binding. Its raw cells
    /// (`me.person[N]`) are already `my.` cells, and the named person words
    /// (`me.gender_kind`, `me.visitor_kind`, `me.effect_flags`, `me.age`, `me.priority`, ..)
    /// name the same `my.person[N]` words (v3.4 Wave 11A-2). The capability check counts
    /// either spelling as a person cell of the runner (`capabilities.rs` `is_person_field`), so
    /// a tree a lifecycle hook calls is refused for either. A hook itself runs on the object,
    /// which is no person: the names stay unknown there.
    pub(in crate::v2::lower) fn is_runner_me(&self, name: &str) -> bool {
        self.is_frame_me(name)
            && !self.inherit_tree
            && matches!(self.tree_ctx, TreeContext::ObjectSelf)
            && !self
                .tree_display
                .as_deref()
                .is_some_and(|d| d.starts_with("lifecycle hook "))
            && !self
                .env
                .is_bcon_table_name(&self.owner_module, name, self.in_object_scope)
    }

    /// `self` the running tree's object: [`Self::is_self_ident`], unless a local or parameter
    /// named `self` (a `for self in ..` binding) shadows it.
    pub(in crate::v2::lower) fn is_self_keyword(&self, name: &str) -> bool {
        self.is_self_ident(name)
            && matches!(self.lookup_var(name), None | Some(Binding::SelfHandle))
    }

    pub(in crate::v2::lower) fn is_self_ident(&self, name: &str) -> bool {
        if matches!(self.lookup_var(name), Some(Binding::SelfHandle)) {
            return true;
        }
        name == "self"
    }

    /// Whether `name` is `self` naming a person: the running object in a person object's own
    /// tree (`const OBJECT_TYPE: u16 = 2`, an object-context tree, where `self` is `my`). There
    /// `self.visitor_kind`, `self.priority`, `self.skill.creativity`, .. name its person cells,
    /// the `my.` cells `me.<field>` names where `me` is a Sim (v3.3 Wave 7B-1). The object's
    /// states and object-data words keep their meaning first.
    pub(in crate::v2::lower) fn self_is_person(&self, name: &str) -> bool {
        self.env.person_object
            && matches!(self.tree_ctx, TreeContext::ObjectSelf)
            && self.is_self_ident(name)
    }

    /// Checks whether reading through the implicit `self` keyword is permitted in the active
    /// receiver context (an explicit `obj: Object` parameter bound to `Binding::SelfHandle` is
    /// already passed explicitly and bypasses this check).
    pub(in crate::v2::lower) fn check_self_readable(&self, name: &str, span: Span) -> Result<()> {
        if name != "self" || matches!(self.lookup_var(name), Some(Binding::SelfHandle)) {
            return Ok(());
        }
        if !self.in_object_scope {
            return Err(Error::at(
                span,
                "'self' is not available in a free function (pass an explicit parameter or define a method on the object/template)",
            ));
        }
        if self.self_receiver != SelfReceiver::None {
            return Ok(());
        }
        if self.inherit_tree {
            // `context = inherit` trees already report their dedicated error in callers.
            return Ok(());
        }
        let label = if self.current_fn_label.is_empty() {
            "this method".to_owned()
        } else {
            self.current_fn_label.clone()
        };
        Err(Error::at(
            span,
            format!(
                "{label} accesses 'self' without a receiver: add '&self' or '&mut self' as the first parameter"
            ),
        ))
    }

    /// Configures the active receiver and label on the enclosing tree / lifecycle hook / handler.
    pub(in crate::v2::lower) fn set_self_receiver(
        &mut self,
        recv: SelfReceiver,
        label: impl Into<String>,
    ) {
        self.self_receiver = recv;
        self.readonly_self_context = recv == SelfReceiver::Ref;
        self.current_fn_label = label.into();
    }

    /// Checks whether mutating `self` via an implicit `self` operation (`self.*`, `destroy_self()`,
    /// `set_graphic()`, `set_dynamic_sprite()`, etc.) is permitted in the active receiver context.
    pub(in crate::v2::lower) fn check_self_mutable(&self, span: Span, what: &str) -> Result<()> {
        if self.inherit_tree {
            return Ok(());
        }
        if self.readonly_self_context || self.self_receiver == SelfReceiver::Ref {
            let label = if self.current_fn_label.is_empty() {
                "an '&self' method".to_owned()
            } else {
                format!("'&self' {}", self.current_fn_label)
            };
            return Err(Error::at(
                span,
                format!("cannot {what} in {label}: change the receiver to '&mut self'"),
            ));
        }
        match self.self_receiver {
            SelfReceiver::MutRef => Ok(()),
            SelfReceiver::Ref => unreachable!(),
            SelfReceiver::None => {
                if !self.in_object_scope {
                    return Err(Error::at(
                        span,
                        format!("cannot {what} in a free function (no '&mut self' receiver)"),
                    ));
                }
                let label = if self.current_fn_label.is_empty() {
                    "this method".to_owned()
                } else {
                    self.current_fn_label.clone()
                };
                Err(Error::at(
                    span,
                    format!(
                        "{label} mutates 'self' without a receiver: add '&mut self' as the first parameter"
                    ),
                ))
            }
        }
    }

    /// Checks whether mutating `self` through an explicit alias (`obj: Object`, `let id = self`,
    /// `stack_obj`, or `raw { ... }` inside a helper) is permitted by the enclosing caller's
    /// read-only restriction.
    pub(in crate::v2::lower) fn check_self_mutable_alias(
        &self,
        span: Span,
        what: &str,
    ) -> Result<()> {
        if self.inherit_tree {
            return Ok(());
        }
        if self.readonly_self_context || self.self_receiver == SelfReceiver::Ref {
            let label = if self.current_fn_label.is_empty() {
                "an '&self' method".to_owned()
            } else {
                format!("'&self' {}", self.current_fn_label)
            };
            return Err(Error::at(
                span,
                format!("cannot {what} in {label}: change the receiver to '&mut self'"),
            ));
        }
        Ok(())
    }

    /// Records an `.air` local / `ForeignObject` / `temp[N]` / `local[N]` / `#[slot(N)]` name as
    /// potentially aliasing `self` (also bridging `__slotN_<name>` <-> `local[N]` aliases).
    pub(in crate::v2::lower) fn record_self_alias(&mut self, air_name: &str) {
        self.self_alias_locals.insert(air_name.to_owned());
        if let Some(rest) = air_name.strip_prefix("__slot")
            && let Some(n) = rest.split('_').next()
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            self.self_alias_locals.insert(format!("local[{n}]"));
        }
    }

    /// A statement that writes the `.air` word `air_name` without restoring `self` into it (a
    /// non-restoring `x = ..;`, a compound assignment, a write through a `&mut` parameter,
    /// `random(&mut x, n)`, `inc_lt` / `dec_gt`) leaves it holding a number, not the saved
    /// entry `self`: drop the saved-`self` fact. A `#[slot(N)]` local (`__slotN_<name>`) and
    /// `local[N]` are one frame word, so a write through either spelling drops the fact for
    /// both. Only locals and frame words are ever recorded, so any other word is a no-op.
    pub(in crate::v2::lower) fn forget_saved_self(&mut self, air_name: &str) {
        let word = frame_local_word(air_name);
        self.retain_saved_self(|saved| {
            saved != air_name && (word.is_none() || frame_local_word(saved) != word)
        });
    }

    /// Drops the saved-`self` facts `keep` refuses, noting each in `removed_saved_self` so the
    /// enclosing statements know it was written on some path ([`Self::lower_stmt`]).
    fn retain_saved_self(&mut self, keep: impl Fn(&str) -> bool) {
        let removed: Vec<String> = self
            .saved_self_locals
            .iter()
            .filter(|s| !keep(s))
            .cloned()
            .collect();
        for name in removed {
            self.saved_self_locals.remove(&name);
            self.removed_saved_self.insert(name);
        }
    }

    /// A `raw { }` block may write any word it names, so it drops the saved-`self` fact of
    /// each saved local it writes, by `.air` name or by frame word (`local[N]`, `scope(25, N)`,
    /// a `#[slot(N)]` name), and of every saved local when it may write a word it does not
    /// name ([`raw_air_frame_writes`]).
    pub(in crate::v2::lower) fn forget_saved_self_in_raw(
        &mut self,
        code: &crate::v2::ast::RawCode,
    ) {
        let writes = raw_air_frame_writes(code);
        if writes.any {
            self.retain_saved_self(|_| false);
            return;
        }
        let words: BTreeSet<u16> = writes
            .words
            .iter()
            .copied()
            .chain(writes.names.iter().filter_map(|n| frame_local_word(n)))
            .collect();
        self.retain_saved_self(|saved| {
            !writes.names.contains(saved)
                && frame_local_word(saved).is_none_or(|n| !words.contains(&n))
        });
    }

    fn local_air_name_is_self_alias(&self, air_name: &str) -> bool {
        if self.self_alias_locals.contains(air_name) {
            return true;
        }
        if let Some(rest) = air_name.strip_prefix("__slot")
            && let Some(n) = rest.split('_').next()
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            return self.self_alias_locals.contains(&format!("local[{n}]"));
        }
        false
    }

    /// Whether `expr` is known to hold the exact entry `self` object (so assigning
    /// `stack_obj = expr;` restores `cursor_moved_here = false`).
    pub(in crate::v2::lower) fn expr_restores_self_cursor(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Ident(_, name) => {
                if name == "self" && self.lookup_var("self").is_none() {
                    return true;
                }
                match self.lookup_var(name) {
                    Some(Binding::SelfHandle) => true,
                    Some(Binding::Local { air_name, .. } | Binding::ForeignObject { air_name }) => {
                        self.saved_self_locals.contains(air_name)
                    }
                    _ => {
                        !self.cursor_moved_here
                            && matches!(self.tree_ctx, TreeContext::SimOnObject { .. })
                            && name == "stack_obj"
                            && self.lookup_var("stack_obj").is_none()
                    }
                }
            }
            V2Expr::Field { base, field, .. } if field == "id" => {
                self.expr_restores_self_cursor(base)
            }
            _ => false,
        }
    }

    /// Whether `expr` directly evaluates to `self` or a handle that may alias `self`
    /// (`self`, `self.id`, `obj: Object` / `ObjectId` bound to `self`, `let id = self`,
    /// `temp[N]` / `local[N]` holding `self`, `me` in ObjectSelf, or `stack_obj` in SimOnObject
    /// while it may still hold `self`).
    pub(in crate::v2::lower) fn expr_may_alias_self(&self, expr: &V2Expr) -> bool {
        match expr {
            V2Expr::Ident(_, name) => {
                if name == "self" && self.lookup_var("self").is_none() {
                    return true;
                }
                match self.lookup_var(name) {
                    Some(Binding::SelfHandle) => return true,
                    Some(Binding::Local { air_name, .. } | Binding::ForeignObject { air_name })
                        if self.local_air_name_is_self_alias(air_name) =>
                    {
                        return true;
                    }
                    Some(Binding::BhavParam { index, .. })
                        if self.self_alias_locals.contains(&format!("param[{index}]")) =>
                    {
                        return true;
                    }
                    _ => {}
                }
                if !self.inherit_tree
                    && matches!(self.tree_ctx, TreeContext::ObjectSelf)
                    && self.is_frame_me(name)
                {
                    return true;
                }
                if !self.inherit_tree
                    && name == "stack_obj"
                    && self.lookup_var("stack_obj").is_none()
                    && self.stack_obj_may_be_self
                {
                    return true;
                }
                false
            }
            V2Expr::Field { base, field, .. } if field == "id" => self.expr_may_alias_self(base),
            // `*dest` in an inline helper reads the caller's word `dest` refers to.
            V2Expr::Deref { inner, .. } => match inner.as_ref() {
                V2Expr::Ident(_, name) => match self.lookup_var(name) {
                    Some(Binding::MutRef {
                        target: LValue::Direct { air, .. },
                    }) => {
                        self.local_air_name_is_self_alias(air)
                            || (!self.inherit_tree
                                && air == "stack_obj"
                                && self.stack_obj_may_be_self)
                    }
                    _ => self.expr_may_alias_self(inner),
                },
                _ => self.expr_may_alias_self(inner),
            },
            V2Expr::Index { base, index, .. }
                if matches!(base.as_ref(), V2Expr::Field { field, .. } if field == "data")
                    && self.eval_const_i16(index).is_ok_and(|k| k == 11) =>
            {
                let V2Expr::Field { base: obj, .. } = base.as_ref() else {
                    unreachable!()
                };
                self.expr_may_alias_self(obj)
            }
            V2Expr::Index { base, index, .. } if matches!(base.as_ref(), V2Expr::Ident(_, b) if (b == "temp" || b == "local" || b == "param") && self.lookup_var(b).is_none()) =>
            {
                let V2Expr::Ident(_, b) = base.as_ref() else {
                    unreachable!()
                };
                if let Ok(k) = self.eval_const_i16(index) {
                    self.self_alias_locals.contains(&format!("{b}[{k}]"))
                } else {
                    let prefix = format!("{b}[");
                    self.self_alias_locals
                        .iter()
                        .any(|s| s.starts_with(&prefix))
                }
            }
            V2Expr::Unary {
                op: V2UnaryOp::AsI16,
                inner,
                ..
            } => self.expr_may_alias_self(inner),
            V2Expr::If {
                then_value,
                else_value,
                ..
            } => self.expr_may_alias_self(then_value) || self.expr_may_alias_self(else_value),
            V2Expr::Match { arms, .. } => arms.iter().any(|a| self.expr_may_alias_self(&a.value)),
            _ => false,
        }
    }

    /// Root handle expression of a place (`a.b[0].c` -> `a`).
    fn place_root_expr(expr: &V2Expr) -> &V2Expr {
        match expr {
            V2Expr::Field { base, .. } | V2Expr::Index { base, .. } => Self::place_root_expr(base),
            other => other,
        }
    }

    /// Whether an assignment/borrow/lock place expression mutates a cell on `self`
    /// (`self.x`, `self.attr[0]`, `obj.attr[0]`, `let id = self; id.attr[0]`, `me.attr[0]` in
    /// ObjectSelf, or `stack_obj.attr[0]` in SimOnObject while `stack_obj` may still hold `self`).
    /// Reassigning a bare handle/cursor variable (`stack_obj = other;`, `id = other;`) writes the
    /// variable itself, not a cell of `self`, so it returns `false`.
    pub(in crate::v2::lower) fn place_targets_self(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Field { .. } | V2Expr::Index { .. })
            && self.expr_may_alias_self(Self::place_root_expr(expr))
    }

    /// Records `me` / `stack_obj` mutations when lowering a `context = inherit` tree.
    pub(in crate::v2::lower) fn note_inherit_target_mutation(
        &mut self,
        expr: &V2Expr,
        is_place: bool,
    ) {
        if !self.inherit_tree || self.checking_dead > 0 {
            return;
        }
        if is_place && !matches!(expr, V2Expr::Field { .. } | V2Expr::Index { .. }) {
            return;
        }
        if let V2Expr::Ident(_, root) = Self::place_root_expr(expr) {
            if self.is_frame_me(root) {
                self.inherit_mutates_me = true;
            } else if root == "stack_obj"
                && self.lookup_var("stack_obj").is_none()
                && self.stack_obj_may_be_self
            {
                self.inherit_mutates_stack_obj = true;
            } else if let Some(
                Binding::Local { air_name, .. } | Binding::ForeignObject { air_name },
            ) = self.lookup_var(root)
                && self.self_alias_locals.contains(air_name)
            {
                self.inherit_mutates_me = true;
                self.inherit_mutates_stack_obj = true;
            } else if let Some(Binding::BhavParam { index, .. }) = self.lookup_var(root)
                && self.self_alias_locals.contains(&format!("param[{index}]"))
            {
                self.inherit_mutates_me = true;
                self.inherit_mutates_stack_obj = true;
            }
        }
    }

    /// Enforces `&self` read-only protection (and records `context = inherit` effects) for any
    /// write, borrow, or lock targeting a place (`target = ...`, `&mut target`, `target.try_lock()`).
    pub(in crate::v2::lower) fn check_place_mutable(
        &mut self,
        target: &V2Expr,
        span: Span,
        what: &str,
    ) -> Result<()> {
        self.note_inherit_target_mutation(target, true);
        if !self.place_targets_self(target) {
            return Ok(());
        }
        let is_implicit_self = matches!(
            Self::place_root_expr(target),
            V2Expr::Ident(_, n) if n == "self" && self.lookup_var("self").is_none()
        );
        if is_implicit_self {
            self.check_self_mutable(span, what)
        } else {
            self.check_self_mutable_alias(span, what)
        }
    }

    /// Enforces `&self` read-only protection (and records `context = inherit` effects) for any
    /// mutating builtin targeting an object handle (`remove_object(obj)`, `obj.remove()`,
    /// `refresh(target: obj)`, `obj.refresh()`, `obj.run_functional()`).
    pub(in crate::v2::lower) fn check_object_mutable(
        &mut self,
        target: &V2Expr,
        span: Span,
        what: &str,
    ) -> Result<()> {
        self.note_inherit_target_mutation(target, false);
        if !self.expr_may_alias_self(target) {
            return Ok(());
        }
        let is_implicit_self = matches!(
            Self::place_root_expr(target),
            V2Expr::Ident(_, n) if n == "self" && self.lookup_var("self").is_none()
        );
        if is_implicit_self {
            self.check_self_mutable(span, what)
        } else {
            self.check_self_mutable_alias(span, what)
        }
    }

    /// Enforces `&self` read-only protection (and records `context = inherit` effects) for an
    /// implicit-target primitive builtin (`snap`, `grab`, `drop`, `drop_onto`, `burn`, etc.).
    pub(in crate::v2::lower) fn check_prim_self_effect(
        &mut self,
        prim_name: &str,
        effect: PrimSelfEffect,
        span: Span,
    ) -> Result<()> {
        let mutates_me = matches!(
            effect,
            PrimSelfEffect::MutatesMe | PrimSelfEffect::MutatesBoth
        );
        let mutates_stack = matches!(
            effect,
            PrimSelfEffect::MutatesStackObj | PrimSelfEffect::MutatesBoth
        );
        if self.inherit_tree {
            if self.checking_dead == 0 {
                if mutates_me {
                    self.inherit_mutates_me = true;
                }
                if mutates_stack && self.stack_obj_may_be_self {
                    self.inherit_mutates_stack_obj = true;
                }
            }
            return Ok(());
        }
        let affects_self = match self.tree_ctx {
            TreeContext::ObjectSelf => mutates_me || (mutates_stack && self.stack_obj_may_be_self),
            TreeContext::SimOnObject { .. } => mutates_stack && self.stack_obj_may_be_self,
        };
        if affects_self {
            self.check_self_mutable_alias(span, &format!("call '{prim_name}()'"))?;
        }
        Ok(())
    }

    /// Whether `expr` is the unshadowed `self` receiver (`self.<method>(...)`).
    pub(in crate::v2::lower) fn is_self_receiver_expr(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Ident(_, name) if name == "self" && self.lookup_var("self").is_none())
    }

    /// Whether `expr` is the unshadowed `stack_obj` receiver (`stack_obj.<method>(sim, ...)`).
    pub(in crate::v2::lower) fn is_stack_obj_receiver_expr(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Ident(_, name) if name == "stack_obj" && self.lookup_var("stack_obj").is_none())
    }

    /// Validates calling a method/tree/lifecycle hook `callee_name` with receiver `callee_recv`.
    pub(in crate::v2::lower) fn check_receiver_call(
        &self,
        callee_name: &str,
        callee_recv: SelfReceiver,
        via_self: bool,
        span: Span,
    ) -> Result<()> {
        if via_self && self.inherit_tree {
            return Err(Error::at(
                span,
                format!(
                    "'self' is not available in a tree that takes 'me' (it runs as its caller's runner): call '{callee_name}(me, ...)' or 'Self::{callee_name}(me, ...)'"
                ),
            ));
        }
        match callee_recv {
            SelfReceiver::None => {
                if via_self {
                    return Err(Error::at(
                        span,
                        format!(
                            "'{callee_name}' does not take '&self' or '&mut self': call it as '{callee_name}(...)'"
                        ),
                    ));
                }
                Ok(())
            }
            SelfReceiver::Ref | SelfReceiver::MutRef => {
                if !via_self {
                    if self.inherit_tree {
                        return Ok(());
                    }
                    return Err(Error::at(
                        span,
                        format!(
                            "method '{callee_name}' takes '{}': call it as 'self.{callee_name}(...)'",
                            callee_recv.as_str()
                        ),
                    ));
                }
                self.check_self_readable("self", span)?;
                if callee_recv == SelfReceiver::MutRef {
                    self.check_self_mutable(
                        span,
                        &format!("call '&mut self' method '{callee_name}'"),
                    )?;
                }
                Ok(())
            }
        }
    }
}
