//! A bounded, process-wide memo of live-output verdicts
//! ([`check_bhav_live_equivalent`]), keyed by every input of the check.
//!
//! The live checker is a pure function of its two trees, their two [`LiveContext`]s and
//! its [`LiveOptions`]: it reads no clock, environment or global state, and iterates only
//! ordered maps. So a verdict computed once holds for any later call whose inputs are
//! equal, whichever object or thread makes it. An entry is reused only when all five
//! inputs compare equal field for field (the hash only picks the candidates), so two
//! objects share a verdict only when they pass the same trees in the same contexts.
//!
//! Lifting asks the same question again and again (strict mode re-proves a tree for each
//! candidate rewrite of its object, `docs/decisions/20261209-antics-v3-3-wave5e2-verify-speed.md`).
//! The memo keeps at most [`MAX_ENTRIES`] verdicts and at most [`MAX_WEIGHT`] bytes of
//! keys (estimated generously, [`Ctx::new`]), dropping the oldest first.

use super::*;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Most verdicts kept.
const MAX_ENTRIES: usize = 2048;
/// Most bytes of keys kept (estimated, [`Key::weight`] and [`Ctx::new`]).
const MAX_WEIGHT: usize = 64 << 20;
/// How many of the newest entries a new key looks through for contexts to share.
const RECENT: usize = 8;

/// Every input of one live check, owned.
struct Key {
    a: BhavChunk,
    ctx_a: Arc<Ctx>,
    b: BhavChunk,
    ctx_b: Arc<Ctx>,
    live: LiveOptions,
}

/// A context, shared by the entries that use it (an object's checks mostly do), with
/// how many bytes it holds at most, and how many entries in the memo use it (only
/// changed under the memo's lock), so that it is counted once while any does.
struct Ctx {
    ctx: LiveContext,
    weight: usize,
    entries: AtomicUsize,
}

impl Ctx {
    /// The weight is eight times the printed length: every element of the context's
    /// maps, sets and vectors prints as at least two characters (`1,` or `[]`, and a
    /// `u16` key with its separator as at least three), and is stored in at most 56
    /// bytes, B-tree nodes being at least half full (`u16` keys beside 24-byte vectors).
    fn new(ctx: &LiveContext) -> Self {
        Self {
            ctx: ctx.clone(),
            weight: 256 + 8 * format!("{ctx:?}").len(),
            entries: AtomicUsize::new(0),
        }
    }
}

impl Key {
    fn matches(
        &self,
        a: &BhavChunk,
        ctx_a: &LiveContext,
        b: &BhavChunk,
        ctx_b: &LiveContext,
        live: &LiveOptions,
    ) -> bool {
        self.live == *live
            && same_chunk(&self.a, a)
            && same_chunk(&self.b, b)
            && self.ctx_a.ctx == *ctx_a
            && self.ctx_b.ctx == *ctx_b
    }

    /// About how many bytes the key holds apart from its contexts.
    fn weight(&self) -> usize {
        let chunk = |c: &BhavChunk| {
            std::mem::size_of::<BhavChunk>()
                + c.label.len()
                + c.instructions.len() * std::mem::size_of::<Instruction>()
                + c.trailing.len()
        };
        256 + chunk(&self.a) + chunk(&self.b)
    }

    /// Its contexts, each once.
    fn contexts(&self) -> impl Iterator<Item = &Arc<Ctx>> {
        let b = (!Arc::ptr_eq(&self.ctx_a, &self.ctx_b)).then_some(&self.ctx_b);
        std::iter::once(&self.ctx_a).chain(b)
    }
}

/// Every field of the two chunks is equal (`BhavChunk` has no `PartialEq`).
fn same_chunk(x: &BhavChunk, y: &BhavChunk) -> bool {
    x.id == y.id
        && x.label == y.label
        && x.format == y.format
        && x.kind == y.kind
        && x.args == y.args
        && x.locals == y.locals
        && x.revision == y.revision
        && x.trailing == y.trailing
        && x.instructions.len() == y.instructions.len()
        && x.instructions.iter().zip(&y.instructions).all(|(i, j)| {
            i.opcode == j.opcode
                && i.on_true == j.on_true
                && i.on_false == j.on_false
                && i.operands == j.operands
        })
}

fn hash_chunk(c: &BhavChunk, h: &mut DefaultHasher) {
    (
        c.id, &c.label, c.format, c.kind, c.args, c.locals, c.revision,
    )
        .hash(h);
    c.trailing.hash(h);
    c.instructions.len().hash(h);
    for i in &c.instructions {
        (i.opcode, i.on_true, i.on_false, i.operands).hash(h);
    }
}

