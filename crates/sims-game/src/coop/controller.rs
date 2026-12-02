//! Creating the controller, what it reports about the session, and focus pauses.

use super::*;

impl CoopController {
    /// Creates an idle (offline) co-op controller.
    pub fn new() -> Self {
        Self {
            phase: CoopPhase::Idle,
            pending_offline_focus_pause: false,
        }
    }

    /// Consumes whether a recently failed or ended co-op session left the
    /// window unfocused and needs offline focus-pause reconciliation.
    pub(crate) fn take_pending_offline_focus_pause(&mut self) -> bool {
        std::mem::replace(&mut self.pending_offline_focus_pause, false)
    }

    /// Re-arms offline focus-pause reconciliation when a blocking dialog
    /// temporarily prevents `Lot::pause()`.
    pub(crate) fn arm_pending_offline_focus_pause(&mut self) {
        self.pending_offline_focus_pause = true;
    }

    /// The report of the prime tick the host ran as it started, once: the
    /// `Game` applies its side effects as for any batch.
    pub fn take_prime_report(&mut self) -> Option<CoopBatchReport> {
        match &mut self.phase {
            CoopPhase::Active(active) => active.prime_report.take().map(|r| *r),
            _ => None,
        }
    }

    /// Whether an async `iroh` startup task is currently in flight.
    pub fn is_starting(&self) -> bool {
        matches!(self.phase, CoopPhase::Starting(_))
    }

    /// Returns whether a co-op session is actively attached or starting up.
    pub fn is_active_or_starting(&self) -> bool {
        matches!(self.phase, CoopPhase::Starting(_) | CoopPhase::Active(_))
    }

    /// Returns whether the local node is currently in an active joined/hosting
    /// lockstep session.
    pub fn is_active(&self) -> bool {
        matches!(self.phase, CoopPhase::Active(_))
    }

    /// Returns whether the local node is currently the authoritative Host.
    pub fn is_host(&self) -> bool {
        matches!(
            &self.phase,
            CoopPhase::Active(active) if active.node.role() == PlayerRole::Host
        )
    }

    /// Returns whether [`Self::ui_snapshot`] would report
    /// `ConnectionState::Hosting { .. }`, without allocating a snapshot.
    pub fn is_hosting(&self) -> bool {
        matches!(
            &self.phase,
            CoopPhase::Active(active)
                if matches!(active.connection, ConnectionState::Hosting { .. })
        )
    }

    /// Returns whether the local node is currently a joined/connecting Peer.
    pub fn is_peer(&self) -> bool {
        matches!(
            &self.phase,
            CoopPhase::Active(active) if active.node.role() == PlayerRole::Peer
        )
    }

    /// Returns the local assigned [`PlayerId`], once joined or hosting.
    pub fn local_player_id(&self) -> Option<PlayerId> {
        match &self.phase {
            CoopPhase::Active(active) => active.node.local_player_id(),
            _ => None,
        }
    }

    /// Returns the local player's currently selected Sim in the deterministic
    /// session state.
    pub fn local_selected_sim(&self) -> Option<u16> {
        let CoopPhase::Active(active) = &self.phase else {
            return None;
        };
        let pid = active.node.local_player_id()?;
        active
            .node
            .session()
            .players
            .get(&pid)
            .and_then(|p| p.selected_sim)
    }

    /// Returns the shareable `simscoop1...` invite ticket when hosting over `iroh`.
    pub fn invite_ticket(&self) -> Option<&str> {
        match &self.phase {
            CoopPhase::Active(active) => active.invite_ticket.as_deref(),
            _ => None,
        }
    }

    /// Returns the current deterministic [`sims_net::SessionState`] when active.
    pub fn session(&self) -> Option<&sims_net::SessionState> {
        match &self.phase {
            CoopPhase::Active(active) => Some(active.node.session()),
            _ => None,
        }
    }

