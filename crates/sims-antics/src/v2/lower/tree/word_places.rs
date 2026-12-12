//! Word places a lowerer resolves: param words, object handles, temp and definition words, neighborhood data, sprite flags and pinned slots.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Notes that the tree names argument word `index` (see `param_words_used`).
    pub(in crate::v2::lower) fn note_param_word(&self, index: usize) {
        self.param_words_used
            .set(self.param_words_used.get().max(index + 1));
    }

    /// The `.air` operand holding an object-handle binding (`ObjectId`/typed locals, params, and
    /// `Object` helper params), plus whether it may be a Sim (only untyped handles may).
    /// A parameter's word counts among the words the tree names.
    pub(in crate::v2::lower) fn object_handle_air(&self, name: &str) -> Option<(String, bool)> {
        // `stack_obj` is the frame's stack object (it cannot be bound as a name).
        if name == "stack_obj" {
            return Some(("stack_obj".to_owned(), true));
        }
        match self.lookup_var(name)? {
            Binding::Local { air_name, ty } if ty.is_object_handle() => {
                Some((air_name.clone(), *ty == ValueType::ObjectId))
            }
            Binding::BhavParam { index, ty, .. } if ty.is_object_handle() => {
                self.note_param_word(*index);
                Some((format!("param[{index}]"), *ty == ValueType::ObjectId))
            }
            Binding::ForeignObject { air_name } => Some((air_name.clone(), true)),
            _ => None,
        }
    }

    /// The object or Sim cell behind `handle.<field>` that every handle shares: `hand`, `room`,
    /// the named object-data words (`flags`, `facing`, `value`, ...), and (untyped handles
    /// only) the person words `age`, `priority`, `is_visitor`, `kind`, and the named ones.
    pub(in crate::v2::lower) fn handle_field_cell(
        field: &str,
        maybe_sim: bool,
    ) -> Option<(String, ValueType)> {
        let cell = |c: &str, ty| Some((c.to_owned(), ty));
        match field {
            "hand" => cell("stack.slot[0]", ValueType::ObjectId),
            "room" => cell("stack.room", ValueType::I16),
            other if object_data_word(other).is_some() => object_data_word(other)
                .map(|w| (format!("stack.data[{}]", w.index), w.value_type())),
            _ if !maybe_sim => None,
            "age" => cell("stack.person[58]", ValueType::I16),
            "priority" => cell("stack.person.priority", ValueType::I16),
            "is_visitor" => cell("stack.person[32]", ValueType::Bool),
            "visitor_kind" => cell("stack.person[32]", ValueType::I16),
            "kind" => cell("stack.person[65]", ValueType::I16),
            other => sim_person_word(other)
                .map(|w| (format!("stack.person[{}]", w.index), w.value_type())),
        }
    }

    /// `temp[k]` for a constant `k` in 0..8, when `temp` is the frame's own temps, or a
    /// `#[temp(k)] for` counter: the temp a temp-indexed scope (27, 30, 31) names by number, so
    /// the cell needs no setup.
    pub(in crate::v2::lower) fn temp_word_index(&self, index: &V2Expr) -> Option<i16> {
        // A borrowed cell keeps its index in a temp of its own (a later argument may write
        // this one).
        if self.borrowing_place {
            return None;
        }
        // A `#[temp(N)] for i ..` counter is `temp[N]`.
        if let V2Expr::Ident(_, name) = index
            && let Some(Binding::Operand {
                air,
                temp_counter: true,
                ..
            }) = self.lookup_var(name)
        {
            return air
                .strip_prefix("temp[")
                .and_then(|r| r.strip_suffix(']'))
                .and_then(|n| n.parse().ok())
                .filter(|k| (0..8).contains(k));
        }
        let V2Expr::Index { base, index, .. } = index else {
            return None;
        };
        if !matches!(base.as_ref(), V2Expr::Ident(_, n) if n == "temp")
            || self.lookup_var("temp").is_some()
        {
            return None;
        }
        self.eval_const_i16(index)
            .ok()
            .filter(|k| (0..8).contains(k))
    }

    /// `h.definition` (the base of `h.definition[N]`, scope 21): the handle `h` whose definition
    /// words it reads through the stack object, unless `h` has a state of that name.
    pub(in crate::v2::lower) fn definition_words_handle<'e>(
        &self,
        base: &'e V2Expr,
    ) -> Option<&'e str> {
        let V2Expr::Field {
            base: root, field, ..
        } = base
        else {
            return None;
        };
        let V2Expr::Ident(_, h) = root.as_ref() else {
            return None;
        };
        (field == "definition" && !self.handle_has_state(h, field)).then_some(h.as_str())
    }

    /// Whether `base` is `neighborhood.data` (the base of `neighborhood.data[N]`, scope 34) with
    /// `neighborhood` naming no binding.
    pub(in crate::v2::lower) fn is_neighborhood_data(&self, base: &V2Expr) -> bool {
        matches!(base, V2Expr::Field { base: root, field, .. }
            if field == "data"
                && matches!(root.as_ref(), V2Expr::Ident(_, r)
                    if r == "neighborhood" && self.lookup_var(r).is_none()))
    }

    /// v3.4 Wave 10E-1: whether a Special Effect caption of this object may show a frame word:
    /// the object holds a caption table (`STR#` 0x131, `special_effect.rs` `CAPTIONS`) and one of
    /// its strings names a word ([`mir::strings_read`]). A caption names an entry of that table
    /// in the tree's own file, which holds exactly the object's tables, so without one a caption
    /// shows no text that reads a local.
    pub(in crate::v2::lower) fn captions_may_read_words(&self) -> bool {
        self.env.strings.get(&0x131).is_some_and(|table| {
            mir::reads_a_word(&mir::strings_read(
                table.entries.iter().map(|(_, _, text)| text.as_str()),
            ))
        })
    }

    /// v3.4 Wave 10E-1: the word of the neighborhood's data `expr` names as
    /// `neighborhood.<name>` ([`NEIGHBORHOOD_WORDS`]), with `neighborhood` naming no binding
    /// and no BCON table entry (either keeps its own fields): the same cell as
    /// `neighborhood.data[N]`.
    pub(in crate::v2::lower) fn neighborhood_named_word(&self, expr: &V2Expr) -> Option<u8> {
        let V2Expr::Field {
            base: root, field, ..
        } = expr
        else {
            return None;
        };
        if !matches!(root.as_ref(), V2Expr::Ident(_, r)
            if r == "neighborhood" && self.lookup_var(r).is_none())
            || self.bcon_field_ref(expr).is_some()
        {
            return None;
        }
        NEIGHBORHOOD_WORDS
            .iter()
            .find(|(n, _)| n == field)
            .map(|&(_, i)| i)
    }

    /// Whether `base[index]` is `stack_obj.attr[param[N]]` (scope 22): the index is a word of
    /// the frame's parameters ([`Self::param_word_index`]).
    pub(in crate::v2::lower) fn is_param_attr_place(&self, base: &V2Expr, index: &V2Expr) -> bool {
        matches!(base, V2Expr::Field { base: root, field, .. }
            if field == "attr" && matches!(root.as_ref(), V2Expr::Ident(_, r) if r == "stack_obj"))
            && self.param_word_index(index).is_some()
    }

    /// The parameter word `expr` names: `param[N]` with a constant `N` (and `param` naming no
    /// binding), or an `i16` name bound to one (a tree's parameter, a `#[param(N)]` binding).
    /// The index of an ambient `param[N]` is not range-checked here.
    pub(in crate::v2::lower) fn param_word_index(&self, expr: &V2Expr) -> Option<i64> {
        match expr {
            V2Expr::Ident(_, name) => match self.lookup_var(name) {
                Some(Binding::BhavParam {
                    index,
                    ty: ValueType::I16,
                    ..
                }) => i64::try_from(*index).ok(),
                _ => None,
            },
            V2Expr::Index { base, index, .. }
                if matches!(base.as_ref(), V2Expr::Ident(_, p) if p == "param")
                    && self.lookup_var("param").is_none() =>
            {
                self.eval_const_i16(index).ok().map(i64::from)
            }
            _ => None,
        }
    }

    /// `obj.sprite_flags[i]`: scope 27 reads the stack object's dynamic-sprite flag whose index
    /// is in the temp the operand names. Returns the setup line, if any, and the cell:
    /// `sprite_flags[temp[k]]` is `scope(27, k)` with no setup; any other index is set into
    /// `temp[0]` first.
    pub(in crate::v2::lower) fn sprite_flag_cell(
        &mut self,
        index: &V2Expr,
    ) -> Result<(Option<mir::Opnd>, String)> {
        if let Some(k) = self.temp_word_index(index) {
            return Ok((None, format!("scope(27, {k})")));
        }
        let idx_air = if let Ok(v) = self.eval_const_i16(index) {
            v.to_string()
        } else if self.is_pure_single_operand(index) {
            let (air, ty) = self.lower_value_expr(index)?;
            if !i16_like(&ty) {
                return Err(Error::at(
                    index.span(),
                    format!(
                        "sprite_flags index must be i16 (found '{}')",
                        self.env.display_value_type(&ty)
                    ),
                ));
            }
            air
        } else {
            return Err(Error::at(
                index.span(),
                "sprite_flags index must be a constant or a plain variable",
            ));
        };
        Ok((Some(mir::Opnd::of(&idx_air)), "scope(27, 0)".to_owned()))
    }

    pub(in crate::v2::lower) fn self_prefix(&self) -> &'static str {
        match self.tree_ctx {
            TreeContext::ObjectSelf => "my",
            TreeContext::SimOnObject { .. } => "stack",
        }
    }

    pub(in crate::v2::lower) fn enclosing_cancel_flag(&self) -> Option<(usize, String)> {
        for (idx, frame) in self.cleanup_scopes.iter().enumerate().rev() {
            if let Some(flag) = &frame.cancel_flag {
                return Some((idx, flag.clone()));
            }
        }
        None
    }

    pub(in crate::v2::lower) fn nearest_air_while_idx(&self) -> Option<usize> {
        self.cleanup_scopes.iter().rposition(|f| f.is_air_while)
    }

    /// Records a statement that declares a local (see `seen_decls`).
    pub(in crate::v2::lower) fn note_decl(&mut self, stmt: &V2Stmt) {
        // The declaration site is shared by all names in a tuple pattern.
        if let Some(name) = stmt.binding_names().next() {
            self.note_decl_named(crate::v2::specialize::stmt_span(stmt), name);
        }
    }

    /// Records a declaration at `span` (see [`Self::note_decl`]).
    pub(in crate::v2::lower) fn note_decl_named(&mut self, span: Span, name: &str) {
        if self.checking_discarded > 0 || self.dup_decl.is_some() {
            return;
        }
        let depth = self.inline_call_stack.len();
        self.inline_call_sites.truncate(depth);
        let key = (
            self.inline_call_sites.clone(),
            self.current_glue_id,
            (span.line, span.column),
        );
        if !self.seen_decls.insert(key) {
            self.dup_decl = Some((span, name.to_owned()));
        }
    }

    /// The `.air` name of a new `let` variable: `__v_<name>_<n>`, or `__slot<N>_<name>_<n>` for
    /// `#[slot(N)] let`, which the optimizer never merges and `opt::assign_frame_slots` turns into
    /// `local[N]`. A slot belongs to the tree's frame, so `#[slot]` is refused in an inline helper
    /// (each caller's frame differs), next to a pinned `push_interaction` object slot, and while
    /// another `#[slot]` variable of the same slot is in scope.
    pub(in crate::v2::lower) fn local_air_name(
        &mut self,
        name: &str,
        slot: Option<u8>,
        span: Span,
    ) -> Result<String> {
        let Some(n) = slot else {
            return Ok(self.fresh(&format!("v_{name}")));
        };
        if !self.inline_call_stack.is_empty() || self.active_inline_fn.is_some() {
            return Err(Error::at(
                span,
                "'#[slot(N)] let' names a frame word of the tree, so it is not allowed in an inlined helper",
            ));
        }
        if let Some(locals) = self.frame_locals
            && u16::from(n) >= locals
        {
            return Err(Error::at(
                span,
                format!(
                    "'#[slot({n})]' names local[{n}], but '#[frame(locals = {locals})]' gives the tree {locals} local word(s)"
                ),
            ));
        }
        let prefix = format!("__slot{n}_");
        if let Some(other) = self
            .var_scopes
            .iter()
            .flat_map(|s| s.iter())
            .find_map(|(k, b)| {
                matches!(b, Binding::Local { air_name, .. } if air_name.starts_with(&prefix))
                    .then_some(k)
            })
        {
            return Err(Error::at(
                span,
                format!(
                    "local slot {n} already holds '{}', which is still in scope",
                    other.split('#').next().unwrap_or(other)
                ),
            ));
        }
        if self.checking_discarded == 0 {
            self.slot_span.get_or_insert(span);
            if self.pin_span.is_some() {
                return Err(Error::at(span, SLOT_WITH_PIN));
            }
        }
        let air_name = self.fresh(&format!("slot{n}_{name}"));
        if self.checking_discarded == 0 {
            self.pinned_locals.insert(air_name.clone(), usize::from(n));
        }
        Ok(air_name)
    }
}
