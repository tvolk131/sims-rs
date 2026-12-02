//! Keeping the lot's globals and the session in step: session commands, selections, emergencies and the world's view of each player.

use super::*;

/// Writes fixed session globals (`Free Will` 30, `Machine Level` 33,
/// `Current Language` 15) from `session` into `world.globals`.
pub(crate) fn sync_session_globals(world: &mut World, session: &SessionState) {
    if let Some(slot) = world.globals.get_mut(GLOBAL_FREE_WILL) {
        *slot = i16::from(session.config.free_will);
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_MACHINE_LEVEL) {
        *slot = session.config.machine_level;
    }
    if let Some(slot) = world.globals.get_mut(GLOBAL_LANGUAGE) {
        *slot = session.config.sim_language;
    }
}

pub(super) fn sync_pause_global(world: &mut World, paused: bool) {
    if let Some(slot) = world.globals.get_mut(GLOBAL_PAUSED) {
        *slot = i16::from(paused);
    }
}

/// Applies one non-dialog/non-selection [`StampedCommand`] to `session`
/// matching [`SessionState::apply_batch`] semantics in exact stamped order.
pub(super) fn apply_session_command(
    session: &mut SessionState,
    stamped: &StampedCommand,
) -> Result<(), CoopCommandStatus> {
    let issuer = stamped.issuer;
    match &stamped.command {
        Command::PlayerJoined {
            player_id,
            name,
            selected_sim,
            camera_rotation,
            endpoint_hint,
            transport_addr,
        } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if session.players.contains_key(player_id) {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::RedundantMembershipChange,
                ));
            }
            if player_id.0 >= session.next_player_id {
                session.next_player_id = player_id.0.saturating_add(1);
            }
            let canonical_transport = transport_addr.clone().or_else(|| {
                endpoint_hint.as_deref().map(|hint| {
                    InviteTicket::decode_string(hint)
                        .map(|ticket| ticket.endpoint_addr().id.to_string())
                        .unwrap_or_else(|_| hint.to_string())
                })
            });
            session.players.insert(
                *player_id,
                sims_net::PerPlayerState {
                    player_id: *player_id,
                    name: name.clone(),
                    role: PlayerRole::Peer,
                    mode: PlayerMode::Live,
                    selected_sim: *selected_sim,
                    camera_rotation: camera_rotation.normalized(),
                    endpoint_hint: endpoint_hint.clone(),
                    transport_addr: canonical_transport,
                },
            );
            Ok(())
        }
        Command::PlayerLeft { player_id, .. } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if session.players.remove(player_id).is_none() {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::RedundantMembershipChange,
                ));
            }
            session.clear_focus_pause_owned_by(*player_id);
            Ok(())
        }
        Command::HostChanged { new_host, epoch } => {
            if issuer != session.host_id && issuer != *new_host {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            if !session.players.contains_key(new_host) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            for player in session.players.values_mut() {
                player.role = if player.player_id == *new_host {
                    PlayerRole::Host
                } else {
                    PlayerRole::Peer
                };
            }
            session.host_id = *new_host;
            if *epoch > session.epoch {
                session.epoch = *epoch;
            }
            Ok(())
        }
        Command::SetHostSpeedLock { locked } => {
            if issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::HostOnly,
                ));
            }
            session.time.host_speed_lock = *locked;
            session.config.host_speed_lock = *locked;
            Ok(())
        }
        Command::SetSpeed { speed } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            session.time.speed = SimSpeed::new(speed.value());
            session.time.last_speed_change_by = Some(issuer);
            Ok(())
        }
        Command::SetPaused { paused } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            session.time.explicit_pause = *paused;
            session.time.explicit_pause_by = Some(issuer);
            session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
            session.time.explicit_pause_epoch = session.epoch;
            session.time.explicit_pause_is_focus = false;
            Ok(())
        }
        Command::AcquireFocusPause {
            max_explicit_pause_epoch,
        } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.host_speed_lock && issuer != session.host_id {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::SpeedLockedByHost,
                ));
            }
            if max_explicit_pause_epoch
                .is_some_and(|epoch| session.time.explicit_pause_epoch >= epoch)
            {
                return Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ));
            }
            if !session.is_paused() {
                session.time.explicit_pause = true;
                session.time.explicit_pause_by = Some(issuer);
                session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
                session.time.explicit_pause_epoch = session.epoch;
                session.time.explicit_pause_is_focus = true;
                Ok(())
            } else {
                Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ))
            }
        }
        Command::ReleaseFocusPause { expected_gen } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            if session.time.explicit_pause
                && session.time.explicit_pause_is_focus
                && session.time.explicit_pause_by == Some(issuer)
                && session.time.explicit_pause_gen == *expected_gen
            {
                session.time.explicit_pause = false;
                session.time.explicit_pause_by = Some(issuer);
                session.time.explicit_pause_gen = session.time.explicit_pause_gen.wrapping_add(1);
                session.time.explicit_pause_epoch = session.epoch;
                session.time.explicit_pause_is_focus = false;
                Ok(())
            } else {
                Err(CoopCommandStatus::IgnoredBySession(
                    CommandIgnoreReason::StaleFocusPause,
                ))
            }
        }
        Command::SetFreeWill { enabled } => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            session.config.free_will = *enabled;
            Ok(())
        }
        Command::SetCameraRotation { rotation } => {
            let Some(player) = session.players.get_mut(&issuer) else {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            };
            player.camera_rotation = rotation.normalized();
            Ok(())
        }
        Command::SetMode { mode } => {
            let Some(player) = session.players.get_mut(&issuer) else {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            };
            player.mode = *mode;
            Ok(())
        }
        Command::SelectPerson { .. }
        | Command::AnswerBlockingDialog { .. }
        | Command::AnswerNonModalDialog { .. }
        | Command::AnswerNonModalPrompt { .. }
        | Command::SimActionPick { .. }
        | Command::SimActionCancel { .. }
        | Command::BuyBuild(_)
        | Command::TriggerEventOwnerIcon => {
            if !session.players.contains_key(&issuer) {
                return Err(CoopCommandStatus::RejectedBySession(
                    CommandRejectReason::UnknownIssuer,
                ));
            }
            Ok(())
        }
    }
}

