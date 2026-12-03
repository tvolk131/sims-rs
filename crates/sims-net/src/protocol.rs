//! Deterministic co-op multiplayer protocol types and wire framing.
//!
//! All types serialize canonically with `postcard` and avoid floating-point
//! values or `HashMap`/`HashSet` iteration order.

use crate::error::ProtocolError;
use crate::session::SessionState;
use crate::snapshot::{SnapshotChunk, SnapshotHeader};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Wire protocol version negotiated during `Hello` / `Welcome`.
///
/// **Bump it with any change that makes two builds unable to share a
/// session**, in particular:
///
/// - a new `sims_vm::boot::save::Saved` format, since the host sends the lot
///   as a `Saved` snapshot and an older joiner rejects a newer format;
/// - any change to what the co-op world fingerprint covers
///   (`CoopWorldFingerprintTail` in `sims-vm`), since peers compare
///   fingerprints every few ticks and a mismatch fails even on an idle lot.
///
/// The host rejects a `Hello` with another version before it sends anything
/// else ([`RejectReason::ProtocolVersionMismatch`]), so the joiner sees why.
/// [`ALPN`] stays the same across bumps for that reason: a different ALPN
/// would fail the QUIC handshake without a message. A `Hello` of another
/// shape still reaches that check: [`decode_payload`] reads its version
/// alone when the whole message does not decode.
///
/// A forgotten bump is caught by [`BUILD_ID`], which every `Hello` carries
/// and the host compares too ([`RejectReason::BuildMismatch`]).
///
/// History: 2 for `Saved` format 11 and the indicator refresh queues in
/// the fingerprint; 3 for the build identity in `Hello`; 4 for
/// [`Command::AnswerNonModalDialog`]; 5 for `Saved` format 12 (a pending
/// trip request and its asking frame), [`Command::AnswerNonModalPrompt`]
/// and the non-modal prompt table in the fingerprint; 6 for `Saved`
/// format 13 (the registry table's freed slots) and its fingerprint; 7 for
/// `Saved` format 14 (each text-entry dialog's own text) and its
/// fingerprint; 8 for `Saved` format 15 (live outfit attachment order and
/// winning catalog identity) and its fingerprint; 9 for `Saved` format 16
/// (stored animator placement offsets `+0x8c..+0x94`) and its fingerprint;
/// 10 for `Saved` format 17 (deferred home-lot return joiner recovery) and
/// its fingerprint; 11 for [`WireMessage::CommandDropped`],
/// [`Command::AcquireFocusPause`], [`Command::ReleaseFocusPause`],
/// `TimeControlState` focus-pause identity, and `stamped_*_seqs` cutoffs;
/// 12 for [`Command::TriggerEventOwnerIcon`].
pub const PROTOCOL_VERSION: u32 = 12;

/// ALPN identifier for `iroh` QUIC co-op sessions. Not tied to
/// [`PROTOCOL_VERSION`]: see there.
pub const ALPN: &[u8] = b"sims-rs/coop/1";

/// A build's identity: the first 16 bytes of a SHA-256 over the sources of
/// the crates that decide a tick's result (`build.rs` names them). Two
/// builds with the same identity run the same simulation code, so the host
/// refuses a `Hello` whose identity differs from its own even when
/// [`PROTOCOL_VERSION`] is the same ([`RejectReason::BuildMismatch`]).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct BuildId(pub [u8; 16]);

include!(concat!(env!("OUT_DIR"), "/build_id.rs"));

impl fmt::Display for BuildId {
    /// The first 6 bytes in hex, enough to tell builds apart in a message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0[..6] {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Maximum length of a single length-prefixed wire message (4 MiB).
pub const MAX_WIRE_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Default payload chunk size for REDB snapshot transfers (64 KiB).
pub const DEFAULT_SNAPSHOT_CHUNK_BYTES: u32 = 64 * 1024;

/// Unique player identifier within a co-op session, allocated monotonically
/// starting at [`PlayerId::INITIAL_HOST`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlayerId(pub u32);

impl PlayerId {
    /// Player ID assigned to the initial session host.
    pub const INITIAL_HOST: Self = Self(1);
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P{}", self.0)
    }
}

