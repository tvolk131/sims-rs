//! Which functions move the cursor: `#[stack_obj]` slots, moving functions and the cursor parameters of a file.

use super::*;

impl StackObjSlot {
    /// The slot `params` declare, after `lead` Sim and context arguments.
    fn of(params: &[crate::v2::ast::AbiParam], lead: usize) -> Option<Self> {
        let index = params
            .iter()
            .position(|p| p.slot == AbiParamSlot::StackObj)?;
        Some(Self {
            index,
            count: params.len(),
            lead,
            param: params[index].name.clone(),
        })
    }

    /// A tree's: after its Sim (when it is entered with one) and its contexts.
    fn of_tree(t: &crate::v2::ast::TreeMemberDecl) -> Option<Self> {
        Self::of(
            &t.params,
            usize::from(t.sim_binding.is_some()) + t.ctx.contexts.len(),
        )
    }

    /// An `extern mod` fn's: a call passes no contexts (the engine supplies a library call's).
    pub(super) fn of_extern(f: &crate::v2::ast::ExternFnDecl) -> Option<Self> {
        Self::of(&f.params, 0)
    }

    /// Whether two declarations of one name put the argument at the same place: calls then
    /// resolve it alike, whatever the parameter's name and the arguments before it.
    fn same_place(&self, other: &Self) -> bool {
        (self.index, self.count) == (other.index, other.count)
    }

    /// The slot two such declarations share, independent of their order: the fewer leading
    /// arguments (a call passing fewer is short for both) and the first name.
    fn meet(&self, other: &Self) -> Self {
        Self {
            lead: self.lead.min(other.lead),
            param: self.param.clone().min(other.param.clone()),
            ..self.clone()
        }
    }
}

impl MovingFns {
    /// Whether a call of `name` passing `args` arguments may move the cursor.
    #[must_use]
    pub fn moves(&self, name: &str, args: usize) -> bool {
        self.least.get(name).is_some_and(|&least| args < least)
    }

    /// Whether some call of `name` may move the cursor (it names such a helper, which a call of
    /// a builtin of its name then reaches).
    #[must_use]
    pub fn may_move(&self, name: &str) -> bool {
        self.least.contains_key(name)
    }

