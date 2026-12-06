//! Sentinel patching, operand encoding, sibling-frame and inline-call checks and node rewrites.

use super::*;

pub(super) fn cond_is_negated(cond: &Condition) -> bool {
    match cond {
        Condition::Not(inner) => !cond_is_negated(inner),
        _ => false,
    }
}

pub(super) fn patch_sentinel_target(
    target: &mut PendingTarget,
    sentinel_id: u32,
    replacement: &PendingTarget,
) {
    if let PendingTarget::Sentinel(id) = target
        && *id == sentinel_id
    {
        *target = replacement.clone();
    }
}

pub(super) fn slice_uses_sentinel(
    nodes: &[PendingNode],
    entry: &PendingTarget,
    sentinel_id: u32,
) -> bool {
    matches!(entry, PendingTarget::Sentinel(id) if *id == sentinel_id)
        || nodes.iter().any(|n| {
            matches!(n.on_true, PendingTarget::Sentinel(id) if id == sentinel_id)
                || matches!(n.on_false, PendingTarget::Sentinel(id) if id == sentinel_id)
        })
}

pub(super) fn encode_expr_operands(lhs: Operand, operator: u8, rhs: Operand) -> [u8; 8] {
    let [l0, l1] = lhs.index.to_le_bytes();
    let [r0, r1] = rhs.index.to_le_bytes();
    [l0, l1, r0, r1, 0, operator, lhs.scope, rhs.scope]
}

pub(super) fn format_limits(format: u16) -> Option<(usize, usize)> {
    // Matches `sims-vm/src/interpreter.rs:1340` (`dimensions`).
    match format {
        0x8000 => Some((4, 0)),
        0x8001 => Some((4, 4)),
        0x8002 => Some((255, 255)),
        _ => None,
    }
}

/// Whether a call from tree `caller` to tree `callee` runs the callee from the caller's own
/// file: the VM looks a tree up in the library its ID range names (global `256..=4095`,
/// private `4096..=8191`, semi-global `8192..`), so only a callee in the caller's own range is
/// the tree of the same `.air` module. Any other callee comes from another file (a global's
/// private callee from whatever object runs it), whatever this module holds.
fn same_library(caller: u16, callee: u16) -> bool {
    let range = |id: u16| match id {
        0..=255 => 0,
        256..=4095 => 1,
        4096..=8191 => 2,
        _ => 3,
    };
    range(caller) == range(callee) && range(callee) != 0
}

/// Refuses an inline call of a rewritten tree to a tree of the module whose frame holds more
/// than four arguments as the VM reads it (`Behavior::frame_dimensions`: format `0x8000` has
/// four, `0x8001` at most four, `0x8002` its header's count, given or inferred from its body).
pub(crate) fn check_sibling_frames(
    calls: &[SiblingCall],
    behaviors: &BTreeMap<u16, BhavChunk>,
) -> Result<()> {
    for call in calls {
        let args = behaviors.get(&call.callee).map_or(0, |b| match b.format {
            0x8000 => 4,
            0x8001 => b.args.min(4),
            _ => b.args,
        });
        if args > 4 {
            return Err(Error::at(
                call.span,
                format!(
                    "tree '{}': node {} calls tree {} with inline arguments, and its frame holds \
                     {args} arguments: it reads those past the fourth from the nodes after the \
                     call, which 'share_tails', 'node_order' and 'dead_nodes' move, \
                     'dead_false' and 'loop_draws' rewrite and 'no_trailing_return' leaves out",
                    call.tree, call.node, call.callee
                ),
            ));
        }
    }
    Ok(())
}

/// An inline call of a rewritten tree to a tree of the same module: its frame is checked once
/// every tree is lowered ([`check_sibling_frames`]).
#[derive(Debug, Clone)]
pub(crate) struct SiblingCall {
    pub(crate) caller: u16,
    pub(crate) tree: String,
    pub(crate) node: usize,
    pub(crate) callee: u16,
    pub(crate) span: Span,
}

/// Checks the inline calls of a tree whose header asks for `share_tails`, a `node_order` or
/// `dead_false: error`. A call with inline arguments (opcode 256 and up, operands other than
/// the `temps` sentinel) to a callee whose frame holds more than four arguments reads the rest
/// from the bytes of the nodes after the call, which merging and renumbering move and
/// `dead_false` rewrites. A tree of this module is checked by the frame it compiles to (pushed
/// to `sibling_calls`); any other callee must be listed in `narrow_callees`.
pub(super) fn check_inline_calls(
    tree: &TreeDecl,
    builder: &TreeBuilder<'_>,
    module_trees: &BTreeSet<u16>,
    sibling_calls: &mut Vec<SiblingCall>,
) -> Result<()> {
    for (i, node) in builder.nodes.iter().enumerate() {
        if node.opcode < 256 || node.operands == [0xFF; 8] {
            continue;
        }
        if module_trees.contains(&node.opcode) && same_library(tree.id, node.opcode) {
            sibling_calls.push(SiblingCall {
                caller: tree.id,
                tree: tree.label.clone(),
                node: i,
                callee: node.opcode,
                span: node.span,
            });
        } else if !tree.header.narrow_callees.contains(&node.opcode) {
            return Err(Error::at(
                node.span,
                format!(
                    "tree '{}': node {i} calls tree {} with inline arguments; a callee whose \
                     frame holds more than four arguments reads the rest from the nodes after the \
                     call, which 'share_tails', 'node_order' and 'dead_nodes' move, \
                     'dead_false' and 'loop_draws' rewrite and 'no_trailing_return' leaves out. \
                     List {} in \
                     'narrow_callees' when its frame holds at most four",
                    tree.label, node.opcode, node.opcode
                ),
            ));
        }
    }
    Ok(())
}