/// Simulation tick number. Tick `0` is the initial lot state before the first
/// lockstep batch; the first executed batch is tick `1`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Tick(pub u64);

impl Tick {
    /// The initial pre-simulation tick (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the next simulation tick.
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// Returns `self + delta`, saturating at `u64::MAX`.
    pub const fn saturating_add(self, delta: u64) -> Self {
        Self(self.0.saturating_add(delta))
    }

    /// Returns `self - other` if `self >= other`.
    pub const fn checked_sub(self, other: Self) -> Option<u64> {
        self.0.checked_sub(other.0)
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

/// Host leadership epoch. Starts at `1` and increments by `1` on every
/// deterministic host failover so stale packets from a departed host are
/// rejected cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Epoch(pub u64);

impl Epoch {
    /// Initial leadership epoch.
    pub const INITIAL: Self = Self(1);

    /// Returns the next leadership epoch.
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for Epoch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "e{}", self.0)
    }
}

/// Per-player strictly increasing client command submission sequence number.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct CommandSeq(pub u64);

impl CommandSeq {
    /// Returns the next sequence number.
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Unique identifier for a chunked REDB snapshot transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SnapshotId(pub u64);

impl fmt::Display for SnapshotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "snap#{}", self.0)
    }
}

/// Unique identifier for a blocking modal dialog instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DialogId(pub u64);

impl fmt::Display for DialogId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dlg#{}", self.0)
    }
}

/// SHA-256 fingerprint of deterministic simulation / session state.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct StateFingerprint(pub [u8; 32]);

impl StateFingerprint {
    /// Returns the underlying 32-byte digest.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for StateFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0[..8] {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// SHA-256 digest of a sorted game-file & custom-content [`crate::FileManifest`].
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ManifestDigest(pub [u8; 32]);

impl ManifestDigest {
    /// Returns whether two manifest digests are identical.
    pub const fn matches(self, other: Self) -> bool {
        let mut i = 0;
        while i < 32 {
            if self.0[i] != other.0[i] {
                return false;
            }
            i += 1;
        }
        true
    }
}

impl fmt::Display for ManifestDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in &self.0[..8] {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// Role of a participant in the co-op session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlayerRole {
    /// Authoritative command sequencer and snapshot source.
    Host,
    /// Lockstep participant receiving host-sequenced tick batches.
    Peer,
}

/// Active UI mode of a player, aggregating into Mode Global 19.
///
/// Per `docs/vision.md`:
/// - `Build` if any player is in `Build`,
/// - else `Buy` if any player is in `Buy`,
/// - else `Live`.
///
/// The numeric values for Global 19 match `sims_vm::PanelMode` (`Build = 0`,
/// `Buy = 1`, `Live = 2`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum PlayerMode {
    /// Live simulation mode (Global 19 = 2).
    #[default]
    Live,
    /// Buy catalog/furniture editing mode (Global 19 = 1). Pauses simulation.
    Buy,
    /// Architecture/terrain editing mode (Global 19 = 0). Pauses simulation.
    Build,
}

impl PlayerMode {
    /// Converts to the simulator's Global 19 value (`0` Build, `1` Buy, `2` Live).
    pub const fn to_global_19(self) -> i16 {
        match self {
            Self::Build => 0,
            Self::Buy => 1,
            Self::Live => 2,
        }
    }

    /// Returns whether this mode holds a Buy/Build pause reason.
    pub const fn pauses_simulation(self) -> bool {
        matches!(self, Self::Buy | Self::Build)
    }

    /// Aggregates all players' modes into the shared Mode Global 19 policy.
    pub fn aggregate<I>(modes: I) -> Self
    where
        I: IntoIterator<Item = Self>,
    {
        let mut any_buy = false;
        for mode in modes {
            match mode {
                Self::Build => return Self::Build,
                Self::Buy => any_buy = true,
                Self::Live => {}
            }
        }
        if any_buy { Self::Buy } else { Self::Live }
    }
}

/// Camera rotation in quarter turns (`0..=3`), kept per player in simulation
/// state because scripts read it (`Look Towards`, tile-depth, GSC 12, Find Location).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct CameraRotation(u8);

impl CameraRotation {
    pub const NORTH: Self = Self(0);
    pub const EAST: Self = Self(1);
    pub const SOUTH: Self = Self(2);
    pub const WEST: Self = Self(3);