    /// The helpers some call of which may move the cursor.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.least.keys().map(String::as_str)
    }

    /// Notes that a call of `name` passing fewer than `least` arguments may move the cursor;
    /// whether that raised what was known.
    fn note(&mut self, name: &str, least: usize) -> bool {
        let at = self.least.entry(name.to_owned()).or_insert(0);
        let raised = least > *at;
        *at = (*at).max(least);
        raised
    }

    /// Notes that every call of `name` may move the cursor.
    fn note_always(&mut self, name: &str) -> bool {
        self.note(name, usize::MAX)
    }

    /// These, with the mutable cursor handles `body` binds (a tree's mutable `#[stack_obj]`
    /// parameter is a `let mut` at its start by then): borrowed when it binds none.
    ///
    /// They also learn every name `body` binds as a handle (a `let o: Object`, a
    /// `Some(o: Object)` pattern, an object walk's binding), which a `#[stack_obj]` argument
    /// may name to pass the cursor ([`Self::passes_target`]).
    pub(super) fn with_handles_of<'s>(&'s self, body: &[V2Stmt]) -> std::borrow::Cow<'s, Self> {
        let mut names = BTreeSet::new();
        let mut handle_names = BTreeSet::new();
        walk_stmts(body, &mut |s| {
            if let Some((_, n, _)) = handle_let(s) {
                handle_names.insert(n.to_owned());
                if mut_handle(s) {
                    names.insert(n.to_owned());
                }
            }
            if let Some((_, n, _)) = option_handle(s) {
                handle_names.insert(n.to_owned());
                if mut_option_handle(s) {
                    names.insert(n.to_owned());
                }
            }
            if let Some((_, n, is_mut)) = first_let(s) {
                handle_names.insert(n.to_owned());
                if is_mut {
                    names.insert(n.to_owned());
                }
            }
            if let V2Stmt::ForEach {
                binding,
                iter: crate::v2::ast::ForEachIter::SetToNext { is_mut, .. },
                ..
            } = s
            {
                handle_names.insert(binding.clone());
                if *is_mut {
                    names.insert(binding.clone());
                }
            }
        });
        if names.is_empty() && self.targets.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.handles.extend(names);
        if !out.targets.is_empty() {
            out.handle_names = Some(handle_names);
        }
        std::borrow::Cow::Owned(out)
    }

    /// Whether `name` (bound somewhere in the body) may be a cursor handle.
    fn may_be_handle(&self, name: &str) -> bool {
        name != "self" && self.handle_names.as_ref().is_none_or(|h| h.contains(name))
    }

    /// Whether call `e` passes, as a `#[stack_obj]` argument of some tree or `extern mod` fn
    /// of the file by its name, an object other than the cursor (or a handle, which is the
    /// cursor): the call then moves the cursor to that object first
    /// ([`expand_stack_obj_args`]).
    pub(super) fn passes_target(&self, e: &V2Expr) -> bool {
        if self.targets.is_empty() {
            return false;
        }
        let (name, args) = match e {
            V2Expr::Call { callee, args, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => (n.clone(), args),
                V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => {
                    (segs[1].clone(), args)
                }
                V2Expr::Path(_, segs) if segs.len() == 2 => (segs.join("::"), args),
                _ => return false,
            },
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self" || r == CURSOR) => {
                (method.clone(), args)
            }
            _ => return false,
        };
        self.targets.get(&name).is_some_and(|slot| {
            stack_obj_arg(args, slot).is_some_and(|k| match &args[k].value {
                V2Expr::Ident(_, n) => n != CURSOR && !self.may_be_handle(n),
                _ => true,
            })
        })
    }

    /// These without `handle` among the mutable handles: what moves the cursor for `handle`'s
    /// own allocation, where an assignment of it is no move but its definition.
    pub(super) fn without_handle(&self, handle: &str) -> std::borrow::Cow<'_, Self> {
        if !self.handles.contains(handle) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut out = self.clone();
        out.handles.remove(handle);
        std::borrow::Cow::Owned(out)
    }

    /// Whether `target`, assigned (`target = E;`) or passed as `&mut target`, is a mutable
    /// cursor handle of the body (or the cursor itself), which writes the cursor.
    #[must_use]
    pub fn writes_handle(&self, target: &V2Expr) -> bool {
        is_cursor(target) || matches!(target, V2Expr::Ident(_, n) if self.handles.contains(n))
    }
}

impl<'a> FromIterator<&'a String> for MovingFns {
    /// Helpers every call of which may move the cursor (a module signature's names).
    fn from_iter<I: IntoIterator<Item = &'a String>>(names: I) -> Self {
        let mut out = Self::default();
        for n in names {
            out.note_always(n);
        }
        out
    }
}

/// Notes `value` for `key`: a key noted twice with slots at different places has none.
pub(super) fn note_slot<K: Ord>(map: &mut BTreeMap<K, CursorSlot>, key: K, value: CursorSlot) {
    map.entry(key)
        .and_modify(|v| {
            *v = match (v.as_ref(), value.as_ref()) {
                (Some(a), Some(b)) if a.same_place(b) => Some(a.meet(b)),
                _ => None,
            };
        })
        .or_insert(value);
}

