//! What the controller holds: the start options, the poll output, pending restages, iroh starts and local pauses, focus-pause recovery, and the active session.

use super::*;

/// Configuration options for starting a co-op Host or Join session.
#[derive(Debug, Clone)]
pub struct CoopStartOptions {
    /// Local player display name shown in the lobby and HUD overlay.
    pub player_name: String,
    /// `iroh` binding mode (`P2pDefault` for internet P2P, `Loopback` for local tests).
    pub iroh_config: IrohConfig,
    /// Lockstep session configuration (used when hosting).
    pub session_config: SessionConfig,
    /// Optional explicit manifest digest (skips scanning `install_root` when set).
    pub manifest_override: Option<ManifestDigest>,
    /// When `true` (default for live UI hosting), schedules and executes an
    /// immediate lockstep prime tick on host start so every joining peer always
    /// receives a full `"SCOP"` v2 snapshot even if the host started at tick 0.
    pub prime_tick_on_start: bool,
}

impl Default for CoopStartOptions {
    fn default() -> Self {
        Self {
            player_name: default_player_name("Host"),
            iroh_config: IrohConfig::P2pDefault,
            session_config: SessionConfig::default(),
            manifest_override: None,
            prime_tick_on_start: true,
        }
    }
}

/// Summary of events produced by one [`CoopController::poll_and_handle`] pass.
#[derive(Debug, Default)]
pub struct CoopPollOutput {
    /// Visual or session state changed and the frame should redraw.
    pub redraw: bool,
    /// A `"SCOP"` v2 snapshot was verified and restored onto the lot.
    pub snapshot_restored: bool,
    /// Human-readable status note for the top status band, if any.
    pub note: Option<String>,
    /// Number of drift events observed during this poll.
    pub drift_events: usize,
    /// Whether the session ended or was rejected and has detached.
    pub ended: bool,
    /// Whether teardown actually detached an attached co-op `Lot` (`lot.coop().is_some()`).
    pub detached_lot: bool,
    /// Whether host failover (`HostPromoted` / `HostChanged`) advanced the session epoch.
    pub epoch_changed: bool,
    /// Whether the host dropped at least one local peer command at ingress (`CommandDropped`).
    pub command_dropped: bool,
    /// Whether this poll completed a tick-0 peer join without a snapshot transfer.
    pub joined_no_snapshot: bool,
    /// Set when the host's verified `"SCOP"` v2 snapshot belongs to a different
    /// `(house, family)` than the currently booted guest lot so the shell can
    /// stage the matching house before completing verified restore & ACK.
    pub needs_lot_restage: Option<(u32, u32)>,
}

/// Outcome of attempting to restore a parked host-lot snapshot onto a candidate
/// guest `Lot` during [`CoopController::try_complete_pending_restage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestageAttemptError {
    /// This candidate lot's `(house, family)` or load fingerprint did not match
    /// (`SaveError::OtherHouse` / `SaveError::OtherLoad`). The snapshot remains
    /// parked so the caller can try another local candidate (e.g. base
    /// `HouseNN.iff`) before disconnecting.
    Mismatch(String),
    /// Non-recoverable verification or confirmation failure; the controller has
    /// already detached and recorded the terminal error state.
    Fatal(String),
}

/// Snapshot parked while the guest shell re-stages the host's matching base
/// lot `(host_house, host_family)` prior to verified restore and ACK.
pub(super) struct PendingHostLotRestage {
    pub(super) snapshot_id: sims_net::SnapshotId,
    pub(super) at_tick: Tick,
    pub(super) state_fingerprint: sims_net::StateFingerprint,
    pub(super) redb_bytes: Vec<u8>,
    pub(super) host_house: u32,
    pub(super) host_family: u32,
    pub(super) local_house: u32,
    pub(super) local_family: u32,
}

