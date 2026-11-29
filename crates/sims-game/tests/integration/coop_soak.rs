//! A two-peer co-op determinism soak: a host and one peer, in process on a
//! [`MemoryMesh`], play the same lot for about a thousand lockstep ticks
//! (more with `SIMS_COOP_SOAK_STRETCH`) while both players give orders,
//! change the speed, pause, and answer dialogs, and the two worlds must
//! stay the same bytes.
//!
//! What runs, in order:
//! 1. session 1: the host hosts, the peer joins (a `"SCOP"` snapshot);
//!    seeded play: interactions picked from each player's own pie menu,
//!    cancels, Sim selection, camera turns, speed changes and pauses from
//!    either side, blocking modal dialogs (`AnswerBlockingDialog`, from
//!    one side or both at once) and a non-modal dialog
//!    (`AnswerNonModalDialog`, a button press);
//! 2. the peer leaves mid-game and joins again (a second snapshot of a
//!    lot under way);
//! 3. the lot save/load cycle co-op supports: the host saves to its save
//!    store mid-session (the peer's save is refused: it holds the host's
//!    world), both leave, the host goes back to that save, and hosts a
//!    second session that the same peer joins;
//! 4. session 2: the same seeded play, the non-modal dialog this time
//!    answered by the host's 40 s timer.
//!
//! Travel is not in the cycle: co-op v1 is home-lot only. A trip a script
//! asks for is declined on every peer while co-op runs
//! (`Game::decline_trip`, `drop_trip_declined_in_coop`) and a lot away
//! from home refuses to host (`Game::coop_preflight_check`), so a save and
//! a restore are the only way a co-op lot leaves and comes back.
//!
//! Two comparisons, host against peer:
//! - after every lockstep batch the peer runs, its [`World`]'s canonical
//!   encoding ([`World::encode`], at `sims_sim::SNAPSHOT_FORMAT`) against
//!   the host's after the same batch, before the host reads the peer's
//!   fingerprint for it (so before a drift resync could overwrite the
//!   peer's world and hide the difference);
//! - every 50 ticks and after each step above, a checkpoint: the tick, the
//!   world's encoding, the whole lot's save ([`Saved::encode`], the world
//!   plus the lot's own continuation state) and [`Lot::coop_world_hash`];
//!   neither side may have seen drift, and the peer may not have taken a
//!   snapshot other than its joins'.
//!
//! The session runs a fingerprint check every tick, so the protocol's own
//! drift detection (the co-op hash, which covers more than the world)
//! also watches every batch. Nothing is left out of any comparison.
//!
//! The open pack runs without an install (CI). Its house leaves every
//! object unscheduled ([`wake`]), so the soak wakes them before hosting:
//! otherwise no frame on that lot ever runs, and no order or dialog would
//! happen. The same soak on the Goth house runs when `SIMS_INSTALL` names
//! one. [`the_soak_catches_a_peer_that_diverges`] checks the soak fails on
//! a peer whose world takes an order outside lockstep.
//!
//! [`Lot::coop_world_hash`]: sims_vm::boot::Lot::coop_world_hash

use crate::common::install_root;
use sims_game::coop::{CoopStartOptions, CoopTransport};
use sims_game::game::{Game, Options, goth_house};
use sims_game::open_pack::discover_open_pack_dir;
use sims_game::view::Move;
use sims_net::{Command, ManifestDigest, MemoryMesh, PeerAddress, SessionConfig, Transport};
use sims_sim::{Dialog, World};
use sims_ui::command::Speed;
use sims_vm::boot::Frames;
use sims_vm::boot::save::Saved;
use sims_vm::coop::cancel_uid_to_wire;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The open pack's wall phone: its interactions 0 ("Use Phone") and 1
/// ("Order Groceries") show blocking modal dialogs, and its file holds the
/// strings a non-modal record of its own reads.
const PHONE: u32 = 0x7F00_0030;

/// A seeded generator (SplitMix64), so a failing run replays.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    /// True one time in `n`.
    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

/// A folder removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sims-game-coop-soak-{tag}-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).expect("create temp test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Which side acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Host,
    Peer,
}

