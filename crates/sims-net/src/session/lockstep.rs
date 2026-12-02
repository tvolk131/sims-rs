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

mod calls;
mod failover;
mod host_tick;
mod messages;
mod node;
mod outbound;
mod snapshots;
mod stepping;
#[cfg(test)]
mod tests;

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