/// Summary of a deterministic [`crate::Game::coop_pump`] call in headless tests.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CoopPumpStats {
    pub host_scheduled: bool,
    pub batches_applied: u32,
    pub sim_ticks_stepped: u32,
    pub snapshots_restored: u32,
    pub drift_events: u32,
}

type AsyncBindOutcome = Result<(IrohTransport, ManifestDigest), String>;

pub(super) struct PendingIrohStart {
    pub(super) is_host: bool,
    pub(super) ticket: Option<String>,
    pub(super) options: CoopStartOptions,
    pub(super) runtime: Option<tokio::runtime::Runtime>,
    pub(super) abort_handle: tokio::task::AbortHandle,
    pub(super) cancelled: Arc<AtomicBool>,
    pub(super) rx: mpsc::Receiver<AsyncBindOutcome>,
    /// Last focus-pause request received while async startup was still in flight,
    /// forwarded into `ActiveCoop` as soon as startup transitions to `Active`.
    pub(super) pending_focus_pause: Option<bool>,
}

impl PendingIrohStart {
    pub(super) fn cancel_blocking(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.abort_handle.abort();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
        }
    }

    pub(super) fn cancel_background(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.abort_handle.abort();
        if let Some(runtime) = self.runtime.take() {
            let _ = std::thread::Builder::new()
                .name("sims-coop-cancel".into())
                .spawn(move || {
                    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
                });
        }
    }
}

