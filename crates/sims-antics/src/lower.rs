//! Deterministic lowering from `.air` (Antics IR) AST (both raw exact and
//! structured IR trees) to validated `BHAV`, `BCON`, and `STR#` chunks.

use crate::analysis::{apply_operand_pad, never_branches_false};
use crate::ast::{
    AssignOp, CallTarget, Condition, Item, LocalRef, Module, Operand, OperandRef, PrimitiveCall,
    SlotSpec, Stmt, StringRef, Target, TreeDecl,
};
use crate::error::{Error, Result, Span};
use crate::ir::{BconChunk, BhavChunk, StringEntry, StringFormat, StringTableChunk};
use crate::node_order::{
    Edge, WideNode, apply_node_order, check_dead_nodes, check_node_order, insert_dead_nodes,
    narrow, share_tails,
};
use sims_formats::behavior::Instruction;
use std::collections::{BTreeMap, BTreeSet};

mod builder;
mod checks;
mod primitive;
mod structured;
mod tree;
mod usage;

pub(crate) use checks::{SiblingCall, check_sibling_frames};
use checks::{
    check_inline_calls, check_no_trailing_target, cond_is_negated, encode_expr_operands,
    format_limits, patch_sentinel_target, rewrite_nodes, slice_uses_sentinel, trailing_return_head,
};
use tree::lower_tree;
use usage::scan_tree_usage;
pub(crate) use usage::{AirLocalUsage, air_local_usage};

/// Maximum instruction count in a single SimAntics BHAV tree (`0..=250`).
pub const MAX_BHAV_NODES: usize = 251;
pub const TARGET_ERROR: u8 = 0xFD;
pub const TARGET_TRUE: u8 = 0xFE;
pub const TARGET_FALSE: u8 = 0xFF;

/// Result of lowering a `.antics` module.
#[derive(Debug, Clone, Default)]
pub struct LoweredModule {
    pub behaviors: BTreeMap<u16, BhavChunk>,
    pub tree_ids_by_name: BTreeMap<String, u16>,
    pub constants: BTreeMap<u16, BconChunk>,
    pub strings: BTreeMap<u16, StringTableChunk>,
}

/// Shared module-level symbol tables resolved before lowering individual trees.
#[derive(Debug, Clone)]
pub(crate) struct ModuleSymbols {
    pub(crate) tree_ids_by_name: BTreeMap<String, u16>,
    /// Tree labels shared by multiple distinct BHAV IDs (valid for numeric calls/raw lifts,
    /// rejected if referenced ambiguously by name).
    pub(crate) ambiguous_tree_names: BTreeSet<String>,
    pub(crate) bcon_by_name: BTreeMap<String, i16>,
    /// 1-based string indices in `STR# 301` (used by `dialog(...)`).
    pub(crate) dialog_strings_by_name: BTreeMap<String, u8>,
    /// 1-based string indices across all `STR#` declarations (None when ambiguous).
    pub(crate) strings_by_name: BTreeMap<String, Option<u8>>,
}

fn bcon_id_to_table(id: u16) -> Option<u16> {
    match id {
        4096..=4159 => Some(id - 4096),
        8192..=8255 => Some((id - 8192) + 64),
        256..=319 => Some((id - 256) + 128),
        _ => None,
    }
}

/// Lowers a parsed `.antics` [`Module`] into deterministic [`BhavChunk`],
/// [`BconChunk`], and [`StringTableChunk`] outputs with full jump target and
/// frame-dimension validation.
pub fn lower_module(module: &Module) -> Result<LoweredModule> {
    crate::deep_stack::run(|| Ok(lower_module_on_stack(module)?.0))
}

/// Like [`lower_module`], also returning the resolved [`ModuleSymbols`], module tree ID set, and
/// collected [`SiblingCall`]s for incremental single-tree recompilation.
pub(crate) fn lower_module_with_symbols(
    module: &Module,
) -> Result<(
    LoweredModule,
    ModuleSymbols,
    BTreeSet<u16>,
    Vec<SiblingCall>,
)> {
    crate::deep_stack::run(|| lower_module_on_stack(module))
}

