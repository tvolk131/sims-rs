//! The traced lockstep walk over two trees.

use super::*;

pub(super) fn lockstep_traced(
    a: &BhavChunk,
    b: &BhavChunk,
    opts: &EquivOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    argless: Option<&BTreeSet<u16>>,
    trace: &mut LockstepTrace,
) -> EquivResult {
    if a.kind != b.kind {
        return EquivResult::Counterexample {
            path: Vec::new(),
            divergence: format!(
                "BHAV kind mismatch: A has kind {} vs B has kind {}",
                a.kind, b.kind
            ),
        };
    }
    if a.instructions.is_empty() && b.instructions.is_empty() {
        return EquivResult::Equivalent {
            states_checked: 1,
            paths_verified: 1,
        };
    }
    if a.instructions.is_empty() || b.instructions.is_empty() {
        return EquivResult::Counterexample {
            path: Vec::new(),
            divergence: format!(
                "instruction emptiness mismatch: a has {} nodes, b has {} nodes",
                a.instructions.len(),
                b.instructions.len()
            ),
        };
    }
    // Kind-4 indexed-entry trees can be entered at any node (`interpreter.rs:1786`),
    // so both trees must have identical entry-table length and match from every entry PC.
    if a.kind == 4 && a.instructions.len() != b.instructions.len() {
        return EquivResult::Counterexample {
            path: Vec::new(),
            divergence: format!(
                "kind-4 indexed tree length mismatch: A has {} entries vs B has {}",
                a.instructions.len(),
                b.instructions.len()
            ),
        };
    }

    let args_a = match a.format {
        0x8000 => 4,
        0x8001 => usize::from(a.args).min(4),
        _ => usize::from(a.args),
    };
    let args_b = match b.format {
        0x8000 => 4,
        0x8001 => usize::from(b.args).min(4),
        _ => usize::from(b.args),
    };
    let locals_a = match a.format {
        0x8000 => 0,
        0x8001 => usize::from(a.locals as u8).min(4),
        _ => usize::from(a.locals as u8),
    };
    let locals_b = match b.format {
        0x8000 => 0,
        0x8001 => usize::from(b.locals as u8).min(4),
        _ => usize::from(b.locals as u8),
    };

    let uses_global_34 = bhav_uses_global_34(a) || bhav_uses_global_34(b);
    let mut interner = SymInterner::new();
    let mut visited: BTreeSet<ProductState> = BTreeSet::new();
    let mut pc_pair_visits: BTreeMap<(u8, u8), usize> = BTreeMap::new();
    let mut queue: VecDeque<(ProductState, Vec<TraceStep>)> = VecDeque::new();

    // Notify Stack Object out of Idle may look at an object's `Main` at node 0 before it
    // first runs (`live::check`'s matching rule).
    if let (Some(first_a), Some(first_b)) = (a.instructions.first(), b.instructions.first())
        && super::live::waits_for_notify(first_a) != super::live::waits_for_notify(first_b)
    {
        return EquivResult::Inconclusive {
            reason: "only one tree starts at a Sleep or Idle for Input, which Notify Stack \
                     Object out of Idle may find before the tree first runs, if it is an \
                     object's Main"
                .into(),
        };
    }
    let mut word_0_may_join = false;
    let entry_count = if a.kind == 4 { a.instructions.len() } else { 1 };
    for entry_pc in 0..entry_count {
        let init = ProductState {
            pc_a: entry_pc as u8,
            pc_b: entry_pc as u8,
            env_a: LocalEnv::new(args_a, locals_a),
            env_b: LocalEnv::new(args_b, locals_b),
            constraints: BTreeMap::new(),
            last_differs: false,
            scratch: [LockScratch::Entry; 2],
        };
        if visited.insert(init.clone()) {
            queue.push_back((init, Vec::new()));
        }
    }

    let mut states_checked = 0usize;
    let mut paths_verified = 0usize;

    while let Some((mut state, path)) = queue.pop_front() {
        states_checked += 1;
        if states_checked > opts.max_states {
            return EquivResult::Inconclusive {
                reason: format!("exceeded state exploration budget ({})", opts.max_states),
            };
        }
        if path.len() > opts.max_depth {
            return EquivResult::Inconclusive {
                reason: format!("exceeded path depth budget ({})", opts.max_depth),
            };
        }

        // Advance silent pure no-op / frame-local steps on both sides.
        let pc_a = match advance_silent(
            a,
            state.pc_a,
            &mut state.env_a,
            &mut interner,
            opts.max_silent_steps,
            uses_global_34,
        ) {
            Ok(pc) => pc,
            Err(reason) => return EquivResult::Inconclusive { reason },
        };
        let pc_b = match advance_silent(
            b,
            state.pc_b,
            &mut state.env_b,
            &mut interner,
            opts.max_silent_steps,
            uses_global_34,
        ) {
            Ok(pc) => pc,
            Err(reason) => return EquivResult::Inconclusive { reason },
        };
        if opts.observe_last_result && (pc_a != state.pc_a || pc_b != state.pc_b) {
            // A silent step sets its side's last result alone.
            state.last_differs = true;
        }
        // A silent step is an `Expression`, which sets its side's scratch pointer alone.
        if pc_a != state.pc_a {
            state.scratch[0] = LockScratch::Expression;
        }
        if pc_b != state.pc_b {
            state.scratch[1] = LockScratch::Expression;
        }
        state.pc_a = pc_a;
        state.pc_b = pc_b;

        let term_a = matches!(pc_a, TARGET_ERROR..=TARGET_FALSE);
        let term_b = matches!(pc_b, TARGET_ERROR..=TARGET_FALSE);

        if term_a || term_b {
            if pc_a == pc_b {
                if state.scratch[0] != state.scratch[1] {
                    return EquivResult::Inconclusive {
                        reason: format!(
                            "both trees reach {} but a silent step on one side may leave its \
                             scratch pointer different from the other's",
                            format_pc(pc_a)
                        ),
                    };
                }
                if opts.observe_last_result && state.last_differs {
                    return EquivResult::Counterexample {
                        path,
                        divergence: format!(
                            "both trees reach {} but their last branch results may differ",
                            format_pc(pc_a)
                        ),
                    };
                }
                paths_verified += 1;
                continue;
            }
            return EquivResult::Counterexample {
                path,
                divergence: format!(
                    "exit divergence: tree A reached {} while tree B reached {}",
                    format_pc(pc_a),
                    format_pc(pc_b)
                ),
            };
        }

        // If we hit the same (pc_a, pc_b) loop header multiple times with identical
        // frame-local environments on A and B, widen both sides symmetrically to distinct
        // `WidenedLocal`/`WidenedParam` tokens (never colliding with `Sym`) so unbounded
        // identical loops prove equivalent in O(N) states!
        trace.pairs.insert((pc_a, pc_b));
        trace.last_differs_mid_run |= state.last_differs;
        let pair_hits = pc_pair_visits.entry((pc_a, pc_b)).or_insert(0);
        *pair_hits += 1;
        if *pair_hits > 4 && state.env_a == state.env_b {
            let mut widened_a = state.env_a.clone();
            let mut widened_b = state.env_b.clone();
            for (&k, val_a) in &mut widened_a.locals {
                let sym = CanonOperand::WidenedLocal(k as u16);
                *val_a = sym;
                widened_b.locals.insert(k, sym);
            }
            for (&k, val_a) in &mut widened_a.params {
                let sym = CanonOperand::WidenedParam(k as u16);
                *val_a = sym;
                widened_b.params.insert(k, sym);
            }
            let widened = ProductState {
                pc_a,
                pc_b,
                env_a: widened_a,
                env_b: widened_b,
                constraints: BTreeMap::new(),
                last_differs: state.last_differs,
                scratch: state.scratch,
            };
            if !visited.insert(widened.clone()) {
                paths_verified += 1;
                continue;
            }
            state = widened;
        }

        let Some(ins_a) = a.instructions.get(usize::from(pc_a)) else {
            return EquivResult::Counterexample {
                path,
                divergence: format!("tree A jumped to out-of-bounds node {pc_a}"),
            };
        };
        let Some(ins_b) = b.instructions.get(usize::from(pc_b)) else {
            return EquivResult::Counterexample {
                path,
                divergence: format!("tree B jumped to out-of-bounds node {pc_b}"),
            };
        };

        // Case 1: Both are pure Expression comparisons (operators 0, 1, 2, 8, 14, 15, 16).
        let pure_cmp_a = ins_a.opcode == 2 && matches!(ins_a.operands[5], 0 | 1 | 2 | 8 | 14..=16);
        let pure_cmp_b = ins_b.opcode == 2 && matches!(ins_b.operands[5], 0 | 1 | 2 | 8 | 14..=16);
        if pure_cmp_a && pure_cmp_b {
            // Verify indirect scope-22 parameter indices match on both sides.
            if let Err(msg) = check_expr_indirect_params(ins_a, ins_b, &state.env_a, &state.env_b) {
                return EquivResult::Counterexample {
                    path,
                    divergence: format!("{msg} at A@n{pc_a} vs B@n{pc_b}"),
                };
            }
            if let Some(result) = scratch_differs_at_fault(&state, ins_a, ins_b, pc_a, pc_b) {
                return result;
            }
            let la = state
                .env_a
                .read(ins_a.operands[6], word_i16(&ins_a.operands, 0));
            let ra = state
                .env_a
                .read(ins_a.operands[7], word_i16(&ins_a.operands, 2));
            let lb = state
                .env_b
                .read(ins_b.operands[6], word_i16(&ins_b.operands, 0));
            let rb = state
                .env_b
                .read(ins_b.operands[7], word_i16(&ins_b.operands, 2));

            // Folding or commuting a comparison changes which operand is read first, or
            // drops the reads. Reading a local the tree may not have written yet can fail
            // (`interpreter.rs:1277`), before or after the scratch pointer is set
            // (`expression.rs:51`), so such a comparison keeps its operands as written.
            let may_fail = |v: CanonOperand| {
                matches!(
                    v,
                    CanonOperand::InitLocal(_) | CanonOperand::WidenedLocal(_)
                )
            };
            let can_commute_a = !is_global_34(ins_a.operands[6], word_i16(&ins_a.operands, 0))
                && !is_global_34(ins_a.operands[7], word_i16(&ins_a.operands, 2))
                && !may_fail(la)
                && !may_fail(ra);
            let can_commute_b = !is_global_34(ins_b.operands[6], word_i16(&ins_b.operands, 0))
                && !is_global_34(ins_b.operands[7], word_i16(&ins_b.operands, 2))
                && !may_fail(lb)
                && !may_fail(rb);
            let norm_a = canonicalize_compare(
                ins_a.operands[5],
                la,
                ra,
                ins_a.on_true,
                ins_a.on_false,
                can_commute_a,
            );
            let norm_b = canonicalize_compare(
                ins_b.operands[5],
                lb,
                rb,
                ins_b.on_true,
                ins_b.on_false,
                can_commute_b,
            );
            // Whether canonicalization swapped a side's targets, which makes its own
            // result the negation of the canonical predicate's value.
            let swapped = |op: u8, l: CanonOperand, r: CanonOperand, commute: bool| {
                canonicalize_compare(op, l, r, 0, 1, commute).is_some_and(|(_, t, _)| t == 1)
            };
            let last_differs = opts.observe_last_result
                && swapped(ins_a.operands[5], la, ra, can_commute_a)
                    != swapped(ins_b.operands[5], lb, rb, can_commute_b);
            match (norm_a, norm_b) {
                (Some((pred_a, ta, fa)), Some((pred_b, tb, fb))) if pred_a == pred_b => {
                    let mut enqueue = |na: u8, nb: u8, branch: bool, record_pred: Option<bool>| {
                        let mut next_constraints = state.constraints.clone();
                        // Never cache scope-22 indirect predicates (`stack.attr[param[i]]`) because
                        // a later change to `param[i]` changes the addressed attribute.
                        if let Some(outcome) = record_pred
                            && !matches!(pred_a, CanonPred::Const(_))
                            && !pred_a.touches_scope_22()
                            && next_constraints.len() < 16
                        {
                            next_constraints.insert(pred_a, outcome);
                        }
                        let next = ProductState {
                            pc_a: na,
                            pc_b: nb,
                            env_a: state.env_a.clone(),
                            env_b: state.env_b.clone(),
                            constraints: next_constraints,
                            last_differs,
                            scratch: [LockScratch::Expression; 2],
                        };
                        if visited.insert(next.clone()) {
                            let mut next_path = path.clone();
                            next_path.push(TraceStep {
                                pc_a,
                                pc_b,
                                event: format!("cmp({pred_a:?})"),
                                branch: Some(branch),
                            });
                            queue.push_back((next, next_path));
                        } else {
                            paths_verified += 1;
                        }
                    };
                    match pred_a {
                        CanonPred::Const(true) => enqueue(ta, tb, true, None),
                        CanonPred::Const(false) => enqueue(fa, fb, false, None),
                        _ => {
                            // Prune contradictory branch outcomes on unchanged predicates.
                            match state.constraints.get(&pred_a).copied() {
                                Some(true) => enqueue(ta, tb, true, None),
                                Some(false) => enqueue(fa, fb, false, None),
                                None => {
                                    enqueue(ta, tb, true, Some(true));
                                    enqueue(fa, fb, false, Some(false));
                                }
                            }
                        }
                    }
                    continue;
                }
                _ => {
                    return EquivResult::Counterexample {
                        path,
                        divergence: format!(
                            "comparison divergence at A@n{pc_a} vs B@n{pc_b}: A=({la:?} op={} {ra:?}) vs B=({lb:?} op={} {rb:?})",
                            ins_a.operands[5], ins_b.operands[5]
                        ),
                    };
                }
            }
        }

        // Case 2: Both are Expression assignments (or mutating comparisons 11/17).
        if ins_a.opcode == 2 && ins_b.opcode == 2 {
            if let Err(msg) = check_expr_indirect_params(ins_a, ins_b, &state.env_a, &state.env_b) {
                return EquivResult::Counterexample {
                    path,
                    divergence: format!("{msg} at A@n{pc_a} vs B@n{pc_b}"),
                };
            }
            if let Some(result) = scratch_differs_at_fault(&state, ins_a, ins_b, pc_a, pc_b) {
                return result;
            }
            let op_a = ins_a.operands[5];
            let op_b = ins_b.operands[5];
            let lhs_scope_a = ins_a.operands[6];
            let lhs_scope_b = ins_b.operands[6];
            let lhs_idx_a = word_i16(&ins_a.operands, 0);
            let lhs_idx_b = word_i16(&ins_b.operands, 0);
            // A destination slot past one side's frame fails there (native error 8) and
            // is written on the other, where the frames have different sizes. The right
            // operand is read first, so unless it surely reads on both sides the two may
            // still fail alike.
            if (matches!(lhs_scope_a, 9 | 25) || matches!(lhs_scope_b, 9 | 25))
                && state.env_a.has_slot(lhs_scope_a, lhs_idx_a)
                    != state.env_b.has_slot(lhs_scope_b, lhs_idx_b)
            {
                let divergence = format!(
                    "expression destination frame-bounds divergence for scope \
                     {lhs_scope_a}[{lhs_idx_a}] at A@n{pc_a} vs B@n{pc_b}"
                );
                return if rhs_cannot_fail(ins_a, &state.env_a)
                    && rhs_cannot_fail(ins_b, &state.env_b)
                {
                    EquivResult::Counterexample { path, divergence }
                } else {
                    EquivResult::Inconclusive { reason: divergence }
                };
            }
            let rhs_a = state
                .env_a
                .read(ins_a.operands[7], word_i16(&ins_a.operands, 2));
            let rhs_b = state
                .env_b
                .read(ins_b.operands[7], word_i16(&ins_b.operands, 2));

            let ev_a = CanonEvent::ExprAssign {
                lhs_scope: lhs_scope_a,
                lhs_idx: lhs_idx_a,
                op: op_a,
                rhs: rhs_a,
            };
            let ev_b = CanonEvent::ExprAssign {
                lhs_scope: lhs_scope_b,
                lhs_idx: lhs_idx_b,
                op: op_b,
                rhs: rhs_b,
            };
            if ev_a != ev_b {
                return EquivResult::Counterexample {
                    path,
                    divergence: format!(
                        "expression divergence at A@n{pc_a} vs B@n{pc_b}: {ev_a:?} != {ev_b:?}"
                    ),
                };
            }

            // For mutating comparisons (11 `inc_lt`, 17 `dec_gt`) or read-modify-write
            // operators on frame-private slots, also verify the pre-operation LHS value matches.
            if op_a != 5 && op_a != 20 && state.env_a.is_frame_private(lhs_scope_a, lhs_idx_a) {
                let lhs_a = state.env_a.read(lhs_scope_a, lhs_idx_a);
                let lhs_b = state.env_b.read(lhs_scope_b, lhs_idx_b);
                if lhs_a != lhs_b {
                    return EquivResult::Counterexample {
                        path,
                        divergence: format!(
                            "expression LHS value divergence at A@n{pc_a} vs B@n{pc_b}: {lhs_a:?} != {lhs_b:?}"
                        ),
                    };
                }
            }

            // Apply identical symbolic update to frame-private targets and invalidate any
            // cached memory constraints when writing to external memory.
            let mut next_env_a = state.env_a.clone();
            let mut next_env_b = state.env_b.clone();
            let mut next_constraints = state.constraints.clone();
            if next_env_a.is_frame_private(lhs_scope_a, lhs_idx_a) {
                let sym = interner.fresh_event();
                next_env_a.write(lhs_scope_a, lhs_idx_a, sym);
                next_env_b.write(lhs_scope_b, lhs_idx_b, sym);
            } else {
                next_constraints.retain(|pred, _| !pred.touches_mem());
            }

            let mut enqueue = |na: u8, nb: u8, branch: Option<bool>| {
                let next = ProductState {
                    pc_a: na,
                    pc_b: nb,
                    env_a: next_env_a.clone(),
                    env_b: next_env_b.clone(),
                    constraints: next_constraints.clone(),
                    last_differs: false,
                    scratch: [LockScratch::Expression; 2],
                };
                if visited.insert(next.clone()) {
                    let mut next_path = path.clone();
                    next_path.push(TraceStep {
                        pc_a,
                        pc_b,
                        event: format!("expr(op={op_a})"),
                        branch,
                    });
                    queue.push_back((next, next_path));
                } else {
                    paths_verified += 1;
                }
            };

            if is_always_true_instruction(ins_a) {
                enqueue(ins_a.on_true, ins_b.on_true, None);
            } else {
                enqueue(ins_a.on_true, ins_b.on_true, Some(true));
                enqueue(ins_a.on_false, ins_b.on_false, Some(false));
            }
            continue;
        }

        // Case 3: World-interacting primitives and subroutine calls.
        let ops_a = canonicalize_primitive_operands(ins_a.opcode, call_operands(ins_a, argless));
        let ops_b = canonicalize_primitive_operands(ins_b.opcode, call_operands(ins_b, argless));
        let ev_a = CanonEvent::Primitive {
            opcode: ins_a.opcode,
            operands: ops_a,
        };
        let ev_b = CanonEvent::Primitive {
            opcode: ins_b.opcode,
            operands: ops_b,
        };
        if ev_a != ev_b {
            return EquivResult::Counterexample {
                path,
                divergence: format!(
                    "trace event divergence at A@n{pc_a} vs B@n{pc_b}: A=op {:#06x} {ops_a:?} vs B=op {:#06x} {ops_b:?}",
                    ins_a.opcode, ins_b.opcode,
                ),
            };
        }
        // A primitive or call may read the scratch pointer (`UI Effect`, a callee's
        // Global 34), and leaves it as a function of what it was.
        if state.scratch[0] != state.scratch[1] {
            return EquivResult::Inconclusive {
                reason: format!(
                    "a silent step on one side may leave its scratch pointer different from \
                     the other's before op {:#06x} at A@n{pc_a} vs B@n{pc_b}",
                    ins_a.opcode
                ),
            };
        }
        // A primitive may start a tree that reads the last result (`found_action.rs:102`).
        if opts.observe_last_result && state.last_differs {
            return EquivResult::Counterexample {
                path,
                divergence: format!(
                    "last branch results may differ before op {:#06x} at A@n{pc_a} vs B@n{pc_b}",
                    ins_a.opcode
                ),
            };
        }

        // Verify layout-dependent inline subroutine calls (`opcode >= 256` with non-0xFF operands).
        // Callees with >4 args read bytes from instructions following the call (`interpreter.rs:1542`).
        if ins_a.opcode >= 256 && ops_a != [0xFF; 8] {
            match callee_arities.and_then(|m| m.get(&ins_a.opcode).copied()) {
                Some(arity) if arity <= 4 => {}
                Some(arity) => {
                    let need = arity * 2;
                    let bytes_a = collect_inline_call_arg_bytes(a, usize::from(pc_a), need);
                    let bytes_b = collect_inline_call_arg_bytes(b, usize::from(pc_b), need);
                    if bytes_a != bytes_b {
                        return EquivResult::Counterexample {
                            path,
                            divergence: format!(
                                "subroutine call #{} ({arity} inline args) extended argument bytes differ at A@n{pc_a} vs B@n{pc_b}",
                                ins_a.opcode
                            ),
                        };
                    }
                }
                None => {
                    // Callee arity unknown: a callee with >4 inline args can read across multiple
                    // following instructions (`interpreter.rs:1542-1580`), so require the entire
                    // trailing instruction suffix after the call to match byte-for-byte.
                    let key =
                        |ins: &Instruction| (ins.opcode, ins.on_true, ins.on_false, ins.operands);
                    let tail_a = a.instructions.get(usize::from(pc_a) + 1..).unwrap_or(&[]);
                    let tail_b = b.instructions.get(usize::from(pc_b) + 1..).unwrap_or(&[]);
                    let suffix_matches = tail_a.len() == tail_b.len()
                        && tail_a
                            .iter()
                            .zip(tail_b.iter())
                            .all(|(x, y)| key(x) == key(y));
                    if !suffix_matches {
                        return EquivResult::Inconclusive {
                            reason: format!(
                                "subroutine call #{} at A@n{pc_a}/B@n{pc_b} has unknown callee arity and differing following instruction layout",
                                ins_a.opcode
                            ),
                        };
                    }
                }
            }
        }

        // Verify any frame-private operands read or written by this primitive agree on A and B.
        if let Err(err) =
            check_primitive_frame_reads(ins_a.opcode, &ins_a.operands, &state.env_a, &state.env_b)
        {
            return match err {
                FrameCheckErr::Divergence(msg) => EquivResult::Counterexample {
                    path,
                    divergence: format!("{msg} at A@n{pc_a} vs B@n{pc_b}"),
                },
                FrameCheckErr::Inconclusive(reason) => EquivResult::Inconclusive {
                    reason: format!("{reason} at A@n{pc_a} vs B@n{pc_b}"),
                },
            };
        }

        // Random (opcode 8) / GetDirectionTo (opcode 12): when the secondary read resolves to
        // Global 34, the VM redirects the store to Global 34 (`random.rs:38`, `direction.rs:65`),
        // so treat Global 34 / scope 22 aliasing as Inconclusive.
        if ins_a.opcode == 8 {
            let dst_scope = u16::from_le_bytes([ins_a.operands[2], ins_a.operands[3]]);
            let rng_scope = u16::from_le_bytes([ins_a.operands[6], ins_a.operands[7]]);
            let rng_idx = word_i16(&ins_a.operands, 4);
            if (rng_scope == 6 && rng_idx == 34) || dst_scope == 22 {
                return EquivResult::Inconclusive {
                    reason: format!(
                        "Random instruction at A@n{pc_a}/B@n{pc_b} uses unmodeled Global 34 / scope 22 aliasing"
                    ),
                };
            }
        } else if ins_a.opcode == 12 {
            let dst_scope = u16::from_le_bytes([ins_a.operands[2], ins_a.operands[3]]);
            let from_g34 = ins_a.operands[4] & 1 != 0
                && ins_a.operands[5] == 6
                && word_i16(&ins_a.operands, 6) == 34;
            if from_g34 || dst_scope == 22 {
                return EquivResult::Inconclusive {
                    reason: format!(
                        "GetDirectionTo instruction at A@n{pc_a}/B@n{pc_b} uses unmodeled Global 34 / scope 22 aliasing"
                    ),
                };
            }
        }

        // Any world-interacting step may mutate external memory; retain only pure frame constraints.
        let mut base_constraints = state.constraints.clone();
        base_constraints.retain(|pred, _| !pred.touches_mem());

        // Compute branch-specific frame-private updates (`Animate` only stores an event on `false`!).
        let mut env_true_a = state.env_a.clone();
        let mut env_true_b = state.env_b.clone();
        let mut env_false_a = state.env_a.clone();
        let mut env_false_b = state.env_b.clone();
        // While a node that may yield waits, others may write word 0 of the frame, before
        // the node's own stores: Create New Object Instance into an object's `Main` after
        // its first turn (`create.rs`, `factory.rs`), and Notify Stack Object out of Idle
        // or a wake into `param[0]` at a Sleep or Idle for Input (`notify.rs`, `memory.rs`).
        // The checker does not know which trees are `Main`, or whether the write happens.
        // Where both sides hold the same value, both get the same unknown one. Where they
        // differ, they keep their values, which is one run that may happen, so a
        // counterexample still stands; but no proof does (`word_0_may_join`).
        if super::live::may_yield(ins_a.opcode, &ins_a.operands) {
            let word = |env: &LocalEnv| if env.arg_count > 0 { (9, 0) } else { (25, 0) };
            let (wa, wb) = (word(&state.env_a), word(&state.env_b));
            let same = wa == wb
                && state.env_a.has_slot(wa.0, 0)
                && state.env_a.read(wa.0, 0) == state.env_b.read(wb.0, 0);
            if same {
                let sym = interner.fresh_event();
                for env in [
                    &mut env_true_a,
                    &mut env_true_b,
                    &mut env_false_a,
                    &mut env_false_b,
                ] {
                    env.write(wa.0, 0, sym);
                }
            } else if state.env_a.has_slot(wa.0, 0) || state.env_b.has_slot(wb.0, 0) {
                word_0_may_join = true;
            }
        }
        match ins_a.opcode {
            0 => {
                let p = word_i16(&ins_a.operands, 0);
                env_true_a.write(9, p, CanonOperand::Const(0));
                env_true_b.write(9, p, CanonOperand::Const(0));
                env_false_a.write(9, p, CanonOperand::Const(0));
                env_false_b.write(9, p, CanonOperand::Const(0));
            }
            17 => {
                let p = word_i16(&ins_a.operands, 0);
                let sym = interner.fresh_event();
                env_true_a.write(9, p, sym);
                env_true_b.write(9, p, sym);
                env_false_a.write(9, p, sym);
                env_false_b.write(9, p, sym);
            }
            8 | 12 => {
                let dst_scope = u16::from_le_bytes([ins_a.operands[2], ins_a.operands[3]]);
                let dst_idx = word_i16(&ins_a.operands, 0);
                if matches!(dst_scope, 9 | 25) {
                    let sym = interner.fresh_event();
                    env_true_a.write(dst_scope as u8, dst_idx, sym);
                    env_true_b.write(dst_scope as u8, dst_idx, sym);
                    env_false_a.write(dst_scope as u8, dst_idx, sym);
                    env_false_b.write(dst_scope as u8, dst_idx, sym);
                }
            }
            24 if ins_a.operands[0] == 0 => {
                // OldRelationship read writes `param[ops[2] as i8]` on `on_true` only.
                let sym = interner.fresh_event();
                env_true_a.write(9, i16::from(ins_a.operands[2] as i8), sym);
                env_true_b.write(9, i16::from(ins_b.operands[2] as i8), sym);
            }
            26 if ins_a.operands[2] & 4 == 0 => {
                // Relationship read writes into `(ops[4], word_i16(ops, 6))` on `on_true` only.
                let sym = interner.fresh_event();
                let idx_a = word_i16(&ins_a.operands, 6);
                let idx_b = word_i16(&ins_b.operands, 6);
                env_true_a.write(ins_a.operands[4], idx_a, sym);
                env_true_b.write(ins_b.operands[4], idx_b, sym);
            }
            31 if ins_a.operands[4] & 0x80 != 0 => {
                let sym = interner.fresh_event();
                env_true_a.write(ins_a.operands[5], i16::from(ins_a.operands[7]), sym);
                env_true_b.write(ins_b.operands[5], i16::from(ins_b.operands[7]), sym);
                env_false_a.write(ins_a.operands[5], i16::from(ins_a.operands[7]), sym);
                env_false_b.write(ins_b.operands[5], i16::from(ins_b.operands[7]), sym);
            }
            44 => {
                // `Animate` (`animate.rs:139-289`): `on_true` finishes without calling `store_event`;
                // `on_false` stores the event into `local[ops[2]]` (flag 0x20) or `param[0]`.
                let sym = interner.fresh_event();
                if ins_a.operands[5] & 0x20 != 0 {
                    env_false_a.write(25, i16::from(ins_a.operands[2]), sym);
                    env_false_b.write(25, i16::from(ins_b.operands[2]), sym);
                } else {
                    env_false_a.write(9, 0, sym);
                    env_false_b.write(9, 0, sym);
                }
            }
            _ => {}
        }
        let mut enqueue = |na: u8, nb: u8, ea: LocalEnv, eb: LocalEnv, branch: Option<bool>| {
            let next = ProductState {
                pc_a: na,
                pc_b: nb,
                env_a: ea,
                env_b: eb,
                constraints: base_constraints.clone(),
                last_differs: false,
                scratch: [LockScratch::Matched; 2],
            };
            if visited.insert(next.clone()) {
                let mut next_path = path.clone();
                next_path.push(TraceStep {
                    pc_a,
                    pc_b,
                    event: format!("op({:#06x})", ins_a.opcode),
                    branch,
                });
                queue.push_back((next, next_path));
            } else {
                paths_verified += 1;
            }
        };

        if is_always_true_instruction(ins_a) {
            enqueue(ins_a.on_true, ins_b.on_true, env_true_a, env_true_b, None);
        } else {
            enqueue(
                ins_a.on_true,
                ins_b.on_true,
                env_true_a,
                env_true_b,
                Some(true),
            );
            enqueue(
                ins_a.on_false,
                ins_b.on_false,
                env_false_a,
                env_false_b,
                Some(false),
            );
        }
    }

    if word_0_may_join {
        return EquivResult::Inconclusive {
            reason: "a node that may yield leaves word 0 of the frame different on the two \
                     sides, and something else may write the same value into both while it \
                     waits"
                .into(),
        };
    }
    EquivResult::Equivalent {
        states_checked,
        paths_verified,
    }
}

