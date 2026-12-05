//! Explicit capability contexts (v3 Stage 1): what each tree, hook, guard and `run` handler
//! of an object reaches beyond its own frame and object, and the check that a signature which
//! declares its contexts (`me: &Actor`, `sim: &Sim`, `lot: &Lot`, `world: &mut World`, ..)
//! declares enough of them.
//!
//! Contexts are compile-time authorizations: they cost no frame word and change no byte. A
//! signature opts in per kind of context. A `me` parameter or a `sim: &Sim` / `sim: &mut Sim`
//! parameter checks the runner's mutability; declaring any of `lot`, `world`, `neighborhood` or
//! `advert` checks all four. A signature that declares none keeps the v2 ambient access, which
//! Stage 3 retires.
//!
//! What counts as a use is read off the source (the same rules lowering's callers and the
//! lifter see through [`ExpandedV2Object::context_needs`]):
//!
//! - the world is `global[N]` (`world.hour`); the neighborhood is `neighborhood.data[N]`; the
//!   advertisement is `advert.delta[m]` / `.personality[m]` / `.minimum[m]`. A write to one
//!   needs the `&mut` form.
//! - the lot is read by `lot.sims()` / `lot.objects()`, object iterators, `SetToNext` and
//!   `find_best_object`, and written by `CreateObject`, `remove_object` and
//!   `make_new_character`.
//! - the runner (`me`, `my`, a tree's or handler's Sim) is read through its cells and written by
//!   a store to one, by `&mut` of one, and by any primitive, library tree or other object's
//!   method: the engine runs those on the runner, so only pure tests (`has_bit`, `is_type`,
//!   `random`, ..) keep it read-only.
//! - a `raw { .. }` block writes the runner and every context its text names.
//! - a call to one of the object's trees needs what that tree declares, or for a context it
//!   does not declare, what it needs itself (to a fixed point over the object's call graph).
//!   An inline `fn` is walked in place.
//!
//! [`ExpandedV2Object::context_needs`]: super::ExpandedV2Object

use super::*;

/// The contexts one unit (tree, hook, guard, `run` handler) reads and writes, with the first
/// source position of each for diagnostics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Needs {
    pub(crate) read: CapSet,
    pub(crate) write: CapSet,
    read_at: [Option<Span>; 5],
    write_at: [Option<Span>; 5],
}

impl Needs {
    fn note(&mut self, cap: Capability, write: bool, span: Span) {
        let i = cap as usize;
        self.read.insert(cap);
        self.read_at[i].get_or_insert(span);
        if write {
            self.write.insert(cap);
            self.write_at[i].get_or_insert(span);
        }
    }

    /// Adds `other`'s contexts, placed at `span` (a call).
    fn absorb(&mut self, other: &Self, span: Span) {
        for cap in other.read.iter() {
            self.note(cap, other.write.has(cap), span);
        }
    }
}

/// One unit's contexts as lowering found them, keyed by its declaration's position: what the
/// lifter's `explicit_contexts` rewrite declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContextNeed {
    /// The declaration's `(line, column)`.
    pub(crate) at: (usize, usize),
    pub(crate) read: CapSet,
    pub(crate) write: CapSet,
}

/// How a unit's runner is named and checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Runner<'a> {
    /// An object tree or hook: `me` is the object, governed by its receiver.
    Object,
    /// A Sim tree, guard or `run` handler: the Sim (`sim`, also `me` / `my`).
    Sim(&'a str, SimAccess),
    /// A `context = inherit` tree or one with a `me` parameter: whoever runs it.
    Inherit(Option<&'a ContextParam>),
}

/// One unit to check.
struct Unit<'a> {
    owner_module: &'a str,
    display: String,
    span: Span,
    /// The callable name (`trees` key, or `init` / `run` / .. for hooks).
    name: Option<String>,
    runner: Runner<'a>,
    ctx: &'a ContextSig,
    body: UnitBody<'a>,
    /// Names bound on entry (parameters).
    params: Vec<&'a str>,
}

