//! Incremental compile state and the tree-check cache.

use super::*;

#[derive(Default)]
pub(super) struct RecompiledBehMeta {
    pub(super) live_out_temps: BTreeMap<u16, u8>,
    pub(super) merged_callee_temp_effects: BTreeMap<u16, (u8, u8)>,
    pub(super) main_trees: Option<BTreeSet<u16>>,
    /// The build's private trees that never return `false` ([`never_false_trees`]).
    pub(super) never_false: BTreeSet<u16>,
}

pub(super) struct CachedCompileState {
    pub(super) base: std::rc::Rc<sims_antics::v2::lower::IncrementalV2Base>,
    pub(super) base_ctx: LiveContext,
    pub(super) sounds: BTreeMap<u16, String>,
    pub(super) resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    pub(super) definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    pub(super) strings: BTreeMap<([u8; 4], u16), StringTexts>,
    pub(super) attributes: Option<u16>,
    pub(super) lookup: NameLookup,
    pub(super) callbacks: Option<Callbacks>,
}

/// Updates `callee_arities` and `argless_callees` in `base_ctx` for `dirty_ids` using the exact
/// same rules as [`live_context`].
pub(super) fn update_live_context_for_dirty_bhavs(
    base_ctx: &LiveContext,
    behaviors: &BTreeMap<u16, BhavChunk>,
    dirty_ids: &[u16],
) -> LiveContext {
    let mut ctx = base_ctx.clone();
    for &id in dirty_ids {
        if !PRIVATE_TREES.contains(&id) {
            continue;
        }
        let arity = behaviors.get(&id).and_then(|bhav| {
            if sims_formats::behavior::instruction_refused(id) || bhav.instructions.is_empty() {
                return None;
            }
            match bhav.format {
                0x8000 => Some(4usize),
                0x8001 => Some(usize::from(bhav.args.min(4))),
                0x8002 => Some(usize::from(bhav.args)),
                _ => None,
            }
        });
        if let Some(arities) = ctx.callee_arities.as_mut() {
            match arity {
                Some(n) => {
                    arities.insert(id, n);
                }
                None => {
                    arities.remove(&id);
                }
            }
        }
        if let Some(argless) = ctx.argless_callees.as_mut() {
            let is_argless = arity == Some(0) && behaviors.get(&id).is_some_and(|b| b.kind != 4);
            if is_argless {
                argless.insert(id);
            } else {
                argless.remove(&id);
            }
        }
    }
    ctx
}

/// Exact structural key for one candidate `BhavChunk` (excluding cosmetic label/revision).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct BhavCheckKey {
    format: u16,
    kind: u8,
    args: u8,
    locals: u16,
    instructions: Vec<(u16, u8, u8, [u8; 8])>,
    trailing: Vec<u8>,
}

impl BhavCheckKey {
    fn of(b: &BhavChunk) -> Self {
        Self {
            format: b.format,
            kind: b.kind,
            args: b.args,
            locals: b.locals,
            instructions: b
                .instructions
                .iter()
                .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
                .collect(),
            trailing: b.trailing.clone(),
        }
    }
}

/// Projected per-callee `LiveContext` slice for one callee opcode (`>= 256`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CalleeCtxKey {
    opcode: u16,
    arity: Option<usize>,
    is_argless: bool,
    is_overwriter: bool,
    dead_args: Option<Vec<usize>>,
    temp_effect: Option<(u8, u8)>,
    never_false: bool,
}

/// Exact cache key for [`Model::check_tree`], projected onto only the callee opcodes that appear
/// in the checked tree's original or candidate instructions so unrelated tree edits never evict
/// proven verdicts for untouched trees.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TreeCheckKey {
    id: u16,
    candidate: BhavCheckKey,
    obj_ctx_id: usize,
    callees: Vec<CalleeCtxKey>,
    live_out_temps: u8,
    allow_locals_from_zero: bool,
    /// The relation's mode: a strict check observes the last branch result (at a fault, too)
    /// and a behavioral one does not, so one cache never answers one mode with the other's
    /// verdict.
    observes_last_result: bool,
}

type ObjCtxEntry = (
    usize,
    Option<BTreeMap<u16, Vec<i16>>>,
    Option<sims_antics_verify::verify::TextLocals>,
);