    /// Creates a rotation masked to `0..=3`.
    pub const fn new(quarter_turns: u8) -> Self {
        Self(quarter_turns & 3)
    }

    /// Returns the normalized rotation in `0..=3`.
    pub const fn quarter_turns(self) -> u8 {
        self.0 & 3
    }

    /// Returns a normalized copy (defensive against untrusted wire bytes).
    pub const fn normalized(self) -> Self {
        Self(self.0 & 3)
    }
}

/// Shared simulation speed (Global 16, clamped `0..=1000`).
///
/// Constants match `crates/sims-sim/src/speed.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SimSpeed(i16);

impl SimSpeed {
    /// Normal speed button (`760`, ~42 ms/tick).
    pub const NORMAL: Self = Self(760);
    /// Fast speed button (`924`, ~14 ms/tick).
    pub const FAST: Self = Self(924);
    /// Ultra speed button (`994`, ~2 ms/tick).
    pub const ULTRA: Self = Self(994);

    /// Creates a speed clamped to `0..=1000`.
    pub const fn new(raw: i16) -> Self {
        if raw < 0 {
            Self(0)
        } else if raw > 1000 {
            Self(1000)
        } else {
            Self(raw)
        }
    }

    /// Returns the clamped speed value in `0..=1000`.
    pub const fn value(self) -> i16 {
        Self::new(self.0).0
    }

    /// Integer-only deterministic tick period in milliseconds matching
    /// `172 - round(speed * 171 / 1000)` without platform floats.
    pub const fn period_ms(self) -> u32 {
        let s = self.value() as u32;
        // Exact integer equivalent of floor(172.5 - s * 0.171):
        // (172_500 - s * 171) / 1000, matching 42 / 14 / 2 / 172 / 1 ms.
        (172_500 - s * 171) / 1000
    }
}

impl Default for SimSpeed {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Fixed session-wide configuration negotiated on join.
///
/// Captures hidden simulation inputs that must be fixed across all machines
/// per `docs/vision.md` (Global 33 Machine Level, Global 15 Current Language,
/// Global 30 Free Will) alongside lockstep buffering and pacing parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionConfig {
    /// Global 33 (`Machine Level`): fixed for the session so differing hardware
    /// never diverges visitor/pedestrian counts.
    pub machine_level: i16,
    /// Global 15 (`Current Language`): host's language for simulation scripts;
    /// each player still displays UI text in their local language.
    pub sim_language: i16,
    /// Global 30 (`Free Will`): shared session setting.
    pub free_will: bool,
    /// Whether only the host may change speed or pause/unpause.
    pub host_speed_lock: bool,
    /// Target peer buffer delay in ticks behind the host.
    pub tick_delay: u32,
    /// Minimum adaptive buffer delay in ticks.
    pub min_tick_delay: u32,
    /// Maximum adaptive buffer delay in ticks.
    pub max_tick_delay: u32,
    /// Interval in ticks between periodic state fingerprint comparisons.
    /// `0` disables periodic fingerprint checks.
    pub fingerprint_interval: u64,
    /// Maximum number of simultaneous players in the session (including host).
    pub max_players: u16,
    /// Maximum commands a single peer may have stamped into one tick batch.
    pub max_commands_per_peer_per_tick: usize,
    /// Maximum ticks the host may schedule ahead of the slowest active peer
    /// before pausing scheduling to wait for that machine.
    pub max_ticks_ahead_of_slowest: u64,
    /// Number of recent `TickBatch`es retained by nodes to serve fast failover
    /// catch-up without needing a full snapshot.
    pub retained_batch_history: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            machine_level: 100,
            sim_language: 1,
            free_will: true,
            host_speed_lock: false,
            tick_delay: 2,
            min_tick_delay: 1,
            max_tick_delay: 12,
            fingerprint_interval: 30,
            max_players: 4,
            max_commands_per_peer_per_tick: 16,
            max_ticks_ahead_of_slowest: 16,
            retained_batch_history: 128,
        }
    }
}

impl SessionConfig {
    /// Maximum number of future [`TickBatch`]es a peer buffers locally.
    pub fn max_buffered_batches(&self) -> usize {
        self.retained_batch_history.max(64).saturating_mul(2)
    }