/// What the soak did, to check it did enough.
#[derive(Debug, Default)]
struct Tally {
    ticks: u32,
    checkpoints: u32,
    /// Batches whose two worlds were compared.
    watched: u32,
    /// Batches the peer ran between two compared ones, which only the
    /// fingerprints and the checkpoints' drift counts would cover. Past the
    /// join (whose snapshot carries the host's prime batch), the soak steps
    /// every batch through [`Soak::pump`], so there are none.
    skipped: u32,
    orders: u32,
    cancels: u32,
    selections: u32,
    turns: u32,
    speeds: u32,
    pauses: u32,
    modal_shown: u32,
    modal_answers: u32,
    modal_races: u32,
    non_modal_answers: u32,
    joins: u32,
    saves: u32,
}

/// A blocking dialog the soak waits on before answering.
struct ModalWait {
    tick: u32,
    caller: u16,
    pumps_left: u32,
}

/// A host and a peer on one mesh, and the play that drives them.
struct Soak {
    mesh: MemoryMesh,
    /// The host's address on the current mesh.
    host_addr: PeerAddress,
    host: Game,
    peer: Game,
    rng: Rng,
    tally: Tally,
    /// The snapshots the peer is expected to have restored so far: one per
    /// join, none for drift.
    restores: u64,
    /// The modal dialog shown and not yet answered.
    modal: Option<ModalWait>,
    /// The open pack's phone, which the soak orders to show dialogs.
    phone: Option<u16>,
    /// Pumps left before the pause in force is undone.
    paused_for: u32,
    /// The host's world (encoded) after each of its last lockstep batches.
    history: VecDeque<(u64, Vec<u8>)>,
    /// The last batch whose worlds were compared.
    watched: Option<u64>,
}

/// Lockstep batches of the host's world kept to compare with the peer's.
const HISTORY: usize = 16;

/// What a difference the per-batch comparison finds is labelled.
const BATCH_WATCH: &str = "per-batch watch";

/// The last lockstep batch `game` ran.
fn lockstep_tick(game: &Game) -> Option<u64> {
    game.coop_controller().session().map(|s| s.current_tick.0)
}

const MANIFEST: ManifestDigest = ManifestDigest([0x50; 32]);

impl Soak {
    /// Hosts on `host` and joins with `peer` on a fresh mesh, until the
    /// peer has the host's snapshot.
    fn start(host: Game, peer: Game, seed: u64, phone: Option<u16>) -> Self {
        let mut soak = Self {
            mesh: MemoryMesh::new(seed),
            host_addr: PeerAddress::new(String::new()),
            host,
            peer,
            rng: Rng(seed),
            tally: Tally::default(),
            restores: 0,
            modal: None,
            phone,
            paused_for: 0,
            history: VecDeque::new(),
            watched: None,
        };
        soak.host_session(seed);
        soak.join();
        soak
    }

    /// The host starts hosting on a fresh mesh node.
    fn host_session(&mut self, seed: u64) {
        self.mesh = MemoryMesh::new(seed);
        let host_tx = self.mesh.add_node("mem://soak-host");
        self.host_addr = host_tx.local_address().clone();
        self.host
            .coop_start_host_with_transport(
                CoopTransport::memory(host_tx),
                MANIFEST,
                CoopStartOptions {
                    player_name: "Host".into(),
                    session_config: SessionConfig {
                        // Every tick: a desync is seen on the tick it starts.
                        fingerprint_interval: 1,
                        ..SessionConfig::default()
                    },
                    prime_tick_on_start: true,
                    ..CoopStartOptions::default()
                },
            )
            .expect("host start");
    }

    /// The peer joins the host's session (a new mesh node each time), and
    /// the soak waits for its snapshot and both rosters.
    fn join(&mut self) {
        self.history.clear();
        self.watched = None;
        let host_addr = self.host_addr.clone();
        self.tally.joins += 1;
        let peer_tx = self
            .mesh
            .add_node(format!("mem://soak-peer-{}", self.tally.joins));
        self.peer
            .coop_start_join_with_transport(
                CoopTransport::memory(peer_tx),
                host_addr,
                MANIFEST,
                "Peer",
            )
            .expect("peer join start");
        self.restores = self.peer.coop_controller().snapshot_restore_count() + 1;
        for _ in 0..200 {
            // The host's `PlayerJoined` goes out in a tick's batch.
            self.pump(true);
            if self.peer.coop_controller().snapshot_restore_count() >= self.restores
                && players(&self.host) == 2
                && players(&self.peer) == 2
            {
                break;
            }
        }
        assert_eq!(
            self.peer.coop_controller().snapshot_restore_count(),
            self.restores,
            "the peer restores the host's snapshot on join"
        );
        assert_eq!(players(&self.host), 2);
        assert_eq!(players(&self.peer), 2);
        // The join's own commands, then the first comparison.
        for _ in 0..4 {
            self.pump(true);
        }
        self.checkpoint("join");
        // Each player drives a Sim of their own where there are two.
        let sims = household(&self.host);
        let host_sim = sims[0];
        let peer_sim = sims[sims.len() - 1];
        self.host.select(host_sim);
        self.peer.select(peer_sim);
        for _ in 0..4 {
            self.pump(true);
        }
        assert_eq!(self.host.local_selected_sim(), Some(host_sim));
        assert_eq!(self.peer.local_selected_sim(), Some(peer_sim));
    }