/// Resolves a 16-bit wire cancel UID to the exact `i32` UID on `sim_id`'s
/// active/queued interactions (at most 9 actions), supporting `action_serial >
/// 32767` cleanly while deterministically refusing any ambiguous 16-bit wrap
/// collision.
pub(super) fn resolve_cancel_uid(
    world: &World,
    sim_id: u16,
    wire_uid: i16,
) -> Result<Option<i32>, String> {
    let Some(person) = world.objects.get(&sim_id).and_then(|o| o.person.as_ref()) else {
        return Err(format!("object {sim_id} is not a person on the lot"));
    };
    let mut matches = Vec::new();
    let mut check = |uid: i32| {
        if uid != 0 && (uid as i16) == wire_uid && !matches.contains(&uid) {
            matches.push(uid);
        }
    };
    check(person.active.uid);
    for queued in &person.queue {
        check(queued.uid);
    }
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0])),
        _ => Err(format!(
            "ambiguous 16-bit cancel UID {wire_uid} matches multiple interactions {matches:?} on \
             Sim {sim_id}"
        )),
    }
}

impl Lot {
    pub(super) fn sanitize_session_selections(&self, session: &mut SessionState) {
        for player in session.players.values_mut() {
            if let Some(sim_id) = player.selected_sim
                && !self
                    .world
                    .objects
                    .get(&sim_id)
                    .is_some_and(|o| o.person.is_some())
            {
                player.selected_sim = None;
            }
        }
    }

