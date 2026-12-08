//! In-memory structured lifter from raw `BHAV` bytecode into structured
//! `.air` (Antics IR) source text (`if`/`else`, `while`, `return`, named
//! `Expression` assignments/comparisons, readable primitives, `call`, and
//! per-instruction inline `op 0xNNNN (...)` fallbacks for unmodeled opcodes
//! or dirty Edith padding bytes).
//!
//! Strictly in-memory: never writes any lifted representation to disk.

use crate::analysis::{
    canonicalize_primitive_operands, is_always_true_instruction, operand_pad_for,
};
use crate::ast::{
    AssignOp, CallTarget, CompareOp, Condition, LocalRef, Operand, OperandPad, OperandRef,
    PrimitiveCall, SlotSpec, Stmt, StringRef, Target,
};
use crate::error::Span;
use crate::ir::BhavChunk;
use crate::lower::{TARGET_ERROR, TARGET_FALSE, TARGET_TRUE};
use sims_formats::behavior::Instruction;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write;

mod comments;
mod decode;
mod decode_named;
mod dominators;
mod emitter;
mod entry;
mod label_printer;
mod labeller;
mod split_graph;
#[cfg(test)]
mod tests;

pub(crate) use comments::instruction_comment;
pub(crate) use decode::decode_instruction_for_labeled_air;
use decode::{
    DecodedIns, LiftedIns, Typed, format_limits, format_operand, lift_instruction, operand_ref,
    word_i16, word_u16,
};
use decode_named::decode_named;
use dominators::{compute_dominators, compute_immediate_postdominators, compute_loop_ipdoms};
use entry::lift_nodes;
pub use entry::{
    StructuredLiftOutcome, StructuredSpelling, UnsupportedHeaderReason, callee_scope_name,
    lift_bhav_air_structured, lift_bhav_air_structured_with_options, lift_bhav_structured,
    lift_bhav_structured_copying_tails, lift_bhav_structured_in_node_order,
    lift_bhav_structured_typed, lift_bhav_structured_with_arities,
    lift_bhav_structured_with_context, lift_bhav_structured_with_options,
    structured_lift_header_check,
};
use label_printer::lift_labelled;
use labeller::{LStmt, count_breaks, drop_tail_jumps, loop_forms, unwrap_blocks};
use split_graph::{Construct, LABELLED_MAX_DEPTH, LABELLED_MAX_NODES, LEdge};
pub use split_graph::{lift_bhav_structured_labelled, lift_bhav_structured_labelled_typed};

/// Configuration for lifting raw `BHAV` bytecode into `.air` (Antics IR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiftOptions {
    /// When `true` (default), only decode an instruction into a named `.air`
    /// primitive when unused/reserved operand bytes are zero; otherwise fall
    /// back to an inline `op 0xNNNN (...)` for that single instruction so no
    /// operand bit is silently dropped.
    ///
    /// When `false` (`--relax-padding`), verified-ignored padding bytes are
    /// stripped during lifting while preserving bounded trace equivalence.
    pub strict_padding: bool,
    /// When `true`, emit trailing `// ...` readability comments annotating
    /// canonical VM field names (`my.motive[N]`, `my.person[N]`, `my.data[N]`),
    /// sibling private BHAV call labels, local `BCON` values/labels, and local
    /// `STR#` previews (when [`LiftSymbols`] is provided).
    ///
    /// Defaults to `false` so canonical programmatic callers stay noise-free;
    /// `sims-antics lift` enables it by default unless `--no-comments` is passed.
    pub annotate_comments: bool,
}

impl Default for LiftOptions {
    fn default() -> Self {
        Self {
            strict_padding: true,
            annotate_comments: false,
        }
    }
}

/// Optional in-memory `.iff` symbol tables used when `LiftOptions::annotate_comments` is enabled.
///
/// Strictly in-memory: never written to disk by library functions.
#[derive(Debug, Clone, Default)]
pub struct LiftSymbols {
    /// Private `BHAV` chunk labels (`4096..=8191`) from the same `.iff`.
    pub bhav_labels: BTreeMap<u16, String>,
    /// Local `BCON` tables (`4096..=4159`): `chunk_id -> (label, values)`.
    pub bcons: BTreeMap<u16, (String, Vec<i16>)>,
    /// Local `STR#` tables: `chunk_id -> entry texts` (0-indexed; SimAntics uses 1-based indices).
    pub strings: BTreeMap<u16, Vec<String>>,
}