fn check_expr_indirect_params(
    ins_a: &Instruction,
    ins_b: &Instruction,
    env_a: &LocalEnv,
    env_b: &LocalEnv,
) -> std::result::Result<(), String> {
    if ins_a.operands[6] == 22 || ins_b.operands[6] == 22 {
        let ia = word_i16(&ins_a.operands, 0);
        let ib = word_i16(&ins_b.operands, 0);
        if ins_a.operands[6] != ins_b.operands[6] || env_a.read(9, ia) != env_b.read(9, ib) {
            return Err("scope 22 LHS indirect parameter index divergence".to_owned());
        }
    }
    if ins_a.operands[7] == 22 || ins_b.operands[7] == 22 {
        let ia = word_i16(&ins_a.operands, 2);
        let ib = word_i16(&ins_b.operands, 2);
        if ins_a.operands[7] != ins_b.operands[7] || env_a.read(9, ia) != env_b.read(9, ib) {
            return Err("scope 22 RHS indirect parameter index divergence".to_owned());
        }
    }
    Ok(())
}

pub(super) fn collect_inline_call_arg_bytes(
    bhav: &BhavChunk,
    call_pc: usize,
    need: usize,
) -> Option<Vec<u8>> {
    let call = bhav.instructions.get(call_pc)?;
    let mut buf = Vec::with_capacity(need.max(8));
    buf.extend_from_slice(&call.operands);
    for next in bhav.instructions.iter().skip(call_pc + 1) {
        if buf.len() >= need {
            break;
        }
        buf.extend_from_slice(&next.opcode.to_le_bytes());
        buf.push(next.on_true);
        buf.push(next.on_false);
        buf.extend_from_slice(&next.operands);
    }
    if buf.len() < need {
        None
    } else {
        buf.truncate(need);
        Some(buf)
    }
}

