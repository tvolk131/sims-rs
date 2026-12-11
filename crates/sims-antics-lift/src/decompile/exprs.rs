//! Calls, conditions, primitive tests and statements, and sounds.

use super::*;

impl Translator<'_> {
    pub(super) fn call(&self, id: u16, args: &[i16], pass_temps: bool) -> Option<String> {
        let mut params = Vec::new();
        let name = if PRIVATE_TREES.contains(&id) {
            let callee = self.model.tree(id)?;
            let standalone = callee.lifecycle.is_none() || self.plan.standalone.contains(&id);
            let callee_sim = self.plan.sim(callee);
            let callee_inherit = self.plan.inherits(callee);
            // Either context calls an inherit tree; an inherit tree, lowered in both, calls
            // no other context's tree.
            let context_ok = callee_inherit || (!self.inherit && callee_sim == self.sim);
            if callee.omitted.is_none() && !standalone && pass_temps {
                return self.lifecycle_call(callee);
            }
            if callee.omitted.is_some() || !standalone || !context_ok {
                return None;
            }
            // A Sim tree's calls name the Sim first, argless ones too (`self.f(sim)` is
            // `call ID(temps)`).
            if self.sim && !callee_inherit {
                params.push("sim".to_owned());
            }
            if callee_inherit {
                callee.ident.clone()
            } else if self.sim && self.stack_moves {
                format!("stack_obj.{}", callee.ident)
            } else {
                format!("self.{}", callee.ident)
            }
        } else {
            let ident = self.model.extern_calls.get(&id)?;
            let module = if id >= 8192 {
                "semi_globals"
            } else if self.model.std_globals.contains(&id) {
                "globals"
            } else {
                self.model.globals_module()
            };
            format!("{module}::{ident}")
        };
        if pass_temps {
            // A callee with arguments takes the caller's temps through as they are:
            // `f(temps)` is the native `call ID(temps)`. The lift declares every parameter
            // `i16` (and `std::globals` declares only `i16`s), which takes any word, so only a
            // frame reading past the 8 temps refuses it.
            if self.model.literal_calls.contains_key(&id)
                && self.temps_frame_fits(id)
                && self.extra()
            {
                params.push("temps".to_owned());
            } else if let Some(&arity) = self.model.literal_calls.get(&id)
                // In behavioral mode a wider callee takes the temps by name: v2 copies them
                // through locals into the same temps (frame storage is not compared there).
                && self.model.behavioral
                && !self.dropped(DROP_TEMPS)
                && self.wave2()
            {
                self.temps_named.set(true);
                params.extend((0..arity).map(|i| format!("temp[{i}]")));
            } else if self.model.literal_calls.contains_key(&id) {
                return None;
            }
        } else if let Some(&arity) = self.model.literal_calls.get(&id) {
            let args = args.get(..arity)?;
            if !self.extra() {
                return None;
            }
            params.extend(args.iter().map(i16::to_string));
        } else if !(self.model.behavioral && self.takes_no_args(id) && self.extra()) {
            return None;
        }
        Some(format!("{name}({})", params.join(", ")))
    }

    /// Whether tree `id` takes no arguments and is entered at node 0 whatever its caller
    /// passes: a call into it copies none of its four operand words, so the argless
    /// spelling `f()` (`call ID(temps)`) runs it as the original's `call ID(0, 0, 0, 0)` does.
    /// The nodes differ, so behavioral mode alone writes it, and the check proves it. An
    /// indexed tree (kind 4) is entered at the node its first argument names, so it is left
    /// out, and so is a format 0x8000 tree, whose frame always takes four arguments whatever
    /// its header says (`Behavior::frame_dimensions`; the check reads the frame the same way
    /// and would refuse the call, so this spares a lift it throws away). A library tree
    /// counts when its file says so ([`Model::library_argless`]), which is also what lets the
    /// check compare the two calls.
    fn takes_no_args(&self, id: u16) -> bool {
        if PRIVATE_TREES.contains(&id) {
            self.model.tree(id).is_some_and(|t| {
                let b = &t.original;
                b.args == 0 && b.kind != 4 && matches!(b.format, 0x8001 | 0x8002)
            })
        } else {
            self.model.library_argless.contains(&id)
        }
    }

    /// Whether tree `id`'s frame reads at most the 8 temps, which `f(temps)` needs (v2 refuses a
    /// wider one: reading past the temps is a native fault). A library tree with a literal call
    /// is declared with its four or fewer `i16` parameters and no other width. Today a private
    /// tree is a literal-call callee only with 1 to 4 arguments, so this holds for every one;
    /// it guards the spelling should that rule widen.
    fn temps_frame_fits(&self, id: u16) -> bool {
        !PRIVATE_TREES.contains(&id) || self.model.tree(id).is_some_and(|t| t.original.args <= 8)
    }

    /// `self.init()` / `self.run()`: a temps call of the object's own `impl Object` lifecycle
    /// hook. It is an object-tree call, so a Sim or inherit tree does not make it. v2 refuses a
    /// kind-4 block (entered at the node `temp[0]` names) and a frame reading past the 8 temps.
    fn lifecycle_call(&self, callee: &TreeModel) -> Option<String> {
        let name = callee.lifecycle?.keyword();
        let b = &callee.original;
        (!self.sim && !self.inherit && b.kind != 4 && b.args <= 8 && self.extra())
            .then(|| format!("self.{name}()"))
    }

    pub(super) fn cond(&self, c: &Condition) -> Option<String> {
        match c {
            Condition::Compare { lhs, op, rhs, .. } => {
                if matches!(op, CompareOp::Eq | CompareOp::Ne)
                    && is_operand(rhs, 7, 0)
                    && let Some(flags) = self.flags_place(lhs)
                    && self.extra()
                {
                    let not = if *op == CompareOp::Ne { "!" } else { "" };
                    return Some(format!("{not}{flags}.is_empty()"));
                }
                // `x.has_function[N]` is a bool: it is the test against 0 (`!= 0` only; `> 0`
                // differs for a negative cell, which the checker cannot rule out). v2 names
                // functions 0..=255.
                if let OperandRef::Direct(Operand { scope: 35, index }) = lhs
                    && (0..=255).contains(index)
                    && is_operand(rhs, 7, 0)
                    && matches!(op, CompareOp::Eq | CompareOp::Ne)
                    && self.wave2()
                {
                    let not = if *op == CompareOp::Eq { "!" } else { "" };
                    let handle = self.definition_handle()?;
                    return Some(format!("{not}{handle}.has_function[{index}]"));
                }
                // The `> 0` test reads the cell as the word it is: `x.has_function[N] as i16 >
                // 0` builds the same node (v3.3 Wave 7I-1 §3; Wave 7I-2).
                if let OperandRef::Direct(Operand { scope: 35, index }) = lhs
                    && (0..=255).contains(index)
                    && is_operand(rhs, 7, 0)
                    && *op == CompareOp::Gt
                    && self.wave2()
                {
                    let handle = self.definition_handle()?;
                    return Some(format!("{handle}.has_function[{index}] as i16 > 0"));
                }
                // v2 folds a comparison of two literals away, and the original's node runs
                // (see [`Plan::keep_literal_compares`]).
                if let (OperandRef::Direct(l), OperandRef::Direct(r)) = (lhs, rhs)
                    && l.scope == 7
                    && r.scope == 7
                {
                    if self.plan.literal_compares_raw.contains(&self.tree.id) {
                        return None;
                    }
                    self.literal_compare.set(true);
                }
                let op = match op {
                    CompareOp::Gt => ">",
                    CompareOp::Lt => "<",
                    CompareOp::Eq => "==",
                    CompareOp::Ge => ">=",
                    CompareOp::Le => "<=",
                    CompareOp::Ne => "!=",
                    CompareOp::IncLt | CompareOp::DecGt => {
                        let name = if *op == CompareOp::IncLt {
                            "inc_lt"
                        } else {
                            "dec_gt"
                        };
                        // v2 refuses `&mut stack_obj.type_attr[N]`: the word belongs to
                        // whatever `stack_obj` holds when it is used (#541).
                        if matches!(lhs, OperandRef::Direct(Operand { scope: 37, .. })) {
                            return None;
                        }
                        let (place, bound) = (self.lvalue(lhs)?, self.rvalue(rhs)?);
                        return self
                            .extra()
                            .then(|| format!("{name}(&mut {place}, {bound})"));
                    }
                    // Bitflags places, and any other `i16` cell (v2 types both sides as
                    // `i16` there).
                    CompareOp::FlagTest if self.extra() => {
                        let lhs = self.rvalue(lhs)?;
                        let rhs = self.rvalue(rhs)?;
                        let receiver = if lhs.starts_with('-') || has_top_level_space(&lhs) {
                            format!("({lhs})")
                        } else {
                            lhs
                        };
                        return Some(format!("{receiver}.has_bit({rhs})"));
                    }
                    CompareOp::FlagTest => return None,
                };
                Some(format!("{} {op} {}", self.rvalue(lhs)?, self.rvalue(rhs)?))
            }
            Condition::Call {
                target: CallTarget::Id(id),
                args,
                pass_temps,
                ..
            } => self.call(*id, args, *pass_temps),
            // An `expr(..)` written for its operand padding is the plain comparison, or
            // `expr(a op b, pad4: 0xNN)` where the tree keeps its pads (strict mode, or a
            // behavioral tree the pads make identical).
            Condition::Primitive { span, prim }
                if let Some((lhs, code, rhs)) = expr_parts(prim)
                    && let Some(op) = compare_op_of(code) =>
            {
                if !self.extra() {
                    return None;
                }
                let plain = self.cond(&Condition::Compare {
                    span: *span,
                    lhs: lhs.clone(),
                    op,
                    rhs: rhs.clone(),
                })?;
                if let PrimitiveCall::Padded { pad, .. } = prim
                    && is_plain_compare(&plain)
                    && let Some(byte) = expression_pad_byte(pad)
                    && self.wave3()
                    && self.pads()
                {
                    return Some(format!("expr({plain}, {byte:#04x})"));
                }
                Some(plain)
            }
            Condition::Primitive { prim, .. } => self.prim_cond(prim),
            Condition::Not(inner) => {
                let text = self.cond(inner)?;
                // Any binary condition (a compare, or a padded `expr` written as one) binds
                // looser than `!`. A call (`inc_lt(..)`, `x.is_empty()`) does not; a negation
                // keeps its parentheses (`!(!x)`).
                if has_top_level_space(&text) || text.starts_with('!') {
                    Some(format!("!({text})"))
                } else {
                    Some(format!("!{text}"))
                }
            }
            Condition::RawOp { .. } => self.animate(&self.raw_animate(c)?),
            Condition::Call { .. } => None,
        }
    }

    pub(super) fn guid(&self, g: u32) -> String {
        self.model
            .guid_consts
            .get(&g)
            .cloned()
            .unwrap_or_else(|| hex_u32(g))
    }

    /// Whether a type test's object is one `.is_type` takes: v2 builds the method only on an
    /// object handle, never on an `i16`. By operand, not by the spelled text:
    /// - the stack object, or the loop binding that stands for it;
    /// - the running object's id word (`self.id`, `sim.id`, `me.id`);
    /// - a Sim's container word (`sim.container`, or `me.container` in an inherit tree);
    /// - an object slot, outside a `for` loop over the stack object (lowering reads it
    ///   through a copy of the cursor, with extra nodes);
    /// - a named local the tree declares `ObjectId` ([`Translator::object_locals`]).
    ///
    /// Not a temp, a parameter, an attribute or any other data word, nor an unnamed
    /// `local[N]`: all `i16`.
    pub(super) fn type_test_object(&self, object: &OperandRef) -> bool {
        let OperandRef::Direct(Operand { scope, index }) = object else {
            return false;
        };
        match (scope, index) {
            (10, 0) | (3, 11) => true,
            (16 | 20, 0..=255) => self.cursor.is_none(),
            (3, 2) => self.sim || self.inherit,
            (25, i) => {
                self.object_locals.contains(i)
                    && u16::try_from(*i).is_ok_and(|i| self.local_name(i).is_some())
            }
            _ => false,
        }
    }

    /// A UI Effect node's target as the builder's argument: a cell v2 reads as one operand,
    /// so the node keeps reading it itself. A literal, a temp, a parameter or local word, an
    /// attribute or data word of the running or the stack object (scopes 0, 1, 3, 4), or the
    /// stack object itself; not inside a `for` loop over the stack object, where lowering
    /// reads such a cell through a copy of the cursor.
    pub(super) fn ui_effect_target(&self, target: &OperandRef) -> Option<String> {
        let OperandRef::Direct(Operand { scope, index }) = target else {
            return None;
        };
        let direct = match scope {
            0 | 1 | 3 | 4 | 7 | 8 | 9 | 25 => true,
            10 => *index == 0,
            _ => false,
        };
        if !direct || self.cursor.is_some() {
            return None;
        }
        self.rvalue(target)
    }

    /// A primitive usable as a condition.
    pub(super) fn prim_cond(&self, p: &PrimitiveCall) -> Option<String> {
        match p {
            // Random Number never branches false: it is no test (see [`Self::stmt`]).
            PrimitiveCall::Random { .. } => None,
            PrimitiveCall::Padded { call, .. }
                if matches!(call.as_ref(), PrimitiveCall::Random { .. }) =>
            {
                None
            }
            PrimitiveCall::TestObjectType { guid, object } => {
                if !self.type_test_object(object) {
                    return None;
                }
                let obj = self.rvalue(object)?;
                let receiver = if self.sim && obj == "stack_obj" && !self.stack_moves {
                    "self".to_owned()
                } else if let Some(base) = obj.strip_suffix(".data[11]").filter(|b| {
                    *b == "self" || (self.sim && *b == "sim") || (self.inherit && *b == "me")
                }) {
                    // Object data word 11 is the object's id; `.is_type` needs it typed as a
                    // handle, which only the `.id` spelling gives (`me.id` in an inherit tree).
                    format!("{base}.id")
                } else if let Some(base) = obj
                    .strip_suffix(".data[2]")
                    .filter(|b| (self.sim && *b == "sim") || (self.inherit && *b == "me"))
                {
                    format!("{base}.container")
                } else {
                    obj
                };
                Some(format!("{receiver}.is_type({})", self.guid(*guid)))
            }
            PrimitiveCall::AlterBudget {
                amount,
                category,
                flags,
            } => {
                let name = match flags {
                    0 => "debit_funds",
                    1 => "can_afford",
                    2 => "credit_funds",
                    _ => return None,
                };
                let amt = self.rvalue(amount)?;
                Some(if *category == 0 {
                    format!("{name}({amt})")
                } else {
                    format!("{name}({amt}, {category})")
                })
            }
            PrimitiveCall::Animate { .. } => self.animate(p),
            PrimitiveCall::RemoveObject { target, flags } => self.remove_object(*target, *flags),
            PrimitiveCall::Dialog { .. } if self.wave2() => self.dialog(p),
            // Find Best Object's own node: true selects the object found.
            PrimitiveCall::FindBestObject {
                function,
                flags,
                origin: None,
            } if self.cursor.is_none() && self.wave2() => {
                let kind = sims_antics::parser::FUNCTION_KINDS
                    .iter()
                    .find(|k| k.function == *function)?;
                if kind.search == sims_antics::parser::FunctionSearch::None {
                    return None;
                }
                Some(if *flags == 0 {
                    format!("find_best_object({})", kind.name)
                } else {
                    format!("find_best_object({}, {flags})", kind.name)
                })
            }
            // The pad covers only bytes the VM reads no differently.
            PrimitiveCall::Padded { call, .. } => self
                .builtin(p)
                .or_else(|| self.extra().then(|| self.prim_cond(call)).flatten()),
            other => self.builtin(other),
        }
    }

    /// Remove Object Instance as `x.remove(..)`. Its operand is a mode: 0 the running object
    /// (`self` in an object's own tree, `sim` in a Sim tree, `me` in an inherit tree), 1 the
    /// stack object (`stack_obj`, or the cursor binding that holds it).
    fn remove_object(&self, target: u16, flags: u8) -> Option<String> {
        if !self.wave2() {
            return None;
        }
        let receiver = match target {
            0 if self.inherit => "me",
            0 if self.sim => "sim",
            0 => "self",
            1 => self.cursor.as_deref().unwrap_or("stack_obj"),
            _ => return None,
        };
        Some(if flags == 0 {
            format!("{receiver}.remove()")
        } else {
            format!("{receiver}.remove({flags})")
        })
    }

    /// A primitive as a statement.
    pub(super) fn prim_stmt(&self, p: &PrimitiveCall) -> Option<String> {
        match p {
            PrimitiveCall::AlterBudget {
                amount,
                category,
                flags: flags @ (0 | 2),
            } => {
                let name = if *flags == 0 {
                    "debit_funds"
                } else {
                    "credit_funds"
                };
                let amt = self.rvalue(amount)?;
                Some(if *category == 0 {
                    format!("{name}({amt})")
                } else {
                    format!("{name}({amt}, {category})")
                })
            }
            PrimitiveCall::PlaySound { sound_id, flags } => self.play_sound(*sound_id, *flags),
            // One step whose result is discarded: both of its exits go on. Without flag
            // 0x20 the step has no event local, and `.step()` builds its local byte as 0, so
            // a node with another byte there stays raw.
            PrimitiveCall::Animate {
                flags,
                local_index: LocalRef::Index(local),
                ..
            } if flags & 0x20 != 0 || *local == 0 => {
                let step = self.animate(p)?;
                self.wave3().then_some(step)
            }
            PrimitiveCall::Padded { call, pad } => match call.as_ref() {
                PrimitiveCall::PlaySound { sound_id, flags } => {
                    let [lo, hi] = sound_id.to_le_bytes();
                    let base = [lo, hi, 0, 0, *flags, 0, 0, 0];
                    let operands = apply_operand_pad(23, base, pad).ok()?;
                    if operands[..2] != [lo, hi] {
                        return None;
                    }
                    let pads = pad_bytes(&operands, &[lo, hi, 0, 0, operands[4], 0, 0, 0]);
                    if pads.is_empty() || !self.wave3() || !self.pads() {
                        return self.play_sound(*sound_id, operands[4]);
                    }
                    self.play_sound_with_pads(*sound_id, operands[4], &pads)
                }
                PrimitiveCall::ClearMotiveChanges => {
                    let operands = apply_operand_pad(29, CLEAR_MOTIVE_CHANGES, pad).ok()?;
                    let pads = pad_bytes(&operands, &CLEAR_MOTIVE_CHANGES);
                    if !pads.is_empty() && self.wave2() && self.wave3() && self.pads() {
                        let items: Vec<String> = operands
                            .iter()
                            .map(|&b| {
                                if b == 0 {
                                    "0".to_owned()
                                } else {
                                    format!("{b:#04x}")
                                }
                            })
                            .collect();
                        return Some(format!("clear_motive_changes([{}])", items.join(", ")));
                    }
                    self.builtin(p)
                        .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten())
                }
                PrimitiveCall::StopAllSounds { .. } if self.extra() => self.prim_stmt(call),
                // `Breakpoint::new()...pad(i, 0xNN).run()` / `Breakpoint::invalid_scope(...).run()`.
                PrimitiveCall::Breakpoint {
                    cond: OperandRef::Direct(Operand { scope: 7, index: 1 }),
                }
                | PrimitiveCall::BreakpointInvalidScope { .. }
                    if self.wave3() =>
                {
                    let (ctor, [i0, i1], [s0, s1]) = match call.as_ref() {
                        PrimitiveCall::BreakpointInvalidScope { scope, index } => (
                            format!("Breakpoint::invalid_scope({scope:#06x}, {index})"),
                            index.to_le_bytes(),
                            scope.to_le_bytes(),
                        ),
                        PrimitiveCall::Breakpoint {
                            cond: OperandRef::Direct(Operand { scope: 7, index: 1 }),
                        } => (
                            "Breakpoint::new()".to_owned(),
                            1i16.to_le_bytes(),
                            7u16.to_le_bytes(),
                        ),
                        _ => return None,
                    };
                    let base = [i0, i1, s0, s1, 0, 0, 0, 0];
                    let operands = apply_operand_pad(15, base, pad).ok()?;
                    if operands[..4] != base[..4] {
                        return None;
                    }
                    let mut pads = pad_bytes(&operands, &base);
                    if !pads.is_empty() && !self.pads() {
                        if ctor == "Breakpoint::new()" {
                            return self
                                .builtin(p)
                                .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten());
                        }
                        pads.clear();
                    }
                    let mut chain = ctor;
                    for (i, v) in pads {
                        chain.push_str(&format!(".pad({i}, {v:#04x})"));
                    }
                    Some(format!("{chain}.run()"))
                }
                // The pad covers only bytes the VM reads no differently.
                _ => self
                    .builtin(p)
                    .or_else(|| self.extra().then(|| self.prim_stmt(call)).flatten()),
            },
            // A UI Effect node: the button (mode 0), portrait (1) or relationship (2) its
            // target names, with bit 0 of its flags the highlight. The VM reads no other
            // flag bit, and a mode past 2 does nothing; those stay raw. The target is the
            // node's own operand, an `i16` or a handle, so the node still reads it itself
            // (twice in mode 0, as the original does).
            PrimitiveCall::UiEffect {
                mode: mode @ 0..=2,
                target: Some(target),
                flags: flags @ (0 | 1),
            } => {
                // A tree without wave 3 refuses the node before its target marks a group.
                if self.dropped(DROP_WAVE3) {
                    return None;
                }
                let ctor = ["button", "portrait", "relationship"][usize::from(*mode)];
                let target = self.ui_effect_target(target)?;
                let highlight = if *flags == 1 { ".highlight()" } else { "" };
                self.wave3()
                    .then(|| format!("UiEffect::{ctor}({target}){highlight}.run()"))
            }
            PrimitiveCall::StopAllSounds { use_stack_object } => {
                let target = self.sound_target(*use_stack_object);
                if !self.sim && *use_stack_object && !self.extra() {
                    return None;
                }
                Some(format!("stop_all_sounds({target})"))
            }
            PrimitiveCall::GetDirectionTo { dst, flags, from } => {
                self.direction(dst, *flags, from.as_ref())
            }
            PrimitiveCall::RemoveObject { target, flags } => {
                // `destroy_self` removes the tree's own object, which in a Sim tree is the
                // stack object only while `stack_obj` stays put: a Sim tree that moves it
                // removes whatever the cursor holds, by its handle (v3.3 Wave 7I-2).
                let mine = match (self.sim, self.stack_moves) {
                    (true, true) => None,
                    (true, false) => Some(1),
                    (false, _) => Some(0),
                };
                if Some(*target) != mine {
                    return self.remove_object(*target, *flags);
                }
                Some(if *flags == 0 {
                    "destroy_self()".to_owned()
                } else {
                    format!("destroy_self({flags})")
                })
            }
            other => self.builtin(other),
        }
    }

    /// Get Direction To as `place = direction_to(stack_obj)` (from the running object, the
    /// node's default) or `place = direction_from(from, stack_obj)`. v2 measures straight into
    /// `place` when it is a local, a parameter, a temp or an attribute of the running object,
    /// so only those are written. A global `from` stays raw: v2 refuses global 34 (the node
    /// stores into it when it names the object by it), and another global's spelling may be
    /// typed.
    fn direction(&self, dst: &OperandRef, flags: u8, from: Option<&OperandRef>) -> Option<String> {
        let OperandRef::Direct(Operand { scope, index }) = dst else {
            return None;
        };
        let word = matches!(scope, 0 | 9 | 25) || (*scope == 8 && (0..8).contains(index));
        if !word
            || !self.wave3()
            || self
                .model
                .trees
                .iter()
                .any(|t| matches!(t.ident.as_str(), "direction_to" | "direction_from"))
        {
            return None;
        }
        let place = self.lvalue(dst)?;
        // Not in a `for` loop over the stack object: there a call on the cursor binding is
        // lowered as a move.
        if self.cursor.is_some() {
            return None;
        }
        let target = "stack_obj";
        match (flags, from) {
            (0, None) => Some(format!("{place} = direction_to({target})")),
            (1, Some(f)) => {
                let from = self.measure_from(f)?;
                Some(format!("{place} = direction_from({from}, {target})"))
            }
            _ => None,
        }
    }

    /// The empty spelling selects the running object in an object-context tree and the
    /// stack object in a Sim-context tree.
    fn sound_target(&self, stack: bool) -> &'static str {
        match (self.sim, stack) {
            // An inherit tree's default target depends on the caller; `me` does not.
            (false, false) if self.inherit => "me",
            // The empty spelling means `self`, which a Sim tree that moves `stack_obj` builds
            // by pointing the cursor back at its object around the node: the node's own
            // target is the cursor wherever it stands.
            (true, true) if self.stack_moves => "stack_obj",
            (false, false) | (true, true) => "",
            (true, false) => "sim",
            (false, true) => "stack_obj",
        }
    }

    fn play_sound(&self, sound_id: u16, flags: u8) -> Option<String> {
        self.play_sound_with_pads(sound_id, flags, &[])
    }

    fn play_sound_with_pads(
        &self,
        sound_id: u16,
        flags: u8,
        pads: &[(usize, u8)],
    ) -> Option<String> {
        // v2 cannot emit 0xff, whose target bit the VM ignores.
        if flags == 0xff || !self.extra() {
            return None;
        }
        let sound = self
            .model
            .sounds
            .get(&sound_id)
            .map_or_else(|| sound_id.to_string(), |sound| sound.ident.clone());
        let target = self.sound_target(flags & 2 != 0);
        let extra_flags = flags & !2;
        if extra_flags == 0 && pads.is_empty() {
            return Some(if target.is_empty() {
                format!("play_sound({sound})")
            } else {
                format!("play_sound({sound}, {target})")
            });
        }
        let mut chain = format!("PlaySound::new({sound})");
        if !target.is_empty() {
            chain.push_str(&format!(".on({target})"));
        }
        if extra_flags != 0 {
            chain.push_str(&format!(".flags({extra_flags})"));
        }
        for &(i, v) in pads {
            chain.push_str(&format!(".pad({i}, {v:#04x})"));
        }
        Some(format!("{chain}.play()"))
    }
}