impl Drop for PendingIrohStart {
    fn drop(&mut self) {
        self.cancel_blocking();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LocalPauseKind {
    ManualPause,
    ManualUnpause,
    FocusAcquire { failover_epoch: Option<Epoch> },
    FocusRelease(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingLocalPause {
    pub(super) seq: Option<CommandSeq>,
    pub(super) kind: LocalPauseKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum FocusPauseGoal {
    /// No staged focus-driven pause/release action pending.
    #[default]
    Idle,
    /// Blur occurred while unpaused: acquire a focus pause once. When
    /// `failover_epoch` is `Some(epoch)`, this goal originated from pre-failover
    /// state and must be cancelled if the new host has already recorded any
    /// explicit pause/resume in `>= epoch`.
    WantAcquire { failover_epoch: Option<Epoch> },
    /// Refocus occurred while a focus pause was owned or acquiring: keep
    /// releasing our committed focus pause generation until it clears.
    WantRelease,
}

/// Recovery condition carried across host failover into the takeover snapshot
/// restore so a snapshot from an earlier tick cannot silently undo an
/// already-applied focus acquire or release while still honoring later manual
/// overrides via `explicit_pause_gen`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FocusRollbackRecovery {
    /// Local client had a pending `AcquireFocusPause(seq)` before failover and
    /// is syncing a takeover snapshot: retry only if the winning host did NOT
    /// already apply `seq` (`last_snapshot_stamped_seq < seq`) AND did NOT
    /// apply a newer-epoch manual pause/resume (`explicit_pause_epoch < failover_epoch`).
    ReacquireIfSeqNotApplied {
        seq: CommandSeq,
        failover_epoch: Epoch,
    },
    /// Local client owned committed focus pause generation `prev_gen` before
    /// failover: re-acquire only if the restored snapshot rolled back before
    /// `prev_gen` (`session.time.explicit_pause_gen < prev_gen`) AND no
    /// explicit pause/resume has applied in `failover_epoch` or later
    /// (`session.time.explicit_pause_epoch < failover_epoch`).
    ReacquireIfRolledBackBefore {
        prev_gen: u64,
        failover_epoch: Epoch,
    },
    /// Local window was focused before failover: if the restored snapshot
    /// rolled back into a focus pause owned by this client, release it.
    ReleaseIfOwned,
}

pub(super) struct ActiveCoop {
    pub(super) node: LockstepNode,
    pub(super) transport: CoopTransport,
    pub(super) invite_ticket: Option<String>,
    pub(super) connection: ConnectionState,
    pub(super) resync_reason: Option<String>,
    pub(super) resync_progress_ticks: u64,
    pub(super) time_toast: Option<TimeAttribution>,
    /// Accumulated wall-clock microseconds toward the next host lockstep tick.
    pub(super) host_accum_us: u64,
    /// Number of drift events detected during this session.
    pub(super) drift_count: u64,
    /// Number of snapshots restored during this session.
    pub(super) snapshot_restore_count: u64,
    /// Recorded player names so leave/failover messages still show names.
    pub(super) known_names: BTreeMap<PlayerId, String>,
    /// Snapshot awaiting guest lot re-staging to `(host_house, host_family)`.
    pub(super) pending_restage: Option<PendingHostLotRestage>,
    /// The report of the host's prime tick, for the `Game` to take
    /// ([`CoopController::take_prime_report`]): what it showed (a non-modal
    /// dialog's text, read from that tick) and its sounds.
    pub(super) prime_report: Option<Box<CoopBatchReport>>,
    /// Locally submitted pause/release requests awaiting their lockstep commit
    /// or host ingress drop (`NodeEvent::CommandDropped`), in FIFO order.
    pub(super) pending_local_pauses: VecDeque<PendingLocalPause>,
    /// Coalesced focus-driven pause goal, kept cancellable on hosts until the
    /// batch builder actually stamps it into a [`TickBatch`](sims_net::TickBatch).
    pub(super) focus_goal: FocusPauseGoal,
    /// Last known window focus state (`true` = focused, `false` = blurred).
    pub(super) window_focused: bool,
    /// Pending failover rollback recovery checked when the takeover snapshot
    /// finishes installing.
    pub(super) focus_rollback_recovery: Option<FocusRollbackRecovery>,
    /// After a peer's `ReleaseFocusPause` or `AcquireFocusPause` is dropped at
    /// host ingress / during sync, wait for the next applied tick batch or
    /// snapshot restore before retrying.
    pub(super) wait_batch_before_focus_retry: bool,
    /// Last known committed [`sims_vm::PanelMode`] for the local player, kept
    /// so terminal `SessionClosed` teardown (which clears `local_player_id` on
    /// `LockstepNode`) still restores the local player's panel mode.
    pub(super) last_local_mode: Option<sims_vm::PanelMode>,
}

impl ActiveCoop {
    pub(super) fn player_name(&self, id: PlayerId) -> String {
        self.node
            .session()
            .players
            .get(&id)
            .map(|p| p.name.clone())
            .or_else(|| self.known_names.get(&id).cloned())
            .unwrap_or_else(|| format!("{id}"))
    }

    pub(super) fn refresh_known_names(&mut self) {
        let session = self.node.session();
        for (&id, player) in &session.players {
            self.known_names.insert(id, player.name.clone());
        }
        if let Some(id) = self.node.local_player_id()
            && let Some(player) = session.players.get(&id)
        {
            self.last_local_mode = Some(match player.mode {
                PlayerMode::Live => sims_vm::PanelMode::Live,
                PlayerMode::Buy => sims_vm::PanelMode::Buy,
                PlayerMode::Build => sims_vm::PanelMode::Build,
            });
        }
    }

    /// Authoritative focus-pause generation currently owned by THIS client
    /// directly from `session.time`. Survives snapshot restore, host failover,
    /// and same-batch ordering with zero client-side shadow ownership.
    pub(super) fn committed_owned_focus_gen(&self) -> Option<u64> {
        let local_id = self.node.local_player_id()?;
        let t = &self.node.session().time;
        (t.explicit_pause && t.explicit_pause_is_focus && t.explicit_pause_by == Some(local_id))
            .then_some(t.explicit_pause_gen)
    }

    fn apply_focus_rollback_recovery(
        &mut self,
        recovery: FocusRollbackRecovery,
        applied_focus_acquire: Option<CommandSeq>,
    ) {
        if self.focus_goal != FocusPauseGoal::Idle {
            return;
        }
        match recovery {
            FocusRollbackRecovery::ReacquireIfSeqNotApplied {
                seq,
                failover_epoch,
            } => {
                if applied_focus_acquire.is_none_or(|applied| applied < seq)
                    && self.node.session().time.explicit_pause_epoch < failover_epoch
                {
                    self.focus_goal = FocusPauseGoal::WantAcquire {
                        failover_epoch: Some(failover_epoch),
                    };
                }
            }
            FocusRollbackRecovery::ReacquireIfRolledBackBefore {
                prev_gen,
                failover_epoch,
            } => {
                let t = &self.node.session().time;
                if t.explicit_pause_gen < prev_gen && t.explicit_pause_epoch < failover_epoch {
                    self.focus_goal = FocusPauseGoal::WantAcquire {
                        failover_epoch: Some(failover_epoch),
                    };
                }
            }
            FocusRollbackRecovery::ReleaseIfOwned => {
                if self.committed_owned_focus_gen().is_some() {
                    self.focus_goal = FocusPauseGoal::WantRelease;
                }
            }
        }
    }

    pub(super) fn reconcile_focus_pause_after_epoch_change(&mut self) {
        // Old-epoch unsequenced submissions were discarded by the departed host.
        // Preserve any unresolved staged or pending focus intent for the new
        // epoch; when no focus or manual command was pending and a takeover
        // snapshot is incoming (which could roll back an already-applied focus
        // acquire or release), record the generation-guarded rollback check.
        // If a second failover promotes this client (or resumes at the exact
        // same tick without a snapshot), evaluate any pending rollback recovery
        // directly against the local authoritative session rather than dropping it.
        let owned_gen = self.committed_owned_focus_gen();
        if self.focus_goal != FocusPauseGoal::Idle {
            if let FocusPauseGoal::WantAcquire { failover_epoch } = &mut self.focus_goal {
                failover_epoch.get_or_insert(self.node.session().epoch);
            }
            self.focus_rollback_recovery = None;
        } else if let Some(last) = self.pending_local_pauses.back() {
            match last.kind {
                LocalPauseKind::FocusRelease(_) => {
                    self.focus_rollback_recovery = None;
                    self.focus_goal = FocusPauseGoal::WantRelease;
                }
                LocalPauseKind::ManualPause | LocalPauseKind::ManualUnpause
                    if self.window_focused =>
                {
                    // A pending old-epoch manual pause/unpause discarded by the
                    // departed host must not leave a focused client holding its
                    // own automatic focus pause across failover (whether syncing
                    // a snapshot or resuming/promoting directly).
                    if self.node.is_syncing() {
                        self.focus_rollback_recovery = Some(FocusRollbackRecovery::ReleaseIfOwned);
                    } else if owned_gen.is_some() {
                        self.focus_rollback_recovery = None;
                        self.focus_goal = FocusPauseGoal::WantRelease;
                    } else {
                        self.focus_rollback_recovery = None;
                    }
                }
                LocalPauseKind::FocusAcquire { failover_epoch } => {
                    let epoch = failover_epoch.unwrap_or(self.node.session().epoch);
                    if self.node.is_syncing()
                        && let Some(seq) = last.seq
                    {
                        self.focus_rollback_recovery =
                            Some(FocusRollbackRecovery::ReacquireIfSeqNotApplied {
                                seq,
                                failover_epoch: epoch,
                            });
                    } else {
                        self.focus_rollback_recovery = None;
                        self.focus_goal = FocusPauseGoal::WantAcquire {
                            failover_epoch: Some(epoch),
                        };
                    }
                }
                _ => {
                    self.focus_rollback_recovery = None;
                }
            }
        } else if self.node.is_syncing() {
            if self.focus_rollback_recovery.is_none() {
                self.focus_rollback_recovery = if let Some(cur_gen) = owned_gen {
                    Some(FocusRollbackRecovery::ReacquireIfRolledBackBefore {
                        prev_gen: cur_gen,
                        failover_epoch: self.node.session().epoch,
                    })
                } else if self.window_focused {
                    Some(FocusRollbackRecovery::ReleaseIfOwned)
                } else {
                    None
                };
            }
        } else if let Some(recovery) = self.focus_rollback_recovery.take() {
            let applied_acquire = self.node.applied_local_focus_acquire_seq();
            self.apply_focus_rollback_recovery(recovery, applied_acquire);
        }
        self.pending_local_pauses.clear();
        self.wait_batch_before_focus_retry = false;
    }

    pub(super) fn reconcile_focus_pause_after_snapshot_restore(&mut self) {
        // Reconcile pending peer submissions against the exact per-peer highest
        // `CommandSeq` stamped into the snapshot at `<= at_tick`: prune every
        // submission already covered by the snapshot (applied, ignored, or
        // rejected) and retain newer submissions (`seq > cutoff`) in exact FIFO
        // order so subsequent batches and pre-commit refocuses see exact state.
        let cutoff_seq = self.node.last_snapshot_stamped_seq();
        let focus_acquire_cutoff = self.node.last_snapshot_stamped_focus_acquire_seq();
        if self.focus_goal == FocusPauseGoal::Idle
            && self.focus_rollback_recovery.is_none()
            && let Some(last) = self.pending_local_pauses.back()
            && let (Some(seq), Some(cutoff)) = (last.seq, cutoff_seq)
            && seq <= cutoff
        {
            // A trailing focus command was pruned because a later command
            // `> seq` was stamped, yet the focus command itself was dropped at
            // host ingress before its `CommandDropped` arrived: restage it.
            match last.kind {
                LocalPauseKind::FocusAcquire { failover_epoch }
                    if focus_acquire_cutoff.is_none_or(|applied| applied < seq) =>
                {
                    self.focus_goal = FocusPauseGoal::WantAcquire { failover_epoch };
                }
                LocalPauseKind::FocusRelease(expected_gen)
                    if self.committed_owned_focus_gen() == Some(expected_gen) =>
                {
                    self.focus_goal = FocusPauseGoal::WantRelease;
                }
                _ => {}
            }
        }
        self.pending_local_pauses
            .retain(|entry| match (entry.seq, cutoff_seq) {
                (Some(seq), Some(cutoff)) => seq > cutoff,
                (Some(_), None) => true,
                (None, _) => false,
            });
        if let Some(recovery) = self.focus_rollback_recovery.take() {
            self.apply_focus_rollback_recovery(recovery, focus_acquire_cutoff);
        }
        if self.focus_goal == FocusPauseGoal::Idle && self.window_focused {
            // A focused client must never stay holding an automatic focus pause
            // (or an in-flight `AcquireFocusPause` still newer than `cutoff_seq`)
            // after snapshot reconciliation prunes a rejected/superseded
            // `ManualUnpause`, `ManualPause`, or dropped `FocusRelease`.
            let (owned_gen, pending_focus_acquire) =
                CoopController::in_flight_blur_pause_state(self);
            if owned_gen.is_some() || pending_focus_acquire {
                self.focus_goal = FocusPauseGoal::WantRelease;
            }
        }
        self.wait_batch_before_focus_retry = false;
    }
}

pub(super) enum CoopPhase {
    Idle,
    Starting(PendingIrohStart),
    Active(Box<ActiveCoop>),
    Failed(ConnectionState),
}

/// Live co-op multiplayer session controller owned by [`crate::Game`].
pub struct CoopController {
    pub(super) phase: CoopPhase,
    /// Set when an unfocused session exits back to offline (async startup
    /// failure/cancel, rejected join, or disconnect) so `Game` can apply the
    /// offline focus pause and let refocus restore the lot's prior pause state.
    pub(super) pending_offline_focus_pause: bool,
}

impl Default for CoopController {
    fn default() -> Self {
        Self::new()
    }
}