    /// Validates lockstep delay, pacing, and capacity bounds so startup cannot
    /// panic or deadlock.
    pub fn validate(&self) -> Result<(), crate::error::SessionError> {
        if self.min_tick_delay > self.max_tick_delay {
            return Err(crate::error::SessionError::InvalidConfig(format!(
                "min_tick_delay ({}) > max_tick_delay ({})",
                self.min_tick_delay, self.max_tick_delay
            )));
        }
        let max_buf = self.max_buffered_batches();
        if (self.max_tick_delay as usize) > max_buf {
            return Err(crate::error::SessionError::InvalidConfig(format!(
                "max_tick_delay ({}) exceeds peer receive buffer capacity ({max_buf})",
                self.max_tick_delay
            )));
        }
        if self.tick_delay < self.min_tick_delay || self.tick_delay > self.max_tick_delay {
            return Err(crate::error::SessionError::InvalidConfig(format!(
                "tick_delay ({}) outside [{}..={}]",
                self.tick_delay, self.min_tick_delay, self.max_tick_delay
            )));
        }
        if self.max_players == 0 {
            return Err(crate::error::SessionError::InvalidConfig(
                "max_players must be >= 1".to_string(),
            ));
        }
        if self.max_commands_per_peer_per_tick == 0 {
            return Err(crate::error::SessionError::InvalidConfig(
                "max_commands_per_peer_per_tick must be >= 1".to_string(),
            ));
        }
        let min_lead = u64::from(self.tick_delay).max(1);
        if self.max_ticks_ahead_of_slowest < min_lead {
            return Err(crate::error::SessionError::InvalidConfig(format!(
                "max_ticks_ahead_of_slowest ({}) must be >= tick_delay.max(1) ({min_lead})",
                self.max_ticks_ahead_of_slowest
            )));
        }
        Ok(())
    }

    /// Returns a defensively sanitized copy guaranteed to satisfy [`Self::validate`].
    pub fn sanitized(mut self) -> Self {
        let max_buf = self.max_buffered_batches().min(u32::MAX as usize) as u32;
        self.min_tick_delay = self.min_tick_delay.min(max_buf);
        self.max_tick_delay = self.max_tick_delay.min(max_buf);
        if self.min_tick_delay > self.max_tick_delay {
            self.max_tick_delay = self.min_tick_delay;
        }
        self.tick_delay = self
            .tick_delay
            .clamp(self.min_tick_delay, self.max_tick_delay);
        self.max_players = self.max_players.max(1);
        self.max_commands_per_peer_per_tick = self.max_commands_per_peer_per_tick.max(1);
        self.max_ticks_ahead_of_slowest = self
            .max_ticks_ahead_of_slowest
            .max(u64::from(self.tick_delay).max(1));
        self
    }
}

/// Player answer to a blocking modal dialog (mirrors `sims_vm::Answer`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogAnswer {
    /// Button status (`2`, `3`, or `4` per `0x4370be`).
    pub status: u8,
    /// Optional bitmap ID published to Global 12 while the dialog was open.
    pub bitmap_id: Option<i16>,
    /// Optional entered text for kind-3 text-entry dialogs.
    pub text: Option<String>,
}

/// Buy and Build lot edit operations stamped into lockstep ticks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuyBuildEdit {
    /// Purchase and place a catalog object.
    BuyObject {
        guid: u32,
        position: [i32; 3],
        facing: i16,
        container: Option<(u16, i16)>,
    },
    /// Move and/or rotate an existing object on the lot.
    MoveObject {
        object_id: u16,
        position: [i32; 3],
        facing: i16,
        container: Option<(u16, i16)>,
    },
    /// Sell/delete an existing object on the lot.
    SellObject { object_id: u16 },
    /// Place a wall segment.
    PlaceWall {
        x: i16,
        y: i16,
        level: u8,
        style: u16,
        pattern: u16,
    },
    /// Remove a wall segment.
    RemoveWall { x: i16, y: i16, level: u8 },
    /// Paint or remove a floor tile.
    SetFloorTile {
        x: i16,
        y: i16,
        level: u8,
        pattern: u16,
    },
    /// Apply wallpaper to one side of a wall tile.
    SetWallpaper {
        x: i16,
        y: i16,
        level: u8,
        side: u8,
        pattern: u16,
    },
    /// Raise or lower terrain vertex elevation.
    SetTerrainHeight { x: i16, y: i16, height: i16 },
}

