//! Co-op multiplayer live controller, transport bridge (`MemoryMesh` and real
//! `iroh` P2P QUIC), install manifest digesting, and lockstep session lifecycle.
//!
//! Bridges the synchronous `winit` / headless [`crate::Game`] loop with
//! [`sims_net::LockstepNode`] and [`sims_vm::coop`] without blocking the UI
//! thread:
//! - [`IrohBridge`] runs `iroh::Endpoint` on a dedicated background Tokio
//!   runtime and hands non-blocking events/frames across channels.
//! - [`CoopTransport`] unifies [`sims_net::MemoryNodeTransport`] and
//!   [`IrohBridge`] behind one [`sims_net::Transport`] implementation so tests
//!   and live gameplay execute the exact same [`CoopController`] code path.
//! - [`CoopController`] manages host/join handshakes, `"SCOP"` v2 snapshot
//!   transfer & verified restoration, periodic [`Lot::coop_world_hash`] drift
//!   detection and automatic resync, host failover, UI [`CoopSnapshot`]
//!   projection, and clean zero-leak shutdown.

use sims_content::Install;
use sims_net::{
    Command, CommandSeq, DEFAULT_SNAPSHOT_CHUNK_BYTES, Epoch, FileManifest, HostStepResult,
    InviteTicket, IrohConfig, IrohTransport, LeaveReason, LockstepNode, ManifestDigest,
    ManifestError, MemoryNodeTransport, NodeEvent, PeerAddress, PlayerId, PlayerMode, PlayerRole,
    RejectReason, ResyncReason, SessionConfig, SimSpeed, SnapshotCompression, Tick, Transport,
    TransportError, TransportEvent, WireMessage,
};
use sims_ui::coop::{
    ConnectionState, CoopRole, CoopSnapshot, PauseReason, PlayerId as UiPlayerId, PlayerInfo,
    PlayerMode as UiPlayerMode, ResyncProgress, TimeAction, TimeAttribution,
};
use sims_vm::boot::{Frames, Lot};
use sims_vm::coop::{CoopBatchReport, CoopCommandStatus};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

mod controller;
mod helpers;
mod host_ticks;
mod poll;
mod session;
mod state;
mod transport;
mod ui;

pub use helpers::{
    build_install_manifest, clipboard_copy, clipboard_paste, default_player_name,
    is_coop_manifest_file, player_badge_color,
};
use helpers::{build_install_manifest_cancellable, build_iroh_runtime};
use state::{
    ActiveCoop, CoopPhase, FocusPauseGoal, FocusRollbackRecovery, LocalPauseKind,
    PendingHostLotRestage, PendingIrohStart, PendingLocalPause,
};
pub use state::{
    CoopController, CoopPollOutput, CoopPumpStats, CoopStartOptions, RestageAttemptError,
};
pub use transport::{CoopTransport, IrohBridge, MemoryTransportHandle};

/// Duration (ms) a speed/pause attribution toast remains visible in
/// [`sims_ui::coop::CoopHudOverlay`].
const TIME_TOAST_DURATION_MS: u32 = 3_000;

/// Brief drain window before `iroh::Endpoint::close()` so queued `Goodbye`
/// frames flush cleanly after `leave_gracefully` calls `transport.disconnect`.
const GOODBYE_DRAIN_WINDOW: Duration = Duration::from_millis(35);

/// Bounded wait for graceful `iroh::Endpoint::close()` on disconnect/drop so
/// `Goodbye` frames flush cleanly without leaking threads or hanging exit.
const IROH_CLOSE_TIMEOUT: Duration = Duration::from_millis(450);

/// Bounded wait for Tokio worker pool shutdown after closing the endpoint.
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(300);