impl CursorParams {
    /// Notes which of `fns` (a file's inline helpers) may move the cursor, through each other
    /// too (to a fixed point): in a statement of the body (every call), or in the default of
    /// parameter `i` (a call passing at most `i` arguments, which evaluates it: #565).
    fn note_fns(&mut self, fns: &[&crate::v2::ast::FnDecl]) {
        self.note_shadows(fns.iter().map(|f| f.name.as_str()));
        loop {
            let mut raised = false;
            for f in fns {
                let own = self.moving_fns.with_handles_of(&f.body);
                let least = if f.body.iter().any(|s| moves_cursor(s, &own)) {
                    usize::MAX
                } else {
                    f.params
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| {
                            p.default
                                .as_ref()
                                .is_some_and(|d| moves_cursor_expr(d, &self.moving_fns))
                        })
                        .map(|(i, _)| i + 1)
                        .max()
                        .unwrap_or(0)
                };
                if least > 0 {
                    raised |= self.moving_fns.note(&f.name, least);
                }
            }
            for f in fns {
                if !self.moving_fns.raw.contains(&f.name)
                    && (raw_in(&f.body).is_some()
                        || calls_raw_helper(&f.body, &self.moving_fns).is_some())
                {
                    self.moving_fns.raw.insert(f.name.clone());
                    raised = true;
                }
                if !self.moving_fns.frame.contains(&f.name)
                    && (mut_walk::writes_frame_word(&f.body)
                        || calls_helper_in(&f.body, &self.moving_fns.frame).is_some())
                {
                    self.moving_fns.frame.insert(f.name.clone());
                    raised = true;
                }
            }
            if !raised {
                break;
            }
        }
    }

    /// The `#[stack_obj]` slot of the callable call `e` calls, and its name: a tree's
    /// (`f(..)`, `Self::f(..)`, `self.f(..)`, and `stack_obj.f(sim, ..)` of a Sim tree in a
    /// tree entered with a Sim, `sim_caller`) or an `extern mod` fn's (`m::f(..)`).
    pub(super) fn slot_of(&self, e: &V2Expr, sim_caller: bool) -> Option<(StackObjSlot, String)> {
        let trees = |n: &str| {
            self.trees
                .get(n)
                .cloned()
                .flatten()
                .map(|p| (p, n.to_owned()))
        };
        match e {
            V2Expr::Call { callee, .. } => match callee.as_ref() {
                V2Expr::Ident(_, n) => trees(n),
                V2Expr::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => trees(&segs[1]),
                V2Expr::Path(_, segs) if segs.len() == 2 => self
                    .externs
                    .get(&(segs[0].clone(), segs[1].clone()))
                    .cloned()
                    .flatten()
                    .map(|p| (p, segs.join("::"))),
                _ => None,
            },
            V2Expr::MethodCall {
                receiver, method, ..
            } => match receiver.as_ref() {
                V2Expr::Ident(_, r) if r == "self" => trees(method),
                V2Expr::Ident(_, r)
                    if r == CURSOR && sim_caller && self.sim_trees.contains(method) =>
                {
                    trees(method)
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The file's inline helpers that may move the cursor.
    pub fn moving_fns(&self) -> &MovingFns {
        &self.moving_fns
    }

    pub(super) fn is_empty(&self) -> bool {
        self.trees.values().all(Option::is_none) && self.externs.values().all(Option::is_none)
    }

    /// Notes the trees and `extern mod` fns `members` declare (one scope: a name is declared
    /// once in it).
    fn note_members(&mut self, members: &[ObjectMember]) {
        for m in members {
            match m {
                ObjectMember::Tree(t) => {
                    self.note_shadows([t.ident.as_str()]);
                    self.trees.insert(t.ident.clone(), StackObjSlot::of_tree(t));
                    if t.sim_binding.is_some() {
                        self.sim_trees.insert(t.ident.clone());
                    }
                }
                ObjectMember::ExternMod(e) => self.note_extern(e),
                _ => {}
            }
        }
    }

    /// Notes tree `t` again as [`CursorParams::note_members`] notes it, over what the file
    /// declared before: an incremental build's tree whose signature changed.
    pub(crate) fn note_tree(&mut self, t: &crate::v2::ast::TreeMemberDecl) {
        let slot = StackObjSlot::of_tree(t);
        self.trees.insert(t.ident.clone(), slot.clone());
        let targets = std::sync::Arc::make_mut(&mut self.moving_fns.targets);
        match slot {
            Some(slot) => {
                targets.insert(t.ident.clone(), slot);
            }
            None => {
                targets.remove(&t.ident);
            }
        }
        if t.sim_binding.is_some() {
            self.sim_trees.insert(t.ident.clone());
        } else {
            self.sim_trees.remove(&t.ident);
        }
    }

    /// A tree or helper named like a [`SHADOWABLE`] builtin takes its calls, so a call by
    /// that name may move the cursor (as `find_best_object` does), is no [`cursor_producer`],
    /// and takes no `.on(o)`.
    fn note_shadows<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for n in names {
            if SHADOWABLE.contains(&n) {
                self.moving_fns.note_always(n);
            }
        }
    }

    fn note_extern(&mut self, e: &crate::v2::ast::ExternModDecl) {
        for f in &e.fns {
            self.externs
                .insert((e.name.clone(), f.name.clone()), StackObjSlot::of_extern(f));
        }
    }

    /// Notes the `#[stack_obj]` slots of the `extern mod` fns the file imports, by the name
    /// it calls them through (`m::f`): a block of the file's own of that name merges with them,
    /// as the loader merges the blocks.
    fn note_imported_externs(&mut self, imported: &BTreeMap<(String, String), CursorSlot>) {
        for (key, slot) in imported {
            note_slot(&mut self.externs, key.clone(), slot.clone());
        }
    }

    /// Notes the member `extern mod` blocks of an imported template, as [`Self::note_members`]
    /// notes a local template's.
    fn note_extern_blocks(&mut self, blocks: &ExternSlots) {
        for (block, fns) in blocks {
            for (f, slot) in fns {
                note_slot(&mut self.externs, (block.clone(), f.clone()), slot.clone());
            }
        }
    }

    /// Notes, for [`MovingFns::passes_target`], the `#[stack_obj]` slots this scope's calls
    /// resolve to (as [`Strip`] resolves them): its trees' by name, its `extern mod` fns' as
    /// `m::f`. A file's inline helpers are noted ([`Self::note_fns`]) without them: a helper
    /// passes only the cursor or a handle there ([`Callees::hoist`]).
    fn note_targets(&mut self) {
        let trees = self
            .trees
            .iter()
            .filter_map(|(n, slot)| slot.clone().map(|slot| (n.clone(), slot)));
        let externs = self
            .externs
            .iter()
            .filter_map(|((m, f), slot)| slot.clone().map(|slot| (format!("{m}::{f}"), slot)));
        self.moving_fns.targets = std::sync::Arc::new(trees.chain(externs).collect());
    }

    /// A scope whose calls may resolve to helpers another file declares (an object made from
    /// an imported template, a `pub` template): no name a guard of `temp_bindings` checks is
    /// taken as the builtin (`random`, the bitflags tests, `min` and `max`, `Rel` and `std::rel`'s try
    /// helpers, the step tests and the other `&mut` place builtins).
    fn trust_no_builtin_name(&mut self) {
        self.user_draw = true;
        self.user_flag_test = crate::v2::temp_bindings::ALL_PURE_METHODS;
        self.user_rel = crate::v2::temp_bindings::ALL_REL_NAMES;
        self.user_place = true;
    }

    /// `self` and `other` merged (a top-level helper's calls may resolve in either scope).
    fn merge(&mut self, other: &Self) {
        for (k, v) in &other.trees {
            note_slot(&mut self.trees, k.clone(), v.clone());
        }
        for (k, v) in &other.externs {
            note_slot(&mut self.externs, k.clone(), v.clone());
        }
        self.sim_trees.extend(other.sim_trees.iter().cloned());
        self.note_shadows(other.moving_fns.names());
        self.user_draw |= other.user_draw;
        self.user_flag_test |= other.user_flag_test;
        self.user_rel |= other.user_rel;
        self.user_place |= other.user_place;
    }
}

pub(super) fn stack_obj_param(params: &[crate::v2::ast::AbiParam]) -> Option<usize> {
    params.iter().position(|p| p.slot == AbiParamSlot::StackObj)
}

/// The index among `args` of a call's `#[stack_obj]` argument, for the callee's `slot`: right
/// before a trailing `temps(..)` (or `call_with_temps!(..)` marker naming none of the callee's
/// words), which stages the words its other parameters read, else counted back from the end;
/// `None` when the call passes too few arguments to have one.
///
/// A call passing fewer arguments than its Sim, contexts and value parameters leaves the object
/// out (`zap(me, lot, 1)` for `zap(me: &Actor, lot: &Lot, #[stack_obj] o: Object, n: i16)`),
/// and has none: counted from the end, the slot would fall on a context.
pub(super) fn stack_obj_arg(args: &[CallArg], slot: &StackObjSlot) -> Option<usize> {
    let given = args.len() - usize::from(staged_tail(args));
    // `call_with_temps!(f(..))` naming every argument word (v3.4 Wave 10D-1) places the
    // object as a call with its arguments does.
    let all_words = args
        .last()
        .is_some_and(|a| crate::v2::temp_args::is_with_temps_marker(&a.value))
        && given == slot.lead + slot.count;
    if staged_tail(args) && !all_words {
        given.checked_sub(1).filter(|&k| k >= slot.lead)
    } else {
        (given >= slot.count)
            .then(|| given - slot.count + slot.index)
            .filter(|&k| k >= slot.lead)
    }
}

/// Whether a call's last argument stages the temps (`temps(..)`, `call_with_temps!(..)`).
pub(super) fn staged_tail(args: &[CallArg]) -> bool {
    args.last().is_some_and(|a| {
        matches!(&a.value, V2Expr::Ident(_, n) if n == crate::v2::temp_args::STAGED)
            || crate::v2::temp_args::is_staged_temps(&a.value)
            || crate::v2::temp_args::is_with_temps_marker(&a.value)
    })
}

pub(super) fn file_params(
    file: &V2File,
    imported: &BTreeSet<String>,
    externs: &ImportedExterns,
) -> FileParams {
    let mut top = CursorParams {
        moving_fns: imported.iter().collect(),
        ..CursorParams::default()
    };
    top.note_fns(&file_fns(file));
    let guards = FileGuards::of(file);
    top.user_draw = guards.draw;
    top.user_flag_test = guards.flag_test
        | crate::v2::temp_bindings::pure_method_bits(|m| imported.iter().any(|n| n == m));
    top.user_rel = guards.rel;
    let place = |n: &str| crate::v2::temp_bindings::PLACE_BUILTINS.contains(&n);
    top.user_place = guards.place || imported.iter().any(|n| place(n));
    for item in &file.items {
        if let V2Item::ExternMod(e) = item {
            top.note_extern(e);
        }
    }
    top.note_imported_externs(&externs.blocks);
    let template = |name: &str| {
        file.items.iter().find_map(|item| match item {
            V2Item::Template(t) if t.name == name => Some(&t.members),
            _ => None,
        })
    };
    let mut scopes = BTreeMap::new();
    let mut shared = top.clone();
    for (index, item) in file.items.iter().enumerate() {
        let mut scope = top.clone();
        match item {
            V2Item::Object(o) => {
                if let Some((n, _)) = &o.from_template {
                    match template(n) {
                        Some(members) => scope.note_members(members),
                        // An imported template's trees were desugared in its own module; its
                        // member blocks are the object's own blocks of their names.
                        None => {
                            if let Some(blocks) = externs.templates.get(n) {
                                scope.note_extern_blocks(blocks);
                            }
                            // Its helpers are the object's too, under names this file does
                            // not show.
                            scope.trust_no_builtin_name();
                        }
                    }
                }
                scope.note_members(&o.members);
            }
            V2Item::Template(t) => {
                scope.note_members(&t.members);
                // An object of another file made from it may declare a helper of any name,
                // which its trees then call.
                if t.is_pub {
                    scope.trust_no_builtin_name();
                }
                // A template's trees call the trees of the objects made from it too: one
                // body serves every such object, so they must agree on a name's slot.
                for item in &file.items {
                    if let V2Item::Object(o) = item
                        && o.from_template.as_ref().is_some_and(|(n, _)| *n == t.name)
                    {
                        let mut derived = CursorParams::default();
                        derived.note_members(&o.members);
                        scope.merge(&derived);
                    }
                }
            }
            _ => continue,
        }
        shared.merge(&scope);
        scope.note_targets();
        scopes.insert(index, scope);
    }
    shared.note_targets();
    FileParams { scopes, shared }
}
