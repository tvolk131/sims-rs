//! The static per-tree check of one `BHAV`.

use super::*;

pub(super) fn verify_bhav_static(
    model: &ObjectModel,
    tree_id: u16,
    tree_name: &str,
    bhav: &Behavior,
    total_slots: usize,
    init_params: Option<&[Option<BTreeSet<i16>>; 4]>,
    violations: &mut Vec<SafetyViolation>,
) {
    let n = bhav.instructions.len();
    let param_limit = bhav_param_limit(bhav);
    let local_limit = bhav_local_limit(bhav);
    let str301_len = model.strings.get(&301).copied().unwrap_or(0);

    let add_err = |violations: &mut Vec<SafetyViolation>,
                   category: SafetyCategory,
                   node: usize,
                   msg: String| {
        violations.push(SafetyViolation {
            object: model.name.clone(),
            tree_id: Some(tree_id),
            tree_name: tree_name.to_owned(),
            category,
            node: Some(node),
            message: msg,
            path: Vec::new(),
        });
    };

    // Jump target validation on all nodes.
    for (idx, ins) in bhav.instructions.iter().enumerate() {
        let check_target = |t: u8, label: &str, violations: &mut Vec<SafetyViolation>| {
            if !matches!(t, TARGET_ERROR..=TARGET_FALSE) && usize::from(t) >= n {
                add_err(
                    violations,
                    SafetyCategory::DanglingJump,
                    idx,
                    format!("{label} target {t} out of bounds (tree has {n} nodes)"),
                );
            }
        };
        check_target(ins.on_true, "on_true", violations);
        check_target(ins.on_false, "on_false", violations);
    }

    // Kind-4 indexed trees can enter at any node (`interpreter.rs:1786`), so all nodes are reachable.
    let reachable = if bhav.kind == 4 {
        vec![true; n]
    } else {
        reachable_nodes(&bhav.instructions)
    };
    let node_consts = compute_node_const_sets(model, bhav, &reachable, init_params);
    for (idx, &is_reach) in reachable.iter().enumerate() {
        if !is_reach {
            add_err(
                violations,
                SafetyCategory::UnreachableNode,
                idx,
                format!("node {idx} is unreachable from entry node 0"),
            );
            continue;
        }

        let ins = &bhav.instructions[idx];
        let ops = &ins.operands;

        // Reachable TARGET_ERROR (0xFD) exits fault the VM thread.
        if ins.on_true == TARGET_ERROR
            || (!is_always_true_instruction(ins) && ins.on_false == TARGET_ERROR)
        {
            add_err(
                violations,
                SafetyCategory::PotentialTrap,
                idx,
                "reachable instruction targets error exit (0xFD)".to_owned(),
            );
        }

        // Helper to validate a (scope, index) operand reference.
        let check_operand = |scope: u8,
                             index: i16,
                             is_write: bool,
                             violations: &mut Vec<SafetyViolation>| {
            if !is_valid_memory_scope(scope) {
                add_err(
                    violations,
                    SafetyCategory::PotentialTrap,
                    idx,
                    format!("invalid memory scope {scope} (index {index})"),
                );
                return;
            }
            if is_write && is_read_only_scope(scope) {
                add_err(
                    violations,
                    SafetyCategory::PotentialTrap,
                    idx,
                    format!("cannot write to read-only memory scope {scope}"),
                );
                return;
            }
            // In `sims-vm/src/memory.rs:669`, globals are read-only except global 34 and global 36
            // (and global 3 in coop mode). Writing e.g. `global[0]` traps with 0x13.
            if scope == 6 && is_write && !matches!(index, 34 | 36) {
                add_err(
                    violations,
                    SafetyCategory::PotentialTrap,
                    idx,
                    format!("cannot write to read-only global[{index}]"),
                );
                return;
            }
            match scope {
                7 => {}
                9 | 22 => {
                    if index < 0 || index as usize >= param_limit {
                        add_err(
                            violations,
                            SafetyCategory::InvalidParam,
                            idx,
                            format!(
                                "param[{index}] out of bounds for tree with {param_limit} args"
                            ),
                        );
                    }
                }
                25 => {
                    if index < 0 || index as usize >= local_limit {
                        add_err(
                            violations,
                            SafetyCategory::InvalidLocal,
                            idx,
                            format!(
                                "local[{index}] out of bounds for tree with {local_limit} locals"
                            ),
                        );
                    }
                }
                26 => {
                    let raw = index as u16;
                    let table = raw >> 7;
                    let entry = usize::from(raw & 127);
                    // Private BCON tables are 0..64 -> chunk IDs 4096..=4159.
                    if table < 64 {
                        let bcon_id = 4096 + table;
                        match model.bcons.get(&bcon_id) {
                            None => add_err(
                                violations,
                                SafetyCategory::OutOfBoundsBcon,
                                idx,
                                format!(
                                    "references missing private BCON #{bcon_id} (entry {entry})"
                                ),
                            ),
                            Some(vals) if entry >= vals.len() => add_err(
                                violations,
                                SafetyCategory::OutOfBoundsBcon,
                                idx,
                                format!(
                                    "BCON #{bcon_id}[{entry}] out of bounds (len {})",
                                    vals.len()
                                ),
                            ),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        };

        if ins.opcode < 256 {
            if !is_known_primitive(ins.opcode) {
                add_err(
                    violations,
                    SafetyCategory::InvalidOpcode,
                    idx,
                    format!("unknown primitive opcode {:#06x}", ins.opcode),
                );
                continue;
            }
            match ins.opcode {
                0 => {
                    let p = word_i16(ops, 0);
                    check_operand(9, p, false, violations);
                }
                1 => {
                    let routine = word_i16(ops, 0);
                    if !is_known_generic_call(routine) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("unimplemented Generic Sims Call routine {routine}"),
                        );
                    }
                }
                2 => {
                    let lhs_idx = word_i16(ops, 0);
                    let rhs_idx = word_i16(ops, 2);
                    let operator = ops[5];
                    let lhs_scope = ops[6];
                    let rhs_scope = ops[7];
                    if operator > 20 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("invalid Expression operator {operator}"),
                        );
                    } else {
                        let writes_lhs = matches!(operator, 3..=7 | 9..=13 | 17..=20);
                        check_operand(lhs_scope, lhs_idx, writes_lhs, violations);
                        check_operand(rhs_scope, rhs_idx, false, violations);
                        let (ref cur_p, ref cur_l) = node_consts[idx];
                        let static_rhs_vals: Option<BTreeSet<i16>> = match rhs_scope {
                            7 => Some(BTreeSet::from([rhs_idx])),
                            9 => cur_p.get(&rhs_idx).and_then(|v| v.clone()),
                            25 => cur_l.get(&rhs_idx).and_then(|v| v.clone()),
                            26 => lookup_bcon(model, rhs_idx).map(|v| BTreeSet::from([v])),
                            _ => None,
                        };
                        if matches!(operator, 7 | 12) {
                            match static_rhs_vals.as_ref() {
                                Some(vals) if !vals.is_empty() && vals.iter().all(|&v| v != 0) => {}
                                Some(vals) if vals.contains(&0) => add_err(
                                    violations,
                                    SafetyCategory::PotentialTrap,
                                    idx,
                                    "Expression division/modulo by constant 0".to_owned(),
                                ),
                                _ => add_err(
                                    violations,
                                    SafetyCategory::PotentialTrap,
                                    idx,
                                    "Expression division/modulo by unproved non-constant divisor"
                                        .to_owned(),
                                ),
                            }
                        }
                        if matches!(operator, 8..=10) {
                            match static_rhs_vals.as_ref() {
                                Some(vals)
                                    if !vals.is_empty()
                                        && vals.iter().all(|&b| (0..=16).contains(&b)) => {}
                                Some(vals) => {
                                    let bad = vals
                                        .iter()
                                        .copied()
                                        .find(|b| !(0..=16).contains(b))
                                        .unwrap_or(-1);
                                    add_err(
                                        violations,
                                        SafetyCategory::PotentialTrap,
                                        idx,
                                        format!("Expression flag bit {bad} out of 0..=16 range"),
                                    );
                                }
                                None => add_err(
                                    violations,
                                    SafetyCategory::PotentialTrap,
                                    idx,
                                    "Expression flag bit is non-constant and unproved in 0..=16"
                                        .to_owned(),
                                ),
                            }
                        }
                        if operator == 20 {
                            match static_rhs_vals.as_ref() {
                                Some(vals) if !vals.is_empty() && vals.iter().all(|&v| v >= 0) => {}
                                Some(vals) => {
                                    let bad = vals.iter().copied().find(|&v| v < 0).unwrap_or(-1);
                                    add_err(
                                        violations,
                                        SafetyCategory::PotentialTrap,
                                        idx,
                                        format!("Expression sqrt of negative constant {bad}"),
                                    );
                                }
                                None => add_err(
                                    violations,
                                    SafetyCategory::PotentialTrap,
                                    idx,
                                    "Expression sqrt of unproved non-constant operand".to_owned(),
                                ),
                            }
                        }
                    }
                }
                8 => {
                    let dst_idx = word_i16(ops, 0);
                    let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                    let rng_idx = word_i16(ops, 4);
                    let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
                    if dst_scope > 255 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Random destination scope {dst_scope} exceeds 255"),
                        );
                    } else {
                        check_operand(dst_scope as u8, dst_idx, true, violations);
                    }
                    if rng_scope > 255 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Random range scope {rng_scope} exceeds 255"),
                        );
                    } else {
                        check_operand(rng_scope as u8, rng_idx, false, violations);
                        let (ref cur_p, ref cur_l) = node_consts[idx];
                        let static_rng_vals: Option<BTreeSet<i16>> = match rng_scope as u8 {
                            7 => Some(BTreeSet::from([rng_idx])),
                            9 => cur_p.get(&rng_idx).and_then(|v| v.clone()),
                            25 => cur_l.get(&rng_idx).and_then(|v| v.clone()),
                            26 => lookup_bcon(model, rng_idx).map(|v| BTreeSet::from([v])),
                            _ => None,
                        };
                        match static_rng_vals.as_ref() {
                            Some(vals) if !vals.is_empty() && vals.iter().all(|&v| v != 0) => {}
                            Some(vals) if vals.contains(&0) => add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                "Random range is constant 0".to_owned(),
                            ),
                            _ => add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                "Random range is unproved non-constant (could be 0)".to_owned(),
                            ),
                        }
                    }
                }
                6 => {
                    if ops[1] > 2 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("ChangeSuit invalid scope {} (must be 0..=2)", ops[1]),
                        );
                    }
                }
                7 => {
                    let selector = word_i16(ops, 0);
                    let mode = word_i16(ops, 2);
                    if !(0..=1).contains(&selector) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Refresh invalid object selector {selector} (must be 0 or 1)"),
                        );
                    }
                    if !(0..=2).contains(&mode) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Refresh invalid mode {mode} (must be 0..=2)"),
                        );
                    }
                }
                10 => {
                    if ops[0] > 1 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Tutorial invalid mode {} (must be 0 or 1)", ops[0]),
                        );
                    }
                }
                11 => {
                    let temp = word_i16(ops, 0);
                    if !(0..=7).contains(&temp) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("GetDistanceTo temp {temp} out of 0..=7 range"),
                        );
                    }
                    if ops[2] & 1 != 0 {
                        check_operand(ops[3], word_i16(ops, 4), false, violations);
                    }
                }
                12 => {
                    let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                    if dst_scope > 255 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("GetDirectionTo destination scope {dst_scope} exceeds 255"),
                        );
                    } else {
                        check_operand(dst_scope as u8, word_i16(ops, 0), true, violations);
                        if matches!(dst_scope, 14 | 15 | 17) {
                            add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                format!(
                                    "GetDirectionTo destination scope {dst_scope} is a float motive (no word pointer)"
                                ),
                            );
                        }
                    }
                    if ops[4] & 1 != 0 {
                        check_operand(ops[5], word_i16(ops, 6), false, violations);
                    }
                }
                13 => {
                    let obj_slot = i16::from(ops[1]);
                    if ops[3] & 2 != 0 {
                        check_operand(25, obj_slot, false, violations);
                    } else {
                        check_operand(9, obj_slot, false, violations);
                    }
                    if ops[3] & 1 != 0 {
                        check_operand(25, i16::from(ops[4]), false, violations);
                    }
                }
                14 => {
                    if ops[6] & 8 != 0 {
                        let scope = u16::from_le_bytes([ops[4], ops[5]]);
                        if scope <= 255 {
                            check_operand(scope as u8, word_i16(ops, 2), false, violations);
                        } else {
                            add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                format!("FindBestObject origin scope {scope} exceeds u8 range"),
                            );
                        }
                    }
                }
                15 => {
                    let scope = word_i16(ops, 2);
                    let cond_idx = word_i16(ops, 0);
                    if !(0..=255).contains(&scope) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Breakpoint scope {scope} out of 0..=255 range"),
                        );
                    } else {
                        check_operand(scope as u8, cond_idx, false, violations);
                        let (ref cur_p, ref cur_l) = node_consts[idx];
                        let static_cond_vals: Option<BTreeSet<i16>> = match scope as u8 {
                            7 => Some(BTreeSet::from([cond_idx])),
                            9 => cur_p.get(&cond_idx).and_then(|v| v.clone()),
                            25 => cur_l.get(&cond_idx).and_then(|v| v.clone()),
                            26 => lookup_bcon(model, cond_idx).map(|v| BTreeSet::from([v])),
                            _ => None,
                        };
                        match static_cond_vals.as_ref() {
                            Some(vals) if !vals.is_empty() && vals.iter().all(|&v| v == 0) => {}
                            Some(vals) if vals.iter().any(|&v| v != 0) => {
                                let bad = vals.iter().copied().find(|&v| v != 0).unwrap_or(1);
                                add_err(
                                    violations,
                                    SafetyCategory::PotentialTrap,
                                    idx,
                                    format!(
                                        "Breakpoint condition can be nonzero ({bad}), raising native error 0x3e"
                                    ),
                                );
                            }
                            _ => add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                "Breakpoint condition is unproved non-zero and may raise native error 0x3e"
                                    .to_owned(),
                            ),
                        }
                    }
                }
                16 => {
                    if matches!(ops[0], 3 | 4) && ops[2] & 1 == 0 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!(
                                "FindLocation mode {} requires flag bit 0 (reference local)",
                                ops[0]
                            ),
                        );
                    }
                    if ops[2] & 1 != 0 {
                        check_operand(25, i16::from(ops[1]), false, violations);
                    }
                }
                17 => {
                    let p = word_i16(ops, 0);
                    check_operand(9, p, false, violations);
                }
                18 => {
                    let target = u16::from_le_bytes([ops[0], ops[1]]);
                    if target > 2 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("RemoveObject target {target} out of 0..=2 range"),
                        );
                    }
                }
                19 => {
                    check_operand(25, i16::from(ops[0]), false, violations);
                    check_operand(25, i16::from(ops[1]), false, violations);
                    check_operand(25, i16::from(ops[2]), false, violations);
                }
                22 => {
                    let mode = word_i16(ops, 0);
                    if !(0..=3).contains(&mode) {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("LookTowards invalid mode {mode} (must be 0..=3)"),
                        );
                    }
                }
                23 => {
                    let sound_id = u16::from_le_bytes([ops[0], ops[1]]);
                    if sound_id != 0 && !model.fwavs.contains(&sound_id) {
                        add_err(
                            violations,
                            SafetyCategory::MissingSound,
                            idx,
                            format!("PlaySound references missing FWAV #{sound_id}"),
                        );
                    }
                }
                24 => {
                    if (ops[1] as i8) < 0 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("OldRelationship negative column {}", ops[1] as i8),
                        );
                    }
                    if ops[3] > 3 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!(
                                "OldRelationship invalid direction {} (must be 0..=3)",
                                ops[3]
                            ),
                        );
                    }
                    if matches!(ops[3], 2 | 3) {
                        check_operand(9, 0, false, violations);
                    }
                    let writes_param = ops[0] == 0;
                    check_operand(9, i16::from(ops[2] as i8), writes_param, violations);
                }
                25 => {
                    let scope = match ops[0] {
                        0 => 7,
                        1 => 9,
                        2 => 25,
                        _ => ops[1],
                    };
                    let amount_idx = word_i16(ops, 2);
                    let category = ops[6];
                    if category > 8 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("AlterBudget category {category} exceeds 8"),
                        );
                    }
                    check_operand(scope, amount_idx, false, violations);
                }
                26 => {
                    if ops[1] > 3 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Relationship invalid direction {} (must be 0..=3)", ops[1]),
                        );
                    }
                    if matches!(ops[1], 2 | 3) {
                        check_operand(25, i16::from(ops[3]), false, violations);
                    }
                    let writes_operand = ops[2] & 4 == 0;
                    check_operand(ops[4], word_i16(ops, 6), writes_operand, violations);
                }
                29 => {
                    if ops[3] & 1 == 0 {
                        let motive = ops[2];
                        if !matches!(motive, 5..=9 | 14..=15) {
                            add_err(
                                violations,
                                SafetyCategory::PotentialTrap,
                                idx,
                                format!("SetMotiveChange invalid motive {motive}"),
                            );
                        }
                        check_operand(ops[0], word_i16(ops, 4), false, violations);
                        check_operand(ops[1], word_i16(ops, 6), false, violations);
                    }
                }
                31 => {
                    let mode = ops[4];
                    let base = mode & 0x7F;
                    if base == 6 {
                        check_operand(9, 0, false, violations);
                    }
                    if base == 9 {
                        check_operand(25, i16::from(ops[6]), false, violations);
                    }
                    if mode & 0x80 != 0 {
                        check_operand(ops[5], i16::from(ops[7]), true, violations);
                    }
                }
                32 => {
                    check_operand(ops[6], word_i16(ops, 4), false, violations);
                }
                33 => {
                    let target = u16::from_le_bytes([ops[4], ops[5]]);
                    let mode = u16::from_le_bytes([ops[6], ops[7]]);
                    if target == 2 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            "FindWorstMotives target 2 always names no person".to_owned(),
                        );
                    }
                    if mode > 2 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("FindWorstMotives invalid mode {mode} (must be 0..=2)"),
                        );
                    }
                }
                34 => {
                    if ops[0] <= 2 {
                        check_operand(ops[1], word_i16(ops, 2), false, violations);
                    }
                }
                35 => {
                    if ops[4] & 0x20 != 0 {
                        check_operand(25, word_i16(ops, 0), false, violations);
                    }
                }
                36 => {
                    // Dialog STR# 301 indices: [0]=btn3, [1]=mode4, [2]=msg, [3]=btn1, [4]=btn2, [6]=title.
                    for &(byte_pos, field) in &[
                        (2usize, "message"),
                        (6, "title"),
                        (3, "button1"),
                        (4, "button2"),
                        (0, "button3"),
                        (1, "mode4_str"),
                    ] {
                        let s_idx = usize::from(ops[byte_pos]);
                        if s_idx != 0 && s_idx > str301_len {
                            add_err(
                                violations,
                                SafetyCategory::OutOfBoundsString,
                                idx,
                                format!(
                                    "Dialog {field} string index {s_idx} out of bounds for STR# 301 (len {str301_len})"
                                ),
                            );
                        }
                    }
                }
                37 => {
                    if ops[0] == 1 {
                        check_operand(ops[1], word_i16(ops, 2), false, violations);
                    }
                }
                41 => {
                    if ops[3] == 7 && ops[2] == 2 {
                        check_operand(25, word_i16(ops, 0) >> 1, false, violations);
                    }
                }
                42 => {
                    let mode = ops[4];
                    if mode == 7 {
                        check_operand(9, 0, false, violations);
                    } else if mode == 8 || mode == 9 {
                        // `create.rs:177` sign-extends `operands[6] as i8`.
                        check_operand(25, i16::from(ops[6] as i8), false, violations);
                    }
                }
                43 => {
                    if word_i16(ops, 0) != 0 {
                        check_operand(9, word_i16(ops, 2), false, violations);
                    }
                    if word_i16(ops, 4) != 0 {
                        check_operand(9, word_i16(ops, 6), false, violations);
                    }
                }
                44 => {
                    let clip_id = word_i16(ops, 0);
                    let flags = ops[5];
                    let can_emit_events =
                        matches!(flags & 0x11, 0x00 | 0x11) && (flags & 0x04 != 0 || clip_id != 0);
                    if flags & 0x20 != 0 {
                        check_operand(25, i16::from(ops[2]), true, violations);
                    } else if can_emit_events {
                        // Even with `events == 0`, foreground clips can emit event >= 100
                        // and call `store_event` into `param[0]` (`animate.rs:185-198`).
                        check_operand(9, 0, true, violations);
                    }
                    if flags & 0x04 != 0 {
                        check_operand(9, clip_id, false, violations);
                    }
                }
                45 => {
                    let slot = usize::from(u16::from_le_bytes([ops[0], ops[1]]));
                    let source = u16::from_le_bytes([ops[2], ops[3]]);
                    if source == 0 {
                        check_operand(9, word_i16(ops, 0), false, violations);
                    } else if source == 1 && slot >= total_slots {
                        add_err(
                            violations,
                            SafetyCategory::OutOfBoundsSlot,
                            idx,
                            format!("RouteTo slot {slot} out of bounds (SLOT count {total_slots})"),
                        );
                    } else if source > 2 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("RouteTo invalid source {source} (must be 0..=2)"),
                        );
                    }
                }
                46 => {
                    let slot = usize::from(u16::from_le_bytes([ops[0], ops[1]]));
                    let mode = u16::from_le_bytes([ops[2], ops[3]]);
                    if mode == 0 {
                        check_operand(9, word_i16(ops, 0), false, violations);
                    } else if mode == 3 && slot >= total_slots {
                        add_err(
                            violations,
                            SafetyCategory::OutOfBoundsSlot,
                            idx,
                            format!("Snap slot {slot} out of bounds (SLOT count {total_slots})"),
                        );
                    } else if mode > 4 {
                        add_err(
                            violations,
                            SafetyCategory::PotentialTrap,
                            idx,
                            format!("Snap invalid mode {mode} (must be 0..=4)"),
                        );
                    }
                }
                47 if word_i16(ops, 0) == 1 => {
                    check_operand(9, word_i16(ops, 4), false, violations);
                }
                _ => {}
            }
        } else if (4096..=8191).contains(&ins.opcode) {
            // Private subroutine call: must exist in this object with valid arity.
            match model.behaviors.get(&ins.opcode) {
                None => add_err(
                    violations,
                    SafetyCategory::MissingSubroutine,
                    idx,
                    format!("calls missing private BHAV #{}", ins.opcode),
                ),
                Some((callee_name, callee)) => {
                    let callee_args = bhav_param_limit(callee);
                    let pass_temps = *ops == [0xFF; 8];
                    if pass_temps {
                        if callee_args > 8 {
                            add_err(
                                violations,
                                SafetyCategory::ArityMismatch,
                                idx,
                                format!(
                                    "calls private BHAV #{} ('{callee_name}') requiring {callee_args} args via 8-temp convention",
                                    ins.opcode
                                ),
                            );
                        }
                    } else if callee_args > 4 {
                        // Extended inline calls read `callee_args * 2` bytes across this
                        // instruction's 8 operand bytes plus 12 bytes per following record
                        // (`sims-vm/src/interpreter.rs:1548`).
                        let avail_bytes = 8usize.saturating_add((n - 1 - idx).saturating_mul(12));
                        if avail_bytes < callee_args * 2 {
                            add_err(
                                violations,
                                SafetyCategory::ArityMismatch,
                                idx,
                                format!(
                                    "calls private BHAV #{} ('{callee_name}') requiring {callee_args} inline args ({} bytes), but only {avail_bytes} bytes remain in BHAV",
                                    ins.opcode,
                                    callee_args * 2
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
}
