//! The per-tree write plan the ladder lowers step by step.

use super::*;

// ---------------------------------------------------------------------------------------
// Plan: how each tree is written this round
// ---------------------------------------------------------------------------------------

/// How a tree is written this round, most readable first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Level {
    /// Idioms, in the tree's preferred context.
    Idiomatic,
    /// Idioms in the object's own context (for a tree that prefers `(sim: Sim)`, whose
    /// lowering may add a `stack_obj` save).
    IdiomaticObject,
    Raw,
    RawLabeled,
}

impl Level {
    pub(super) fn idiomatic(self) -> bool {
        matches!(self, Self::Idiomatic | Self::IdiomaticObject)
    }
}

#[derive(Clone)]
pub(super) struct Plan {
    /// Tree ID -> level.
    styles: BTreeMap<u16, Level>,
    /// Tree ID -> pre-order statement indices written `raw`.
    pub(super) raw_stmts: BTreeMap<u16, BTreeSet<usize>>,
    /// `init`/`main` trees written as plain `#[bhav] fn`s.
    pub(super) standalone: BTreeSet<u16>,
    /// Lifecycle blocks written with their whole header as `#[frame(..)]`: those the default
    /// header does not reproduce.
    pub(super) framed: BTreeSet<u16>,
    /// Why the catalog variants are left out (the compiler rejected them).
    pub(super) variants_off: Option<String>,
    /// Why the `strings` members are left out (the compiler rejected them).
    pub(super) strings_off: Option<String>,
    /// Trees written without the extra idioms (see [`Translator::extra`]), after a round
    /// that used them was not proven.
    pub(super) plain: BTreeSet<u16>,
    /// Trees whose locals are named only where a builtin addresses them, after a round that
    /// named every local was not proven (a pinned word can take the frame word an idiom
    /// needs); tried before [`Self::plain`].
    pub(super) builtin_locals_only: BTreeSet<u16>,
    /// Raw-level trees whose lines keep `bcon[addr]`, after a round naming the entries did
    /// not compile (see [`Model::name_bcons`]).
    pub(super) raw_bcons_numbered: BTreeSet<u16>,
    /// Trees some caller runs in the other context: written `#[context(inherit)]` (an extra
    /// idiom) so that either context may call them.
    pub(super) inherit: BTreeSet<u16>,
    /// Inherit trees [`Self::drop_inherit`] took out: a new order or context tries them
    /// again, as it does the extras, unless [`Self::inherit_blocked`] keeps them out.
    pub(super) inherit_dropped: BTreeSet<u16>,
    /// Trees whose `for` loops over the lot are not written on `stack_obj` (the zero-local
    /// form), since the tree also steps `stack_obj` itself ([`Self::no_stack_for`]).
    pub(super) no_stack_for: BTreeSet<u16>,
    /// Trees fixed in their own context, by [`try_drop_callee_inherit`] or for a second
    /// lift of the whole file ([`Self::initial_blocking`]): neither [`Self::reset_tree`] nor
    /// [`Self::retry_extras`] gives `context = inherit` back to them.
    pub(super) inherit_blocked: BTreeSet<u16>,
    /// Tree ID -> the level at which its branch order was last swapped (see
    /// [`Plan::other_order`]).
    pub(super) swapped: BTreeMap<u16, Level>,
    /// Tree ID -> the locals its header declares, when more than the original's (see
    /// [`Plan::grow_locals`]).
    pub(super) locals: BTreeMap<u16, u16>,
    /// Trees whose `if` chains are written arm by arm, after a round that merged arms (see
    /// [`Translator::merge_arms`]) did not compile or was not proven.
    pub(super) unmerged: BTreeSet<u16>,
    /// Trees whose temps calls to trees with arguments stay raw, after a round that named
    /// them (see [`Translator::call`]) did not compile or was not proven: v2 copies the temps
    /// through frame locals, which a dialog's `$Local` tokens may read.
    temps_raw: BTreeSet<u16>,
    /// Trees written without the wave 2 spellings (see [`Translator::wave2`]), after a round
    /// that used them did not compile or was not proven.
    pub(super) pre_wave2: BTreeSet<u16>,
    /// Trees written without the wave 3 spellings (see [`Translator::wave3`]), after a round
    /// that used them did not compile or was not proven.
    pub(super) pre_wave3: BTreeSet<u16>,
    /// Trees that keep the original's locals, after a round with more (see
    /// [`Plan::grow_locals`]) was not proven: a dialog's `$Local` tokens read the frame, so
    /// the idiom that needed the words goes raw instead.
    pub(super) fixed_locals: BTreeSet<u16>,
    /// Trees that write their first statement's `stack_obj` save, after a round left it to
    /// v2 while a loop restoring from it was not a `for` loop (see [`Plan::keep_save`]).
    pub(super) saves_kept: BTreeSet<u16>,
    /// Trees whose comparisons of two literals stay raw, after a round that wrote one was
    /// not proven (see [`Plan::keep_literal_compares`]).
    pub(super) literal_compares_raw: BTreeSet<u16>,
    /// Trees whose named locals are all `i16`, after a round that declared one `ObjectId`
    /// failed to build or was not proven (see [`Plan::keep_i16_locals`]).
    pub(super) i16_locals: BTreeSet<u16>,
    /// Tree ID -> the text of the tree (written without a pin) that a node pin was worked
    /// out for, whether that round wrote it with `keep_layout` (which changes the nodes the
    /// pin is predicted from), and the pin: `None` once it was tried and none is kept (see
    /// [`Plan::pin_nodes`]). A pin applies only while the tree is written as that text.
    pub(super) pins: BTreeMap<u16, (String, bool, Option<QuarantinedPin>)>,
    /// Tree ID -> the text of the tree (written without the pin) that `keep_layout` was
    /// tried for, and whether it is still kept (see [`Plan::keep_layout`]): it
    /// applies only while the tree is written as that text.
    pub(super) layouts: BTreeMap<u16, (String, bool)>,
    /// The trees and levels `keep_layout` was tried at.
    pub(super) layout_tried: BTreeSet<(u16, Level)>,
    /// Lifecycle blocks and trees without the extra idioms that leave their locals by number,
    /// after a round that named them was not proven or did not compile.
    pub(super) unnamed_locals: BTreeSet<u16>,
    /// Set once the lift has converged, for [`read_locals_in_place`], to the trees the
    /// converged round pinned: unnamed locals are read `local[N]` (see
    /// [`Translator::local_word`]), and those trees keep their pins although their text
    /// changes.
    pub(super) local_reads: Option<BTreeSet<u16>>,
    /// Trees whose reads of unnamed locals stay in `raw { }` blocks, since writing them
    /// `local[N]` changed their nodes ([`read_locals_in_place`]).
    pub(super) raw_local_reads: BTreeSet<u16>,
    /// Trees whose writes of unnamed locals stay raw, since writing them `local[N]` changed
    /// their nodes or did not build; their reads may still be `local[N]`.
    pub(super) raw_local_writes: BTreeSet<u16>,
    /// Whether [`read_locals_in_place`] writes unnamed locals as `local[N]` too, after its
    /// reads-only stage.
    pub(super) local_writes: bool,
    /// Tree ID -> statement -> the drops ([`DROP_WAVE3`] ..) that statement is written
    /// with in place of the tree's own ([`Plan::tree_drops`]): what [`restore_idioms`]
    /// gave back statement by statement once the lift converged.
    pub(super) restored: BTreeMap<u16, BTreeMap<usize, u8>>,
    /// Behavioral mode: the trees that still write their primitives' `padN:` bytes, since
    /// the bytes make them identical ([`pads_for_identity`]). Strict mode writes every pad.
    pub(super) keep_pads: BTreeSet<u16>,
    /// Behavioral mode, once the lift converges ([`settle_pads`]): tree ID -> the
    /// statements that left their `padN:` bytes out then, the only ones that may from now on.
    pub(super) settled_pads: Option<BTreeMap<u16, BTreeSet<usize>>>,
}