/// Reason a player left the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LeaveReason {
    /// Player gracefully exited.
    Voluntary,
    /// Transport connection dropped or timed out.
    Disconnected,
    /// Host departed and triggered deterministic failover.
    HostDisconnected,
    /// Host kicked or closed the session.
    SessionClosed,
}

/// Deterministic external lot command stamped with a tick by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Pick an interaction from a pie menu for `sim_id` on `target_id`.
    SimActionPick {
        sim_id: u16,
        target_id: u16,
        menu_index: i16,
        joining: bool,
        args: [i16; 4],
    },
    /// Cancel a running or queued interaction on `sim_id`.
    SimActionCancel { sim_id: u16, interaction_uid: i16 },
    /// Change the shared simulation speed (respects `host_speed_lock`).
    SetSpeed { speed: SimSpeed },
    /// Toggle explicit pause (respects `host_speed_lock`).
    SetPaused { paused: bool },
    /// Enable or disable the optional host speed/pause lock (host-only).
    SetHostSpeedLock { locked: bool },
    /// Toggle shared Global 30 Free Will.
    SetFreeWill { enabled: bool },
    /// Execute a Buy or Build lot edit.
    BuyBuild(BuyBuildEdit),
    /// Answer a blocking modal dialog (first-answer-wins in host tick order).
    AnswerBlockingDialog {
        dialog_id: DialogId,
        answer: DialogAnswer,
    },
    /// Change the issuing player's `Selected Person ID` (per-player Global 3).
    SelectPerson { sim_id: Option<u16> },
    /// Change the issuing player's `camera_rotation` (per-player sim state).
    SetCameraRotation { rotation: CameraRotation },
    /// Change the issuing player's Live / Buy / Build mode (Mode Global 19 &
    /// Buy/Build pause reason).
    SetMode { mode: PlayerMode },
    /// Host-issued membership event: a new player joined the session.
    PlayerJoined {
        player_id: PlayerId,
        name: String,
        selected_sim: Option<u16>,
        camera_rotation: CameraRotation,
        endpoint_hint: Option<String>,
        transport_addr: Option<String>,
    },
    /// Host-issued membership event: a player left the session.
    PlayerLeft {
        player_id: PlayerId,
        reason: LeaveReason,
    },
    /// Host-issued leadership event: deterministic host failover occurred.
    HostChanged { new_host: PlayerId, epoch: Epoch },
    /// Answer the dialog that does not stop the game (Dialog operand 7
    /// bit 7 set) that object `caller` shows with `operands`, between
    /// ticks, as a press of its button or its 40 s timer does
    /// (`0x4370be`). The first answer in host tick order wins; a later
    /// one, or one for a record its caller has since replaced with
    /// other operands, is ignored. `answer.text` is a kind-3 field's
    /// text; `answer.bitmap_id` is not used.
    AnswerNonModalDialog {
        caller: u16,
        operands: [u8; 8],
        answer: DialogAnswer,
    },
    /// [`Command::AnswerNonModalDialog`] for one prompt: it answers
    /// `caller`'s record only while that record is still the prompt
    /// `prompt` names, the identity every peer gives a prompt when the
    /// simulation shows it (`sims_vm::coop::NonModalPrompts`). A reshow of
    /// an unanswered prompt keeps its identity; a prompt asked again after
    /// an answer gets a new one. So a late answer to a prompt already
    /// answered cannot answer an identical one asked since: it is ignored.
    ///
    /// A blocking modal dialog needs no such field: its [`DialogId`] is
    /// already one per prompt ([`Command::AnswerBlockingDialog`]).
    AnswerNonModalPrompt {
        prompt: u64,
        caller: u16,
        operands: [u8; 8],
        answer: DialogAnswer,
    },
    /// Acquires a focus-loss auto-pause only if the lot is currently unpaused
    /// (`!session.is_paused()`). If any pause reason already holds at execution
    /// time (including a peer's manual pause earlier in the same tick batch),
    /// or if `max_explicit_pause_epoch` is `Some(epoch)` and the session has
    /// already recorded an explicit pause/resume in `>= epoch`, this command is
    /// ignored ([`CommandIgnoreReason::StaleFocusPause`]) so it never steals
    /// ownership from a manual or Buy/Build pause or overrides a new host's
    /// manual resume after failover.
    ///
    /// [`CommandIgnoreReason::StaleFocusPause`]: crate::CommandIgnoreReason::StaleFocusPause
    AcquireFocusPause {
        max_explicit_pause_epoch: Option<Epoch>,
    },
    /// Releases a focus-loss auto-pause only if `explicit_pause` is active,
    /// focus-owned (`explicit_pause_is_focus`), and still carries the exact
    /// `(issuer, expected_gen)` identity recorded when [`Self::AcquireFocusPause`]
    /// committed. Any intervening pause/unpause (even earlier in the same tick
    /// batch) bumps `explicit_pause_gen`, causing this release to be ignored so
    /// a peer's or local manual pause is never cleared.
    ReleaseFocusPause { expected_gen: u64 },
    /// Clicks the event owner's icon (`cTutorialIcon`, `0x4ffefa` -> `0x444c73`
    /// -> `0x452bed`), synchronously running the current event owner's
    /// `"show situation info"` named tree on every peer in lockstep order.
    TriggerEventOwnerIcon,
}

