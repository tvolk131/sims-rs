//! Structured lift entry points, header checks and the structured lift of a tree's nodes.

use super::*;

/// Result of attempting to lift a [`BhavChunk`] into structured `.air` (Antics IR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructuredLiftOutcome {
    /// Cleanly lifted into structured `.air` (`if`/`else`/`while`, with per-instruction
    /// inline `op 0xNNNN (...)` only where an opcode is unmodeled or padding is dirty).
    Lifted(String),
    /// Reserved for callers matching all variants (no longer triggered for individual
    /// unmodeled primitives now that inline `op 0xNNNN (...)` is supported).
    UnsupportedOpcode(u16),
    /// Tree uses an unsupported BHAV format (e.g., `0x8003`), `kind == 4` indexed multi-entry,
    /// `> 251` instructions, or an out-of-bounds target.
    UnsupportedHeaderOrTarget,
    /// Tree's control flow graph is irreducible or exceeds the structured region
    /// duplication budget.
    Unstructured,
}

/// Attempts to lift a [`BhavChunk`] strictly in memory into structured `.air` (Antics IR)
/// source text using [`LiftOptions::default`] (`strict_padding: true`).
#[must_use]
pub fn lift_bhav_air_structured(chunk: &BhavChunk) -> StructuredLiftOutcome {
    lift_bhav_structured_with_options(chunk, LiftOptions::default())
}

/// Attempts to lift a [`BhavChunk`] strictly in memory into structured `.air` (Antics IR)
/// source text using explicit [`LiftOptions`].
#[must_use]
pub fn lift_bhav_air_structured_with_options(
    chunk: &BhavChunk,
    opts: LiftOptions,
) -> StructuredLiftOutcome {
    lift_bhav_structured_with_options(chunk, opts)
}

/// Uses a metadata-only synthetic label `Tree_<id>` so no commercial strings
/// ever appear in the generated `.air` (Antics IR) source text.
#[must_use]
pub fn lift_bhav_structured(chunk: &BhavChunk) -> StructuredLiftOutcome {
    lift_bhav_structured_with_options(chunk, LiftOptions::default())
}

/// Structured `.air` lifter parameterized by [`LiftOptions`].
#[must_use]
pub fn lift_bhav_structured_with_options(
    chunk: &BhavChunk,
    opts: LiftOptions,
) -> StructuredLiftOutcome {
    lift_bhav_structured_with_arities(chunk, opts, None)
}

/// Structured `.air` lifter parameterized by [`LiftOptions`] and optional `callee_arities`.
///
/// Refuses structured reordering when a reachable inline subroutine call (`opcode >= 256` with
/// non-`0xFF` operands) targets a known `> 4`-argument callee, or when a callee's arity is
/// unknown and an unreachable instruction record immediately follows the call (where Edith
/// stores extended inline argument bytes, `sims-vm/src/interpreter.rs:1548`).
#[must_use]
pub fn lift_bhav_structured_with_arities(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> StructuredLiftOutcome {
    lift_bhav_structured_with_context(chunk, opts, callee_arities, None)
}

/// Why [`lift_bhav_structured_with_context`] returned
/// [`StructuredLiftOutcome::UnsupportedHeaderOrTarget`] for a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsupportedHeaderReason {
    /// BHAV format other than `0x8000..=0x8002`.
    Format(u16),
    /// More than 251 instructions (no room for the reserved branch targets).
    TooManyInstructions(usize),
    /// `kind == 4` indexed multi-entry tree (callers may enter at any node).
    IndexedEntry,
    /// A reachable node branches past the end of the tree.
    TargetOutOfBounds { node: usize, target: u8 },
    /// A reachable inline call targets a tree whose known arity is above 4, so it reads
    /// extended arguments from the following instruction records.
    ExtendedArityCallee {
        node: usize,
        callee: u16,
        arity: usize,
    },
    /// A reachable inline call targets a tree with no known arity in a multi-instruction
    /// tree, so the following records might be extended arguments.
    UnknownArityCallee { node: usize, callee: u16 },
}

impl UnsupportedHeaderReason {
    /// The callee tree ID when the reason is an inline call, else `None`.
    #[must_use]
    pub fn callee(&self) -> Option<u16> {
        match self {
            Self::ExtendedArityCallee { callee, .. } | Self::UnknownArityCallee { callee, .. } => {
                Some(*callee)
            }
            _ => None,
        }
    }
}

/// `global`, `private`, or `semi-global` for a callee tree ID, following
/// `sims_vm::interpreter::behavior_from_owner`.
#[must_use]
pub fn callee_scope_name(id: u16) -> &'static str {
    match id {
        0..=255 => "primitive",
        256..=4095 => "global",
        4096..=8191 => "private",
        _ => "semi-global",
    }
}