/// A statement written without the wave 3 spellings ([`Plan::pre_wave3`]).
pub(super) const DROP_WAVE3: u8 = 1;
/// A statement written without the wave 2 spellings ([`Plan::pre_wave2`]).
pub(super) const DROP_WAVE2: u8 = 2;
/// A statement written without the extra idioms ([`Plan::plain`]).
pub(super) const DROP_EXTRAS: u8 = 4;
/// A statement whose temps calls to trees with arguments stay raw ([`Plan::temps_raw`]).
pub(super) const DROP_TEMPS: u8 = 8;
/// The statement key of what a tree writes outside its statements (its header, its locals).
pub(super) const OUTSIDE_STMTS: usize = usize::MAX;

/// `compiled` with the nodes that run alike merged (`share_tails`), or `None` when nothing
/// merges.
fn shared_tails(compiled: &[Instruction]) -> Option<Vec<Instruction>> {
    let wide = sims_antics::node_order::widen(compiled)?;
    let shared =
        sims_antics::node_order::share_tails(&wide, sims_antics::lower::MAX_BHAV_NODES).ok()?;
    (shared.len() < wide.len()).then(|| sims_antics::node_order::narrow(&shared))
}

fn is_identity(order: &[u16]) -> bool {
    order.iter().enumerate().all(|(i, &n)| usize::from(n) == i)
}

impl Plan {
    /// The first round's plan.
    #[cfg(test)]
    pub(super) fn initial(model: &Model) -> Self {
        Self::initial_blocking(model, &BTreeSet::new())
    }