enum UnitBody<'a> {
    Stmts(&'a [V2Stmt]),
    Expr(&'a V2Expr),
}

/// The direct uses of one unit and the object trees / hooks it calls.
struct Direct {
    needs: Needs,
    calls: Vec<(String, Span)>,
}

/// What calling `sig` needs of its caller, given the callee's own computed needs: what it
/// declares, and for a kind of context it leaves undeclared, what it needs itself.
fn callee_needs(sig: &CallableSig, computed: Option<&Needs>) -> Needs {
    let mut out = Needs::default();
    let span = Span::default();
    for cap in Capability::ALL {
        // `Some(Some(mutable))`: declared; `Some(None)`: checked and not declared (so not
        // needed); `None`: unchecked, so whatever the callee needs.
        let declared: Option<Option<bool>> = if cap == Capability::Actor {
            match (sig.ctx.get(cap), sig.ctx.sim_access, sig.context) {
                (Some(me), _, _) => Some(Some(me.mutable)),
                (None, SimAccess::Ref, _) => Some(Some(false)),
                (None, SimAccess::MutRef, _) => Some(Some(true)),
                // An object tree's runner is the object, never its caller's runner.
                (None, SimAccess::Value, CallContext::ObjectSelf) => Some(None),
                // `sim: Sim` and `context = inherit` are unchecked: what the body needs.
                (None, SimAccess::Value, _) => None,
            }
        } else if sig.ctx.explicit_ambient() {
            Some(sig.ctx.get(cap).map(|c| c.mutable))
        } else {
            None
        };
        match declared {
            Some(Some(write)) => out.note(cap, write, span),
            Some(None) => {}
            None => {
                if let Some(c) = computed
                    && c.read.has(cap)
                {
                    out.note(cap, c.write.has(cap), span);
                }
            }
        }
    }
    out
}

/// Walks one body for its direct uses.
struct Walker<'a, 'e> {
    env: &'a ObjectEnv<'e>,
    module: &'a str,
    /// Names that are the runner (`me`, `my`, the Sim binding); empty in an object's own tree.
    runner: Vec<&'a str>,
    bound: BTreeSet<String>,
    out: Direct,
    inline_stack: Vec<String>,
    /// The unit is an inherit tree: its bare `f(..)` may name a tree that takes `&self`.
    inherit: bool,
}

impl<'a> Walker<'a, '_> {
    fn free(&self, name: &str) -> bool {
        !self.bound.contains(name)
    }

    fn stmts(&mut self, list: &[V2Stmt]) {
        for s in list {
            self.stmt(s);
        }
    }

    /// `list` as a block of its own: what it binds goes out of scope after it.
    fn block(&mut self, list: &[V2Stmt]) {
        let saved = self.bound.clone();
        self.stmts(list);
        self.bound = saved;
    }

    fn stmt(&mut self, s: &V2Stmt) {
        match s {
            V2Stmt::Let { name, init, .. } => {
                self.expr(init);
                self.bound.insert(name.clone());
            }
            V2Stmt::LetSome {
                name,
                init,
                else_body,
                ..
            } => {
                self.expr(init);
                self.block(else_body);
                self.bound.insert(name.clone());
            }
            V2Stmt::IfLetSome {
                name,
                init,
                then_body,
                else_body,
                ..
            } => {
                self.expr(init);
                let saved = self.bound.clone();
                self.bound.insert(name.clone());
                self.stmts(then_body);
                self.bound = saved;
                self.block(else_body);
            }
            V2Stmt::Assign { target, value, .. } => {
                self.place(target, true);
                self.expr(value);
            }
            V2Stmt::WithLock {
                lock_expr, body, ..
            } => {
                self.expr(lock_expr);
                self.block(body);
            }
            V2Stmt::Defer { body, .. } | V2Stmt::Block { body, .. } => self.block(body),
            V2Stmt::While { cond, body, .. } => {
                self.expr(cond);
                self.block(body);
            }
            V2Stmt::ForEach {
                span,
                binding,
                iter,
                body,
                else_body,
                ..
            } => {
                self.iter(iter, *span);
                let saved = self.bound.clone();
                self.bound.insert(binding.clone());
                self.stmts(body);
                self.bound = saved;
                if let Some(e) = else_body {
                    self.block(e);
                }
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                self.expr(cond);
                self.block(then_body);
                self.block(else_body);
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for a in arms {
                    self.block(&a.body);
                }
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            V2Stmt::Expr { expr, .. } => self.expr(expr),
            V2Stmt::RawAir { span, code } => self.raw(code, *span),
            V2Stmt::LetUninit { name, .. } => {
                self.bound.insert(name.clone());
            }
            V2Stmt::Break { .. } | V2Stmt::Continue { .. } | V2Stmt::ReturnError { .. } => {}
        }
    }

    fn iter(&mut self, iter: &ForEachIter, span: Span) {
        match iter {
            ForEachIter::LotSims
            | ForEachIter::LotObjects
            | ForEachIter::ObjectsByGuid(_)
            | ForEachIter::ObjectsOf { .. } => self.out.needs.note(Capability::Lot, false, span),
            // The step loop animates the runner.
            ForEachIter::Anim(_) => self.runner_write(span),
            ForEachIter::Take { inner, .. } => self.iter(inner, span),
            ForEachIter::SelfParts | ForEachIter::Range { .. } => {}
        }
        for e in iter.exprs() {
            self.expr(e);
        }
    }

    fn runner_write(&mut self, span: Span) {
        self.out.needs.note(Capability::Actor, true, span);
    }

    /// A `raw { .. }` block: it may write the runner and whatever its text names.
    fn raw(&mut self, code: &str, span: Span) {
        let n = &mut self.out.needs;
        n.note(Capability::Actor, true, span);
        if code.contains("global[") {
            n.note(Capability::World, true, span);
        }
        // `scope(N, ..)` operands, whatever the spacing.
        let scopes: Vec<u16> = code
            .match_indices("scope")
            .filter_map(|(at, w)| {
                let rest = code[at + w.len()..].trim_start().strip_prefix('(')?;
                let rest = rest.trim_start();
                let digits =
                    rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let n: u16 = rest[..digits].parse().ok()?;
                rest[digits..].trim_start().starts_with(',').then_some(n)
            })
            .collect();
        let scope = |s: &str| s.parse::<u16>().is_ok_and(|n| scopes.contains(&n));
        if scope("6") {
            n.note(Capability::World, true, span);
        }
        if scope("34") {
            n.note(Capability::Neighborhood, true, span);
        }
        if scope("12") || scope("28") || scope("29") {
            n.note(Capability::Advert, true, span);
        }
        if ["create_object", "remove_object", "make_new_character"]
            .iter()
            .any(|p| code.contains(&format!("{p}(")))
        {
            n.note(Capability::Lot, true, span);
        } else if ["set_to_next", "find_best_object"]
            .iter()
            .any(|p| code.contains(&format!("{p}(")))
        {
            n.note(Capability::Lot, false, span);
        }
    }

    /// The context a place's root names, if any.
    fn root_cap(&self, e: &V2Expr) -> Option<(Capability, Span)> {
        match e {
            V2Expr::Index {
                base,
                index: _,
                span,
            } => match base.as_ref() {
                // Lowering reads an engine global here even where a local is named
                // `global` (`world.hour` is `global[N]`).
                V2Expr::Ident(_, n) if n == "global" => Some((Capability::World, *span)),
                other => self.root_cap(other),
            },
            V2Expr::Field { base, .. } => self.root_cap(base),
            V2Expr::Ident(span, n) if self.free(n) => {
                if self.runner.contains(&n.as_str()) {
                    Some((Capability::Actor, *span))
                } else {
                    match n.as_str() {
                        "neighborhood" => Some((Capability::Neighborhood, *span)),
                        "advert" => Some((Capability::Advert, *span)),
                        "lot" => Some((Capability::Lot, *span)),
                        _ => None,
                    }
                }
            }
            _ => None,
        }
    }

    /// A place read (`write == false`) or written; its index expressions are read.
    fn place(&mut self, e: &V2Expr, write: bool) {
        let mut cur = e;
        loop {
            match cur {
                V2Expr::Index { base, index, .. } => {
                    self.expr(index);
                    cur = base;
                }
                V2Expr::Field { base, .. } => cur = base,
                V2Expr::Deref { inner, .. } => cur = inner,
                _ => break,
            }
        }
        if let Some((cap, span)) = self.root_cap(e) {
            self.out.needs.note(cap, write, span);
        } else if !matches!(cur, V2Expr::Ident(..)) {
            self.expr(cur);
        }
    }

    fn args(&mut self, args: &[CallArg]) {
        for a in args {
            self.expr(&a.value);
        }
    }

    /// The object tree a call names (`f(..)`, `Self::f(..)`), if any.
    fn tree_callee(&self, callee: &V2Expr) -> Option<String> {
        let name = match callee {
            V2Expr::Ident(_, n) => n.as_str(),
            V2Expr::Path(_, p) if p.len() == 2 && p[0] == "Self" => p[1].as_str(),
            _ => return None,
        };
        let sig = self.env.trees.get(name)?;
        // As lowering resolves it: outside an inherit tree, a bare call of a name that is
        // both a tree taking `&self` and a `std::prelude` verb runs the verb.
        if matches!(callee, V2Expr::Ident(..))
            && !self.inherit
            && sig.receiver != SelfReceiver::None
            && self
                .env
                .lookup_fn(self.module, name, true)
                .is_some_and(|(m, decl, local)| {
                    !local && m == "std::prelude" && decl.receiver == SelfReceiver::None
                })
        {
            return None;
        }
        Some(name.to_owned())
    }

    fn expr(&mut self, e: &V2Expr) {
        match e {
            V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) | V2Expr::Path(..) => {}
            V2Expr::Ident(span, n) => {
                let _ = n;
                if let Some((cap, _)) = self.root_cap(e) {
                    self.out.needs.note(cap, false, *span);
                }
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for i in items {
                    self.expr(i);
                }
            }
            V2Expr::Field { .. } | V2Expr::Index { .. } | V2Expr::Deref { .. } => {
                self.place(e, false);
            }
            V2Expr::MutRef { inner, .. } => self.place(inner, true),
            V2Expr::Unary { inner, .. } | V2Expr::Try { inner, .. } => self.expr(inner),
            V2Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.expr(cond);
                self.expr(then_value);
                self.expr(else_value);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee);
                for a in arms {
                    self.expr(&a.value);
                }
            }
            V2Expr::Block { body, .. } => self.block(body),
            V2Expr::Closure { param, body, .. } => {
                let saved = self.bound.clone();
                self.bound.insert(param.clone());
                self.stmts(body);
                self.bound = saved;
            }
            V2Expr::Call {
                span, callee, args, ..
            } => self.call(*span, callee, args),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                args,
                ..
            } => self.method_call(e, *span, receiver, method, args),
        }
    }

    fn call(&mut self, span: Span, callee: &V2Expr, args: &[CallArg]) {
        self.args(args);
        if let Some(name) = self.tree_callee(callee) {
            self.out.calls.push((name, span));
            return;
        }
        let name = match callee {
            V2Expr::Ident(_, n) => n.as_str(),
            _ => {
                // A library tree (`globals::f(..)`) or another path: it runs on the runner.
                self.runner_write(span);
                return;
            }
        };
        match name {
            "random" => {}
            "remove_object" | "make_new_character" | "destroy_self" => {
                self.out.needs.note(Capability::Lot, true, span);
                self.runner_write(span);
            }
            // The object iterators: a search over the lot.
            "objects_by_guid" | "objects_of" => {
                self.out.needs.note(Capability::Lot, false, span);
            }
            "find_best_object" => {
                self.out.needs.note(Capability::Lot, false, span);
                self.runner_write(span);
            }
            _ => {
                if !self.inline(name, span) {
                    self.runner_write(span);
                }
            }
        }
    }

    /// Walks the inline `fn` `name` in place, as lowering expands it; `false` when there is
    /// none. A recursive (or too deep) expansion counts as a runner write.
    fn inline(&mut self, name: &str, span: Span) -> bool {
        if self.inline_stack.iter().any(|n| n == name) || self.inline_stack.len() > 16 {
            self.runner_write(span);
            return true;
        }
        let Some((_, decl, _)) = self.env.lookup_fn(self.module, name, true) else {
            return false;
        };
        self.inline_stack.push(name.to_owned());
        let saved = self.bound.clone();
        // An inline body sees its own parameters, not the caller's locals.
        for p in &decl.params {
            self.bound.insert(p.name.clone());
        }
        let body = decl.body;
        self.stmts(&body);
        self.bound = saved;
        self.inline_stack.pop();
        true
    }

    fn method_call(
        &mut self,
        whole: &V2Expr,
        span: Span,
        receiver: &V2Expr,
        method: &str,
        args: &[CallArg],
    ) {
        if let Some(chain) = extract_builder_chain(whole) {
            match chain.noun {
                "CreateObject" => self.out.needs.note(Capability::Lot, true, span),
                "SetToNext" => self.out.needs.note(Capability::Lot, false, span),
                _ => {}
            }
            self.runner_write(span);
            self.args(chain.ctor_args);
            for (_, a, _, _) in &chain.modifiers {
                self.args(a);
            }
            self.args(chain.terminal_args);
            return;
        }
        self.args(args);
        // `stack_obj.f(sim, ..)` runs the object's own tree on another object of its kind:
        // what that tree reaches, the caller reaches.
        if matches!(receiver, V2Expr::Ident(_, r) if r == "stack_obj" && self.free(r))
            && self.env.trees.contains_key(method)
        {
            self.out.calls.push((method.to_owned(), span));
            return;
        }
        if matches!(receiver, V2Expr::Ident(_, r) if r == "self" && self.free(r)) {
            if self.env.trees.contains_key(method) {
                self.out.calls.push((method.to_owned(), span));
                return;
            }
            if self.env.lifecycle_trees.contains_key(method) {
                self.out.calls.push((format!("hook:{method}"), span));
                return;
            }
            // `self.helper(..)`: an inline `fn` taking `self`, expanded in place.
            if !super::is_self_builtin_method(method) && self.inline(method, span) {
                return;
            }
        }
        match method {
            // `obj.remove()` removes the object from the lot.
            "remove" => {
                self.expr(receiver);
                self.out.needs.note(Capability::Lot, true, span);
                self.runner_write(span);
            }
            "set" | "clear" | "set_all" | "clear_all" | "set_bit" | "clear_bit" => {
                self.place(receiver, true);
            }
            "has_bit" | "contains" | "intersects" | "is_empty" | "contains_all"
            | "contains_any" | "is_type" | "sims" | "objects" | "any" | "all" | "find" | "take"
            | "count" | "filter" | "rev" | "abs" | "min" | "max" | "clamp" => {
                self.expr(receiver);
            }
            _ => {
                self.expr(receiver);
                self.runner_write(span);
            }
        }
    }
}