    /// Expected `explicit_pause` once any staged focus goal and all locally
    /// submitted in-flight pause/release commands commit.
    pub fn expected_explicit_pause(&self) -> bool {
        let CoopPhase::Active(active) = &self.phase else {
            return false;
        };
        match active.focus_goal {
            FocusPauseGoal::WantAcquire { .. } => true,
            FocusPauseGoal::WantRelease => false,
            FocusPauseGoal::Idle => Self::in_flight_explicit_pause(active),
        }
    }

    fn in_flight_explicit_pause(active: &ActiveCoop) -> bool {
        let mut paused = active.node.session().time.explicit_pause;
        let mut owned_gen = active.committed_owned_focus_gen();
        for entry in &active.pending_local_pauses {
            match entry.kind {
                LocalPauseKind::ManualPause | LocalPauseKind::FocusAcquire { .. } => {
                    paused = true;
                    owned_gen = None;
                }
                LocalPauseKind::ManualUnpause => {
                    paused = false;
                    owned_gen = None;
                }
                LocalPauseKind::FocusRelease(expected_gen) => {
                    if owned_gen == Some(expected_gen) {
                        paused = false;
                        owned_gen = None;
                    }
                }
            }
        }
        paused
    }

    /// Returns `(committed_owned_gen, has_in_flight_focus_acquire)` after
    /// folding all locally submitted in-flight pause/release commands.
    pub(super) fn in_flight_blur_pause_state(active: &ActiveCoop) -> (Option<u64>, bool) {
        let peer_speed_locked =
            active.node.role() == PlayerRole::Peer && active.node.session().time.host_speed_lock;
        let mut owned_gen = active.committed_owned_focus_gen();
        let mut pending_focus_acquire = false;
        for entry in &active.pending_local_pauses {
            match entry.kind {
                LocalPauseKind::FocusAcquire { .. } => {
                    // Track an in-flight `AcquireFocusPause` even while the
                    // local view still sees `host_speed_lock`: the host may
                    // unlock before executing it, so a refocus before commit
                    // must keep `WantRelease` staged until it resolves.
                    if !peer_speed_locked {
                        owned_gen = None;
                    }
                    pending_focus_acquire = true;
                }
                LocalPauseKind::ManualPause | LocalPauseKind::ManualUnpause => {
                    if !peer_speed_locked {
                        owned_gen = None;
                        pending_focus_acquire = false;
                    }
                }
                LocalPauseKind::FocusRelease(_) => {
                    owned_gen = None;
                    pending_focus_acquire = false;
                }
            }
        }
        (owned_gen, pending_focus_acquire)
    }

    /// Whether any non-explicit co-op pause reason (a player in Buy/Build or
    /// an unanswered blocking dialog) currently holds the lot paused.
    pub fn has_non_explicit_pause(&self) -> bool {
        let CoopPhase::Active(active) = &self.phase else {
            return false;
        };
        Self::active_has_non_explicit_pause(active)
    }

    fn active_has_non_explicit_pause(active: &ActiveCoop) -> bool {
        let reasons = active.node.session().pause_reasons();
        !reasons.players_in_buy_or_build.is_empty() || !reasons.unanswered_dialogs.is_empty()
    }

    /// Whether any locally submitted pause/release command is still in flight
    /// awaiting lockstep commit (or host ingress rejection).
    pub fn has_pending_local_pause(&self) -> bool {
        matches!(
            &self.phase,
            CoopPhase::Active(active) if !active.pending_local_pauses.is_empty()
        )
    }

