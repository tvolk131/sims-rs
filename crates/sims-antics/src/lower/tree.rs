//! Lowering of one tree.

use super::*;

pub(super) fn lower_tree(
    tree: &TreeDecl,
    symbols: &ModuleSymbols,
    module_trees: &BTreeSet<u16>,
    sibling_calls: &mut Vec<SiblingCall>,
) -> Result<BhavChunk> {
    let (max_allowed_args, max_allowed_locals) =
        format_limits(tree.header.format).ok_or_else(|| {
            Error::at(
                tree.span,
                format!(
                    "unsupported BHAV format {:#06x} (supported: 0x8000, 0x8001, 0x8002)",
                    tree.header.format
                ),
            )
        })?;

    let usage = scan_tree_usage(&tree.body);
    if usage.has_raw_ops && usage.uses_idle {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' mixes raw 'op' instructions with high-level 'idle()'; \
                 raw operands may alias locals/params — use explicit 'sleep(param[N])' instead",
                tree.label
            ),
        ));
    }

    // Deterministically assign named `let`/`local` variables after any explicit `local[N]` and
    // the header's `min_locals`.
    let mut named_locals = BTreeMap::new();
    let min_locals = usize::from(tree.header.min_locals);
    if min_locals > max_allowed_locals {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' asks for min_locals {min_locals}, exceeding format {:#06x}'s limit of \
                 {max_allowed_locals}",
                tree.label, tree.header.format
            ),
        ));
    }
    let mut next_local = usage
        .explicit_locals
        .last()
        .map_or(0, |m| m + 1)
        .max(min_locals);
    for (span, name) in &usage.let_decls {
        if named_locals.contains_key(name) {
            return Err(Error::at(
                *span,
                format!("duplicate local variable '{name}' in tree '{}'", tree.label),
            ));
        }
        if next_local >= max_allowed_locals {
            return Err(Error::at(
                *span,
                format!(
                    "local variable '{name}' (slot {next_local}) exceeds format {:#06x}'s \
                     limit of {max_allowed_locals} locals",
                    tree.header.format
                ),
            ));
        }
        named_locals.insert(name.clone(), next_local as u8);
        next_local += 1;
    }

    let min_locals_needed = next_local;
    // `packed: true` packs only the slots numbered just above, after `floor`.
    let packable: Vec<usize> = named_locals.values().map(|&s| usize::from(s)).collect();
    let floor = usage
        .explicit_locals
        .last()
        .map_or(0, |m| m + 1)
        .max(min_locals);
    let idle_scratch_local = if usage.uses_idle && usage.uses_param0 {
        let scratch = min_locals_needed;
        if scratch >= max_allowed_locals {
            return Err(Error::at(
                tree.span,
                format!(
                    "tree '{}' uses both param[0] and idle(), requiring a scratch local[{scratch}] \
                     which exceeds format {:#06x}'s limit of {max_allowed_locals} locals",
                    tree.label, tree.header.format
                ),
            ));
        }
        Some(scratch)
    } else {
        None
    };

    let rewrites = tree.header.share_tails
        || tree.header.node_order.is_some()
        || !tree.header.dead_nodes.is_empty();
    // A tree that leaves out its final node may not let a call read inline arguments from it.
    let checks_calls = rewrites
        || tree.header.dead_false_error
        || tree.header.loop_draws_break
        || tree.header.no_trailing_return;
    let mut builder = TreeBuilder::new(
        symbols,
        named_locals,
        min_locals_needed,
        idle_scratch_local,
        max_allowed_args,
        max_allowed_locals,
        usage.is_verbatim_explicit,
    );
    builder.wide = tree.header.share_tails;
    builder.dead_false_error = tree.header.dead_false_error;
    builder.loop_draws_break = tree.header.loop_draws_break;
    // `no_trailing_return`: the body's final `return true;` builds no node, and nothing may
    // reach where it stood. The rest of the body falls off its end into a sentinel, which no
    // node may name.
    let (body, fall_off) = if tree.header.no_trailing_return {
        let head = trailing_return_head(tree)?;
        (head, PendingTarget::Sentinel(builder.alloc_sentinel()))
    } else {
        (&tree.body[..], PendingTarget::Resolved(TARGET_TRUE))
    };
    let entry = builder.lower_block(body, fall_off.clone())?;
    if let PendingTarget::Sentinel(sid) = fall_off
        && slice_uses_sentinel(&builder.nodes, &entry, sid)
    {
        let why = if builder.nodes.is_empty() {
            "its body builds no node but the final 'return true;', which it leaves out"
        } else {
            "its body can run on into the final 'return true;', whose node it leaves out: end \
             every path with its own return or branch"
        };
        return Err(Error::at(
            tree.span,
            format!("tree '{}' has 'no_trailing_return', but {why}", tree.label),
        ));
    }

    // If a high-level tree consisted solely of `return true/false/error`, emit a
    // clean 1-node no-op comparison (`0 == 0`) that immediately returns that value.
    // An explicitly empty tree `{}` stays at 0 instructions for lossless lifting.
    if builder.nodes.is_empty() && !tree.body.is_empty() {
        let ret_code = match entry {
            PendingTarget::Resolved(b) => b,
            _ => TARGET_TRUE,
        };
        builder.emit_return_node(tree.span, PendingTarget::Resolved(ret_code))?;
    }

    let count = builder.nodes.len();
    if tree.header.no_trailing_return {
        check_no_trailing_target(tree, &builder, count)?;
    }
    if checks_calls {
        check_inline_calls(tree, &builder, module_trees, sibling_calls)?;
    }
    let instructions = if rewrites {
        rewrite_nodes(tree, &builder)?
    } else {
        let mut instructions = Vec::with_capacity(count);
        for node in &builder.nodes {
            let on_true = builder.resolve_target(&node.on_true, count)?;
            let on_false = builder.resolve_target(&node.on_false, count)?;
            instructions.push(Instruction {
                opcode: node.opcode,
                on_true,
                on_false,
                operands: node.operands,
            });
        }
        instructions
    };

    // Verbatim explicit-branch trees (such as lifted original BHAVs) preserve exact header
    // `args`/`locals` when explicitly declared (including non-standard high-byte local counts
    // or 0x8000 header bytes), while still enforcing bounds for any decoded operand accesses.
    let locals = match tree.header.locals {
        Some(declared) => {
            let eff_declared = usize::from(declared as u8).min(max_allowed_locals);
            if usage.is_verbatim_explicit
                && (builder.max_local_needed == 0 || eff_declared >= builder.max_local_needed)
            {
                declared
            } else {
                if usize::from(declared) > max_allowed_locals {
                    return Err(Error::at(
                        tree.span,
                        format!(
                            "tree '{}' declares {declared} locals, exceeding format {:#06x}'s \
                             limit of {max_allowed_locals}",
                            tree.label, tree.header.format
                        ),
                    ));
                }
                // A packed tree's declared frame must hold the packed locals, which
                // `pack_tree_locals` checks once they are packed.
                if usize::from(declared) < builder.max_local_needed && !tree.header.packed {
                    return Err(Error::at(
                        tree.span,
                        format!(
                            "tree '{}' declares {declared} locals but requires at least {}",
                            tree.label, builder.max_local_needed
                        ),
                    ));
                }
                declared
            }
        }
        None => builder.max_local_needed as u16,
    };

    let args = match tree.header.args {
        Some(declared) => {
            if tree.header.format == 0x8000
                || (usage.is_verbatim_explicit
                    && (builder.max_param_needed == 0
                        || usize::from(declared).min(max_allowed_args) >= builder.max_param_needed))
            {
                declared
            } else {
                if usize::from(declared) > max_allowed_args {
                    return Err(Error::at(
                        tree.span,
                        format!(
                            "tree '{}' declares {declared} args, exceeding format {:#06x}'s \
                             limit of {max_allowed_args}",
                            tree.label, tree.header.format
                        ),
                    ));
                }
                if usize::from(declared) < builder.max_param_needed {
                    return Err(Error::at(
                        tree.span,
                        format!(
                            "tree '{}' declares {declared} args but requires at least {}",
                            tree.label, builder.max_param_needed
                        ),
                    ));
                }
                declared
            }
        }
        None => {
            if tree.header.format == 0x8000 {
                0
            } else {
                builder.max_param_needed as u8
            }
        }
    };

    let mut chunk = BhavChunk {
        id: tree.id,
        label: tree.label.clone(),
        format: tree.header.format,
        kind: tree.header.kind,
        args,
        locals,
        revision: tree.header.revision,
        instructions,
        trailing: tree.header.trailing.clone(),
    };
    if tree.header.packed {
        pack_tree_locals(
            tree,
            &mut chunk,
            &packable,
            floor,
            builder.max_local_needed,
            checks_calls,
        )?;
    }
    Ok(chunk)
}

