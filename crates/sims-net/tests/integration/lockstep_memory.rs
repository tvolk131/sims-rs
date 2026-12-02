//! Deterministic in-memory mesh integration tests for `sims-net`.
//!
//! Covers:
//! - 2–4 player lockstep convergence and canonical state fingerprints
//! - Multi-reason pause (explicit, Buy/Build, blocking dialog) & Mode Global 19
//! - Host speed lock & player attribution
//! - Blocking dialog first-answer-wins ordering
//! - Per-player `Selected Person ID` (Global 3) & `camera_rotation` rules
//! - Configurable tick delay buffer & adaptive pacing to slowest machine
//! - File manifest digest & mismatch rejection
//! - Mid-game join with chunked/compressed REDB snapshot transfer
//! - State drift detection & automatic snapshot recovery
//! - Deterministic host failover with epoch fencing
//! - Fault injection: latency, packet reordering, duplicate/corrupted chunks, zip bomb guard

use serde::{Deserialize, Serialize};
use sims_net::manifest::sha256_bytes;
use sims_net::{
    AppliedBatch, BUILD_ID, BuildId, BuyBuildEdit, CameraRotation, Command, CommandIgnoreReason,
    CommandOutcome, CommandRejectReason, DialogAnswer, DialogId, Epoch, FileManifest,
    FileManifestEntry, HostStepResult, LinkConfig, LockstepNode, ManifestDigest, MemoryMesh,
    MemoryNodeTransport, NodeEvent, PeerAddress, PlayerId, PlayerMode, PlayerRole, RejectReason,
    ResyncReason, SessionConfig, SimSpeed, SnapshotChunk, SnapshotCompression, SnapshotEnvelope,
    SnapshotError, SnapshotId, SnapshotReceiver, SnapshotSender, Tick, Transport, WireMessage,
    decode_framed, encode_framed,
};

mod core;
mod queues;
mod snapshot_races;
mod soak;
mod wire_and_join;

/// Minimal deterministic toy lot state to stand in for `sims_sim::World`
/// during Part 1 protocol verification (serializes as mock REDB bytes).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct MockLotWorld {
    sim_ticks: u64,
    funds: i32,
    actions: Vec<(u64, u32, String)>,
    corrupt_salt: u64,
}

impl MockLotWorld {
    fn new() -> Self {
        Self {
            sim_ticks: 0,
            funds: 20_000,
            actions: Vec::new(),
            corrupt_salt: 0,
        }
    }

    fn apply_batch(&mut self, batch: &AppliedBatch) {
        if !batch.is_paused {
            self.sim_ticks += 1;
        }
        for cmd in batch.accepted_commands() {
            match &cmd.command {
                Command::SimActionPick {
                    sim_id,
                    target_id,
                    menu_index,
                    ..
                } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("pick:{sim_id}->{target_id}:{menu_index}"),
                    ));
                }
                Command::SimActionCancel {
                    sim_id,
                    interaction_uid,
                } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("cancel:{sim_id}:{interaction_uid}"),
                    ));
                }
                Command::BuyBuild(BuyBuildEdit::BuyObject { guid, .. }) => {
                    self.funds -= 250;
                    self.actions
                        .push((batch.tick.0, cmd.issuer.0, format!("buy:{guid}")));
                }
                Command::BuyBuild(BuyBuildEdit::SellObject { object_id }) => {
                    self.funds += 100;
                    self.actions
                        .push((batch.tick.0, cmd.issuer.0, format!("sell:{object_id}")));
                }
                Command::AnswerBlockingDialog { dialog_id, answer } => {
                    self.actions.push((
                        batch.tick.0,
                        cmd.issuer.0,
                        format!("dlg:{}:{}", dialog_id.0, answer.status),
                    ));
                }
                _ => {}
            }
        }
    }

    fn hash(&self) -> [u8; 32] {
        let bytes = postcard::to_allocvec(self).expect("encode mock world");
        sha256_bytes(&bytes)
    }

    fn to_redb_bytes(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("encode mock redb bytes")
    }

    fn from_redb_bytes(bytes: &[u8]) -> Self {
        postcard::from_bytes(bytes).expect("decode mock redb bytes")
    }
}

struct TestPeer {
    node: LockstepNode,
    transport: MemoryNodeTransport,
    world: MockLotWorld,
    step_us: u32,
}

impl TestPeer {
    fn submit(&mut self, command: Command) {
        self.node
            .submit_command(&mut self.transport, command)
            .expect("submit command");
    }

    fn poll_and_apply_snapshots(&mut self) -> Vec<NodeEvent> {
        self.node.poll(&mut self.transport);
        let events = self.node.drain_events();
        for ev in &events {
            if let NodeEvent::ApplySnapshot {
                snapshot_id,
                redb_bytes,
                ..
            } = ev
            {
                self.world = MockLotWorld::from_redb_bytes(redb_bytes);
                self.node
                    .confirm_snapshot_applied(&mut self.transport, *snapshot_id)
                    .expect("confirm snapshot applied");
            }
        }
        events
    }

    fn step_ready(&mut self, flush: bool) -> Vec<AppliedBatch> {
        let mut batches = Vec::new();
        while let Some(batch) = self.node.step_next_tick(flush).expect("step next tick") {
            self.world.apply_batch(&batch);
            self.node
                .report_local_tick(
                    &mut self.transport,
                    batch.tick,
                    self.step_us,
                    Some(self.world.hash()),
                )
                .expect("report local tick");
            batches.push(batch);
        }
        batches
    }
}

fn sample_manifest(tag: &[u8]) -> ManifestDigest {
    let manifest = FileManifest::from_entries([
        FileManifestEntry {
            relative_path: "GameData/Objects/Objects.far".to_string(),
            size_bytes: 1234,
            sha256: sha256_bytes(tag),
        },
        FileManifestEntry {
            relative_path: "ExpansionPack/ExpansionPack.far".to_string(),
            size_bytes: 5678,
            sha256: sha256_bytes(b"ep1-shared"),
        },
    ])
    .expect("valid manifest");
    manifest.digest()
}