impl LiftSymbols {
    /// The symbols that apply to calls made by tree `caller`. A private call runs the
    /// code owner's tree; only a private caller's owner is known to be this file, so a
    /// global or semi-global caller gets no private-callee labels.
    #[must_use]
    pub fn for_caller(&self, caller: u16) -> std::borrow::Cow<'_, Self> {
        if (4096..=8191).contains(&caller) || self.bhav_labels.is_empty() {
            std::borrow::Cow::Borrowed(self)
        } else {
            std::borrow::Cow::Owned(Self {
                bhav_labels: BTreeMap::new(),
                ..self.clone()
            })
        }
    }
}

fn collect_canonical_chunks<'a>(
    iff: &'a sims_formats::iff::Iff,
    tag: &'a [u8; 4],
) -> BTreeMap<u16, &'a sims_formats::iff::Chunk> {
    use sims_formats::iff::DELETED;

    let mut by_id: BTreeMap<u16, &'a sims_formats::iff::Chunk> = BTreeMap::new();
    for chunk in iff.all(tag).filter(|c| c.flags & DELETED == 0) {
        by_id
            .entry(chunk.id)
            .and_modify(|existing| {
                if (existing.flags >> 8) != 0 && (chunk.flags >> 8) == 0 {
                    *existing = chunk;
                }
            })
            .or_insert(chunk);
    }
    by_id
}

/// Extracts US English strings in the exact order the original Sims 1 loader
/// (`sims-vm/src/program.rs::loaded_order`) indexes them: each run of one language
/// restarts its insertion slot at 0, so a later English run is inserted in front of
/// earlier runs. Non-localized formats decode every entry with `language == 1` in
/// file order, so this helper handles all `STR#` formats uniformly and returns an
/// empty list for localized tables with no English entries (matching VM behavior).
fn loaded_str_order(entries: &[sims_formats::strings::TextEntry]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    let mut run = None;
    let mut place = 0usize;
    for entry in entries {
        if run != Some(entry.language) {
            run = Some(entry.language);
            place = 0;
        }
        if entry.language == 1 {
            loaded.insert(place.min(loaded.len()), entry.text.clone());
            place += 1;
        }
    }
    loaded
}

/// Extracts strictly in-memory [`LiftSymbols`] (private `BHAV` labels, local `BCON` tables,
/// and local `STR#` tables) from a parsed [`sims_formats::iff::Iff`]. A `BHAV` label is the
/// one on the chunk the VM keeps for that ID
/// ([`crate::arity_catalog::vm_kept_bhavs`]); `BCON` and `STR#` prefer canonical
/// high-flag-byte `0` chunks and skip deleted chunks.
#[must_use]
pub fn extract_lift_symbols_from_iff(iff: &sims_formats::iff::Iff) -> LiftSymbols {
    let mut symbols = LiftSymbols::default();

    for chunk in crate::arity_catalog::vm_kept_bhavs(iff).chunks {
        if (4096..=8191).contains(&chunk.id) && !chunk.label.is_empty() {
            symbols.bhav_labels.insert(chunk.id, chunk.label.clone());
        }
    }
    for (id, chunk) in collect_canonical_chunks(iff, b"BCON") {
        if (4096..=4159).contains(&id)
            && let Ok(values) = sims_formats::execution::constants(iff.data(chunk))
        {
            symbols.bcons.insert(id, (chunk.label.clone(), values));
        }
    }
    for (id, chunk) in collect_canonical_chunks(iff, b"STR#") {
        let data = iff.data(chunk);
        let parsed = sims_formats::strings::StringTable::parse(data).or_else(|_| {
            sims_formats::strings::StringTable::parse_chunk(data, iff.resource_flags(chunk))
        });
        if let Ok(table) = parsed {
            let texts = loaded_str_order(&table.entries);
            if !texts.is_empty() {
                symbols.strings.insert(id, texts);
            }
        }
    }

    symbols
}