impl std::fmt::Display for UnsupportedHeaderReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Format(format) => write!(f, "unsupported BHAV format {format:#06x}"),
            Self::TooManyInstructions(n) => write!(f, "{n} instructions (max 251)"),
            Self::IndexedEntry => write!(f, "kind 4 indexed multi-entry tree"),
            Self::TargetOutOfBounds { node, target } => {
                write!(f, "node {node} branches to out-of-bounds node {target}")
            }
            Self::ExtendedArityCallee {
                node,
                callee,
                arity,
            } => write!(
                f,
                "node {node} calls {} tree {callee} with inline operands and {arity} args (>4 reads following records)",
                callee_scope_name(*callee)
            ),
            Self::UnknownArityCallee { node, callee } => write!(
                f,
                "node {node} calls {} tree {callee} with inline operands but its arity is unknown",
                callee_scope_name(*callee)
            ),
        }
    }
}

struct Precheck {
    max_args: usize,
    max_locals: usize,
    reachable: Vec<bool>,
}

/// Explains why structured lifting would refuse `chunk` as an unsupported header or
/// target, or returns `Ok(())` when the header/target/callee-arity checks pass (the tree
/// may still be [`StructuredLiftOutcome::Unstructured`]).
pub fn structured_lift_header_check(
    chunk: &BhavChunk,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> Result<(), UnsupportedHeaderReason> {
    structured_lift_precheck(chunk, callee_arities).map(|_| ())
}

fn structured_lift_precheck(
    chunk: &BhavChunk,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> Result<Precheck, UnsupportedHeaderReason> {
    let Some((max_args, max_locals)) = format_limits(chunk.format) else {
        return Err(UnsupportedHeaderReason::Format(chunk.format));
    };
    let n = chunk.instructions.len();
    if n > 251 {
        return Err(UnsupportedHeaderReason::TooManyInstructions(n));
    }

    // Indexed-entry trees (kind 4) can enter at caller-selected PCs (`interpreter.rs:1786`),
    // so renumbering or pruning unreachable-from-0 nodes would alter semantics.
    if chunk.kind == 4 {
        return Err(UnsupportedHeaderReason::IndexedEntry);
    }
    if n == 0 {
        return Ok(Precheck {
            max_args,
            max_locals,
            reachable: Vec::new(),
        });
    }

    // 1. Discover reachable nodes from node 0 and validate all targets.
    let mut reachable = vec![false; n];
    let mut queue = VecDeque::new();
    reachable[0] = true;
    queue.push_back(0usize);
    while let Some(idx) = queue.pop_front() {
        let ins = &chunk.instructions[idx];
        let succs: &[u8] = if is_always_true_instruction(ins) {
            &[ins.on_true]
        } else {
            &[ins.on_true, ins.on_false]
        };
        for &t in succs {
            if !matches!(t, TARGET_ERROR..=TARGET_FALSE) {
                let next = usize::from(t);
                if next >= n {
                    return Err(UnsupportedHeaderReason::TargetOutOfBounds {
                        node: idx,
                        target: t,
                    });
                }
                if !reachable[next] {
                    reachable[next] = true;
                    queue.push_back(next);
                }
            }
        }
    }

    // Protect layout-dependent extended (>4-arg) inline subroutine calls before reordering
    // or pruning instruction records (`sims-vm/src/interpreter.rs:1548`).
    // Any call with known `arity > 4` or with unknown arity in a multi-instruction tree
    // can read raw bytes (opcode, branch bytes, operands) from following records even when
    // those records are reachable as code, so fall back to labeled-CFG mode.
    for (idx, ins) in chunk.instructions.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        if ins.opcode >= 256 && ins.operands != [0xFF; 8] {
            match callee_arities.and_then(|m| m.get(&ins.opcode).copied()) {
                Some(arity) if arity <= 4 => {}
                Some(arity) => {
                    return Err(UnsupportedHeaderReason::ExtendedArityCallee {
                        node: idx,
                        callee: ins.opcode,
                        arity,
                    });
                }
                None if n > 1 => {
                    return Err(UnsupportedHeaderReason::UnknownArityCallee {
                        node: idx,
                        callee: ins.opcode,
                    });
                }
                None => {}
            }
        }
    }
    Ok(Precheck {
        max_args,
        max_locals,
        reachable,
    })
}

/// Structured `.air` lifter parameterized by [`LiftOptions`], optional `callee_arities`,
/// and optional in-memory [`LiftSymbols`] for trailing readability comments.
#[must_use]
pub fn lift_bhav_structured_with_context(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    symbols: Option<&LiftSymbols>,
) -> StructuredLiftOutcome {
    untyped(lift_structured(
        chunk,
        opts,
        callee_arities,
        symbols,
        false,
        true,
    ))
}

/// [`lift_bhav_structured_with_arities`], writing each two-way `if`/`else` with the branch
/// whose first node comes first in the original tree as its `then` arm (negating the
/// condition when that is the false branch). A compiler that lays nodes out in source order
/// then keeps more of the original's node numbering, which a fault or a yield leaves on the
/// stack. The statements and their behaviour are the same either way.
#[must_use]
pub fn lift_bhav_structured_in_node_order(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> StructuredLiftOutcome {
    untyped(lift_structured(
        chunk,
        opts,
        callee_arities,
        None,
        true,
        true,
    ))
}

/// [`lift_bhav_structured_with_arities`] (or, with `node_order`,
/// [`lift_bhav_structured_in_node_order`]) with no joins: a tail both branches of an `if`
/// share is copied into each, as before joins. A tree that copies no tail lifts to the
/// same text.
#[must_use]
pub fn lift_bhav_structured_copying_tails(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    node_order: bool,
) -> StructuredLiftOutcome {
    untyped(lift_structured(
        chunk,
        opts,
        callee_arities,
        None,
        node_order,
        false,
    ))
}

/// How [`lift_bhav_structured_typed`] writes a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructuredSpelling {
    /// Each two-way `if`/`else` puts the branch whose first node comes first in the
    /// original tree first ([`lift_bhav_structured_in_node_order`]); otherwise the true
    /// branch goes first ([`lift_bhav_structured_with_arities`]).
    pub node_order: bool,
    /// A tail both branches of an `if` share may be written once, after a `while true { }`
    /// the branches `break` out of; without, it is copied into each branch
    /// ([`lift_bhav_structured_copying_tails`]).
    pub joins: bool,
}

/// The structured lift [`StructuredSpelling`] picks, as its text and its body's typed
/// statements ([`TypedLift`]), with no [`LiftSymbols`] comments; `None` when the tree is
/// not lifted structured. The text is the one the untyped entry points return for the same
/// spelling, and the statements are what [`crate::parser::parse_module`] reads from it,
/// spans included, built directly rather than parsed.
#[must_use]
pub fn lift_bhav_structured_typed(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    spelling: StructuredSpelling,
) -> Option<TypedLift> {
    lift_structured(
        chunk,
        opts,
        callee_arities,
        None,
        spelling.node_order,
        spelling.joins,
    )
    .ok()
}

/// The tree's lifted nodes, or the outcome to return at once (an unsupported header, or the
/// empty tree).
pub(super) fn lift_nodes(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    symbols: Option<&LiftSymbols>,
) -> std::result::Result<LiftedNodes, StructuredLiftOutcome> {
    let scoped = symbols.map(|s| s.for_caller(chunk.id));
    let symbols = scoped.as_deref();
    let precheck = match structured_lift_precheck(chunk, callee_arities) {
        Ok(p) => p,
        Err(_) => return Err(StructuredLiftOutcome::UnsupportedHeaderOrTarget),
    };
    let Precheck {
        max_args,
        max_locals,
        reachable,
    } = precheck;
    let n = chunk.instructions.len();
    let eff_args = if chunk.format == 0x8000 {
        chunk.args
    } else {
        usize::from(chunk.args).min(max_args) as u8
    };
    // Match `sims_vm::interpreter::dimensions`: the local count is truncated to a byte (`locals as u8`).
    let eff_locals = usize::from(chunk.locals as u8).min(max_locals) as u16;

    // Header (preserves exact format, kind, effective args/locals, revision with clean placeholder label).
    let header = format!(
        "tree {} \"Tree_{}\" (format: {:#06x}, kind: {}, args: {}, locals: {}, revision: {:#010x}) {{\n",
        chunk.id, chunk.id, chunk.format, chunk.kind, eff_args, eff_locals, chunk.revision
    );

    if n == 0 {
        return Err(StructuredLiftOutcome::Lifted(format!("{header}}}\n")));
    }

    // 2. Lift every reachable instruction (using inline `op 0xNNNN (...)` per instruction
    //    only when an opcode is unmodeled or padding is dirty under `strict_padding`).
    let mut lifted: Vec<Option<LiftedIns>> = vec![None; n];
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut has_terminal_edge: Vec<bool> = vec![false; n];
    for (idx, ins) in chunk.instructions.iter().enumerate() {
        if !reachable[idx] {
            continue;
        }
        let arg_bound = if chunk.format == 0x8000 {
            4
        } else {
            usize::from(eff_args)
        };
        let local_bound = usize::from(eff_locals);
        let li = lift_instruction(ins, arg_bound, local_bound, opts, symbols);
        let mut edges = Vec::new();
        match &li {
            LiftedIns::Stmt { next, .. } => {
                if matches!(*next, TARGET_ERROR..=TARGET_FALSE) {
                    has_terminal_edge[idx] = true;
                } else {
                    edges.push(usize::from(*next));
                }
            }
            LiftedIns::Cond {
                on_true, on_false, ..
            } => {
                if matches!(*on_true, TARGET_ERROR..=TARGET_FALSE) {
                    has_terminal_edge[idx] = true;
                } else {
                    edges.push(usize::from(*on_true));
                }
                if matches!(*on_false, TARGET_ERROR..=TARGET_FALSE) {
                    has_terminal_edge[idx] = true;
                } else if *on_false != *on_true {
                    edges.push(usize::from(*on_false));
                }
            }
        }
        succs[idx] = edges;
        lifted[idx] = Some(li);
    }

    Ok(LiftedNodes {
        header,
        n,
        reachable,
        lifted,
        succs,
        has_terminal_edge,
    })
}