    /// The first round's plan, where no tree in `blocked` is written `context = inherit`
    /// or passes it on to its callees ([`Self::inherit_blocked`]).
    pub(super) fn initial_blocking(model: &Model, blocked: &BTreeSet<u16>) -> Self {
        let styles = model
            .trees
            .iter()
            .map(|t| {
                let level = if t.body.is_some() {
                    Level::Idiomatic
                } else {
                    Level::RawLabeled
                };
                (t.id, level)
            })
            .collect();
        // A lifecycle block carries any other header as `#[frame(..)]`, but never an empty
        // one (entering a 0-node tree faults; v2 refuses `#[frame(empty)]` there), so a
        // 0-node lifecycle tree starts plain.
        let standalone = model
            .trees
            .iter()
            .filter(|t| t.lifecycle.is_some() && t.original.instructions.is_empty())
            .map(|t| t.id)
            .collect();
        // Formats, kinds and revisions the compiler never gives a block by default start
        // with `#[frame]`; anything else gets one when the default header does not compile or
        // is not proven (see `add_frame`).
        let framed = model
            .trees
            .iter()
            .filter(|t| {
                let b = &t.original;
                t.lifecycle.is_some() && (b.format != 0x8002 || b.kind != 0 || b.revision != 0)
            })
            .map(|t| t.id)
            .collect();
        // A private tree called from a tree of the other context (by the contexts the
        // trees' operands prefer, or by the contexts they are written in, which follow
        // their callers' where those agree: `TreeModel::own_sim`), or from an inherit tree
        // (which, lowered in both contexts, calls only inherit trees); never a lifecycle tree
        // or a variant's init/main. A tree whose body depends on the context fails to
        // compile as inherit and drops back to the context it is written in
        // (`drop_inherit`), keeping its other extras.
        let mut inherit = BTreeSet::new();
        loop {
            let before = inherit.len();
            for caller in &model.trees {
                let Some(body) = &caller.body else {
                    continue;
                };
                let caller_inherits = inherit.contains(&caller.id);
                walk_stmts(body, &mut |s| {
                    if let Some((id, _)) = stmt_call(s)
                        && let Some(callee) = model.tree(id)
                        && (caller_inherits
                            || callee.sim_ctx != caller.sim_ctx
                            || callee.own_sim() != caller.own_sim())
                        && callee.body.is_some()
                        && callee.lifecycle.is_none()
                        && !model.variants.iter().any(|v| v.init == id || v.main == id)
                        && !blocked.contains(&id)
                    {
                        inherit.insert(id);
                    }
                });
            }
            if inherit.len() == before {
                break;
            }
        }
        Self {
            styles,
            raw_stmts: BTreeMap::new(),
            standalone,
            framed,
            variants_off: None,
            strings_off: None,
            plain: BTreeSet::new(),
            builtin_locals_only: BTreeSet::new(),
            raw_bcons_numbered: BTreeSet::new(),
            inherit,
            inherit_dropped: BTreeSet::new(),
            no_stack_for: BTreeSet::new(),
            inherit_blocked: blocked.clone(),
            swapped: BTreeMap::new(),
            locals: BTreeMap::new(),
            unmerged: BTreeSet::new(),
            temps_raw: BTreeSet::new(),
            pre_wave2: BTreeSet::new(),
            pre_wave3: BTreeSet::new(),
            fixed_locals: BTreeSet::new(),
            saves_kept: BTreeSet::new(),
            literal_compares_raw: BTreeSet::new(),
            i16_locals: BTreeSet::new(),
            pins: BTreeMap::new(),
            layouts: BTreeMap::new(),
            layout_tried: BTreeSet::new(),
            unnamed_locals: BTreeSet::new(),
            local_reads: None,
            raw_local_reads: BTreeSet::new(),
            raw_local_writes: BTreeSet::new(),
            local_writes: false,
            restored: BTreeMap::new(),
            keep_pads: BTreeSet::new(),
            settled_pads: None,
        }
    }

    /// The idiom switches tree `id` has turned off as a whole ([`DROP_WAVE3`] ..).
    pub(super) fn tree_drops(&self, id: u16) -> u8 {
        let mut drops = 0;
        if self.pre_wave3.contains(&id) {
            drops |= DROP_WAVE3;
        }
        if self.pre_wave2.contains(&id) {
            drops |= DROP_WAVE2;
        }
        if self.plain.contains(&id) {
            drops |= DROP_EXTRAS;
        }
        if self.temps_raw.contains(&id) {
            drops |= DROP_TEMPS;
        }
        drops
    }

    /// The idiom switches statement `stmt` of tree `id` is written without: the tree's,
    /// unless [`Self::restored`] gave the statement its own.
    pub(super) fn stmt_drops(&self, id: u16, stmt: usize) -> u8 {
        self.restored
            .get(&id)
            .and_then(|r| r.get(&stmt))
            .copied()
            .unwrap_or_else(|| self.tree_drops(id))
    }

    /// Whether tree `t` is written `#[context(inherit)]` this round.
    pub(super) fn inherits(&self, t: &TreeModel) -> bool {
        self.inherit.contains(&t.id) && !self.plain.contains(&t.id) && self.level(t).idiomatic()
    }

    /// In behavioral mode, declares the locals tree `id`'s idioms need when the compiler
    /// says the header has too few (`let` copies of call arguments, a builtin's saved
    /// cursor). Frame storage is not compared there; v2 needs the words. Not past the
    /// `frame_headroom` limit unless the original is already beyond it, and not for an
    /// argless tree without locals (the checker's frame-shape rule, `verify/live.rs`).
    pub(super) fn grow_locals(&mut self, model: &Model, id: u16, message: &str) -> bool {
        let Some(needed) = message
            .split_once(LOCALS_SHORT)
            .and_then(|(_, n)| n.trim().parse::<u16>().ok())
        else {
            return false;
        };
        self.grow_locals_to(model, id, needed)
    }

    /// Gives tree `id`'s header `needed` locals, when that is more than it declares, within
    /// the cap. `false` when it did not.
    fn grow_locals_to(&mut self, model: &Model, id: u16, needed: u16) -> bool {
        let Some(t) = model
            .tree(id)
            .filter(|_| model.behavioral && !self.fixed_locals.contains(&id))
        else {
            return false;
        };
        // Create New Object Instance writes an argless tree's first local, if it has one,
        // so the checker refuses a frame that gains its first local there.
        if t.frame_args() == 0 && t.frame_locals() == 0 {
            return false;
        }
        let declared = self.locals.get(&id).copied().unwrap_or(t.frame_locals());
        let limit = if t.frame_clamped {
            t.frame_locals()
        } else {
            t.original.locals.max(sims_antics_lint::FRAME_LOCAL_WARN)
        };
        if needed <= declared || needed > limit {
            return false;
        }
        self.locals.insert(id, needed);
        true
    }

    /// Gives tree `id` the original's locals from now on, when it had more. `false` when it
    /// did not.
    pub(super) fn fix_locals(&mut self, id: u16) -> bool {
        self.fixed_locals.insert(id);
        self.locals.remove(&id).is_some()
    }

