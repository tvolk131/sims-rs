//! `TreeLowerer` core: construction, body/frame bookkeeping, the `.air` line writer, fresh names,
//! variable bindings and `finish` (per-tree post-passes).

use super::*;

impl<'a> TreeLowerer<'a> {
    pub(super) fn new(
        env: &'a ObjectEnv<'a>,
        tree_ctx: TreeContext,
        owner_module: &str,
        has_self_obj_local: bool,
    ) -> Self {
        let mut root_vars = BTreeMap::new();
        if let TreeContext::SimOnObject { ref sim_name } = tree_ctx {
            root_vars.insert(sim_name.clone(), Binding::SimHandle);
        }
        let stack_obj_may_be_self = matches!(tree_ctx, TreeContext::SimOnObject { .. });
        Self {
            env,
            tree_ctx,
            owner_module: owner_module.to_owned(),
            in_object_scope: true,
            self_receiver: SelfReceiver::MutRef,
            readonly_self_context: false,
            current_fn_label: String::new(),
            stack_obj_may_be_self,
            cursor_moved_here: false,
            self_alias_locals: BTreeSet::new(),
            saved_self_locals: BTreeSet::new(),
            own_saved_self: None,
            removed_saved_self: BTreeSet::new(),
            inherit_mutates_me: false,
            inherit_mutates_stack_obj: false,
            has_self_obj_local,
            explicit_stack_obj: false,
            reassigns_stack_obj: false,
            raw_moves_cursor: false,
            edge_node_result: None,
            next_ignores_last_result: false,
            borrowing_place: false,
            cmp_cell_in_place: false,
            sets_stack_obj: false,
            used_saved_stack_obj: false,
            value_return: None,
            tuple_return: None,
            return_mode: TreeReturnMode::Flexible,
            em: mir::Emitter::new(),
            raw_blocks: 0,
            next_id: 0,
            var_scopes: vec![root_vars],
            cleanup_scopes: vec![ScopeFrame::block()],
            held_locks: Vec::new(),
            mutex_place: false,
            guard_span: None,
            raw_edge_span: None,
            stack_cell_refs: Vec::new(),
            glue_generation: 0,
            current_glue_id: None,
            inline_call_stack: Vec::new(),
            pending_option_slot: None,
            desugared_stmt: false,
            try_is_assert: false,
            any_option_helper: env.any_option_helper(),
            inline_expansions: 0,
            active_inline_fn: None,
            checking_discarded: 0,
            checking_dead: 0,
            frame_args: 0,
            positional_params: BTreeMap::new(),
            pin_span: None,
            raw_span: None,
            raw_declared: BTreeSet::new(),
            raw_consts: BTreeMap::new(),
            raw_const_owner: BTreeMap::new(),
            raw_names: BTreeMap::new(),
            raw_formats_text: false,
            slot_span: None,
            pinned_locals: BTreeMap::new(),
            local_origins: BTreeMap::new(),
            stmt_span: None,
            seen_decls: BTreeSet::new(),
            inline_call_sites: Vec::new(),
            dup_decl: None,
            keep_layout: false,
            pinned_layout: false,
            packed: false,
            narrow_callees: BTreeSet::new(),
            option_aliases: BTreeSet::new(),
            fit_aliases: BTreeSet::new(),
            wide_call: None,
            staged_in_place: false,
            const_branch_trial: None,
            branch_budget: std::rc::Rc::new(std::cell::Cell::new(stmt::CONST_BRANCH_BUDGET)),
            temp_loops: 0,
            fixed_entry: false,
            param_words_used: std::cell::Cell::new(0),
            frame_locals: None,
            frame_format: None,
            event_local: None,
            event_scratch: false,
            sleep_span: None,
            stmt_marks: Vec::new(),
            inherited_entry_save: false,
            inherit_tree: false,
            tree_display: None,
            object_reachable: false,
            raw_reserved: Vec::new(),
        }
    }

    pub(super) fn begin_body(&mut self, explicit_stack_obj: bool) {
        self.track_stack_obj(explicit_stack_obj);
        if self.has_self_obj_local {
            self.stack_op(mir::StackObjOp::Save(mir::SELF_OBJ));
        }
    }

    pub(super) fn in_glue(&self) -> bool {
        self.current_glue_id.is_some()
    }