/// `packed: true`: the tree's named locals packed by live range ([`crate::analysis::pack_locals`]).
/// A declared `locals: N` stays (it must hold the packed frame, `unpacked` words before
/// packing); otherwise the frame shrinks to what the packed slots need.
fn pack_tree_locals(
    tree: &TreeDecl,
    chunk: &mut BhavChunk,
    packable: &[usize],
    floor: usize,
    unpacked: usize,
    rewrites: bool,
) -> Result<()> {
    if rewrites {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' has 'packed' with 'share_tails', 'node_order', 'dead_nodes', 'dead_false', 'loop_draws' or 'no_trailing_return': pack its locals or keep its nodes, not both",
                tree.label
            ),
        ));
    }
    // Packed over the frame the unpacked locals need, whatever the header declares.
    let declared = chunk.locals;
    chunk.locals = chunk
        .locals
        .max(u16::try_from(unpacked).unwrap_or(u16::MAX));
    let packed = crate::analysis::pack_locals(chunk, packable, floor).map_err(|why| {
        Error::at(
            tree.span,
            format!(
                "tree '{}' has 'packed', but its locals cannot be packed: {why}",
                tree.label
            ),
        )
    })?;
    let needed = packed.as_ref().map_or(chunk.locals, |p| p.locals);
    if let Some(packed) = packed {
        chunk.instructions = packed.instructions;
    }
    chunk.locals = if tree.header.locals.is_some() {
        if declared < needed {
            return Err(Error::at(
                tree.span,
                format!(
                    "tree '{}' declares {declared} locals but requires at least {needed} packed",
                    tree.label
                ),
            ));
        }
        declared
    } else {
        needed
    };
    Ok(())
}