    /// The locals tree `t`'s header declares.
    pub(super) fn locals(&self, t: &TreeModel) -> u16 {
        self.locals.get(&t.id).copied().unwrap_or(t.frame_locals())
    }

    /// The next step for tree `id`, which a round's `.air` build failed on with `message`.
    /// `false` when it has none left but being left out.
    pub(super) fn air_fallback(
        &mut self,
        model: &mut Model,
        generated: &Generated,
        id: u16,
        message: &str,
    ) -> bool {
        self.drop_pin(id, generated)
            || self.drop_layout(id, generated)
            || self.grow_locals(model, id, message)
            || self.add_frame(model, id)
            || self.unname_lifecycle_locals(model, id, generated)
            || self.keep_temps_raw(id, generated)
            || self.unmerge(id, generated)
            || self.drop_wave3(id, generated)
            || self.drop_wave2(id, generated)
            || self.name_builtin_locals_only(id, generated)
            || self.drop_inherit(model, id)
            || self.drop_extras(id, generated)
            || self.unname_locals(id, generated)
            || self.number_raw_bcons(id, generated)
            || self.copy_tails(model, id)
            || self.lower_tree(model, id)
    }

    /// Pins tree `id`'s nodes ([`match_tree_pin_quarantined`]: `dead_false = error`,
    /// `share_tails`, a `node_order`, and the original's unreachable nodes as a
    /// `dead_nodes { }` footer) when the round wrote it without a pin, it is not proven, and
    /// a pin should make it compile to the original's nodes exactly. The pin is a prediction
    /// from the bytes: a pinned tree that is still not proven loses its pin. Each text is
    /// tried once.
    /// - The node numbers are what strict mode compares, so a structured tree that runs the
    ///   original's nodes in another order is proven with its order pinned.
    /// - An indexed tree (kind 4) enters at the node its first argument names: none may move.
    pub(super) fn pin_nodes(
        &mut self,
        model: &Model,
        id: u16,
        generated: &Generated,
        recompiled: &RecompiledFile,
    ) -> bool {
        if self.drop_pin(id, generated) {
            return true;
        }
        let (Some(text), Some(t), Some(b)) = (
            generated.tree_texts.get(&id),
            model.tree(id),
            recompiled.trees.get(&id),
        ) else {
            return false;
        };
        // A text is tried again once it is written with `keep_layout`: the build it predicts
        // from no longer merges what the layout keeps (Sol review round 1).
        let layout = generated.layout_kept.contains(&id);
        if self
            .pins
            .get(&id)
            .is_some_and(|(written, with, _)| written == text && *with == layout)
        {
            return false;
        }
        let pin = (t.original.kind != 4)
            .then(|| match_tree_pin_quarantined(&b.instructions, &t.original.instructions))
            .flatten();
        let found = pin.is_some();
        self.pins.insert(id, (text.clone(), layout, pin));
        found
    }

    /// Pins proven tree `id` with `dead_false = error` alone, in strict mode, when that makes
    /// it compile to the original's nodes exactly: a tree whose only byte difference is the
    /// error branch of nodes that never branch false (a Random Number draw, which takes no
    /// `?`) is proven `Equivalent` without the pin and `Identical` with it. A pin that needs
    /// a node order, `share_tails` or dead nodes is left to [`Self::pin_nodes`].
    pub(super) fn pin_dead_false(
        &mut self,
        model: &Model,
        id: u16,
        generated: &Generated,
        recompiled: &RecompiledFile,
    ) -> bool {
        if generated.pinned.contains(&id) {
            return false;
        }
        let (Some(text), Some(t), Some(b)) = (
            generated.tree_texts.get(&id),
            model.tree(id),
            recompiled.trees.get(&id),
        ) else {
            return false;
        };
        let layout = generated.layout_kept.contains(&id);
        if t.original.kind == 4
            || self
                .pins
                .get(&id)
                .is_some_and(|(written, with, _)| written == text && *with == layout)
        {
            return false;
        }
        let pin =
            match_tree_pin_quarantined(&b.instructions, &t.original.instructions).filter(|q| {
                q.dead_nodes.is_empty()
                    && q.pin
                        .as_ref()
                        .is_some_and(|p| p.dead_false_error && !p.share_tails && p.order.is_none())
            });
        let found = pin.is_some();
        if found {
            self.pins.insert(id, (text.clone(), layout, pin));
        }
        found
    }

    /// Drops tree `id`'s pin when the round wrote it with one: the build refused it (an
    /// inline call to a callee with more than four arguments moves with the nodes), or the
    /// tree is not proven with it.
    pub(super) fn drop_pin(&mut self, id: u16, generated: &Generated) -> bool {
        if !generated.pinned.contains(&id) {
            return false;
        }
        match self.pins.get_mut(&id) {
            Some((_, _, pin)) => pin.take().is_some(),
            None => false,
        }
    }

    /// Writes tree `id` with `#[bhav(.., keep_layout)]` (#503) for a round, once per tree and
    /// level (and again once its arms are written one by one, [`Self::unmerge`]), when it is
    /// not proven: the backend pass may be all that keeps an idiomatic text
    /// from building the original's nodes (two identical `if` arms it merges, say). Tried
    /// before any idiom is dropped, and only for a tree at an idiomatic level written with a
    /// `#[bhav(..)]` header. A tree not proven with it loses it again, and the steps after
    /// this one go on in the same round.
    pub(super) fn keep_layout(&mut self, model: &Model, id: u16, generated: &Generated) -> bool {
        if generated.layout_kept.contains(&id) {
            if let Some((_, kept)) = self.layouts.get_mut(&id) {
                *kept = false;
            }
            return false;
        }
        let (Some(t), Some(text)) = (model.tree(id), generated.tree_texts.get(&id)) else {
            return false;
        };
        let level = self.level(t);
        // A lifecycle block written whole as a `#[bhav(..)]` tree (standalone, or framed with
        // its header) takes it too (Sol review round 2).
        let bhav_header =
            t.lifecycle.is_none() || self.standalone.contains(&id) || self.framed.contains(&id);
        if !level.idiomatic() || !bhav_header || !self.layout_tried.insert((id, level)) {
            return false;
        }
        self.layouts.insert(id, (text.clone(), true));
        true
    }

