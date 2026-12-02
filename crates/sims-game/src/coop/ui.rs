//! Toasts, the snapshot the UI draws, and dropping the controller.

use super::*;

impl CoopController {
    /// Ticks transient HUD attribution toast timers by `elapsed_ms`. Returns
    /// `true` if toast visibility expired and the HUD should redraw.
    pub fn tick_toasts(&mut self, elapsed_ms: u32) -> bool {
        let CoopPhase::Active(active) = &mut self.phase else {
            return false;
        };
        let Some(toast) = active.time_toast.as_mut() else {
            return false;
        };
        let was_visible = toast.remaining_ms > 0;
        toast.remaining_ms = toast.remaining_ms.saturating_sub(elapsed_ms);
        if toast.remaining_ms == 0 {
            active.time_toast = None;
            return was_visible;
        }
        false
    }
}

impl CoopController {
    /// Builds a read-only [`CoopSnapshot`] for [`sims_ui::coop::CoopLobbyDialog`]
    /// and [`sims_ui::coop::CoopHudOverlay`].
    pub fn ui_snapshot<F>(&self, lot: &Lot, mut sim_name: F) -> CoopSnapshot
    where
        F: FnMut(u16) -> Option<String>,
    {
        match &self.phase {
            CoopPhase::Idle => CoopSnapshot::default(),
            CoopPhase::Failed(state) => CoopSnapshot {
                role: CoopRole::Offline,
                connection: state.clone(),
                ..CoopSnapshot::default()
            },
            CoopPhase::Starting(pending) => CoopSnapshot {
                role: if pending.is_host {
                    CoopRole::Host
                } else {
                    CoopRole::Client
                },
                connection: ConnectionState::Connecting,
                resync: Some(ResyncProgress {
                    bytes_received: 15,
                    bytes_total: 100,
                    reason: if pending.is_host {
                        "Starting iroh host & hashing game manifest...".to_owned()
                    } else {
                        "Connecting & verifying game file manifest...".to_owned()
                    },
                }),
                ..CoopSnapshot::default()
            },
            CoopPhase::Active(active) => {
                let session = active.node.session();
                let local_id = active.node.local_player_id();
                let role = match active.node.role() {
                    PlayerRole::Host => CoopRole::Host,
                    PlayerRole::Peer => CoopRole::Client,
                };
                let players: Vec<PlayerInfo> = session
                    .players
                    .values()
                    .map(|p| PlayerInfo {
                        id: UiPlayerId(u64::from(p.player_id.0)),
                        name: p.name.clone(),
                        is_host: p.role == PlayerRole::Host,
                        is_local: Some(p.player_id) == local_id,
                        selected_sim_name: p.selected_sim.and_then(&mut sim_name),
                        mode: match p.mode {
                            PlayerMode::Live => UiPlayerMode::Live,
                            PlayerMode::Buy => UiPlayerMode::Buy,
                            PlayerMode::Build => UiPlayerMode::Build,
                        },
                        badge_color: player_badge_color(p.player_id),
                        ping_ms: None,
                    })
                    .collect();

                let raw_reasons = session.pause_reasons();
                let mut pause_reasons = Vec::new();
                if raw_reasons.explicit_pause {
                    let who = raw_reasons
                        .explicit_pause_by
                        .map(|id| active.player_name(id))
                        .unwrap_or_else(|| "Host".to_owned());
                    pause_reasons.push(PauseReason::Explicit { player_name: who });
                }
                for (pid, mode) in raw_reasons.players_in_buy_or_build {
                    let who = active.player_name(pid);
                    match mode {
                        PlayerMode::Buy => {
                            pause_reasons.push(PauseReason::BuyMode { player_name: who })
                        }
                        PlayerMode::Build => {
                            pause_reasons.push(PauseReason::BuildMode { player_name: who })
                        }
                        PlayerMode::Live => {}
                    }
                }
                if !raw_reasons.unanswered_dialogs.is_empty()
                    || lot.asking().is_some()
                    || lot.asking_special_panel().is_some()
                {
                    pause_reasons.push(PauseReason::BlockingDialog);
                }

                let resync = if active.node.is_syncing() {
                    let pct = (active.resync_progress_ticks.saturating_mul(8)).clamp(10, 92);
                    Some(ResyncProgress {
                        bytes_received: pct,
                        bytes_total: 100,
                        reason: active
                            .resync_reason
                            .clone()
                            .unwrap_or_else(|| "Syncing lot snapshot...".to_owned()),
                    })
                } else {
                    None
                };

                CoopSnapshot {
                    role,
                    connection: active.connection.clone(),
                    players,
                    host_only_time_control: session.time.host_speed_lock,
                    pause_reasons,
                    time_toast: active.time_toast.clone(),
                    resync,
                }
            }
        }
    }
}

impl Drop for CoopController {
    fn drop(&mut self) {
        let prev = std::mem::replace(&mut self.phase, CoopPhase::Idle);
        match prev {
            CoopPhase::Starting(mut pending) => pending.cancel_blocking(),
            CoopPhase::Active(mut active) => {
                let _ = active.node.leave_gracefully(&mut active.transport);
                active.transport.shutdown();
            }
            CoopPhase::Idle | CoopPhase::Failed(_) => {}
        }
    }
}