/// Whether `text` declares a context parameter (`lot: &Lot`, `me: &mut Actor`, `sim: &Sim`,
/// ..): an incremental trial build, which does not run [`check_object`], then builds the
/// whole object instead.
/// It reads the tokens (any spacing, comments skipped); text that does not lex counts as
/// declaring them.
pub(crate) fn declares_contexts(text: &str) -> bool {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return true;
    };
    let ty = |k: Option<&K>| matches!(k, Some(K::Ident(t)) if t == "Sim" || Capability::from_type_name(t).is_some());
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    (0..tokens.len()).any(|i| {
        kind(i) == Some(&K::Colon)
            && kind(i + 1) == Some(&K::Amp)
            && (ty(kind(i + 2))
                || (matches!(kind(i + 2), Some(K::Ident(m)) if m == "mut") && ty(kind(i + 3))))
    })
}

/// The units of one object.
fn units<'a>(
    trees: &'a [OwnedTree],
    interactions: &'a [OwnedInteraction],
    functionals: &'a [OwnedFunctional],
    hooks: &'a [(&'static str, &'a OwnedStmtBlock)],
) -> Vec<Unit<'a>> {
    let mut out = Vec::new();
    for t in trees {
        let d = &t.decl;
        let runner = if d.inherit_context {
            Runner::Inherit(d.ctx.get(Capability::Actor))
        } else if let Some(sim) = &d.sim_binding {
            Runner::Sim(sim, d.ctx.sim_access)
        } else {
            Runner::Object
        };
        out.push(Unit {
            owner_module: &t.owner_module,
            display: format!("tree '{}'", d.ident),
            span: d.span,
            name: Some(d.ident.clone()),
            runner,
            ctx: &d.ctx,
            body: UnitBody::Stmts(&d.body),
            params: d.params.iter().map(|p| p.name.as_str()).collect(),
        });
    }
    let guard_unit = |m: &'a str, what: String, g: &'a GuardDecl| Unit {
        owner_module: m,
        display: what,
        span: g.span,
        name: None,
        runner: Runner::Sim(&g.sim_binding, g.ctx.sim_access),
        ctx: &g.ctx,
        body: match &g.kind {
            GuardBody::Expr(e) => UnitBody::Expr(e),
            GuardBody::Block(b) => UnitBody::Stmts(b),
        },
        params: g.autonomous_binding.iter().map(String::as_str).collect(),
    };
    for i in interactions {
        let d = &i.decl;
        if let Some(g) = &d.guard {
            out.push(guard_unit(
                &i.owner_module,
                format!("the guard of '{}'", d.label),
                g,
            ));
        }
        out.push(Unit {
            owner_module: &i.owner_module,
            display: format!("the 'run' handler of '{}'", d.label),
            span: d.span,
            name: None,
            runner: Runner::Sim(&d.sim_binding, d.run_ctx.sim_access),
            ctx: &d.run_ctx,
            body: UnitBody::Stmts(&d.run_body),
            params: Vec::new(),
        });
    }
    for f in functionals {
        let d = &f.decl;
        if let Some(g) = &d.guard {
            out.push(guard_unit(
                &f.owner_module,
                format!("the guard of functional '{}'", d.kind),
                g,
            ));
        }
        out.push(Unit {
            owner_module: &f.owner_module,
            display: format!("functional '{}'", d.kind),
            span: d.span,
            name: None,
            runner: Runner::Sim(&d.sim_binding, d.run_ctx.sim_access),
            ctx: &d.run_ctx,
            body: UnitBody::Stmts(&d.body),
            params: d.params.iter().map(|p| p.name.as_str()).collect(),
        });
    }
    for (name, b) in hooks {
        out.push(Unit {
            owner_module: &b.owner_module,
            display: format!("lifecycle hook '{name}'"),
            span: b.span,
            name: Some(format!("hook:{name}")),
            runner: Runner::Object,
            ctx: &b.ctx,
            body: UnitBody::Stmts(&b.stmts),
            params: Vec::new(),
        });
    }
    out
}

