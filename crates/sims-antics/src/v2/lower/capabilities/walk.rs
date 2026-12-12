//! The capability walker: which engine capabilities each statement and expression of a callable needs.

use super::*;

impl<'a> Walker<'a, '_> {
    fn free(&self, name: &str) -> bool {
        !self.bound.contains(name)
    }

    /// Whether `noun` names something other than the built-in builder noun, as lowering's
    /// `builder_noun_is_shadowed` decides: a local, an enum, a bitflags type, an object schema
    /// or an extern module in scope.
    fn builder_noun_is_shadowed(&self, noun: &str) -> bool {
        let (m, local) = (self.module.as_str(), self.in_object_scope);
        !self.free(noun)
            || self.env.lookup_enum(m, noun, local).is_some()
            || self.env.lookup_bitflags(m, noun, local).is_some()
            || self.env.lookup_object_schema(m, noun, local).is_some()
            || self.env.lookup_extern_mod(m, noun, local).is_some()
    }

    pub(super) fn stmts(&mut self, list: &[V2Stmt]) {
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
            V2Stmt::Let { init, .. } => {
                self.expr(init);
                self.escape(init);
                self.bound.extend(s.binding_names().cloned());
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                self.expr(init);
                self.block(else_body);
                self.bound.extend(s.binding_names().cloned());
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                self.expr(init);
                let saved = self.bound.clone();
                self.bound.extend(s.binding_names().cloned());
                self.stmts(then_body);
                self.bound = saved;
                self.block(else_body);
            }
            V2Stmt::Assign { target, value, .. } => {
                self.place(target, true);
                self.expr(value);
                self.escape(value);
            }
            V2Stmt::Block { body, .. } => self.block(body),
            V2Stmt::Guard { init, body, .. } => {
                // `try_lock` stores to its mutex word (and its glue again); the holder is read.
                if let GuardInit::TryLock { place, holder, .. } = init {
                    self.place(place, true);
                    if let Some(h) = holder {
                        self.expr(h);
                    }
                }
                for b in init.bodies() {
                    self.block(b);
                }
                self.block(body);
            }
            V2Stmt::Release { .. } => {}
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
                    self.escape(v);
                }
            }
            V2Stmt::Expr { expr, .. } => {
                self.expr(expr);
                // A bare value as a statement is a function's tail value.
                self.escape(expr);
            }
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
            | ForEachIter::ObjectsOf { .. }
            | ForEachIter::SetToNext { .. } => self.out.needs.note(Capability::Lot, false, span),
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

    /// A `raw { .. }` block: it may write the runner and whatever its `.air` names (see the
    /// module docs). An operand of a context counts as a write.
    fn raw(&mut self, code: &crate::v2::ast::RawCode, span: Span) {
        use crate::lexer::TokenKind as K;
        self.runner_write(span);
        let Ok(tokens) = code.tokens() else {
            // The `.air` compiler refuses it; until then it may reach anything.
            for cap in Capability::ALL {
                self.out.needs.note(cap, true, span);
            }
            return;
        };
        let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
        let int = |i: usize| match kind(i) {
            Some(K::Int(v)) => Some(*v),
            _ => None,
        };
        // The primitives that search (`find_best_object`, `set_to_next`) or change the lot.
        let lot_of = |w: &str| crate::prim_schema::by_keyword(w).map_or(PrimLot::None, |p| p.lot);
        for i in 0..tokens.len() {
            let Some(K::Ident(w)) = kind(i) else {
                continue;
            };
            let call = kind(i + 1) == Some(&K::LParen);
            match w.as_str() {
                "global" if kind(i + 1) == Some(&K::LBracket) => self.raw_scope(Some(6), span),
                "scope" if call => self.raw_scope(int(i + 2), span),
                w if call && lot_of(w) != PrimLot::None => {
                    self.out
                        .needs
                        .note(Capability::Lot, lot_of(w) == PrimLot::Writes, span);
                }
                "op" if kind(i + 2) == Some(&K::LParen) => {
                    // An opcode or byte spelled by a name (a raw block's `const`) is not
                    // followed here: the node may reach every context.
                    let bytes: Option<Vec<i64>> = tokens[i + 3..]
                        .iter()
                        .map(|t| &t.kind)
                        .take_while(|k| **k != K::RParen)
                        .filter(|k| **k != K::Comma)
                        .map(|k| match k {
                            K::Int(v) => Some(*v),
                            _ => None,
                        })
                        .collect();
                    let (Some(opcode), Some(bytes)) = (int(i + 1), bytes) else {
                        self.reach_everything(span);
                        continue;
                    };
                    if opcode >= 256 {
                        self.raw_call(opcode, span);
                    } else {
                        self.raw_primitive(opcode, &bytes, span);
                    }
                }
                // `call N`, `call label`, `call "label"`, `subroutine(N | label, ..)`: the
                // `.air` compiler resolves a label by the object's tree labels.
                "call" | "subroutine" => {
                    let at = if w == "subroutine" && call {
                        i + 2
                    } else {
                        i + 1
                    };
                    match kind(at) {
                        Some(K::Int(id)) => self.raw_call(*id, span),
                        Some(K::Ident(label) | K::Str(label)) => self.raw_call_label(label, span),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// The scoped operands of a raw `op N(..)` primitive node, decoded exactly as the verifier
    /// decodes them ([`crate::analysis::primitive_frame_uses`], one table for both): each
    /// operand a mode of the primitive reads or writes, at the scope its bytes name. A
    /// primitive that table does not model, or bytes that are not eight bytes (the `.air`
    /// compiler refuses them), may reach every context.
    fn raw_primitive(&mut self, opcode: i64, bytes: &[i64], span: Span) {
        let ops: Option<[u8; 8]> = bytes
            .iter()
            .map(|&b| u8::try_from(b).ok())
            .collect::<Option<Vec<_>>>()
            .and_then(|v| v.try_into().ok());
        if let (Some(ops), Ok(opcode)) = (ops, u16::try_from(opcode))
            && let Some((read, write)) = primitive_contexts(opcode, &ops)
        {
            for cap in read.iter() {
                self.out.needs.note(cap, write.has(cap), span);
            }
        } else {
            self.raw_scope(None, span);
        }
    }

    /// A raw operand of scope `scope` (`None`: one spelled by a name, which may be any).
    fn raw_scope(&mut self, scope: Option<i64>, span: Span) {
        if let Some(scope) = scope {
            if let Some(cap) = u8::try_from(scope).ok().and_then(scope_context) {
                self.out.needs.note(cap, true, span);
            }
        } else {
            for cap in [
                Capability::World,
                Capability::Neighborhood,
                Capability::Advert,
            ] {
                self.out.needs.note(cap, true, span);
            }
        }
    }

    /// A raw call of the tree labelled `label`. A standalone tree or hook is a call like any
    /// other. The `.air` compiler resolves a label only among the object's own trees, so any
    /// other label names a tree the object generates (an interaction's, a functional's, a
    /// guard's) whose unit is not callable by name: it may reach every context.
    fn raw_call_label(&mut self, label: &str, span: Span) {
        match self.tree_labels.get(label) {
            Some(name) => self.out.calls.push((name.clone(), span)),
            None => self.reach_everything(span),
        }
    }

    /// A raw call of tree number `id`. A standalone tree or hook is a call like any other; a
    /// library tree (below 4096, or 8192 and up) runs on the runner, as any library call
    /// does; any other private tree is one the object generates, which may reach every
    /// context.
    fn raw_call(&mut self, id: i64, span: Span) {
        match u16::try_from(id).ok().and_then(|id| self.tree_ids.get(&id)) {
            Some(name) => self.out.calls.push((name.clone(), span)),
            None if (4096..8192).contains(&id) => self.reach_everything(span),
            None if self.typed_externs => {
                if let Ok(id) = u16::try_from(id) {
                    for (_, _, _, f) in self.env.extern_declarations(id).0 {
                        self.out.needs.note_signature(&f.ctx, span);
                    }
                }
            }
            None => {}
        }
    }

    /// Notes `e` when it is a person cell of the runner ([`is_person_field`]).
    fn note_person(&mut self, e: &V2Expr) {
        if self.out.person.is_some() {
            return;
        }
        let mut cur = e;
        loop {
            match cur {
                V2Expr::Index { base, .. } | V2Expr::Deref { inner: base, .. } => cur = base,
                V2Expr::Field {
                    base, field, span, ..
                } => {
                    if let V2Expr::Ident(_, n) = base.as_ref() {
                        if self.free(n)
                            && self.person_roots.contains(&n.as_str())
                            && is_person_field(field)
                        {
                            self.out.person = Some(*span);
                        }
                        return;
                    }
                    cur = base;
                }
                _ => return,
            }
        }
    }

    /// A use this check cannot follow: a write of every context.
    fn reach_everything(&mut self, span: Span) {
        for cap in Capability::ALL {
            self.out.needs.note(cap, true, span);
        }
    }

    /// Whether `e` is the runner itself as a value (`sim`, `me`, `sim.id`).
    fn is_runner_value(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::Ident(_, n) => self.free(n) && self.runner.contains(&n.as_str()),
            V2Expr::Field { base, field, .. } => field == "id" && self.is_runner_value(base),
            _ => false,
        }
    }

    /// `e` escapes (a `let` value, a store, a return, an argument): the runner as a value
    /// may be written through its copy, so it counts as a write.
    fn escape(&mut self, e: &V2Expr) {
        // `Some(v)` (a return's value) lets `v` escape, as `return v;` does.
        if let V2Expr::Call { callee, args, .. } = e
            && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "Some")
            && let [a] = args.as_slice()
        {
            return self.escape(&a.value);
        }
        if self.is_runner_value(e) {
            self.runner_write(e.span());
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
        self.note_person(e);
        if let Some((cap, span)) = self.root_cap(e) {
            let wakes = cap == Capability::Actor && self.may_wake_runner(e);
            self.out.needs.note(cap, write || wakes, span);
        } else if !matches!(cur, V2Expr::Ident(..)) {
            self.expr(cur);
        }
    }

    /// Whether place `e` may be the runner's data word 25 (`in_use`, or `data[i]` with `i`
    /// not a literal other than 25): resolving that word, even to read it, wakes the object
    /// (`sims-vm` `memory.rs` `resolve`, `LOCKOUT`), so it counts as a write.
    fn may_wake_runner(&self, e: &V2Expr) -> bool {
        match e {
            V2Expr::Field { base, field, .. } => field == "in_use" && self.is_runner_value(base),
            V2Expr::Index { base, index, .. } => {
                matches!(base.as_ref(), V2Expr::Field { base, field, .. }
                    if field == "data" && self.is_runner_value(base))
                    && !matches!(index.as_ref(), V2Expr::Int(_, n) if *n != 25)
            }
            _ => false,
        }
    }

    fn args(&mut self, args: &[CallArg]) {
        for a in args {
            self.expr(&a.value);
        }
    }

    /// The object tree a call names (`f(..)`, `Self::f(..)`), if any.
    fn tree_callee(&self, callee: &V2Expr) -> Option<String> {
        if !self.in_object_scope {
            return None;
        }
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
                .lookup_fn(&self.module, name, self.in_object_scope)
                .is_some_and(|(m, decl, local)| {
                    !local && m == "std::prelude" && decl.receiver == SelfReceiver::None
                })
        {
            return None;
        }
        Some(name.to_owned())
    }

    pub(super) fn expr(&mut self, e: &V2Expr) {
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
            V2Expr::Unary { inner, .. }
            | V2Expr::Unsafe { inner, .. }
            | V2Expr::Try { inner, .. } => self.expr(inner),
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
        let ident = match callee {
            V2Expr::Ident(_, n) => Some(n.as_str()),
            _ => None,
        };
        // A built-in's effect. Lowering may pick it over a tree or helper of the same name (or
        // the other way round), so both count.
        let builtin = match ident {
            Some(n) if READ_ONLY_PRIMITIVES.iter().any(|(p, _)| *p == n) => true,
            Some("remove_object" | "make_new_character" | "destroy_self") => {
                self.out.needs.note(Capability::Lot, true, span);
                self.runner_write(span);
                true
            }
            // The object iterators: a search over the lot.
            Some("objects_by_guid" | "objects_of") => {
                self.out.needs.note(Capability::Lot, false, span);
                true
            }
            Some("find_best_object") => {
                self.out.needs.note(Capability::Lot, false, span);
                self.runner_write(span);
                // It may test this object's guards of the kind, on the caller's runner.
                let kind = dispatch_kind(args);
                self.out.calls.push((format!("dispatch:find:{kind}"), span));
                true
            }
            // In a Sim's tree it writes the object's graphic (`stack.data[0]`), which the
            // receiver governs.
            Some("set_graphic") if self.sim_unit => true,
            // Test Sim Interacting With only reads, but runs on a person: on a runner that is
            // no person it is native error 0x05, whichever person it asks about (`sims-vm`
            // `primitives/interacting.rs`). A person need, as a person cell is.
            Some("is_using_stack_obj") => {
                if self.out.person.is_none() {
                    self.out.person = Some(span);
                }
                true
            }
            // `Some(v)` builds an `Option`: a `-> Option<T>` tree's return stores `v` in its
            // `#[ret(temp = N)]` word as `return v;` of a `-> T` tree does, and a helper's in
            // its own local. `v` escapes wherever the `Some` stands (a returned `if` or
            // `match` arm too), as a returned value does: only the runner's own id there
            // counts as a write.
            Some("Some") => {
                for a in args {
                    self.escape(&a.value);
                }
                true
            }
            _ => false,
        };
        if let Some(name) = self.tree_callee(callee) {
            self.tree_args(&name, args);
            self.out.calls.push((name, span));
            return;
        }
        if self.typed_externs
            && let V2Expr::Path(_, path) = callee
            && let [module, name] = path.as_slice()
            && let Ok(Some(sig)) =
                self.env
                    .extern_callable_sig(&self.module, self.in_object_scope, module, name, span)
        {
            self.out.needs.absorb(&callee_needs(&sig, None), span);
            return;
        }
        let Some(name) = ident else {
            // An unresolved qualified call still counts as running on the runner.
            self.runner_write(span);
            return;
        };
        if !self.inline(name, span, args) && !builtin {
            self.runner_write(span);
        }
    }

    /// The arguments of a call of tree `name`: the runner may stand only in the callee's
    /// runner place (a Sim tree's `sim`, or `me`), first; anywhere else it escapes.
    fn tree_args(&mut self, name: &str, args: &[CallArg]) {
        let runner_first = self.env.trees.get(name).is_some_and(|sig| {
            sig.context == CallContext::SimOnObject || sig.ctx.get(Capability::Actor).is_some()
        });
        for a in args.iter().skip(usize::from(runner_first)) {
            self.escape(&a.value);
        }
    }

    /// Walks the inline `fn` `name` in place, as lowering expands it; `false` when there is
    /// none. It sees its own parameters, not the caller's locals, and the defaults of the
    /// parameters `args` leaves out. A recursive (or too deep) expansion counts as a runner
    /// write.
    fn inline(&mut self, name: &str, span: Span, args: &[CallArg]) -> bool {
        let Some((module, decl, local)) =
            self.env.lookup_fn(&self.module, name, self.in_object_scope)
        else {
            return false;
        };
        let key = if self.typed_externs {
            format!("{module}::{}", decl.name)
        } else {
            name.to_owned()
        };
        if self.inline_stack.contains(&key) || self.inline_stack.len() > 16 {
            if self.typed_externs {
                self.reach_everything(span);
            } else {
                self.runner_write(span);
            }
            return true;
        }
        for a in args {
            self.escape(&a.value);
        }
        self.inline_stack.push(key);
        let saved = std::mem::take(&mut self.bound);
        // Keep the legacy walk for objects without typed externs. A typed library
        // call must resolve in the helper's own scope, like lowering.
        let saved_scope = self.typed_externs.then(|| {
            (
                std::mem::replace(&mut self.module, module),
                std::mem::replace(&mut self.in_object_scope, local),
            )
        });
        for p in decl.params.iter().skip(args.len()) {
            if let Some(d) = &p.default {
                self.expr(d);
                self.escape(d);
            }
        }
        for p in &decl.params {
            self.bound.insert(p.name.clone());
        }
        let body = decl.body;
        self.stmts(&body);
        self.bound = saved;
        if let Some((module, local)) = saved_scope {
            self.module = module;
            self.in_object_scope = local;
        }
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
            if self.typed_externs
                && let Ok(Some(sig)) = self.env.extern_callable_sig(
                    &self.module,
                    self.in_object_scope,
                    chain.noun,
                    chain.ctor,
                    chain.ctor_span,
                )
            {
                self.out
                    .needs
                    .absorb(&callee_needs(&sig, None), chain.ctor_span);
            }
            match chain.noun {
                "CreateObject" => self.out.needs.note(Capability::Lot, true, span),
                "SetToNext" => self.out.needs.note(Capability::Lot, false, span),
                _ => {}
            }
            // Set To Next (`sims-vm` `primitives/set_to_next.rs`) writes only its cursor: the
            // place `.step(&mut c)` names (walked below as a written place) or the stack
            // object (`.step()`), the frame's, as the `for` form's
            // (`ForEachIter::SetToNext`) is. It also binds the runner's scratch destination
            // pointer, which is not one of the runner's cells (`READ_ONLY_PRIMITIVES`), and
            // mode 4 fills the lot's per-type instance list it reads. Every other noun runs a
            // primitive that may change its runner.
            // A local, type or extern module named `SetToNext` makes the chain an ordinary
            // call, as lowering reads it (`builder_noun_is_shadowed`).
            if chain.noun != "SetToNext" || self.builder_noun_is_shadowed(chain.noun) {
                self.runner_write(span);
            }
            self.args(chain.ctor_args);
            for (_, a, _, _) in &chain.modifiers {
                self.args(a);
            }
            self.args(chain.terminal_args);
            return;
        }
        self.args(args);
        // `obj.remove()` removes the object from the lot, whatever else the name means.
        if method == "remove" {
            self.out.needs.note(Capability::Lot, true, span);
            self.runner_write(span);
        }
        // `lot.objects()` / `lot.sims()` search the lot even where a local is named `lot`:
        // the iterators read the spelling.
        if matches!(method, "objects" | "sims")
            && matches!(receiver, V2Expr::Ident(_, r) if r == "lot")
        {
            self.out.needs.note(Capability::Lot, false, span);
        }
        // `stack_obj.f(sim, ..)` runs the object's own tree on another object of its kind:
        // what that tree reaches, the caller reaches.
        if matches!(receiver, V2Expr::Ident(_, r) if r == "stack_obj" && self.free(r))
            && self.env.trees.contains_key(method)
        {
            self.tree_args(method, args);
            self.out.calls.push((method.to_owned(), span));
            return;
        }
        if matches!(receiver, V2Expr::Ident(_, r) if r == "self" && self.free(r)) {
            // `self.run_functional(kind)` runs this object's action of the kind on the
            // caller's runner (`sims-vm` `primitives/run_functional_tree.rs`).
            if matches!(method, "run_functional" | "run_functional_with_icon") {
                let kind = dispatch_kind(args);
                self.out.calls.push((format!("dispatch:run:{kind}"), span));
            }
            if self.env.trees.contains_key(method) {
                self.tree_args(method, args);
                self.out.calls.push((method.to_owned(), span));
                return;
            }
            if self.env.lifecycle_trees.contains_key(method) {
                self.out.calls.push((format!("hook:{method}"), span));
                return;
            }
            // `self.helper(..)`: an inline `fn` taking `self`, expanded in place.
            if !crate::v2::lower::is_self_builtin_method(method) && self.inline(method, span, args)
            {
                return;
            }
        }
        match method {
            "remove" => self.expr(receiver),
            "set" | "clear" | "set_all" | "clear_all" | "set_bit" | "clear_bit" => {
                self.place(receiver, true);
            }
            "has_bit" | "contains" | "intersects" | "is_empty" | "contains_all"
            | "contains_any" | "is_type" | "sims" | "objects" | "any" | "all" | "find" | "take"
            | "count" | "filter" | "rev" | "abs" | "clamp" | "is_locked" | "holder" => {
                self.expr(receiver);
            }
            // `a.min(b)` / `a.max(b)` reads both operands.
            "min" | "max" => {
                self.expr(receiver);
                for a in args {
                    self.expr(&a.value);
                }
            }
            // `f(..).unwrap_or(d)` / `.is_some()`: the call reaches what its tree reaches;
            // the adapter itself reads only its value.
            m if crate::v2::lower::stmt::OPTION_ADAPTERS.contains(&m) => self.expr(receiver),
            _ => {
                self.expr(receiver);
                self.runner_write(span);
            }
        }
    }
}