    /// Stages a focus-driven co-op pause (`true`) or release (`false`),
    /// coalescing rapid blur/refocus toggles before the next batch so an
    /// unfocused lot never briefly resumes and a peer's manual pause is never
    /// cleared on refocus.
    pub fn request_focus_pause(&mut self, paused: bool) {
        let active = match &mut self.phase {
            CoopPhase::Starting(pending) => {
                pending.pending_focus_pause = Some(paused);
                return;
            }
            CoopPhase::Active(active) => active,
            _ => {
                if !paused {
                    self.pending_offline_focus_pause = false;
                }
                return;
            }
        };
        active.window_focused = !paused;
        active.focus_rollback_recovery = None;
        active.wait_batch_before_focus_retry = false;
        if !active.node.is_ready_for_commands() {
            // While connecting, awaiting failover, or syncing a snapshot, local
            // `session` state is not yet authoritative: record the latest focus
            // intent verbatim and evaluate it once ready / post-snapshot.
            active.focus_goal = if paused {
                FocusPauseGoal::WantAcquire {
                    failover_epoch: None,
                }
            } else {
                FocusPauseGoal::WantRelease
            };
            return;
        }
        if paused {
            if active.focus_goal == FocusPauseGoal::WantRelease {
                // Cancel an unstamped refocus release before it ever hits the wire.
                active.focus_goal = FocusPauseGoal::Idle;
                let (owned_gen, pending_focus_acquire) = Self::in_flight_blur_pause_state(active);
                if owned_gen.is_some() || pending_focus_acquire {
                    return;
                }
            }
            let expected_explicit = match active.focus_goal {
                FocusPauseGoal::WantAcquire { .. } => true,
                FocusPauseGoal::WantRelease => false,
                FocusPauseGoal::Idle => Self::in_flight_explicit_pause(active),
            };
            if !expected_explicit && !Self::active_has_non_explicit_pause(active) {
                active.focus_goal = FocusPauseGoal::WantAcquire {
                    failover_epoch: None,
                };
            }
        } else {
            if matches!(active.focus_goal, FocusPauseGoal::WantAcquire { .. }) {
                // Cancel an unstamped blur pause before it ever hits the wire,
                // then still fall through to check whether we already own or
                // have an in-flight blur pause that needs releasing.
                active.focus_goal = FocusPauseGoal::Idle;
            }
            let (owned_gen, pending_focus_acquire) = Self::in_flight_blur_pause_state(active);
            if owned_gen.is_some() || pending_focus_acquire {
                active.focus_goal = FocusPauseGoal::WantRelease;
            }
        }
    }

    /// Computes the next conditional focus command (`AcquireFocusPause` or
    /// `ReleaseFocusPause { expected_gen }`) to stamp or transmit, clearing
    /// `focus_goal` if it is already satisfied/obsolete. Does NOT consume
    /// `focus_goal` when returning `Some(...)` so hosts can keep it cancellable
    /// until `advance_host_tick_with_local_command` actually stamps it.
    pub(super) fn next_focus_command(active: &mut ActiveCoop) -> Option<(Command, LocalPauseKind)> {
        if active.wait_batch_before_focus_retry || !active.node.is_ready_for_commands() {
            return None;
        }
        match active.focus_goal {
            FocusPauseGoal::Idle => None,
            FocusPauseGoal::WantAcquire { failover_epoch } => {
                if Self::in_flight_explicit_pause(active)
                    || Self::active_has_non_explicit_pause(active)
                    || failover_epoch.is_some_and(|epoch| {
                        active.node.session().time.explicit_pause_epoch >= epoch
                    })
                {
                    active.focus_goal = FocusPauseGoal::Idle;
                    None
                } else {
                    Some((
                        Command::AcquireFocusPause {
                            max_explicit_pause_epoch: failover_epoch,
                        },
                        LocalPauseKind::FocusAcquire { failover_epoch },
                    ))
                }
            }
            FocusPauseGoal::WantRelease => {
                let (owned_gen, pending_focus_acquire) = Self::in_flight_blur_pause_state(active);
                if let Some(expected_gen) = owned_gen {
                    Some((
                        Command::ReleaseFocusPause { expected_gen },
                        LocalPauseKind::FocusRelease(expected_gen),
                    ))
                } else if pending_focus_acquire {
                    // Keep `WantRelease` staged until the in-flight
                    // `AcquireFocusPause` commits (yielding its `expected_gen`)
                    // or is dropped.
                    None
                } else {
                    active.focus_goal = FocusPauseGoal::Idle;
                    None
                }
            }
        }
    }

