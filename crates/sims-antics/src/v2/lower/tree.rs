//! `TreeLowerer` core: construction, body/frame bookkeeping, the `.air` line writer, fresh names,
//! variable bindings and `finish` (per-tree post-passes).

use super::*;

mod engine_words;
mod receivers;
mod word_places;

use engine_words::frame_local_word;
pub use engine_words::{
    DEFINITION_FIELDS, EngineWord, EngineWordTy, OBJECT_DATA_WORDS, SIM_PERSON_WORDS,
    SIM_PERSON_WORDS_UNLIFTED, STRICT_WORD_ENUM_KEYS, keeps_i16_uses,
};
pub(super) use engine_words::{
    NEIGHBORHOOD_WORDS, definition_field, neighbor_cell, neighbor_indexed_scope, object_data_word,
    sim_person_word,
};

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
