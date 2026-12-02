//! Host-sequenced lockstep scheduler (`LockstepNode`).
//!
//! Drives both host and peer roles deterministically over any [`Transport`]:
//! - Authenticated transport-identity binding on every protocol message.
//! - Host-sequenced `TickBatch` scheduling preserving host receipt order
//!   (including blocking dialog first-answer-wins) with encoded-frame budgeting
//!   and per-peer ordered outbound retry queues.
//! - Configurable peer tick buffer delay (`config.tick_delay`) preserved during
//!   normal stepping and validated against `max_ticks_ahead_of_slowest`.
//! - Adaptive pacing to the slowest machine (bounded host lead + integer-only
//!   smoothed tick period hints).
//! - Periodic state fingerprint comparison & automatic drift detection.
//! - Resumable chunked/compressed REDB snapshot transfer for mid-game join and
//!   drift recovery, acknowledging completion only after digest verification
//!   and caller world installation confirmation.
//! - Deterministic host failover with epoch fencing, candidate retry/fallback,
//!   and fingerprint-verified same-tick continuation.

use crate::error::{SessionError, SnapshotError, TransportError};
use crate::protocol::{
    BUILD_ID, BuildId, CameraRotation, Command, CommandSeq, DEFAULT_SNAPSHOT_CHUNK_BYTES, Epoch,
    LeaveReason, MAX_WIRE_FRAME_BYTES, ManifestDigest, PROTOCOL_VERSION, PeerRosterEntry, PlayerId,
    PlayerRole, RejectReason, ResyncReason, SessionConfig, SimSpeed, SnapshotId, StampedCommand,
    StateFingerprint, Tick, TickBatch, WireMessage, encode_payload,
};
use crate::session::state::{AppliedBatch, PerPlayerState, SessionState};
use crate::snapshot::{SnapshotCompression, SnapshotEnvelope, SnapshotReceiver, SnapshotSender};
use crate::transport::{
    INVITE_TICKET_PREFIX, InviteTicket, PeerAddress, Transport, TransportEvent,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Maximum queued outbound wire messages per peer before the host treats the
/// peer as unrecoverably stalled and disconnects it to protect session liveness.
const MAX_PEER_OUTBOUND_QUEUE: usize = 256;

/// High-water mark on a peer's outbound queue while streaming snapshot chunks
/// so regular control/batch traffic retains headroom.
const SNAPSHOT_OUTBOUND_HIGH_WATER: usize = 128;

/// Safety margin below [`MAX_WIRE_FRAME_BYTES`] when budgeting commands into a
/// single [`TickBatch`].
const BATCH_FRAME_HEADROOM: usize = 1024;

/// Maximum consecutive snapshot verification/overflow retries before giving up.
const MAX_SNAPSHOT_RETRIES: u8 = 3;

/// Maximum UTF-8 byte length of a player display name accepted on `Hello`.
const MAX_PLAYER_NAME_BYTES: usize = 64;

/// Maximum byte length of an `endpoint_hint` accepted on `Hello`.
const MAX_ENDPOINT_HINT_BYTES: usize = 2048;

/// Upper bound on any single reported simulation step duration (in microseconds)
/// fed into adaptive pacing so a malformed `TickAck` or OS sleep spike cannot
/// stall the session for minutes.
const MAX_PACING_STEP_US: u32 = 1_000_000;

/// Outcome of calling [`LockstepNode::advance_host_tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostStepResult {
    /// Host scheduled and queued a new [`TickBatch`] for all connected peers.
    Scheduled(TickBatch),
    /// Adaptive pacing held back scheduling because a ready peer has fallen
    /// behind `max_ticks_ahead_of_slowest`.
    WaitingForSlowestPeer {
        slowest_peer: PlayerId,
        slowest_tick: Tick,
    },
}

