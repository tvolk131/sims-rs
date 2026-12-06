//! Block, jump-scope and structured statement lowering, conditions and edge resolution.

use super::*;

impl<'a> TreeBuilder<'a> {
    fn encode_call_operands(&self, args: &[i16], pass_temps: bool, span: Span) -> Result<[u8; 8]> {
        if pass_temps {
            return Ok([0xFF; 8]);
        }
        if args.len() > 4 {
            return Err(Error::at(
                span,
                "single-instruction subroutine call accepts at most 4 i16 arguments",
            ));
        }
        let mut operands = [0u8; 8];
        for (i, &arg) in args.iter().enumerate() {
            let [lo, hi] = arg.to_le_bytes();
            operands[i * 2] = lo;
            operands[i * 2 + 1] = hi;
        }
        if operands == [0xFF; 8] {
            return Err(Error::at(
                span,
                "four literal -1 call arguments collide with the VM's all-0xFF 'temps' sentinel; \
                 pass them via temps instead",
            ));
        }
        Ok(operands)
    }

    fn resolve_jump_stmt(&self, stmt: &Stmt) -> Result<Option<PendingTarget>> {
        match stmt {
            Stmt::Return { span, target } => Ok(Some(self.target_from_ast(target, *span))),
            Stmt::Break { span, label } => self
                .jump_scope(*span, label.as_deref(), "break")
                .map(|s| Some(s.brk.clone())),
            Stmt::Continue { span, label } => {
                let scope = self.jump_scope(*span, label.as_deref(), "continue")?;
                match &scope.cont {
                    Some(cont) => Ok(Some(cont.clone())),
                    None => Err(Error::at(
                        *span,
                        format!(
                            "'continue '{}' names a labelled block, not a loop",
                            label.as_deref().unwrap_or_default()
                        ),
                    )),
                }
            }
            _ => Ok(None),
        }
    }

    /// The loop or block a `break` / `continue` (`what`) leaves: the innermost one with
    /// `label`, or with none the innermost loop: an unlabelled jump passes labelled blocks by
    /// (v2 refuses one there, as Rust does, before it reaches `.air`).
    fn jump_scope(&self, span: Span, label: Option<&str>, what: &str) -> Result<&JumpScope> {
        match label {
            Some(l) => self
                .loop_stack
                .iter()
                .rev()
                .find(|s| s.label.as_deref() == Some(l))
                .ok_or_else(|| {
                    Error::at(
                        span,
                        format!("'{what} '{l}' names no enclosing loop or block"),
                    )
                }),
            // A labelled block passes an unlabelled jump on to the innermost loop.
            None => self
                .loop_stack
                .iter()
                .rev()
                .find(|s| s.cont.is_some())
                .ok_or_else(|| {
                    Error::at(
                        span,
                        format!("'{what}' cannot be used outside a 'while' loop"),
                    )
                }),
        }
    }

    /// Lowers a sequence of statements whose fallthrough exits to `next_target`.
    /// Returns the entry target of this statement sequence.
    pub(super) fn lower_block(
        &mut self,
        stmts: &[Stmt],
        next_target: PendingTarget,
    ) -> Result<PendingTarget> {
        let has_explicit_cfg = stmts.iter().any(|s| {
            matches!(
                s,
                Stmt::Label { .. }
                    | Stmt::RawOp { .. }
                    | Stmt::Primitive {
                        branches: Some(_),
                        ..
                    }
                    | Stmt::Call {
                        branches: Some(_),
                        ..
                    }
            )
        });

        if has_explicit_cfg {
            return self.lower_linear_block(stmts, next_target);
        }

        self.lower_structured_slice(stmts, next_target)
    }

