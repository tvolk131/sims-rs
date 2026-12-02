//! Executing one co-op command: dialogs, event owner icons, the interpreter and mode changes.

use super::*;

impl Lot {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_single_coop_command(
        &mut self,
        tick: Tick,
        stamped: &StampedCommand,
        ctx: &mut CoopVmContext,
        session: &mut SessionState,
        script_changes: &mut BTreeMap<PlayerId, Option<u16>>,
        emergency_active: bool,
        command_sounds: &mut Vec<crate::SoundEvent>,
        command_ui_effects: &mut Vec<crate::UiEffectEvent>,
        command_masks_rebuilt: &mut u8,
        command_non_modal_shown: &mut Vec<u16>,
    ) -> CoopCommandStatus {
        let issuer = stamped.issuer;
        match &stamped.command {
            Command::SelectPerson { sim_id } => {
                if !session.players.contains_key(&issuer) {
                    return CoopCommandStatus::RejectedBySession(
                        CommandRejectReason::UnknownIssuer,
                    );
                }
                if let Some(id) = *sim_id
                    && !self
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.person.is_some())
                {
                    // Validate BEFORE mutating `session` so an invalid
                    // selection never clobbers a prior valid selection.
                    return CoopCommandStatus::Refused(format!(
                        "object {id} is not a person on the lot"
                    ));
                }
                let prev_sim = session.players.get(&issuer).and_then(|p| p.selected_sim);
                if let Some(player) = session.players.get_mut(&issuer) {
                    player.selected_sim = *sim_id;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                    && issuer == session.host_id
                {
                    let before = snapshot_selections(&ctx.session);
                    if let Err(err) = self.sync_host_plumbob_with_coop(ctx) {
                        // Roll back the failed host selection atomically so a
                        // callback fault (e.g. occupied indicator slot) never
                        // strands batch tick continuity.
                        if let Some(player) = session.players.get_mut(&issuer) {
                            player.selected_sim = prev_sim;
                        }
                        ctx.session = session.clone();
                        return CoopCommandStatus::Refused(err.to_string());
                    }
                    record_selection_deltas(&before, &ctx.session, script_changes);
                    *session = ctx.session.clone();
                } else if let Some(frozen) = ctx.frozen_dialog.as_mut() {
                    frozen.intervening_selections.insert(issuer);
                }
                CoopCommandStatus::Applied
            }
            Command::AnswerBlockingDialog { dialog_id, answer } => {
                if !session.players.contains_key(&issuer) {
                    return CoopCommandStatus::RejectedBySession(
                        CommandRejectReason::UnknownIssuer,
                    );
                }
                if !session.open_dialogs.contains_key(dialog_id) {
                    return CoopCommandStatus::IgnoredBySession(
                        CommandIgnoreReason::DialogAlreadyAnswered,
                    );
                }
                if ctx
                    .active_special_panel
                    .as_ref()
                    .is_some_and(|(id, _)| id == dialog_id)
                {
                    if self.asking_special_panel.is_none() {
                        ctx.active_special_panel = None;
                        session.open_dialogs.remove(dialog_id);
                        ctx.session = session.clone();
                        return CoopCommandStatus::Refused(
                            "lot is not waiting on a special panel".to_string(),
                        );
                    }
                    let response = match dialog_answer_to_special_panel_response(answer) {
                        Ok(response) => response,
                        Err(msg) => return CoopCommandStatus::Refused(msg),
                    };
                    return match self.answer_special_panel_inner(response, false) {
                        Ok(()) => {
                            if !self.answered_emergency
                                && self.world.fires.is_empty()
                                && self.player.len() + self.special_panel_responses.len() > 1
                            {
                                let prev_coop = self.coop.replace(ctx.clone());
                                self.probe_answered_emergency(ctx.play_mode);
                                self.coop = prev_coop;
                            }
                            session.open_dialogs.remove(dialog_id);
                            ctx.active_special_panel = None;
                            ctx.session = session.clone();
                            CoopCommandStatus::DialogAnswered {
                                dialog_id: *dialog_id,
                                winner: issuer,
                            }
                        }
                        Err(SpecialPanelAnswerError::WrongResponse {
                            expected_kind,
                            given,
                        }) => CoopCommandStatus::Refused(format!(
                            "special panel {dialog_id} (kind {expected_kind}) does not accept {given:?}"
                        )),
                        Err(err) => CoopCommandStatus::Refused(err.to_string()),
                    };
                }
                if ctx.active_dialog != Some(*dialog_id) {
                    return CoopCommandStatus::Refused(format!(
                        "no active blocking dialog matching {dialog_id}"
                    ));
                }
                let Some(asking) = self.asking.as_ref() else {
                    ctx.active_dialog = None;
                    session.open_dialogs.remove(dialog_id);
                    ctx.session = session.clone();
                    return CoopCommandStatus::Refused(
                        "lot is not waiting on a dialog".to_string(),
                    );
                };
                // Validate button status BEFORE removing `dialog_id` from
                // `session.open_dialogs` so an invalid answer leaves the dialog
                // open for a later valid answer in the SAME batch!
                let offered = asking.shown.answers;
                if !offered.contains(&answer.status) {
                    return CoopCommandStatus::Refused(format!(
                        "dialog {dialog_id} offers {offered:?}, not {}",
                        answer.status
                    ));
                }
                let vm_answer = Answer {
                    status: answer.status,
                    bitmap_id: answer.bitmap_id,
                    text: answer.text.clone(),
                };
                match self.answer_inner(vm_answer, false) {
                    Ok(()) => {
                        if !self.answered_emergency
                            && self.world.fires.is_empty()
                            && self.player.len() + self.special_panel_responses.len() > 1
                        {
                            let prev_coop = self.coop.replace(ctx.clone());
                            self.probe_answered_emergency(ctx.play_mode);
                            self.coop = prev_coop;
                        }
                        session.open_dialogs.remove(dialog_id);
                        ctx.active_dialog = None;
                        ctx.session = session.clone();
                        CoopCommandStatus::DialogAnswered {
                            dialog_id: *dialog_id,
                            winner: issuer,
                        }
                    }
                    Err(AnswerError::NotOffered { answer, offered }) => CoopCommandStatus::Refused(
                        format!("dialog {dialog_id} offers {offered:?}, not {answer}"),
                    ),
                    Err(err) => CoopCommandStatus::Refused(err.to_string()),
                }
            }
            Command::SetCameraRotation { rotation } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if issuer == session.host_id
                    && ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                {
                    self.set_view_rotation(rotation.quarter_turns());
                }
                CoopCommandStatus::Applied
            }
            Command::SetMode { mode } => {
                if matches!(mode, PlayerMode::Buy | PlayerMode::Build) {
                    if !session.players.contains_key(&issuer) {
                        return CoopCommandStatus::RejectedBySession(
                            CommandRejectReason::UnknownIssuer,
                        );
                    }
                    if emergency_active || self.has_active_emergency() {
                        return CoopCommandStatus::Refused(
                            "Buy/Build mode is unavailable during an active fire".into(),
                        );
                    }
                    if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                        return CoopCommandStatus::IgnoredWhileDialogPending;
                    }
                }
                let prev_mode = session.players.get(&issuer).map(|p| p.mode);
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    let target_mode = player_mode_to_panel_mode(session.effective_mode());
                    if self.mode() != target_mode {
                        let before = snapshot_selections(&ctx.session);
                        if let Err(err) = self.set_mode_with_coop(target_mode, ctx) {
                            if let (Some(prev), Some(player)) =
                                (prev_mode, session.players.get_mut(&issuer))
                            {
                                player.mode = prev;
                            }
                            ctx.session = session.clone();
                            return CoopCommandStatus::Refused(err.to_string());
                        }
                        record_selection_deltas(&before, &ctx.session, script_changes);
                        *session = ctx.session.clone();
                    }
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::SetPaused { .. }
            | Command::AcquireFocusPause { .. }
            | Command::ReleaseFocusPause { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::SetSpeed { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    self.world.set_speed(i32::from(session.time.speed.value()));
                    ctx.pending_speed_sync = false;
                } else {
                    ctx.pending_speed_sync = true;
                }
                CoopCommandStatus::Applied
            }
            Command::SetFreeWill { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                // While a blocking dialog tick is frozen, keep pre-tick
                // `world.globals[30]` untouched so replay and snapshot probes
                // run the exact tick that asked; post-replay sync writes the
                // updated `session.config.free_will`.
                if ctx.frozen_dialog.is_none()
                    && !self.has_pending_dialog()
                    && !self.answered
                    && let Err(err) = self.set_free_will(session.config.free_will)
                {
                    return CoopCommandStatus::Refused(err.to_string());
                }
                CoopCommandStatus::Applied
            }
            Command::SetHostSpeedLock { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                CoopCommandStatus::Applied
            }
            Command::PlayerJoined { player_id, .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if let Some(player) = session.players.get_mut(player_id)
                    && let Some(sim_id) = player.selected_sim
                    && !self
                        .world
                        .objects
                        .get(&sim_id)
                        .is_some_and(|o| o.person.is_some())
                {
                    player.selected_sim = None;
                }
                ctx.session = session.clone();
                CoopCommandStatus::Applied
            }
            Command::PlayerLeft { player_id, .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.activity_owners.retain(|_, owner| owner != player_id);
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    let target_mode = player_mode_to_panel_mode(session.effective_mode());
                    if self.mode() != target_mode {
                        let before = snapshot_selections(&ctx.session);
                        if self.set_mode_with_coop(target_mode, ctx).is_ok() {
                            record_selection_deltas(&before, &ctx.session, script_changes);
                            *session = ctx.session.clone();
                        }
                    }
                    sync_pause_global(&mut self.world, session.is_paused());
                }
                CoopCommandStatus::Applied
            }
            Command::HostChanged { .. } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                ctx.session = session.clone();
                if ctx.frozen_dialog.is_none() && !self.has_pending_dialog() && !self.answered {
                    self.set_view_rotation(ctx.host_camera_rotation());
                    let before = snapshot_selections(&ctx.session);
                    if self.sync_host_plumbob_with_coop(ctx).is_ok() {
                        record_selection_deltas(&before, &ctx.session, script_changes);
                        *session = ctx.session.clone();
                    } else if let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED) {
                        *slot = ctx
                            .session
                            .players
                            .get(&ctx.session.host_id)
                            .and_then(|p| p.selected_sim)
                            .map_or(0, |id| id as i16);
                    }
                }
                CoopCommandStatus::Applied
            }
            Command::AnswerNonModalDialog {
                caller,
                operands,
                answer,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                // Between ticks, as `0x4370be` answers a press: not while a
                // modal dialog or special panel holds the tick.
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                self.answer_non_modal_command(ctx, *caller, *operands, answer)
            }
            Command::AnswerNonModalPrompt {
                prompt,
                caller,
                operands,
                answer,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                // Only the prompt the player saw: not one its caller shows
                // again after another player's answer, nor another.
                if ctx.non_modal_prompts.prompt(*caller, *operands) != Some(*prompt) {
                    return CoopCommandStatus::IgnoredBySession(
                        CommandIgnoreReason::DialogAlreadyAnswered,
                    );
                }
                self.answer_non_modal_command(ctx, *caller, *operands, answer)
            }
            Command::SimActionPick {
                sim_id,
                target_id,
                menu_index,
                joining,
                args,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if self.mode() != PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot queue Sim actions while lot is in Buy/Build mode".into(),
                    );
                }
                let Ok(menu) = u32::try_from(*menu_index) else {
                    return CoopCommandStatus::Refused(format!("negative menu index {menu_index}"));
                };
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status =
                    self.execute_coop_pick(issuer, *sim_id, *target_id, menu, *joining, *args, ctx);
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::SimActionCancel {
                sim_id,
                interaction_uid,
            } => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if self.mode() != PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot cancel Sim actions while lot is in Buy/Build mode".into(),
                    );
                }
                let resolved_uid = match resolve_cancel_uid(&self.world, *sim_id, *interaction_uid)
                {
                    Ok(Some(uid)) => uid,
                    Ok(None) => {
                        return CoopCommandStatus::CancelledInteraction { counted: false };
                    }
                    Err(msg) => return CoopCommandStatus::Refused(msg),
                };
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = match self.cancel_with_coop(*sim_id, resolved_uid, ctx) {
                    Ok(counted) => CoopCommandStatus::CancelledInteraction { counted },
                    Err(err) => CoopCommandStatus::Refused(err.to_string()),
                };
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::BuyBuild(edit) => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                if emergency_active || self.has_active_emergency() {
                    return CoopCommandStatus::Refused(
                        "Buy/Build edits are unavailable during an active fire".into(),
                    );
                }
                let issuer_mode = session
                    .players
                    .get(&issuer)
                    .map(|p| p.mode)
                    .unwrap_or(PlayerMode::Live);
                let (mode_allowed, expected_mode_desc) = match edit {
                    BuyBuildEdit::BuyObject { .. } => (issuer_mode == PlayerMode::Buy, "Buy"),
                    BuyBuildEdit::MoveObject { .. } | BuyBuildEdit::SellObject { .. } => (
                        matches!(issuer_mode, PlayerMode::Buy | PlayerMode::Build),
                        "Buy or Build",
                    ),
                    BuyBuildEdit::PlaceWall { .. }
                    | BuyBuildEdit::RemoveWall { .. }
                    | BuyBuildEdit::SetFloorTile { .. }
                    | BuyBuildEdit::SetWallpaper { .. }
                    | BuyBuildEdit::SetTerrainHeight { .. } => {
                        (issuer_mode == PlayerMode::Build, "Build")
                    }
                };
                if !mode_allowed {
                    return CoopCommandStatus::Refused(format!(
                        "{issuer} must be in {expected_mode_desc} mode to execute this edit \
                         (currently {issuer_mode:?}, tick {tick})"
                    ));
                }
                if self.mode() == PanelMode::Live {
                    return CoopCommandStatus::Refused(
                        "cannot execute Buy/Build edits while lot is in Live mode".into(),
                    );
                }
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = self.execute_coop_buy_build(edit, ctx);
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
            Command::TriggerEventOwnerIcon => {
                if let Err(status) = apply_session_command(session, stamped) {
                    return status;
                }
                if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
                    return CoopCommandStatus::IgnoredWhileDialogPending;
                }
                ctx.session = session.clone();
                let before = snapshot_selections(&ctx.session);
                let status = self.execute_coop_event_owner_icon(
                    issuer,
                    ctx,
                    command_sounds,
                    command_ui_effects,
                    command_masks_rebuilt,
                    command_non_modal_shown,
                );
                record_selection_deltas(&before, &ctx.session, script_changes);
                *session = ctx.session.clone();
                status
            }
        }
    }

    fn execute_coop_event_owner_icon(
        &mut self,
        issuer: PlayerId,
        ctx: &mut CoopVmContext,
        command_sounds: &mut Vec<crate::SoundEvent>,
        command_ui_effects: &mut Vec<crate::UiEffectEvent>,
        command_masks_rebuilt: &mut u8,
        command_non_modal_shown: &mut Vec<u16>,
    ) -> CoopCommandStatus {
        let owner = self.world.event_owner;
        if owner == 0 {
            return CoopCommandStatus::Applied;
        }
        let Some(owner_obj) = self.world.objects.get(&owner) else {
            return CoopCommandStatus::Applied;
        };
        let Some(def) =
            crate::interpreter::object_definition(&self.catalog, &self.world, owner_obj.guid)
        else {
            return CoopCommandStatus::Applied;
        };
        let tree = match self
            .program
            .named_tree(def.resource, crate::boot::SHOW_SITUATION_INFO_TREE)
        {
            Ok(Some(tree)) => tree,
            Ok(None) => return CoopCommandStatus::Applied,
            Err(message) => {
                return CoopCommandStatus::Refused(format!(
                    "event icon named tree lookup failed: {message}"
                ));
            }
        };
        let mode_before = self.mode();
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = std::cell::Cell::new(0u8);
        let character_names = RefCell::new(self.character_names.clone());
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            dialog_text: Some(&dialog_text),
            special_panels: Some(&special_panels),
            live_pip: true,
            ..self.coop_interpreter(&sounds, &character_names, &coop_cell)
        };
        let mut world = self.world.clone();
        let prev_dialogs = world.dialogs.records.len();
        if let Err(fault) =
            interpreter.run_tree(&mut world, owner, tree, 0, &[], crate::TURN_BUDGET)
        {
            return CoopCommandStatus::Refused(format!("{fault}"));
        }
        let mut promoted_callers = Vec::new();
        if ctx.play_mode {
            for record in &mut world.dialogs.records[prev_dialogs..] {
                let kind = record.operands[5] & 0x7f;
                if record.status == 0
                    && !crate::primitives::dialog::modal(&record.operands)
                    && kind <= 4
                {
                    record.status = 1; // SHOWN
                    promoted_callers.push(record.caller);
                }
            }
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        self.last_dialog_text = dialog_text.into_inner();
        self.special_panels = special_panels.into_inner();
        *ctx = coop_cell.into_inner();
        // Deletions inside this callback already cleared co-op references at
        // deletion time (`removal.rs:569`) and reach the UI once in order via
        // `command_ui_effects` (`UiEffectEvent::Removed`), so drop the legacy
        // `ctx.removals` copy to avoid double-delivery.
        ctx.removals.clear();
        if !promoted_callers.is_empty() {
            // Invalidate any replaced prompt ID for each promoted caller and
            // assign fresh IDs immediately before the next stamped command in
            // this batch executes.
            for &caller in &promoted_callers {
                ctx.non_modal_prompts.answered(caller);
            }
            ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
            command_non_modal_shown.extend(promoted_callers);
        }
        // Propagate any callback-driven mode transition into authoritative
        // session state so batch reconciliation preserves it deterministically.
        let mode_after = self.mode();
        if mode_after != mode_before {
            match mode_after {
                PanelMode::Live | PanelMode::Camera => {
                    for player in ctx.session.players.values_mut() {
                        if matches!(player.mode, PlayerMode::Buy | PlayerMode::Build) {
                            player.mode = PlayerMode::Live;
                        }
                    }
                }
                PanelMode::Buy if !self.has_active_emergency() => {
                    if let Some(player) = ctx.session.players.get_mut(&issuer) {
                        player.mode = PlayerMode::Buy;
                    }
                }
                PanelMode::Build if !self.has_active_emergency() => {
                    if let Some(player) = ctx.session.players.get_mut(&issuer) {
                        player.mode = PlayerMode::Build;
                    }
                }
                _ => {}
            }
        }
        command_sounds.extend(sounds.into_inner());
        command_ui_effects.extend(ui_effects.into_inner());
        *command_masks_rebuilt |= masks_rebuilt.get();
        CoopCommandStatus::Applied
    }

    /// The controlled family's members for a co-op interpreter when global 9
    /// is 0. A lot loaded with family number 0 holds the family numbered 0
    /// (0x428041 at 0x42827c..0x42830d). When the World keeps that family,
    /// `None` lets each reader look it up live (`family_zero_members`), as
    /// the solo arrival path (0x4f1c87..0x4f1cec) refills it; otherwise the
    /// family is empty, as on an unoccupied lot.
    pub(super) fn coop_active_family(&self) -> Option<&'static [u32]> {
        (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..])
    }

    /// Constructs a co-op [`Interpreter`] with `coop` attached, host camera
    /// rotation from `coop`, and `view_centre: None` (so local camera panning
    /// never leaks into shared simulation callbacks).
    pub(super) fn coop_interpreter<'a>(
        &'a self,
        sounds: &'a RefCell<Vec<crate::SoundEvent>>,
        character_names: &'a RefCell<BTreeMap<u32, String>>,
        coop: &'a RefCell<CoopVmContext>,
    ) -> Interpreter<'a> {
        let host_rotation = coop.borrow().host_camera_rotation();
        Interpreter {
            sounds: Some(sounds),
            view_rotation: host_rotation,
            view_centre: None,
            character_names: Some(character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family: self.coop_active_family(),
            coop: Some(coop),
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        }
    }

    pub(super) fn set_mode_with_coop(
        &mut self,
        mode: PanelMode,
        ctx: &mut CoopVmContext,
    ) -> Result<(), OrderError> {
        self.ready()?;
        let previous = self.mode();
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        interpreter
            .set_mode(&mut world, mode)
            .map_err(OrderError::Refused)?;
        if previous != PanelMode::Live && mode == PanelMode::Live {
            interpreter
                .update_comeandsee(&mut world)
                .map_err(OrderError::Refused)?;
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(())
    }
}