    /// Drops tree `id`'s `keep_layout` when the round wrote it with one (the build refused
    /// it, or the tree is not proven with it).
    pub(super) fn drop_layout(&mut self, id: u16, generated: &Generated) -> bool {
        if !generated.layout_kept.contains(&id) {
            return false;
        }
        match self.layouts.get_mut(&id) {
            Some((_, kept)) => std::mem::replace(kept, false),
            None => false,
        }
    }

    /// Gives `share_tails` to every tree the round compiled to more nodes than lint
    /// `frame_headroom` allows (and its original holds no more), when merging its nodes
    /// brings it down. Each text is tried once; a tree not proven with it loses it again
    /// ([`Self::pin_nodes`]). The order is pinned too when that makes the nodes the original's.
    pub(super) fn share_large(
        &mut self,
        model: &Model,
        generated: &Generated,
        recompiled: &RecompiledFile,
    ) -> bool {
        let mut changed = false;
        for t in model.trees.iter().filter(|t| t.omitted.is_none()) {
            let (Some(text), Some(b)) =
                (generated.tree_texts.get(&t.id), recompiled.trees.get(&t.id))
            else {
                continue;
            };
            let layout = generated.layout_kept.contains(&t.id);
            if t.original.kind == 4
                || b.instructions.len() <= sims_antics_lint::FRAME_NODE_WARN
                || t.original.instructions.len() > sims_antics_lint::FRAME_NODE_WARN
                || self
                    .pins
                    .get(&t.id)
                    .is_some_and(|(written, with, _)| written == text && *with == layout)
            {
                continue;
            }
            let pin = shared_tails(&b.instructions).map(|shared| QuarantinedPin {
                dead_nodes: Vec::new(),
                pin: Some(TreePin {
                    dead_false_error: false,
                    share_tails: true,
                    order: sims_antics::node_order::match_node_order(
                        &shared,
                        &t.original.instructions,
                    )
                    .filter(|order| !is_identity(order)),
                }),
            });
            changed |= pin.is_some();
            self.pins.insert(t.id, (text.clone(), layout, pin));
        }
        changed
    }

    /// Writes lifecycle block `id` with its whole header as `#[frame(..)]` from now on, when
    /// it is still written with the default one. Tried before anything else: the header is
    /// the original's, so it only ever helps.
    pub(super) fn add_frame(&mut self, model: &Model, id: u16) -> bool {
        model.tree(id).is_some_and(|t| t.lifecycle.is_some())
            && !self.standalone.contains(&id)
            && self.framed.insert(id)
    }

    /// Writes tree `id` in its own context from now on, when the last round wrote it
    /// inherit. Tried before its other extras: a callee the closure made inherit may depend
    /// on the context, and its other idioms may still hold in its own.
    pub(super) fn drop_inherit(&mut self, model: &Model, id: u16) -> bool {
        model.tree(id).is_some_and(|t| self.inherits(t))
            && self.inherit.remove(&id)
            && self.inherit_dropped.insert(id)
    }

    /// Resets every per-tree ladder and restore decision for `id` back to `snapshot`, while
    /// preserving [`Self::inherit_blocked`] so forced-own-context callees stay out of
    /// `context = inherit`.
    pub(super) fn reset_tree(&mut self, snapshot: &Plan, id: u16) {
        fn sync_set(dst: &mut BTreeSet<u16>, src: &BTreeSet<u16>, id: u16) {
            if src.contains(&id) {
                dst.insert(id);
            } else {
                dst.remove(&id);
            }
        }
        fn sync_map<V: Clone>(dst: &mut BTreeMap<u16, V>, src: &BTreeMap<u16, V>, id: u16) {
            match src.get(&id) {
                Some(v) => {
                    dst.insert(id, v.clone());
                }
                None => {
                    dst.remove(&id);
                }
            }
        }
        let Self {
            styles,
            raw_stmts,
            standalone,
            framed,
            variants_off: _,
            strings_off: _,
            plain,
            builtin_locals_only,
            raw_bcons_numbered,
            inherit,
            inherit_dropped,
            inherit_blocked,
            no_stack_for,
            swapped,
            locals,
            unmerged,
            temps_raw,
            pre_wave2,
            pre_wave3,
            fixed_locals,
            saves_kept,
            literal_compares_raw,
            i16_locals,
            pins,
            layouts,
            layout_tried,
            unnamed_locals,
            local_reads: _,
            raw_local_reads,
            raw_local_writes,
            local_writes: _,
            restored,
            keep_pads,
            settled_pads: _,
        } = self;
        sync_map(styles, &snapshot.styles, id);
        sync_map(raw_stmts, &snapshot.raw_stmts, id);
        sync_set(standalone, &snapshot.standalone, id);
        sync_set(framed, &snapshot.framed, id);
        sync_set(plain, &snapshot.plain, id);
        sync_set(builtin_locals_only, &snapshot.builtin_locals_only, id);
        sync_set(raw_bcons_numbered, &snapshot.raw_bcons_numbered, id);
        if snapshot.inherit.contains(&id) && !inherit_blocked.contains(&id) {
            inherit.insert(id);
        } else {
            inherit.remove(&id);
        }
        sync_set(inherit_dropped, &snapshot.inherit_dropped, id);
        sync_map(swapped, &snapshot.swapped, id);
        sync_map(locals, &snapshot.locals, id);
        sync_set(unmerged, &snapshot.unmerged, id);
        sync_set(temps_raw, &snapshot.temps_raw, id);
        sync_set(pre_wave2, &snapshot.pre_wave2, id);
        sync_set(pre_wave3, &snapshot.pre_wave3, id);
        sync_set(fixed_locals, &snapshot.fixed_locals, id);
        sync_set(saves_kept, &snapshot.saves_kept, id);
        sync_set(literal_compares_raw, &snapshot.literal_compares_raw, id);
        sync_set(i16_locals, &snapshot.i16_locals, id);
        sync_map(pins, &snapshot.pins, id);
        sync_map(layouts, &snapshot.layouts, id);
        layout_tried.retain(|&(t, _)| t != id);
        layout_tried.extend(
            snapshot
                .layout_tried
                .iter()
                .copied()
                .filter(|&(t, _)| t == id),
        );
        sync_set(unnamed_locals, &snapshot.unnamed_locals, id);
        sync_set(raw_local_reads, &snapshot.raw_local_reads, id);
        sync_set(raw_local_writes, &snapshot.raw_local_writes, id);
        sync_map(restored, &snapshot.restored, id);
        sync_set(keep_pads, &snapshot.keep_pads, id);
        sync_set(no_stack_for, &snapshot.no_stack_for, id);
    }