    /// Peer-only: revalidates and transmits any staged focus-driven pause or
    /// release command to the host. Hosts instead stamp directly inside
    /// `advance_host_tick` / `schedule_one_host_tick_if_due` so staged focus
    /// goals stay cancellable until a batch actually includes them.
    pub fn flush_staged_focus_pause(&mut self) -> Result<(), String> {
        let CoopPhase::Active(active) = &mut self.phase else {
            return Ok(());
        };
        if active.node.role() == PlayerRole::Host {
            return Ok(());
        }
        let Some((cmd, kind)) = Self::next_focus_command(active) else {
            return Ok(());
        };
        let seq = active
            .node
            .submit_command_tracked(&mut active.transport, cmd)
            .map_err(|e| format!("could not submit co-op command: {e}"))?;
        active.focus_goal = FocusPauseGoal::Idle;
        active
            .pending_local_pauses
            .push_back(PendingLocalPause { seq, kind });
        Ok(())
    }

    /// Returns the active [`LockstepNode`] for read-only inspection (e.g. tests).
    pub fn node(&self) -> Option<&LockstepNode> {
        match &self.phase {
            CoopPhase::Active(active) => Some(&active.node),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn send_session_closed_for_test(&mut self) {
        if let CoopPhase::Active(active) = &mut self.phase {
            let epoch = active.node.session().epoch;
            let addrs: Vec<_> = active
                .node
                .session()
                .players
                .values()
                .filter(|p| p.role == PlayerRole::Peer)
                .filter_map(|p| p.transport_addr.clone())
                .collect();
            for addr in addrs {
                let _ = active.transport.send(
                    &PeerAddress::new(addr),
                    sims_net::WireMessage::Goodbye {
                        epoch,
                        reason: LeaveReason::SessionClosed,
                    },
                );
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_local_player_mode_for_test(&mut self, mode: PlayerMode) {
        if let CoopPhase::Active(active) = &mut self.phase {
            if let Some(pid) = active.node.local_player_id()
                && let Some(player) = active.node.session_mut().players.get_mut(&pid)
            {
                player.mode = mode;
            }
            active.last_local_mode = Some(match mode {
                PlayerMode::Live => sims_vm::PanelMode::Live,
                PlayerMode::Buy => sims_vm::PanelMode::Buy,
                PlayerMode::Build => sims_vm::PanelMode::Build,
            });
        }
    }

    /// Total number of drift events detected in the active session.
    pub fn drift_count(&self) -> u64 {
        match &self.phase {
            CoopPhase::Active(active) => active.drift_count,
            _ => 0,
        }
    }

    /// Total number of `"SCOP"` v2 snapshots verified & restored in the active session.
    pub fn snapshot_restore_count(&self) -> u64 {
        match &self.phase {
            CoopPhase::Active(active) => active.snapshot_restore_count,
            _ => 0,
        }
    }

    /// Current UI [`ConnectionState`].
    pub fn connection_state(&self) -> ConnectionState {
        match &self.phase {
            CoopPhase::Idle => ConnectionState::Disconnected,
            CoopPhase::Starting(_) => ConnectionState::Connecting,
            CoopPhase::Active(active) => active.connection.clone(),
            CoopPhase::Failed(state) => state.clone(),
        }
    }

    /// Records a non-destructive pre-flight error (such as refusing a tutorial
    /// lot or travel destination) in the lobby UI state.
    pub fn set_error(&mut self, message: impl Into<String>) {
        if !self.is_active_or_starting() {
            self.phase = CoopPhase::Failed(ConnectionState::Error(message.into()));
        }
    }
}
