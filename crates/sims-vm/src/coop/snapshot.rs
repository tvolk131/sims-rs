//! The co-op world hash, state fingerprints, snapshots and forks, and restoring them.

use super::*;

/// Auxiliary co-op VM metadata bundled with [`Saved`] bytes in
/// [`Lot::coop_snapshot_bytes`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CoopSnapshotMeta {
    activity_owners: BTreeMap<u16, PlayerId>,
    next_dialog_id: u64,
    active_dialog: Option<DialogId>,
    active_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    frozen_dialog: Option<FrozenDialogTick>,
    pending_speed_sync: bool,
    frames: Frames,
    portrait_anchor: Option<[i8; 2]>,
    build_prices: BuildPrices,
    play_mode: bool,
}

/// Canonical snapshot payload transmitted inside `SnapshotEnvelope::redb_bytes`
/// for mid-game join and drift recovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CoopSnapshotEnvelope {
    saved_bytes: Vec<u8>,
    meta: CoopSnapshotMeta,
}

/// Canonical subset of format-8 unencoded `World` fields plus `Lot`/co-op
/// continuation inputs hashed into [`Lot::coop_world_hash`].
///
/// **A change to these fields bumps `sims_net::PROTOCOL_VERSION`**: peers
/// on two builds would otherwise pass the handshake and then fail every
/// fingerprint check, even on an idle lot.
#[derive(Serialize)]
struct CoopWorldFingerprintTail<'a> {
    world_hash: [u8; 32],
    ticks: u32,
    view_rotation: u8,
    answered: bool,
    asking: Option<(u32, u16)>,
    asking_special_panel: Option<(u32, &'a SpecialPanelRequest)>,
    special_panels: &'a crate::SpecialPanels,
    special_panel_responses: &'a std::collections::VecDeque<crate::SpecialPanelResponse>,
    answers: &'a Answers,
    replay_view_rotation: Option<u8>,
    frames: &'a Frames,
    portrait_anchor: Option<[i8; 2]>,
    build_prices: Option<&'a BuildPrices>,
    play_mode: bool,
    play_fresh: &'a BTreeSet<u16>,
    last_dialog_text: &'a str,
    character_names: &'a BTreeMap<u32, String>,
    generated_portrait_2002: &'a BTreeSet<sims_sim::PortraitFile>,
    made_portrait_head: &'a BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: &'a BTreeSet<u32>,
    loaded_indexed_skeletons: &'a sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    loaded_indexed_suits: &'a sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    loaded_indexed_suit_bones: &'a sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    made_outfits: &'a sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    person_outfits: &'a sims_sim::CowMap<u16, sims_sim::PersonOutfit>,
    scratch_ptr_set: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_set_to_next: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_expression: sims_sim::ScratchPtrBitSerialize<'a>,
    scratch_ptr_arg_slot: sims_sim::ScratchPtrBitSerialize<'a>,
    runtime_added_suits: &'a Vec<String>,
    suit_scan_cache: &'a Option<sims_sim::CowBox<Vec<String>>>,
    family_flags: &'a BTreeMap<i32, u32>,
    activity_owners: Option<&'a BTreeMap<u16, PlayerId>>,
    next_dialog_id: Option<u64>,
    active_dialog: Option<DialogId>,
    active_special_panel: Option<(DialogId, &'a ShownSpecialPanel)>,
    frozen_dialog_digest: Option<[u8; 32]>,
    pending_speed_sync: bool,
    /// The people the next draw refreshes the indicators of: the lot
    /// snapshot carries them (`Saved` format 11).
    indicator_queues: &'a sims_sim::IndicatorQueues,
    /// The length the registry's table of objects keeps past its highest
    /// object (`World::highest_freed`): the lot snapshot carries it
    /// (`Saved` format 13).
    highest_freed: u16,
    /// The text of each text-entry dialog answered and not yet read by its
    /// caller (`sims_sim::Dialogs::texts`): the lot snapshot carries it
    /// (`Saved` format 14).
    dialog_texts: BTreeMap<u16, Vec<String>>,
    /// The non-modal prompt table ([`NonModalPrompts`]).
    non_modal_prompts: Option<&'a NonModalPrompts>,
    /// Live outfit attachment order & winning catalog metadata and
    /// runtime-loaded `.ndx` suit catalog locations (`Saved` format 15).
    loaded_indexed_suit_catalogs: &'a sims_sim::CowBox<BTreeMap<String, String>>,
    person_outfit_meta: BTreeMap<u16, sims_sim::PersonOutfitMeta>,
    /// Non-zero stored animator placement offsets (`+0x8c..+0x94`, `Saved`
    /// format 16).
    animator_offsets: BTreeMap<u16, [sims_core::F32; 3]>,
    /// Pending home-lot return joiner recovery state (`Saved` format 17).
    deferred_joiners: Option<&'a crate::travel::DeferredJoiners>,
}

impl Lot {
    /// Computes a deterministic 32-byte SHA-256 hash covering `World` (format
    /// 32 + format-8 auxiliary tables) and all `Lot`/co-op continuation inputs
    /// (`frames`, `portrait_anchor`, `build_prices`, `answers`, `replay_view`,
    /// `frozen_dialog`, `play_mode`, `play.fresh`, `activity_owners`).
    ///
    /// Pass this digest to `sims_net::LockstepNode::report_local_tick` and
    /// `sims_net::LockstepNode::send_snapshot` so periodic drift detection and
    /// snapshot verification match [`Self::coop_state_fingerprint`] bit-for-bit.
    pub fn coop_world_hash(&self) -> [u8; 32] {
        let w = &self.world;
        let effective_view_rotation = self
            .coop
            .as_ref()
            .map_or(self.view_rotation, CoopVmContext::host_camera_rotation);
        let frozen_dialog_digest = self
            .coop
            .as_ref()
            .and_then(|c| c.frozen_dialog.as_ref())
            .map(FrozenDialogTick::digest);
        let tail = CoopWorldFingerprintTail {
            world_hash: w.hash(),
            ticks: self.ticks,
            view_rotation: effective_view_rotation,
            answered: self.answered,
            asking: self.asking.as_ref().map(|a| (a.shown.tick, a.shown.object)),
            asking_special_panel: self
                .asking_special_panel
                .as_ref()
                .map(|a| (a.shown.tick, &a.shown.request)),
            special_panels: &self.special_panels,
            special_panel_responses: &self.special_panel_responses,
            answers: &self.player,
            replay_view_rotation: self.replay_view.map(|(rot, _)| rot),
            frames: self.coop.as_ref().map_or(&self.frames, |c| &c.frames),
            portrait_anchor: self.coop.as_ref().and_then(|c| c.portrait_anchor),
            build_prices: self.coop.as_ref().map(|c| &c.build_prices),
            play_mode: self.coop.as_ref().is_some_and(|c| c.play_mode),
            play_fresh: &self.play.fresh,
            last_dialog_text: &self.last_dialog_text,
            character_names: &self.character_names,
            generated_portrait_2002: &w.generated_portrait_2002,
            made_portrait_head: &w.made_portrait_head,
            ambiguous_portraits: &w.ambiguous_portraits,
            loaded_indexed_skeletons: &w.loaded_indexed_skeletons,
            loaded_indexed_suits: &w.loaded_indexed_suits,
            loaded_indexed_suit_bones: &w.loaded_indexed_suit_bones,
            made_outfits: &w.made_outfits,
            person_outfits: &w.person_outfits,
            scratch_ptr_set: w.scratch_ptrs.serialize_bit(sims_sim::SCRATCH_PTR_SET),
            scratch_ptr_set_to_next: w
                .scratch_ptrs
                .serialize_bit(sims_sim::SCRATCH_PTR_SET_TO_NEXT),
            scratch_ptr_expression: w
                .scratch_ptrs
                .serialize_bit(sims_sim::SCRATCH_PTR_EXPRESSION),
            scratch_ptr_arg_slot: w.scratch_ptrs.serialize_bit(sims_sim::SCRATCH_PTR_ARG_SLOT),
            runtime_added_suits: &w.runtime_added_suits,
            suit_scan_cache: &w.suit_scan_cache,
            family_flags: &w.family_flags,
            activity_owners: self.coop.as_ref().map(|c| &c.activity_owners),
            next_dialog_id: self.coop.as_ref().map(|c| c.next_dialog_id),
            active_dialog: self.coop.as_ref().and_then(|c| c.active_dialog),
            active_special_panel: self
                .coop
                .as_ref()
                .and_then(|c| c.active_special_panel.as_ref().map(|(id, s)| (*id, s))),
            frozen_dialog_digest,
            pending_speed_sync: self.coop.as_ref().is_some_and(|c| c.pending_speed_sync),
            indicator_queues: &w.indicator_queues,
            highest_freed: w.highest_freed,
            // Each record's own, whatever removals left since the prune.
            dialog_texts: w.dialogs.aligned_texts(),
            non_modal_prompts: self.coop.as_ref().map(|c| &c.non_modal_prompts),
            loaded_indexed_suit_catalogs: &w.loaded_indexed_suit_catalogs,
            person_outfit_meta: w
                .person_outfits
                .iter()
                .map(|(&id, outfit)| (id, outfit.meta()))
                .collect(),
            animator_offsets: w
                .animators
                .iter()
                .filter(|(_, a)| a.offset != [sims_core::F32::ZERO; 3])
                .map(|(&id, a)| (id, a.offset))
                .collect(),
            deferred_joiners: self.deferred_joiners.as_ref(),
        };
        let mut hasher = Sha256::new();
        hasher.update(COOP_WORLD_HASH_DOMAIN);
        sims_sim::hash_postcard(&tail, &mut hasher);
        // The scales the body nodes hold (`World::body_scales`), which the
        // head reads: only when some body is scaled, so a lot with every
        // body at the identity hashes as it did before they were kept.
        if !w.body_scales.is_empty() {
            sims_sim::hash_postcard(&w.body_scales, &mut hasher);
        }
        hasher.finalize().into()
    }

    /// Computes the combined [`StateFingerprint`] matching
    /// `session.combined_fingerprint(self.coop_world_hash())`.
    pub fn coop_state_fingerprint(&self, session: &SessionState) -> StateFingerprint {
        session.combined_fingerprint(self.coop_world_hash())
    }

    /// Encodes a deterministic co-op snapshot payload (`Saved` bytes + co-op VM
    /// metadata) suitable for `sims_net::LockstepNode::send_snapshot` (mid-game
    /// join and drift resync).
    pub fn coop_snapshot_bytes(&self) -> Result<Vec<u8>, SaveError> {
        let saved_bytes = self.save_for_coop()?.encode();
        let meta = match self.coop.as_ref() {
            Some(ctx) => CoopSnapshotMeta {
                activity_owners: ctx.activity_owners.clone(),
                next_dialog_id: ctx.next_dialog_id,
                active_dialog: ctx.active_dialog,
                active_special_panel: ctx.active_special_panel.clone(),
                frozen_dialog: ctx.frozen_dialog.clone(),
                pending_speed_sync: ctx.pending_speed_sync,
                frames: ctx.frames.clone(),
                portrait_anchor: ctx.portrait_anchor,
                build_prices: ctx.build_prices.clone(),
                play_mode: ctx.play_mode,
            },
            None => CoopSnapshotMeta {
                activity_owners: BTreeMap::new(),
                next_dialog_id: 1,
                active_dialog: None,
                active_special_panel: None,
                frozen_dialog: None,
                pending_speed_sync: false,
                frames: self.frames.clone(),
                portrait_anchor: None,
                build_prices: self.default_coop_build_prices(),
                play_mode: false,
            },
        };
        let envelope = CoopSnapshotEnvelope { saved_bytes, meta };
        let body = postcard::to_allocvec(&envelope)
            .map_err(|e| SaveError::Format(format!("encoding co-op snapshot: {e}")))?;
        let mut out = Vec::with_capacity(8 + body.len());
        out.extend_from_slice(COOP_SNAPSHOT_MAGIC);
        out.extend_from_slice(&COOP_SNAPSHOT_VERSION.to_le_bytes());
        out.extend_from_slice(&body);
        // The non-modal prompt table follows the envelope, so a snapshot
        // written before it had one still decodes (the table is then
        // rebuilt from the shown records).
        let scales = &self.world.body_scales;
        let prompts = match self.coop.as_ref() {
            Some(ctx) => Some(ctx.non_modal_prompts.clone()),
            // The scales need the table before them: the one a restore
            // would rebuild from the shown records.
            None if !scales.is_empty() => {
                let mut prompts = NonModalPrompts::default();
                prompts.sync(&self.non_modal_dialogs());
                Some(prompts)
            }
            None => None,
        };
        if let Some(prompts) = prompts {
            let prompts = postcard::to_allocvec(&prompts)
                .map_err(|e| SaveError::Format(format!("encoding co-op snapshot: {e}")))?;
            out.extend_from_slice(&prompts);
        }
        // Then, only when some body is scaled, the scales the body nodes
        // hold (`World::body_scales`), which `Saved` does not: a joiner
        // takes the host's, not the identity a load starts at.
        if !scales.is_empty() {
            let scales = postcard::to_allocvec(scales)
                .map_err(|e| SaveError::Format(format!("encoding co-op snapshot: {e}")))?;
            out.extend_from_slice(&scales);
        }
        Ok(out)
    }

    /// Restores a co-op snapshot emitted via `NodeEvent::ApplySnapshot`
    /// (`redb_bytes` + `session`) onto this lot transactionally: if decoding,
    /// metadata validation, or mid-dialog re-probing fails, `self` is restored
    /// to its previous state unchanged.
    ///
    /// Accepts both [`Self::coop_snapshot_bytes`] envelopes and plain
    /// [`Saved::encode`] bytes (when `session.open_dialogs` is empty).
    pub fn restore_coop_snapshot(
        &mut self,
        bytes: &[u8],
        session: SessionState,
    ) -> Result<(), SaveError> {
        self.restore_coop_snapshot_inner(bytes, session, None)
    }

    /// Transactionally restores a co-op snapshot AND verifies that the
    /// resulting [`StateFingerprint`] matches `expected_fingerprint`, rolling
    /// back `self` unchanged if verification fails.
    pub fn restore_coop_snapshot_verified(
        &mut self,
        bytes: &[u8],
        session: SessionState,
        expected_fingerprint: StateFingerprint,
    ) -> Result<(), SaveError> {
        self.restore_coop_snapshot_inner(bytes, session, Some(expected_fingerprint))
    }

    /// Why this lot can't be forked warm ([`Lot::fork_coop`]) now, if it
    /// can't. A warm fork is an in-memory save, which keeps neither what
    /// the lot waits on nor a Buy or Build cursor, so it needs a co-op lot
    /// that is not halted, waits on no dialog or special panel (neither the
    /// lot nor its context: a dialog answered while paused still holds the
    /// interrupted tick until it runs), and has no active cursor.
    pub fn coop_fork_blocker(&self) -> Option<&'static str> {
        let Some(ctx) = self.coop.as_ref() else {
            return Some("co-op is not attached");
        };
        if self.halted {
            Some("the lot is halted")
        } else if self.has_pending_dialog()
            || ctx.active_dialog.is_some()
            || ctx.active_special_panel.is_some()
            || ctx.frozen_dialog.is_some()
            || !ctx.session.open_dialogs.is_empty()
        {
            Some("the lot waits on a dialog or special panel")
        } else if self.active_buy_cursor.is_some() || self.active_wall_cursor.is_some() {
            Some("a Buy or Build cursor is active")
        } else {
            None
        }
    }

    /// A warm fork of this co-op lot: its in-memory save and a clone of its
    /// co-op context, for [`Lot::restore_coop_fork`]. Refused for the
    /// reasons [`Lot::coop_fork_blocker`] gives.
    pub fn fork_coop(&self) -> Result<CoopFork, SaveError> {
        if let Some(why) = self.coop_fork_blocker() {
            return Err(SaveError::Format(format!("a co-op fork is refused: {why}")));
        }
        Ok(CoopFork {
            saved: self.save_for_coop()?,
            ctx: self.coop.clone().expect("co-op is attached"),
        })
    }

    /// Goes on from `fork`, taken from a co-op lot loaded from the same
    /// install and house, which then steps exactly as the lot it came from.
    ///
    /// Unlike [`Lot::attach_coop_context`], nothing in the context is
    /// applied to the world again (the session's requested speed, its
    /// selections), so a lot at the idle speed its residents left it at
    /// stays there. Unlike [`Lot::restore_coop_snapshot`], nothing is
    /// encoded. As with any restore, Buy and Build undo history is not
    /// carried.
    pub fn restore_coop_fork(&mut self, fork: CoopFork) -> Result<(), SaveError> {
        let CoopFork { saved, ctx } = fork;
        if saved
            .world
            .globals
            .get(GLOBAL_TUTORIAL)
            .copied()
            .unwrap_or(0)
            != 0
        {
            return Err(SaveError::Format(
                "tutorial lots are single-player only and cannot be restored in co-op mode".into(),
            ));
        }
        self.restore(saved)?;
        self.disable_coop_tutorial_and_help();
        self.wait_for_answers();
        self.frames = ctx.frames.clone();
        self.view_rotation = ctx.host_camera_rotation();
        self.coop = Some(ctx);
        Ok(())
    }

    fn restore_coop_snapshot_inner(
        &mut self,
        bytes: &[u8],
        session: SessionState,
        expected_fingerprint: Option<StateFingerprint>,
    ) -> Result<(), SaveError> {
        // 1. Validate envelope, `Saved` payload, and dialog consistency BEFORE
        //    mutating `self`.
        let (saved_bytes, meta, non_modal_prompts, body_scales) = if bytes
            .starts_with(COOP_SNAPSHOT_MAGIC)
        {
            let Some((header, body)) = bytes.split_first_chunk::<8>() else {
                return Err(SaveError::Format("truncated co-op snapshot header".into()));
            };
            let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            if version != COOP_SNAPSHOT_VERSION {
                return Err(SaveError::Format(format!(
                    "unsupported co-op snapshot version {version}, expected {COOP_SNAPSHOT_VERSION}"
                )));
            }
            let (env, rest): (CoopSnapshotEnvelope, _) =
                postcard::take_from_bytes(body).map_err(|e| SaveError::Format(e.to_string()))?;
            let (non_modal_prompts, body_scales) = if rest.is_empty() {
                (None, None)
            } else {
                let (prompts, rest): (NonModalPrompts, _) = postcard::take_from_bytes(rest)
                    .map_err(|e| SaveError::Format(e.to_string()))?;
                let scales = if rest.is_empty() {
                    None
                } else {
                    let (scales, rest) = sims_sim::body_scale::take_body_scales(rest)
                        .map_err(|e| SaveError::Format(format!("body scales: {e}")))?;
                    if !rest.is_empty() {
                        return Err(SaveError::Format(format!(
                            "unexpected {} trailing bytes in co-op snapshot",
                            rest.len()
                        )));
                    }
                    Some(scales)
                };
                (Some(prompts), scales)
            };
            (env.saved_bytes, env.meta, non_modal_prompts, body_scales)
        } else {
            if !session.open_dialogs.is_empty() {
                return Err(SaveError::Format(
                    "raw Saved snapshot lacks co-op dialog metadata required by open session \
                     dialogs"
                        .into(),
                ));
            }
            (
                bytes.to_vec(),
                CoopSnapshotMeta {
                    activity_owners: BTreeMap::new(),
                    next_dialog_id: 1,
                    active_dialog: None,
                    active_special_panel: None,
                    frozen_dialog: None,
                    pending_speed_sync: false,
                    frames: Frames::default(),
                    portrait_anchor: None,
                    build_prices: self.default_coop_build_prices(),
                    play_mode: false,
                },
                None,
                None,
            )
        };

        if meta.active_dialog.is_some() && meta.active_special_panel.is_some() {
            return Err(SaveError::Format(
                "co-op snapshot cannot have both active_dialog and active_special_panel".into(),
            ));
        }
        let meta_active_id = meta
            .active_dialog
            .or_else(|| meta.active_special_panel.as_ref().map(|(id, _)| *id));
        if !session.open_dialogs.is_empty() {
            let Some(active_id) = meta_active_id else {
                return Err(SaveError::Format(
                    "co-op snapshot has open session dialogs without active dialog/panel metadata"
                        .into(),
                ));
            };
            if !session.open_dialogs.contains_key(&active_id) {
                return Err(SaveError::Format(format!(
                    "co-op snapshot active dialog {active_id} missing from session.open_dialogs"
                )));
            }
        } else if meta_active_id.is_some() {
            return Err(SaveError::Format(
                "co-op snapshot has active dialog/panel metadata while session.open_dialogs is \
                 empty"
                    .into(),
            ));
        }

        let saved = Saved::decode(&saved_bytes)?;
        // The body scales are checked against the saved lot, before the
        // restore changes anything of this one.
        if let Some(scales) = &body_scales {
            saved
                .world
                .check_body_scales(scales)
                .map_err(|e| SaveError::Format(format!("co-op snapshot body scales: {e}")))?;
        }

        // 2. Capture rollback checkpoint of all mutable `Lot` fields so any
        //    later failure (including mid-dialog re-probe or fingerprint
        //    mismatch) leaves `self` completely intact.
        let backup_world = self.world.clone();
        let backup_ticks = self.ticks;
        let backup_start = self.start;
        let backup_player = self.player.clone();
        let backup_frames = self.frames.clone();
        let backup_play = self.play.clone();
        let backup_asks = self.asks;
        let backup_view_rotation = self.view_rotation;
        let backup_view_centre = self.view_centre;
        let backup_replay_view = self.replay_view;
        let backup_last_dialog_text = self.last_dialog_text.clone();
        let backup_character_names = self.character_names.clone();
        let backup_lot_name = self.lot_name.clone();
        let backup_lot_description = self.lot_description.clone();
        let backup_halted = self.halted;
        let backup_asking = self.asking.clone();
        let backup_asking_special_panel = self.asking_special_panel.clone();
        let backup_special_panels = self.special_panels.clone();
        let backup_special_panel_responses = self.special_panel_responses.clone();
        let backup_answered = self.answered;
        let backup_answered_emergency = self.answered_emergency;
        let backup_buy_undo = self.buy_undo.clone();
        let backup_buy_redo = self.buy_redo.clone();
        let backup_buy_orphans = self.buy_orphans.clone();
        let backup_active_buy_cursor = self.active_buy_cursor.clone();
        let backup_build_undo = self.build_undo.clone();
        let backup_build_redo = self.build_redo.clone();
        let backup_undo_order = self.undo_order.clone();
        let backup_redo_order = self.redo_order.clone();
        let backup_active_wall_cursor = self.active_wall_cursor.clone();
        let backup_neighborhood_origin = self.neighborhood_origin.clone();
        let backup_coop = self.coop.clone();
        let backup_deferred_offline_sync = self.deferred_offline_sync;
        let backup_deferred_joiners = self.deferred_joiners.clone();
        // `restore_inner` clears these two, so a failed restore puts them
        // back too: the auto-save the simulator still owes its drain
        // (`0x46daa5`) and the trip the shell declined.
        let backup_auto_save_requested = self.auto_save_requested;
        let backup_declined_trip = self.declined_trip.clone();

        let apply_result: Result<(), SaveError> = (|| {
            self.restore_inner(saved, false)?;
            if let Some(scales) = body_scales {
                self.world.body_scales = scales;
            }
            if self
                .world
                .globals
                .get(GLOBAL_TUTORIAL)
                .copied()
                .unwrap_or(0)
                != 0
            {
                return Err(SaveError::Format(
                    "tutorial lots are single-player only and cannot be restored in co-op mode"
                        .into(),
                ));
            }
            self.disable_coop_tutorial_and_help();
            self.wait_for_answers();
            self.frames = meta.frames.clone();

            let probe_frozen = meta.frozen_dialog.clone();
            let probe_session = probe_frozen
                .as_ref()
                .map(|f| f.session.clone())
                .unwrap_or_else(|| session.clone());
            let probe_owners = probe_frozen
                .as_ref()
                .map(|f| f.activity_owners.clone())
                .unwrap_or_else(|| meta.activity_owners.clone());

            let mut ctx = CoopVmContext::new(probe_session);
            ctx.activity_owners = probe_owners;
            ctx.next_dialog_id = meta.next_dialog_id.max(1);
            ctx.active_dialog = meta.active_dialog;
            ctx.active_special_panel = meta.active_special_panel.clone();
            ctx.frozen_dialog = meta.frozen_dialog;
            ctx.pending_speed_sync = meta.pending_speed_sync;
            ctx.frames = meta.frames;
            ctx.portrait_anchor = meta.portrait_anchor;
            ctx.build_prices = meta.build_prices;
            ctx.play_mode = meta.play_mode;
            ctx.non_modal_prompts = non_modal_prompts.clone().unwrap_or_else(|| {
                let mut prompts = NonModalPrompts::default();
                prompts.sync(&self.non_modal_dialogs());
                prompts
            });
            self.deferred_offline_sync = None;
            self.coop = Some(ctx);

            // If the snapshot was captured while a blocking dialog or special
            // panel was awaiting an answer (`Saved` intentionally stores the
            // pre-tick world without `Lot::asking` / `Lot::asking_special_panel`),
            // re-run the tick probe using the exact frozen
            // `(session, activity_owners, free_will)` so `self.asking` /
            // `self.asking_special_panel` and `self.replay_view` match the host
            // identically.
            if (meta.active_dialog.is_some() || meta.active_special_panel.is_some())
                && !self.has_pending_dialog()
                && !self.answered
            {
                if let Some(frozen) = probe_frozen.as_ref()
                    && let Some(slot) = self.world.globals.get_mut(GLOBAL_FREE_WILL)
                {
                    *slot = i16::from(frozen.free_will);
                }
                match self.step_in(meta.play_mode) {
                    Err(StepError::Asking { .. }) => {
                        if meta.active_dialog.is_some() && self.asking.is_none() {
                            return Err(SaveError::Format(
                                "co-op snapshot expected an ordinary blocking dialog on restore, \
                                 but tick asked for a different prompt"
                                    .into(),
                            ));
                        }
                        if let Some((_, expected_shown)) = meta.active_special_panel.as_ref()
                            && self.asking_special_panel.as_ref().map(|a| &a.shown)
                                != Some(expected_shown)
                        {
                            return Err(SaveError::Format(format!(
                                "co-op snapshot expected special panel {expected_shown:?} on \
                                 restore, but tick asked {:?}",
                                self.asking_special_panel.as_ref().map(|a| &a.shown)
                            )));
                        }
                    }
                    Ok(_) => {
                        return Err(SaveError::Format(
                            "co-op snapshot expected an open blocking dialog/panel on restore, \
                             but tick completed without asking"
                                .into(),
                        ));
                    }
                    Err(err) => {
                        return Err(SaveError::Format(format!(
                            "replaying open co-op blocking dialog/panel failed: {err}"
                        )));
                    }
                }
            }
            if (self.answered || self.replay_view.is_some()) && self.world.fires.is_empty() {
                self.probe_answered_emergency(meta.play_mode);
            }

            if let Some(ctx) = self.coop.as_mut() {
                ctx.activity_owners = meta.activity_owners;
                ctx.session = session;
                self.view_rotation = ctx.host_camera_rotation();
            }

            if let Some(expected) = expected_fingerprint {
                let actual = self
                    .coop_state_fingerprint(&self.coop.as_ref().expect("coop installed").session);
                if actual != expected {
                    return Err(SaveError::Format(format!(
                        "restored co-op snapshot fingerprint {actual:?} did not match expected \
                         {expected:?}"
                    )));
                }
            }
            Ok(())
        })();

        if let Err(err) = apply_result {
            self.world = backup_world;
            self.ticks = backup_ticks;
            self.start = backup_start;
            self.player = backup_player;
            self.frames = backup_frames;
            self.play = backup_play;
            self.asks = backup_asks;
            self.view_rotation = backup_view_rotation;
            self.view_centre = backup_view_centre;
            self.replay_view = backup_replay_view;
            self.last_dialog_text = backup_last_dialog_text;
            self.character_names = backup_character_names;
            self.lot_name = backup_lot_name;
            self.lot_description = backup_lot_description;
            self.halted = backup_halted;
            self.asking = backup_asking;
            self.asking_special_panel = backup_asking_special_panel;
            self.special_panels = backup_special_panels;
            self.special_panel_responses = backup_special_panel_responses;
            self.answered = backup_answered;
            self.answered_emergency = backup_answered_emergency;
            self.buy_undo = backup_buy_undo;
            self.buy_redo = backup_buy_redo;
            self.buy_orphans = backup_buy_orphans;
            self.active_buy_cursor = backup_active_buy_cursor;
            self.build_undo = backup_build_undo;
            self.build_redo = backup_build_redo;
            self.undo_order = backup_undo_order;
            self.redo_order = backup_redo_order;
            self.active_wall_cursor = backup_active_wall_cursor;
            self.neighborhood_origin = backup_neighborhood_origin;
            self.coop = backup_coop;
            self.deferred_offline_sync = backup_deferred_offline_sync;
            self.deferred_joiners = backup_deferred_joiners;
            self.auto_save_requested = backup_auto_save_requested;
            self.declined_trip = backup_declined_trip;
            return Err(err);
        }

        Ok(())
    }
}