    fn lower_linear_block(
        &mut self,
        stmts: &[Stmt],
        next_target: PendingTarget,
    ) -> Result<PendingTarget> {
        let start_node = self.nodes.len();
        // Filter out zero-instruction uninitialized `let name;` declarations before
        // computing fallthrough targets so a trailing declaration never leaves a
        // dangling branch to `nodes.len()`.
        let active: Vec<&Stmt> = stmts
            .iter()
            .filter(|s| !matches!(s, Stmt::Let { init: None, .. }))
            .collect();
        let mut pending_sids: Vec<u32> = Vec::new();
        for (idx, &stmt) in active.iter().enumerate() {
            let is_last = idx + 1 == active.len();
            let before = self.nodes.len();
            let fallthrough = if is_last {
                next_target.clone()
            } else {
                let sid = self.alloc_sentinel();
                PendingTarget::Sentinel(sid)
            };
            let fallthrough_sid = match fallthrough {
                PendingTarget::Sentinel(sid) if !is_last => Some(sid),
                _ => None,
            };
            match stmt {
                Stmt::Label { span, name } => {
                    if self.labels.insert(name.clone(), self.nodes.len()).is_some() {
                        return Err(Error::at(*span, format!("duplicate label '{name}'")));
                    }
                    continue;
                }
                Stmt::Let { init: None, .. } => continue,
                Stmt::RawOp {
                    span,
                    opcode,
                    operands,
                    branches,
                } => {
                    let on_true = self.target_from_ast(&branches.on_true, *span);
                    let on_false = self.target_from_ast(&branches.on_false, *span);
                    self.emit(*span, *opcode, *operands, on_true, on_false)?;
                }
                Stmt::InlineRawOp {
                    span,
                    opcode,
                    operands,
                } => {
                    self.emit_stmt(*span, *opcode, *operands, fallthrough.clone())?;
                }
                Stmt::Return { span, target } => {
                    // Emit a concrete terminating node so any preceding label points to
                    // this return and execution never falls through into later statements.
                    let ret = self.target_from_ast(target, *span);
                    self.emit_return_node(*span, ret)?;
                }
                Stmt::Break { span, .. } | Stmt::Continue { span, .. } => {
                    let target = self.resolve_jump_stmt(stmt)?.expect("jump stmt");
                    self.emit_return_node(*span, target)?;
                }
                Stmt::Primitive {
                    span,
                    prim,
                    branches,
                } => {
                    let (opcode, operands) = self.encode_primitive(prim, *span)?;
                    match branches {
                        Some(b) => {
                            let on_true = self.target_from_ast(&b.on_true, *span);
                            let on_false = self.target_from_ast(&b.on_false, *span);
                            self.emit(*span, opcode, operands, on_true, on_false)?;
                        }
                        None => {
                            self.emit_stmt(*span, opcode, operands, fallthrough.clone())?;
                        }
                    }
                }
                Stmt::Call {
                    span,
                    target,
                    args,
                    pass_temps,
                    branches,
                } => {
                    let opcode = self.resolve_call_target(target, *span)?;
                    let operands = self.encode_call_operands(args, *pass_temps, *span)?;
                    let (on_true, on_false) = match branches {
                        Some(b) => (
                            self.target_from_ast(&b.on_true, *span),
                            self.target_from_ast(&b.on_false, *span),
                        ),
                        None => (fallthrough.clone(), PendingTarget::Resolved(TARGET_FALSE)),
                    };
                    self.emit(*span, opcode, operands, on_true, on_false)?;
                }
                _ => {
                    let mut entry = self.lower_structured_stmt(stmt, fallthrough)?;
                    if self.nodes.len() == before
                        && let PendingTarget::Resolved(ret) = entry
                        && self.labels.values().any(|&pos| pos == before)
                    {
                        self.emit_return_node(Span::default(), PendingTarget::Resolved(ret))?;
                        entry = PendingTarget::Node {
                            index: before,
                            span: Span::default(),
                        };
                    }
                    for psid in pending_sids.drain(..) {
                        for node in &mut self.nodes[start_node..] {
                            patch_sentinel_target(&mut node.on_true, psid, &entry);
                            patch_sentinel_target(&mut node.on_false, psid, &entry);
                        }
                    }
                    if let Some(sid) = fallthrough_sid
                        && slice_uses_sentinel(&self.nodes[start_node..], &entry, sid)
                    {
                        pending_sids.push(sid);
                    }
                    continue;
                }
            }
            if self.nodes.len() > before {
                let target = PendingTarget::Node {
                    index: before,
                    span: self.nodes[before].span,
                };
                for psid in pending_sids.drain(..) {
                    for node in &mut self.nodes[start_node..] {
                        patch_sentinel_target(&mut node.on_true, psid, &target);
                        patch_sentinel_target(&mut node.on_false, psid, &target);
                    }
                }
                if let Some(sid) = fallthrough_sid
                    && matches!(
                        stmt,
                        Stmt::InlineRawOp { .. }
                            | Stmt::Primitive { branches: None, .. }
                            | Stmt::Call { branches: None, .. }
                    )
                {
                    pending_sids.push(sid);
                }
            }
        }
        for psid in pending_sids {
            for node in &mut self.nodes[start_node..] {
                patch_sentinel_target(&mut node.on_true, psid, &next_target);
                patch_sentinel_target(&mut node.on_false, psid, &next_target);
            }
        }
        if self.nodes.len() == start_node {
            Ok(next_target)
        } else {
            Ok(PendingTarget::Node {
                index: start_node,
                span: self.nodes[start_node].span,
            })
        }
    }