    pub(super) fn finish(mut self) -> Result<mir::Finished> {
        // `#[bhav(keep_layout)]` keeps the backend pass off as a `raw` block that ends the body
        // and keeps its layout would: lowering itself is unchanged.
        self.keep_layout |= self.pinned_layout;
        let formats_text = self.raw_formats_text
            || mir::events_format_text(self.em.events(), self.captions_may_read_words());
        if formats_text {
            self.env.saw_text_tree.set(true);
        }
        // The frame words the tree's text may read: none unless it formats text.
        // A tree of an object any of whose trees may read global 34 keeps main's rule (every
        // text tree reads): dropping the entry save removes an Expression, whose scratch-pointer
        // write that read depends on, and a call carries the pointer between trees. (The pinned
        // slot's placeholder is not `.air` yet; it becomes word 0 below.)
        // So does a tree that may run as an object's bottom frame (an object-self tree with no
        // arguments, as an object's or a variant's `main` is, or the inherit check's Sim pass
        // over one): Create Object with flag 0x10 or 0x02 writes that frame's word 0, so which
        // local lives there is observable.
        // A tree with a pinned `push_interaction` slot takes main's rules too, so it pins exactly
        // where main does (`mir::finish_body`).
        let bottom_frame = (matches!(self.tree_ctx, TreeContext::ObjectSelf)
            || self.inherited_entry_save)
            && self.frame_args == 0;
        let unpinned = unpin_events(self.em.events());
        let assembled = mir::assemble(&unpinned).filter(|nodes| mir::nodes_stand_alone(nodes));
        let body_stmts = match &assembled {
            Some(nodes) => std::borrow::Cow::Borrowed(nodes.as_slice()),
            None => std::borrow::Cow::Owned(mir::Finished::from_events(&unpinned).stmts().to_vec()),
        };
        let body_nodes = assembled
            .as_deref()
            .filter(|nodes| mir::nodes_modelled(nodes));
        let body_reads_global_34 = mir::may_read_global_34(&body_stmts, &self.raw_consts);
        if body_reads_global_34 {
            self.env.saw_global_34.set(true);
        }
        // A bottom frame with a local that may be read before it is written takes main's rules
        // as well: dropping a store, or the local it initializes, shifts which local lives in
        // word 0, and that read sees what Create Object wrote there.
        let bottom_reads_unwritten = bottom_frame
            && !body_nodes.is_some_and(|nodes| {
                mir::locals_defined_before_reads(nodes, mir::DrawRanges::Literal)
            });
        let main_rules = self.env.reads_global_34
            || body_reads_global_34
            || bottom_reads_unwritten
            || self.pin_span.is_some();
        let (text_reads, text_reads_besides_me) = if formats_text && (bottom_frame || main_rules) {
            (mir::TableLocals::Unknown, mir::TableLocals::Unknown)
        } else if formats_text {
            (
                self.env.text_reads.clone(),
                self.env.text_reads_besides_me.clone(),
            )
        } else {
            (
                mir::TableLocals::Known(BTreeSet::new()),
                mir::TableLocals::Known(BTreeSet::new()),
            )
        };
        if let Some((span, name)) = &self.dup_decl
            && mir::reads_a_word(&text_reads)
        {
            return Err(Error::at(
                *span,
                format!(
                    "'{name}' is declared in a const binding's region, which is copied into each \
                     arm with its own frame word, and this tree formats text that can name frame \
                     words ('$Local:N'); declare '{name}' before the binding and assign it in the region"
                ),
            ));
        }
        // A call this tree passes inline arguments to without a proven narrow frame may read
        // the nodes after it (`wide_call`), so no option copy goes.
        if self.wide_call.is_some() {
            self.option_aliases.clear();
        }
        let aliased = std::cell::Cell::new(false);
        let facts = mir::FrameFacts {
            main_rules,
            fixed_frame: self.frame_locals.is_some() || self.frame_format.is_some(),
            text_reads,
            text_reads_besides_me,
            keeps_exit_stack_obj: self.sets_stack_obj,
            keep_layout: self.keep_layout,
            has_self_obj_local: self.has_self_obj_local,
            pinned: self.pin_span.is_some(),
            raw_consts: &self.raw_consts,
            raw_declared: &self.raw_declared,
            has_slots: self.slot_span.is_some(),
            packed: self.packed,
            pinned_locals: &self.pinned_locals,
            local_origins: &self.local_origins,
            min_locals: self.frame_floor().unwrap_or(0),
            option_aliases: &self.option_aliases,
            aliased: &aliased,
        };
        // The body reads the entry object when an `.air` token names it (a comment does not). A
        // source constant of that name, which a raw block reads as a constant, is not the entry
        // object, and neither is a raw block's own local or label of that name. The inherit
        // check's Sim lowering emits no entry save of its own (`track_stack_obj`), only this one.
        let declares_self_obj = self.has_self_obj_local && !self.inherited_entry_save;
        let saves_self_obj = self.inherited_entry_save
            && !self.raw_consts.contains_key(mir::SELF_OBJ)
            && !self
                .raw_reserved
                .iter()
                .any(|(name, _)| *name == mir::SELF_OBJ)
            && names_token(self.em.events(), mir::SELF_OBJ);
        // The body as written, but with the pin read as word 0 where the tree has one: a tree
        // with a pinned `push_interaction` has no raw block (that is an error), so nothing else
        // names an explicit local: the pin takes slot 0, and `.air` allocates the named locals
        // after it.
        let pinned = self.pin_span.is_some();
        let (written, assembled) = match unpinned {
            std::borrow::Cow::Owned(unpinned) if pinned => (unpinned, assembled),
            std::borrow::Cow::Owned(_) => (self.em.take(), None),
            std::borrow::Cow::Borrowed(_) => (self.em.take(), assembled),
        };
        let mut before = Vec::new();
        if saves_self_obj {
            before.push(mir::StackObjOp::Save(mir::SELF_OBJ).inst());
        }
        if self.used_saved_stack_obj {
            before.push(mir::StackObjOp::Save(mir::SAVED_STACK_OBJ).inst());
        }
        // A raw block that reads a source constant named like the scratch word would read the
        // word instead (`.air` locals win over constants).
        if self.event_scratch
            && self.raw_consts.contains_key(builders::ANIM_EVENT_SCRATCH)
            && let Some(span) = self.raw_span
        {
            return Err(Error::at(
                span,
                format!(
                    "a raw block reads the constant '{}', the word '.ignore_events()' writes in \
                     this tree: rename the constant",
                    builders::ANIM_EVENT_SCRATCH
                ),
            ));
        }
        // A raw block may declare an entry-object local of its own only where lowering declares
        // none of that name.
        for (name, span) in &self.raw_reserved {
            let declared = match *name {
                mir::SELF_OBJ => declares_self_obj,
                builders::ANIM_EVENT_SCRATCH => self.event_scratch,
                _ => self.used_saved_stack_obj,
            };
            if declared {
                let what = if *name == builders::ANIM_EVENT_SCRATCH {
                    "the word '.ignore_events()' writes"
                } else {
                    "the compiler's entry object"
                };
                return Err(Error::at(
                    *span,
                    format!(
                        "'{name}' is {what} in this tree: a raw block may read it but not \
                         declare its own"
                    ),
                ));
            }
        }
        // The events `.ignore_events()` drops go to a word after every other local.
        let after = self
            .event_scratch
            .then(|| mir::Inst::decl(builders::ANIM_EVENT_SCRATCH));
        let out = match assembled {
            Some(nodes) => mir::Finished::from_nodes(
                before
                    .into_iter()
                    .map(mir::Stmt::Inst)
                    .chain(nodes)
                    .chain(after.map(mir::Stmt::Inst))
                    .collect(),
            ),
            None => {
                let events: Vec<mir::Event> = before
                    .into_iter()
                    .map(mir::Event::Inst)
                    .chain(written)
                    .chain(after.map(mir::Event::Inst))
                    .collect();
                mir::Finished::from_events(&events)
            }
        };
        let mut finished = mir::finish_body(out.clone(), &facts);
        // A fixed frame (`locals = N`) too small for the option copies would fail to build:
        // where the copies' reads allow it (`mir::alias_option_temps`), every binding reads its
        // temp in place instead, past the object-wide guards `copy_staging` follows (another
        // tree's frame-word text, or a kept layout elsewhere in the object), since the form
        // that copies every binding does not build, so no bytes or frame residue can differ. Only when the copies overflow the frame (as `.air` counts its words)
        // and the result fits it, so a source that builds keeps its bytes. Not when this
        // tree's own text may name a frame word (a copy may fill the word it shows), with a
        // kept layout, a wide inline call (it reads the nodes after it), or main's rules (the
        // copy is an Expression, whose scratch-pointer write global 34 reads).
        let words = |body: &mir::Finished| mir::frame_words(body.stmts(), facts.min_locals);
        if let Some(n) = self.frame_locals
            && !self.fit_aliases.is_empty()
            && !self.keep_layout
            && self.wide_call.is_none()
            && !facts.main_rules
            && !mir::reads_a_word(&facts.text_reads)
            && words(&finished).is_some_and(|w| w > usize::from(n))
        {
            let fit = std::cell::Cell::new(false);
            let fit_facts = mir::FrameFacts {
                option_aliases: &self.fit_aliases,
                aliased: &fit,
                ..facts.clone()
            };
            let alt = mir::finish_body(out, &fit_facts);
            if fit.get() && words(&alt).is_some_and(|w| w <= usize::from(n)) {
                finished = alt;
            }
        }
        // An option binding read in place dropped its copy, which changes nodes and frame
        // words as a staging in place does (the pass reports whether it read any in place).
        let aliased = aliased.get();
        // A call staged in place has fewer nodes and frame words than the copying form. Where
        // either is observable, the object is lowered again with the copying form: a kept
        // layout (numbered raw branches), main's rules (global 34, a bottom frame read before
        // it is written, a pin), text that may name frame words (`$Local:N`), and a bottom
        // frame left with no word at all (Create Object with flag 0x10 writes word 0).
        if self.staged_in_place || aliased {
            self.env.saw_in_place.set(true);
            let empty_bottom = bottom_frame
                && self.frame_locals.is_none()
                && facts.min_locals == 0
                && !finished.has_line_starting("let ");
            if self.keep_layout
                || facts.main_rules
                || mir::reads_a_word(&facts.text_reads)
                || empty_bottom
            {
                self.env.saw_layout_staging.set(true);
            }
        }
        if self.keep_layout {
            self.env.saw_keep_layout.set(true);
        }
        Ok(finished)
    }

    /// A lifecycle tree's `#[frame(...)]`: `param[0..args]` become addressable and `locals` bounds
    /// the frame, as on a standalone `#[bhav] fn`.
    pub(super) fn set_lifecycle_frame(&mut self, frame: &TreeFrame) {
        self.frame_locals = frame.locals;
        self.pinned_layout = frame.keep_layout;
        self.packed = frame.packed;
        self.frame_format = frame.format;
        self.frame_args = frame.args.map_or(0, usize::from);
        self.fixed_entry = frame.kind.is_some();
    }

    /// Adds `min_locals: N` to a tree header when an `#[slot(N - 1)]` word must be in the frame:
    /// the tree may never name it again (an uninitialized slot a raw primitive or text reads by
    /// number), and `.air` sizes the frame by the words the body names.
    /// The header's `#[frame(locals = K)]` sets the frame size in its place, with no floor
    /// (`write_framed_tree`).
    pub(super) fn push_frame_floor(&self, header: &mut Vec<HeaderField>) {
        if let Some(floor) = self.frame_floor() {
            header.push(HeaderField::MinLocals(floor));
        }
    }