/// Lowers one `.air` [`TreeDecl`] against a cached [`ModuleSymbols`] and `module_trees` set.
pub(crate) fn lower_single_tree_with_symbols(
    tree: &TreeDecl,
    symbols: &ModuleSymbols,
    module_trees: &BTreeSet<u16>,
) -> Result<(BhavChunk, Vec<SiblingCall>)> {
    let mut sibling_calls = Vec::new();
    let bhav = lower_tree(tree, symbols, module_trees, &mut sibling_calls)?;
    Ok((bhav, sibling_calls))
}

fn lower_module_on_stack(
    module: &Module,
) -> Result<(
    LoweredModule,
    ModuleSymbols,
    BTreeSet<u16>,
    Vec<SiblingCall>,
)> {
    let mut symbols = ModuleSymbols {
        tree_ids_by_name: BTreeMap::new(),
        ambiguous_tree_names: BTreeSet::new(),
        bcon_by_name: BTreeMap::new(),
        dialog_strings_by_name: BTreeMap::new(),
        strings_by_name: BTreeMap::new(),
    };

    let mut constants = BTreeMap::new();
    let mut strings = BTreeMap::new();

    for item in &module.items {
        match item {
            Item::Tree(tree) => {
                if symbols.ambiguous_tree_names.contains(&tree.label) {
                    continue;
                }
                if let Some(prev) = symbols.tree_ids_by_name.insert(tree.label.clone(), tree.id)
                    && prev != tree.id
                {
                    symbols.tree_ids_by_name.remove(&tree.label);
                    symbols.ambiguous_tree_names.insert(tree.label.clone());
                }
            }
            Item::Bcon(bcon) => {
                if bcon.values.len() > 255 {
                    return Err(Error::at(
                        bcon.span,
                        "BCON table cannot exceed 255 constants",
                    ));
                }
                let has_names = bcon.entry_names.iter().any(Option::is_some);
                if has_names {
                    let table = bcon_id_to_table(bcon.id).ok_or_else(|| {
                        Error::at(
                            bcon.span,
                            format!(
                                "named BCON id {} is outside addressable ranges \
                                 (256..=319 global, 4096..=4159 private, 8192..=8255 semi-global)",
                                bcon.id
                            ),
                        )
                    })?;
                    for (idx, maybe_name) in bcon.entry_names.iter().enumerate() {
                        let Some(name) = maybe_name else { continue };
                        if idx > 127 {
                            return Err(Error::at(
                                bcon.span,
                                format!(
                                    "named BCON entry '{name}' at index {idx} exceeds 7-bit entry limit (127)"
                                ),
                            ));
                        }
                        let addr = ((table << 7) | idx as u16) as i16;
                        if symbols.bcon_by_name.insert(name.clone(), addr).is_some() {
                            return Err(Error::at(
                                bcon.span,
                                format!("duplicate named BCON constant '{name}'"),
                            ));
                        }
                    }
                }
                let chunk = BconChunk {
                    id: bcon.id,
                    label: bcon.label.clone(),
                    flags: bcon.flags,
                    values: bcon.values.clone(),
                    trailing: Vec::new(),
                };
                if constants.insert(chunk.id, chunk).is_some() {
                    return Err(Error::at(
                        bcon.span,
                        format!("duplicate BCON chunk id {}", bcon.id),
                    ));
                }
            }
            Item::Str(decl) => {
                let mut table_entries = Vec::with_capacity(decl.entries.len());
                let mut seen_in_table = std::collections::BTreeSet::new();
                for (idx, entry) in decl.entries.iter().enumerate() {
                    if let Some(name) = &entry.name {
                        let one_based = u8::try_from(idx + 1).map_err(|_| {
                            Error::at(
                                entry.span,
                                format!(
                                    "named string '{name}' at 1-based index {} exceeds u8 limit (255)",
                                    idx + 1
                                ),
                            )
                        })?;
                        if !seen_in_table.insert(name.clone()) {
                            return Err(Error::at(
                                entry.span,
                                format!("duplicate string name '{name}' in STR# {}", decl.id),
                            ));
                        }
                        if decl.id == 301 {
                            symbols
                                .dialog_strings_by_name
                                .insert(name.clone(), one_based);
                        }
                        symbols
                            .strings_by_name
                            .entry(name.clone())
                            .and_modify(|slot| *slot = None)
                            .or_insert(Some(one_based));
                    }
                    table_entries.push(StringEntry::with_comment(&entry.text, &entry.comment));
                }
                let format = if decl.mac_resource {
                    StringFormat::MacResource
                } else {
                    StringFormat::Localized
                };
                let chunk =
                    StringTableChunk::new(*b"STR#", decl.id, &decl.label, format, table_entries);
                if strings.insert(chunk.id, chunk).is_some() {
                    return Err(Error::at(
                        decl.span,
                        format!("duplicate STR# chunk id {}", decl.id),
                    ));
                }
            }
        }
    }

    let module_trees: BTreeSet<u16> = module
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Tree(tree) => Some(tree.id),
            _ => None,
        })
        .collect();
    let mut sibling_calls = Vec::new();
    let mut behaviors = BTreeMap::new();
    for item in &module.items {
        if let Item::Tree(tree) = item {
            let bhav = lower_tree(tree, &symbols, &module_trees, &mut sibling_calls)?;
            if behaviors.insert(bhav.id, bhav).is_some() {
                return Err(Error::at(
                    tree.span,
                    format!("duplicate BHAV tree id {}", tree.id),
                ));
            }
        }
    }
    check_sibling_frames(&sibling_calls, &behaviors)?;

    Ok((
        LoweredModule {
            behaviors,
            tree_ids_by_name: symbols.tree_ids_by_name.clone(),
            constants,
            strings,
        },
        symbols,
        module_trees,
        sibling_calls,
    ))
}