    fn lower_structured_slice(
        &mut self,
        stmts: &[Stmt],
        next_target: PendingTarget,
    ) -> Result<PendingTarget> {
        // Filter out zero-instruction `let name;` declarations (slots are already allocated).
        let active: Vec<&Stmt> = stmts
            .iter()
            .filter(|s| !matches!(s, Stmt::Let { init: None, .. }))
            .collect();
        if active.is_empty() {
            return Ok(next_target);
        }
        let slice_start = self.nodes.len();
        let mut i = 0usize;
        let mut entry: Option<PendingTarget> = None;
        let mut prev_sid: Option<u32> = None;
        while i < active.len() {
            let is_last = i + 1 == active.len();
            let stmt = active[i];
            if let Some(jump) = self.resolve_jump_stmt(stmt)? {
                if let Some(psid) = prev_sid.take() {
                    for node in &mut self.nodes[slice_start..] {
                        patch_sentinel_target(&mut node.on_true, psid, &jump);
                        patch_sentinel_target(&mut node.on_false, psid, &jump);
                    }
                    if let Some(ent) = &mut entry {
                        patch_sentinel_target(ent, psid, &jump);
                    }
                }
                if entry.is_none() {
                    return Ok(jump);
                }
                break;
            }
            let (after, next_sid) = if is_last {
                (next_target.clone(), None)
            } else if let Some(jump) = self.resolve_jump_stmt(active[i + 1])? {
                let stmt_entry = self.lower_structured_stmt(stmt, jump)?;
                if let Some(psid) = prev_sid.take() {
                    for node in &mut self.nodes[slice_start..] {
                        patch_sentinel_target(&mut node.on_true, psid, &stmt_entry);
                        patch_sentinel_target(&mut node.on_false, psid, &stmt_entry);
                    }
                    if let Some(ent) = &mut entry {
                        patch_sentinel_target(ent, psid, &stmt_entry);
                    }
                }
                if entry.is_none() {
                    entry = Some(stmt_entry);
                }
                break;
            } else {
                let sid = self.alloc_sentinel();
                (PendingTarget::Sentinel(sid), Some(sid))
            };
            let stmt_entry = self.lower_structured_stmt(stmt, after)?;
            if let Some(psid) = prev_sid.take() {
                for node in &mut self.nodes[slice_start..] {
                    patch_sentinel_target(&mut node.on_true, psid, &stmt_entry);
                    patch_sentinel_target(&mut node.on_false, psid, &stmt_entry);
                }
                if let Some(ent) = &mut entry {
                    patch_sentinel_target(ent, psid, &stmt_entry);
                }
            }
            if entry.is_none() {
                entry = Some(stmt_entry.clone());
            }
            if let Some(nsid) = next_sid {
                // If this statement never falls through to `nsid` (for example,
                // `while true { return false; }`), still lower the remaining dead
                // statements into throwaway nodes so semantic errors (unknown trees,
                // bad operands, invalid break/continue) are still diagnosed, then
                // truncate those unreachable nodes so dead code never occupies node 0.
                if !slice_uses_sentinel(&self.nodes[slice_start..], &stmt_entry, nsid) {
                    let saved_nodes = self.nodes.len();
                    for dead_stmt in &active[i + 1..] {
                        let _ = self.lower_structured_stmt(dead_stmt, next_target.clone())?;
                    }
                    self.nodes.truncate(saved_nodes);
                    break;
                }
                prev_sid = Some(nsid);
            }
            i += 1;
        }
        Ok(entry.unwrap_or(next_target))
    }