    /// Delivers the mesh's messages and lets each game take them; the host
    /// schedules one tick when `tick` is set. Each game's world is watched
    /// after each of its pumps ([`Soak::watch_host`], [`Soak::watch_peer`]).
    fn pump(&mut self, tick: bool) {
        let _ = self.mesh.step_n(4);
        self.host.coop_pump(tick, true).expect("host pump");
        self.watch_host();
        let _ = self.mesh.step_n(4);
        self.peer.coop_pump(false, true).expect("peer pump");
        self.watch_peer();
        let _ = self.mesh.step_n(4);
        self.host
            .coop_pump(false, true)
            .expect("host follow-up pump");
        self.watch_host();
        let _ = self.mesh.step_n(4);
        self.peer
            .coop_pump(false, true)
            .expect("peer follow-up pump");
        self.watch_peer();
    }

    /// Keeps the host's world as of the last lockstep batch it ran.
    fn watch_host(&mut self) {
        let Some(tick) = lockstep_tick(&self.host) else {
            return;
        };
        if self.history.back().is_some_and(|(t, _)| *t == tick) {
            return;
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history
            .push_back((tick, self.host.lot().world().encode()));
    }

    /// Compares the peer's world with the host's after the same lockstep
    /// batch, as soon as the peer has run it: before the host reads the
    /// peer's fingerprint for it. A difference found later would already
    /// be gone, the peer's world overwritten by the drift resync it
    /// starts, so here it is caught on its batch, with the fields that
    /// differ.
    fn watch_peer(&mut self) {
        let Some(tick) = lockstep_tick(&self.peer) else {
            return;
        };
        let host_tick = lockstep_tick(&self.host).unwrap_or(0);
        assert!(
            tick <= host_tick,
            "the peer ran batch {tick}, past the host's {host_tick}"
        );
        if self.watched == Some(tick) {
            return;
        }
        if let Some((_, host)) = self.history.iter().find(|(t, _)| *t == tick) {
            let peer = self.peer.lot().world().encode();
            if *host != peer {
                let host = World::decode(host).expect("the host's world decodes");
                assert_world(
                    &host,
                    self.peer.lot().world(),
                    &format!("{BATCH_WATCH} {tick}"),
                );
            }
            if let Some(previous) = self.watched {
                self.tally.skipped += u32::try_from(tick - previous - 1).expect("a skip that fits");
            }
            self.watched = Some(tick);
            self.tally.watched += 1;
        }
    }

    fn game(&mut self, side: Side) -> &mut Game {
        match side {
            Side::Host => &mut self.host,
            Side::Peer => &mut self.peer,
        }
    }

    fn side(&mut self) -> Side {
        if self.rng.one_in(2) {
            Side::Host
        } else {
            Side::Peer
        }
    }

    /// Plays `ticks` lockstep ticks, comparing every `every` ticks.
    fn play(&mut self, ticks: u32, every: u32, label: &str) {
        let start = self.host.lot().ticks();
        let target = start + ticks;
        let mut next_check = start + every;
        // A blocking dialog stops the ticks until it is answered, so pumps,
        // not ticks, bound the loop.
        let mut pumps = 0u32;
        while self.host.lot().ticks() < target {
            pumps += 1;
            assert!(
                pumps < ticks * 4 + 400,
                "{label}: the lot stopped advancing at tick {} (asking: {:?})",
                self.host.lot().ticks(),
                self.host.lot().asking().map(|a| a.shown.object)
            );
            self.act();
            let before = self.host.lot().ticks();
            self.pump(true);
            self.tally.ticks += self.host.lot().ticks() - before;
            if self.host.lot().ticks() >= next_check {
                self.checkpoint(&format!("{label} @{}", self.host.lot().ticks()));
                next_check = self.host.lot().ticks() + every;
            }
        }
        self.checkpoint(label);
    }

    /// One step of play, before a pump.
    ///
    /// Play goes on while a blocking dialog waits: the commands given then
    /// are ignored (`IgnoredWhileDialogPending`), the same on both.
    fn act(&mut self) {
        self.answer_modal();
        if self.paused_for > 0 {
            self.paused_for -= 1;
            if self.paused_for == 0 && self.host.paused() {
                let side = self.side();
                self.game(side).toggle_pause();
                self.tally.pauses += 1;
            }
        }
        if let Some(phone) = self.phone
            && self.rng.one_in(90)
        {
            let side = self.side();
            let entry = self.rng.below(2) as i32;
            self.order_entry(side, phone, entry);
        }
        if self.rng.one_in(12) {
            let side = self.side();
            self.order_random(side);
        }
        if self.rng.one_in(60) {
            let side = self.side();
            self.cancel(side);
        }
        if self.rng.one_in(150) {
            let side = self.side();
            let sims = household(&self.host);
            let sim = sims[self.rng.below(sims.len() as u64) as usize];
            self.game(side).select(sim);
            self.tally.selections += 1;
        }
        if self.rng.one_in(120) {
            let side = self.side();
            let clockwise = self.rng.one_in(2);
            self.game(side).apply(Move::Rotate(clockwise));
            self.tally.turns += 1;
        }
        if self.rng.one_in(70) {
            let side = self.side();
            let speed = [Speed::Normal, Speed::Fast, Speed::Ultra][self.rng.below(3) as usize];
            self.game(side).set_speed(speed);
            self.tally.speeds += 1;
        }
        if self.paused_for == 0 && !self.host.paused() && self.rng.one_in(110) {
            let side = self.side();
            self.game(side).toggle_pause();
            self.tally.pauses += 1;
            self.paused_for = 5 + self.rng.below(25) as u32;
        }
    }

    /// Notices a blocking dialog both sides show, waits a few pumps (the
    /// held tick's batches go by), then answers from one side or, one time
    /// in four, from both with different buttons (the first in host tick
    /// order wins).
    fn answer_modal(&mut self) {
        let shown = self
            .host
            .lot()
            .asking()
            .map(|a| (a.shown.tick, a.shown.object));
        let Some((tick, caller)) = shown else {
            self.modal = None;
            return;
        };
        let peer_shown = self
            .peer
            .lot()
            .asking()
            .map(|a| (a.shown.tick, a.shown.object));
        if peer_shown != shown {
            // The peer has not run the batch yet.
            return;
        }
        if self
            .modal
            .as_ref()
            .is_none_or(|m| (m.tick, m.caller) != (tick, caller))
        {
            self.tally.modal_shown += 1;
            let pumps_left = 1 + self.rng.below(6) as u32;
            self.modal = Some(ModalWait {
                tick,
                caller,
                pumps_left,
            });
        }
        let wait = self.modal.as_mut().expect("set above");
        if wait.pumps_left > 0 {
            wait.pumps_left -= 1;
            return;
        }
        let buttons = self
            .host
            .lot()
            .asking()
            .map_or(1, |a| a.shown.answers.len().max(1)) as u64;
        let race = self.rng.one_in(4);
        let first = self.side();
        let button = self.rng.below(buttons) as u8;
        self.game(first).answer(caller, button);
        if race {
            let second = if first == Side::Host {
                Side::Peer
            } else {
                Side::Host
            };
            let other = ((u64::from(button) + 1) % buttons) as u8;
            self.game(second).answer(caller, other);
            self.tally.modal_races += 1;
        }
        self.tally.modal_answers += 1;
        // Answered: wait for it to go, and answer again if it has not.
        self.modal.as_mut().expect("set above").pumps_left = 20;
    }

    /// The pie menu `side`'s player sees on `target`, from their own Sim.
    fn menu(&self, side: Side, target: u16) -> Vec<sims_vm::orders::MenuEntry> {
        let game = match side {
            Side::Host => &self.host,
            Side::Peer => &self.peer,
        };
        let Some(player) = game.coop_local_player_id() else {
            return Vec::new();
        };
        game.lot()
            .coop_pie_menu(player, target)
            .map(|m| m.entries)
            .unwrap_or_default()
    }

    fn submit_entry(&mut self, side: Side, entry: &sims_vm::orders::MenuEntry) {
        let a = &entry.action;
        let cmd = Command::SimActionPick {
            sim_id: a.caller as u16,
            target_id: a.target as u16,
            menu_index: a.table_index as i16,
            joining: a.join != 0,
            args: a.args,
        };
        self.game(side)
            .coop_submit_command(cmd)
            .expect("submit SimActionPick");
        self.tally.orders += 1;
    }

    /// Orders `side`'s Sim to do `target`'s interaction `index` (its
    /// table's entry), if their menu offers it now. Co-op's menu entries
    /// carry no names (the window reads them), so the soak goes by index.
    fn order_entry(&mut self, side: Side, target: u16, index: i32) {
        if let Some(entry) = self
            .menu(side, target)
            .into_iter()
            .find(|e| e.action.table_index == index)
        {
            self.submit_entry(side, &entry);
        }
    }

    /// Orders `side`'s Sim to do something on an object picked at random.
    fn order_random(&mut self, side: Side) {
        let targets: Vec<u16> = self.host.lot().world().objects.keys().copied().collect();
        for _ in 0..4 {
            let target = targets[self.rng.below(targets.len() as u64) as usize];
            let entries = self.menu(side, target);
            if entries.is_empty() {
                continue;
            }
            let entry = entries[self.rng.below(entries.len() as u64) as usize].clone();
            self.submit_entry(side, &entry);
            return;
        }
    }

    /// Cancels one of the actions of `side`'s Sim, if it has any.
    fn cancel(&mut self, side: Side) {
        let Some(sim) = self.game(side).local_selected_sim() else {
            return;
        };
        let uids: Vec<i32> = self
            .host
            .lot()
            .world()
            .objects
            .get(&sim)
            .and_then(|o| o.person.as_ref())
            .map(|p| {
                std::iter::once(p.active.uid)
                    .chain(p.queue.iter().map(|q| q.uid))
                    .filter(|&uid| uid != 0)
                    .collect()
            })
            .unwrap_or_default();
        if uids.is_empty() {
            return;
        }
        let uid = uids[self.rng.below(uids.len() as u64) as usize];
        self.game(side)
            .coop_submit_command(Command::SimActionCancel {
                sim_id: sim,
                interaction_uid: cancel_uid_to_wire(uid),
            })
            .expect("submit SimActionCancel");
        self.tally.cancels += 1;
    }

    /// Waits for `caller`'s non-modal record on both, then has `side`
    /// answer it with `button` (or, with `race`, both sides with
    /// different buttons), until both have applied it.
    fn answer_non_modal(&mut self, side: Side, caller: u16, button: u8, race: bool) {
        for _ in 0..40 {
            if self.host.lot().takes_non_modal_answer()
                && self.peer.lot().takes_non_modal_answer()
                && shows_non_modal(&self.host, caller)
                && shows_non_modal(&self.peer, caller)
            {
                break;
            }
            self.answer_modal();
            self.pump(true);
        }
        assert!(shows_non_modal(&self.host, caller), "the host shows it");
        assert!(shows_non_modal(&self.peer, caller), "the peer shows it");
        self.game(side).answer(caller, button);
        if race {
            let other = if side == Side::Host {
                Side::Peer
            } else {
                Side::Host
            };
            self.game(other).answer(caller, button ^ 1);
        }
        self.await_non_modal_answered(caller);
    }

    /// Pumps until both sides have applied an answer to `caller`'s record.
    fn await_non_modal_answered(&mut self, caller: u16) {
        for _ in 0..40 {
            if !shows_non_modal(&self.host, caller) && !shows_non_modal(&self.peer, caller) {
                break;
            }
            self.pump(true);
        }
        assert!(
            !shows_non_modal(&self.host, caller) && !shows_non_modal(&self.peer, caller),
            "the answer to object {caller}'s non-modal dialog applies on both"
        );
        self.tally.non_modal_answers += 1;
        self.checkpoint("non-modal answered");
    }

    /// Brings the peer level with the host (the same lockstep batch run),
    /// then compares the two lots.
    fn checkpoint(&mut self, label: &str) {
        for _ in 0..20 {
            if lockstep_tick(&self.peer) == lockstep_tick(&self.host) {
                break;
            }
            self.pump(false);
        }
        assert_eq!(
            lockstep_tick(&self.peer),
            lockstep_tick(&self.host),
            "{label}: the peer is level with the host"
        );
        self.tally.checkpoints += 1;
        assert_same(&self.host, &self.peer, label);
        for (name, game) in [("host", &self.host), ("peer", &self.peer)] {
            assert_eq!(
                game.coop_controller().drift_count(),
                0,
                "{label}: the {name} saw drift"
            );
        }
        assert_eq!(
            self.peer.coop_controller().snapshot_restore_count(),
            self.restores,
            "{label}: the peer took a snapshot it did not join with (a drift resync)"
        );
    }

    /// Both leave the session, the peer first.
    fn leave(&mut self) {
        self.peer.leave_coop();
        self.host.leave_coop();
        assert!(!self.host.coop_active() && !self.peer.coop_active());
        assert!(self.host.lot().coop().is_none() && self.peer.lot().coop().is_none());
    }
}

/// Players in `game`'s session.
fn players(game: &Game) -> usize {
    game.coop_controller()
        .session()
        .map_or(0, |s| s.players.len())
}

/// The lot's people, by object ID.
fn household(game: &Game) -> Vec<u16> {
    let sims: Vec<u16> = game
        .lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    assert!(!sims.is_empty(), "the lot has people");
    sims
}

/// The object of `guid` on the lot, if any.
fn object(game: &Game, guid: u32) -> Option<u16> {
    game.lot()
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == guid)
        .map(|(&id, _)| id)
}