    /// Stops writing `for` loops over the lot on `stack_obj` in the trees whose last round
    /// did so while also stepping `stack_obj` itself ([`Generated::stack_for_clash`]). v2
    /// gives such a tree's `for` loop a cursor local of its own (`explicit_stack_obj`), so it
    /// would never build the original's loop on the stack object. `false` when there were
    /// none new.
    pub(super) fn no_stack_for(&mut self, generated: &Generated) -> bool {
        let mut changed = false;
        for &id in &generated.stack_for_clash {
            changed |= self.no_stack_for.insert(id);
        }
        changed
    }

    /// Gives tree `id` its extras, inherit included (unless blocked), another try.
    pub(super) fn retry_extras(&mut self, id: u16) {
        self.plain.remove(&id);
        if self.inherit_dropped.remove(&id) && !self.inherit_blocked.contains(&id) {
            self.inherit.insert(id);
        }
    }

    /// Behavioral mode: writes tree `id`'s `padN:` bytes from now on, when the last round
    /// left some out. The VM reads none of them, but a check may still compare one (an
    /// invalid-scope `breakpoint`'s, say), so this is the first thing a tree that is not
    /// proven gives up. `false` when it left none out.
    pub(super) fn keep_pads(&mut self, id: u16, generated: &Generated) -> bool {
        generated.pads_omitted.contains_key(&id) && self.keep_pads.insert(id)
    }

    /// Writes tree `id`'s `if` chains arm by arm from now on, when the last round merged
    /// arms. `false` when it did not.
    pub(super) fn unmerge(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.merged.contains(&id) && self.unmerged.insert(id);
        if changed {
            self.restored.remove(&id);
            // The arms written one by one are another text, whose own nodes `keep_layout`
            // may be all that keeps (the tails v2 would share again).
            self.layout_tried.retain(|&(t, _)| t != id);
        }
        changed
    }

    /// Writes tree `id`'s temps calls to trees with arguments raw from now on, with the
    /// original's locals, when the last round named them. `false` when it did not.
    pub(super) fn keep_temps_raw(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.temps_named.contains(&id) && self.temps_raw.insert(id);
        if changed {
            self.locals.remove(&id);
            self.restored.remove(&id);
        }
        changed
    }

    /// Writes tree `id`'s first statement, its `stack_obj` save, from now on, when the last
    /// round left it to v2's hoisted save although a loop restoring from it was not written
    /// as a `for` loop (a raw loop, or one the plain level does not spell): that loop's
    /// restore reads the local, and nothing would have saved it. `false` when it did not.
    pub(super) fn keep_save(&mut self, id: u16, generated: &Generated) -> bool {
        generated.saves_dropped.contains(&id) && self.saves_kept.insert(id)
    }

    /// Writes tree `id`'s comparisons of two literals raw from now on, when the last round
    /// wrote one: v2 folds a constant comparison away, while the original's Expression node
    /// still runs (it sets the branch result and the temps a later node may read). `false`
    /// when it did not.
    pub(super) fn keep_literal_compares(&mut self, id: u16, generated: &Generated) -> bool {
        generated.literal_compares.contains(&id) && self.literal_compares_raw.insert(id)
    }

    /// Declares tree `id`'s named locals `i16` from now on, when the last round declared one
    /// `ObjectId` for a type test (`slot_N.is_type(..)`): a local the tree also uses as a
    /// number (arithmetic, a bit test, an animation's event local) does not build as an
    /// `ObjectId`. With `line`, only when that failing line names one of them. The type
    /// tests on those locals are then raw. `false` when it did not.
    pub(super) fn keep_i16_locals(
        &mut self,
        id: u16,
        generated: &Generated,
        line: Option<&str>,
    ) -> bool {
        generated.object_locals.get(&id).is_some_and(|locals| {
            line.is_none_or(|line| {
                locals
                    .iter()
                    .any(|&i| names_word(line, &format!("slot_{i}")))
            })
        }) && self.i16_locals.insert(id)
    }