    fn lower_structured_stmt(
        &mut self,
        stmt: &Stmt,
        next_target: PendingTarget,
    ) -> Result<PendingTarget> {
        match stmt {
            Stmt::Return { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {
                Ok(self.resolve_jump_stmt(stmt)?.expect("jump stmt"))
            }
            Stmt::Let {
                span,
                name,
                init: Some(rhs),
            } => {
                let lhs = self.resolve_operand(&OperandRef::NamedLocal(name.clone()), *span)?;
                let rhs = self.resolve_operand(rhs, *span)?;
                let operands = encode_expr_operands(lhs, AssignOp::Set.code(), rhs);
                let idx = self.emit_stmt(*span, 2, operands, next_target)?;
                Ok(PendingTarget::Node {
                    index: idx,
                    span: *span,
                })
            }
            Stmt::Let { init: None, .. } => Ok(next_target),
            Stmt::Assign { span, lhs, op, rhs } => {
                let lhs = self.resolve_operand(lhs, *span)?;
                let rhs = self.resolve_operand(rhs, *span)?;
                let operands = encode_expr_operands(lhs, op.code(), rhs);
                let idx = self.emit_stmt(*span, 2, operands, next_target)?;
                Ok(PendingTarget::Node {
                    index: idx,
                    span: *span,
                })
            }
            Stmt::Idle { span, ticks } => {
                let ticks = self.resolve_operand(ticks, *span)?;
                self.note_operand(Operand::new(9, 0), *span)?;
                if let Some(scratch) = self.idle_scratch_local {
                    // Preserve caller's param[0] around Sleep (opcode 0 counts param[0] down to 0).
                    let scratch_op = Operand::new(25, scratch as i16);
                    self.note_operand(scratch_op, *span)?;
                    let save_idx = self.nodes.len();
                    let set_idx = save_idx + 1;
                    let sleep_idx = save_idx + 2;
                    let restore_idx = save_idx + 3;
                    let save_ops = encode_expr_operands(scratch_op, 5, Operand::new(9, 0));
                    let set_ops = encode_expr_operands(Operand::new(9, 0), 5, ticks);
                    let restore_ops = encode_expr_operands(Operand::new(9, 0), 5, scratch_op);
                    let to_set = PendingTarget::Node {
                        index: set_idx,
                        span: *span,
                    };
                    let to_sleep = PendingTarget::Node {
                        index: sleep_idx,
                        span: *span,
                    };
                    let to_restore = PendingTarget::Node {
                        index: restore_idx,
                        span: *span,
                    };
                    self.emit_stmt(*span, 2, save_ops, to_set)?;
                    self.emit_stmt(*span, 2, set_ops, to_sleep)?;
                    self.emit_stmt(*span, 0, [0; 8], to_restore)?;
                    self.emit_stmt(*span, 2, restore_ops, next_target)?;
                    Ok(PendingTarget::Node {
                        index: save_idx,
                        span: *span,
                    })
                } else {
                    let sleep_idx_placeholder = PendingTarget::Node {
                        index: self.nodes.len() + 1,
                        span: *span,
                    };
                    let set_ops = encode_expr_operands(Operand::new(9, 0), 5, ticks);
                    let first = self.emit_stmt(*span, 2, set_ops, sleep_idx_placeholder)?;
                    self.emit_stmt(*span, 0, [0; 8], next_target)?;
                    Ok(PendingTarget::Node {
                        index: first,
                        span: *span,
                    })
                }
            }
            Stmt::Primitive {
                span,
                prim,
                branches,
            } => {
                let (opcode, operands) = self.encode_primitive(prim, *span)?;
                let idx = match branches {
                    Some(b) => {
                        let on_true = self.target_from_ast(&b.on_true, *span);
                        let on_false = self.target_from_ast(&b.on_false, *span);
                        self.emit(*span, opcode, operands, on_true, on_false)?
                    }
                    None => self.emit_stmt(*span, opcode, operands, next_target)?,
                };
                Ok(PendingTarget::Node {
                    index: idx,
                    span: *span,
                })
            }
            Stmt::Call {
                span,
                target,
                args,
                pass_temps,
                branches,
            } => {
                let opcode = self.resolve_call_target(target, *span)?;
                let operands = self.encode_call_operands(args, *pass_temps, *span)?;
                let (on_true, on_false) = match branches {
                    Some(b) => (
                        self.target_from_ast(&b.on_true, *span),
                        self.target_from_ast(&b.on_false, *span),
                    ),
                    None => (next_target.clone(), PendingTarget::Resolved(TARGET_FALSE)),
                };
                let idx = self.emit(*span, opcode, operands, on_true, on_false)?;
                Ok(PendingTarget::Node {
                    index: idx,
                    span: *span,
                })
            }
            Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            } => {
                let cond_idx = self.emit_condition(
                    cond,
                    PendingTarget::Resolved(TARGET_TRUE),
                    PendingTarget::Resolved(TARGET_FALSE),
                )?;
                let then_target = self.lower_structured_slice(then_body, next_target.clone())?;
                let else_target = self.lower_structured_slice(else_body, next_target)?;
                let node = &mut self.nodes[cond_idx];
                if cond_is_negated(cond) {
                    node.on_true = else_target;
                    node.on_false = then_target;
                } else {
                    node.on_true = then_target;
                    node.on_false = else_target;
                }
                Ok(PendingTarget::Node {
                    index: cond_idx,
                    span: *span,
                })
            }
            Stmt::Block { body, label, .. } => {
                self.loop_stack.push(JumpScope {
                    label: Some(label.clone()),
                    cont: None,
                    brk: next_target.clone(),
                });
                let body_result = self.lower_structured_slice(body, next_target);
                self.loop_stack.pop();
                body_result
            }
            Stmt::While {
                span,
                cond,
                body,
                label,
            } => {
                let cond_idx = self.emit_condition(
                    cond,
                    PendingTarget::Resolved(TARGET_TRUE),
                    next_target.clone(),
                )?;
                let loop_back = PendingTarget::Node {
                    index: cond_idx,
                    span: *span,
                };
                self.loop_stack.push(JumpScope {
                    label: label.clone(),
                    cont: Some(loop_back.clone()),
                    brk: next_target.clone(),
                });
                let body_result = self.lower_structured_slice(body, loop_back);
                self.loop_stack.pop();
                let body_target = body_result?;
                let node = &mut self.nodes[cond_idx];
                if cond_is_negated(cond) {
                    node.on_true = next_target;
                    node.on_false = body_target;
                } else {
                    node.on_true = body_target;
                    node.on_false = next_target;
                }
                Ok(PendingTarget::Node {
                    index: cond_idx,
                    span: *span,
                })
            }
            Stmt::Loop { span, body, label } => {
                let header_sid = self.alloc_sentinel();
                let loop_back = PendingTarget::Sentinel(header_sid);
                let before = self.nodes.len();
                self.loop_stack.push(JumpScope {
                    label: label.clone(),
                    cont: Some(loop_back.clone()),
                    brk: next_target.clone(),
                });
                let body_result = self.lower_structured_slice(body, loop_back);
                self.loop_stack.pop();
                let body_target = body_result?;
                // `loop_draws: break`: a draw heading the loop never branches false (Random
                // Number draws or faults), so its false branch is dead; it leaves the loop,
                // so that `loop { random(..); B }` builds what a loop testing the draw did.
                if self.loop_draws_break
                    && let (
                        Some(Stmt::Primitive {
                            prim,
                            branches: None,
                            ..
                        }),
                        PendingTarget::Node { index, .. },
                    ) = (body.first(), &body_target)
                    && *index >= before
                    && is_random_call(prim)
                    && self.nodes[*index].opcode == RANDOM_NUMBER
                {
                    self.nodes[*index].on_false = next_target.clone();
                }
                let resolved_entry = match body_target {
                    PendingTarget::Sentinel(id) if id == header_sid => {
                        let idx = self.nodes.len();
                        let self_target = PendingTarget::Node {
                            index: idx,
                            span: *span,
                        };
                        self.emit_return_node(*span, self_target.clone())?;
                        self_target
                    }
                    other => other,
                };
                for node in &mut self.nodes[before..] {
                    patch_sentinel_target(&mut node.on_true, header_sid, &resolved_entry);
                    patch_sentinel_target(&mut node.on_false, header_sid, &resolved_entry);
                }
                Ok(resolved_entry)
            }
            Stmt::InlineRawOp {
                span,
                opcode,
                operands,
            } => {
                let idx = self.emit_stmt(*span, *opcode, *operands, next_target)?;
                Ok(PendingTarget::Node {
                    index: idx,
                    span: *span,
                })
            }
            Stmt::Label { span, .. } | Stmt::RawOp { span, .. } => Err(Error::at(
                *span,
                "labels and explicit-branch raw ops cannot appear inside nested structured blocks",
            )),
        }
    }