    /// The `min_locals` floor [`Self::push_frame_floor`] puts in the header: the highest
    /// `#[slot]` word plus one, unless the tree has `#[frame(locals = K)]`.
    pub(super) fn frame_floor(&self) -> Option<usize> {
        if self.frame_locals.is_some() {
            return None;
        }
        self.pinned_locals.values().max().map(|top| top + 1)
    }

    pub(super) fn fresh(&mut self, prefix: &str) -> String {
        let id = self.next_id;
        self.next_id += 1;
        let scope = if prefix.starts_with("v_") && !self.inline_call_stack.is_empty() {
            "inline_"
        } else {
            ""
        };
        // A hidden desugar binding (`<option return>`) keeps an `.air`-spellable name.
        let spellable = |c: char| c.is_alphanumeric() || c == '_';
        let prefix: std::borrow::Cow<'_, str> = if prefix.chars().all(spellable) {
            prefix.into()
        } else {
            prefix
                .chars()
                .map(|c| if spellable(c) { c } else { '_' })
                .collect::<String>()
                .into()
        };
        let name = format!("__{scope}{prefix}_{id}");
        // An inlined helper's source local: copies of one declaration (the same helper and
        // statement) get the same origin.
        if !scope.is_empty()
            && let (Some(helper), Some(at)) = (self.inline_call_stack.last(), self.stmt_span)
        {
            let origin = format!("{helper}::{prefix}@{}:{}", at.line, at.column);
            self.local_origins.insert(name.clone(), origin);
        }
        name
    }

    /// Writes one instruction.
    pub(super) fn emit(&mut self, inst: mir::Inst) {
        self.em.push(inst);
    }

    /// Writes `let name;`.
    pub(super) fn emit_decl(&mut self, name: &str) {
        self.em.push(mir::Inst::decl(name));
    }

    /// Writes the call statement `call;`.
    pub(super) fn emit_call(&mut self, call: mir::Call) {
        self.em.push(mir::Inst::call(call));
    }

    /// Opens `if COND {`.
    pub(super) fn open_if(&mut self, cond: impl Into<mir::Cond>) {
        self.em.open_if(cond.into());
    }

    /// Closes the open arm and opens `} else if COND {`.
    pub(super) fn else_if(&mut self, cond: impl Into<mir::Cond>) {
        self.em.else_if(cond.into());
    }

    /// Closes the open arm and opens `} else {`.
    pub(super) fn open_else(&mut self) {
        self.em.open_else();
    }

    /// Closes the open block.
    pub(super) fn close(&mut self) {
        self.em.close();
    }

    /// Opens `'label: while COND {` (`while true {` for the condition `true`).
    pub(super) fn open_while(&mut self, label: Option<&str>, cond: impl Into<mir::Cond>) {
        self.em.open_while(label, Some(cond.into()));
    }

    /// Opens `'label: while true {`, the condition-free loop.
    pub(super) fn open_loop(&mut self, label: Option<&str>) {
        self.em.open_while(label, None);
    }

    /// Opens the labelled block `'label: {`.
    pub(super) fn open_block(&mut self, label: impl AsRef<str>) {
        self.em.open_block(label.as_ref());
    }

    pub(super) fn with_owner_module<T>(
        &mut self,
        module: &str,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let prev = std::mem::replace(&mut self.owner_module, module.to_owned());
        let res = f(self);
        self.owner_module = prev;
        res
    }

    /// Resolves a `tree_ident(...)` / `extern_mod::fn_name(...)` call target, if `callee` is one.
    /// Whether `name` is read-only in `stmts`: assigned, borrowed `&mut`, or handed to an
    /// unshadowed builtin that writes a named local.
    pub(super) fn stmts_write_ident(&self, stmts: &[V2Stmt], name: &str) -> Result<bool> {
        let mut active = Vec::new();
        for b in LOCAL_WRITING_BUILTINS {
            let callee = V2Expr::Ident(Span::default(), (*b).to_owned());
            if !self.user_callable_named(&callee, Span::default())? {
                active.push(*b);
            }
        }
        Ok(stmts_mutate_or_borrow_ident_in(stmts, name, &active))
    }

    /// [`Self::stmts_write_ident`], up to a declaration that shadows `name` (a `let`, or a
    /// `for` / `if let` binding over its own body).
    pub(super) fn stmts_write_ident_unshadowed(
        &self,
        stmts: &[V2Stmt],
        name: &str,
    ) -> Result<bool> {
        let mut active = Vec::new();
        for b in LOCAL_WRITING_BUILTINS {
            let callee = V2Expr::Ident(Span::default(), (*b).to_owned());
            if !self.user_callable_named(&callee, Span::default())? {
                active.push(*b);
            }
        }
        Ok(stmts_write_unshadowed(stmts, name, &active))
    }

    /// [`LOCAL_WRITING_BUILTINS`] less the names a tree or helper shadows in `module` (object
    /// trees and local helpers only where `allow_local`), as a helper body there resolves them.
    pub(super) fn local_writing_builtins_in(
        &self,
        module: &str,
        allow_local: bool,
    ) -> Vec<&'static str> {
        LOCAL_WRITING_BUILTINS
            .iter()
            .copied()
            .filter(|b| {
                !(allow_local && self.env.trees.contains_key(*b))
                    && self.env.lookup_fn(module, b, allow_local).is_none()
            })
            .collect()
    }

    pub(super) fn bind_var(&mut self, name: String, binding: Binding) {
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

    pub(super) fn lookup_var(&self, name: &str) -> Option<&Binding> {
        for scope in self.var_scopes.iter().rev() {
            if let Some(b) = scope.get(name) {
                return Some(b);
            }
        }
        None
    }

    pub(super) fn bind_func_param(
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

    pub(super) fn is_sim_ident(&self, name: &str) -> bool {
        matches!(self.lookup_var(name), Some(Binding::SimHandle))
    }

    pub(super) fn is_frame_me(&self, name: &str) -> bool {
        name == "me" && self.lookup_var(name).is_none()
    }

    /// The running object's handle for its own cells and fields: the Sim handle, or the frame's
    /// `me` where it may be a Sim (in an interaction the Sim is `me`; in a `context = inherit`
    /// tree `me` is whichever object runs it). Both lower to `my.` cells. In an object's own
    /// tree `me` is the object, which has no Sim fields: only its raw cells
    /// ([`Self::is_frame_me`]) apply there, and a `bcon me` table keeps its name.
    pub(super) fn is_my_ident(&self, name: &str) -> bool {
        self.is_sim_ident(name)
            || (self.is_frame_me(name)
                && (self.inherit_tree || matches!(self.tree_ctx, TreeContext::SimOnObject { .. }))
                && !self
                    .env
                    .is_bcon_table_name(&self.owner_module, name, self.in_object_scope))
    }

    /// `self` the running tree's object: [`Self::is_self_ident`], unless a local or parameter
    /// named `self` (a `for self in ..` binding) shadows it.
    pub(super) fn is_self_keyword(&self, name: &str) -> bool {
        self.is_self_ident(name)
            && matches!(self.lookup_var(name), None | Some(Binding::SelfHandle))
    }

    pub(super) fn is_self_ident(&self, name: &str) -> bool {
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
    pub(super) fn self_is_person(&self, name: &str) -> bool {
        self.env.person_object
            && matches!(self.tree_ctx, TreeContext::ObjectSelf)
            && self.is_self_ident(name)
    }

    /// Checks whether reading through the implicit `self` keyword is permitted in the active
    /// receiver context (an explicit `obj: Object` parameter bound to `Binding::SelfHandle` is
    /// already passed explicitly and bypasses this check).
    pub(super) fn check_self_readable(&self, name: &str, span: Span) -> Result<()> {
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
    pub(super) fn set_self_receiver(&mut self, recv: SelfReceiver, label: impl Into<String>) {
        self.self_receiver = recv;
        self.readonly_self_context = recv == SelfReceiver::Ref;
        self.current_fn_label = label.into();
    }

    /// Checks whether mutating `self` via an implicit `self` operation (`self.*`, `destroy_self()`,
    /// `set_graphic()`, `set_dynamic_sprite()`, etc.) is permitted in the active receiver context.
    pub(super) fn check_self_mutable(&self, span: Span, what: &str) -> Result<()> {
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
    pub(super) fn check_self_mutable_alias(&self, span: Span, what: &str) -> Result<()> {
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
    pub(super) fn record_self_alias(&mut self, air_name: &str) {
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
    pub(super) fn forget_saved_self(&mut self, air_name: &str) {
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
    pub(super) fn forget_saved_self_in_raw(&mut self, code: &crate::v2::ast::RawCode) {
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
    pub(super) fn expr_restores_self_cursor(&self, expr: &V2Expr) -> bool {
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
    pub(super) fn expr_may_alias_self(&self, expr: &V2Expr) -> bool {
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
    pub(super) fn place_targets_self(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Field { .. } | V2Expr::Index { .. })
            && self.expr_may_alias_self(Self::place_root_expr(expr))
    }

    /// Records `me` / `stack_obj` mutations when lowering a `context = inherit` tree.
    pub(super) fn note_inherit_target_mutation(&mut self, expr: &V2Expr, is_place: bool) {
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
    pub(super) fn check_place_mutable(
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
    pub(super) fn check_object_mutable(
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
    pub(super) fn check_prim_self_effect(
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
    pub(super) fn is_self_receiver_expr(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Ident(_, name) if name == "self" && self.lookup_var("self").is_none())
    }

    /// Whether `expr` is the unshadowed `stack_obj` receiver (`stack_obj.<method>(sim, ...)`).
    pub(super) fn is_stack_obj_receiver_expr(&self, expr: &V2Expr) -> bool {
        matches!(expr, V2Expr::Ident(_, name) if name == "stack_obj" && self.lookup_var("stack_obj").is_none())
    }

    /// Validates calling a method/tree/lifecycle hook `callee_name` with receiver `callee_recv`.
    pub(super) fn check_receiver_call(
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

    /// Notes that the tree names argument word `index` (see `param_words_used`).
    pub(super) fn note_param_word(&self, index: usize) {
        self.param_words_used
            .set(self.param_words_used.get().max(index + 1));
    }

    /// The `.air` operand holding an object-handle binding (`ObjectId`/typed locals, params, and
    /// `Object` helper params), plus whether it may be a Sim (only untyped handles may).
    /// A parameter's word counts among the words the tree names.
    pub(super) fn object_handle_air(&self, name: &str) -> Option<(String, bool)> {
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
    pub(super) fn handle_field_cell(field: &str, maybe_sim: bool) -> Option<(String, ValueType)> {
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
    pub(super) fn temp_word_index(&self, index: &V2Expr) -> Option<i16> {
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
    pub(super) fn definition_words_handle<'e>(&self, base: &'e V2Expr) -> Option<&'e str> {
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
    pub(super) fn is_neighborhood_data(&self, base: &V2Expr) -> bool {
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
    pub(super) fn captions_may_read_words(&self) -> bool {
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
    pub(super) fn neighborhood_named_word(&self, expr: &V2Expr) -> Option<u8> {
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
    pub(super) fn is_param_attr_place(&self, base: &V2Expr, index: &V2Expr) -> bool {
        matches!(base, V2Expr::Field { base: root, field, .. }
            if field == "attr" && matches!(root.as_ref(), V2Expr::Ident(_, r) if r == "stack_obj"))
            && self.param_word_index(index).is_some()
    }

    /// The parameter word `expr` names: `param[N]` with a constant `N` (and `param` naming no
    /// binding), or an `i16` name bound to one (a tree's parameter, a `#[param(N)]` binding).
    /// The index of an ambient `param[N]` is not range-checked here.
    pub(super) fn param_word_index(&self, expr: &V2Expr) -> Option<i64> {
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
    pub(super) fn sprite_flag_cell(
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

    pub(super) fn self_prefix(&self) -> &'static str {
        match self.tree_ctx {
            TreeContext::ObjectSelf => "my",
            TreeContext::SimOnObject { .. } => "stack",
        }
    }

    pub(super) fn enclosing_cancel_flag(&self) -> Option<(usize, String)> {
        for (idx, frame) in self.cleanup_scopes.iter().enumerate().rev() {
            if let Some(flag) = &frame.cancel_flag {
                return Some((idx, flag.clone()));
            }
        }
        None
    }

    pub(super) fn nearest_air_while_idx(&self) -> Option<usize> {
        self.cleanup_scopes.iter().rposition(|f| f.is_air_while)
    }

    /// Records a statement that declares a local (see `seen_decls`).
    pub(super) fn note_decl(&mut self, stmt: &V2Stmt) {
        // The declaration site is shared by all names in a tuple pattern.
        if let Some(name) = stmt.binding_names().next() {
            self.note_decl_named(crate::v2::specialize::stmt_span(stmt), name);
        }
    }

    /// Records a declaration at `span` (see [`Self::note_decl`]).
    pub(super) fn note_decl_named(&mut self, span: Span, name: &str) {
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
    pub(super) fn local_air_name(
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

/// `events` with the pinned slot's placeholder ([`PIN_SLOT`]) read as word 0.
fn unpin_events(events: &[mir::Event]) -> std::borrow::Cow<'_, [mir::Event]> {
    let unpin = |text: &str| replace_outside_strings(text, PIN_SLOT, "0");
    let unpin_opnd = |o: &mir::Opnd| match o {
        mir::Opnd::Raw(text) if text.contains(PIN_SLOT) => Some(mir::Opnd::of(&unpin(text))),
        _ => None,
    };
    let names_pin = |event: &mir::Event| match event {
        mir::Event::Inst(l) => l.text().contains(PIN_SLOT),
        mir::Event::If(c) | mir::Event::ElseIf(c) | mir::Event::While { cond: Some(c), .. } => {
            c.text().contains(PIN_SLOT)
        }
        mir::Event::Raw(region) => region.text().contains(PIN_SLOT),
        _ => false,
    };
    let unpin_cond = |c: &mir::Cond| {
        c.map_operands(&unpin_opnd)
            .unwrap_or_else(|| mir::Cond::new(unpin(c.text())))
    };
    if !events.iter().any(names_pin) {
        return std::borrow::Cow::Borrowed(events);
    }
    events
        .iter()
        .map(|event| match event {
            mir::Event::Inst(l) if l.text().contains(PIN_SLOT) => mir::Event::Inst(
                l.map_operands(&unpin_opnd)
                    .unwrap_or_else(|| mir::Inst::new(unpin(l.text()))),
            ),
            mir::Event::If(c) if c.text().contains(PIN_SLOT) => mir::Event::If(unpin_cond(c)),
            mir::Event::ElseIf(c) if c.text().contains(PIN_SLOT) => {
                mir::Event::ElseIf(unpin_cond(c))
            }
            mir::Event::While {
                label,
                cond: Some(c),
            } if c.text().contains(PIN_SLOT) => mir::Event::While {
                label: label.clone(),
                cond: Some(unpin_cond(c)),
            },
            mir::Event::Raw(region) if region.text().contains(PIN_SLOT) => {
                let text = unpin(region.text());
                mir::Event::Raw(mir::RawRegion::new(text.lines()))
            }
            other => other.clone(),
        })
        .collect::<Vec<_>>()
        .into()
}

/// Whether an `.air` identifier token of the body lowering wrote as `events` is `name`
/// (comments and strings are not tokens, and neither is a part of a qualified constant's name
/// such as `name.tuning`, since a local has no fields, nor the tree a `call name` runs). A body
/// that does not lex counts as naming it.
fn names_token(events: &[mir::Event], name: &str) -> bool {
    // The MIR keeps `if`, `else`, `while` and a `while true` loop's `true` in its headers,
    // not in any line's tokens.
    let header = |e: &mir::Event| match e {
        mir::Event::If(_) => name == "if",
        mir::Event::ElseIf(_) => matches!(name, "if" | "else"),
        mir::Event::Else => name == "else",
        mir::Event::While { cond, .. } => name == "while" || (name == "true" && cond.is_none()),
        _ => false,
    };
    if events.iter().any(header) {
        return true;
    }
    // A token scan over each instruction, condition and region alone is one over the text: no
    // pattern below spans a line break.
    let body = mir::Finished::from_events(events);
    mir::with_body_tokens(body.stmts(), |lines| {
        lines.iter().any(|tokens| names_token_in(tokens, name))
    })
    .unwrap_or(true)
}

/// [`names_token`] over one instruction's or condition's tokens.
fn names_token_in(tokens: &[crate::lexer::Token], name: &str) -> bool {
    use crate::lexer::TokenKind as T;
    let dot = |i: Option<usize>| {
        i.and_then(|i| tokens.get(i))
            .is_some_and(|t| matches!(t.kind, T::Dot))
    };
    let ident = |i: Option<usize>, word: &str| {
        i.and_then(|i| tokens.get(i))
            .is_some_and(|t| matches!(&t.kind, T::Ident(k) if k == word))
    };
    // The tree `call x`, `subroutine x` or `subroutine(x ..)` names.
    let after_call = |i: usize| {
        ident(i.checked_sub(1), "call")
            || ident(i.checked_sub(1), "subroutine")
            || (i
                .checked_sub(1)
                .and_then(|i| tokens.get(i))
                .is_some_and(|t| matches!(t.kind, T::LParen))
                && ident(i.checked_sub(2), "subroutine"))
    };
    tokens.iter().enumerate().any(|(i, t)| {
        matches!(&t.kind, T::Ident(n) if n == name)
            && !dot(i.checked_sub(1))
            && !dot(Some(i + 1))
            && !after_call(i)
    })
}

/// The type of a named engine word.
#[derive(Clone, Copy)]
pub enum EngineWordTy {
    I16,
    ObjectId,
    /// A bitflags type by key (`std::flags`, or the untyped engine flags word).
    Flags(&'static str),
    /// An engine enum by key (`std::engine`). The word takes its enum's variants; unless the
    /// enum is one of [`STRICT_WORD_ENUM_KEYS`], it also keeps every raw `i16` use of the
    /// cell (see [`keeps_i16_uses`]).
    Enum(&'static str),
}

/// The engine word enums that keep v3.2 Wave 6B-2's strict rules (`facing`'s `Direction`,
/// `gender_kind`'s `PersonKind`): no arithmetic, compound stores or number patterns. Every
/// other engine word enum (Wave 6C-Types-1's `Posture`, `RouteResult`, `TimeOfDay`, ..) is
/// lenient and keeps the uses of the `i16` it was.
pub const STRICT_WORD_ENUM_KEYS: &[&str] = &[DIRECTION_KEY, PERSON_KIND_KEY];

/// Whether an engine word of type `ty` keeps every raw `i16` use of its cell (operands,
/// arithmetic, compound stores, number patterns): an `i16`, an engine `bitflags` word, or an
/// engine enum word outside [`STRICT_WORD_ENUM_KEYS`].
pub fn keeps_i16_uses(ty: EngineWordTy) -> bool {
    match ty {
        EngineWordTy::I16 | EngineWordTy::Flags(_) => true,
        EngineWordTy::ObjectId => false,
        EngineWordTy::Enum(key) => !STRICT_WORD_ENUM_KEYS.contains(&key),
    }
}

/// A named object-data or person-data word.
#[derive(Clone, Copy)]
pub struct EngineWord {
    pub index: u8,
    pub ty: EngineWordTy,
    /// Whether a script may store into it. The engine traps a store of a different value
    /// into object data words 2, 3 and 11, so those are read-only by name.
    pub writable: bool,
}

impl EngineWord {
    pub(super) fn value_type(self) -> ValueType {
        match self.ty {
            EngineWordTy::I16 => ValueType::I16,
            EngineWordTy::ObjectId => ValueType::ObjectId,
            EngineWordTy::Flags(key) => ValueType::Bitflags(key.to_owned()),
            EngineWordTy::Enum(key) => ValueType::Enum(key.to_owned()),
        }
    }
}

const fn word(index: u8, ty: EngineWordTy) -> EngineWord {
    EngineWord {
        index,
        ty,
        writable: true,
    }
}

const DIRECTION_KEY: &str = "enum::std::engine::Direction";
const PERSON_KIND_KEY: &str = "enum::std::engine::PersonKind";

/// Object-data words every object (Sims included) exposes by name: `self.broken` is
/// `self.data[15]`, read and written exactly like it. The indices and meanings are the
/// engine's (sims-vm `placement.rs`, `placement/find.rs`, `buy.rs`, `daily.rs`, `animator.rs`,
/// `tick.rs`, `primitives/find_best_object.rs`).
pub const OBJECT_DATA_WORDS: &[(&str, EngineWord)] = &[
    // The offset into the object's draw group (`self.graphic` named it first).
    ("graphic", word(0, EngineWordTy::I16)),
    // Facing, 0..7 in eighths of a turn clockwise from north.
    ("facing", word(1, EngineWordTy::Enum(DIRECTION_KEY))),
    // The object whose slot holds this one (read-only).
    (
        "container",
        EngineWord {
            index: 2,
            ty: EngineWordTy::ObjectId,
            writable: false,
        },
    ),
    // The levels the object may stand at.
    ("allowed_heights", word(4, EngineWordTy::Flags(HEIGHT_KEY))),
    // Which sides have a wall, relative to the facing (written by the engine).
    (
        "wall_adjacency",
        word(
            5,
            EngineWordTy::Flags("bitflags::std::flags::WallAdjacency"),
        ),
    ),
    // How much the object adds to (or, negative, takes from) the score of the room it stands
    // in; outdoors only a negative value counts (sims-sim `rooms.rs` `count_object`).
    ("room_impact", word(7, EngineWordTy::I16)),
    // Movement and intersection flags; any bitflags type converts (`std::flags::ObjectFlags`).
    ("flags", word(8, EngineWordTy::Flags(ANY_BITFLAGS))),
    // The wall-placement rules: a lenient engine `bitflags` word, like `wall_adjacency`. It
    // takes flag methods (`self.wall_placement.set(WallPlacement::NoCorner)`) and still every
    // numeric use (`self.wall_placement flag_set 5`, `self.wall_placement == 0`).
    (
        "wall_placement",
        word(
            13,
            EngineWordTy::Flags("bitflags::std::flags::WallPlacement"),
        ),
    ),
    // Nonzero makes the object an obstacle the route planner may cross at cost 10; at 0 it is
    // a hard obstacle (or left out, when people may pass it by `flags`). Only zero and nonzero
    // differ (sims-vm `routing/planner.rs` `COST`, 0x4817e9, 0x482599..0x4827b9).
    ("route_cost", word(10, EngineWordTy::I16)),
    // Broken (a broken object sells for half).
    ("broken", word(15, EngineWordTy::I16)),
    // A walk's pace: 0 walks, 1 runs (sims-vm `animator.rs` `PACE`: the walk's state and speed
    // run only at 1, its look-ahead at any nonzero value).
    (
        "pace",
        word(17, EngineWordTy::Enum("enum::std::engine::Pace")),
    ),
    // The lockout countdown (sims-vm `memory.rs` `LOCKOUT`, `autonomy.rs` `IN_USE`).
    ("in_use", word(25, EngineWordTy::I16)),
    // How a light source lights the lot: 1 casts a local light, which the room count marks on
    // the tiles around the object (its floor pools) and turns into a light that falls on the
    // people in its room; picking the object up clears those marks. The original's light
    // sources set it to 1 in their init and never change it (switching a lamp off sets `light`
    // to 0). The engine compares it with 1 and hands it to its light-map services as their
    // mode (sims-render `lot.rs` `gives_light`; legacy `lot_environment/objects.rs`,
    // `lot_placement.rs`).
    ("light_mode", word(16, EngineWordTy::I16)),
    // Weight, and the weight a container may hold.
    ("weight", word(27, EngineWordTy::I16)),
    ("support_strength", word(28, EngineWordTy::I16)),
    // The scores Find Best Object gives the object for each function (sims-vm
    // `primitives/find_best_object.rs`, the table at 0x44f641), by `.air`'s function names.
    ("prep_score", word(31, EngineWordTy::I16)),
    ("cook_score", word(32, EngineWordTy::I16)),
    ("surface_score", word(33, EngineWordTy::I16)),
    // Nonzero hides the object: a hidden person's motives do not decay (sims-vm `tick.rs`
    // `HIDDEN`).
    ("hidden", word(34, EngineWordTy::I16)),
    // Where the object may be placed: 0 anywhere, 1 only on tiles outside every enclosure,
    // 2 only inside one (sims-vm `placement/find.rs` `TILE_FLAG_RULE`, 0x433311; sims-sim
    // `rooms.rs` tile flag 4, 0x489260).
    (
        "outdoor_rule",
        word(30, EngineWordTy::Enum("enum::std::engine::OutdoorRule")),
    ),
    ("dispose_score", word(36, EngineWordTy::I16)),
    ("wash_dish_score", word(37, EngineWordTy::I16)),
    ("eating_surface_score", word(38, EngineWordTy::I16)),
    ("clean_score", word(39, EngineWordTy::I16)),
    // The second flags word.
    (
        "flags2",
        word(
            40,
            EngineWordTy::Flags("bitflags::std::flags::ObjectFlags2"),
        ),
    ),
    // The current (depreciated) value.
    ("value", word(41, EngineWordTy::I16)),
    // What the object may stand on.
    ("placement", word(42, EngineWordTy::Flags(PLACEMENT_KEY))),
    // Buy-mode flags.
    (
        "buy_flags",
        word(43, EngineWordTy::Flags("bitflags::std::flags::BuyFlags")),
    ),
    // The light the object gives. When `flags2` holds `LightSource` and the object stands on
    // the lot, the room count adds it to its room's lamp light (a window's to its window
    // light), and a lamp that gives light is drawn lit (sims-sim `rooms.rs` `count_object`,
    // sims-render `lot.rs` `gives_light`).
    ("light", word(51, EngineWordTy::I16)),
    // The object a Snap that did not fit collided with, or 0 (sims-vm `primitives/snap.rs`
    // `WORD_54`, 0x454e09..0x454e9b).
    ("snap_blocker", word(54, EngineWordTy::I16)),
    ("category", word(59, EngineWordTy::I16)),
    ("serving_surface_score", word(61, EngineWordTy::I16)),
    // How many people are using the object; buy mode sells only an unused one (sims-vm
    // `buy.rs` `DATA_USE_COUNT`, `lifecycle.rs`).
    ("use_count", word(62, EngineWordTy::I16)),
    ("gardening_score", word(64, EngineWordTy::I16)),
    ("wash_hands_score", word(65, EngineWordTy::I16)),
    // v2.36: the slot of its container the object is in, -1 in none (sims-vm
    // `placement/links.rs` `CONTAINER_SLOT`).
    ("container_slot", word(3, EngineWordTy::I16)),
    // Nonzero: the end of a route leaves the facing the walk had (it does not turn to the
    // path's last step, and the walk does not slow to a timed stop); the route's end clears
    // it (sims-vm `primitives/go_to_slot.rs` `WORD_9`, `animator.rs`).
    ("route_keeps_facing", word(9, EngineWordTy::I16)),
    // The date stamp the factory writes at creation, from the clock globals: year, month,
    // day, hour and minute (sims-vm `factory.rs`, kept on reset).
    ("year_made", word(45, EngineWordTy::I16)),
    ("month_made", word(46, EngineWordTy::I16)),
    ("day_made", word(47, EngineWordTy::I16)),
    ("hour_made", word(24, EngineWordTy::I16)),
    ("minute_made", word(21, EngineWordTy::I16)),
    // The rotation step, in eighths of a turn (sims-vm `buy.rs`, `buy/held.rs`).
    ("rotation_step", word(23, EngineWordTy::I16)),
    // The object's age in months, which the engine writes on reset and every day (sims-vm
    // `daily.rs` `MONTHS`).
    ("age_months", word(48, EngineWordTy::I16)),
    // How the last Snap that did not fit ended: 0 fit, 1 asked a person to make way, 2 off
    // the lot (sims-vm `primitives/snap.rs`).
    (
        "snap_result",
        word(52, EngineWordTy::Enum("enum::std::engine::SnapResult")),
    ),
    // The directions the object closes off, eight bits for directions 0 to 7 relative to
    // its facing (sims-vm `placement/find.rs` `CLOSED`, `routing/planner.rs`).
    (
        "closed_directions",
        word(
            53,
            EngineWordTy::Flags("bitflags::std::flags::ClosedDirections"),
        ),
    ),
    // Bit 0 set on two objects: they cannot share a tile (sims-vm `placement/find.rs`
    // `EXCLUSIVE`).
    ("tile_exclusive", word(63, EngineWordTy::I16)),
    // The number of slots the object holds, less one (sims-vm `factory.rs`, kept on reset).
    ("last_slot", word(67, EngineWordTy::I16)),
    // v3.3 Wave 7A-1: the object version its definition gives (OBJD word 49, byte 0x62),
    // which every reset copies in again (sims-vm `factory.rs` `word::DATA_58`, `reset`
    // 0x431be1). The engine reads it nowhere else; a script's write lasts until the next
    // reset.
    ("object_version", word(58, EngineWordTy::I16)),
    // v3.3 Wave 7I-1: nonzero, the scheduler also runs the object in a partial pass, one made
    // while the game is paused (global 17) or while globals 19 and 10 are both set. The engine
    // copies `data[60] != 0` into scheduler flag 2 when it refreshes the object's flags (when
    // it makes the object, on a visit, and when buy mode places it: sims-vm `factory.rs`
    // `refresh_flags`, 0x4457ef), and a partial pass skips an object without that flag
    // (`tick/scheduler.rs` `IN_PARTIAL`, 0x46d553). Only zero and nonzero differ.
    ("runs_while_paused", word(60, EngineWordTy::I16)),
];

/// Person-data words a Sim exposes by name: `sim.job_level` is `sim.person[57]`, read and
/// written exactly like it. The indices are the engine's (sims-vm `outfits.rs`, `caf.rs`,
/// `autonomy.rs`, `animate.rs`, `head.rs`, `people.rs`, `travel.rs`, `tick.rs`,
/// `routing/slot.rs`, `routing/planner.rs`, `primitives/go_to_slot.rs`, `primitives/idle.rs`).
pub const SIM_PERSON_WORDS: &[(&str, EngineWord)] = &[
    (
        "posture",
        word(0, EngineWordTy::Enum("enum::std::engine::Posture")),
    ),
    // Something for the interface to show over the Sim; the Sim's tick hands it over and
    // clears it (sims-vm `tick.rs` `REQUEST`).
    ("show_request", word(1, EngineWordTy::I16)),
    // The body suit (sims-vm `outfits.rs` `BODY_SUIT`).
    ("suit", word(8, EngineWordTy::I16)),
    // Outfit variant and left/right hand pieces (sims-vm `outfits.rs`).
    ("outfit_variant", word(21, EngineWordTy::I16)),
    ("hand_left", word(22, EngineWordTy::I16)),
    ("hand_right", word(23, EngineWordTy::I16)),
    // Nonzero draws the censor mosaic over the Sim; an animation's "censor" event writes it
    // (sims-vm `clip_events.rs`, 0x5912fd; sims-render `censor.rs`, 0x4ac707).
    ("censor", word(30, EngineWordTy::I16)),
    // Counted up every tick (sims-vm `tick.rs` `TICKS`).
    ("tick_count", word(27, EngineWordTy::I16)),
    // Nonzero stops the motives decaying (sims-vm `tick.rs` `NO_DECAY`).
    ("no_motive_decay", word(29, EngineWordTy::I16)),
    // The Sim's neighborhood record ID (sims-vm `autonomy.rs` `NEIGHBOR`, `travel.rs`).
    ("neighbor_id", word(31, EngineWordTy::I16)),
    // 0 for a member of the household that lives on the lot (sims-vm `tick.rs` `VISITOR`).
    ("visitor_kind", word(32, EngineWordTy::I16)),
    ("pets_outside", word(34, EngineWordTy::I16)),
    // Highest autonomy threshold of an interaction entry the Sim takes (sims-vm `autonomy.rs`).
    ("autonomy_level", word(36, EngineWordTy::I16)),
    // The side of an object or seat a route chose (sims-vm `routing/slot.rs`,
    // `primitives/go_to_slot.rs`; `std::flags::RouteSide`).
    (
        "route_side",
        word(37, EngineWordTy::Flags("bitflags::std::flags::RouteSide")),
    ),
    // Head-look target object, mode flags, limit flag, and countdown (sims-vm `head.rs`).
    ("head_target", word(41, EngineWordTy::I16)),
    ("head_mode", word(42, EngineWordTy::I16)),
    ("head_at_limit", word(44, EngineWordTy::I16)),
    ("head_countdown", word(45, EngineWordTy::I16)),
    ("job_type", word(56, EngineWordTy::I16)),
    // A child's school grade.
    ("job_level", word(57, EngineWordTy::I16)),
    // Skin tone index: 1 light, 2 dark, 3 medium (sims-vm `people.rs` `SKIN`, `caf.rs`).
    (
        "skin_tone",
        word(60, EngineWordTy::Enum("enum::std::engine::SkinTone")),
    ),
    ("family", word(61, EngineWordTy::I16)),
    // Result code written when a route finishes (sims-vm `primitives/go_to_slot.rs` `ROUTE_RESULT`).
    (
        "route_result",
        word(62, EngineWordTy::Enum("enum::std::engine::RouteResult")),
    ),
    // Sex and species.
    ("gender_kind", word(65, EngineWordTy::Enum(PERSON_KIND_KEY))),
    // Home lot/house number (sims-vm `travel.rs` `PERSON_HOME`).
    ("home_house", word(67, EngineWordTy::I16)),
    // Bit 0: bypasses room and collision checks (sims-vm `primitives/go_to_slot.rs` `NO_ROOM`).
    ("no_room", word(68, EngineWordTy::I16)),
    // Nonzero: nothing interrupts the Sim's idle (sims-vm `primitives/idle.rs`, the interrupt
    // test gives false at once).
    ("no_idle_interrupt", word(71, EngineWordTy::I16)),
    // Placement footprint extension mask set at route end (sims-vm `primitives/go_to_slot.rs`
    // `EXTENSION`, `routing/slot.rs` `WORD_73`).
    ("footprint_extension", word(73, EngineWordTy::I16)),
    // A date's link: the companion's word names the leader, the leader's names the companion
    // negated, 0 none. A store queues the date indicator.
    ("date_partner", word(77, EngineWordTy::I16)),
    // Fame, in half-stars.
    ("fame", word(81, EngineWordTy::I16)),
    // Bit 0: person is currently carried (sims-vm `routing/planner.rs` `CARRIED`,
    // `placement/find.rs` `PERSON_CARRIED`).
    ("carried", word(84, EngineWordTy::I16)),
    // v2.36: 0x7ae when the Sim's Init runs: the factory does not attach it to a neighborhood
    // record, and clears the word (sims-vm `person_factory.rs` `NO_ATTACH`).
    ("no_attach", word(25, EngineWordTy::I16)),
    // Nonzero: drawn when standing one floor above the floor in view (sims-vm `frame.rs`
    // `UPPER_LEVEL`).
    ("upper_level", word(40, EngineWordTy::I16)),
    // Job performance (the job panel's, sims-ui `household.rs` `PERFORMANCE`).
    ("job_performance", word(63, EngineWordTy::I16)),
    // 1 when the Sim stands on a pool tile of the lot, which a refresh writes; the clip
    // lookup and the walk's stop read it (sims-vm `animator/walk.rs`, `animator.rs`
    // `SPECIAL`).
    ("on_pool_tile", word(64, EngineWordTy::I16)),
    // Nonzero: a seated animator keeps its foreground clip (sims-vm `animator.rs`
    // `SEATED_HOLD`).
    ("seated_hold", word(78, EngineWordTy::I16)),
    // The fame score (sims-vm `tick/panels.rs`, `travel/trip.rs`; sims-ui `household.rs`
    // `FAME_SCORE`); `fame` is the half-stars.
    ("fame_score", word(80, EngineWordTy::I16)),
    // v3.2 Wave 6B-2: the interest scores, 0..=1000 (sims-ui `household.rs` `INTEREST_WORDS`,
    // the interests panel's order). A child's toys, aliens, pets and school interests are kept
    // in the words of travel, money, politics and sixties (46..=49).
    ("interest_exercise", word(13, EngineWordTy::I16)),
    ("interest_food", word(14, EngineWordTy::I16)),
    ("interest_parties", word(16, EngineWordTy::I16)),
    ("interest_style", word(20, EngineWordTy::I16)),
    ("interest_film", word(26, EngineWordTy::I16)),
    ("interest_travel", word(46, EngineWordTy::I16)),
    ("interest_money", word(47, EngineWordTy::I16)),
    ("interest_politics", word(48, EngineWordTy::I16)),
    ("interest_sixties", word(49, EngineWordTy::I16)),
    ("interest_weather", word(50, EngineWordTy::I16)),
    ("interest_sports", word(51, EngineWordTy::I16)),
    ("interest_music", word(52, EngineWordTy::I16)),
    ("interest_outdoors", word(53, EngineWordTy::I16)),
    ("interest_technology", word(54, EngineWordTy::I16)),
    ("interest_romance", word(55, EngineWordTy::I16)),
    // The sign of the zodiac, 1..=12, or 0 until the personality panel works it out
    // (sims-ui `household.rs` `ZODIAC`).
    ("zodiac", word(70, EngineWordTy::I16)),
    // The footprint extension the end of the next route gives `footprint_extension` (word 73);
    // Generic Sims Call 15 writes it from temp 0 (sims-vm `primitives/generic.rs` `COPIED`,
    // `primitives/go_to_slot.rs` `WORD_72`).
    ("next_footprint_extension", word(72, EngineWordTy::I16)),
    // v3.3 Wave 7I-1: the away badge. The work and school vehicles' away trees set it to 1
    // while the person is off the lot and clear it on return; a positive value marks the person
    // away, so a frozen home and an aborted away tree bring them back (sims-vm
    // `travel/eligibility.rs` `PERSON_AWAY_BADGE`, read by 0x4ea78c; `people.rs`,
    // `travel/frozen_home.rs`).
    ("away_badge", word(87, EngineWordTy::I16)),
];

/// v3.4 Wave 10E-1: person words lowering names that the lift does not write yet. The lift
/// (`sims-antics-lift` `engine_names.rs`) and the lint (`sims-antics-lint` `fields.rs`) read
/// [`SIM_PERSON_WORDS`] to spell and propose names, so a name there changes what they write;
/// these are kept apart until a lift wave writes them and the corpus is relifted, and then
/// move into [`SIM_PERSON_WORDS`]. Lowering reads both alike (`sim_person_word`).
pub const SIM_PERSON_WORDS_UNLIFTED: &[(&str, EngineWord)] = &[
    // How the person is drawn and heard (`std::flags::PersonEffects`: the tints, the hidden
    // markers over the head, the voice, the footsteps). A write releases the running
    // object's cached portraits (`sims-vm` `memory.rs`, 0x4538fd).
    (
        "effect_flags",
        word(
            74,
            EngineWordTy::Flags("bitflags::std::flags::PersonEffects"),
        ),
    ),
];

/// Read-only words of an object's definition, read through the stack object (`sims-vm`
/// `memory.rs` scope 21, the stack object's definition as words; the word meanings are the
/// engine's, `factory.rs` `word`): `object_type` is word 9 (2 for a person) and `sub_index`
/// word 11, a tile's place in its group (high byte, signed, its first offset; low byte its
/// second; -1 the group's catalog master).
///
/// v2.36 names more (sims-vm `factory.rs` `word`; word `i` is the definition's byte `2 * i`):
/// `base_graphic` (3) and `graphic_count` (4), the draw group's first graphic and how many
/// (sims-formats `behavior.rs`); `interaction_group` (8), a tile's group pairing number;
/// `group_id` (10), the multi-tile group, 0 for a single tile; `guid_low` and `guid_high`
/// (14, 15); `catalog_price` (18), which the factory copies to the object's `value`;
/// `dynamic_sprite_count` (65); `build_kind` (69), which room routing, placement and the
/// architecture value read; and `original_guid_low` (70), the low word of the GUID a made
/// Sim's definition was copied from (sims-sim `characters.rs` `ORIGINAL_GUID_WORDS`).
pub(super) fn definition_field(name: &str) -> Option<u8> {
    DEFINITION_FIELDS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, i)| i)
}

/// `definition_field`'s names and words, the one table lowering and the
/// `untyped_engine_field` lint share.
pub const DEFINITION_FIELDS: &[(&str, u8)] = &[
    ("base_graphic", 3),
    ("graphic_count", 4),
    ("interaction_group", 8),
    ("object_type", 9),
    ("group_id", 10),
    ("sub_index", 11),
    ("guid_low", 14),
    ("guid_high", 15),
    ("catalog_price", 18),
    ("dynamic_sprite_count", 65),
    ("build_kind", 69),
    ("original_guid_low", 70),
];

/// v3.4 Wave 10E-1: the neighborhood's data words `neighborhood.<name>` names, each the same
/// read-only cell as `neighborhood.data[N]` (scope 34, `sims-vm` `memory.rs`, 0x4531bf).
///
/// - `tutorial_house` (word 2): the tutorial house's number. While the tutorial flag
///   (`world.tutorial`, global 26) is set, the neighborhood's save writes the house played
///   there (sims-sim `neighborhood_store/record.rs` `write_back_world`, 0x4252cc); a family
///   that moves into that house clears it (sims-content `family_import.rs`).
pub(super) const NEIGHBORHOOD_WORDS: &[(&str, u8)] = &[("tutorial_house", 2)];

/// `h.neighbor.<name>`: a read-only cell of the neighborhood record the stack object names, as
/// `set_to_next(neighbor)` leaves it (`sims-vm` `memory.rs`).
///
/// - Scope 24, the record's fields, each 0 when the stack object names no record:
///   `person_on_lot` (0, the ID of the record's person on this lot, or 0), `in_selected_family`
///   (1), `age` (2, the record's person word 58), `friend_count` (5), `family_house` (6, the
///   house of the family that holds the record) and `family_friend_count` (9, the friend count
///   of the family the record's word 61 names). Fields 3 and 4 read 0, and 7 and 8 read
///   bits 0 and 1 of the family's flags; `neighbor.field[i]` reads any field.
/// - Scope 32, the record's person data, by the names a Sim's person words have
///   (`neighbor.family` is word 61) and as `neighbor.person[i]`. Naming no record is native
///   error 0x37.
pub(super) fn neighbor_cell(name: &str) -> Option<(String, ValueType)> {
    let field = |i: u8, ty| Some((format!("scope(24, {i})"), ty));
    match name {
        "person_on_lot" => field(0, ValueType::ObjectId),
        "in_selected_family" => field(1, ValueType::Bool),
        "age" => field(2, ValueType::I16),
        "friend_count" => field(5, ValueType::I16),
        "family_house" => field(6, ValueType::I16),
        "family_friend_count" => field(9, ValueType::I16),
        other => {
            sim_person_word(other).map(|w| (format!("scope(32, {})", w.index), w.value_type()))
        }
    }
}

/// `h.neighbor.field[i]` (scope 24, fields 0..=9) or `h.neighbor.person[i]` (scope 32, words
/// 0..=255).
pub(super) fn neighbor_indexed_scope(field: &str) -> Option<(u8, i64)> {
    match field {
        "field" => Some((24, 9)),
        "person" => Some((32, 255)),
        _ => None,
    }
}

/// The object-data word of a named object field (`broken` → 15).
pub(super) fn object_data_word(name: &str) -> Option<EngineWord> {
    OBJECT_DATA_WORDS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, w)| w)
}

/// The person-data word of a named Sim field (`job_level` → 57).
pub(super) fn sim_person_word(name: &str) -> Option<EngineWord> {
    SIM_PERSON_WORDS
        .iter()
        .chain(SIM_PERSON_WORDS_UNLIFTED)
        .find(|(n, _)| *n == name)
        .map(|&(_, w)| w)
}

/// The frame word `N` an `.air` operand names, written `local[N]`, `scope(25, N)` or as the
/// `#[slot(N)]` local `__slotN_<name>`; `None` for any other operand.
fn frame_local_word(air_name: &str) -> Option<u16> {
    let digits = air_name
        .strip_prefix("local[")
        .and_then(|r| r.strip_suffix(']'))
        .or_else(|| {
            air_name
                .strip_prefix("scope(25,")
                .and_then(|r| r.strip_suffix(')'))
                .map(str::trim)
        })
        .or_else(|| air_name.strip_prefix("__slot")?.split('_').next())?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod names_token_tests {
    use super::{names_token, names_token_in};
    use crate::v2::mir::Emitter;

    fn events(body: &str) -> Vec<crate::v2::mir::Event> {
        let mut em = Emitter::new();
        em.raw_lines(body.lines(), true);
        em.into_events()
    }

    /// A body's instructions name a token as the body's whole text does, MIR or not.
    #[test]
    fn names_token_reads_each_line_as_the_text() {
        let bodies = [
            "    let x = 1;\n    call x(1);\n    if x.tuning == 2 {\n        y := x;\n    }\n",
            "    subroutine(x, 1);\n    my.attr[0] := \"x\";\n    return true;\n",
            "    subroutine x;\n    while y != 2 {\n        y := y;\n    }\n",
            "    // x\n    y := 1;\n",
            "    @n0: x := 1 -> true: 1, false: 2;\n",
            "    while true {\n        if x == 1 {\n            break;\n        } else {\n            \
             y := 2;\n        }\n    }\n",
        ];
        for body in bodies {
            let tokens = crate::lexer::tokenize(body).expect("lexes");
            for name in [
                "x", "y", "tuning", "call", "n0", "if", "else", "while", "true",
            ] {
                assert_eq!(
                    names_token(&events(body), name),
                    names_token_in(&tokens, name),
                    "{name} in {body}"
                );
            }
        }
        // A body that does not lex counts as naming it.
        assert!(names_token(&events("    y := \"open;\n"), "x"));
    }
}