#[derive(Default)]
pub(super) struct TreeCheckCache {
    /// Interned object-level context `(my_attribute_count, local_bcons, text_locals)`.
    obj_ctxs: Vec<ObjCtxEntry>,
    entries: BTreeMap<TreeCheckKey, TreeCheck>,
    #[cfg(test)]
    pub(super) hits: usize,
    #[cfg(test)]
    pub(super) misses: usize,
}

impl TreeCheckCache {
    fn intern_obj_ctx(&mut self, ctx: &LiveContext) -> usize {
        if let Some(pos) = self.obj_ctxs.iter().position(|(a, b, t)| {
            *a == ctx.my_attribute_count && *b == ctx.local_bcons && *t == ctx.text_locals
        }) {
            return pos;
        }
        let id = self.obj_ctxs.len();
        self.obj_ctxs.push((
            ctx.my_attribute_count,
            ctx.local_bcons.clone(),
            ctx.text_locals.clone(),
        ));
        id
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn make_key(
        &mut self,
        id: u16,
        original_callees: &[u16],
        candidate: &BhavChunk,
        ctx: &LiveContext,
        merged_temp_effects: Option<&BTreeMap<u16, (u8, u8)>>,
        never_false: Option<&BTreeSet<u16>>,
        live_out_temps: u8,
        allow_locals_from_zero: bool,
        observes_last_result: bool,
    ) -> TreeCheckKey {
        let obj_ctx_id = self.intern_obj_ctx(ctx);
        let mut opcodes: Vec<u16> = Vec::with_capacity(original_callees.len() + 4);
        opcodes.extend_from_slice(original_callees);
        for ins in &candidate.instructions {
            if ins.opcode >= 256 {
                opcodes.push(ins.opcode);
            }
        }
        opcodes.sort_unstable();
        opcodes.dedup();
        let callees = opcodes
            .into_iter()
            .map(|opcode| CalleeCtxKey {
                opcode,
                arity: ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&opcode).copied()),
                is_argless: ctx
                    .argless_callees
                    .as_ref()
                    .is_some_and(|s| s.contains(&opcode)),
                // Only a relation that observes the last branch result reads which callees
                // overwrite it; behavioral mode never does (Wave 5D-4), so its keys leave it
                // out and a change to the set evicts nothing there.
                is_overwriter: observes_last_result
                    && ctx
                        .last_result_overwriters
                        .as_ref()
                        .is_some_and(|s| s.contains(&opcode)),
                dead_args: ctx
                    .dead_args
                    .as_ref()
                    .and_then(|m| m.get(&opcode))
                    .map(|s| s.iter().copied().collect()),
                temp_effect: merged_temp_effects.and_then(|m| m.get(&opcode).copied()),
                never_false: never_false.is_some_and(|s| s.contains(&opcode)),
            })
            .collect();
        TreeCheckKey {
            id,
            candidate: BhavCheckKey::of(candidate),
            obj_ctx_id,
            callees,
            live_out_temps,
            allow_locals_from_zero,
            observes_last_result,
        }
    }

    pub(super) fn get(&mut self, key: &TreeCheckKey) -> Option<&TreeCheck> {
        let hit = self.entries.get(key);
        #[cfg(test)]
        if hit.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        hit
    }

    pub(super) fn insert(&mut self, key: TreeCheckKey, check: TreeCheck) {
        self.entries.insert(key, check);
    }
}

pub(super) struct RecompiledFile {
    /// The whole compiled object.
    pub(super) iff_bytes: Vec<u8>,
    pub(super) trees: BTreeMap<u16, BhavChunk>,
    pub(super) ctx: LiveContext,
    pub(super) sounds: BTreeMap<u16, String>,
    pub(super) resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    pub(super) definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    pub(super) strings: BTreeMap<([u8; 4], u16), StringTexts>,
    pub(super) attributes: Option<u16>,
    pub(super) lookup: NameLookup,
    pub(super) callbacks: Option<Callbacks>,
    pub(super) beh_meta: std::cell::OnceCell<RecompiledBehMeta>,
}

/// A string table as the VM reads it: its US English texts in order when the VM's
/// reading is plain ([`plain_string_table`]), else every chunk of its tag and ID as
/// stored (flags and bytes), so that only an identical table compares equal. Comments
/// and the table's encoding are not observable.
pub(super) type StringTexts = std::result::Result<Vec<Vec<u8>>, Vec<(u16, Vec<u8>)>>;
