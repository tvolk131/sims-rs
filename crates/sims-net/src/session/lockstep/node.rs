//! Making host and peer nodes, and reading their state.

use super::*;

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
}