    /// Writes tree `id` without the wave 2 spellings from now on, with the original's
    /// locals, when the last round used them. `false` when it did not. Tried before the
    /// older extras are dropped, so a new spelling that breaks a tree costs it no more
    /// than the new spellings.
    pub(super) fn drop_wave2(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.wave2.contains(&id) && self.pre_wave2.insert(id);
        if changed {
            self.locals.remove(&id);
            self.fixed_locals.insert(id);
            self.restored.remove(&id);
        }
        changed
    }

    /// Writes tree `id` without the wave 3 spellings from now on, when the last round used
    /// them. `false` when it did not. Tried before the wave 2 spellings are dropped, so a
    /// wave 3 spelling that breaks a tree costs it no more than the wave 3 spellings.
    pub(super) fn drop_wave3(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.wave3.contains(&id) && self.pre_wave3.insert(id);
        if changed {
            self.restored.remove(&id);
        }
        changed
    }

    /// [`Self::drop_wave3`] for every tree, for a failure no one tree is blamed for.
    pub(super) fn drop_all_wave3(&mut self, generated: &Generated) -> bool {
        let mut changed = false;
        for &id in &generated.wave3 {
            changed |= self.drop_wave3(id, generated);
        }
        changed
    }

    /// [`Self::drop_wave2`] for every tree, for a failure no one tree is blamed for.
    pub(super) fn drop_all_wave2(&mut self, generated: &Generated) -> bool {
        let mut changed = false;
        for &id in &generated.wave2 {
            changed |= self.drop_wave2(id, generated);
        }
        changed
    }

    /// Names tree `id`'s locals only where builtins address them from now on, when the last
    /// round named others. `false` when it did not.
    pub(super) fn name_builtin_locals_only(&mut self, id: u16, generated: &Generated) -> bool {
        generated.named_other_locals.contains(&id) && self.builtin_locals_only.insert(id)
    }

    /// Writes raw-level tree `id`'s constants as `bcon[addr]` from now on, when the last
    /// round named them. `false` when it did not.
    pub(super) fn number_raw_bcons(&mut self, id: u16, generated: &Generated) -> bool {
        generated.raw_bcons_named.contains(&id) && self.raw_bcons_numbered.insert(id)
    }

    /// [`Self::number_raw_bcons`] for every tree, for a failure no one tree is blamed for.
    pub(super) fn number_all_raw_bcons(&mut self, generated: &Generated) -> bool {
        let before = self.raw_bcons_numbered.len();
        self.raw_bcons_numbered
            .extend(generated.raw_bcons_named.iter().copied());
        self.raw_bcons_numbered.len() != before
    }

    /// Turns off tree `id`'s extra idioms when the last round used them. `false` when it
    /// did not, so the tree has to move down a style instead.
    pub(super) fn drop_extras(&mut self, id: u16, generated: &Generated) -> bool {
        let changed = generated.extras.contains(&id) && self.plain.insert(id);
        if changed {
            self.restored.remove(&id);
        }
        changed
    }

    /// [`Self::unname_locals`] for a lifecycle block, tried before its other idioms. A
    /// lifecycle block keeps its extra idioms, which it had before it named its locals, so
    /// the names are what it gives up first.
    pub(super) fn unname_lifecycle_locals(
        &mut self,
        model: &Model,
        id: u16,
        generated: &Generated,
    ) -> bool {
        model.tree(id).is_some_and(|t| t.lifecycle.is_some()) && self.unname_locals(id, generated)
    }

    /// Leaves lifecycle block or plain tree `id`'s locals by number from now on, when the
    /// last round named them. For a plain tree, tried after [`Self::drop_extras`]: names are
    /// no extra idiom, but each pins its frame word.
    pub(super) fn unname_locals(&mut self, id: u16, generated: &Generated) -> bool {
        generated.named_plain.contains(&id) && self.unnamed_locals.insert(id)
    }

    /// [`Self::unname_locals`] for every tree, for a failure no one tree is blamed for.
    pub(super) fn unname_all_locals(&mut self, generated: &Generated) -> bool {
        let before = self.unnamed_locals.len();
        self.unnamed_locals
            .extend(generated.named_plain.iter().copied());
        self.unnamed_locals.len() != before
    }

    /// [`Self::drop_extras`] for every tree, for a failure no one tree is blamed for.
    pub(super) fn drop_all_extras(&mut self, generated: &Generated) -> bool {
        let before = self.plain.len();
        for &id in &generated.extras {
            if self.plain.insert(id) {
                self.restored.remove(&id);
            }
        }
        self.plain.len() != before
    }

    pub(super) fn level(&self, t: &TreeModel) -> Level {
        self.styles.get(&t.id).copied().unwrap_or(Level::Raw)
    }

    pub(super) fn style(&self, t: &TreeModel) -> TreeStyle {
        match self.level(t) {
            Level::Idiomatic | Level::IdiomaticObject => TreeStyle::Idiomatic,
            Level::Raw => TreeStyle::Raw,
            Level::RawLabeled => TreeStyle::RawLabeled,
        }
    }

    /// Whether the tree is written with `(sim: Sim)` this round.
    pub(super) fn sim(&self, t: &TreeModel) -> bool {
        t.own_sim() && self.level(t) == Level::Idiomatic && !self.inherits(t)
    }