/// High-level events emitted by [`LockstepNode::poll`] and execution steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeEvent {
    /// Local peer received `Welcome` and was assigned `player_id`.
    Joined {
        player_id: PlayerId,
        host_id: PlayerId,
        epoch: Epoch,
        awaiting_snapshot: bool,
    },
    /// Host rejected the join attempt (e.g. manifest mismatch or full session).
    JoinRejected(RejectReason),
    /// Host accepted a peer and requests REDB snapshot bytes to stream to it
    /// (mid-game join, drift resync, or host failover catch-up).
    SnapshotNeeded {
        peer: PeerAddress,
        player_id: PlayerId,
        snapshot_id: SnapshotId,
        reason: ResyncReason,
    },
    /// Peer finished receiving and verifying a REDB snapshot. The caller MUST
    /// load `redb_bytes` into its simulation world and then call
    /// [`LockstepNode::confirm_snapshot_applied`] before stepping subsequent
    /// ticks.
    ApplySnapshot {
        snapshot_id: SnapshotId,
        at_tick: Tick,
        state_fingerprint: StateFingerprint,
        redb_bytes: Vec<u8>,
    },
    /// A snapshot transfer failed validation or decoding.
    SnapshotFailed {
        snapshot_id: SnapshotId,
        error: SnapshotError,
    },
    /// State fingerprint comparison detected drift at `tick`.
    DriftDetected {
        player_id: PlayerId,
        tick: Tick,
        expected: StateFingerprint,
        actual: StateFingerprint,
    },
    /// Local node was deterministically promoted to Host after the previous
    /// host departed.
    HostPromoted {
        new_host: PlayerId,
        new_epoch: Epoch,
    },
    /// Surviving peer adopted a new deterministically elected Host.
    HostChanged {
        new_host: PlayerId,
        new_epoch: Epoch,
    },
    /// A peer joined the session (host-side notification).
    PeerAccepted {
        peer: PeerAddress,
        player_id: PlayerId,
        name: String,
    },
    /// Host dropped a peer-submitted command at ingress before stamping it
    /// into any tick batch.
    CommandDropped { seq: CommandSeq },
    /// A peer disconnected from the host.
    PeerDisconnected {
        peer: PeerAddress,
        player_id: PlayerId,
        reason: LeaveReason,
    },
    /// The session ended (e.g. no remaining host candidate or unrecoverable sync).
    SessionEnded { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PeerStatus {
    Ready,
    Syncing {
        snapshot_id: SnapshotId,
        reason: ResyncReason,
        snapshot_tick: Option<Tick>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum JoinLifecycle {
    /// Waiting for host to call `send_snapshot` before emitting `PlayerJoined`.
    PendingSnapshot {
        name: String,
        endpoint_hint: Option<String>,
        transport_addr: String,
    },
    /// `Command::PlayerJoined` is in `host_system_commands`, not yet stamped.
    JoinQueued,
    /// `Command::PlayerJoined` was stamped into a `TickBatch` (may or may not
    /// have executed yet), so disconnecting requires emitting `PlayerLeft`.
    JoinStamped,
    /// Player is already active in `session.players`.
    Active,
}

#[derive(Debug, Clone)]
struct HostPeerTrack {
    player_id: PlayerId,
    status: PeerStatus,
    join_lifecycle: JoinLifecycle,
    last_sent_tick: Tick,
    last_acked_tick: Tick,
    last_command_seq: Option<CommandSeq>,
    reported_step_us: u32,
    outbound: VecDeque<WireMessage>,
}

#[derive(Debug, Clone)]
struct PendingSnapshotRequest {
    peer: PeerAddress,
    player_id: PlayerId,
}

#[derive(Debug, Clone)]
struct ActiveSnapshotTx {
    peer: PeerAddress,
    sender: SnapshotSender,
    header_sent: bool,
    next_chunk: u32,
    /// Current-epoch `TickBatch`es already scheduled strictly after `at_tick`
    /// when `send_snapshot` was called, drained through `pump_snapshot_txs`
    /// under `SNAPSHOT_OUTBOUND_HIGH_WATER` after `SnapshotHeader` and chunks
    /// so backpressure never overflows `MAX_PEER_OUTBOUND_QUEUE`.
    catchup_batches: VecDeque<TickBatch>,
}

#[derive(Debug, Clone)]
struct PendingSnapshotInstall {
    snapshot_id: SnapshotId,
    at_tick: Tick,
    session: SessionState,
    stamped_command_seqs: BTreeMap<PlayerId, CommandSeq>,
    stamped_focus_acquire_seqs: BTreeMap<PlayerId, CommandSeq>,
    total_chunks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PeerConnectionPhase {
    Connecting,
    Joined,
    AwaitingFailover {
        expected_host: PlayerId,
        expected_epoch: Epoch,
    },
}

/// Deterministic host/peer lockstep state machine.
pub struct LockstepNode {
    role: PlayerRole,
    local_name: String,
    local_endpoint_hint: Option<String>,
    local_player_id: Option<PlayerId>,
    manifest: ManifestDigest,
    /// The build identity this node sends in its `Hello` and, as host,
    /// requires of every joiner's ([`BUILD_ID`] unless a test sets another
    /// with [`LockstepNode::set_build_id`]).
    build: BuildId,
    session: SessionState,

    // Shared lockstep buffering and fingerprint history.
    pending_batches: BTreeMap<Tick, TickBatch>,
    retained_batches: BTreeMap<Tick, TickBatch>,
    local_fingerprints: BTreeMap<Tick, StateFingerprint>,
    /// Peer-only: host fingerprints received in `TickBatch`es for ticks the
    /// peer has not executed yet (e.g. under `tick_delay >= 2`), checked as
    /// soon as `report_local_tick` executes that tick.
    pending_host_fingerprints: BTreeMap<Tick, StateFingerprint>,
    last_reported_host_fp: Option<(Tick, StateFingerprint)>,
    local_step_us: u32,
    primed: bool,
    target_buffer_delay: u32,

    // Host-side state.
    host_next_player_id: u32,
    next_schedule_tick: Tick,
    next_snapshot_id: u64,
    host_peers_by_addr: BTreeMap<PeerAddress, HostPeerTrack>,
    /// FIFO host-receipt queue of `(issuer, client_seq, command)` preserving
    /// exact arrival order across players (e.g. for blocking dialog
    /// first-answer-wins).
    host_pending_commands: VecDeque<(PlayerId, Option<CommandSeq>, Command)>,
    host_peer_queued_counts: BTreeMap<PlayerId, usize>,
    /// Per-peer highest `CommandSeq` applied in any batch at `<= session.current_tick`
    /// (maintained identically on hosts and peers from `TickBatch::stamped_command_seqs`
    /// and `SnapshotEnvelope::stamped_command_seqs`, preserved across host promotion).
    applied_peer_seqs: BTreeMap<PlayerId, CommandSeq>,
    /// Per-peer highest `CommandSeq` of any `Command::AcquireFocusPause` applied
    /// in a batch at `<= session.current_tick` (maintained identically on hosts
    /// and peers, preserved across host promotion).
    applied_peer_focus_acquire_seqs: BTreeMap<PlayerId, CommandSeq>,
    host_system_commands: VecDeque<Command>,
    pending_snapshots: BTreeMap<SnapshotId, PendingSnapshotRequest>,
    active_snapshot_txs: BTreeMap<SnapshotId, ActiveSnapshotTx>,
    smoothed_pacing_ms: u32,

    // Peer-side state.
    host_addr: Option<PeerAddress>,
    peer_phase: PeerConnectionPhase,
    failed_host_candidates: BTreeSet<PlayerId>,
    peer_outbound: VecDeque<WireMessage>,
    /// Peer-only: high-priority recovery control slots that survive
    /// `peer_outbound` saturation and flush ahead of normal outbound traffic.
    peer_pending_resync: Option<(Epoch, ResyncReason, Tick)>,
    peer_pending_snapshot_ack: Option<(Epoch, SnapshotId, u32)>,
    /// Peer-only: local `CommandSeq`s submitted in the current epoch that have
    /// not yet been applied in a `TickBatch`, stamped into a confirmed snapshot,
    /// or dropped via `CommandDropped`, mapped to the local tick at which the
    /// frame was handed to transport (`None` while still queued in
    /// `peer_outbound`). Bounds `local_command_queue_headroom()` against the
    /// host's per-peer ingress cap while aging out silently dropped frames on
    /// lossy/partitioned transports.
    peer_in_flight_seqs: BTreeMap<CommandSeq, Option<Tick>>,
    next_command_seq: CommandSeq,
    active_snapshot_rx: Option<SnapshotReceiver>,
    pending_snapshot_install: Option<PendingSnapshotInstall>,
    /// This peer's highest `CommandSeq` stamped at `<= at_tick` in the most
    /// recently confirmed snapshot (`confirm_snapshot_applied`).
    last_snapshot_stamped_seq: Option<CommandSeq>,
    /// This peer's highest `Command::AcquireFocusPause` `CommandSeq` stamped at
    /// `<= at_tick` in the most recently confirmed snapshot.
    last_snapshot_stamped_focus_acquire_seq: Option<CommandSeq>,
    awaiting_snapshot_id: Option<SnapshotId>,
    /// Highest `SnapshotId` whose `SnapshotHeader` was already accepted in the
    /// current epoch, preventing delayed duplicate/superseded headers from
    /// hijacking or deadlocking a newer transfer.
    highest_received_snapshot_id: Option<SnapshotId>,
    resync_requested: bool,
    snapshot_retry_count: u8,
    hello_sent: bool,

    // Emitted events drained by the caller.
    events: VecDeque<NodeEvent>,
}

impl LockstepNode {
    /// Creates a new host node at tick `0` (epoch `1`, `PlayerId(1)`).
    ///
    /// Invalid config bounds are sanitized via [`SessionConfig::sanitized`] so
    /// construction never panics; callers wishing strict validation can call
    /// [`SessionConfig::validate`] beforehand.
    pub fn new_host(
        host_name: impl Into<String>,
        host_endpoint_hint: Option<String>,
        manifest: ManifestDigest,
        config: SessionConfig,
    ) -> Self {
        let host_name = host_name.into();
        let config = config.sanitized();
        let initial_period = SimSpeed::NORMAL.period_ms();
        let target_delay = config.tick_delay;
        let session = SessionState::new(host_name.clone(), host_endpoint_hint.clone(), config);
        let host_next_player_id = session.next_player_id;
        Self {
            role: PlayerRole::Host,
            local_name: host_name,
            local_endpoint_hint: host_endpoint_hint,
            local_player_id: Some(PlayerId::INITIAL_HOST),
            manifest,
            build: BUILD_ID,
            session,
            pending_batches: BTreeMap::new(),
            retained_batches: BTreeMap::new(),
            local_fingerprints: BTreeMap::new(),
            pending_host_fingerprints: BTreeMap::new(),
            last_reported_host_fp: None,
            local_step_us: 0,
            primed: true,
            target_buffer_delay: target_delay,
            host_next_player_id,
            next_schedule_tick: Tick(1),
            next_snapshot_id: 1,
            host_peers_by_addr: BTreeMap::new(),
            host_pending_commands: VecDeque::new(),
            host_peer_queued_counts: BTreeMap::new(),
            applied_peer_seqs: BTreeMap::new(),
            applied_peer_focus_acquire_seqs: BTreeMap::new(),
            host_system_commands: VecDeque::new(),
            pending_snapshots: BTreeMap::new(),
            active_snapshot_txs: BTreeMap::new(),
            smoothed_pacing_ms: initial_period,
            host_addr: None,
            peer_phase: PeerConnectionPhase::Joined,
            failed_host_candidates: BTreeSet::new(),
            peer_outbound: VecDeque::new(),
            peer_pending_resync: None,
            peer_pending_snapshot_ack: None,
            peer_in_flight_seqs: BTreeMap::new(),
            next_command_seq: CommandSeq(1),
            active_snapshot_rx: None,
            pending_snapshot_install: None,
            last_snapshot_stamped_seq: None,
            last_snapshot_stamped_focus_acquire_seq: None,
            awaiting_snapshot_id: None,
            highest_received_snapshot_id: None,
            resync_requested: false,
            snapshot_retry_count: 0,
            hello_sent: true,
            events: VecDeque::new(),
        }
    }

    /// Creates a new peer node ready to connect to `host_addr`.
    pub fn new_peer(
        player_name: impl Into<String>,
        local_endpoint_hint: Option<String>,
        manifest: ManifestDigest,
        host_addr: PeerAddress,
    ) -> Self {
        let config = SessionConfig::default();
        let target_delay = config.tick_delay;
        let session = SessionState::new("host", None, config);
        let host_next_player_id = session.next_player_id;
        Self {
            role: PlayerRole::Peer,
            local_name: player_name.into(),
            local_endpoint_hint,
            local_player_id: None,
            manifest,
            build: BUILD_ID,
            session,
            pending_batches: BTreeMap::new(),
            retained_batches: BTreeMap::new(),
            local_fingerprints: BTreeMap::new(),
            pending_host_fingerprints: BTreeMap::new(),
            last_reported_host_fp: None,
            local_step_us: 0,
            primed: false,
            target_buffer_delay: target_delay,
            host_next_player_id,
            next_schedule_tick: Tick(1),
            next_snapshot_id: 1,
            host_peers_by_addr: BTreeMap::new(),
            host_pending_commands: VecDeque::new(),
            host_peer_queued_counts: BTreeMap::new(),
            applied_peer_seqs: BTreeMap::new(),
            applied_peer_focus_acquire_seqs: BTreeMap::new(),
            host_system_commands: VecDeque::new(),
            pending_snapshots: BTreeMap::new(),
            active_snapshot_txs: BTreeMap::new(),
            smoothed_pacing_ms: SimSpeed::NORMAL.period_ms(),
            host_addr: Some(host_addr),
            peer_phase: PeerConnectionPhase::Connecting,
            failed_host_candidates: BTreeSet::new(),
            peer_outbound: VecDeque::new(),
            peer_pending_resync: None,
            peer_pending_snapshot_ack: None,
            peer_in_flight_seqs: BTreeMap::new(),
            next_command_seq: CommandSeq(1),
            active_snapshot_rx: None,
            pending_snapshot_install: None,
            last_snapshot_stamped_seq: None,
            last_snapshot_stamped_focus_acquire_seq: None,
            awaiting_snapshot_id: None,
            highest_received_snapshot_id: None,
            resync_requested: false,
            snapshot_retry_count: 0,
            hello_sent: false,
            events: VecDeque::new(),
        }
    }

    /// Current role (`Host` or `Peer`).
    pub const fn role(&self) -> PlayerRole {
        self.role
    }

    /// Local assigned [`PlayerId`], once joined.
    pub const fn local_player_id(&self) -> Option<PlayerId> {
        self.local_player_id
    }

    /// Read-only reference to the deterministic [`SessionState`].
    pub const fn session(&self) -> &SessionState {
        &self.session
    }

    /// Mutable access to register simulation-side events such as
    /// [`SessionState::open_blocking_dialog`] or
    /// [`SessionState::apply_script_selection_change`].
    pub fn session_mut(&mut self) -> &mut SessionState {
        &mut self.session
    }

    /// Current target buffer delay (in ticks) on a peer.
    pub const fn target_buffer_delay(&self) -> u32 {
        self.target_buffer_delay
    }

    /// Number of future [`TickBatch`]es currently buffered locally.
    pub fn buffered_batch_count(&self) -> usize {
        self.pending_batches.len()
    }

    /// Whether this peer is currently receiving, waiting for, or awaiting
    /// caller installation of a REDB snapshot.
    pub fn is_syncing(&self) -> bool {
        self.awaiting_snapshot_id.is_some()
            || self.active_snapshot_rx.is_some()
            || self.pending_snapshot_install.is_some()
            || self.resync_requested
    }

    /// Whether this node's local [`SessionState`] is authoritative for
    /// evaluating and submitting player commands (`true` on hosts; on peers,
    /// only once joined and not awaiting failover or snapshot installation).
    pub fn is_ready_for_commands(&self) -> bool {
        self.role == PlayerRole::Host
            || (self.peer_phase == PeerConnectionPhase::Joined && !self.is_syncing())
    }

    /// The build identity this node sends and requires ([`BUILD_ID`] by
    /// default).
    pub const fn build_id(&self) -> BuildId {
        self.build
    }

    /// Replaces this node's build identity, for a test of two builds.
    /// Set it before [`LockstepNode::send_hello`]; the host compares each
    /// `Hello` with its value when the `Hello` arrives.
    pub fn set_build_id(&mut self, build: BuildId) {
        self.build = build;
    }

    /// Current adaptive pacing period in milliseconds.
    pub const fn pacing_hint_ms(&self) -> u32 {
        self.smoothed_pacing_ms
    }

    /// Number of active host-side snapshot streams still draining chunks.
    pub fn active_snapshot_tx_count(&self) -> usize {
        self.active_snapshot_txs.len()
    }

    /// Drains accumulated high-level [`NodeEvent`]s in FIFO order.
    pub fn drain_events(&mut self) -> Vec<NodeEvent> {
        self.events.drain(..).collect()
    }

    /// Initiates a peer's `Hello` handshake over `transport`.
    pub fn send_hello<T: Transport>(&mut self, transport: &mut T) -> Result<(), SessionError> {
        if self.role != PlayerRole::Peer {
            return Err(SessionError::NotPeer);
        }
        let Some(host_addr) = self.host_addr.clone() else {
            return Err(SessionError::NotPeer);
        };
        transport.send(
            &host_addr,
            WireMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                player_name: self.local_name.clone(),
                manifest: self.manifest,
                endpoint_hint: self.local_endpoint_hint.clone(),
                build: self.build,
            },
        )?;
        self.hello_sent = true;
        Ok(())
    }

    /// Submits a local player [`Command`].
    ///
    /// - On the host, queues directly into the FIFO command queue (bounded by
    ///   per-peer ingress limit).
    /// - On a peer, sends [`WireMessage::SubmitCommand`] to the host with a
    ///   monotonic [`CommandSeq`].
    pub fn submit_command<T: Transport>(
        &mut self,
        transport: &mut T,
        command: Command,
    ) -> Result<(), SessionError> {
        self.submit_command_tracked(transport, command).map(|_| ())
    }

    /// Like [`Self::submit_command`], returning the peer [`CommandSeq`] assigned
    /// to a peer submission (`None` on host, where ingress enqueue is immediate)
    /// so callers can reconcile [`NodeEvent::CommandDropped`].
    pub fn submit_command_tracked<T: Transport>(
        &mut self,
        transport: &mut T,
        command: Command,
    ) -> Result<Option<CommandSeq>, SessionError> {
        if command.is_system_membership() {
            return Err(SessionError::NotHost);
        }
        match self.role {
            PlayerRole::Host => {
                let id = self.local_player_id.ok_or(SessionError::UnassignedPlayer)?;
                if !self.single_command_fits_batch(id, &command) {
                    let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
                    return Err(TransportError::Protocol(
                        crate::error::ProtocolError::FrameTooLarge {
                            len: MAX_WIRE_FRAME_BYTES,
                            max: max_batch_bytes,
                        },
                    )
                    .into());
                }
                if !self.enqueue_host_command(id, None, command) {
                    return Err(
                        TransportError::Backpressure(format!("host queue full for {id}")).into(),
                    );
                }
                Ok(None)
            }
            PlayerRole::Peer => {
                let Some(id) = self.local_player_id else {
                    return Err(SessionError::UnassignedPlayer);
                };
                if !self.single_command_fits_batch(id, &command) {
                    let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
                    return Err(TransportError::Protocol(
                        crate::error::ProtocolError::FrameTooLarge {
                            len: MAX_WIRE_FRAME_BYTES,
                            max: max_batch_bytes,
                        },
                    )
                    .into());
                }
                let seq = self.next_command_seq;
                self.peer_in_flight_seqs.insert(seq, None);
                if let Err(err) = self.enqueue_peer_to_host(
                    transport,
                    WireMessage::SubmitCommand {
                        epoch: self.session.epoch,
                        seq,
                        command,
                    },
                ) {
                    self.peer_in_flight_seqs.remove(&seq);
                    return Err(err);
                }
                self.next_command_seq = seq.next();
                Ok(Some(seq))
            }
        }
    }

    /// Remaining local command queue slots before backpressure would reject a
    /// new command submission for the local player. Callers submitting
    /// multi-command drags/fills can check this upfront to avoid enqueuing a
    /// partial prefix.
    pub fn local_command_queue_headroom(&self) -> usize {
        match self.role {
            PlayerRole::Host => {
                let Some(id) = self.local_player_id else {
                    return 0;
                };
                let max_queued = self.max_peer_ingress_queue();
                let current = self.host_peer_queued_counts.get(&id).copied().unwrap_or(0);
                max_queued.saturating_sub(current)
            }
            PlayerRole::Peer => {
                if !self.is_ready_for_commands()
                    || self.local_player_id.is_none()
                    || self.host_addr.is_none()
                {
                    return 0;
                }
                let outbound_room =
                    MAX_PEER_OUTBOUND_QUEUE.saturating_sub(self.peer_outbound.len());
                let host_ingress_room = self
                    .max_peer_ingress_queue()
                    .saturating_sub(self.peer_in_flight_seqs.len());
                outbound_room.min(host_ingress_room)
            }
        }
    }

    /// Peer-only: inspects the pending snapshot's authoritative [`SessionState`]
    /// before [`Self::confirm_snapshot_applied`] installs it and sends the
    /// completion ACK, allowing callers to transactionally verify/stage the VM
    /// snapshot first.
    pub fn pending_snapshot_session(&self, snapshot_id: SnapshotId) -> Option<&SessionState> {
        self.pending_snapshot_install
            .as_ref()
            .filter(|p| p.snapshot_id == snapshot_id)
            .map(|p| &p.session)
    }

    /// Clears any staged snapshot install together with any queued
    /// [`NodeEvent::ApplySnapshot`] still sitting in `self.events` from the
    /// same `poll()` pass so a superseded snapshot (e.g. final chunk followed
    /// immediately by `HostTakeover`, promotion, or resync reset) can never
    /// disconnect the peer on a missing pending session.
    fn clear_pending_snapshot_install(&mut self) {
        self.pending_snapshot_install = None;
        self.events
            .retain(|ev| !matches!(ev, NodeEvent::ApplySnapshot { .. }));
    }

    /// Confirms that the caller has finished loading the REDB snapshot emitted
    /// via [`NodeEvent::ApplySnapshot`], atomically installing the snapshot's
    /// [`SessionState`], unblocking tick stepping, and acknowledging completion
    /// to the host.
    pub fn confirm_snapshot_applied<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
    ) -> Result<(), SessionError> {
        if self.role != PlayerRole::Peer {
            return Err(SessionError::NotPeer);
        }
        let Some(pending) = self.pending_snapshot_install.as_ref() else {
            return Err(SessionError::UnknownSnapshot(snapshot_id));
        };
        if pending.snapshot_id != snapshot_id {
            return Err(SessionError::UnknownSnapshot(snapshot_id));
        }
        let pending = self
            .pending_snapshot_install
            .take()
            .ok_or(SessionError::UnknownSnapshot(snapshot_id))?;

        let at_tick = pending.at_tick;
        self.session = pending.session;
        self.session.current_tick = at_tick;
        self.applied_peer_seqs = pending.stamped_command_seqs;
        self.applied_peer_focus_acquire_seqs = pending.stamped_focus_acquire_seqs;
        self.last_snapshot_stamped_seq = self
            .local_player_id
            .and_then(|id| self.applied_peer_seqs.get(&id).copied());
        self.last_snapshot_stamped_focus_acquire_seq = self
            .local_player_id
            .and_then(|id| self.applied_peer_focus_acquire_seqs.get(&id).copied());
        // Only retire commands explicitly stamped into this snapshot. Any
        // newer submitted commands may still be sitting in host ingress
        // (`host_pending_commands`) waiting to be stamped on a post-snapshot
        // tick; silently lost commands still age out via `step_next_tick`.
        if let Some(stamped) = self.last_snapshot_stamped_seq {
            self.peer_in_flight_seqs.retain(|&seq, _| seq > stamped);
        }
        // Drop buffered batches at or before `at_tick`; keep strictly newer batches.
        self.pending_batches.retain(|&t, _| t > at_tick);
        // Drop any pre-snapshot `TickAck` still queued in `peer_outbound` so
        // it cannot flush behind the priority `SnapshotAck(complete=true)` and
        // trigger a spurious second drift resync on the host.
        self.peer_outbound
            .retain(|msg| !matches!(msg, WireMessage::TickAck { .. }));
        self.local_fingerprints.clear();
        self.pending_host_fingerprints.clear();
        self.awaiting_snapshot_id = None;
        self.resync_requested = false;
        self.peer_pending_resync = None;
        self.snapshot_retry_count = 0;
        self.primed = false;

        // Queue completion ACK onto the dedicated high-priority peer control
        // slot so even a saturated `peer_outbound` can never drop it and
        // strand the host in Syncing.
        self.queue_peer_snapshot_complete_ack(transport, snapshot_id, pending.total_chunks);
        Ok(())
    }

    /// Peer-only: returns this peer's highest [`CommandSeq`] stamped into any
    /// batch at `<= at_tick` in the most recently confirmed snapshot, if any.
    pub fn last_snapshot_stamped_seq(&self) -> Option<CommandSeq> {
        self.last_snapshot_stamped_seq
    }

    /// Peer-only: returns this peer's highest [`Command::AcquireFocusPause`]
    /// [`CommandSeq`] stamped into any batch at `<= at_tick` in the most
    /// recently confirmed snapshot, if any.
    pub fn last_snapshot_stamped_focus_acquire_seq(&self) -> Option<CommandSeq> {
        self.last_snapshot_stamped_focus_acquire_seq
    }

    /// Returns the local player's highest applied [`Command::AcquireFocusPause`]
    /// [`CommandSeq`] observed up through `session.current_tick`, if any.
    pub fn applied_local_focus_acquire_seq(&self) -> Option<CommandSeq> {
        self.local_player_id
            .and_then(|id| self.applied_peer_focus_acquire_seqs.get(&id).copied())
    }

    /// Peer-only: signals that the currently awaited failover host candidate
    /// could not be reached (e.g. caller timeout), deterministically advancing
    /// to the next surviving host candidate or ending the session.
    pub fn failover_candidate_unreachable<T: Transport>(&mut self, transport: &mut T) {
        if self.role != PlayerRole::Peer {
            return;
        }
        if let PeerConnectionPhase::AwaitingFailover { expected_host, .. } = self.peer_phase {
            self.failed_host_candidates.insert(expected_host);
            self.advance_failover_candidate(transport);
        }
    }

    /// Gracefully leaves the session, notifying peers/host via `Goodbye`.
    pub fn leave_gracefully<T: Transport>(
        &mut self,
        transport: &mut T,
    ) -> Result<(), SessionError> {
        let msg = WireMessage::Goodbye {
            epoch: self.session.epoch,
            reason: if self.role == PlayerRole::Host {
                LeaveReason::HostDisconnected
            } else {
                LeaveReason::Voluntary
            },
        };
        match self.role {
            PlayerRole::Host => {
                let addrs: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
                for addr in addrs {
                    let _ = transport.send(&addr, msg.clone());
                    let _ = transport.disconnect(&addr);
                }
            }
            PlayerRole::Peer => {
                if let Some(host_addr) = self.host_addr.clone() {
                    let _ = transport.send(&host_addr, msg);
                    let _ = transport.disconnect(&host_addr);
                }
            }
        }
        Ok(())
    }

    /// Polls `transport` for incoming events and messages, flushes any pending
    /// outbound retries and active snapshot chunk streams, and queues
    /// [`NodeEvent`]s.
    pub fn poll<T: Transport>(&mut self, transport: &mut T) {
        let incoming = transport.drain_events();
        for event in incoming {
            match event {
                TransportEvent::PeerConnected { peer } => {
                    self.handle_peer_connected(transport, peer);
                }
                TransportEvent::PeerDisconnected { peer, reason } => {
                    self.handle_peer_disconnected(transport, peer, reason);
                }
                TransportEvent::Message { from, message } => {
                    self.handle_message(transport, from, message);
                }
            }
        }
        if self.role == PlayerRole::Host {
            self.pump_snapshot_txs(transport);
            self.flush_all_peer_outbound(transport);
        } else {
            self.flush_peer_to_host(transport);
        }
    }

    /// Host-only: sequences queued commands into the next [`TickBatch`]
    /// (preserving host receipt order and encoded-frame size limits), queues it
    /// on every connected peer's ordered outbound pipeline, and buffers it
    /// locally.
    ///
    /// Respects adaptive pacing: if any ready peer's `last_acked_tick` lags
    /// behind `next_schedule_tick` by more than `max_ticks_ahead_of_slowest`,
    /// returns [`HostStepResult::WaitingForSlowestPeer`] without advancing.
    pub fn advance_host_tick<T: Transport>(
        &mut self,
        transport: &mut T,
    ) -> Result<HostStepResult, SessionError> {
        self.advance_host_tick_with_local_command(transport, None)
            .map(|(res, _)| res)
    }

    /// Like [`Self::advance_host_tick`], optionally trying to stamp one staged
    /// local host command (`local_command`) directly into the scheduled batch
    /// only if pacing, per-peer quota, FIFO ordering, and the encoded batch
    /// byte budget all allow stamping it right now. Returns `(result, stamped)`:
    /// when `stamped` is `false`, `local_command` was NOT queued into
    /// `host_pending_commands` and stays cancellable by the caller.
    pub fn advance_host_tick_with_local_command<T: Transport>(
        &mut self,
        transport: &mut T,
        local_command: Option<Command>,
    ) -> Result<(HostStepResult, bool), SessionError> {
        if self.role != PlayerRole::Host {
            return Err(SessionError::NotHost);
        }

        // First drain any pending outbound frames or snapshot chunks.
        self.pump_snapshot_txs(transport);
        self.flush_all_peer_outbound(transport);

        // Adaptive pacing: do not outrun the slowest ready peer past the window.
        let mut slowest: Option<(PlayerId, Tick)> = None;
        for track in self.host_peers_by_addr.values() {
            if !matches!(track.status, PeerStatus::Ready) {
                continue;
            }
            match slowest {
                None => slowest = Some((track.player_id, track.last_acked_tick)),
                Some((_, cur)) if track.last_acked_tick < cur => {
                    slowest = Some((track.player_id, track.last_acked_tick));
                }
                _ => {}
            }
        }
        if let Some((slowest_peer, slowest_tick)) = slowest {
            let lead = self
                .next_schedule_tick
                .checked_sub(slowest_tick)
                .unwrap_or(0);
            if lead > self.session.config.max_ticks_ahead_of_slowest {
                return Ok((
                    HostStepResult::WaitingForSlowestPeer {
                        slowest_peer,
                        slowest_tick,
                    },
                    false,
                ));
            }
        }

        let tick = self.next_schedule_tick;
        let pacing_hint_ms = self.compute_host_pacing_ms();
        self.smoothed_pacing_ms = pacing_hint_ms;
        let host_fingerprint = self.last_reported_host_fp.take();

        let mut batch = TickBatch {
            epoch: self.session.epoch,
            tick,
            commands: Vec::new(),
            pacing_hint_ms,
            host_fingerprint,
            stamped_command_seqs: BTreeMap::new(),
            stamped_focus_acquire_seqs: BTreeMap::new(),
        };
        let mut seq = 0u32;
        let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);

        // 1. Host system membership/failover commands first, in FIFO order,
        //    also budgeted against `max_batch_bytes` so a batch can never exceed
        //    the wire frame limit even under simultaneous tick-0 joins.
        let host_id = self.session.host_id;
        let mut stamped_joins: Vec<PlayerId> = Vec::new();
        let mut byte_deferred = false;
        while let Some(cmd) = self.host_system_commands.pop_front() {
            let join_pid = match &cmd {
                Command::PlayerJoined { player_id, .. } => Some(*player_id),
                _ => None,
            };
            batch.commands.push(StampedCommand {
                tick,
                sequence: seq,
                issuer: host_id,
                command: cmd,
            });
            let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
            if !encoded_ok && batch.commands.len() > 1 {
                let popped = batch.commands.pop().expect("just pushed");
                self.host_system_commands.push_front(popped.command);
                byte_deferred = true;
                break;
            }
            if let Some(pid) = join_pid {
                stamped_joins.push(pid);
            }
            seq = seq.saturating_add(1);
        }

        // 2. Player commands in exact FIFO host receipt order, respecting both
        //    per-peer per-tick quota AND encoded wire-frame size budget.
        let per_peer_cap = self.session.config.max_commands_per_peer_per_tick.max(1);
        let mut taken_per_peer: BTreeMap<PlayerId, usize> = BTreeMap::new();
        let mut deferred: VecDeque<(PlayerId, Option<CommandSeq>, Command)> = VecDeque::new();
        let mut dropped_oversized: Vec<(PlayerId, CommandSeq)> = Vec::new();

        while let Some((player_id, client_seq, cmd)) = self.host_pending_commands.pop_front() {
            let taken = taken_per_peer.get(&player_id).copied().unwrap_or(0);
            if taken >= per_peer_cap {
                deferred.push_back((player_id, client_seq, cmd));
                continue;
            }
            let is_focus_acquire = matches!(cmd, Command::AcquireFocusPause { .. });
            let candidate = StampedCommand {
                tick,
                sequence: seq,
                issuer: player_id,
                command: cmd,
            };
            batch.commands.push(candidate);
            let prev_stamped_seq = client_seq.map(|cseq| {
                let prev = batch.stamped_command_seqs.get(&player_id).copied();
                batch
                    .stamped_command_seqs
                    .entry(player_id)
                    .and_modify(|cur| *cur = (*cur).max(cseq))
                    .or_insert(cseq);
                prev
            });
            let prev_focus_acquire_seq = client_seq.filter(|_| is_focus_acquire).map(|cseq| {
                let prev = batch.stamped_focus_acquire_seqs.get(&player_id).copied();
                batch
                    .stamped_focus_acquire_seqs
                    .entry(player_id)
                    .and_modify(|cur| *cur = (*cur).max(cseq))
                    .or_insert(cseq);
                prev
            });
            let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
            if !encoded_ok {
                let popped = batch.commands.pop().expect("just pushed");
                if let Some(prev) = prev_stamped_seq {
                    match prev {
                        Some(old) => {
                            batch.stamped_command_seqs.insert(player_id, old);
                        }
                        None => {
                            batch.stamped_command_seqs.remove(&player_id);
                        }
                    }
                }
                if let Some(prev) = prev_focus_acquire_seq {
                    match prev {
                        Some(old) => {
                            batch.stamped_focus_acquire_seqs.insert(player_id, old);
                        }
                        None => {
                            batch.stamped_focus_acquire_seqs.remove(&player_id);
                        }
                    }
                }
                if batch.commands.is_empty() {
                    // Single command alone exceeds `max_batch_bytes`: drop it
                    // rather than head-of-line blocking the entire session forever.
                    if let Some(count) = self.host_peer_queued_counts.get_mut(&player_id) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            self.host_peer_queued_counts.remove(&player_id);
                        }
                    }
                    if let Some(cseq) = client_seq {
                        dropped_oversized.push((player_id, cseq));
                    }
                    continue;
                }
                deferred.push_back((popped.issuer, client_seq, popped.command));
                // Preserve exact FIFO order for remaining commands in queue.
                while let Some(rest) = self.host_pending_commands.pop_front() {
                    deferred.push_back(rest);
                }
                byte_deferred = true;
                break;
            }
            seq = seq.saturating_add(1);
            taken_per_peer.insert(player_id, taken + 1);
            if let Some(count) = self.host_peer_queued_counts.get_mut(&player_id) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.host_peer_queued_counts.remove(&player_id);
                }
            }
        }
        self.host_pending_commands = deferred;
        for (pid, cseq) in dropped_oversized {
            if let Some(addr) = self
                .host_peers_by_addr
                .iter()
                .find(|(_, t)| t.player_id == pid)
                .map(|(a, _)| a.clone())
            {
                self.enqueue_peer_message(
                    transport,
                    &addr,
                    WireMessage::CommandDropped {
                        epoch: self.session.epoch,
                        seq: cseq,
                    },
                );
            }
        }

        // 3. Optional staged local host command: stamp directly only when no
        //    earlier commands were byte-deferred, the host has no earlier
        //    deferred commands and still has per-tick quota room, and the
        //    encoded batch stays within `max_batch_bytes`.
        let mut local_cmd_stamped = false;
        if let Some(cmd) = local_command
            && !cmd.is_system_membership()
            && !byte_deferred
            && let Some(local_id) = self.local_player_id
            && !self
                .host_pending_commands
                .iter()
                .any(|(pid, _, _)| *pid == local_id)
        {
            let taken = taken_per_peer.get(&local_id).copied().unwrap_or(0);
            if taken < per_peer_cap {
                batch.commands.push(StampedCommand {
                    tick,
                    sequence: seq,
                    issuer: local_id,
                    command: cmd,
                });
                let encoded_ok = encode_payload(&WireMessage::TickBatch(batch.clone()))
                    .is_ok_and(|bytes| bytes.len() <= max_batch_bytes);
                if encoded_ok {
                    local_cmd_stamped = true;
                } else {
                    let _ = batch.commands.pop();
                }
            }
        }

        // Mark stamped joins so a subsequent disconnect always emits PlayerLeft.
        for pid in stamped_joins {
            for track in self.host_peers_by_addr.values_mut() {
                if track.player_id == pid && track.join_lifecycle == JoinLifecycle::JoinQueued {
                    track.join_lifecycle = JoinLifecycle::JoinStamped;
                }
            }
        }

        self.next_schedule_tick = tick.next();
        self.record_retained_batch(batch.clone());
        self.pending_batches.insert(tick, batch.clone());

        // Queue batch onto every tracked peer's ordered outbound pipeline.
        // While a peer has an active snapshot transfer (header, chunks, or
        // catch-up batches still draining), append newly scheduled live ticks
        // behind `tx.catchup_batches` so live ticks can never overtake the
        // snapshot or earlier catch-up ticks under backpressure and strand
        // the syncing peer.
        let max_catchup = self
            .session
            .config
            .max_buffered_batches()
            .max(MAX_PEER_OUTBOUND_QUEUE);
        let recipients: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
        for addr in recipients {
            if let Some(tx) = self
                .active_snapshot_txs
                .values_mut()
                .find(|tx| tx.peer == addr)
            {
                if tx.catchup_batches.len() >= max_catchup {
                    let _ = transport.disconnect(&addr);
                    self.remove_host_peer(addr, LeaveReason::Disconnected);
                } else {
                    tx.catchup_batches.push_back(batch.clone());
                }
                continue;
            }
            if let Some(track) = self.host_peers_by_addr.get_mut(&addr) {
                track.last_sent_tick = tick;
            }
            self.enqueue_peer_message(transport, &addr, WireMessage::TickBatch(batch.clone()));
        }

        Ok((HostStepResult::Scheduled(batch), local_cmd_stamped))
    }

    /// Returns whether the next tick (`session.current_tick + 1`) is ready to
    /// execute under the current buffer delay policy.
    ///
    /// - When `flush` is `false` on a peer, requires at least
    ///   `target_buffer_delay.max(1)` contiguous buffered batches starting at
    ///   `current_tick + 1` so the configured tick delay behind the host is
    ///   both established on startup and maintained during steady-state play.
    /// - When `flush` is `true`, executes any contiguous buffered tick without
    ///   waiting for the buffer threshold (useful for catch-up or teardown).
    /// - While syncing or awaiting host failover, always returns `false`.
    pub fn can_step_tick(&self, flush: bool) -> bool {
        if self.is_syncing() {
            return false;
        }
        if matches!(
            self.peer_phase,
            PeerConnectionPhase::AwaitingFailover { .. }
        ) {
            return false;
        }
        let next = self.session.current_tick.next();
        if !self.pending_batches.contains_key(&next) {
            return false;
        }
        if self.role == PlayerRole::Host || flush {
            return true;
        }
        let min_buf = (self.target_buffer_delay as usize).max(1);
        self.contiguous_buffered_len(next) >= min_buf
    }

    /// Executes the next ready [`TickBatch`] against [`SessionState`], returning
    /// the [`AppliedBatch`] for the simulation VM to execute.
    pub fn step_next_tick(&mut self, flush: bool) -> Result<Option<AppliedBatch>, SessionError> {
        if !self.can_step_tick(flush) {
            return Ok(None);
        }
        let next = self.session.current_tick.next();
        let Some(batch) = self.pending_batches.remove(&next) else {
            return Ok(None);
        };
        if self.role == PlayerRole::Peer {
            self.primed = true;
            self.smoothed_pacing_ms = batch.pacing_hint_ms;
        }
        let applied = self.session.apply_batch(&batch)?;
        for (&pid, &cseq) in &batch.stamped_command_seqs {
            self.applied_peer_seqs
                .entry(pid)
                .and_modify(|cur| *cur = (*cur).max(cseq))
                .or_insert(cseq);
        }
        if let Some(local_id) = self.local_player_id
            && let Some(&applied_seq) = batch.stamped_command_seqs.get(&local_id)
        {
            self.peer_in_flight_seqs.retain(|&s, _| s > applied_seq);
        }
        if self.role == PlayerRole::Peer && !self.peer_in_flight_seqs.is_empty() {
            // Age out commands already handed to transport that were never
            // stamped or dropped within a generous tick window (e.g. silent
            // frame loss during a partition without disconnect) so build
            // headroom can never wedge at zero.
            let per_tick = self.session.config.max_commands_per_peer_per_tick.max(1);
            let drain_ticks = self.max_peer_ingress_queue().div_ceil(per_tick) as u64;
            let stale_window = self
                .session
                .config
                .max_ticks_ahead_of_slowest
                .saturating_add(u64::from(self.session.config.tick_delay))
                .saturating_add(drain_ticks)
                .saturating_add(8);
            let now_tick = self.session.current_tick.0;
            self.peer_in_flight_seqs.retain(|_, sent_tick| {
                !sent_tick.is_some_and(|st| now_tick.saturating_sub(st.0) >= stale_window)
            });
        }
        for (&pid, &cseq) in &batch.stamped_focus_acquire_seqs {
            self.applied_peer_focus_acquire_seqs
                .entry(pid)
                .and_modify(|cur| *cur = (*cur).max(cseq))
                .or_insert(cseq);
        }
        // Keep sequence tracking maps bounded to currently active players on
        // both hosts and peers once `PlayerLeft` removes a departed player.
        let active_players = &self.session.players;
        self.applied_peer_seqs
            .retain(|pid, _| active_players.contains_key(pid));
        self.applied_peer_focus_acquire_seqs
            .retain(|pid, _| active_players.contains_key(pid));
        // Transition any JoinStamped peers now present in `session.players` to Active.
        if self.role == PlayerRole::Host {
            for track in self.host_peers_by_addr.values_mut() {
                if track.join_lifecycle == JoinLifecycle::JoinStamped
                    && self.session.players.contains_key(&track.player_id)
                {
                    track.join_lifecycle = JoinLifecycle::Active;
                }
            }
        }
        self.record_retained_batch(batch);
        Ok(Some(applied))
    }

    /// Executes all currently ready contiguous ticks (respecting `flush`).
    ///
    /// Note: when reporting periodic state fingerprints, prefer stepping one
    /// tick at a time via [`Self::step_next_tick`] followed immediately by
    /// [`Self::report_local_tick`] so each world hash pairs with its exact
    /// [`SessionState`] tick.
    pub fn drain_ready_ticks(&mut self, flush: bool) -> Result<Vec<AppliedBatch>, SessionError> {
        let mut out = Vec::new();
        while let Some(applied) = self.step_next_tick(flush)? {
            out.push(applied);
        }
        Ok(out)
    }

    /// Reports the local simulation's execution of `tick`, its step duration in
    /// microseconds (for adaptive pacing), and optional state fingerprint.
    ///
    /// Enforces `tick == self.session.current_tick` so a world hash from an
    /// earlier tick can never be paired with a later [`SessionState`].
    pub fn report_local_tick<T: Transport>(
        &mut self,
        transport: &mut T,
        tick: Tick,
        sim_step_us: u32,
        world_hash: Option<[u8; 32]>,
    ) -> Result<(), SessionError> {
        if tick != self.session.current_tick {
            return Err(SessionError::UnexpectedTick {
                expected: self.session.current_tick,
                actual: tick,
            });
        }
        self.local_step_us = sim_step_us.min(MAX_PACING_STEP_US);
        let is_fp_tick = self.session.config.fingerprint_interval > 0
            && tick.0 > 0
            && tick
                .0
                .is_multiple_of(self.session.config.fingerprint_interval);

        let fingerprint = world_hash.map(|wh| self.session.combined_fingerprint(wh));
        if let Some(fp) = fingerprint {
            // Always record latest executed tick fingerprint (for failover verification)
            // and periodic interval fingerprints (for drift checks).
            self.record_local_fingerprint(tick, fp);
            if is_fp_tick && self.role == PlayerRole::Host {
                self.last_reported_host_fp = Some((tick, fp));
            }
        }

        if self.role == PlayerRole::Peer && self.peer_phase == PeerConnectionPhase::Joined {
            self.pending_host_fingerprints.retain(|&t, _| t >= tick);
            if let Some(host_fp) = self.pending_host_fingerprints.remove(&tick)
                && let Some(local_fp) = fingerprint
                && !self.is_syncing()
                && local_fp != host_fp
            {
                if let Some(local_id) = self.local_player_id {
                    self.events.push_back(NodeEvent::DriftDetected {
                        player_id: local_id,
                        tick,
                        expected: host_fp,
                        actual: local_fp,
                    });
                }
                if !self.resync_requested {
                    self.resync_requested = true;
                    self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
                }
            }
            let ack_fp = if is_fp_tick { fingerprint } else { None };
            let ack_res = self.enqueue_peer_to_host(
                transport,
                WireMessage::TickAck {
                    epoch: self.session.epoch,
                    tick,
                    sim_step_us: self.local_step_us,
                    fingerprint: ack_fp,
                },
            );
            if !self.is_syncing() {
                ack_res?;
            }
        }
        Ok(())
    }

    /// Host-only: validates, compresses, and begins streaming a chunked REDB
    /// snapshot for a pending [`NodeEvent::SnapshotNeeded`] request.
    ///
    /// If the peer's transport hits backpressure, remaining chunks stay queued
    /// in an active transfer cursor and resume automatically on subsequent
    /// [`Self::poll`] / [`Self::advance_host_tick`] calls without losing the
    /// transfer.
    pub fn send_snapshot<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
        world_hash: [u8; 32],
        redb_bytes: Vec<u8>,
        compression: SnapshotCompression,
        chunk_size: u32,
    ) -> Result<(), SessionError> {
        if self.role != PlayerRole::Host {
            return Err(SessionError::NotHost);
        }
        let req = self
            .pending_snapshots
            .get(&snapshot_id)
            .cloned()
            .ok_or(SessionError::UnknownSnapshot(snapshot_id))?;

        let at_tick = self.session.current_tick;
        let state_fingerprint = self.session.combined_fingerprint(world_hash);
        let envelope = SnapshotEnvelope {
            session: self.session.clone(),
            redb_bytes,
            stamped_command_seqs: self.applied_peer_seqs.clone(),
            stamped_focus_acquire_seqs: self.applied_peer_focus_acquire_seqs.clone(),
        };
        // Validate and compress BEFORE consuming the pending request.
        let sender = SnapshotSender::from_envelope(
            snapshot_id,
            self.session.epoch,
            at_tick,
            state_fingerprint,
            &envelope,
            compression,
            if chunk_size == 0 {
                DEFAULT_SNAPSHOT_CHUNK_BYTES
            } else {
                chunk_size
            },
        )?;

        self.pending_snapshots.remove(&snapshot_id);

        // Record snapshot tick and, if this peer's `PlayerJoined` has not yet
        // been queued (including retries after an earlier mid-game join snapshot
        // overflowed or failed), emit `PlayerJoined` strictly after `at_tick`
        // so joiners load `at_tick` and replay identically.
        if let Some(track) = self.host_peers_by_addr.get_mut(&req.peer) {
            if let PeerStatus::Syncing { snapshot_tick, .. } = &mut track.status {
                *snapshot_tick = Some(at_tick);
            }
            if let JoinLifecycle::PendingSnapshot {
                name,
                endpoint_hint,
                transport_addr,
            } = &track.join_lifecycle
            {
                let cmd = Command::PlayerJoined {
                    player_id: req.player_id,
                    name: name.clone(),
                    selected_sim: None,
                    camera_rotation: CameraRotation::NORTH,
                    endpoint_hint: endpoint_hint.clone(),
                    transport_addr: Some(transport_addr.clone()),
                };
                track.join_lifecycle = JoinLifecycle::JoinQueued;
                self.host_system_commands.push_back(cmd);
            }
        }

        // Stage any current-epoch batches already scheduled strictly after
        // `at_tick` (not yet executed locally by the host) onto the bounded
        // snapshot stream cursor so `pump_snapshot_txs` drains them strictly
        // AFTER `SnapshotHeader` and chunks under `SNAPSHOT_OUTBOUND_HIGH_WATER`
        // without risking a `MAX_PEER_OUTBOUND_QUEUE` overflow disconnect.
        let catchup_batches: VecDeque<TickBatch> = self
            .pending_batches
            .range(at_tick.next()..)
            .filter(|(_, b)| b.epoch == self.session.epoch)
            .map(|(_, b)| b.clone())
            .collect();
        self.active_snapshot_txs.retain(|_, tx| tx.peer != req.peer);
        self.active_snapshot_txs.insert(
            snapshot_id,
            ActiveSnapshotTx {
                peer: req.peer,
                sender,
                header_sent: false,
                next_chunk: 0,
                catchup_batches,
            },
        );
        self.pump_snapshot_txs(transport);
        self.flush_all_peer_outbound(transport);

        Ok(())
    }

    /// Host-only: aborts an in-progress or pending snapshot transfer.
    pub fn abort_snapshot(&mut self, snapshot_id: SnapshotId) -> bool {
        let a = self.pending_snapshots.remove(&snapshot_id).is_some();
        let b = self.active_snapshot_txs.remove(&snapshot_id).is_some();
        a || b
    }

    /// Host-only: aborts a failed snapshot transfer AND disconnects the
    /// affected peer cleanly with `Goodbye(SessionClosed)` so the peer exits
    /// its sync screen with an explicit error instead of stalling forever.
    pub fn fail_snapshot<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
    ) -> bool {
        let peer = self
            .pending_snapshots
            .remove(&snapshot_id)
            .map(|req| req.peer)
            .or_else(|| {
                self.active_snapshot_txs
                    .remove(&snapshot_id)
                    .map(|tx| tx.peer)
            });
        let Some(peer) = peer else {
            return false;
        };
        let _ = transport.send(
            &peer,
            WireMessage::Goodbye {
                epoch: self.session.epoch,
                reason: LeaveReason::SessionClosed,
            },
        );
        let _ = transport.disconnect(&peer);
        self.handle_peer_disconnected(transport, peer, "snapshot transfer failed".to_owned());
        true
    }

    // -------------------------------------------------------------------------
    // Internal transport & message handlers
    // -------------------------------------------------------------------------

    fn handle_peer_connected<T: Transport>(&mut self, transport: &mut T, peer: PeerAddress) {
        match self.role {
            PlayerRole::Peer => {
                if self.peer_phase == PeerConnectionPhase::Connecting
                    && self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&peer, h.as_str()))
                    && !self.hello_sent
                {
                    self.host_addr = Some(peer);
                    let _ = self.send_hello(transport);
                } else if let PeerConnectionPhase::AwaitingFailover {
                    expected_host,
                    expected_epoch,
                } = self.peer_phase
                    && self
                        .session
                        .players
                        .get(&expected_host)
                        .is_some_and(|p| peer_matches_player(&peer, p))
                {
                    // Prompt the newly promoted host to send `HostTakeover`.
                    let _ = transport.send(
                        &peer,
                        WireMessage::Heartbeat {
                            epoch: expected_epoch,
                            tick: self.session.current_tick,
                            sender: self.local_player_id,
                        },
                    );
                }
            }
            PlayerRole::Host => {
                // If an authenticated surviving peer reconnected after host
                // failover, register it and send `HostTakeover`.
                if let Some(player) = self
                    .session
                    .players
                    .values()
                    .find(|p| p.player_id != self.session.host_id && peer_matches_player(&peer, p))
                    .cloned()
                {
                    self.register_failover_peer(transport, peer, player.player_id);
                }
            }
        }
    }

    fn handle_peer_disconnected<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: PeerAddress,
        _reason: String,
    ) {
        match self.role {
            PlayerRole::Host => {
                self.remove_host_peer(peer, LeaveReason::Disconnected);
            }
            PlayerRole::Peer => match self.peer_phase {
                PeerConnectionPhase::AwaitingFailover { expected_host, .. } => {
                    if self.host_addr.as_ref() == Some(&peer)
                        || self
                            .session
                            .players
                            .get(&expected_host)
                            .is_some_and(|p| peer_matches_player(&peer, p))
                    {
                        self.failed_host_candidates.insert(expected_host);
                        self.advance_failover_candidate(transport);
                    }
                }
                PeerConnectionPhase::Connecting | PeerConnectionPhase::Joined => {
                    if self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&peer, h.as_str()))
                    {
                        self.initiate_host_failover(transport);
                    }
                }
            },
        }
    }

    fn handle_message<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        message: WireMessage,
    ) {
        match message {
            WireMessage::Hello {
                protocol_version,
                player_name,
                manifest,
                endpoint_hint,
                build,
            } => self.on_hello(
                transport,
                from,
                protocol_version,
                player_name,
                manifest,
                endpoint_hint,
                build,
            ),
            WireMessage::Welcome {
                epoch,
                assigned_player,
                host_id,
                config,
                current_tick,
                session_state,
                snapshot_id,
                roster: _,
            } => self.on_welcome(
                from,
                epoch,
                assigned_player,
                host_id,
                config,
                current_tick,
                *session_state,
                snapshot_id,
            ),
            WireMessage::Reject { reason } => {
                if self.role == PlayerRole::Peer
                    && self.peer_phase == PeerConnectionPhase::Connecting
                    && self
                        .host_addr
                        .as_ref()
                        .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
                {
                    self.events.push_back(NodeEvent::JoinRejected(reason));
                }
            }
            WireMessage::SubmitCommand {
                epoch,
                seq,
                command,
            } => self.on_submit_command(transport, from, epoch, seq, command),
            WireMessage::TickBatch(batch) => self.on_tick_batch(transport, from, batch),
            WireMessage::TickAck {
                epoch,
                tick,
                sim_step_us,
                fingerprint,
            } => self.on_tick_ack(from, epoch, tick, sim_step_us, fingerprint),
            WireMessage::RequestSnapshot {
                epoch,
                reason,
                last_known_tick,
            } => self.on_request_snapshot(from, epoch, reason, last_known_tick),
            WireMessage::SnapshotHeader(header) => self.on_snapshot_header(transport, from, header),
            WireMessage::SnapshotChunk(chunk) => self.on_snapshot_chunk(transport, from, chunk),
            WireMessage::SnapshotAck {
                epoch,
                snapshot_id,
                received_chunks: _,
                complete,
            } => self.on_snapshot_ack(from, epoch, snapshot_id, complete),
            WireMessage::HostTakeover {
                new_epoch,
                new_host,
                resume_tick,
                resume_fingerprint,
                session_state,
                roster: _,
            } => self.on_host_takeover(
                transport,
                from,
                new_epoch,
                new_host,
                resume_tick,
                resume_fingerprint,
                *session_state,
            ),
            WireMessage::Heartbeat {
                epoch,
                tick,
                sender,
            } => self.on_heartbeat(transport, from, epoch, tick, sender),
            WireMessage::Goodbye { epoch, reason } => {
                self.on_goodbye(transport, from, epoch, reason);
            }
            WireMessage::CommandDropped { epoch, seq } => {
                if self.role == PlayerRole::Peer
                    && self.peer_phase == PeerConnectionPhase::Joined
                    && self.host_addr.as_ref() == Some(&from)
                    && epoch == self.session.epoch
                {
                    self.peer_in_flight_seqs.remove(&seq);
                    self.events.push_back(NodeEvent::CommandDropped { seq });
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn on_hello<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        protocol_version: u32,
        player_name: String,
        manifest: ManifestDigest,
        endpoint_hint: Option<String>,
        build: BuildId,
    ) {
        if self.role != PlayerRole::Host {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::NotHost {
                        current_host: self.session.host_id,
                    },
                },
            );
            return;
        }
        if protocol_version != PROTOCOL_VERSION {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::ProtocolVersionMismatch {
                        expected: PROTOCOL_VERSION,
                        actual: protocol_version,
                    },
                },
            );
            return;
        }
        if build != self.build {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::BuildMismatch {
                        expected: self.build,
                        actual: build,
                    },
                },
            );
            return;
        }
        if !self.manifest.matches(manifest) {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::ManifestMismatch {
                        expected: self.manifest,
                        actual: manifest,
                    },
                },
            );
            return;
        }
        if player_name.trim().is_empty()
            || player_name.len() > MAX_PLAYER_NAME_BYTES
            || player_name.chars().any(char::is_control)
        {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::InvalidPlayerName,
                },
            );
            return;
        }
        // Bind `endpoint_hint` to the cryptographically authenticated sender and cap its size.
        if let Some(hint) = endpoint_hint.as_deref()
            && (hint.len() > MAX_ENDPOINT_HINT_BYTES || !peer_matches_hint(&from, hint))
        {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::InvalidEndpointHint,
                },
            );
            return;
        }
        if self.host_peers_by_addr.contains_key(&from) {
            return;
        }
        let active_and_reserved = self.session.players.len() + self.reserved_unapplied_joins();
        if active_and_reserved >= usize::from(self.session.config.max_players) {
            let _ = transport.send(
                &from,
                WireMessage::Reject {
                    reason: RejectReason::SessionFull {
                        max_players: self.session.config.max_players,
                    },
                },
            );
            return;
        }

        // Allocate provisionally in host bookkeeping WITHOUT mutating hashed `SessionState`.
        let assigned_player = self.allocate_provisional_player_id();
        let needs_snapshot =
            self.session.current_tick > Tick::ZERO || self.next_schedule_tick > Tick(1);

        let snapshot_id = if needs_snapshot {
            let sid = self.allocate_snapshot_id();
            self.pending_snapshots.insert(
                sid,
                PendingSnapshotRequest {
                    peer: from.clone(),
                    player_id: assigned_player,
                },
            );
            self.host_peers_by_addr.insert(
                from.clone(),
                HostPeerTrack {
                    player_id: assigned_player,
                    status: PeerStatus::Syncing {
                        snapshot_id: sid,
                        reason: ResyncReason::MidGameJoin,
                        snapshot_tick: None,
                    },
                    join_lifecycle: JoinLifecycle::PendingSnapshot {
                        name: player_name.clone(),
                        endpoint_hint,
                        transport_addr: from.0.clone(),
                    },
                    last_sent_tick: self.session.current_tick,
                    last_acked_tick: self.session.current_tick,
                    last_command_seq: None,
                    reported_step_us: 0,
                    outbound: VecDeque::new(),
                },
            );
            self.events.push_back(NodeEvent::SnapshotNeeded {
                peer: from.clone(),
                player_id: assigned_player,
                snapshot_id: sid,
                reason: ResyncReason::MidGameJoin,
            });
            Some(sid)
        } else {
            self.host_peers_by_addr.insert(
                from.clone(),
                HostPeerTrack {
                    player_id: assigned_player,
                    status: PeerStatus::Ready,
                    join_lifecycle: JoinLifecycle::JoinQueued,
                    last_sent_tick: Tick::ZERO,
                    last_acked_tick: Tick::ZERO,
                    last_command_seq: None,
                    reported_step_us: 0,
                    outbound: VecDeque::new(),
                },
            );
            self.host_system_commands.push_back(Command::PlayerJoined {
                player_id: assigned_player,
                name: player_name.clone(),
                selected_sim: None,
                camera_rotation: CameraRotation::NORTH,
                endpoint_hint,
                transport_addr: Some(from.0.clone()),
            });
            None
        };

        let welcome = WireMessage::Welcome {
            epoch: self.session.epoch,
            assigned_player,
            host_id: self.session.host_id,
            config: self.session.config.clone(),
            current_tick: self.session.current_tick,
            session_state: Box::new(self.session.clone()),
            snapshot_id,
            roster: self.build_host_roster(),
        };
        self.enqueue_peer_message(transport, &from, welcome);

        self.events.push_back(NodeEvent::PeerAccepted {
            peer: from,
            player_id: assigned_player,
            name: player_name,
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn on_welcome(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        assigned_player: PlayerId,
        host_id: PlayerId,
        config: SessionConfig,
        _current_tick: Tick,
        session_state: SessionState,
        snapshot_id: Option<SnapshotId>,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Connecting {
            return;
        }
        // Only accept Welcome from the invited host transport identity.
        if !self
            .host_addr
            .as_ref()
            .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
        {
            return;
        }
        // Validate untrusted SessionConfig and identity fields before using
        // them (prevents clamp panic / deadlock / self-host peer corruption).
        if config.validate().is_err()
            || assigned_player == PlayerId(0)
            || host_id == PlayerId(0)
            || assigned_player == host_id
        {
            self.events
                .push_back(NodeEvent::JoinRejected(RejectReason::InvalidConfig));
            return;
        }

        // Keep authenticated host address in `self.host_addr` WITHOUT mutating
        // `session_state.players` so peer and host `SessionState` fingerprints stay identical.
        self.host_addr = Some(from);
        self.local_player_id = Some(assigned_player);
        self.target_buffer_delay = config.tick_delay;
        self.session = session_state;
        self.session.epoch = epoch;
        self.session.host_id = host_id;
        self.session.config = config;
        self.peer_phase = PeerConnectionPhase::Joined;
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.pending_host_fingerprints.clear();
        self.awaiting_snapshot_id = snapshot_id;
        self.highest_received_snapshot_id = None;
        self.primed = snapshot_id.is_none() && self.target_buffer_delay == 0;
        self.resync_requested = snapshot_id.is_some();
        self.snapshot_retry_count = 0;

        self.events.push_back(NodeEvent::Joined {
            player_id: assigned_player,
            host_id,
            epoch,
            awaiting_snapshot: snapshot_id.is_some(),
        });
    }

    fn on_submit_command<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        seq: CommandSeq,
        command: Command,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        if command.is_system_membership() {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get_mut(&from) else {
            return;
        };
        if !matches!(track.status, PeerStatus::Ready) {
            self.enqueue_peer_message(
                transport,
                &from,
                WireMessage::CommandDropped {
                    epoch: self.session.epoch,
                    seq,
                },
            );
            return;
        }
        if let Some(prev) = track.last_command_seq
            && seq <= prev
        {
            return;
        }
        let player_id = track.player_id;
        if !self.single_command_fits_batch(player_id, &command)
            || !self.enqueue_host_command(player_id, Some(seq), command)
        {
            self.enqueue_peer_message(
                transport,
                &from,
                WireMessage::CommandDropped {
                    epoch: self.session.epoch,
                    seq,
                },
            );
            return;
        }
        if let Some(track) = self.host_peers_by_addr.get_mut(&from) {
            track.last_command_seq = Some(seq);
        }
    }

    fn on_tick_batch<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        batch: TickBatch,
    ) {
        if self.role != PlayerRole::Peer {
            return;
        }
        if self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) {
            return;
        }
        if batch.epoch != self.session.epoch {
            return;
        }

        // Check host-supplied fingerprint against our local history, or defer
        // until `report_local_tick` executes `fp_tick` (common when tick_delay >= 2).
        if let Some((fp_tick, host_fp)) = batch.host_fingerprint {
            self.check_host_fingerprint(transport, fp_tick, host_fp);
        }

        // While syncing a failover or split-brain snapshot, the incoming
        // snapshot's `at_tick` may be behind our current local tick. Keep
        // batches strictly above the snapshot's known `at_tick` (or all
        // current-epoch batches until `SnapshotHeader` arrives, which prunes
        // `<= header.at_tick`) so rollback resyncs never drop intermediate ticks.
        let keep_batch = if self.is_syncing() {
            if let Some(pending) = self.pending_snapshot_install.as_ref() {
                batch.tick > pending.at_tick
            } else if let Some(rx) = self.active_snapshot_rx.as_ref() {
                batch.tick > rx.header().at_tick
            } else {
                true
            }
        } else {
            batch.tick > self.session.current_tick
        };

        if keep_batch {
            let max_buffered = self.session.config.max_buffered_batches();
            if self.pending_batches.len() >= max_buffered
                && !self.pending_batches.contains_key(&batch.tick)
            {
                if self.is_syncing() {
                    // Syncing peer fell too far behind to catch up via buffered batches.
                    self.pending_batches.clear();
                    self.active_snapshot_rx = None;
                    self.clear_pending_snapshot_install();
                    self.awaiting_snapshot_id = None;
                    self.retry_or_abort_snapshot(transport, "syncing tick buffer overflow");
                }
                return;
            }
            self.pending_batches.entry(batch.tick).or_insert(batch);
        }
    }

    fn on_tick_ack(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        tick: Tick,
        sim_step_us: u32,
        fingerprint: Option<StateFingerprint>,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get_mut(&from) else {
            return;
        };
        // Reject forged future ACKs beyond what was actually sent to this peer,
        // and ignore stale out-of-order ACKs before updating pacing state.
        if tick > track.last_sent_tick || tick < track.last_acked_tick {
            return;
        }
        track.last_acked_tick = tick;
        track.reported_step_us = sim_step_us.min(MAX_PACING_STEP_US);
        let player_id = track.player_id;
        let already_syncing = matches!(track.status, PeerStatus::Syncing { .. });

        if let Some(peer_fp) = fingerprint
            && let Some(&host_fp) = self.local_fingerprints.get(&tick)
            && host_fp != peer_fp
        {
            self.events.push_back(NodeEvent::DriftDetected {
                player_id,
                tick,
                expected: host_fp,
                actual: peer_fp,
            });
            if !already_syncing {
                self.queue_host_resync(from, player_id, ResyncReason::DriftDetected);
            }
        }
    }

    fn on_request_snapshot(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        reason: ResyncReason,
        _last_known_tick: Tick,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch {
            return;
        }
        let Some(track) = self.host_peers_by_addr.get(&from) else {
            return;
        };
        // Deduplicate if an unanswered SnapshotNeeded request is already pending
        // for this peer; if an earlier transfer is actively streaming chunks
        // (e.g. peer overflowed or dropped its receiver), cancel the stale stream
        // and queue a fresh snapshot request!
        if let PeerStatus::Syncing { snapshot_id, .. } = track.status {
            if self.pending_snapshots.contains_key(&snapshot_id) {
                return;
            }
            self.active_snapshot_txs.remove(&snapshot_id);
        }
        let player_id = track.player_id;
        self.queue_host_resync(from, player_id, reason);
    }

    fn on_snapshot_header<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        header: crate::snapshot::SnapshotHeader,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) || header.epoch != self.session.epoch {
            return;
        }
        let sid = header.snapshot_id;
        // Ignore delayed duplicate or older headers from transfers that were
        // already accepted, retried, or superseded in this epoch.
        if self
            .highest_received_snapshot_id
            .is_some_and(|hi| sid <= hi)
        {
            return;
        }
        if let Some(expected_id) = self.awaiting_snapshot_id
            && sid < expected_id
        {
            return;
        }
        self.highest_received_snapshot_id = Some(sid);
        // A strictly newer authenticated snapshot header supersedes any older
        // in-flight receiver or staged install.
        if self.active_snapshot_rx.is_some() || self.pending_snapshot_install.is_some() {
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
        }
        match SnapshotReceiver::new(header) {
            Ok(rx) => {
                let at_tick = rx.header().at_tick;
                let complete = rx.is_complete();
                self.pending_batches.retain(|&t, _| t > at_tick);
                self.peer_pending_resync = None;
                self.awaiting_snapshot_id = Some(sid);
                self.active_snapshot_rx = Some(rx);
                if complete {
                    self.finalize_active_snapshot(transport, sid);
                }
            }
            Err(error) => {
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                self.retry_or_abort_snapshot(transport, "invalid snapshot header");
            }
        }
    }

    fn on_snapshot_chunk<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        chunk: crate::snapshot::SnapshotChunk,
    ) {
        if self.role != PlayerRole::Peer || self.peer_phase != PeerConnectionPhase::Joined {
            return;
        }
        if self.host_addr.as_ref() != Some(&from) {
            return;
        }
        let Some(rx) = self.active_snapshot_rx.as_mut() else {
            return;
        };
        let sid = rx.header().snapshot_id;
        // Silently ignore delayed chunks belonging to an older superseded
        // snapshot transfer so they cannot abort the newer active transfer.
        if chunk.snapshot_id < sid {
            return;
        }
        match rx.push_chunk(chunk) {
            Ok(complete) => {
                let received = rx.received_chunks();
                // Progress ACK only (`complete: false`): completion ACK is sent
                // ONLY after digest verification AND caller installation via
                // `confirm_snapshot_applied`.
                if let Some(host_addr) = self.host_addr.clone() {
                    let _ = transport.send(
                        &host_addr,
                        WireMessage::SnapshotAck {
                            epoch: self.session.epoch,
                            snapshot_id: sid,
                            received_chunks: received,
                            complete: false,
                        },
                    );
                }
                if complete {
                    self.finalize_active_snapshot(transport, sid);
                }
            }
            Err(error) => {
                self.active_snapshot_rx = None;
                self.awaiting_snapshot_id = None;
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                self.retry_or_abort_snapshot(transport, "invalid snapshot chunk");
            }
        }
    }

    fn finalize_active_snapshot<T: Transport>(&mut self, transport: &mut T, sid: SnapshotId) {
        let Some(rx) = self.active_snapshot_rx.take() else {
            return;
        };
        let total_chunks = rx.header().total_chunks;
        match rx.finish_envelope() {
            Ok(completed) => {
                if let Err(cfg_err) = completed.envelope.session.config.validate() {
                    self.awaiting_snapshot_id = None;
                    self.events.push_back(NodeEvent::SnapshotFailed {
                        snapshot_id: sid,
                        error: SnapshotError::Envelope(crate::error::ProtocolError::Decode(
                            cfg_err.to_string(),
                        )),
                    });
                    self.retry_or_abort_snapshot(transport, "invalid session config in snapshot");
                    return;
                }
                let at_tick = completed.at_tick;
                let state_fingerprint = completed.state_fingerprint;
                // Keep peer syncing until caller installs `redb_bytes` and calls
                // `confirm_snapshot_applied`.
                self.pending_snapshot_install = Some(PendingSnapshotInstall {
                    snapshot_id: sid,
                    at_tick,
                    session: completed.envelope.session,
                    stamped_command_seqs: completed.envelope.stamped_command_seqs,
                    stamped_focus_acquire_seqs: completed.envelope.stamped_focus_acquire_seqs,
                    total_chunks,
                });
                self.events.push_back(NodeEvent::ApplySnapshot {
                    snapshot_id: sid,
                    at_tick,
                    state_fingerprint,
                    redb_bytes: completed.envelope.redb_bytes,
                });
            }
            Err(error) => {
                self.awaiting_snapshot_id = None;
                self.events.push_back(NodeEvent::SnapshotFailed {
                    snapshot_id: sid,
                    error,
                });
                // Keep peer syncing and re-request a valid snapshot instead of
                // unblocking stale state!
                self.retry_or_abort_snapshot(transport, "snapshot verification failed");
            }
        }
    }

    fn retry_or_abort_snapshot<T: Transport>(&mut self, transport: &mut T, reason: &str) {
        self.resync_requested = true;
        self.awaiting_snapshot_id = None;
        self.snapshot_retry_count = self.snapshot_retry_count.saturating_add(1);
        if self.snapshot_retry_count > MAX_SNAPSHOT_RETRIES {
            self.peer_pending_resync = None;
            self.peer_pending_snapshot_ack = None;
            if let Some(host_addr) = self.host_addr.clone() {
                let _ = transport.disconnect(&host_addr);
            }
            self.events.push_back(NodeEvent::SessionEnded {
                reason: format!("snapshot recovery failed after retries: {reason}"),
            });
            return;
        }
        self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
    }

    fn on_snapshot_ack(
        &mut self,
        from: PeerAddress,
        epoch: Epoch,
        snapshot_id: SnapshotId,
        complete: bool,
    ) {
        if self.role != PlayerRole::Host || epoch != self.session.epoch || !complete {
            return;
        }
        if let Some(track) = self.host_peers_by_addr.get_mut(&from)
            && let PeerStatus::Syncing {
                snapshot_id: sid,
                snapshot_tick,
                ..
            } = track.status
            && sid == snapshot_id
        {
            track.status = PeerStatus::Ready;
            let at = snapshot_tick.unwrap_or(self.session.current_tick);
            track.last_acked_tick = at;
            if track.last_sent_tick < at {
                track.last_sent_tick = at;
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn on_host_takeover<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        new_epoch: Epoch,
        new_host: PlayerId,
        resume_tick: Tick,
        resume_fingerprint: Option<StateFingerprint>,
        new_host_session: SessionState,
    ) {
        if new_host_session.config.validate().is_err() {
            return;
        }
        // Split-brain resolution: if we promoted to Host during an asymmetric
        // partition, a strictly higher epoch OR an equal epoch with a lower
        // authenticated `PlayerId` deterministically wins; demote cleanly back
        // to Peer and resync via snapshot!
        if self.role == PlayerRole::Host {
            let higher_authority = new_epoch > self.session.epoch
                || (new_epoch == self.session.epoch && new_host < self.session.host_id);
            if !higher_authority {
                return;
            }
            let sender_authenticated = new_host_session
                .players
                .get(&new_host)
                .is_some_and(|p| peer_matches_player(&from, p))
                && self
                    .session
                    .players
                    .get(&new_host)
                    .is_none_or(|p| peer_matches_player(&from, p));
            if !sender_authenticated {
                return;
            }
            self.role = PlayerRole::Peer;
            self.host_peers_by_addr.clear();
            self.host_pending_commands.clear();
            self.host_peer_queued_counts.clear();
            self.applied_peer_seqs.clear();
            self.applied_peer_focus_acquire_seqs.clear();
            self.host_system_commands.clear();
            self.pending_snapshots.clear();
            self.active_snapshot_txs.clear();
            self.host_addr = Some(from);
            self.peer_phase = PeerConnectionPhase::Joined;
            self.failed_host_candidates.clear();
            self.peer_outbound.clear();
            self.peer_pending_resync = None;
            self.peer_pending_snapshot_ack = None;
            self.peer_in_flight_seqs.clear();
            self.pending_batches.clear();
            self.pending_host_fingerprints.clear();
            self.session.epoch = new_epoch;
            self.session.host_id = new_host;
            self.awaiting_snapshot_id = None;
            self.highest_received_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.last_snapshot_stamped_seq = None;
            self.last_snapshot_stamped_focus_acquire_seq = None;
            self.resync_requested = true;
            self.snapshot_retry_count = 0;
            self.queue_peer_resync_request(transport, ResyncReason::HostFailover);
            self.events.push_back(NodeEvent::HostChanged {
                new_host,
                new_epoch,
            });
            return;
        }

        // Only accept failover from the deterministically expected host and epoch,
        // AND verify the authenticated transport identity of `new_host`.
        let expected_next_host = match self.peer_phase {
            PeerConnectionPhase::AwaitingFailover {
                expected_host,
                expected_epoch,
            } => {
                if new_host != expected_host || new_epoch != expected_epoch {
                    return;
                }
                Some(expected_host)
            }
            PeerConnectionPhase::Joined => {
                if new_epoch == self.session.epoch.next()
                    && self
                        .session
                        .select_next_host_excluding(&self.failed_host_candidates)
                        == Some(new_host)
                {
                    Some(new_host)
                } else {
                    None
                }
            }
            PeerConnectionPhase::Connecting => None,
        };
        let Some(expected_host) = expected_next_host else {
            return;
        };
        let sender_authenticated = self
            .session
            .players
            .get(&expected_host)
            .is_some_and(|p| peer_matches_player(&from, p));
        if !sender_authenticated {
            return;
        }

        let old_host = self.session.host_id;
        self.host_addr = Some(from);
        self.peer_phase = PeerConnectionPhase::Joined;
        self.failed_host_candidates.clear();
        self.peer_outbound.clear();
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.pending_host_fingerprints.clear();
        self.highest_received_snapshot_id = None;
        // Discard any stale old-epoch batches.
        self.pending_batches.retain(|_, b| b.epoch >= new_epoch);

        // Verify whether the no-snapshot same-tick continuation shortcut is safe:
        // must match tick, adopted SessionState fingerprint, AND (when available)
        // the world+session state fingerprint at `resume_tick`.
        let mut candidate_session = self.session.clone();
        let adopt_ok = candidate_session
            .adopt_failover(new_epoch, new_host, Some(old_host))
            .is_ok();
        let session_matches = adopt_ok
            && candidate_session.current_tick == resume_tick
            && candidate_session.session_fingerprint() == new_host_session.session_fingerprint();
        let world_fp_matches = match resume_fingerprint {
            Some(host_fp) => self.local_fingerprints.get(&resume_tick) == Some(&host_fp),
            None => true,
        };

        if session_matches && world_fp_matches {
            self.session = candidate_session;
            // Clear any stale snapshot-sync state left over from a previous
            // aborted failover so this peer resumes batch stepping and focus
            // recovery immediately at the matching tick.
            self.awaiting_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.resync_requested = false;
            self.snapshot_retry_count = 0;
            let _ = self.enqueue_peer_to_host(
                transport,
                WireMessage::TickAck {
                    epoch: new_epoch,
                    tick: self.session.current_tick,
                    sim_step_us: self.local_step_us,
                    fingerprint: self.local_fingerprints.get(&resume_tick).copied(),
                },
            );
        } else {
            // Tick or state mismatch across failover -> fence epoch, pause
            // execution, and request an atomic REDB snapshot from the new host.
            let _ = self
                .session
                .adopt_failover(new_epoch, new_host, Some(old_host));
            self.awaiting_snapshot_id = None;
            self.active_snapshot_rx = None;
            self.clear_pending_snapshot_install();
            self.last_snapshot_stamped_seq = None;
            self.last_snapshot_stamped_focus_acquire_seq = None;
            self.resync_requested = true;
            self.snapshot_retry_count = 0;
            self.queue_peer_resync_request(transport, ResyncReason::HostFailover);
        }

        self.events.push_back(NodeEvent::HostChanged {
            new_host,
            new_epoch,
        });
    }

    fn on_heartbeat<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        _tick: Tick,
        sender: Option<PlayerId>,
    ) {
        if self.role == PlayerRole::Host && epoch == self.session.epoch {
            if self.host_peers_by_addr.contains_key(&from) {
                return;
            }
            // Authenticate strictly against `PerPlayerState` transport identity;
            // never trust an unauthenticated `sender` ID alone.
            let matched = self
                .session
                .players
                .values()
                .find(|p| {
                    p.player_id != self.session.host_id
                        && peer_matches_player(&from, p)
                        && sender.is_none_or(|claimed| claimed == p.player_id)
                })
                .cloned();
            if let Some(player) = matched {
                self.register_failover_peer(transport, from, player.player_id);
            }
        }
    }

    fn on_goodbye<T: Transport>(
        &mut self,
        transport: &mut T,
        from: PeerAddress,
        epoch: Epoch,
        reason: LeaveReason,
    ) {
        if epoch != self.session.epoch {
            return;
        }
        match self.role {
            PlayerRole::Host => {
                self.remove_host_peer(from, reason);
            }
            PlayerRole::Peer => {
                if self
                    .host_addr
                    .as_ref()
                    .is_some_and(|h| peer_matches_hint(&from, h.as_str()))
                {
                    if reason == LeaveReason::SessionClosed {
                        // Terminal host closure / snapshot-resync abort for this peer:
                        // fence failover so an already-rostered peer never promotes
                        // itself into a split-brain second host while the original
                        // host continues serving the session.
                        self.host_addr = None;
                        self.local_player_id = None;
                        self.peer_phase = PeerConnectionPhase::Connecting;
                        self.pending_batches.clear();
                        self.pending_host_fingerprints.clear();
                        self.peer_pending_resync = None;
                        self.peer_pending_snapshot_ack = None;
                        self.peer_in_flight_seqs.clear();
                        self.clear_pending_snapshot_install();
                        self.active_snapshot_rx = None;
                        self.awaiting_snapshot_id = None;
                        self.highest_received_snapshot_id = None;
                        self.resync_requested = false;
                        self.events.push_back(NodeEvent::SessionEnded {
                            reason: "session closed by host (snapshot/resync aborted)".to_string(),
                        });
                        let _ = transport.disconnect(&from);
                    } else {
                        self.initiate_host_failover(transport);
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // Failover, outbound pipeline & helper routines
    // -------------------------------------------------------------------------

    fn initiate_host_failover<T: Transport>(&mut self, transport: &mut T) {
        if self.role != PlayerRole::Peer {
            return;
        }
        let Some(local_id) = self.local_player_id else {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        };
        if !self.session.players.contains_key(&local_id) {
            self.host_addr = None;
            self.local_player_id = None;
            self.peer_phase = PeerConnectionPhase::Connecting;
            self.pending_batches.clear();
            self.pending_host_fingerprints.clear();
            self.peer_pending_resync = None;
            self.peer_pending_snapshot_ack = None;
            self.peer_in_flight_seqs.clear();
            self.clear_pending_snapshot_install();
            self.active_snapshot_rx = None;
            self.awaiting_snapshot_id = None;
            self.highest_received_snapshot_id = None;
            self.resync_requested = false;
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        }
        // Immediately fence all unexecuted old-epoch batches when failover starts.
        let old_epoch = self.session.epoch;
        self.pending_batches.retain(|_, b| b.epoch > old_epoch);
        self.pending_host_fingerprints.clear();
        self.peer_pending_resync = None;
        self.peer_pending_snapshot_ack = None;
        self.peer_in_flight_seqs.clear();
        self.failed_host_candidates.clear();
        self.advance_failover_candidate(transport);
    }

    fn advance_failover_candidate<T: Transport>(&mut self, transport: &mut T) {
        let Some(local_id) = self.local_player_id else {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        };
        if !self.session.players.contains_key(&local_id) {
            self.events.push_back(NodeEvent::SessionEnded {
                reason: "host disconnected before join completed".to_string(),
            });
            return;
        }

        loop {
            let Some(next_host) = self
                .session
                .select_next_host_excluding(&self.failed_host_candidates)
            else {
                self.events.push_back(NodeEvent::SessionEnded {
                    reason: "no surviving host candidate".to_string(),
                });
                return;
            };

            let new_epoch = self.session.epoch.next();
            if next_host == local_id {
                // Promote at the already-executed simulation tick so SessionState
                // and World stay atomically aligned; discard old-epoch batches.
                self.pending_batches.clear();
                // Remove any failed candidates that were unreachable ahead of us.
                let unreachable: Vec<PlayerId> =
                    self.failed_host_candidates.iter().copied().collect();
                if self.session.promote_host(local_id).is_err() {
                    self.events.push_back(NodeEvent::SessionEnded {
                        reason: "failed to promote local host".to_string(),
                    });
                    return;
                }
                for gone in unreachable {
                    self.session.players.remove(&gone);
                    self.session.clear_focus_pause_owned_by(gone);
                }
                self.role = PlayerRole::Host;
                self.host_addr = None;
                self.peer_phase = PeerConnectionPhase::Joined;
                self.failed_host_candidates.clear();
                self.primed = true;
                self.pending_host_fingerprints.clear();
                self.peer_pending_resync = None;
                self.peer_pending_snapshot_ack = None;
                self.peer_in_flight_seqs.clear();
                self.awaiting_snapshot_id = None;
                self.highest_received_snapshot_id = None;
                self.active_snapshot_rx = None;
                self.clear_pending_snapshot_install();
                self.last_snapshot_stamped_seq = None;
                self.last_snapshot_stamped_focus_acquire_seq = None;
                // Preserve surviving peers' already-applied `CommandSeq`s across
                // promotion so takeover snapshots report exact per-peer cutoffs.
                self.applied_peer_seqs
                    .retain(|pid, _| self.session.players.contains_key(pid));
                self.applied_peer_focus_acquire_seqs
                    .retain(|pid, _| self.session.players.contains_key(pid));
                self.resync_requested = false;
                self.snapshot_retry_count = 0;
                self.host_next_player_id = self.session.next_player_id;
                self.next_schedule_tick = self.session.current_tick.next();

                // Notify any already-connected surviving peers immediately; unconnected
                // surviving peers proactively dial the newly promoted host.
                let surviving: Vec<(PlayerId, Option<String>)> = self
                    .session
                    .players
                    .values()
                    .filter(|p| p.player_id != local_id)
                    .map(|p| {
                        (
                            p.player_id,
                            p.transport_addr.clone().or_else(|| {
                                p.endpoint_hint
                                    .as_deref()
                                    .map(canonical_addr_string_from_hint)
                            }),
                        )
                    })
                    .collect();

                for (pid, addr_opt) in surviving {
                    if let Some(addr_str) = addr_opt {
                        let canonical = PeerAddress(addr_str);
                        if transport.connected_peers().contains(&canonical) {
                            self.register_failover_peer(transport, canonical, pid);
                        }
                    }
                }

                self.events.push_back(NodeEvent::HostPromoted {
                    new_host: local_id,
                    new_epoch: self.session.epoch,
                });
                return;
            }

            // Candidate is another player: check if we have a dialable hint/address.
            let dial_hint = self
                .session
                .players
                .get(&next_host)
                .and_then(|p| p.endpoint_hint.clone().or_else(|| p.transport_addr.clone()));
            let Some(hint) = dial_hint else {
                // No reachable address for this candidate; advance deterministically.
                self.failed_host_candidates.insert(next_host);
                continue;
            };

            let dial_addr = PeerAddress(hint.clone());
            let canonical = canonical_addr_from_hint(&hint);
            self.peer_phase = PeerConnectionPhase::AwaitingFailover {
                expected_host: next_host,
                expected_epoch: new_epoch,
            };
            self.host_addr = Some(canonical.clone());

            if transport.connected_peers().contains(&canonical) {
                if transport
                    .send(
                        &canonical,
                        WireMessage::Heartbeat {
                            epoch: new_epoch,
                            tick: self.session.current_tick,
                            sender: self.local_player_id,
                        },
                    )
                    .is_err()
                {
                    self.failed_host_candidates.insert(next_host);
                    continue;
                }
                return;
            }

            // Synchronous connect errors (e.g. crashed MemoryMesh node) immediately
            // advance to the next deterministic candidate!
            if transport.connect(&dial_addr).is_err() {
                self.failed_host_candidates.insert(next_host);
                continue;
            }
            return;
        }
    }

    fn register_failover_peer<T: Transport>(
        &mut self,
        transport: &mut T,
        addr: PeerAddress,
        player_id: PlayerId,
    ) {
        let last_command_seq = self.applied_peer_seqs.get(&player_id).copied();
        self.host_peers_by_addr
            .entry(addr.clone())
            .or_insert_with(|| HostPeerTrack {
                player_id,
                status: PeerStatus::Ready,
                join_lifecycle: JoinLifecycle::Active,
                last_sent_tick: self.session.current_tick,
                last_acked_tick: self.session.current_tick,
                last_command_seq,
                reported_step_us: 0,
                outbound: VecDeque::new(),
            });
        let resume_tick = self.session.current_tick;
        let takeover = WireMessage::HostTakeover {
            new_epoch: self.session.epoch,
            new_host: self.session.host_id,
            resume_tick,
            resume_fingerprint: self.local_fingerprints.get(&resume_tick).copied(),
            session_state: Box::new(self.session.clone()),
            roster: self.build_host_roster(),
        };
        self.enqueue_peer_message(transport, &addr, takeover);
    }

    fn remove_host_peer(&mut self, peer: PeerAddress, reason: LeaveReason) {
        let Some(track) = self.host_peers_by_addr.remove(&peer) else {
            return;
        };
        let pid = track.player_id;
        self.host_pending_commands.retain(|(p, _, _)| *p != pid);
        self.host_peer_queued_counts.remove(&pid);
        self.pending_snapshots.retain(|_, req| req.peer != peer);
        self.active_snapshot_txs.retain(|_, tx| tx.peer != peer);

        match track.join_lifecycle {
            JoinLifecycle::PendingSnapshot { .. } => {
                // `PlayerJoined` was never queued; clean drop with zero ghost player.
                self.applied_peer_seqs.remove(&pid);
                self.applied_peer_focus_acquire_seqs.remove(&pid);
            }
            JoinLifecycle::JoinQueued => {
                // Cancel the unscheduled `PlayerJoined` in `host_system_commands`.
                self.host_system_commands.retain(|cmd| {
                    !matches!(cmd, Command::PlayerJoined { player_id, .. } if *player_id == pid)
                });
                self.applied_peer_seqs.remove(&pid);
                self.applied_peer_focus_acquire_seqs.remove(&pid);
            }
            JoinLifecycle::JoinStamped | JoinLifecycle::Active => {
                // Already stamped or active: keep `applied_peer_seqs` and
                // `applied_peer_focus_acquire_seqs` intact until `PlayerLeft`
                // commits in `step_next_tick`, so any snapshot captured while
                // `pid` is still in `session.players` preserves their sequence
                // history across host failover.
                self.host_system_commands.push_back(Command::PlayerLeft {
                    player_id: pid,
                    reason,
                });
            }
        }
        self.events.push_back(NodeEvent::PeerDisconnected {
            peer,
            player_id: pid,
            reason,
        });
    }

    fn enqueue_peer_message<T: Transport>(
        &mut self,
        transport: &mut T,
        peer: &PeerAddress,
        msg: WireMessage,
    ) {
        let overflowed = if let Some(track) = self.host_peers_by_addr.get_mut(peer) {
            if track.outbound.len() >= MAX_PEER_OUTBOUND_QUEUE {
                true
            } else {
                track.outbound.push_back(msg);
                false
            }
        } else {
            return;
        };
        if overflowed {
            let _ = transport.disconnect(peer);
            self.remove_host_peer(peer.clone(), LeaveReason::Disconnected);
            return;
        }
        self.flush_peer_outbound(transport, peer);
    }

    fn flush_peer_outbound<T: Transport>(&mut self, transport: &mut T, peer: &PeerAddress) {
        let mut disconnect_peer = false;
        if let Some(track) = self.host_peers_by_addr.get_mut(peer) {
            while let Some(msg) = track.outbound.pop_front() {
                match transport.send(peer, msg.clone()) {
                    Ok(()) => {}
                    Err(TransportError::Backpressure(_)) => {
                        track.outbound.push_front(msg);
                        break;
                    }
                    Err(_) => {
                        disconnect_peer = true;
                        break;
                    }
                }
            }
        }
        if disconnect_peer {
            let _ = transport.disconnect(peer);
            self.remove_host_peer(peer.clone(), LeaveReason::Disconnected);
        }
    }

    fn flush_all_peer_outbound<T: Transport>(&mut self, transport: &mut T) {
        let peers: Vec<PeerAddress> = self.host_peers_by_addr.keys().cloned().collect();
        for peer in peers {
            self.flush_peer_outbound(transport, &peer);
        }
    }

    fn pump_snapshot_txs<T: Transport>(&mut self, transport: &mut T) {
        let sids: Vec<SnapshotId> = self.active_snapshot_txs.keys().copied().collect();
        let mut completed = Vec::new();
        for sid in sids {
            let Some(mut tx) = self.active_snapshot_txs.remove(&sid) else {
                continue;
            };
            if !self.host_peers_by_addr.contains_key(&tx.peer) {
                continue;
            }
            // First flush existing outbound frames so we have maximum room.
            self.flush_peer_outbound(transport, &tx.peer);
            if !self.host_peers_by_addr.contains_key(&tx.peer) {
                continue;
            }

            if !tx.header_sent {
                let can_queue = self
                    .host_peers_by_addr
                    .get(&tx.peer)
                    .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                if can_queue {
                    let hdr = tx.sender.header().clone();
                    tx.header_sent = true;
                    self.enqueue_peer_message(
                        transport,
                        &tx.peer,
                        WireMessage::SnapshotHeader(hdr),
                    );
                }
            }

            if tx.header_sent {
                let total_chunks = tx.sender.header().total_chunks;
                while tx.next_chunk < total_chunks {
                    let can_queue = self
                        .host_peers_by_addr
                        .get(&tx.peer)
                        .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                    if !can_queue {
                        break;
                    }
                    let Some(chunk) = tx.sender.chunk(tx.next_chunk) else {
                        break;
                    };
                    tx.next_chunk = tx.next_chunk.saturating_add(1);
                    self.enqueue_peer_message(
                        transport,
                        &tx.peer,
                        WireMessage::SnapshotChunk(chunk),
                    );
                    if !self.host_peers_by_addr.contains_key(&tx.peer) {
                        break;
                    }
                }
                if tx.next_chunk >= total_chunks {
                    while let Some(batch) = tx.catchup_batches.front() {
                        let can_queue = self
                            .host_peers_by_addr
                            .get(&tx.peer)
                            .is_some_and(|t| t.outbound.len() < SNAPSHOT_OUTBOUND_HIGH_WATER);
                        if !can_queue {
                            break;
                        }
                        let tick = batch.tick;
                        let batch = tx.catchup_batches.pop_front().expect("checked front");
                        if let Some(track) = self.host_peers_by_addr.get_mut(&tx.peer)
                            && tick > track.last_sent_tick
                        {
                            track.last_sent_tick = tick;
                        }
                        self.enqueue_peer_message(
                            transport,
                            &tx.peer,
                            WireMessage::TickBatch(batch),
                        );
                        if !self.host_peers_by_addr.contains_key(&tx.peer) {
                            break;
                        }
                    }
                    if tx.catchup_batches.is_empty() {
                        completed.push(sid);
                        continue;
                    }
                }
            }

            if self.host_peers_by_addr.contains_key(&tx.peer) {
                self.active_snapshot_txs.insert(sid, tx);
            }
        }
        let _ = completed;
    }

    fn queue_host_resync(&mut self, peer: PeerAddress, player_id: PlayerId, reason: ResyncReason) {
        self.active_snapshot_txs.retain(|_, tx| tx.peer != peer);
        self.pending_snapshots.retain(|_, req| req.peer != peer);
        let sid = self.allocate_snapshot_id();
        if let Some(track) = self.host_peers_by_addr.get_mut(&peer) {
            track.status = PeerStatus::Syncing {
                snapshot_id: sid,
                reason,
                snapshot_tick: None,
            };
        }
        self.pending_snapshots.insert(
            sid,
            PendingSnapshotRequest {
                peer: peer.clone(),
                player_id,
            },
        );
        self.events.push_back(NodeEvent::SnapshotNeeded {
            peer,
            player_id,
            snapshot_id: sid,
            reason,
        });
    }

    fn enqueue_peer_to_host<T: Transport>(
        &mut self,
        transport: &mut T,
        msg: WireMessage,
    ) -> Result<(), SessionError> {
        let Some(host_addr) = self.host_addr.clone() else {
            return Err(SessionError::NotPeer);
        };
        if self.peer_outbound.len() >= MAX_PEER_OUTBOUND_QUEUE {
            return Err(TransportError::Backpressure(host_addr.0).into());
        }
        self.peer_outbound.push_back(msg);
        self.flush_peer_to_host(transport);
        Ok(())
    }

    fn queue_peer_resync_request<T: Transport>(&mut self, transport: &mut T, reason: ResyncReason) {
        self.peer_pending_resync = Some((self.session.epoch, reason, self.session.current_tick));
        self.flush_peer_to_host(transport);
    }

    fn queue_peer_snapshot_complete_ack<T: Transport>(
        &mut self,
        transport: &mut T,
        snapshot_id: SnapshotId,
        total_chunks: u32,
    ) {
        self.peer_pending_snapshot_ack = Some((self.session.epoch, snapshot_id, total_chunks));
        self.flush_peer_to_host(transport);
    }

    fn flush_peer_to_host<T: Transport>(&mut self, transport: &mut T) {
        let Some(host_addr) = self.host_addr.clone() else {
            return;
        };
        if let Some((epoch, snapshot_id, received_chunks)) = self.peer_pending_snapshot_ack {
            if epoch != self.session.epoch {
                self.peer_pending_snapshot_ack = None;
            } else {
                match transport.send(
                    &host_addr,
                    WireMessage::SnapshotAck {
                        epoch,
                        snapshot_id,
                        received_chunks,
                        complete: true,
                    },
                ) {
                    Ok(()) => {
                        self.peer_pending_snapshot_ack = None;
                    }
                    Err(TransportError::Backpressure(_)) => return,
                    Err(_) => {
                        if !transport.connected_peers().contains(&host_addr) {
                            self.peer_pending_snapshot_ack = None;
                        }
                        return;
                    }
                }
            }
        }
        if let Some((epoch, reason, last_known_tick)) = self.peer_pending_resync {
            if epoch != self.session.epoch {
                self.peer_pending_resync = None;
            } else {
                match transport.send(
                    &host_addr,
                    WireMessage::RequestSnapshot {
                        epoch,
                        reason,
                        last_known_tick,
                    },
                ) {
                    Ok(()) => {
                        self.peer_pending_resync = None;
                    }
                    Err(TransportError::Backpressure(_)) => return,
                    Err(_) => {
                        if !transport.connected_peers().contains(&host_addr) {
                            self.peer_pending_resync = None;
                        }
                        return;
                    }
                }
            }
        }
        while let Some(msg) = self.peer_outbound.pop_front() {
            match transport.send(&host_addr, msg.clone()) {
                Ok(()) => {
                    if let WireMessage::SubmitCommand { seq, .. } = msg
                        && let Some(sent_tick) = self.peer_in_flight_seqs.get_mut(&seq)
                    {
                        *sent_tick = Some(self.session.current_tick);
                    }
                }
                Err(TransportError::Backpressure(_)) => {
                    self.peer_outbound.push_front(msg);
                    break;
                }
                Err(_) => {
                    // Preserve un-sent message only if still connected; otherwise clear.
                    if transport.connected_peers().contains(&host_addr) {
                        self.peer_outbound.push_front(msg);
                    } else if let WireMessage::SubmitCommand { seq, .. } = msg {
                        self.peer_in_flight_seqs.remove(&seq);
                    }
                    break;
                }
            }
        }
    }

    fn max_peer_ingress_queue(&self) -> usize {
        self.session
            .config
            .max_commands_per_peer_per_tick
            .saturating_mul(4)
            .max(32)
    }

    fn single_command_fits_batch(&self, issuer: PlayerId, command: &Command) -> bool {
        let max_batch_bytes = MAX_WIRE_FRAME_BYTES.saturating_sub(BATCH_FRAME_HEADROOM);
        let mut stamped_command_seqs = BTreeMap::new();
        stamped_command_seqs.insert(issuer, CommandSeq(u64::MAX));
        let mut stamped_focus_acquire_seqs = BTreeMap::new();
        if matches!(command, Command::AcquireFocusPause { .. }) {
            stamped_focus_acquire_seqs.insert(issuer, CommandSeq(u64::MAX));
        }
        let probe = TickBatch {
            epoch: self.session.epoch,
            tick: self.next_schedule_tick,
            commands: vec![StampedCommand {
                tick: self.next_schedule_tick,
                sequence: u32::MAX,
                issuer,
                command: command.clone(),
            }],
            pacing_hint_ms: u32::MAX,
            host_fingerprint: Some((Tick(u64::MAX), StateFingerprint([0xff; 32]))),
            stamped_command_seqs,
            stamped_focus_acquire_seqs,
        };
        encode_payload(&WireMessage::TickBatch(probe))
            .is_ok_and(|bytes| bytes.len() <= max_batch_bytes)
    }

    fn check_host_fingerprint<T: Transport>(
        &mut self,
        transport: &mut T,
        fp_tick: Tick,
        host_fp: StateFingerprint,
    ) {
        if self.is_syncing() {
            return;
        }
        if let Some(&local_fp) = self.local_fingerprints.get(&fp_tick) {
            if local_fp != host_fp {
                if let Some(local_id) = self.local_player_id {
                    self.events.push_back(NodeEvent::DriftDetected {
                        player_id: local_id,
                        tick: fp_tick,
                        expected: host_fp,
                        actual: local_fp,
                    });
                }
                if !self.resync_requested {
                    self.resync_requested = true;
                    self.queue_peer_resync_request(transport, ResyncReason::DriftDetected);
                }
            }
        } else if fp_tick > self.session.current_tick {
            self.pending_host_fingerprints.insert(fp_tick, host_fp);
            let cap = self.session.config.max_buffered_batches().max(32);
            while self.pending_host_fingerprints.len() > cap {
                self.pending_host_fingerprints.pop_first();
            }
        }
    }

    fn enqueue_host_command(
        &mut self,
        player_id: PlayerId,
        client_seq: Option<CommandSeq>,
        command: Command,
    ) -> bool {
        let max_queued = self.max_peer_ingress_queue();
        let current = self
            .host_peer_queued_counts
            .get(&player_id)
            .copied()
            .unwrap_or(0);
        if current >= max_queued {
            return false;
        }
        self.host_peer_queued_counts.insert(player_id, current + 1);
        self.host_pending_commands
            .push_back((player_id, client_seq, command));
        true
    }

    fn allocate_provisional_player_id(&mut self) -> PlayerId {
        if self.host_next_player_id < self.session.next_player_id {
            self.host_next_player_id = self.session.next_player_id;
        }
        let id = PlayerId(self.host_next_player_id);
        self.host_next_player_id = self.host_next_player_id.saturating_add(1);
        id
    }

    fn allocate_snapshot_id(&mut self) -> SnapshotId {
        let id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        id
    }

    fn reserved_unapplied_joins(&self) -> usize {
        self.host_peers_by_addr
            .values()
            .filter(|t| !self.session.players.contains_key(&t.player_id))
            .count()
    }

    fn contiguous_buffered_len(&self, start: Tick) -> usize {
        let mut count = 0usize;
        let mut cursor = start;
        while self.pending_batches.contains_key(&cursor) {
            count += 1;
            cursor = cursor.next();
        }
        count
    }

    fn compute_host_pacing_ms(&self) -> u32 {
        let base_period = self.session.time.speed.period_ms().max(1);
        let mut slowest_us = self.local_step_us.min(MAX_PACING_STEP_US);
        for track in self.host_peers_by_addr.values() {
            if matches!(track.status, PeerStatus::Ready) {
                slowest_us = slowest_us.max(track.reported_step_us.min(MAX_PACING_STEP_US));
            }
        }
        // Convert microseconds to milliseconds with 25% headroom (integer math).
        let slowest_ms = slowest_us.saturating_mul(5).div_ceil(4000);
        let target = base_period.max(slowest_ms);
        // Deterministic integer EWMA: (3 * prev + target) / 4, bounded below by target
        // when slowing down so we never outrun the slowest machine.
        if target >= self.smoothed_pacing_ms {
            target
        } else {
            (self
                .smoothed_pacing_ms
                .saturating_mul(3)
                .saturating_add(target))
                / 4
        }
    }

    fn record_local_fingerprint(&mut self, tick: Tick, fp: StateFingerprint) {
        self.local_fingerprints.insert(tick, fp);
        let cap = self
            .session
            .config
            .retained_batch_history
            .max((self.session.config.max_ticks_ahead_of_slowest as usize).saturating_add(8))
            .max(16);
        while self.local_fingerprints.len() > cap {
            self.local_fingerprints.pop_first();
        }
    }

    fn record_retained_batch(&mut self, batch: TickBatch) {
        let cap = self.session.config.retained_batch_history;
        if cap == 0 {
            return;
        }
        self.retained_batches.insert(batch.tick, batch);
        while self.retained_batches.len() > cap {
            self.retained_batches.pop_first();
        }
    }

    fn build_host_roster(&self) -> Vec<PeerRosterEntry> {
        let mut acks: BTreeMap<PlayerId, (Tick, u32)> = BTreeMap::new();
        for track in self.host_peers_by_addr.values() {
            acks.insert(
                track.player_id,
                (track.last_acked_tick, track.reported_step_us),
            );
        }
        self.session
            .players
            .values()
            .map(|p| {
                let (last_acked_tick, reported_step_us) = acks
                    .get(&p.player_id)
                    .copied()
                    .unwrap_or((self.session.current_tick, self.local_step_us));
                PeerRosterEntry {
                    player_id: p.player_id,
                    name: p.name.clone(),
                    role: p.role,
                    endpoint_hint: p.endpoint_hint.clone(),
                    mode: p.mode,
                    selected_sim: p.selected_sim,
                    camera_rotation: p.camera_rotation.normalized(),
                    last_acked_tick,
                    reported_step_us,
                }
            })
            .collect()
    }
}

pub(crate) fn canonical_addr_string_from_hint(hint: &str) -> String {
    if hint.trim().starts_with(INVITE_TICKET_PREFIX)
        && let Ok(ticket) = InviteTicket::decode_string(hint)
    {
        return ticket.endpoint_addr().id.to_string();
    }
    hint.to_string()
}

fn canonical_addr_from_hint(hint: &str) -> PeerAddress {
    PeerAddress(canonical_addr_string_from_hint(hint))
}

fn peer_matches_hint(peer: &PeerAddress, hint: &str) -> bool {
    peer.as_str() == hint || canonical_addr_from_hint(hint) == *peer
}

fn peer_matches_player(peer: &PeerAddress, player: &PerPlayerState) -> bool {
    if let Some(ref auth_addr) = player.transport_addr {
        return auth_addr == peer.as_str();
    }
    player
        .endpoint_hint
        .as_deref()
        .is_some_and(|hint| peer_matches_hint(peer, hint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MemoryMesh;

    #[test]
    fn peer_prunes_applied_command_seq_maps_when_other_player_leaves() {
        let mesh = MemoryMesh::new(188);
        let manifest = ManifestDigest([0x88; 32]);
        let mut t1 = mesh.add_node("mem:p1-prune");
        let host_addr = t1.local_address().clone();
        let mut t2 = mesh.add_node("mem:p2-prune");
        let mut t3 = mesh.add_node("mem:p3-prune");

        let mut n1 = LockstepNode::new_host(
            "Host",
            Some("mem:p1-prune".into()),
            manifest,
            SessionConfig::default(),
        );
        t2.connect(&host_addr).unwrap();
        t3.connect(&host_addr).unwrap();
        let mut n2 = LockstepNode::new_peer(
            "P2",
            Some("mem:p2-prune".into()),
            manifest,
            host_addr.clone(),
        );
        let mut n3 = LockstepNode::new_peer("P3", Some("mem:p3-prune".into()), manifest, host_addr);

        for _ in 0..8 {
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            n3.poll(&mut t3);
            mesh.step();
        }
        let p3_id = n3.local_player_id().expect("P3 id");

        // Advance tick 1 so P2 and P3 are active, then P3 submits a focus
        // acquire so both sequence maps record P3 on P2.
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..6 {
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            n3.poll(&mut t3);
            let _ = n1.step_next_tick(true).unwrap();
            let _ = n2.step_next_tick(true).unwrap();
            let _ = n3.step_next_tick(true).unwrap();
            mesh.step();
        }
        n3.submit_command(
            &mut t3,
            Command::AcquireFocusPause {
                max_explicit_pause_epoch: None,
            },
        )
        .unwrap();
        for _ in 0..4 {
            mesh.step();
            n1.poll(&mut t1);
        }
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..6 {
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            n3.poll(&mut t3);
            let _ = n1.step_next_tick(true).unwrap();
            let _ = n2.step_next_tick(true).unwrap();
            let _ = n3.step_next_tick(true).unwrap();
            mesh.step();
        }
        assert!(n2.applied_peer_seqs.contains_key(&p3_id));
        assert!(n2.applied_peer_focus_acquire_seqs.contains_key(&p3_id));

        // P3 leaves gracefully -> host processes Goodbye (`remove_host_peer`)
        // and queues `PlayerLeft`, but before `PlayerLeft` commits in a batch
        // the host must retain P3's sequence history for any interim snapshot.
        n3.leave_gracefully(&mut t3).unwrap();
        for _ in 0..6 {
            mesh.step();
            n1.poll(&mut t1);
        }
        assert!(
            n1.session().players.contains_key(&p3_id),
            "P3 is still in session.players until PlayerLeft commits"
        );
        assert!(
            n1.applied_peer_seqs.contains_key(&p3_id),
            "host must keep departed peer seq history until PlayerLeft commits"
        );
        assert!(
            n1.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
            "host must keep departed peer focus-acquire seq history until PlayerLeft commits"
        );

        // Once the batch carrying `PlayerLeft` commits, both host and surviving
        // peer prune P3 from both sequence tracking maps.
        n1.advance_host_tick(&mut t1).unwrap();
        for _ in 0..6 {
            n1.poll(&mut t1);
            n2.poll(&mut t2);
            let _ = n1.step_next_tick(true).unwrap();
            let _ = n2.step_next_tick(true).unwrap();
            mesh.step();
        }
        assert!(!n1.session().players.contains_key(&p3_id));
        assert!(
            !n1.applied_peer_seqs.contains_key(&p3_id),
            "host must prune departed player from applied_peer_seqs once PlayerLeft commits"
        );
        assert!(
            !n1.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
            "host must prune departed player from applied_peer_focus_acquire_seqs once PlayerLeft commits"
        );
        assert!(!n2.session().players.contains_key(&p3_id));
        assert!(
            !n2.applied_peer_seqs.contains_key(&p3_id),
            "peer must prune departed player from applied_peer_seqs"
        );
        assert!(
            !n2.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
            "peer must prune departed player from applied_peer_focus_acquire_seqs"
        );
    }
}
