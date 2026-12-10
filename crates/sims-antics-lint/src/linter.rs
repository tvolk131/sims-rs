//! The file linter: emission, the file and member walks, and name scopes.

use super::*;

impl FileLinter<'_> {
    /// Whether a bare call to `name` in this file may resolve to a user function or tree,
    /// which takes it over a builtin of the same name.
    pub(super) fn user_fn(&self, name: &str) -> bool {
        self.callables
            .as_ref()
            .is_none_or(|names| names.contains(name))
    }

    /// Whether a bare call to `name` in the body being linted surely is `std::rel`'s
    /// [`REL_TRY_HELPERS`] one: the file imports it under its own name, and no function or
    /// tree in the body's scope (the file's, its object's members, the template it extends)
    /// takes the name first. A template the linted files do not declare may bring any name.
    pub(super) fn std_rel_sure(&self, name: &str) -> bool {
        self.std_rel_try.contains(name)
            && self
                .own_callables
                .as_ref()
                .is_some_and(|own| !own.contains(name))
    }

    /// Whether a bare call to `name` in this file surely resolves to a user function or
    /// tree. A rule that reports more when a call is a user's (a read of an unassigned
    /// local) asks this, not [`Self::user_fn`].
    pub(super) fn sure_user_fn(&self, name: &str) -> bool {
        self.sure_callables.contains(name)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: Option<String>,
        suggestion: Option<String>,
        note: Option<String>,
    ) {
        self.emit_with_fix(rule_name, at, message, help, suggestion, note, None);
    }

    /// [`Self::emit`] with no suggestion and no note.
    pub(super) fn warn(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: Option<String>,
    ) {
        self.emit(rule_name, at, message, help, None, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_with_fix(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: Option<String>,
        suggestion: Option<String>,
        note: Option<String>,
        fix: Option<LintFix>,
    ) {
        let severity = rule(rule_name).map_or(Severity::Warning, |r| r.severity);
        self.diags.push(LintDiagnostic {
            rule: rule_name,
            severity,
            file: self.file.to_owned(),
            line: at.line,
            column: at.column,
            message,
            help,
            suggestion,
            note,
            fix,
        });
    }

    /// Queues a behavioral-only candidate of `rule` at `at`: a `MaybeIncorrect` rewrite
    /// (`edits`, with the `use` lines `imports`) that builds other bytes, which a behavioral
    /// lift applies only where its proof holds. `lint` never reports it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn behavioral_candidate(
        &mut self,
        rule: &'static str,
        at: Span,
        message: String,
        help: String,
        suggestion: Option<String>,
        edits: Vec<TextEdit>,
        imports: Vec<String>,
    ) {
        self.behavioral.push(LintDiagnostic {
            rule,
            severity: Severity::Warning,
            file: self.file.to_owned(),
            line: at.line,
            column: at.column,
            message,
            help: Some(help),
            suggestion,
            note: None,
            fix: Some(LintFix {
                edits,
                imports,
                applicability: Applicability::MaybeIncorrect,
            }),
        });
    }

    /// Source text from `at` to the end of its line.
    pub(super) fn text_at(&self, at: Span) -> &str {
        self.lines
            .get(at.line.wrapping_sub(1))
            .and_then(|l| l.get(at.column.saturating_sub(1)..))
            .unwrap_or("")
    }

    pub(super) fn lint_file(&mut self, file: &V2File) {
        for item in &file.items {
            self.air_consts = air_consts(file, &[]);
            self.guid_scope = guid_scope(file, None);
            self.me_bcon = self.symbols.bcon_names.contains("me");
            match item {
                V2Item::Fn(f) => self.lint_fn(f),
                V2Item::Const(c) if !c.is_pub => self.unused_const(c),
                // A template from another file may read the entry too.
                V2Item::ExternBcon(b)
                    if !b.is_pub
                        && !file.items.iter().any(
                            |i| matches!(i, V2Item::Object(o) if foreign_template(file, o)),
                        ) =>
                {
                    self.unused_extern_bcon(b);
                }
                V2Item::Object(o) => {
                    self.object = Some(o.name.clone());
                    self.object_template = o.from_template.as_ref().map(|(t, _)| t.clone());
                    self.foreign_template = foreign_template(file, o);
                    // A template in another module may link one: unknown here, so assumed.
                    self.object_semi_global = self.foreign_template
                        || links_semi_global(&o.members)
                        || o.from_template.as_ref().is_some_and(|(t, _)| {
                            file.items.iter().any(|i| {
                                matches!(i, V2Item::Template(d) if d.name == *t && links_semi_global(&d.members))
                            })
                        });
                    self.object_template_params = match &o.from_template {
                        None => Some(BTreeSet::new()),
                        Some((t, _)) => {
                            if let Some(tpl) = file.items.iter().find_map(|i| match i {
                                V2Item::Template(d) if d.name == *t => Some(d),
                                _ => None,
                            }) {
                                Some(
                                    tpl.members
                                        .iter()
                                        .filter_map(|m| match m {
                                            ObjectMember::Param(p) => Some(p.name.clone()),
                                            _ => None,
                                        })
                                        .collect(),
                                )
                            } else {
                                let resolved = resolve_imported_template_name(&file.uses, t);
                                if self.symbols.template_names.contains(resolved) {
                                    Some(
                                        self.symbols
                                            .template_params
                                            .get(resolved)
                                            .cloned()
                                            .unwrap_or_default(),
                                    )
                                } else {
                                    None
                                }
                            }
                        }
                    };
                    self.object_template_states = match &o.from_template {
                        None => Some(Vec::new()),
                        Some((t, _)) => {
                            if let Some(tpl) = file.items.iter().find_map(|i| match i {
                                V2Item::Template(d) if d.name == *t => Some(d),
                                _ => None,
                            }) {
                                Some(
                                    tpl.members
                                        .iter()
                                        .filter_map(|m| match m {
                                            ObjectMember::State(s) => {
                                                Some((s.name.clone(), s.slot.map(|(_, n)| n)))
                                            }
                                            _ => None,
                                        })
                                        .collect(),
                                )
                            } else {
                                let resolved = resolve_imported_template_name(&file.uses, t);
                                if self.symbols.template_names.contains(resolved) {
                                    Some(
                                        self.symbols
                                            .template_states
                                            .get(resolved)
                                            .cloned()
                                            .unwrap_or_default(),
                                    )
                                } else {
                                    None
                                }
                            }
                        }
                    };
                    self.body_scope = body_scope(file, o);
                    let file_wide = std::mem::replace(
                        &mut self.callables,
                        file_callables(file, self.symbols, Some(o)),
                    );
                    let own_file_wide = std::mem::replace(
                        &mut self.own_callables,
                        file_callables_with(file, self.symbols, Some(o), false),
                    );
                    // A template from another module may declare a BCON table `me`.
                    self.me_bcon |= o
                        .from_template
                        .as_ref()
                        .is_some_and(|(t, _)| !self.symbols.template_names.contains(t));
                    let load_strings = |members: &[ObjectMember], this: &mut Self| {
                        for m in members {
                            if let ObjectMember::Strings(s) = m {
                                let entries: Vec<String> =
                                    s.entries.iter().map(|(_, _, t)| t.clone()).collect();
                                if s.id == 301 {
                                    this.dialog_strings = entries.clone();
                                }
                                this.tables.insert(i64::from(s.id), entries.clone());
                                this.string_tables_by_name
                                    .insert(s.name.clone(), (s.id, entries));
                            }
                        }
                    };
                    self.template_lifecycle_hooks.clear();
                    if let Some((t, _)) = &o.from_template
                        && let Some(tpl) = file.items.iter().find_map(|i| match i {
                            V2Item::Template(d) if d.name == *t => Some(d),
                            _ => None,
                        })
                    {
                        load_strings(&tpl.members, self);
                        for m in &tpl.members {
                            if let ObjectMember::ImplObject(imp) = m {
                                for h in &imp.hooks {
                                    self.template_lifecycle_hooks
                                        .insert(h.kind, (h.span, h.frame.clone()));
                                }
                            }
                        }
                    }
                    load_strings(&o.members, self);
                    self.air_consts = air_consts(file, &o.members);
                    self.guid_scope = guid_scope(file, Some(o));
                    self.lint_members(&o.members, false);
                    self.lint_tests(file, o);
                    self.template_lifecycle_hooks.clear();
                    self.callables = file_wide;
                    self.own_callables = own_file_wide;
                    self.object = None;
                    self.object_template = None;
                    self.object_template_params = None;
                    self.object_template_states = None;
                    self.object_semi_global = false;
                    self.foreign_template = false;
                    self.body_scope = None;
                    self.string_tables_by_name.clear();
                    self.dialog_strings.clear();
                    self.tables.clear();
                }
                V2Item::Template(t) => {
                    for m in &t.members {
                        if let ObjectMember::Strings(s) = m {
                            let entries: Vec<String> =
                                s.entries.iter().map(|(_, _, text)| text.clone()).collect();
                            if s.id == 301 {
                                self.dialog_strings = entries.clone();
                            }
                            self.tables.insert(i64::from(s.id), entries.clone());
                            self.string_tables_by_name
                                .insert(s.name.clone(), (s.id, entries));
                        }
                    }
                    self.air_consts = air_consts(file, &t.members);
                    self.lint_members(&t.members, true);
                    self.string_tables_by_name.clear();
                    self.dialog_strings.clear();
                    self.tables.clear();
                }
                _ => {}
            }
        }
        self.prefer_void_fn(file);
    }

    /// The bodies of `o`'s `#[test] fn`s (v3.2 Wave 6E-1): those of its `impl` blocks, and
    /// the top-level ones when it is the file's only object. They get the lints a tree's body
    /// gets, in the object's scope. They are never dead (only a test build runs them, and the
    /// test runner runs each), and a `-> bool` test answers whether it passed, so the tree
    /// rules about who calls a tree, its frame and its result are left out.
    fn lint_tests(&mut self, file: &V2File, o: &ObjectDecl) {
        let only = file
            .items
            .iter()
            .filter(|i| matches!(i, V2Item::Object(_)))
            .count()
            == 1;
        let mine: Vec<ObjectMember> = file
            .tests
            .iter()
            .filter(|test| match &test.owner {
                Some(owner) => o.type_name.as_ref() == Some(owner),
                None => only,
            })
            .map(|test| ObjectMember::Tree(test.tree.clone()))
            .collect();
        if mine.is_empty() {
            return;
        }
        // The member-list passes the production members get, but `explicit_contexts` (a
        // test's contexts are its own) and the item rules of `lint_members`.
        if self.quarantine {
            self.quarantine_raw_registers(&mine);
        }
        if self.cursor_handles {
            self.cursor_handles(&mine);
        }
        if self.cursor_walks {
            self.cursor_walks(&mine);
        }
        if self.cursor_targets {
            self.cursor_targets(&mine);
        }
        if self.temp_args {
            self.temp_args(&mine);
        }
        if self.temp_bindings {
            self.temp_bindings(&mine);
        }
        for t in mine.iter().filter_map(|m| match m {
            ObjectMember::Tree(t) => Some(t),
            _ => None,
        }) {
            // No label: no production tree's frame is the test's.
            self.enter_tree(None, "", &t.body);
            let sim = t.sim_binding.is_some();
            self.enter_context(
                t.sim_binding.iter().map(String::as_str),
                sim || t.inherit_context,
                !sim && !t.inherit_context,
            );
            self.void_tail = matches!(t.ret, ReturnAbi::Void)
                .then(|| tail_if(&t.body, None))
                .flatten();
            self.lint_body(&t.body, BodyCx { sim });
            self.void_tail = None;
            if matches!(t.ret, ReturnAbi::Void) {
                self.needless_return(&t.body, None);
            }
            self.leave_context();
        }
    }

    fn lint_fn(&mut self, f: &FnDecl) {
        let sim = f.params.iter().any(|p| p.ty == V2Type::Sim);
        // An inline helper runs in its caller's context: only its own Sim parameters are
        // known to be the Sim.
        self.enter_context(
            f.params
                .iter()
                .filter(|p| p.ty == V2Type::Sim)
                .map(|p| p.name.as_str()),
            false,
            false,
        );
        self.bind(
            f.params
                .iter()
                .filter(|p| p.ty != V2Type::Sim)
                .map(|p| p.name.as_str()),
        );
        let unbuilt = std::mem::replace(&mut self.unbuilt, true);
        self.void_tail = f
            .return_type
            .is_none()
            .then(|| tail_if(&f.body, None))
            .flatten();
        self.lint_body(&f.body, BodyCx { sim });
        self.void_tail = None;
        if f.return_type.is_none() {
            self.needless_return(&f.body, None);
        }
        self.unbuilt = unbuilt;
        if f.return_type == Some(V2Type::Bool) && !f.is_pub {
            self.always_returns_const(&f.name, f.span, &f.body, None);
        }
        if f.return_type == Some(V2Type::Bool) {
            self.short_same_exit_guard(&f.body);
        }
        if matches!(f.return_type, Some(V2Type::Option(_))) {
            self.prefer_option_question_mark(&f.body);
        }
        self.leave_context();
    }

    /// Sets the Sim names (`sims`, plus `me` when `me_is_sim`) and whether `me` is the
    /// object (`object_me`) for the body about to be linted.
    pub(super) fn enter_context<'n>(
        &mut self,
        sims: impl Iterator<Item = &'n str>,
        me_is_sim: bool,
        object_me: bool,
    ) {
        self.sims = sims.map(str::to_owned).collect();
        self.sim_bindings = self.sims.iter().cloned().collect();
        if me_is_sim && !self.me_bcon {
            self.sims.push("me".to_owned());
        }
        self.object_me = object_me && !self.me_bcon;
        self.object_tree = object_me;
    }

    /// Records names the body being linted binds itself.
    pub(super) fn bind<'n>(&mut self, names: impl Iterator<Item = &'n str>) {
        for name in names {
            self.bind_name(name, false);
        }
    }

    /// Binds `name` from here to the end of its scope: a `lot.objects()` loop handle or
    /// not (a new binding of a handle's name hides it).
    pub(super) fn bind_name(&mut self, name: &str, loop_handle: bool) {
        self.bound.insert(name.to_owned());
        if loop_handle {
            self.loop_handles.insert(name.to_owned());
        } else {
            self.loop_handles.remove(name);
        }
    }

    /// The names in scope, to restore when a scope ends.
    pub(super) fn scope(&self) -> (BTreeSet<String>, BTreeSet<String>) {
        (self.bound.clone(), self.loop_handles.clone())
    }

    pub(super) fn restore_scope(
        &mut self,
        (bound, loop_handles): (BTreeSet<String>, BTreeSet<String>),
    ) {
        self.bound = bound;
        self.loop_handles = loop_handles;
    }

    /// Whether `root` names an object whose flag words read as engine words: `stack_obj`,
    /// or a `lot.objects()` loop handle (a handle of a typed object may have a state of
    /// the name, which this file does not show).
    pub(super) fn engine_flag_root(&self, root: &str) -> bool {
        !self.bound.contains(root)
            || root == "stack_obj"
            // A BCON table of the name takes `o.entry` from the handle.
            || (self.loop_handles.contains(root) && !self.symbols.bcon_names.contains(root))
    }

    pub(super) fn leave_context(&mut self) {
        self.sims.clear();
        self.sim_bindings.clear();
        self.object_me = false;
        self.object_tree = false;
        self.bound.clear();
        self.loop_handles.clear();
    }

    fn lint_members(&mut self, members: &[ObjectMember], template: bool) {
        let (unbuilt, in_template) = (self.unbuilt, self.in_template);
        self.unbuilt |= template;
        self.in_template |= template;
        self.lint_members_inner(members, template);
        self.unbuilt = unbuilt;
        self.in_template = in_template;
    }

    fn lint_members_inner(&mut self, members: &[ObjectMember], template: bool) {
        // Compute effective attribute slot indices for `state` declarations (matching
        // `allocate_state_slots` across merged template + object declarations) so unslotted
        // `state` fields still receive credit for `attr[N]` / `self.attr[N]` reads.
        let mut state_slots: BTreeMap<&str, i64> = BTreeMap::new();
        if !template {
            let mut used_slots = BTreeSet::new();
            let mut tpl_unslotted = 0usize;
            if let Some(tpl_states) = &self.object_template_states {
                for (_, slot) in tpl_states {
                    if let Some(n) = *slot {
                        used_slots.insert(usize::from(n));
                    } else {
                        tpl_unslotted += 1;
                    }
                }
            }
            for m in members {
                if let ObjectMember::State(s) = m
                    && let Some((_, n)) = s.slot
                {
                    used_slots.insert(usize::from(n));
                    state_slots.insert(s.name.as_str(), i64::from(n));
                }
            }
            if self.object_template_states.is_some() {
                let mut next = 0usize;
                for _ in 0..tpl_unslotted {
                    while used_slots.contains(&next) {
                        next += 1;
                    }
                    used_slots.insert(next);
                    next += 1;
                }
                for m in members {
                    if let ObjectMember::State(s) = m
                        && s.slot.is_none()
                    {
                        while used_slots.contains(&next) {
                            next += 1;
                        }
                        used_slots.insert(next);
                        state_slots.insert(s.name.as_str(), next as i64);
                        next += 1;
                    }
                }
            }
        }
        if !template {
            self.explicit_contexts(members);
            self.narrow_contexts(members);
            if self.quarantine {
                self.quarantine_raw_registers(members);
            }
            if self.cursor_handles {
                self.cursor_handles(members);
            }
            if self.cursor_walks {
                self.cursor_walks(members);
            }
            if self.cursor_targets {
                self.cursor_targets(members);
            }
            if self.temp_args {
                self.temp_args(members);
            }
            if self.temp_bindings {
                self.temp_bindings(members);
            }
        }
        // An object whose trees are all private predates `pub fn`: any of them may be an
        // entry point (a test's, or another object's by name), so none is dead.
        let visibility = members
            .iter()
            .any(|m| matches!(m, ObjectMember::Tree(t) if t.is_pub));
        for m in members {
            match m {
                ObjectMember::Fn(f) => self.lint_fn(f),
                ObjectMember::Tree(t) => {
                    if !template && visibility {
                        self.dead_tree(t);
                    }
                    self.missing_sim_frame_args(t);
                    self.prefer_positional_param(t);
                    self.layout_pin = self.keep_layout_fix(t.span, t.frame.as_ref());
                    self.enter_tree(t.pinned_id, &t.label, &t.body);
                    let sim = t.sim_binding.is_some();
                    self.enter_context(
                        t.sim_binding.iter().map(String::as_str),
                        sim || t.inherit_context,
                        !sim && !t.inherit_context,
                    );
                    self.bind(
                        t.params
                            .iter()
                            .filter(|p| p.ty != V2Type::Sim)
                            .map(|p| p.name.as_str()),
                    );
                    self.void_tail = matches!(t.ret, ReturnAbi::Void)
                        .then(|| tail_if(&t.body, t.frame.as_ref()))
                        .flatten();
                    self.lint_body(&t.body, BodyCx { sim });
                    self.void_tail = None;
                    self.constant_slot_param(&t.params, &t.body);
                    if matches!(t.ret, ReturnAbi::Void) {
                        self.needless_return(&t.body, t.frame.as_ref());
                    } else if matches!(t.ret, ReturnAbi::Bool) {
                        self.always_returns_const(&t.ident, t.span, &t.body, t.frame.as_ref());
                        self.short_same_exit_guard(&t.body);
                    }
                    self.leave_context();
                    self.layout_pin = None;
                }
                ObjectMember::ImplObject(imp) => {
                    for b in &imp.hooks {
                        let label = match b.kind {
                            sims_antics::v2::ast::LifecycleKind::Init => "Init",
                            sims_antics::v2::ast::LifecycleKind::Run => "Main",
                            sims_antics::v2::ast::LifecycleKind::Load => "Load",
                            sims_antics::v2::ast::LifecycleKind::Reset => "Reset",
                            sims_antics::v2::ast::LifecycleKind::Cleanup => "Cleanup",
                        };
                        self.layout_pin = self.lifecycle_pin(b);
                        self.enter_tree(None, label, &b.body);
                        self.enter_context(std::iter::empty(), false, true);
                        self.void_tail = (!b.returns_bool)
                            .then(|| tail_if(&b.body, b.frame.as_ref()))
                            .flatten();
                        self.lint_body(&b.body, BodyCx { sim: false });
                        self.void_tail = None;
                        if !b.returns_bool {
                            self.needless_return(&b.body, b.frame.as_ref());
                        }
                        self.leave_context();
                        self.layout_pin = None;
                    }
                }
                ObjectMember::Functional(f) => {
                    self.lint_guard(f.guard.as_ref(), &f.params);
                    self.enter_context(std::iter::once(f.sim_binding.as_str()), true, false);
                    self.bind(
                        f.params
                            .iter()
                            .filter(|p| p.ty != V2Type::Sim)
                            .map(|p| p.name.as_str()),
                    );
                    self.lint_body(&f.body, BodyCx { sim: true });
                    self.leave_context();
                }
                ObjectMember::Interaction(i) => {
                    self.lint_guard(i.guard.as_ref(), &[]);
                    let label = sims_antics::v2::ast::object_type_ident(&i.label);
                    self.enter_tree(i.pinned_id, &label, &i.run_body);
                    self.enter_context(std::iter::once(i.sim_binding.as_str()), true, false);
                    self.lint_body(&i.run_body, BodyCx { sim: true });
                    self.leave_context();
                }
                // An untyped `const NAME = val;` in an inheriting object may override a template
                // tuning `const NAME: i16|bool [= ...];` (emitting a BCON 4096 slot or fulfilling
                // an abstract template param). Skip `unused_decl` when it overrides a known
                // template param or when the foreign template is not part of this lint run.
                ObjectMember::Const(c)
                    if !template
                        && !c.is_pub
                        && self
                            .object_template_params
                            .as_ref()
                            .is_some_and(|params| !params.contains(&c.name)) =>
                {
                    self.unused_const(c);
                }
                // A template from another file may read the entry; an object-local
                // `#[bcon] extern mod` cannot be imported even if marked `pub`.
                ObjectMember::ExternBcon(b) if !template && !self.foreign_template => {
                    self.unused_extern_bcon(b);
                }
                ObjectMember::State(s) if !template => {
                    let used = self.symbols.field_names.contains(&s.name)
                        || state_slots.get(s.name.as_str()).is_some_and(|&slot| {
                            self.symbols.attr_indices.contains(&slot)
                                || self.object.as_ref().is_some_and(|o| {
                                    self.self_attr_indices
                                        .get(o)
                                        .is_some_and(|set| set.contains(&slot))
                                })
                        });
                    if !used && !s.name.starts_with('_') {
                        self.warn(
                            UNUSED_DECL,
                            s.span,
                            format!("state `{}` is never used", s.name),
                            Some(
                                "remove it, or allow the lint if another tool reads the attribute"
                                    .to_owned(),
                            ),
                        );
                    }
                }
                // An object whose semi-global library runs as it may have any private entry read
                // by number from that library, which this file cannot see.
                ObjectMember::Bcon(b)
                    if !template && !self.symbols.bcon_by_number && !self.object_semi_global =>
                {
                    // `Table::entry` reads the table too (see `bcon_path_reads`): in this
                    // object's body, or in its template's unless this object declares a type
                    // of the table's name, which wins the path in the merged scope.
                    let tables = bcon_names(&b.name);
                    let own_types = member_type_names(members);
                    let mut bodies = vec![("module".to_owned(), false)];
                    if let Some(o) = &self.object {
                        bodies.push((format!("object:{}:{o}", self.file), false));
                    }
                    if let Some(t) = &self.object_template {
                        bodies.push((format!("template:{t}"), true));
                    }
                    let used: Vec<bool> = b
                        .entries
                        .iter()
                        .map(|(_, name, _)| {
                            self.symbols.field_names.contains(name)
                                || tables.iter().any(|t| {
                                    bodies.iter().any(|(body, inherited)| {
                                        !(*inherited && own_types.contains(t))
                                            && self.symbols.bcon_paths.contains(&(
                                                body.clone(),
                                                t.clone(),
                                                name.clone(),
                                            ))
                                    })
                                })
                        })
                        .collect();
                    if used.iter().any(|u| *u) {
                        for ((span, name, _), used) in b.entries.iter().zip(used) {
                            if !used && !name.starts_with('_') {
                                self.warn(
                                    UNUSED_DECL,
                                    *span,
                                    format!("BCON entry `{name}` of table {} is never read", b.id),
                                    Some("remove it (keep the slot with a `_` name), or allow the lint if a global tree reads it by index".to_owned()));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether `members` link a semi-global library (`semi_global: "..";`).
fn links_semi_global(members: &[ObjectMember]) -> bool {
    members.iter().any(|m| {
        matches!(
            m,
            ObjectMember::Meta(sims_antics::v2::ast::MetaField {
                kind: sims_antics::v2::ast::MetaFieldKind::SemiGlobal(_),
                ..
            })
        )
    })
}