/// Whether an `Expression`'s right operand surely reads (`memory.rs` locate): a literal, a
/// temp in `0..8`, a parameter inside the frame, the stack object, or a local inside the
/// frame the tree has written (an entry local may hold an unreadable pointer half).
fn rhs_cannot_fail(ins: &Instruction, env: &LocalEnv) -> bool {
    let index = word_i16(&ins.operands, 2);
    match ins.operands[7] {
        7 => true,
        8 => (0..8).contains(&index),
        9 => env.has_slot(9, index),
        10 => index == 0,
        25 => {
            env.has_slot(25, index)
                && !matches!(
                    env.read(25, index),
                    CanonOperand::InitLocal(_) | CanonOperand::WidenedLocal(_)
                )
        }
        _ => false,
    }
}

/// An `Expression` reads its right operand before it sets the scratch pointer
/// (`expression.rs:51`), so a right operand that may fail leaves the scratch pointer as
/// it was at the failure. Where a silent step left the two sides' pointers different,
/// that difference shows.
fn scratch_differs_at_fault(
    state: &ProductState,
    ins_a: &Instruction,
    ins_b: &Instruction,
    pc_a: u8,
    pc_b: u8,
) -> Option<EquivResult> {
    (state.scratch[0] != state.scratch[1]
        && !(rhs_cannot_fail(ins_a, &state.env_a) && rhs_cannot_fail(ins_b, &state.env_b)))
    .then(|| EquivResult::Inconclusive {
        reason: format!(
            "a silent step on one side may leave its scratch pointer different from the \
             other's when the expression at A@n{pc_a} vs B@n{pc_b} fails reading its right \
             operand"
        ),
    })
}
