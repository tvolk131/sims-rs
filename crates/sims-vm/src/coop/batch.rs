//! Applying a tick's batch of co-op commands, and host failover.

use super::*;

impl Lot {
    /// Executes an authoritative [`AppliedBatch`] (produced by
    /// `LockstepNode::step_next_tick`) against this lot in exact stamped
    /// command order, validating tick and epoch continuity and keeping
    /// `session` synchronized with any VM-validated selections, dialog
    /// answers, script-driven selection changes, or newly opened blocking
    /// modal dialogs.
    pub fn apply_coop_batch(
        &mut self,
        batch: &AppliedBatch,
        session: &mut SessionState,
    ) -> Result<CoopBatchReport, CoopError> {
        let Some(mut ctx) = self.coop.take() else {
            return Err(CoopError::NotAttached);
        };

        // Validate tick and epoch continuity so duplicate or out-of-order
        // externally supplied batches can never execute twice.
        let expected_tick = ctx.session.current_tick.next();
        if batch.tick != expected_tick {
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::UnexpectedTick {
                expected: expected_tick,
                actual: batch.tick,
            }));
        }
        if session.current_tick != batch.tick {
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::UnexpectedTick {
                expected: batch.tick,
                actual: session.current_tick,
            }));
        }
        let batch_has_host_changed = batch
            .commands
            .iter()
            .any(|c| matches!(c.stamped.command, Command::HostChanged { .. }));
        if batch.epoch < ctx.session.epoch {
            let expected = ctx.session.epoch;
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::EpochMismatch {
                expected,
                actual: batch.epoch,
            }));
        }
        if batch.epoch > session.epoch || (!batch_has_host_changed && batch.epoch != session.epoch)
        {
            let expected = session.epoch;
            self.coop = Some(ctx);
            return Err(CoopError::Session(SessionError::EpochMismatch {
                expected,
                actual: batch.epoch,
            }));
        }
        // Reconcile out-of-band host failover (`LockstepNode` host promotion)
        // that may have advanced `session.epoch`, changed `host_id`, and
        // removed unreachable failover candidates before `batch` ran. Reject
        // arbitrary future epochs that are not backed by an actual failover to
        // a known surviving player (or an in-band `HostChanged`).
        if !batch_has_host_changed && session.epoch > ctx.session.epoch {
            let old_host = ctx.session.host_id;
            if session.host_id == old_host || !ctx.session.players.contains_key(&session.host_id) {
                let expected = ctx.session.epoch;
                self.coop = Some(ctx);
                return Err(CoopError::Session(SessionError::EpochMismatch {
                    expected,
                    actual: session.epoch,
                }));
            }
            let _ = ctx.session.promote_host(session.host_id);
            ctx.activity_owners.retain(|_, owner| *owner != old_host);
            // Also remove any unreachable candidates dropped by lockstep
            // failover (preserving players removed by an in-batch `PlayerLeft`
            // so sequential batch replay processes them in exact order).
            let batch_left_players: BTreeSet<PlayerId> = batch
                .commands
                .iter()
                .filter_map(|c| match c.stamped.command {
                    Command::PlayerLeft { player_id, .. } => Some(player_id),
                    _ => None,
                })
                .collect();
            let failover_removed: Vec<PlayerId> = ctx
                .session
                .players
                .keys()
                .copied()
                .filter(|pid| {
                    !session.players.contains_key(pid) && !batch_left_players.contains(pid)
                })
                .collect();
            for gone in failover_removed {
                ctx.session.players.remove(&gone);
                ctx.session.clear_focus_pause_owned_by(gone);
                ctx.activity_owners.retain(|_, owner| *owner != gone);
            }
            ctx.session.epoch = session.epoch;
        } else if batch_has_host_changed && batch.epoch > ctx.session.epoch {
            let old_host = ctx.session.host_id;
            let pre_batch_host = batch
                .commands
                .iter()
                .find_map(|c| match c.stamped.command {
                    Command::HostChanged { .. }
                        if c.stamped.issuer != old_host
                            && ctx.session.players.contains_key(&c.stamped.issuer) =>
                    {
                        Some(c.stamped.issuer)
                    }
                    _ => None,
                })
                .unwrap_or(session.host_id);
            if pre_batch_host == old_host || !ctx.session.players.contains_key(&pre_batch_host) {
                let expected = ctx.session.epoch;
                self.coop = Some(ctx);
                return Err(CoopError::Session(SessionError::EpochMismatch {
                    expected,
                    actual: batch.epoch,
                }));
            }
            let _ = ctx.session.promote_host(pre_batch_host);
            ctx.activity_owners.retain(|_, owner| *owner != old_host);
            let batch_left_players: BTreeSet<PlayerId> = batch
                .commands
                .iter()
                .filter_map(|c| match c.stamped.command {
                    Command::PlayerLeft { player_id, .. } => Some(player_id),
                    _ => None,
                })
                .collect();
            let failover_removed: Vec<PlayerId> = ctx
                .session
                .players
                .keys()
                .copied()
                .filter(|pid| {
                    !session.players.contains_key(pid) && !batch_left_players.contains(pid)
                })
                .collect();
            for gone in failover_removed {
                ctx.session.players.remove(&gone);
                ctx.session.clear_focus_pause_owned_by(gone);
                ctx.activity_owners.retain(|_, owner| *owner != gone);
            }
            ctx.session.epoch = batch.epoch;
        }

        let result = self.execute_coop_batch(batch, &mut ctx, session);
        self.coop = Some(ctx);
        result
    }

    /// Reconciles out-of-band lockstep host failover (`HostPromoted` /
    /// `HostChanged`) into the attached [`CoopVmContext`] immediately when the
    /// session epoch advances, BEFORE any failover snapshot is captured or the
    /// next lockstep tick runs.
    ///
    /// Keeps `ctx.session`, `ctx.activity_owners`, and `self.view_rotation`
    /// aligned with the promoted host's [`SessionState`] so:
    /// - A failover snapshot captured before `T + 1` produces the exact same
    ///   [`Self::coop_world_hash`] on the promoted host and on the restoring
    ///   peer (even when the old and new hosts had different camera rotations).
    /// - Departed players' `activity_owners` entries are pruned identically on
    ///   both the promoted host and peers resuming via snapshot or same-tick
    ///   continuation.
    pub fn reconcile_coop_failover(&mut self, session: &SessionState) {
        let Some(ctx) = self.coop.as_mut() else {
            return;
        };
        if session.epoch <= ctx.session.epoch {
            return;
        }
        let old_host = ctx.session.host_id;
        if session.host_id == old_host || !ctx.session.players.contains_key(&session.host_id) {
            return;
        }
        let _ = ctx.session.promote_host(session.host_id);
        ctx.activity_owners.retain(|_, owner| *owner != old_host);
        let failover_removed: Vec<PlayerId> = ctx
            .session
            .players
            .keys()
            .copied()
            .filter(|pid| !session.players.contains_key(pid))
            .collect();
        for gone in failover_removed {
            ctx.session.players.remove(&gone);
            ctx.session.clear_focus_pause_owned_by(gone);
            ctx.activity_owners.retain(|_, owner| *owner != gone);
        }
        ctx.session.epoch = session.epoch;
        self.view_rotation = ctx.host_camera_rotation();
    }

    /// Convenience wrapper when this [`Lot`] owns its [`SessionState`]
    /// directly: applies `batch` to `self.coop.session` and executes it.
    pub fn apply_coop_tick_batch(
        &mut self,
        batch: &TickBatch,
    ) -> Result<CoopBatchReport, CoopError> {
        let Some(mut ctx) = self.coop.take() else {
            return Err(CoopError::NotAttached);
        };
        let mut session = ctx.session.clone();
        let applied = match session.apply_batch(batch) {
            Ok(applied) => applied,
            Err(err) => {
                self.coop = Some(ctx);
                return Err(CoopError::Session(err));
            }
        };
        let result = self.execute_coop_batch(&applied, &mut ctx, &mut session);
        ctx.session = session;
        self.coop = Some(ctx);
        result
    }

    /// Whether the lot is currently waiting on either an ordinary modal dialog
    /// or a special panel (`Dialog` kinds `5..=15`).
    pub(super) fn has_pending_dialog(&self) -> bool {
        self.asking.is_some() || self.asking_special_panel.is_some()
    }

    fn execute_coop_batch(
        &mut self,
        batch: &AppliedBatch,
        ctx: &mut CoopVmContext,
        session: &mut SessionState,
    ) -> Result<CoopBatchReport, CoopError> {
        // Ensure local `self.frames` always matches the authoritative co-op
        // frame schedule before running commands or stepping.
        self.frames = ctx.frames.clone();

        // Start from the exact pre-batch session and replay every command
        // sequentially in host-stamped order so early commands never observe
        // future commands in the same batch and VM-rejected selections/dialog
        // answers never clobber valid state.
        let mut running_session = ctx.session.clone();
        // Track active emergencies across the entire batch, including any fire
        // registered in a suspended mid-tick dialog snapshot (`self.asking` /
        // `self.asking_special_panel`) before `AnswerBlockingDialog` clears it
        // to replay the tick.
        let mut emergency_seen = self.has_active_emergency();
        self.enforce_emergency_live_mode_if(emergency_seen, &mut running_session);
        ctx.session = running_session.clone();

        let mut command_results = Vec::with_capacity(batch.commands.len());
        let mut script_changes: BTreeMap<PlayerId, Option<u16>> = BTreeMap::new();
        let mut command_sounds = Vec::new();
        let mut command_ui_effects = Vec::new();
        let mut command_masks_rebuilt = 0u8;
        let mut command_non_modal_shown = Vec::new();
        ctx.removals.clear();
        for item in &batch.commands {
            let stamped = &item.stamped;
            emergency_seen |= self.has_active_emergency();
            let status = self.execute_single_coop_command(
                batch.tick,
                stamped,
                ctx,
                &mut running_session,
                &mut script_changes,
                emergency_seen,
                &mut command_sounds,
                &mut command_ui_effects,
                &mut command_masks_rebuilt,
                &mut command_non_modal_shown,
            );
            // A command's deletions (a sale) are kept as it commits, so a
            // step that fails later loses none of them.
            self.removed.append(&mut ctx.removals);
            emergency_seen |= self.has_active_emergency();
            command_results.push((stamped.clone(), status));
        }

        running_session.current_tick = batch.tick;
        self.sanitize_session_selections(&mut running_session);
        self.enforce_emergency_live_mode_if(
            emergency_seen || self.has_active_emergency(),
            &mut running_session,
        );
        ctx.session = running_session.clone();

        // Sync globals, mode, pause, host camera, and host plumbob when not
        // frozen on a dialog tick (best-effort so callback errors never strand
        // VM tick continuity behind lockstep).
        if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
            let apply_speed = ctx.pending_speed_sync;
            let before_sync = snapshot_selections(&ctx.session);
            self.sync_world_from_session_best_effort(ctx, apply_speed);
            record_selection_deltas(&before_sync, &ctx.session, &mut script_changes);
            running_session = ctx.session.clone();
            ctx.pending_speed_sync = false;
        }
        // So are a mode change's (leaving Buy Mode purges what was sold).
        self.removed.append(&mut ctx.removals);

        let mut stepped = false;
        let mut update = None;
        let mut opened_dialog = None;
        let mut opened_special_panel = None;

        if !running_session.is_paused() && !self.has_pending_dialog() {
            let play_mode = ctx.play_mode;
            let was_frozen = ctx.frozen_dialog.is_some();
            let frozen = ctx
                .frozen_dialog
                .clone()
                .unwrap_or_else(|| FrozenDialogTick {
                    session: running_session.clone(),
                    activity_owners: ctx.activity_owners.clone(),
                    free_will: running_session.config.free_will,
                    intervening_selections: BTreeSet::new(),
                });

            // Build the exact step context from `frozen` so live replay and
            // snapshot restore execute with bit-for-bit identical pre-tick
            // inputs (session, activity_owners, free_will).
            let mut step_ctx = ctx.clone();
            step_ctx.session = frozen.session.clone();
            step_ctx.activity_owners = frozen.activity_owners.clone();
            if let Some(slot) = self.world.globals.get_mut(GLOBAL_FREE_WILL) {
                *slot = i16::from(frozen.free_will);
            }

            let pre_step_selections = snapshot_selections(&step_ctx.session);

            // Install `step_ctx` on `self.coop` so `step_in` threads it into
            // `Interpreter` and rolls it back atomically on `Stop::Asks`.
            self.coop = Some(step_ctx);
            let step_result = self.step_in(play_mode);
            let updated_step_ctx = self.coop.take().unwrap_or_else(|| ctx.clone());

            match step_result {
                Ok(upd) => {
                    stepped = true;
                    ctx.frozen_dialog = None;

                    if was_frozen {
                        // Explicit merge policy after replaying an interrupted
                        // dialog tick:
                        // 1. Apply any new activity_owners created during the
                        //    replayed tick that weren't removed by departures.
                        for (&obj_id, &owner) in &updated_step_ctx.activity_owners {
                            if running_session.players.contains_key(&owner)
                                && !ctx.activity_owners.contains_key(&obj_id)
                            {
                                ctx.activity_owners.insert(obj_id, owner);
                            }
                        }
                        // 2. For every player whose selection was rewritten by
                        //    a script during the replayed tick, apply the
                        //    script's new selection ONLY if that player did not
                        //    issue an accepted `SelectPerson` while the tick
                        //    was frozen (even if they reselected the original
                        //    Sim or switched away and back).
                        for (&pid, post_player) in &updated_step_ctx.session.players {
                            let pre_sel = pre_step_selections.get(&pid).copied().flatten();
                            let post_sel = post_player.selected_sim;
                            if post_sel != pre_sel
                                && !frozen.intervening_selections.contains(&pid)
                                && let Some(live_player) = running_session.players.get_mut(&pid)
                            {
                                live_player.selected_sim = post_sel;
                                script_changes.insert(pid, post_sel);
                            }
                        }
                    } else {
                        ctx.activity_owners = updated_step_ctx.activity_owners;
                        record_selection_deltas(
                            &pre_step_selections,
                            &updated_step_ctx.session,
                            &mut script_changes,
                        );
                        running_session = updated_step_ctx.session;
                    }

                    // Prune deleted objects from both `ctx.activity_owners` and
                    // `running_session` selections.
                    let before_prune = snapshot_selections(&running_session);
                    ctx.session = running_session.clone();
                    for &removed_id in &upd.removed {
                        ctx.remove_object(removed_id);
                    }
                    running_session = ctx.session.clone();
                    self.sanitize_session_selections(&mut running_session);
                    self.enforce_emergency_live_mode(&mut running_session);
                    record_selection_deltas(&before_prune, &running_session, &mut script_changes);
                    ctx.session = running_session.clone();

                    // Reconcile all post-replay / intervening session state
                    // (`FreeWill`, `Mode`, `Pause`, `HostCamera`,
                    // `HostPlumbob`, plus `Speed` ONLY if an explicit
                    // `Command::SetSpeed` arrived while frozen so residential
                    // idle-speed transitions from the replayed tick are never
                    // overwritten).
                    let apply_speed = ctx.pending_speed_sync;
                    let before_post = snapshot_selections(&ctx.session);
                    self.sync_world_from_session_best_effort(ctx, apply_speed);
                    record_selection_deltas(&before_post, &ctx.session, &mut script_changes);
                    running_session = ctx.session.clone();
                    ctx.pending_speed_sync = false;
                    ctx.non_modal_prompts.sync(&self.non_modal_dialogs());

                    update = Some(upd);
                }
                Err(StepError::Asking { .. }) => {
                    if let Some(asking) = self.asking.as_ref() {
                        let dialog_id = DialogId(ctx.next_dialog_id);
                        ctx.next_dialog_id = ctx.next_dialog_id.saturating_add(1);
                        ctx.active_dialog = Some(dialog_id);
                        ctx.active_special_panel = None;
                        // Preserve the ORIGINAL frozen pre-tick context across
                        // every dialog or special panel in this interrupted tick.
                        if ctx.frozen_dialog.is_none() {
                            ctx.frozen_dialog = Some(frozen);
                        }
                        let shown = asking.shown.clone();
                        running_session.open_blocking_dialog(dialog_id, shown.object, batch.tick);
                        ctx.session = running_session.clone();
                        opened_dialog = Some((dialog_id, shown));
                    } else if let Some(asking_sp) = self.asking_special_panel.as_ref() {
                        let dialog_id = DialogId(ctx.next_dialog_id);
                        ctx.next_dialog_id = ctx.next_dialog_id.saturating_add(1);
                        let shown = asking_sp.shown.clone();
                        ctx.active_dialog = None;
                        ctx.active_special_panel = Some((dialog_id, shown.clone()));
                        if ctx.frozen_dialog.is_none() {
                            ctx.frozen_dialog = Some(frozen);
                        }
                        running_session.open_blocking_dialog(
                            dialog_id,
                            shown.request.caller_object().unwrap_or(0),
                            batch.tick,
                        );
                        ctx.session = running_session.clone();
                        opened_special_panel = Some((dialog_id, shown));
                    }
                }
                Err(err) => {
                    *session = running_session;
                    ctx.session = session.clone();
                    return Err(CoopError::Step(err));
                }
            }
        }

        // A batch with no tick (paused, or waiting on a dialog) may still
        // have answered a prompt: the caller's next shown record, if any,
        // gets its number now, so it can be answered before the game goes
        // on. An answer later in the same batch to the prompt just ended
        // already found none.
        if !stepped {
            ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
        }

        // Write our exact sequentially-validated session back to the caller.
        *session = running_session;
        ctx.session = session.clone();

        let script_selection_changes: Vec<(PlayerId, Option<u16>)> =
            script_changes.into_iter().collect();

        // The step's deletions reach the UI through `update.ui_effects`.
        ctx.removals.clear();

        // Install `ctx` briefly so `coop_world_hash` includes all `ctx` metadata.
        self.coop = Some(ctx.clone());
        let world_hash = self.coop_world_hash();
        let _ = self.coop.take();
        let state_fingerprint = session.combined_fingerprint(world_hash);

        Ok(CoopBatchReport {
            tick: batch.tick,
            stepped,
            update,
            opened_dialog,
            opened_special_panel,
            command_results,
            script_selection_changes,
            command_sounds,
            command_ui_effects,
            command_masks_rebuilt,
            command_non_modal_shown,
            world_hash,
            state_fingerprint,
        })
    }

    /// Answers `caller`'s shown non-modal record if it still has
    /// `operands`, ending its prompt ([`NonModalPrompts`]).
    pub(super) fn answer_non_modal_command(
        &mut self,
        ctx: &mut CoopVmContext,
        caller: u16,
        operands: [u8; 8],
        answer: &DialogAnswer,
    ) -> CoopCommandStatus {
        match self.answer_non_modal_in_coop(caller, operands, answer.status, answer.text.clone()) {
            Ok(()) => {
                ctx.non_modal_prompts.answered(caller);
                CoopCommandStatus::Applied
            }
            // Answered first by another player, closed by its caller, or
            // shown again with other operands.
            Err(NonModalAnswerError::NotShown { .. } | NonModalAnswerError::Replaced { .. }) => {
                CoopCommandStatus::IgnoredBySession(CommandIgnoreReason::DialogAlreadyAnswered)
            }
            Err(err) => CoopCommandStatus::Refused(err.to_string()),
        }
    }
}