    pub(super) fn enforce_emergency_live_mode(&self, session: &mut SessionState) {
        self.enforce_emergency_live_mode_if(self.has_active_emergency(), session);
    }

    pub(super) fn enforce_emergency_live_mode_if(
        &self,
        emergency: bool,
        session: &mut SessionState,
    ) {
        if emergency {
            for player in session.players.values_mut() {
                if matches!(player.mode, PlayerMode::Buy | PlayerMode::Build) {
                    player.mode = PlayerMode::Live;
                }
            }
        }
    }

    pub(super) fn sync_world_from_session(
        &mut self,
        ctx: &mut CoopVmContext,
        apply_speed: bool,
    ) -> Result<(), OrderError> {
        sync_session_globals(&mut self.world, &ctx.session);
        if apply_speed {
            self.world
                .set_speed(i32::from(ctx.session.time.speed.value()));
        }
        self.set_view_rotation(ctx.host_camera_rotation());

        let target_mode = player_mode_to_panel_mode(ctx.session.effective_mode());
        if self.mode() != target_mode {
            self.set_mode_with_coop(target_mode, ctx)?;
        }
        sync_pause_global(&mut self.world, ctx.session.is_paused());
        self.sync_host_plumbob_with_coop(ctx)?;
        Ok(())
    }

    /// Best-effort variant used inside `execute_coop_batch` after commands or a
    /// simulation tick have already committed so a callback fault (such as an
    /// occupied plumbob indicator slot) can never abort before `current_tick`
    /// advances to `batch.tick`.
    pub(super) fn sync_world_from_session_best_effort(
        &mut self,
        ctx: &mut CoopVmContext,
        apply_speed: bool,
    ) {
        sync_session_globals(&mut self.world, &ctx.session);
        if apply_speed {
            self.world
                .set_speed(i32::from(ctx.session.time.speed.value()));
        }
        self.set_view_rotation(ctx.host_camera_rotation());

        let target_mode = player_mode_to_panel_mode(ctx.session.effective_mode());
        if self.mode() != target_mode
            && self.set_mode_with_coop(target_mode, ctx).is_err()
            && target_mode == PanelMode::Live
            && let Some(slot) = self.world.globals.get_mut(19)
        {
            *slot = 0;
        }
        sync_pause_global(&mut self.world, ctx.session.is_paused());
        if self.sync_host_plumbob_with_coop(ctx).is_err()
            && let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED)
        {
            *slot = ctx
                .session
                .players
                .get(&ctx.session.host_id)
                .and_then(|p| p.selected_sim)
                .map_or(0, |id| id as i16);
        }
    }

    pub(super) fn sync_host_plumbob_with_coop(
        &mut self,
        ctx: &mut CoopVmContext,
    ) -> Result<(), OrderError> {
        let host_selected = ctx
            .session
            .players
            .get(&ctx.session.host_id)
            .and_then(|p| p.selected_sim);
        if self.world.selected() == host_selected {
            if let Some(slot) = self.world.globals.get_mut(GLOBAL_SELECTED) {
                *slot = host_selected.map_or(0, |id| id as i16);
            }
            return Ok(());
        }
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        interpreter
            .select(&mut world, host_selected)
            .map_err(OrderError::Refused)?;
        interpreter.refresh_family_panel(&mut world);
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(())
    }
}

pub(super) fn snapshot_selections(session: &SessionState) -> BTreeMap<PlayerId, Option<u16>> {
    session
        .players
        .iter()
        .map(|(&pid, p)| (pid, p.selected_sim))
        .collect()
}

pub(super) fn record_selection_deltas(
    before: &BTreeMap<PlayerId, Option<u16>>,
    after: &SessionState,
    out: &mut BTreeMap<PlayerId, Option<u16>>,
) {
    for (&pid, p) in &after.players {
        let prev = before.get(&pid).copied().flatten();
        if prev != p.selected_sim {
            out.insert(pid, p.selected_sim);
        }
    }
}