/// The instructions of a tree whose header asks for `share_tails`, a `node_order` or
/// `dead_nodes` ([`crate::node_order`]): the assembled nodes, merged, renumbered, then the dead
/// nodes put back at their numbers.
pub(super) fn rewrite_nodes(
    tree: &TreeDecl,
    builder: &TreeBuilder<'_>,
) -> Result<Vec<Instruction>> {
    let count = builder.nodes.len();
    let mut nodes = Vec::with_capacity(count);
    for node in &builder.nodes {
        nodes.push(WideNode {
            opcode: node.opcode,
            operands: node.operands,
            on_true: builder.resolve_edge(&node.on_true, count)?,
            on_false: builder.resolve_edge(&node.on_false, count)?,
        });
    }
    // An indexed tree enters at the node its first argument names, so none may move.
    let indexed = tree.header.kind == 4;
    if tree.header.share_tails {
        nodes = share_tails(&nodes, MAX_BHAV_NODES).map_err(|at_least| {
            Error::at(
                tree.span,
                format!(
                    "tree '{}' still has at least {at_least} nodes after 'share_tails'; a tree \
                     holds at most {MAX_BHAV_NODES}",
                    tree.label
                ),
            )
        })?;
        if indexed && nodes.len() != count {
            return Err(Error::at(
                tree.span,
                format!(
                    "tree '{}' is an indexed tree (kind 4), which enters at the node its first \
                     argument names: 'share_tails' would merge {} of its {count} nodes",
                    tree.label,
                    count - nodes.len()
                ),
            ));
        }
    }
    // A verbatim tree may assemble more nodes than a branch byte can name.
    if nodes.len() > MAX_BHAV_NODES {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' has {} nodes; 'node_order' renumbers at most {MAX_BHAV_NODES}",
                tree.label,
                nodes.len()
            ),
        ));
    }
    if let Some(order) = &tree.header.node_order {
        check_node_order(order, nodes.len())
            .map_err(|message| Error::at(tree.span, format!("tree '{}': {message}", tree.label)))?;
        if indexed && order.iter().enumerate().any(|(i, &n)| usize::from(n) != i) {
            return Err(Error::at(
                tree.span,
                format!(
                    "tree '{}' is an indexed tree (kind 4), which enters at the node its first \
                     argument names: its node_order must keep every node in place",
                    tree.label
                ),
            ));
        }
        nodes = apply_node_order(&nodes, order);
    }
    let dead = &tree.header.dead_nodes;
    if dead.is_empty() {
        return Ok(narrow(&nodes));
    }
    if indexed {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' is an indexed tree (kind 4), which enters at the node its first \
                 argument names: it can have no dead nodes, which would renumber the others",
                tree.label
            ),
        ));
    }
    check_dead_nodes(dead, nodes.len())
        .map_err(|message| Error::at(tree.span, format!("tree '{}': {message}", tree.label)))?;
    Ok(insert_dead_nodes(&nodes, dead))
}

/// Refuses a branch of `tree` (whose header has `no_trailing_return`) naming node `count`,
/// the final `return true;` the header leaves out, however it is spelled: a label, a node
/// number or a raw byte. Without the header it runs that node, an Expression.
pub(super) fn check_no_trailing_target(
    tree: &TreeDecl,
    builder: &TreeBuilder<'_>,
    count: usize,
) -> Result<()> {
    for (i, node) in builder.nodes.iter().enumerate() {
        for target in [&node.on_true, &node.on_false] {
            let index = match target {
                PendingTarget::Resolved(b) => usize::from(*b),
                PendingTarget::Label { name, .. } => match builder.labels.get(name) {
                    Some(&idx) => idx,
                    None => continue,
                },
                PendingTarget::Node { index, .. } => *index,
                PendingTarget::Sentinel(_) => continue,
            };
            if index == count {
                let span = match target {
                    PendingTarget::Label { span, .. } | PendingTarget::Node { span, .. } => *span,
                    _ => node.span,
                };
                return Err(Error::at(
                    span,
                    format!(
                        "tree '{}' has 'no_trailing_return', but node {i} branches to node \
                         {count}, the final 'return true;' it leaves out: drop \
                         'no_trailing_return' to keep that node",
                        tree.label
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// The body of `tree`, whose header has `no_trailing_return`, without its final
/// `return true;`: only an indexed tree (kind 4) takes the field, and its body must end so.
pub(super) fn trailing_return_head(tree: &TreeDecl) -> Result<&[Stmt]> {
    if tree.header.kind != 4 {
        return Err(Error::at(
            tree.span,
            format!(
                "tree '{}' has 'no_trailing_return', which only an indexed tree (kind 4) takes",
                tree.label
            ),
        ));
    }
    match tree.body.split_last() {
        Some((
            Stmt::Return {
                target: Target::ReturnTrue,
                ..
            },
            head,
        )) => Ok(head),
        _ => Err(Error::at(
            tree.span,
            format!(
                "tree '{}' has 'no_trailing_return', but its body does not end in 'return true;'",
                tree.label
            ),
        )),
    }
}