impl Command {
    /// Returns whether this command is a host-generated system membership
    /// event that peers may never submit via [`WireMessage::SubmitCommand`].
    pub const fn is_system_membership(&self) -> bool {
        matches!(
            self,
            Self::PlayerJoined { .. } | Self::PlayerLeft { .. } | Self::HostChanged { .. }
        )
    }
}

/// A command stamped with its authoritative tick and intra-tick sequence number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampedCommand {
    /// Simulation tick on which this command executes.
    pub tick: Tick,
    /// Deterministic `0..n` order within `tick`.
    pub sequence: u32,
    /// Player who issued the command.
    pub issuer: PlayerId,
    /// Command payload.
    pub command: Command,
}

/// Host-sequenced tick batch broadcast to every peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickBatch {
    /// Host leadership epoch that issued this batch.
    pub epoch: Epoch,
    /// Simulation tick covered by this batch.
    pub tick: Tick,
    /// Authoritative ordered commands for `tick`.
    pub commands: Vec<StampedCommand>,
    /// Adaptive tick pacing period (ms) computed by the host for the slowest
    /// active machine.
    pub pacing_hint_ms: u32,
    /// Optional host state fingerprint from a previously executed tick
    /// (`fp_tick < tick`) for peer-side drift detection.
    pub host_fingerprint: Option<(Tick, StateFingerprint)>,
    /// Per-peer highest [`CommandSeq`] stamped into `commands` for this tick
    /// so every peer (including future failover hosts) tracks applied peer
    /// submission sequences identically across host promotion and snapshots.
    pub stamped_command_seqs: BTreeMap<PlayerId, CommandSeq>,
    /// Per-peer highest [`CommandSeq`] of a stamped [`Command::AcquireFocusPause`]
    /// in this tick, distinguishing a stamped focus acquire from a later
    /// non-focus command accepted after an ingress drop of the acquire.
    pub stamped_focus_acquire_seqs: BTreeMap<PlayerId, CommandSeq>,
}

/// Summary of a connected participant shared during join and host failover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRosterEntry {
    pub player_id: PlayerId,
    pub name: String,
    pub role: PlayerRole,
    /// Transport address or invite ticket used for direct reconnection during
    /// host failover.
    pub endpoint_hint: Option<String>,
    pub mode: PlayerMode,
    pub selected_sim: Option<u16>,
    pub camera_rotation: CameraRotation,
    pub last_acked_tick: Tick,
    pub reported_step_us: u32,
}