/// Every reachable instruction of `chunk` lifted, with its successors, after the header
/// checks, for the structurers ([`lift_structured`], [`lift_labelled`]).
struct LiftedNodes {
    header: String,
    n: usize,
    reachable: Vec<bool>,
    lifted: Vec<Option<LiftedIns>>,
    succs: Vec<Vec<usize>>,
    has_terminal_edge: Vec<bool>,
}

/// A structured lift: the tree's `.air` text, and the statements of its body as
/// [`crate::parser::parse_module`] reads them from that text (`None` where the parser refuses
/// the text). The statements carry the spans the parser gives them in `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedLift {
    /// The whole tree, header included.
    pub text: String,
    /// The tree's body statements.
    pub body: Option<Vec<Stmt>>,
}

/// [`lift_nodes`]'s early outcome as a typed lift: the empty tree, whose body is empty, or
/// the refusal.
fn early_lift(
    outcome: StructuredLiftOutcome,
) -> std::result::Result<TypedLift, StructuredLiftOutcome> {
    match outcome {
        StructuredLiftOutcome::Lifted(text) => Ok(TypedLift {
            text,
            body: Some(Vec::new()),
        }),
        other => Err(other),
    }
}

/// The structured lift's text alone.
fn untyped(lift: std::result::Result<TypedLift, StructuredLiftOutcome>) -> StructuredLiftOutcome {
    match lift {
        Ok(lift) => StructuredLiftOutcome::Lifted(lift.text),
        Err(outcome) => outcome,
    }
}

fn lift_structured(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    symbols: Option<&LiftSymbols>,
    node_order: bool,
    joins: bool,
) -> std::result::Result<TypedLift, StructuredLiftOutcome> {
    let LiftedNodes {
        header,
        n,
        reachable,
        lifted,
        succs,
        has_terminal_edge,
    } = match lift_nodes(chunk, opts, callee_arities, symbols) {
        Ok(nodes) => nodes,
        Err(outcome) => return early_lift(outcome),
    };

    // 3. Compute dominators (to detect natural loops) and post-dominators (for if/else merges).
    let dom = compute_dominators(n, &reachable, &succs);
    let ipdom = compute_immediate_postdominators(n, &reachable, &succs, &has_terminal_edge);

    // Build the full predecessor graph BEFORE collecting natural loops so loop discovery
    // is completely independent of instruction storage order.
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for u in 0..n {
        if !reachable[u] {
            continue;
        }
        for &v in &succs[u] {
            preds[v].push(u);
        }
    }

    // Detect natural loop headers (nodes targeted by a back-edge `u -> h` where `h` dominates `u`).
    let mut loop_bodies: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for u in 0..n {
        if !reachable[u] {
            continue;
        }
        for &v in &succs[u] {
            if dom[u].contains(&v) {
                // Collect natural loop nodes for back-edge u -> v.
                let body = loop_bodies.entry(v).or_default();
                body.insert(v);
                let mut work = VecDeque::new();
                if body.insert(u) {
                    work.push_back(u);
                }
                while let Some(cur) = work.pop_front() {
                    for &p in &preds[cur] {
                        if body.insert(p) {
                            work.push_back(p);
                        }
                    }
                }
            }
        }
    }

    // Compute per-loop DAG post-dominators so `if`/`else` diamonds inside infinite loops
    // (such as object `Main` loops with no `return`) merge cleanly without node duplication.
    let loop_ipdoms = compute_loop_ipdoms(n, &succs, &has_terminal_edge, &loop_bodies);

    // 4. Recursively emit structured `.antics` statements.
    let mut emitter = StructEmitter {
        lifted: &lifted,
        succs: &succs,
        ipdom: &ipdom,
        loop_bodies: &loop_bodies,
        loop_ipdoms: &loop_ipdoms,
        out: header,
        line: 1,
        typed_ok: true,
        node_order,
        emitted_nodes: 0,
        max_emitted_nodes: 245, // Stay safely under MAX_BHAV_NODES (251)
        joins: false,
        join_regions: Vec::new(),
    };

    // The body with each tail both branches of an `if` share copied into each branch, and
    // (with `joins`) with each such tail written once, after a `while true { }` the branches
    // `break` out of. The joined body is kept only when it writes fewer nodes: a join that
    // saves no node adds a loop for nothing.
    let header_len = emitter.out.len();
    let mut emit = |joins: bool| {
        emitter.out.truncate(header_len);
        emitter.line = 1;
        emitter.typed_ok = true;
        emitter.emitted_nodes = 0;
        emitter.joins = joins;
        emitter.join_regions.clear();
        let mut body = Vec::new();
        emitter
            .emit_region(0, None, None, &mut BTreeSet::new(), 1, false, &mut body)
            .ok()?;
        let body = emitter.typed_ok.then_some(body);
        Some((emitter.out.clone(), body, emitter.emitted_nodes))
    };
    let copied = emit(false);
    let joined = if joins { emit(true) } else { None };
    let (mut text, body) = match (copied, joined) {
        (Some(c), Some(j)) if j.2 < c.2 => (j.0, j.1),
        (Some(c), _) => (c.0, c.1),
        (None, Some(j)) => (j.0, j.1),
        (None, None) => return Err(StructuredLiftOutcome::Unstructured),
    };
    text.push_str("}\n");
    Ok(TypedLift { text, body })
}