/// Whether `game`'s lot shows a non-modal dialog of `caller`'s.
fn shows_non_modal(game: &Game, caller: u16) -> bool {
    game.lot()
        .non_modal_dialogs()
        .iter()
        .any(|d| d.caller == caller)
}

/// Changes the lot's world as `edit` does, through a save and a restore
/// (as `non_modal_dialogs.rs` does): only before hosting, so the change
/// reaches the peer in the snapshot.
fn patch(game: &mut Game, edit: impl FnOnce(&mut World)) {
    let lot = game.lot_mut();
    let saved = lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("the world comes first");
    let mut world = saved.world().clone();
    edit(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    lot.restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
}

/// The scheduler flags that let the scheduler's pass tick an object
/// (`READY | IN_PARTIAL`, `sims_vm` `tick.rs`).
const SCHEDULED: u16 = 1 | 2;

/// Wakes every object on the lot: sets its scheduler flags and zeroes its
/// countdown, so the scheduler's pass (`0x46d553`) ticks it.
///
/// The open pack's house leaves every object's registry word at flags 0,
/// countdown -1, so no frame on that lot ever runs, in single-player or
/// co-op: a queued order is never started and nothing shows a dialog.
/// Woken, its Sims take orders (their `Main` is `idle_for_input` with
/// operand word 1) and the phone's interactions show their dialogs. Done
/// on the host before hosting, so the peer gets it in the snapshot.
fn wake(game: &mut Game) {
    patch(game, |world| {
        for object in world.objects.values_mut() {
            object.set_flags(SCHEDULED, true);
            object.set_countdown(0);
        }
    });
}

/// Puts a new Yes/No non-modal record from `caller` in the world, its
/// text the caller's own string 2, as the caller's `Dialog` with operand 7
/// bit 7 set leaves it; the next tick shows it.
fn add_non_modal(game: &mut Game, caller: u16) {
    patch(game, |world| {
        world.dialogs.records.push(Dialog {
            caller,
            operands: [0, 0, 2, 0, 0, 1, 0, 0x80],
            status: 0,
        });
    });
}

/// The host's and the peer's worlds are the same bytes. On a difference,
/// names the first differing lines of the two worlds' debug dumps.
fn assert_world(host: &World, peer: &World, label: &str) {
    let (hw, pw) = (host.encode(), peer.encode());
    if hw != pw {
        panic!(
            "{label}: the worlds differ ({} vs {} bytes, first at byte {:?}):\n{}",
            hw.len(),
            pw.len(),
            hw.iter().zip(&pw).position(|(a, b)| a != b),
            debug_diff(host, peer)
        );
    }
}

/// The host and peer lots are the same: tick, world bytes, save bytes and
/// co-op hash.
fn assert_same(host: &Game, peer: &Game, label: &str) {
    let (h, p) = (host.lot(), peer.lot());
    assert_eq!(h.ticks(), p.ticks(), "{label}: tick");
    assert_world(h.world(), p.world(), label);
    let hs = h.save().expect("host save").encode();
    let ps = p.save().expect("peer save").encode();
    if hs != ps {
        panic!(
            "{label}: the lots' saves differ at tick {} (worlds equal): host {:#?}\npeer {:#?}",
            h.ticks(),
            strip_world(h.save().expect("host save")),
            strip_world(p.save().expect("peer save")),
        );
    }
    assert_eq!(
        h.coop_world_hash(),
        p.coop_world_hash(),
        "{label}: co-op hash"
    );
}

/// A save's debug dump without its world (compared already).
fn strip_world(saved: Saved) -> String {
    let text = format!("{saved:#?}");
    text.lines()
        .filter(|l| !l.starts_with("    world:") && !l.starts_with("        "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first lines that differ between two worlds' debug dumps.
fn debug_diff(a: &World, b: &World) -> String {
    let (a, b) = (format!("{a:#?}"), format!("{b:#?}"));
    let mut out = Vec::new();
    for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        if x != y {
            out.push(format!("line {i}:\n  host: {x}\n  peer: {y}"));
            if out.len() == 30 {
                break;
            }
        }
    }
    out.join("\n")
}

/// The open pack in play mode, after its first tick.
fn open_pack_game() -> Game {
    let pack = discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game
}

/// The Goth house below `install`, in play mode.
fn goth_game(install: &Path) -> Game {
    let mut game = Game::open(&Options {
        install: install.to_path_buf(),
        house: goth_house(install),
        answers: vec![3],
        play: true,
        frames: Frames::default(),
    })
    .expect("boot Goth house");
    game.resize([800, 600]);
    game
}

/// Sizes of one soak.
struct Plan {
    seed: u64,
    /// Ticks of play in each of the four stretches.
    stretch: u32,
    /// Ticks between checkpoints.
    every: u32,
}

/// The whole soak on two copies of one lot, `open` making each.
fn soak(open: impl Fn() -> Game, plan: &Plan) -> Tally {
    let mut host = open();
    let peer = open();
    let phone = object(&host, PHONE);
    if let Some(phone) = phone {
        wake(&mut host);
        add_non_modal(&mut host, phone);
    }

    // 1. Session 1.
    let mut s = Soak::start(host, peer, plan.seed, phone);
    if let Some(phone) = phone {
        // The record the host held when it started, shown by the prime
        // tick and carried to the peer in the snapshot: the peer presses
        // its second button and the host its first, before either is
        // applied; the first in host tick order wins on both.
        s.answer_non_modal(Side::Peer, phone, 1, true);
    }
    s.play(plan.stretch, plan.every, "session 1");

    // 2. The peer drops out mid-game and joins again.
    s.peer.leave_coop();
    for _ in 0..8 {
        s.pump(true);
    }
    assert_eq!(players(&s.host), 1, "the host goes on alone");
    s.join();
    s.play(plan.stretch, plan.every, "after the rejoin");

    // 3. The save/load cycle: the host saves mid-session; the peer can't.
    let dir = TempDir::new("store");
    let store = sims_sim::Snapshots::open(&dir.path().join("saves.redb")).expect("save store");
    // A dialog's held tick saves as the lot before it; answer it first so
    // the cycle starts from a running lot.
    for _ in 0..40 {
        if s.host.lot().asking().is_none() && s.peer.lot().asking().is_none() {
            break;
        }
        s.answer_modal();
        s.pump(true);
    }
    s.checkpoint("before the save");
    assert!(s.host.save_to(&store, "soak"), "the host saves in co-op");
    assert!(
        !s.peer.save_to(&store, "soak-peer"),
        "the peer holds the host's world"
    );
    s.tally.saves += 1;
    let saved_world = s.host.lot().world().encode();
    let saved_ticks = s.host.lot().ticks();
    // Play on past the save, then leave: the restore goes back.
    s.play(plan.every, plan.every, "after the save");
    s.leave();
    assert!(
        s.host.restore_from(&store, "soak"),
        "the host restores its save"
    );
    assert_eq!(s.host.lot().ticks(), saved_ticks, "the save's tick");
    assert_eq!(
        s.host.lot().world().encode(),
        saved_world,
        "the save restores the world as it was saved"
    );
    if let Some(phone) = phone {
        add_non_modal(&mut s.host, phone);
    }

    // 4. Session 2, on the restored lot, with the same peer.
    let seed2 = plan.seed ^ 0x2222;
    s.rng = Rng(seed2);
    s.host_session(seed2);
    s.join();
    if let Some(phone) = phone {
        // Nobody presses: the host's 40 s timer answers, as a press would,
        // and the answer is a command applied on both.
        for _ in 0..40 {
            if s.host.lot().takes_non_modal_answer()
                && shows_non_modal(&s.host, phone)
                && shows_non_modal(&s.peer, phone)
            {
                break;
            }
            s.answer_modal();
            s.pump(true);
        }
        assert!(s.host.auto_answer_running(), "the host's timer runs");
        // The 40 s pass on the presentation clock alone, and no batch runs
        // in the call: its owed ticks would depend on the host's pacing,
        // which follows the wall-clock time batches take to step
        // (`compute_host_pacing_ms`), and the batches would run outside
        // the per-batch comparison. The timer's answer is a command, which
        // the pumps after it carry to both sides.
        let before = (s.host.lot().ticks(), lockstep_tick(&s.host));
        let (ran, _) = s.host.advance_while(40_000_001, 0, |_| false);
        assert_eq!(
            (ran, (s.host.lot().ticks(), lockstep_tick(&s.host))),
            (0, before),
            "the timer's call runs no batch, even a paused one"
        );
        assert!(!s.host.auto_answer_running(), "the host's timer answered");
        s.await_non_modal_answered(phone);
    }
    s.play(plan.stretch, plan.every, "session 2");
    s.leave();
    s.tally
}

/// Every kind of play the soak is there for happened.
fn assert_covered(tally: &Tally, plan: &Plan, open_pack: bool) {
    eprintln!("co-op soak: {tally:?}");
    assert!(tally.ticks >= plan.stretch * 3, "ticks: {tally:?}");
    assert!(
        tally.checkpoints >= 3 * plan.stretch / plan.every,
        "{tally:?}"
    );
    assert!(tally.orders >= 20, "orders: {tally:?}");
    assert!(tally.speeds >= 3 && tally.pauses >= 4, "time: {tally:?}");
    assert_eq!(tally.joins, 3, "{tally:?}");
    assert_eq!(tally.saves, 1, "{tally:?}");
    assert!(
        tally.watched >= tally.ticks,
        "every played batch is compared: {tally:?}"
    );
    assert_eq!(tally.skipped, 0, "every batch is compared: {tally:?}");
    if open_pack {
        assert!(tally.modal_shown >= 3, "modal dialogs: {tally:?}");
        assert!(tally.modal_answers >= 3, "modal answers: {tally:?}");
        assert_eq!(tally.non_modal_answers, 2, "non-modal answers: {tally:?}");
    }
}

/// `name` from the environment as a number, else `default`: longer or
/// other soaks by hand (`SIMS_COOP_SOAK_STRETCH`, `SIMS_COOP_SOAK_SEED`).
fn env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The plan with its sizes from the environment, if set.
fn plan(seed: u64, stretch: u32) -> Plan {
    Plan {
        seed: env("SIMS_COOP_SOAK_SEED", seed),
        stretch: u32::try_from(env("SIMS_COOP_SOAK_STRETCH", u64::from(stretch)))
            .expect("a stretch that fits a u32"),
        every: 50,
    }
}

#[test]
fn open_pack_two_peer_soak_stays_byte_identical() {
    let plan = plan(0x5eed_c00b, 300);
    let tally = soak(open_pack_game, &plan);
    assert_covered(&tally, &plan, true);
}

#[test]
fn install_goth_two_peer_soak_stays_byte_identical() {
    let Some(install) = install_root() else {
        return;
    };
    let plan = plan(0x0090_474e, 300);
    let tally = soak(|| goth_game(&install), &plan);
    assert_covered(&tally, &plan, false);
}

/// The soak's control: a peer whose world gains an order that did not
/// come through lockstep (an action queued on its own lot) is caught on
/// the next batch it runs, by the per-batch world comparison, before a
/// drift resync can overwrite it. The warm-up before the order has to
/// pass, so the failure is the order's.
#[test]
fn the_soak_catches_a_peer_that_diverges() {
    let mut host = open_pack_game();
    let peer = open_pack_game();
    let phone = object(&host, PHONE).expect("the phone");
    wake(&mut host);
    let mut s = Soak::start(host, peer, 5, Some(phone));
    s.play(30, 10, "warm-up");
    let sim = s.peer.local_selected_sim().expect("the peer's Sim");
    let menu = s.peer.lot_mut().pie_menu(sim, phone).expect("menu");
    s.peer
        .lot_mut()
        .pick(sim, menu.entries[0].action.clone())
        .expect("queued on the peer's lot alone");
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.play(30, 10, "diverged");
    }))
    .expect_err("the divergence is caught");
    let message = caught
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| caught.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(
        message.contains(BATCH_WATCH) && message.contains("the worlds differ"),
        "the per-batch comparison catches it, not a later check: {message}"
    );
}