    fn emit_condition(
        &mut self,
        cond: &Condition,
        on_true: PendingTarget,
        on_false: PendingTarget,
    ) -> Result<usize> {
        match cond {
            Condition::Not(inner) => self.emit_condition(inner, on_false, on_true),
            Condition::Compare { span, lhs, op, rhs } => {
                let lhs = self.resolve_operand(lhs, *span)?;
                let rhs = self.resolve_operand(rhs, *span)?;
                let operands = encode_expr_operands(lhs, op.code(), rhs);
                self.emit(*span, 2, operands, on_true, on_false)
            }
            Condition::Call {
                span,
                target,
                args,
                pass_temps,
            } => {
                let opcode = self.resolve_call_target(target, *span)?;
                let operands = self.encode_call_operands(args, *pass_temps, *span)?;
                self.emit(*span, opcode, operands, on_true, on_false)
            }
            Condition::Primitive { span, prim } => {
                let (opcode, operands) = self.encode_primitive(prim, *span)?;
                self.emit(*span, opcode, operands, on_true, on_false)
            }
            Condition::RawOp {
                span,
                opcode,
                operands,
            } => self.emit(*span, *opcode, *operands, on_true, on_false),
        }
    }

    /// [`Self::resolve_target`] before numbering, for a tree whose nodes are merged or
    /// renumbered: every branch must name a node of the tree or return.
    pub(super) fn resolve_edge(&self, target: &PendingTarget, count: usize) -> Result<Edge> {
        let (index, span) = match target {
            PendingTarget::Resolved(b) if *b >= TARGET_ERROR => return Ok(Edge::Exit(*b)),
            PendingTarget::Resolved(b) if usize::from(*b) >= MAX_BHAV_NODES => {
                return Err(Error::new(format!(
                    "branch byte {b} names no node (a tree holds at most {MAX_BHAV_NODES}): \
                     'share_tails' and 'node_order' could turn it into a branch to a node"
                )));
            }
            PendingTarget::Resolved(b) => (usize::from(*b), None),
            PendingTarget::Label { name, span } => {
                let &idx = self
                    .labels
                    .get(name)
                    .ok_or_else(|| Error::at(*span, format!("unresolved label '@{name}'")))?;
                (idx, Some(*span))
            }
            PendingTarget::Node { index, span } => (*index, Some(*span)),
            PendingTarget::Sentinel(id) => {
                return Err(Error::new(format!(
                    "internal compiler error: unpatched branch sentinel #{id}"
                )));
            }
        };
        if index >= count {
            let message = format!(
                "branch to node {index}, which the tree does not have ({count} nodes): \
                 'share_tails' and 'node_order' need every branch to name a node or return"
            );
            return Err(match span {
                Some(span) => Error::at(span, message),
                None => Error::new(message),
            });
        }
        Ok(Edge::Node(index))
    }