/// A hash of the inputs: all of both trees and the options, and the shape of the
/// contexts. Equal inputs hash equal; [`Key::matches`] decides.
fn key_hash(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    live: &LiveOptions,
) -> u64 {
    let mut h = DefaultHasher::new();
    hash_chunk(a, &mut h);
    hash_chunk(b, &mut h);
    let LiveOptions {
        max_paths,
        max_steps,
        max_pair_checks,
        observe_scratch_pointer,
        observe_frame_residue,
        observe_last_result,
        behavioral,
        observe_fault_last_result,
        observe_fault_scratch_pointer,
        live_out_temps,
        allow_locals_from_zero,
    } = *live;
    (
        max_paths,
        max_steps,
        max_pair_checks,
        observe_scratch_pointer,
        observe_frame_residue,
        observe_last_result,
        behavioral,
        observe_fault_last_result,
        observe_fault_scratch_pointer,
        live_out_temps,
        allow_locals_from_zero,
    )
        .hash(&mut h);
    for ctx in [ctx_a, ctx_b] {
        (
            ctx.my_attribute_count,
            ctx.callee_arities.as_ref().map(BTreeMap::len),
            ctx.local_bcons.as_ref().map(BTreeMap::len),
            ctx.argless_callees.as_ref().map(BTreeSet::len),
            ctx.param_domains.len(),
            ctx.text_locals.is_some(),
            ctx.last_result_overwriters.as_ref().map(BTreeSet::len),
            ctx.dead_args.as_ref().map(BTreeMap::len),
            ctx.callee_temp_effects.as_ref(),
            ctx.never_false_callees.as_ref(),
        )
            .hash(&mut h);
    }
    h.finish()
}

struct Entry {
    hash: u64,
    key: Key,
    /// [`Key::weight`].
    weight: usize,
    result: EquivResult,
}

#[derive(Default)]
struct Memo {
    by_hash: BTreeMap<u64, Vec<Arc<Entry>>>,
    /// Oldest first.
    order: VecDeque<Arc<Entry>>,
    /// The entries' weights and their distinct contexts' weights.
    weight: usize,
}

impl Memo {
    fn get(
        &self,
        hash: u64,
        a: &BhavChunk,
        ctx_a: &LiveContext,
        b: &BhavChunk,
        ctx_b: &LiveContext,
        live: &LiveOptions,
    ) -> Option<Arc<Entry>> {
        self.by_hash
            .get(&hash)?
            .iter()
            .find(|e| e.key.matches(a, ctx_a, b, ctx_b, live))
            .cloned()
    }

    /// `ctx`, shared with a recent entry that has an equal one.
    fn intern(&self, ctx: &LiveContext) -> Option<Arc<Ctx>> {
        self.order
            .iter()
            .rev()
            .take(RECENT)
            .flat_map(|e| [&e.key.ctx_a, &e.key.ctx_b])
            .find(|c| c.ctx == *ctx)
            .cloned()
    }

    /// The weight `entry` adds: its own and that of each context no entry uses yet.
    fn added_weight(entry: &Entry) -> usize {
        entry.weight
            + entry
                .key
                .contexts()
                .filter(|c| c.entries.load(Ordering::Relaxed) == 0)
                .map(|c| c.weight)
                .sum::<usize>()
    }

    fn insert(&mut self, entry: Entry) {
        if Self::added_weight(&entry) > MAX_WEIGHT / 16 {
            return;
        }
        let bucket = self.by_hash.entry(entry.hash).or_default();
        let k = &entry.key;
        if bucket.iter().any(|e| {
            e.key
                .matches(&k.a, &k.ctx_a.ctx, &k.b, &k.ctx_b.ctx, &k.live)
        }) {
            return;
        }
        self.weight += Self::added_weight(&entry);
        for c in entry.key.contexts() {
            c.entries.fetch_add(1, Ordering::Relaxed);
        }
        let entry = Arc::new(entry);
        bucket.push(Arc::clone(&entry));
        self.order.push_back(entry);
        while self.order.len() > MAX_ENTRIES || self.weight > MAX_WEIGHT {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            self.weight -= old.weight;
            for c in old.key.contexts() {
                if c.entries.fetch_sub(1, Ordering::Relaxed) == 1 {
                    self.weight -= c.weight;
                }
            }
            if let Some(bucket) = self.by_hash.get_mut(&old.hash) {
                bucket.retain(|e| !Arc::ptr_eq(e, &old));
                if bucket.is_empty() {
                    self.by_hash.remove(&old.hash);
                }
            }
        }
    }
}