#[derive(Debug, Clone)]
enum PendingTarget {
    Resolved(u8),
    Label { name: String, span: Span },
    Node { index: usize, span: Span },
    Sentinel(u32),
}

#[derive(Debug, Clone)]
struct PendingNode {
    span: Span,
    opcode: u16,
    operands: [u8; 8],
    on_true: PendingTarget,
    on_false: PendingTarget,
}

#[derive(Debug, Default)]
struct TreeUsage {
    is_verbatim_explicit: bool,
    has_raw_ops: bool,
    uses_idle: bool,
    uses_param0: bool,
    /// Every local slot the tree names explicitly (`local[N]`, numeric local arguments).
    explicit_locals: BTreeSet<usize>,
    let_decls: Vec<(Span, String)>,
}

/// A loop or labelled block that `break` / `continue` may target.
struct JumpScope {
    label: Option<String>,
    /// Where `continue` goes; `None` for a labelled block.
    cont: Option<PendingTarget>,
    /// Where `break` goes: the statement after the loop or block.
    brk: PendingTarget,
}

struct TreeBuilder<'a> {
    symbols: &'a ModuleSymbols,
    named_locals: BTreeMap<String, u8>,
    nodes: Vec<PendingNode>,
    labels: BTreeMap<String, usize>,
    /// The loops and labelled blocks around the statement being lowered, innermost last.
    loop_stack: Vec<JumpScope>,
    next_sentinel_id: u32,
    max_local_needed: usize,
    max_param_needed: usize,
    idle_scratch_local: Option<usize>,
    max_allowed_args: usize,
    max_allowed_locals: usize,
    is_verbatim_explicit: bool,
    /// `share_tails`: the tree may hold more than [`MAX_BHAV_NODES`] nodes before they merge.
    wide: bool,
    /// `dead_false: error` ([`crate::ast::TreeHeader::dead_false_error`]).
    dead_false_error: bool,
    /// `loop_draws: break` ([`crate::ast::TreeHeader::loop_draws_break`]).
    loop_draws_break: bool,
}