/// Checks every unit of an object against the contexts its signature declares, and returns
/// each unit's needs for the lifter (see the module docs).
pub(super) fn check_object(
    env: &ObjectEnv<'_>,
    trees: &[OwnedTree],
    interactions: &[OwnedInteraction],
    functionals: &[OwnedFunctional],
    hooks: &[(&'static str, &OwnedStmtBlock)],
) -> Result<Vec<ContextNeed>> {
    let units = units(trees, interactions, functionals, hooks);
    let direct: Vec<Direct> = units
        .iter()
        .map(|u| {
            let mut w = Walker {
                env,
                module: u.owner_module,
                runner: match u.runner {
                    Runner::Object => Vec::new(),
                    Runner::Sim(sim, _) => vec![sim, "me", "my"],
                    Runner::Inherit(_) => vec!["me", "my"],
                },
                bound: u.params.iter().map(|p| (*p).to_owned()).collect(),
                out: Direct {
                    needs: Needs::default(),
                    calls: Vec::new(),
                },
                inline_stack: Vec::new(),
                inherit: matches!(u.runner, Runner::Inherit(_)),
            };
            match u.body {
                UnitBody::Stmts(b) => w.stmts(b),
                UnitBody::Expr(e) => w.expr(e),
            }
            w.out
        })
        .collect();
    // Callable units by name, and a hook's signature (it has no `trees` entry).
    // A hook may have several bodies (a template's and the object's own), and a call runs
    // every one.
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, u) in units.iter().enumerate() {
        if let Some(n) = u.name.as_deref() {
            by_name.entry(n).or_default().push(i);
        }
    }
    let hook_sig = |u: &Unit<'_>| CallableSig {
        display: u.display.clone(),
        id: 0,
        context: CallContext::ObjectSelf,
        receiver: SelfReceiver::MutRef,
        params: Vec::new(),
        ret: ResolvedReturnAbi::Void,
        frame_args: None,
        ctx: u.ctx.clone(),
    };
    // Each body a call of `name` runs: its signature and unit.
    let callees_of = |name: &str| -> Vec<(CallableSig, Option<usize>)> {
        let units_of = by_name.get(name).map(Vec::as_slice).unwrap_or_default();
        if let Some(s) = env.trees.get(name) {
            return vec![(s.clone(), units_of.first().copied())];
        }
        units_of
            .iter()
            .map(|&i| (hook_sig(&units[i]), Some(i)))
            .collect()
    };
    // To a fixed point: each unit's needs are its direct uses and its callees'.
    let mut needs: Vec<Needs> = direct.iter().map(|d| d.needs.clone()).collect();
    loop {
        let mut changed = false;
        for (i, d) in direct.iter().enumerate() {
            let mut n = needs[i].clone();
            for (callee, span) in &d.calls {
                for (sig, unit) in callees_of(callee) {
                    let computed = unit.map(|j| &needs[j]);
                    n.absorb(&callee_needs(&sig, computed), *span);
                }
            }
            if n.read != needs[i].read || n.write != needs[i].write {
                needs[i] = n;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (u, n) in units.iter().zip(&needs) {
        verify(u, n)?;
    }
    Ok(units
        .iter()
        .zip(needs)
        .map(|(u, n)| ContextNeed {
            at: (u.span.line, u.span.column),
            read: n.read,
            write: n.write,
        })
        .collect())
}

/// Refuses a unit whose explicit signature declares less than it needs.
fn verify(u: &Unit<'_>, n: &Needs) -> Result<()> {
    let actor = Capability::Actor as usize;
    let runner_write = n.write.has(Capability::Actor);
    let at = n.write_at[actor].unwrap_or(u.span);
    match u.runner {
        Runner::Inherit(Some(me)) if !me.mutable && runner_write => {
            return Err(Error::at(
                at,
                format!(
                    "{} changes its runner here (a store to one of its cells, or a primitive or tree that runs on it), but declares 'me: &Actor': declare 'me: &mut Actor'",
                    u.display
                ),
            ));
        }
        Runner::Sim(sim, SimAccess::Ref) if runner_write => {
            return Err(Error::at(
                at,
                format!(
                    "{} changes its Sim here (a store to one of its cells, or a primitive or tree that runs on it), but declares '{sim}: &Sim': declare '{sim}: &mut Sim'",
                    u.display
                ),
            ));
        }
        _ => {}
    }
    if !u.ctx.explicit_ambient() {
        return Ok(());
    }
    for cap in [
        Capability::Lot,
        Capability::World,
        Capability::Neighborhood,
        Capability::Advert,
    ] {
        let (name, ty) = (cap.param_name(), cap.type_name());
        let i = cap as usize;
        match u.ctx.get(cap) {
            None if n.read.has(cap) => {
                let write = n.write.has(cap);
                return Err(Error::at(
                    n.read_at[i].unwrap_or(u.span),
                    format!(
                        "{} {} the {name} here, but its signature declares its contexts without '{name}': add '{name}: &{}{ty}'",
                        u.display,
                        if write { "changes" } else { "reads" },
                        if write { "mut " } else { "" },
                    ),
                ));
            }
            Some(c) if !c.mutable && n.write.has(cap) => {
                return Err(Error::at(
                    n.write_at[i].unwrap_or(u.span),
                    format!(
                        "{} changes the {name} here, but declares '{name}: &{ty}': declare '{name}: &mut {ty}'",
                        u.display
                    ),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}