/// The tree's control flow graph, with the node copies T1/T2 splitting makes. Node 0 is the
/// entry.
struct SplitGraph {
    /// The original instruction each node is (a copy shares its instruction).
    orig: Vec<usize>,
    /// Each node's edges: `[next]` for a statement, `[true, false]` for a condition.
    succ: Vec<Vec<LEdge>>,
}

struct Labeller<'a> {
    g: &'a SplitGraph,
    lifted: &'a [Option<LiftedIns>],
    /// Reverse-postorder position of each node.
    pos: Vec<usize>,
    /// Each node's children in the dominator tree.
    kids: Vec<Vec<usize>>,
    /// Nodes a `break` reaches: those with more than one forward predecessor (a block
    /// ends before each), and those a loop leaves to (a block around the loop ends before
    /// each).
    target: Vec<bool>,
    /// Each loop header's natural loop: the nodes that reach a back edge to it.
    loops: BTreeMap<usize, BTreeSet<usize>>,
    /// The loops and blocks being written, innermost last.
    ctx: Vec<Construct>,
    depth: usize,
}

#[derive(Debug, Clone, Copy)]
struct LoopCtx {
    header: u8,
    exit: Option<u8>,
    /// A `while true { }` join ([`StructEmitter::shared_join`]) rather than a loop of the
    /// tree: an `if` inside may merge at its exit, and is followed by `break;`.
    join: bool,
    /// The loop of the tree whose DAG post-dominators ([`compute_loop_ipdoms`]) give the
    /// merges inside: the loop itself, or the one a join sits in.
    dag: Option<u8>,
}

struct StructEmitter<'a> {
    lifted: &'a [Option<LiftedIns>],
    succs: &'a [Vec<usize>],
    ipdom: &'a [Option<usize>],
    loop_bodies: &'a BTreeMap<usize, BTreeSet<usize>>,
    loop_ipdoms: &'a BTreeMap<usize, BTreeMap<usize, usize>>,
    out: String,
    /// The lines `out` holds (each ends with a newline): the next one written is line
    /// `line + 1`, as the parser numbers them.
    line: usize,
    /// Whether every statement written so far has a typed form; when one has none (the
    /// parser would refuse the text), the lift's typed body is `None`.
    typed_ok: bool,
    /// Whether a two-way `if`/`else` puts the branch with the lower first node first.
    node_order: bool,
    emitted_nodes: usize,
    max_emitted_nodes: usize,
    /// Whether an `if`/`else` whose branches meet again before a `return` is wrapped in a
    /// `while true { }` that `break`s to the node they share ([`Self::shared_join`]).
    joins: bool,
    /// The nodes of each `while true { }` join being emitted, innermost last.
    join_regions: Vec<BTreeSet<usize>>,
}