/// Reason a host rejected an incoming `Hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    /// Peer protocol version does not match host.
    ProtocolVersionMismatch { expected: u32, actual: u32 },
    /// Game files or custom content manifest digest does not match host.
    ManifestMismatch {
        expected: ManifestDigest,
        actual: ManifestDigest,
    },
    /// Session has reached `max_players`.
    SessionFull { max_players: u16 },
    /// Contacted endpoint is not currently the session host.
    NotHost { current_host: PlayerId },
    /// Player name was empty or invalid.
    InvalidPlayerName,
    /// Provided endpoint hint did not match the authenticated transport peer.
    InvalidEndpointHint,
    /// Peer received an invalid session configuration from host.
    InvalidConfig,
    /// The peer's [`BuildId`] differs from the host's, though both speak
    /// the same [`PROTOCOL_VERSION`]: their simulation code differs, so a
    /// shared lot would drift. Last, so that a build without it still reads
    /// every reason before it.
    BuildMismatch { expected: BuildId, actual: BuildId },
}

/// What a joiner tells its player when the host's [`PROTOCOL_VERSION`]
/// differs from its own ([`RejectReason::ProtocolVersionMismatch`]).
#[must_use]
pub fn protocol_mismatch_message(host: u32, local: u32) -> String {
    format!(
        "Join rejected: the host runs a different sims-rs build (co-op protocol \
         v{host}, this build v{local}). Both players need the same version."
    )
}

/// What a joiner tells its player when the host's [`BuildId`] differs from
/// its own ([`RejectReason::BuildMismatch`]).
#[must_use]
pub fn build_mismatch_message(host: BuildId, local: BuildId) -> String {
    format!(
        "Join rejected: the host runs a different sims-rs build (build {host}, this \
         build {local}). Both players need the same build of the game."
    )
}

/// Reason a REDB snapshot transfer was initiated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResyncReason {
    /// Peer joined an already-running session mid-game.
    MidGameJoin,
    /// State fingerprint comparison detected simulation drift.
    DriftDetected,
    /// Peer was further behind than the new host's retained batch history
    /// after host failover.
    HostFailover,
}

/// Top-level wire message sent over [`crate::transport::Transport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireMessage {
    /// Peer -> Host join handshake carrying protocol version, file manifest
    /// and build identity. `protocol_version` stays the first field in
    /// every version: [`decode_payload`] reads it alone from a `Hello` of
    /// another shape.
    Hello {
        protocol_version: u32,
        player_name: String,
        manifest: ManifestDigest,
        endpoint_hint: Option<String>,
        build: BuildId,
    },
    /// Host -> Peer join acceptance.
    Welcome {
        epoch: Epoch,
        assigned_player: PlayerId,
        host_id: PlayerId,
        config: SessionConfig,
        current_tick: Tick,
        session_state: Box<SessionState>,
        snapshot_id: Option<SnapshotId>,
        roster: Vec<PeerRosterEntry>,
    },
    /// Host -> Peer join refusal.
    Reject { reason: RejectReason },
    /// Peer -> Host input command submission.
    SubmitCommand {
        epoch: Epoch,
        seq: CommandSeq,
        command: Command,
    },
    /// Host -> Peer authoritative tick batch.
    TickBatch(TickBatch),
    /// Peer -> Host tick execution acknowledgement, step time, and optional
    /// periodic state fingerprint.
    TickAck {
        epoch: Epoch,
        tick: Tick,
        sim_step_us: u32,
        fingerprint: Option<StateFingerprint>,
    },
    /// Peer -> Host request for a REDB snapshot resync.
    RequestSnapshot {
        epoch: Epoch,
        reason: ResyncReason,
        last_known_tick: Tick,
    },
    /// Host -> Peer start of a chunked/compressed REDB snapshot transfer.
    SnapshotHeader(SnapshotHeader),
    /// Host -> Peer individual snapshot payload chunk.
    SnapshotChunk(SnapshotChunk),
    /// Peer -> Host acknowledgement of snapshot progress or completion.
    SnapshotAck {
        epoch: Epoch,
        snapshot_id: SnapshotId,
        received_chunks: u32,
        complete: bool,
    },
    /// New Host -> Surviving Peers announcement during deterministic failover.
    HostTakeover {
        new_epoch: Epoch,
        new_host: PlayerId,
        resume_tick: Tick,
        resume_fingerprint: Option<StateFingerprint>,
        session_state: Box<SessionState>,
        roster: Vec<PeerRosterEntry>,
    },
    /// Lightweight liveness / failover prompt carrying sender identity.
    Heartbeat {
        epoch: Epoch,
        tick: Tick,
        sender: Option<PlayerId>,
    },
    /// Graceful departure notice.
    Goodbye { epoch: Epoch, reason: LeaveReason },
    /// Host -> Peer notice that a submitted command was dropped at host ingress
    /// (e.g. per-peer ingress queue full or peer not ready) without being
    /// stamped into any [`TickBatch`].
    CommandDropped { epoch: Epoch, seq: CommandSeq },
}