    /// Tries tree `id`'s other branch order at its current level, once per level: node
    /// order usually keeps the original's node numbers, but a tree whose paths visit
    /// nodes out of order can prove only in the other. The extra idioms and the statements
    /// written raw start over, since the statements are numbered differently.
    pub(super) fn other_order(&mut self, model: &mut Model, id: u16) -> bool {
        let Some(t) = model.tree(id) else {
            return false;
        };
        let level = self.level(t);
        // In behavioral mode node numbers are not compared, so the order cannot matter.
        if model.behavioral
            || t.other_order.is_none()
            || level == Level::RawLabeled
            || self.swapped.get(&id) == Some(&level)
        {
            return false;
        }
        model.swap_order(id);
        self.swapped.insert(id, level);
        self.retry_extras(id);
        self.raw_stmts.remove(&id);
        self.restored.remove(&id);
        true
    }

    /// Writes tree `id` with its other tail spelling ([`TreeModel::other_tails`]: shared
    /// tails copied into each branch, or joined), once, before it goes raw:
    /// a join may build nodes the original does not run in that order, and copies build
    /// more nodes than an original that shares the tail. The extra idioms and the
    /// statements written raw start over, and each branch order gets another try.
    pub(super) fn copy_tails(&mut self, model: &mut Model, id: u16) -> bool {
        if model
            .tree(id)
            .is_none_or(|t| self.level(t) == Level::RawLabeled)
            || !model.copy_tails(id)
        {
            return false;
        }
        self.swapped.remove(&id);
        self.retry_extras(id);
        self.raw_stmts.remove(&id);
        self.restored.remove(&id);
        true
    }

    /// Moves tree `id` one style down. `false` when it is already at its last style.
    pub(super) fn lower_tree(&mut self, model: &Model, id: u16) -> bool {
        let Some(t) = model.tree(id) else {
            return false;
        };
        let next = match self.level(t) {
            Level::Idiomatic if t.own_sim() => {
                // The extra idioms get another try in the object's context.
                self.retry_extras(id);
                Level::IdiomaticObject
            }
            Level::Idiomatic | Level::IdiomaticObject if t.structured => Level::Raw,
            Level::Idiomatic | Level::IdiomaticObject | Level::Raw => Level::RawLabeled,
            Level::RawLabeled if t.lifecycle.is_some() && !self.standalone.contains(&id) => {
                // Start again as a plain tree, which keeps the header.
                self.standalone.insert(id);
                self.raw_stmts.remove(&id);
                self.swapped.remove(&id);
                if t.body.is_some() {
                    Level::Idiomatic
                } else {
                    Level::RawLabeled
                }
            }
            Level::RawLabeled => return false,
        };
        // Raw code declares the original's locals: only idioms needed more.
        if !next.idiomatic() {
            self.locals.remove(&id);
        }
        self.restored.remove(&id);
        self.styles.insert(id, next);
        true
    }

    /// Moves every tree to its last style. `false` when nothing changed.
    pub(super) fn lower_all(&mut self, model: &Model) -> bool {
        let mut changed = false;
        for t in &model.trees {
            while self.lower_tree(model, t.id) {
                changed = true;
            }
        }
        changed
    }

    /// Lowers whatever generated line `line` (1-based) belongs to: the innermost idiomatic
    /// statement there goes `raw`, otherwise the enclosing tree moves down a style, and
    /// with no line or no tree every tree does.
    /// Leaves the catalog variants out when the compiler rejects them, or rejects the file
    /// at no particular line while they are written. `false` when that cannot help.
    pub(super) fn drop_variants(
        &mut self,
        model: &Model,
        generated: &Generated,
        line: Option<usize>,
        message: &str,
    ) -> bool {
        let at_variant =
            line.is_none_or(|l| generated.variant_lines.contains(&l.saturating_sub(1)));
        if self.variants_off.is_some() || model.variants.is_empty() || !at_variant {
            return false;
        }
        self.variants_off = Some(format!(
            "the compiler rejected the variants: {}",
            message.lines().next().unwrap_or_default()
        ));
        true
    }

    /// Leaves the `strings` members out when the compiler rejects one of them. `false` when
    /// that cannot help.
    pub(super) fn drop_strings(
        &mut self,
        model: &Model,
        generated: &Generated,
        line: Option<usize>,
        message: &str,
    ) -> bool {
        let at_strings = line
            .is_some_and(|l| generated.strings_lines.contains(&l.saturating_sub(1)))
            || (line.is_none() && message.contains("STR#"));
        if self.strings_off.is_some() || model.strings.is_empty() || !at_strings {
            return false;
        }
        self.strings_off = Some(message.lines().next().unwrap_or_default().to_owned());
        true
    }

    pub(super) fn lower_at_line(
        &mut self,
        model: &Model,
        generated: &Generated,
        line: Option<usize>,
    ) -> bool {
        let Some(line) = line else {
            return self.lower_all(model);
        };
        let line = line.saturating_sub(1);
        let innermost = generated
            .stmt_ranges
            .iter()
            .filter(|r| r.start <= line && line <= r.end)
            .min_by_key(|r| r.end - r.start);
        if let Some(r) = innermost {
            return self.raw_stmts.entry(r.tree).or_default().insert(r.stmt)
                || self.lower_tree(model, r.tree);
        }
        match generated.tree_at_line(line) {
            // The caller leaves out a tree that cannot go lower.
            Some(id) => self.lower_tree(model, id),
            None => self.lower_all(model),
        }
    }
}

/// Whether `line` holds `word` as a whole identifier.
pub(super) fn names_word(line: &str, word: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    line.match_indices(word)
        .any(|(at, _)| !line[..at].ends_with(ident) && !line[at + word.len()..].starts_with(ident))
}