    pub(super) fn resolve_target(&self, target: &PendingTarget, count: usize) -> Result<u8> {
        match target {
            PendingTarget::Resolved(b) => Ok(*b),
            PendingTarget::Label { name, span } => {
                let &idx = self
                    .labels
                    .get(name)
                    .ok_or_else(|| Error::at(*span, format!("unresolved label '@{name}'")))?;
                if idx >= count || idx >= MAX_BHAV_NODES {
                    return Err(Error::at(
                        *span,
                        format!(
                            "label '@{name}' points past addressable node limit (node {idx}, count {count})"
                        ),
                    ));
                }
                Ok(idx as u8)
            }
            PendingTarget::Node { index, span } => {
                if *index >= count {
                    return Err(Error::at(
                        *span,
                        format!(
                            "branch target node {index} out of bounds (tree has {count} nodes)"
                        ),
                    ));
                }
                Ok(*index as u8)
            }
            PendingTarget::Sentinel(id) => Err(Error::new(format!(
                "internal compiler error: unpatched branch sentinel #{id}"
            ))),
        }
    }
}

/// The Random Number primitive's opcode.
const RANDOM_NUMBER: u16 = 8;

/// Whether `prim` is a Random Number call (padded or not).
fn is_random_call(prim: &PrimitiveCall) -> bool {
    match prim {
        PrimitiveCall::Padded { call, .. } => is_random_call(call),
        PrimitiveCall::Random { .. } => true,
        _ => false,
    }
}