static MEMO: Mutex<Option<Memo>> = Mutex::new(None);

/// [`check_bhav_live_equivalent`], answered from the memo when it has checked the same
/// inputs before.
pub(super) fn check_live_memoized(
    a: &BhavChunk,
    ctx_a: &LiveContext,
    b: &BhavChunk,
    ctx_b: &LiveContext,
    live: &LiveOptions,
) -> EquivResult {
    let hash = key_hash(a, ctx_a, b, ctx_b, live);
    // A poisoned lock (a panic elsewhere mid-update) only turns the memo off. Contexts
    // are shared with recent entries while the lock is held, and copied and weighed
    // outside it.
    let (shared_a, shared_b) = {
        let Ok(memo) = MEMO.lock() else {
            return check_bhav_live_equivalent(a, ctx_a, b, ctx_b, live);
        };
        let memo = memo.as_ref();
        if let Some(entry) = memo.and_then(|m| m.get(hash, a, ctx_a, b, ctx_b, live)) {
            return entry.result.clone();
        }
        (
            memo.and_then(|m| m.intern(ctx_a)),
            memo.and_then(|m| m.intern(ctx_b)),
        )
    };
    let result = check_bhav_live_equivalent(a, ctx_a, b, ctx_b, live);
    let ctx_a = shared_a.unwrap_or_else(|| Arc::new(Ctx::new(ctx_a)));
    let ctx_b = match shared_b {
        Some(shared) => shared,
        None if ctx_a.ctx == *ctx_b => Arc::clone(&ctx_a),
        None => Arc::new(Ctx::new(ctx_b)),
    };
    let key = Key {
        a: a.clone(),
        ctx_a,
        b: b.clone(),
        ctx_b,
        live: *live,
    };
    let entry = Entry {
        hash,
        weight: key.weight(),
        key,
        result: result.clone(),
    };
    if let Ok(mut memo) = MEMO.lock() {
        memo.get_or_insert_with(Memo::default).insert(entry);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::behavior::Instruction;

    fn chunk(id: u16, instructions: Vec<Instruction>) -> BhavChunk {
        BhavChunk::new(id, "t", instructions)
    }

    fn ins(opcode: u16) -> Instruction {
        Instruction {
            opcode,
            on_true: 253,
            on_false: 254,
            operands: [0; 8],
        }
    }

    fn entry(memo_key: Key, weight: usize) -> Entry {
        Entry {
            hash: 7,
            key: memo_key,
            weight,
            result: EquivResult::Inconclusive {
                reason: String::new(),
            },
        }
    }

    fn key(id: u16) -> Key {
        let ctx = Arc::new(Ctx::new(&LiveContext::default()));
        Key {
            a: chunk(id, vec![ins(2)]),
            ctx_a: Arc::clone(&ctx),
            b: chunk(id, vec![ins(2)]),
            ctx_b: ctx,
            live: LiveOptions::default(),
        }
    }

    #[test]
    fn matches_needs_every_input_equal() {
        let k = key(4096);
        let (a, b, ctx, live) = (&k.a, &k.b, &k.ctx_a.ctx, &k.live);
        assert!(k.matches(a, ctx, b, ctx, live));
        let mut other = chunk(4096, vec![ins(2)]);
        other.instructions[0].operands[7] = 1;
        assert!(!k.matches(a, ctx, &other, ctx, live));
        other = chunk(4096, vec![ins(2)]);
        other.label = "u".into();
        assert!(!k.matches(&other, ctx, b, ctx, live));
        other = chunk(4096, vec![ins(2)]);
        other.trailing = vec![0];
        assert!(!k.matches(a, ctx, &other, ctx, live));
        let ctx2 = LiveContext {
            never_false_callees: Some(BTreeSet::from([4097])),
            ..LiveContext::default()
        };
        assert!(!k.matches(a, ctx, b, &ctx2, live));
        assert!(!k.matches(a, &ctx2, b, ctx, live));
        let ctx3 = LiveContext {
            local_bcons: Some(BTreeMap::from([(4096, vec![1])])),
            ..LiveContext::default()
        };
        assert!(!k.matches(a, ctx, b, &ctx3, live));
        let live2 = LiveOptions {
            live_out_temps: 0x7F,
            ..*live
        };
        assert!(!k.matches(a, ctx, b, ctx, &live2));
    }

    #[test]
    fn evicts_oldest_past_the_bounds() {
        let mut memo = Memo::default();
        for id in 0..(MAX_ENTRIES as u16 + 5) {
            memo.insert(entry(key(id), 1));
        }
        assert_eq!(memo.order.len(), MAX_ENTRIES);
        let k0 = key(0);
        let get =
            |memo: &Memo, k: &Key| memo.get(7, &k.a, &k.ctx_a.ctx, &k.b, &k.ctx_b.ctx, &k.live);
        assert!(get(&memo, &k0).is_none());
        let last = key(MAX_ENTRIES as u16 + 4);
        assert!(get(&memo, &last).is_some());

        let mut memo = Memo::default();
        let ctx_weight = key(0).ctx_a.weight;
        for id in 0..40 {
            memo.insert(entry(key(id), MAX_WEIGHT / 32 - ctx_weight));
        }
        assert_eq!(memo.weight, accounted(&memo));
        assert!(memo.weight <= MAX_WEIGHT);
        assert_eq!(memo.order.len(), 32);
        // A key heavier than a sixteenth of the bound is never kept.
        memo.insert(entry(key(1000), MAX_WEIGHT / 8));
        assert_eq!(memo.order.len(), 32);
        let total: usize = memo.by_hash.values().map(Vec::len).sum();
        assert_eq!(total, memo.order.len());
    }

    /// The entries' weights plus each distinct context's once, worked out afresh.
    fn accounted(memo: &Memo) -> usize {
        let mut contexts: Vec<&Arc<Ctx>> = Vec::new();
        for e in &memo.order {
            for c in e.key.contexts() {
                if !contexts.iter().any(|d| Arc::ptr_eq(d, c)) {
                    contexts.push(c);
                }
            }
        }
        memo.order.iter().map(|e| e.weight).sum::<usize>()
            + contexts.iter().map(|c| c.weight).sum::<usize>()
    }

    #[test]
    fn a_shared_context_weighs_once_until_its_last_entry_goes() {
        let big = LiveContext {
            local_bcons: Some((0..4096).map(|i| (i, Vec::new())).collect()),
            ..LiveContext::default()
        };
        let shared = Arc::new(Ctx::new(&big));
        // Stored, the map takes at least its keys and vector headers; the weight is more.
        assert!(shared.weight >= 4096 * (2 + std::mem::size_of::<Vec<i16>>()) * 2);
        let keyed = |id: u16, ctx: &Arc<Ctx>| Key {
            ctx_a: Arc::clone(ctx),
            ctx_b: Arc::clone(ctx),
            ..key(id)
        };
        let mut memo = Memo::default();
        for id in 0..10 {
            memo.insert(entry(keyed(id, &shared), 100));
            assert_eq!(memo.weight, accounted(&memo));
        }
        assert_eq!(memo.weight, 10 * 100 + shared.weight);
        assert_eq!(shared.entries.load(Ordering::Relaxed), 10);
        // Fill the rest with light entries until the shared context's are all evicted.
        for id in 10..(MAX_ENTRIES as u16 + 10) {
            memo.insert(entry(key(id), 1));
            assert!(memo.weight <= MAX_WEIGHT);
        }
        assert_eq!(shared.entries.load(Ordering::Relaxed), 0);
        assert_eq!(memo.weight, accounted(&memo));
        // A duplicate adds nothing.
        let again = key(MAX_ENTRIES as u16 + 9);
        let before = memo.weight;
        memo.insert(entry(again, 1));
        assert_eq!(memo.weight, before);
    }

    #[test]
    fn hash_is_a_function_of_the_inputs() {
        let k = key(4096);
        let h = key_hash(&k.a, &k.ctx_a.ctx, &k.b, &k.ctx_b.ctx, &k.live);
        let k2 = key(4096);
        assert_eq!(
            h,
            key_hash(&k2.a, &k2.ctx_a.ctx, &k2.b, &k2.ctx_b.ctx, &k2.live)
        );
    }

    #[test]
    fn recent_contexts_are_shared() {
        let mut memo = Memo::default();
        memo.insert(entry(key(1), 1));
        let shared = memo.intern(&LiveContext::default()).unwrap();
        assert!(Arc::ptr_eq(&shared, &memo.order[0].key.ctx_a));
        let other = LiveContext {
            my_attribute_count: LiveContext::default().my_attribute_count + 1,
            ..LiveContext::default()
        };
        assert!(memo.intern(&other).is_none());
    }
}