/// Encodes a [`WireMessage`] as raw `postcard` bytes, enforcing
/// [`MAX_WIRE_FRAME_BYTES`].
pub fn encode_payload(msg: &WireMessage) -> Result<Vec<u8>, ProtocolError> {
    let bytes = postcard::to_allocvec(msg).map_err(|e| ProtocolError::Encode(e.to_string()))?;
    if bytes.len() > MAX_WIRE_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            len: bytes.len(),
            max: MAX_WIRE_FRAME_BYTES,
        });
    }
    Ok(bytes)
}

/// Decodes a [`WireMessage`] from raw `postcard` bytes, enforcing
/// [`MAX_WIRE_FRAME_BYTES`] and rejecting trailing bytes.
///
/// One message of another version is read in part rather than refused: a
/// `Hello` whose whole message does not decode, or leaves bytes over, but
/// whose first field is a [`PROTOCOL_VERSION`] other than this build's.
/// It comes back as a `Hello` carrying that version and nothing else (an
/// empty name, a zero manifest and build, no hint), which the host refuses
/// for its version before it reads any other field, so the joiner of
/// another version is told why rather than left waiting.
pub fn decode_payload(bytes: &[u8]) -> Result<WireMessage, ProtocolError> {
    if bytes.len() > MAX_WIRE_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            len: bytes.len(),
            max: MAX_WIRE_FRAME_BYTES,
        });
    }
    let error = match postcard::take_from_bytes(bytes) {
        Ok((msg, [])) => return Ok(msg),
        Ok((_, rest)) => ProtocolError::Decode(format!(
            "unexpected {} trailing bytes in wire payload",
            rest.len()
        )),
        Err(e) => ProtocolError::Decode(e.to_string()),
    };
    match other_version_hello(bytes) {
        Some(protocol_version) => Ok(WireMessage::Hello {
            protocol_version,
            player_name: String::new(),
            manifest: ManifestDigest::default(),
            endpoint_hint: None,
            build: BuildId::default(),
        }),
        None => Err(error),
    }
}

/// The version a `Hello` of another version's shape gives as its first
/// field, if `bytes` start as one does (variant 0, then the version) with
/// a version other than [`PROTOCOL_VERSION`].
fn other_version_hello(bytes: &[u8]) -> Option<u32> {
    #[derive(Deserialize)]
    enum Prefix {
        Hello { protocol_version: u32 },
    }
    let (Prefix::Hello { protocol_version }, _) = postcard::take_from_bytes(bytes).ok()?;
    (protocol_version != PROTOCOL_VERSION).then_some(protocol_version)
}

/// Encodes a [`WireMessage`] with a 4-byte big-endian length prefix.
pub fn encode_framed(msg: &WireMessage) -> Result<Vec<u8>, ProtocolError> {
    let payload = encode_payload(msg)?;
    let len = u32::try_from(payload.len()).map_err(|_| ProtocolError::FrameTooLarge {
        len: payload.len(),
        max: MAX_WIRE_FRAME_BYTES,
    })?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Decodes a single 4-byte big-endian length-prefixed [`WireMessage`].
pub fn decode_framed(frame: &[u8]) -> Result<WireMessage, ProtocolError> {
    if frame.len() < 4 {
        return Err(ProtocolError::InvalidFrameLength {
            expected: 4,
            actual: frame.len(),
        });
    }
    let payload_len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    if payload_len > MAX_WIRE_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge {
            len: payload_len,
            max: MAX_WIRE_FRAME_BYTES,
        });
    }
    let expected = 4 + payload_len;
    if frame.len() != expected {
        return Err(ProtocolError::InvalidFrameLength {
            expected,
            actual: frame.len(),
        });
    }
    decode_payload(&frame[4..])
}
