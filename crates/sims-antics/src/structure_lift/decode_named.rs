//! Decoding of one instruction into its named `.air` form.

use super::*;

pub(super) fn decode_named(
    ins: &Instruction,
    max_args: usize,
    max_locals: usize,
    opts: LiftOptions,
) -> Option<DecodedIns> {
    let opcode = ins.opcode;
    let strict = opts.strict_padding;
    // Strict lifting keeps every operand bit, rejecting bytes `.air` cannot spell. Relaxed
    // lifting first drops the bits the VM ignores, with the same normalization the
    // equivalence checker uses, so the arms below never mask bits themselves.
    let ops = &if strict {
        ins.operands
    } else {
        canonicalize_primitive_operands(opcode, ins.operands)
    };
    match opcode {
        0 => {
            if strict && ops[2..8] != [0; 6] {
                return None;
            }
            let p = word_i16(ops, 0);
            if p < 0 || p as usize >= max_args {
                return None;
            }
            let head = format!("sleep(param[{p}])");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::Sleep { param_index: p },
            ))
        }
        1 => {
            if strict && ops[2..8] != [0; 6] {
                return None;
            }
            let routine = word_u16(ops, 0);
            let expr = format!("generic_call({routine})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::GenericCall { routine },
            ))
        }
        2 => {
            if strict && ops[4] != 0 {
                return None;
            }
            let lhs_idx = word_i16(ops, 0);
            let rhs_idx = word_i16(ops, 2);
            let op = ops[5];
            let lhs_scope = ops[6];
            let rhs_scope = ops[7];
            let lhs = format_operand(lhs_scope, lhs_idx, max_args, max_locals)?;
            let rhs = format_operand(rhs_scope, rhs_idx, max_args, max_locals)?;
            let (lhs_ref, rhs_ref) = (
                operand_ref(lhs_scope, lhs_idx),
                operand_ref(rhs_scope, rhs_idx),
            );
            match op {
                3 | 4 | 5 | 6 | 7 | 9 | 10 | 12 | 13 | 18 | 19 | 20 => {
                    let (sym, assign) = match op {
                        3 => ("+=", AssignOp::Add),
                        4 => ("-=", AssignOp::Sub),
                        5 => (":=", AssignOp::Set),
                        6 => ("*=", AssignOp::Mul),
                        7 => ("/=", AssignOp::Div),
                        9 => ("flag_set", AssignOp::FlagSet),
                        10 => ("flag_clear", AssignOp::FlagClear),
                        12 => ("%=", AssignOp::Mod),
                        13 => ("&=", AssignOp::BitAnd),
                        18 => ("|=", AssignOp::BitOr),
                        19 => ("^=", AssignOp::BitXor),
                        20 => ("sqrt", AssignOp::Sqrt),
                        _ => unreachable!(),
                    };
                    Some(DecodedIns::AlwaysTrue {
                        structured_stmt: format!("{lhs} {sym} {rhs};"),
                        labeled_head: format!("expr({lhs} {sym} {rhs})"),
                        typed: Typed::Assign(lhs_ref, assign, rhs_ref),
                    })
                }
                0 | 1 | 2 | 8 | 11 | 14 | 15 | 16 | 17 => {
                    let (sym, compare) = match op {
                        0 => (">", CompareOp::Gt),
                        1 => ("<", CompareOp::Lt),
                        2 => ("==", CompareOp::Eq),
                        8 => ("flag_test", CompareOp::FlagTest),
                        11 => ("inc_lt", CompareOp::IncLt),
                        14 => (">=", CompareOp::Ge),
                        15 => ("<=", CompareOp::Le),
                        16 => ("!=", CompareOp::Ne),
                        17 => ("dec_gt", CompareOp::DecGt),
                        _ => unreachable!(),
                    };
                    Some(DecodedIns::Branching {
                        cond_text: format!("{lhs} {sym} {rhs}"),
                        stmt_form: None,
                        labeled_head: format!("expr({lhs} {sym} {rhs})"),
                        is_call: false,
                        typed: Typed::Compare(lhs_ref, compare, rhs_ref),
                    })
                }
                _ => None,
            }
        }
        3 => {
            if strict && *ops != [0; 8] {
                return None;
            }
            let expr = "find_best_interaction()".to_owned();
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::FindBestInteraction,
            ))
        }
        4 => {
            if strict && *ops != [0; 8] {
                return None;
            }
            let expr = "grab()".to_owned();
            Some(DecodedIns::branching(expr, PrimitiveCall::Grab))
        }
        5 => {
            if strict && *ops != [0; 8] {
                return None;
            }
            let expr = "drop()".to_owned();
            Some(DecodedIns::branching(expr, PrimitiveCall::Drop))
        }
        6 => {
            if strict && (ops[2] > 1 || ops[3..8] != [0; 5]) {
                return None;
            }
            let index = ops[0];
            let scope = ops[1];
            let remove = ops[2] & 1 != 0;
            let head = if remove {
                format!("change_suit(index: {index}, scope: {scope}, remove: true)")
            } else {
                format!("change_suit(index: {index}, scope: {scope})")
            };
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::ChangeSuit {
                    index,
                    scope,
                    remove,
                },
            ))
        }
        7 => {
            if strict && ops[4..8] != [0; 4] {
                return None;
            }
            let target = word_u16(ops, 0);
            let mode = word_u16(ops, 2);
            let head = format!("refresh(target: {target}, mode: {mode})");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::Refresh { target, mode },
            ))
        }
        8 => {
            let dst_idx = word_i16(ops, 0);
            let dst_scope = word_u16(ops, 2);
            let rng_idx = word_i16(ops, 4);
            let rng_scope = word_u16(ops, 6);
            if dst_scope > 255 || rng_scope > 255 {
                return None;
            }
            let dst = format_operand(dst_scope as u8, dst_idx, max_args, max_locals)?;
            let rng = format_operand(rng_scope as u8, rng_idx, max_args, max_locals)?;
            let expr = format!("random({dst}, {rng})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Random {
                    dst: operand_ref(dst_scope as u8, dst_idx),
                    range: operand_ref(rng_scope as u8, rng_idx),
                },
            ))
        }
        9 => {
            if strict && ops[2..8] != [0; 6] {
                return None;
            }
            let expr = format!("burn(mode: {}, flags: {})", ops[0], ops[1]);
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Burn {
                    mode: ops[0],
                    flags: ops[1],
                },
            ))
        }
        10 => {
            if strict && ops[1..8] != [0; 7] {
                return None;
            }
            let expr = format!("tutorial({})", ops[0]);
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Tutorial { mode: ops[0] },
            ))
        }
        11 => {
            let temp = word_i16(ops, 0);
            if !(0..=7).contains(&temp) {
                return None;
            }
            if strict && ops[6..8] != [0; 2] {
                return None;
            }
            let flags = ops[2];
            let (head, from) = if flags & 1 != 0 {
                let from = format_operand(ops[3], word_i16(ops, 4), max_args, max_locals)?;
                let from_ref = operand_ref(ops[3], word_i16(ops, 4));
                let head = if flags == 1 {
                    format!("get_distance_to(temp[{temp}], from: {from})")
                } else {
                    format!("get_distance_to(temp[{temp}], flags: {flags}, from: {from})")
                };
                (head, Some(from_ref))
            } else {
                if strict && ops[3..6] != [0; 3] {
                    return None;
                }
                let head = if flags == 0 {
                    format!("get_distance_to(temp[{temp}])")
                } else {
                    format!("get_distance_to(temp[{temp}], flags: {flags})")
                };
                (head, None)
            };
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::GetDistanceTo {
                    temp: temp as u8,
                    flags,
                    from,
                },
            ))
        }
        12 => {
            let dst_scope = word_u16(ops, 2);
            if dst_scope > 255 {
                return None;
            }
            let dst = format_operand(dst_scope as u8, word_i16(ops, 0), max_args, max_locals)?;
            let dst_ref = operand_ref(dst_scope as u8, word_i16(ops, 0));
            let flags = ops[4];
            let (head, from) = if flags & 1 != 0 {
                let from = format_operand(ops[5], word_i16(ops, 6), max_args, max_locals)?;
                let from_ref = operand_ref(ops[5], word_i16(ops, 6));
                let head = if flags == 1 {
                    format!("get_direction_to({dst}, from: {from})")
                } else {
                    format!("get_direction_to({dst}, flags: {flags}, from: {from})")
                };
                (head, Some(from_ref))
            } else {
                if strict && ops[5..8] != [0; 3] {
                    return None;
                }
                let head = if flags == 0 {
                    format!("get_direction_to({dst})")
                } else {
                    format!("get_direction_to({dst}, flags: {flags})")
                };
                (head, None)
            };
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::GetDirectionTo {
                    dst: dst_ref,
                    flags,
                    from,
                },
            ))
        }
        13 => {
            if strict && ops[5..8] != [0; 3] {
                return None;
            }
            let menu = ops[0];
            let object_slot = ops[1];
            let priority = ops[2];
            let flags = ops[3];
            let icon = ops[4];
            if flags & 2 != 0 {
                if usize::from(object_slot) >= max_locals {
                    return None;
                }
            } else if usize::from(object_slot) >= max_args {
                return None;
            }
            if flags & 1 != 0 && usize::from(icon) >= max_locals {
                return None;
            }
            let mut expr = format!(
                "push_interaction(menu: {menu}, object: {object_slot}, priority: {priority}, flags: {flags}"
            );
            if icon != 0 {
                let _ = write!(expr, ", icon: {icon}");
            }
            expr.push(')');
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::PushInteraction {
                    menu,
                    object_slot: LocalRef::Index(object_slot),
                    priority,
                    flags,
                    icon_local: LocalRef::Index(icon),
                },
            ))
        }
        14 => {
            if strict && ops[7] != 0 {
                return None;
            }
            let func = word_u16(ops, 0);
            let flags = ops[6];
            let (expr, origin) = if flags & 8 != 0 {
                let origin_scope = word_u16(ops, 4);
                if origin_scope > 255 {
                    return None;
                }
                let origin =
                    format_operand(origin_scope as u8, word_i16(ops, 2), max_args, max_locals)?;
                (
                    format!("find_best_object({func}, flags: {flags}, origin: {origin})"),
                    Some(operand_ref(origin_scope as u8, word_i16(ops, 2))),
                )
            } else {
                if strict && ops[2..6] != [0; 4] {
                    return None;
                }
                (format!("find_best_object({func}, flags: {flags})"), None)
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::FindBestObject {
                    function: func,
                    flags,
                    origin,
                },
            ))
        }
        15 => {
            if strict && ops[4..8] != [0; 4] {
                return None;
            }
            let scope = word_i16(ops, 2);
            let index = word_i16(ops, 0);
            let (head, prim) = if (0..=255).contains(&scope) {
                let cond = format_operand(scope as u8, index, max_args, max_locals)?;
                (
                    format!("breakpoint({cond})"),
                    PrimitiveCall::Breakpoint {
                        cond: operand_ref(scope as u8, index),
                    },
                )
            } else {
                // The VM rejects the scope word before reading (`debug.rs`).
                (
                    format!(
                        "breakpoint(invalid_scope: {:#06x}, index: {index})",
                        scope as u16
                    ),
                    PrimitiveCall::BreakpointInvalidScope {
                        scope: scope as u16,
                        index,
                    },
                )
            };
            Some(DecodedIns::always_true(head, prim))
        }
        16 => {
            if strict && ops[3..8] != [0; 5] {
                return None;
            }
            let mode = ops[0];
            let flags = ops[2];
            let local = ops[1];
            if flags & 1 != 0 && usize::from(local) >= max_locals {
                return None;
            }
            let mut expr = format!("find_location(mode: {mode}, flags: {flags}");
            if local != 0 {
                let _ = write!(expr, ", local: {local}");
            }
            expr.push(')');
            let prim = PrimitiveCall::FindLocation {
                mode,
                local: LocalRef::Index(local),
                flags,
            };
            if mode == 1 {
                Some(DecodedIns::always_true(expr, prim))
            } else {
                Some(DecodedIns::branching(expr, prim))
            }
        }
        17 => {
            let p = word_i16(ops, 0);
            if p < 0 || p as usize >= max_args {
                return None;
            }
            if strict && ops[4..8] != [0; 4] {
                return None;
            }
            let allow_push = word_u16(ops, 2);
            let expr = format!("idle_for_input(param[{p}], {allow_push})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::IdleForInput {
                    param_index: p,
                    allow_push,
                },
            ))
        }
        18 => {
            if strict && ops[3..8] != [0; 5] {
                return None;
            }
            let target = word_u16(ops, 0);
            if target > 2 {
                return None;
            }
            let flags = ops[2];
            let expr = format!("remove_object({target}, flags: {flags})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::RemoveObject { target, flags },
            ))
        }
        19 => {
            if strict && ops[4..8] != [0; 4] {
                return None;
            }
            let skin = ops[0];
            let age = ops[1];
            let sex = ops[2];
            let species = ops[3];
            if usize::from(skin) >= max_locals
                || usize::from(age) >= max_locals
                || usize::from(sex) >= max_locals
            {
                return None;
            }
            let expr = format!(
                "make_new_character(skin: {skin}, age: {age}, sex: {sex}, species: {species})"
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::MakeNewCharacter {
                    skin: LocalRef::Index(skin),
                    age: LocalRef::Index(age),
                    sex: LocalRef::Index(sex),
                    species,
                },
            ))
        }
        20 => {
            if strict && (ops[2] > 1 || ops[3..8] != [0; 5]) {
                return None;
            }
            let func = word_u16(ops, 0);
            let change_icon = ops[2] & 1 != 0;
            let expr = format!("run_functional_tree({func}, change_icon: {change_icon})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::RunFunctionalTree {
                    function: func,
                    change_icon,
                },
            ))
        }
        21 => {
            if strict && ops[4..8] != [0; 4] {
                return None;
            }
            let table = word_u16(ops, 0);
            let index = word_u16(ops, 2);
            let head = format!("show_string(table: {table}, index: {index})");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::ShowString { table, index },
            ))
        }
        22 => {
            if strict && ops[2..8] != [0; 6] {
                return None;
            }
            let mode = word_i16(ops, 0);
            let expr = format!("look_towards({mode})");
            let prim = PrimitiveCall::LookTowards { mode };
            if mode == 0 {
                Some(DecodedIns::always_true(expr, prim))
            } else {
                Some(DecodedIns::branching(expr, prim))
            }
        }
        23 => {
            if strict && (ops[2..4] != [0; 2] || ops[5..8] != [0; 3]) {
                return None;
            }
            let sound_id = word_u16(ops, 0);
            let head = match ops[4] {
                0 => format!("play_sound({sound_id})"),
                2 => format!("play_sound({sound_id}, stack_obj)"),
                f => format!("play_sound({sound_id}, flags: {f})"),
            };
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::PlaySound {
                    sound_id,
                    flags: ops[4],
                },
            ))
        }
        24 => {
            if strict && (ops[0] > 1 || ops[5..8] != [0; 3]) {
                return None;
            }
            let write = ops[0] != 0;
            let col = ops[1];
            let param = ops[2] as i8;
            let dir = ops[3];
            let flags = ops[4];
            if param < 0 || (param as usize) >= max_args {
                return None;
            }
            if matches!(dir, 2 | 3) && max_args == 0 {
                return None;
            }
            let expr = format!(
                "old_relationship(write: {write}, column: {col}, param: {param}, dir: {dir}, flags: {flags})"
            );
            let prim = PrimitiveCall::OldRelationship {
                write,
                column: col,
                param,
                direction: dir,
                flags,
            };
            if flags & 1 == 0 {
                Some(DecodedIns::always_true(expr, prim))
            } else {
                Some(DecodedIns::branching(expr, prim))
            }
        }
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            let expected_sel = match scope {
                7 => 0u8,
                9 => 1u8,
                25 => 2u8,
                _ => 3u8,
            };
            if strict
                && (ops[0] != expected_sel
                    || ops[1] != scope
                    || ops[4] > 3
                    || ops[5] != 0
                    || ops[7] != 0)
            {
                return None;
            }
            let idx = word_i16(ops, 2);
            let flags = ops[4] & 3;
            let category = ops[6];
            if category > 8 {
                return None;
            }
            let amount = format_operand(scope, idx, max_args, max_locals)?;
            let expr = format!("alter_budget({amount}, category: {category}, flags: {flags})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::AlterBudget {
                    amount: operand_ref(scope, idx),
                    category,
                    flags,
                },
            ))
        }
        26 => {
            if strict && ops[5] != 0 {
                return None;
            }
            let col = ops[0];
            let dir = ops[1];
            let flags = ops[2];
            let local = ops[3];
            if matches!(dir, 2 | 3) && usize::from(local) >= max_locals {
                return None;
            }
            let value = format_operand(ops[4], word_i16(ops, 6), max_args, max_locals)?;
            let mut expr =
                format!("relationship(column: {col}, dir: {dir}, flags: {flags}, value: {value}");
            if local != 0 {
                let _ = write!(expr, ", local: {local}");
            }
            expr.push(')');
            let prim = PrimitiveCall::Relationship {
                column: col,
                direction: dir,
                flags,
                local: LocalRef::Index(local),
                value: operand_ref(ops[4], word_i16(ops, 6)),
            };
            if flags & 1 == 0 {
                Some(DecodedIns::always_true(expr, prim))
            } else {
                Some(DecodedIns::branching(expr, prim))
            }
        }
        27 => {
            if strict && (ops[0] != 0 || ops[1] != 0 || ops[4] != 0 || ops[5] != 0 || ops[7] != 0) {
                return None;
            }
            let location = ops[2] as i8;
            let facing = ops[3];
            let options = ops[6];
            let expr = format!(
                "go_to_relative(location: {location}, facing: {facing}, options: {options})"
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::GoToRelative {
                    location,
                    facing,
                    options,
                },
            ))
        }
        28 => {
            if strict && (ops[2] > 1 || ops[3] != 0 || ops[6] != 0 || ops[7] != 0) {
                return None;
            }
            let table = word_u16(ops, 0);
            let global = ops[2] & 1 != 0;
            let index = ops[4];
            let mode = ops[5];
            let expr = if global {
                format!(
                    "run_tree_by_name(table: {table}, index: {index}, mode: {mode}, global: true)"
                )
            } else {
                format!("run_tree_by_name(table: {table}, index: {index}, mode: {mode})")
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::RunTreeByName {
                    table,
                    index,
                    mode,
                    global,
                },
            ))
        }
        29 => {
            if ops[3] & 1 != 0 {
                if strict && *ops != [0, 0, 0, 1, 0, 0, 0, 0] {
                    return None;
                }
                let head = "clear_motive_changes()".to_owned();
                Some(DecodedIns::always_true(
                    head,
                    PrimitiveCall::ClearMotiveChanges,
                ))
            } else {
                if strict && ops[3] != 0 {
                    return None;
                }
                let motive = ops[2];
                if !matches!(motive, 5..=9 | 14..=15) {
                    return None;
                }
                let delta = format_operand(ops[0], word_i16(ops, 4), max_args, max_locals)?;
                let stop = format_operand(ops[1], word_i16(ops, 6), max_args, max_locals)?;
                let head = format!("set_motive_change({motive}, {delta}, {stop})");
                Some(DecodedIns::always_true(
                    head,
                    PrimitiveCall::SetMotiveChange {
                        motive,
                        delta_per_hour: operand_ref(ops[0], word_i16(ops, 4)),
                        stop_at: operand_ref(ops[1], word_i16(ops, 6)),
                    },
                ))
            }
        }
        30 => {
            if strict && *ops != [0; 8] {
                return None;
            }
            let expr = "gosub_found_action()".to_owned();
            Some(DecodedIns::branching(expr, PrimitiveCall::GosubFoundAction))
        }
        31 => {
            let guid = u32::from_le_bytes([ops[0], ops[1], ops[2], ops[3]]);
            let mode = ops[4];
            let base_mode = mode & 0x7F;
            let has_dest = mode & 0x80 != 0;
            let dest_scope = ops[5];
            let local_byte = ops[6];
            let dest_idx = ops[7];
            if base_mode == 6 && max_args == 0 {
                return None;
            }
            if base_mode == 9 && usize::from(local_byte) >= max_locals {
                return None;
            }
            if strict && !has_dest && (dest_scope != 0 || dest_idx != 0) {
                return None;
            }
            let mut expr = format!("set_to_next({base_mode}, guid: {guid:#010x}");
            let mut dest = None;
            if has_dest {
                if dest_scope == 7 {
                    return None;
                }
                let dest_str =
                    format_operand(dest_scope, i16::from(dest_idx), max_args, max_locals)?;
                let _ = write!(expr, ", dest: {dest_str}");
                dest = Some(operand_ref(dest_scope, i16::from(dest_idx)));
            }
            if local_byte != 0 {
                let _ = write!(expr, ", local: {local_byte}");
            }
            expr.push(')');
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::SetToNext {
                    mode: base_mode,
                    guid,
                    dest,
                    local: LocalRef::Index(local_byte),
                },
            ))
        }
        32 => {
            if strict && ops[7] != 0 {
                return None;
            }
            let guid = u32::from_le_bytes([ops[0], ops[1], ops[2], ops[3]]);
            let object = format_operand(ops[6], word_i16(ops, 4), max_args, max_locals)?;
            let expr = format!("test_object_type({guid:#010x}, {object})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::TestObjectType {
                    guid,
                    object: operand_ref(ops[6], word_i16(ops, 4)),
                },
            ))
        }
        33 => {
            if strict && ops[0..4] != [0; 4] {
                return None;
            }
            let target = word_u16(ops, 4);
            let mode = word_u16(ops, 6);
            let head = format!("find_worst_motives(target: {target}, mode: {mode})");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::FindWorstMotives { target, mode },
            ))
        }
        34 => {
            if strict && ops[5..8] != [0; 3] {
                return None;
            }
            let mode = ops[0];
            let (head, prim) = if mode <= 2 {
                let flags = ops[4];
                let target = format_operand(ops[1], word_i16(ops, 2), max_args, max_locals)?;
                (
                    format!("ui_effect(mode: {mode}, target: {target}, flags: {flags})"),
                    PrimitiveCall::UiEffect {
                        mode,
                        target: Some(operand_ref(ops[1], word_i16(ops, 2))),
                        flags,
                    },
                )
            } else {
                if strict && ops[1..5] != [0; 4] {
                    return None;
                }
                (
                    format!("ui_effect(mode: {mode})"),
                    PrimitiveCall::UiEffect {
                        mode,
                        target: None,
                        flags: 0,
                    },
                )
            };
            Some(DecodedIns::always_true(head, prim))
        }
        35 => {
            if strict && ops[6..8] != [0; 2] {
                return None;
            }
            let duration = word_i16(ops, 0);
            let kind = ops[2];
            let size = ops[3];
            let flags = ops[4];
            let str_index = ops[5];
            if flags & 0x20 != 0 && (duration < 0 || duration as usize >= max_locals) {
                return None;
            }
            let head = format!(
                "special_effect(duration: {duration}, kind: {kind}, size: {size}, flags: {flags}, str_index: {str_index})"
            );
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::SpecialEffect {
                    duration,
                    kind,
                    size,
                    flags,
                    str_index,
                },
            ))
        }
        36 => {
            // The whole byte: the VM shows kind `& 0x7F`, but the dialog record copies
            // every operand byte (`dialog.rs`), so bit 7 is kept and spelled.
            let kind = ops[5];
            let expr = format!(
                "dialog(kind: {kind}, message: {}, title: {}, button1: {}, button2: {}, button3: {}, mode4_str: {}, flags: {})",
                ops[2], ops[6], ops[3], ops[4], ops[0], ops[1], ops[7]
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Dialog {
                    kind,
                    message: StringRef::Index(ops[2]),
                    title: StringRef::Index(ops[6]),
                    button1: StringRef::Index(ops[3]),
                    button2: StringRef::Index(ops[4]),
                    button3: StringRef::Index(ops[0]),
                    mode4_str: StringRef::Index(ops[1]),
                    flags: ops[7],
                },
            ))
        }
        37 => {
            let (expr, person) = if ops[0] == 1 {
                if strict && ops[4..8] != [0; 4] {
                    return None;
                }
                let person = format_operand(ops[1], word_i16(ops, 2), max_args, max_locals)?;
                (
                    format!("test_sim_interacting_with({person})"),
                    Some(operand_ref(ops[1], word_i16(ops, 2))),
                )
            } else {
                if strict && *ops != [0; 8] {
                    return None;
                }
                ("test_sim_interacting_with()".to_owned(), None)
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::TestSimInteractingWith { person },
            ))
        }
        41 => {
            let w0 = word_i16(ops, 0);
            let use_stack = ops[0] & 1 != 0;
            let local_val = w0 >> 1;
            let index = ops[2];
            let kind = ops[3];
            let duration = word_i16(ops, 4);
            let options = word_u16(ops, 6);
            let local_byte = if kind == 7 && index == 2 {
                if !(0..=255).contains(&local_val) || (local_val as usize) >= max_locals {
                    return None;
                }
                local_val as u8
            } else {
                if strict && local_val != 0 {
                    return None;
                }
                0
            };
            let mut head = format!(
                "set_headline(kind: {kind}, index: {index}, duration: {duration}, options: {options}"
            );
            if use_stack {
                head.push_str(", stack_obj: true");
            }
            if local_byte != 0 {
                let _ = write!(head, ", local: {local_byte}");
            }
            head.push(')');
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::SetHeadline {
                    use_stack_object: use_stack,
                    local: LocalRef::Index(local_byte),
                    index,
                    kind,
                    duration,
                    options,
                },
            ))
        }
        42 => {
            if strict && ops[7] != 0 {
                return None;
            }
            let guid = u32::from_le_bytes([ops[0], ops[1], ops[2], ops[3]]);
            let mode = ops[4];
            let flags = ops[5];
            let local = ops[6];
            if mode == 7 && max_args == 0 {
                return None;
            }
            if (mode == 8 || mode == 9) && ((local as i8) < 0 || usize::from(local) >= max_locals) {
                return None;
            }
            let expr = format!(
                "create_object({guid:#010x}, mode: {mode}, flags: {flags}, local: {local})"
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::CreateObject {
                    guid,
                    mode,
                    flags,
                    local: LocalRef::Index(local),
                },
            ))
        }
        43 => {
            let sk = word_i16(ops, 0);
            let sv = word_i16(ops, 2);
            let dk = word_i16(ops, 4);
            let dv = word_i16(ops, 6);
            if strict && ((sk != 0 && sk != 1) || (dk != 0 && dk != 1)) {
                return None;
            }
            if sk != 0 && (sv < 0 || sv as usize >= max_args) {
                return None;
            }
            if dk != 0 && (dv < 0 || dv as usize >= max_args) {
                return None;
            }
            let (src, src_spec) = if sk == 0 {
                (sv.to_string(), SlotSpec::Literal(sv))
            } else {
                (format!("param[{sv}]"), SlotSpec::Param(sv))
            };
            let (dst, dst_spec) = if dk == 0 {
                (dv.to_string(), SlotSpec::Literal(dv))
            } else {
                (format!("param[{dv}]"), SlotSpec::Param(dv))
            };
            let expr = format!("drop_onto({src}, {dst})");
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::DropOnto {
                    src: src_spec,
                    dst: dst_spec,
                },
            ))
        }
        44 => {
            if strict && (ops[3] != 0 || ops[7] != 0) {
                return None;
            }
            let clip = word_u16(ops, 0);
            let local = ops[2];
            let table = ops[4];
            let flags = ops[5];
            let events = ops[6] as i8;
            if flags & 0x20 != 0 && usize::from(local) >= max_locals {
                return None;
            }
            if flags & 0x20 == 0
                && events != 0
                && matches!(flags & 0x11, 0x00 | 0x11)
                && max_args == 0
            {
                return None;
            }
            if flags & 0x04 != 0 && ((clip as i16) < 0 || (clip as i16) as usize >= max_args) {
                return None;
            }
            let expr = format!(
                "animate(clip: {clip}, table: {table}, flags: {flags}, events: {events}, local: {local})"
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Animate {
                    clip_id: clip,
                    table,
                    flags,
                    events,
                    local_index: LocalRef::Index(local),
                },
            ))
        }
        45 => {
            let slot = word_u16(ops, 0);
            let source = word_u16(ops, 2);
            if source > 2 {
                return None;
            }
            if source == 0 && ((slot as i16) < 0 || (slot as i16) as usize >= max_args) {
                return None;
            }
            if strict && ops[5..8] != [0; 3] {
                return None;
            }
            let flags = ops[4];
            let expr = if source == 1 {
                format!("route_to(slot: {slot}, flags: {flags})")
            } else {
                format!("route_to(slot: {slot}, source: {source}, flags: {flags})")
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::RouteTo {
                    slot,
                    source,
                    flags,
                },
            ))
        }
        46 => {
            let slot = word_u16(ops, 0);
            let mode = word_u16(ops, 2);
            if mode > 4 {
                return None;
            }
            if mode == 0 && ((slot as i16) < 0 || (slot as i16) as usize >= max_args) {
                return None;
            }
            if strict && ops[5..8] != [0; 3] {
                return None;
            }
            let flags = ops[4];
            let expr = if mode == 3 {
                format!("snap({slot}, {flags})")
            } else {
                format!("snap(slot: {slot}, mode: {mode}, flags: {flags})")
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Snap { slot, mode, flags },
            ))
        }
        47 => {
            if strict && ops[6..8] != [0; 2] {
                return None;
            }
            let mode = word_i16(ops, 0);
            let moves_raw = word_i16(ops, 2);
            if strict && moves_raw != 0 && moves_raw != 1 {
                return None;
            }
            let moves = moves_raw != 0;
            let (expr, slot_param) = if mode == 1 {
                let p = word_i16(ops, 4);
                if p < 0 || p as usize >= max_args {
                    return None;
                }
                (
                    format!("reach(mode: {mode}, moves: {moves}, param: {p})"),
                    p,
                )
            } else {
                if strict && ops[4..6] != [0; 2] {
                    return None;
                }
                (format!("reach(mode: {mode}, moves: {moves})"), 0)
            };
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::Reach {
                    mode,
                    moves,
                    slot_param,
                },
            ))
        }
        48 => {
            let raw_target = word_u16(ops, 0);
            if strict && (raw_target > 1 || ops[2..8] != [0; 6]) {
                return None;
            }
            let use_stack = raw_target != 0;
            let head = format!("stop_all_sounds({use_stack})");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::StopAllSounds {
                    use_stack_object: use_stack,
                },
            ))
        }
        49 => {
            if strict && *ops != [0; 8] {
                return None;
            }
            let head = "notify_idle()".to_owned();
            Some(DecodedIns::always_true(head, PrimitiveCall::NotifyIdle))
        }
        50 => {
            if strict && (ops[2] != 0 || ops[3] != 0 || ops[5..8] != [0; 3]) {
                return None;
            }
            let table = word_u16(ops, 0);
            let index = ops[4];
            let head = format!("action_string(table: {table}, index: {index})");
            Some(DecodedIns::always_true(
                head,
                PrimitiveCall::ActionString { table, index },
            ))
        }
        51 => {
            let op = ops[0];
            let kind = ops[1];
            let flags = word_u16(ops, 2);
            let guid = u32::from_le_bytes([ops[4], ops[5], ops[6], ops[7]]);
            let expr = format!(
                "manage_inventory(op: {op}, kind: {kind}, flags: {flags}, guid: {guid:#010x})"
            );
            Some(DecodedIns::branching(
                expr,
                PrimitiveCall::ManageInventory {
                    operation: op,
                    kind,
                    flags,
                    guid,
                },
            ))
        }
        id if id >= 256 => {
            let (expr, typed) = if *ops == [0xFF; 8] {
                (
                    format!("call {id}(temps)"),
                    Typed::Call(id, Vec::new(), true),
                )
            } else {
                let a0 = word_i16(ops, 0);
                let a1 = word_i16(ops, 2);
                let a2 = word_i16(ops, 4);
                let a3 = word_i16(ops, 6);
                (
                    format!("call {id}({a0}, {a1}, {a2}, {a3})"),
                    Typed::Call(id, vec![a0, a1, a2, a3], false),
                )
            };
            Some(DecodedIns::Branching {
                stmt_form: Some(format!("{expr};")),
                labeled_head: expr.clone(),
                cond_text: expr,
                is_call: true,
                typed,
            })
        }
        _ => None,
    }
}
