//! Co-op prompts end to end through [`Game`] on the open pack, with no
//! install: a late answer to a modal or non-modal prompt the same caller
//! asks again, the host's 40 s timer for a blocking dialog and its
//! cancelling by a player's answer, and the placement marker's parts.
//!
//! As in `non_modal_dialogs`, each prompt is a record put in the host's
//! world as a caller's `Dialog` leaves it (save, patch, restore) before
//! co-op starts: two identical new records from the wall phone, so that
//! once the first is answered the second is the same prompt asked again.
//! A modal record asks in the tick that reaches it; the next tick shows a
//! non-modal one. The text is the phone's own strings and is never
//! compared with words.
//!
//! The batches are driven with `Game::coop_pump`; the host's clock moves
//! only through `Game::advance_while` with no time owed to the
//! simulation, so no host tick is scheduled by wall time.
//!
//! The open pack's catalog has no door (OBJD +0x8a is never 1), so the
//! marker test compares the parts behind the door cutaway through a
//! hidden accessor (`Game::coop_marker_part_tiles`) on its multi-tile
//! double bed, against the held chain single-player's cutaway reads.

use sims_game::coop::{CoopStartOptions, CoopTransport};
use sims_game::game::Game;
use sims_game::open_pack::discover_open_pack_dir;
use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};
use sims_sim::{Dialog, World};
use sims_vm::boot::Frames;
use sims_vm::boot::save::Saved;

/// The open pack's wall phone, whose file holds the strings shown.
const PHONE: u32 = 0x7F00_0030;
/// The open pack's lamp, whose file's strings differ from the phone's.
const LAMP: u32 = 0x7F00_0040;
/// The open pack's double bed (its group's catalog master): two tiles.
const BED: u32 = 0x7F00_0012;
/// The record statuses (`sims_vm` `primitives::dialog`): new, shown, and
/// the Yes/No buttons' answers.
const NEW: u8 = 0;
const SHOWN: u8 = 1;
const FIRST: u8 = 2;
const SECOND: u8 = 3;
/// A Yes/No choice (operand 5).
const YES_NO: u8 = 1;
/// One of the phone's strings (`STR#` 301 entries).
const TEXT: u8 = 2;
/// The 40 s a simulation dialog's timer runs, in µs, and a bit more.
const TIMER_US: u64 = 40_000_000;

/// The open pack in play mode, waiting for answers, after its first tick.
fn open() -> Game {
    let pack = discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game
}

/// The object of `guid` on the lot.
fn object(game: &Game, guid: u32) -> u16 {
    *game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == guid)
        .unwrap_or_else(|| panic!("no object {guid:#x}"))
        .0
}

/// A Yes/No dialog record from `caller`, as its `Dialog` makes it: modal,
/// or one that does not stop the game (operand 7 bit 7).
fn record(caller: u16, modal: bool) -> Dialog {
    Dialog {
        caller,
        operands: [0, 0, TEXT, 0, 0, YES_NO, 0, if modal { 0 } else { 0x80 }],
        status: NEW,
    }
}

/// Changes the lot's world as `edit` does, through a save and a restore.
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

/// The dialog drawn: its caller and its lines.
fn drawn(game: &mut Game) -> Option<(u16, Vec<String>)> {
    game.render();
    game.dialog()
        .map(|l| (l.caller, l.lines.iter().map(|(s, _)| s.clone()).collect()))
}

/// The statuses of `caller`'s records, in the registry's order.
fn statuses(game: &Game, caller: u16) -> Vec<u8> {
    game.lot()
        .world()
        .dialogs
        .records
        .iter()
        .filter(|r| r.caller == caller)
        .map(|r| r.status)
        .collect()
}

/// The blocking dialog open in co-op, if any.
fn open_dialog(game: &Game) -> Option<sims_net::DialogId> {
    game.lot().coop().and_then(|c| c.active_dialog)
}

/// The non-modal prompt `caller` shows in co-op, if any.
fn prompt(game: &Game, caller: u16, modal: bool) -> Option<u64> {
    game.lot()
        .coop_non_modal_prompt(caller, record(caller, modal).operands)
}

/// Delivers the mesh's messages and lets each game handle them.
fn pump(mesh: &MemoryMesh, host: &mut Game, peer: &mut Game) {
    for _ in 0..2 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
}

/// Pumps until `done` holds, at most `rounds` times.
fn pump_until(
    mesh: &MemoryMesh,
    host: &mut Game,
    peer: &mut Game,
    rounds: usize,
    mut done: impl FnMut(&Game, &Game) -> bool,
) -> bool {
    for _ in 0..rounds {
        if done(host, peer) {
            return true;
        }
        pump(mesh, host, peer);
    }
    done(host, peer)
}

/// The worlds are byte-identical, and so are their co-op fingerprints.
fn assert_same_worlds(host: &Game, peer: &Game) {
    assert_eq!(
        host.lot().world().encode(),
        peer.lot().world().encode(),
        "the worlds are byte-identical"
    );
    assert_eq!(host.lot().coop_world_hash(), peer.lot().coop_world_hash());
}

/// A host and a peer on a memory mesh, the host's world holding two
/// identical new records from the phone (modal or not). Returns once the
/// peer has the host's snapshot and both show the first record: asking
/// for a modal, shown for a non-modal.
fn co_op(modal: bool) -> (MemoryMesh, Game, Game, u16) {
    co_op_with(modal, |_| {})
}

/// [`co_op`], the peer first going through `prepare` on its own.
fn co_op_with(modal: bool, prepare: impl FnOnce(&mut Game)) -> (MemoryMesh, Game, Game, u16) {
    let mut host = open();
    let mut peer = open();
    prepare(&mut peer);
    let phone = object(&host, PHONE);
    patch(&mut host, |world| {
        world.dialogs.records.push(record(phone, modal));
        world.dialogs.records.push(record(phone, modal));
    });
    let mesh = MemoryMesh::new(7);
    let host_tx = mesh.add_node("mem://host");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer");
    let manifest = ManifestDigest([0x3C; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
            prime_tick_on_start: false,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer join");
    assert!(pump_until(&mesh, &mut host, &mut peer, 40, |_, p| {
        p.coop_controller().snapshot_restore_count() >= 1
    }));
    assert_eq!(peer.coop_controller().snapshot_restore_count(), 1);
    let shown = |g: &Game| {
        if modal {
            open_dialog(g).is_some() && g.lot().asking().is_some_and(|a| a.shown.object == phone)
        } else {
            statuses(g, phone) == [SHOWN, SHOWN]
        }
    };
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| shown(h) && shown(p)));
    assert_eq!(open_dialog(&host), open_dialog(&peer));
    assert_eq!(prompt(&host, phone, modal), prompt(&peer, phone, modal));
    (mesh, host, peer, phone)
}

/// The host answers first and runs on alone, without the mesh, until its
/// caller asks the same prompt again; `asked_again` says when. The peer's
/// answer, sent before, is still on its way.
fn host_answers_and_asks_again(host: &mut Game, phone: u16, asked_again: impl Fn(&Game) -> bool) {
    host.answer(phone, 0);
    for _ in 0..20 {
        if asked_again(host) {
            return;
        }
        host.coop_pump(true, true).expect("host pump");
    }
    assert!(asked_again(host), "the host asked again");
}

#[test]
fn a_late_answer_does_not_answer_the_same_modal_dialog_asked_again() {
    let (mesh, mut host, mut peer, phone) = co_op(true);
    let first = open_dialog(&host).expect("a dialog open");

    // The peer answers the first prompt with its second button; before
    // its answer reaches the host, the host answers with its first, and
    // the replayed tick asks the same dialog again.
    peer.answer(phone, 1);
    host_answers_and_asks_again(&mut host, phone, |h| {
        open_dialog(h).is_some_and(|id| id != first)
    });
    let second = open_dialog(&host).expect("asked again");
    assert_ne!(second, first);

    // The peer's late answer reaches the host, and answers nothing.
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |_, p| {
        open_dialog(p) == Some(second)
    }));
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    for game in [&host, &peer] {
        assert_eq!(open_dialog(game), Some(second), "still shown");
        assert!(game.lot().asking().is_some_and(|a| a.shown.object == phone));
    }
    assert_same_worlds(&host, &peer);

    // The peer answers the prompt shown, after its late answer: the late
    // one took nothing, or this one would find the dialog answered.
    peer.answer(phone, 0);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_none() && open_dialog(p).is_none()
    }));
    assert_eq!(statuses(&host, phone), [FIRST, FIRST]);
    assert_eq!(statuses(&peer, phone), [FIRST, FIRST]);
    assert_same_worlds(&host, &peer);
}

#[test]
fn a_late_answer_does_not_answer_the_same_non_modal_prompt_asked_again() {
    let (mesh, mut host, mut peer, phone) = co_op(false);
    let first = prompt(&host, phone, false).expect("a prompt shown");

    // As for a modal: the peer's answer is late, and the host's first
    // answer leaves the second record, the same prompt asked again,
    // shown under a new identity.
    peer.answer(phone, 1);
    host_answers_and_asks_again(&mut host, phone, |h| {
        statuses(h, phone) == [FIRST, SHOWN] && prompt(h, phone, false).is_some_and(|p| p != first)
    });
    let second = prompt(&host, phone, false).expect("asked again");

    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |_, p| {
        prompt(p, phone, false) == Some(second)
    }));
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    for game in [&host, &peer] {
        assert_eq!(statuses(game, phone), [FIRST, SHOWN], "still shown");
        assert_eq!(prompt(game, phone, false), Some(second));
    }
    assert_same_worlds(&host, &peer);

    // The peer's own answer after the late one is the one taken.
    peer.answer(phone, 0);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        statuses(h, phone) != [FIRST, SHOWN] && statuses(p, phone) != [FIRST, SHOWN]
    }));
    assert_eq!(statuses(&host, phone), [FIRST, FIRST]);
    assert_eq!(statuses(&peer, phone), [FIRST, FIRST]);
    assert_same_worlds(&host, &peer);
}

/// While the game is paused, answering a caller's prompt leaves its next
/// shown record a prompt of its own at once: a player can answer it
/// before the game goes on.
#[test]
fn a_callers_next_non_modal_prompt_can_be_answered_while_paused() {
    let (mesh, mut host, mut peer, phone) = co_op(false);
    let first = prompt(&host, phone, false).expect("a prompt shown");
    let paused = |g: &Game| g.lot().coop().is_some_and(|c| c.session.is_paused());
    host.coop_submit_command(sims_net::Command::SetPaused { paused: true })
        .expect("pause");
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        paused(h) && paused(p)
    }));
    let ticks = host.lot().ticks();

    host.answer(phone, 0);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        statuses(h, phone) == [FIRST, SHOWN] && statuses(p, phone) == [FIRST, SHOWN]
    }));
    let second = prompt(&host, phone, false).expect("the next record is a prompt");
    assert_ne!(second, first);
    assert_eq!(prompt(&peer, phone, false), Some(second));

    peer.answer(phone, 1);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        statuses(h, phone) == [FIRST, SECOND] && statuses(p, phone) == [FIRST, SECOND]
    }));
    assert_eq!(host.lot().ticks(), ticks, "still paused");
    assert_same_worlds(&host, &peer);
}

/// A snapshot restore reads the shown non-modal dialogs again: a peer
/// that read the same record (caller and operands) with other text
/// before it joined draws the host's text, not the one it kept.
#[test]
fn a_joining_peer_draws_the_hosts_non_modal_text_not_the_one_it_read() {
    let mut before = None;
    let (_mesh, mut host, mut peer, phone) = co_op_with(false, |peer| {
        let phone = object(peer, PHONE);
        let lamp = object(peer, LAMP);
        let lamp_type = peer.lot().world().objects[&lamp].stack[0].code_owner_type;
        patch(peer, |world| {
            world.objects.get_mut(&phone).unwrap().stack[0].code_owner_type = lamp_type;
            world.dialogs.records.push(record(phone, false));
            world.dialogs.records.push(record(phone, false));
        });
        assert_eq!(peer.run(1), 1);
        before = drawn(peer);
    });
    let (caller, before) = before.expect("the peer drew its own text");
    assert_eq!(caller, phone);
    let hosts = drawn(&mut host).expect("the host draws the phone's dialog");
    assert_eq!(hosts.0, phone);
    assert_ne!(hosts.1, before, "the texts differ");
    assert_eq!(drawn(&mut peer), Some(hosts));
}

#[test]
fn the_hosts_timer_answers_a_blocking_dialog_on_every_peer() {
    let (mesh, mut host, mut peer, phone) = co_op(true);
    let first = open_dialog(&host).expect("a dialog open");
    // The widget, and its timer, were made when the dialog opened.
    assert!(host.auto_answer_running());

    // A peer's timer answers nothing: only the host's runs.
    let _ = peer.advance_while(TIMER_US + 1, 0, |_| false);
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert_eq!(open_dialog(&host), Some(first));
    assert_eq!(open_dialog(&peer), Some(first));

    // The host's runs out and presses the last button, as single-player's
    // does: the second identical prompt opens with a timer of its own.
    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_some_and(|id| id != first) && open_dialog(h) == open_dialog(p)
    }));
    assert!(host.auto_answer_running());
    assert_same_worlds(&host, &peer);

    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_none() && open_dialog(p).is_none()
    }));
    assert_eq!(statuses(&host, phone), [SECOND, SECOND]);
    assert_eq!(statuses(&peer, phone), [SECOND, SECOND]);
    assert_same_worlds(&host, &peer);
}

/// The host's timer running out while its command queue is full sends
/// nothing, and runs again: once the queue drains it answers.
#[test]
fn the_hosts_timer_runs_again_after_a_full_queue_refuses_its_answer() {
    let (mesh, mut host, mut peer, phone) = co_op(true);
    let first = open_dialog(&host).expect("a dialog open");
    // Fill the host's own queue with commands every peer refuses.
    let mut queued = 0;
    while host
        .coop_submit_command(sims_net::Command::SimActionCancel {
            sim_id: u16::MAX,
            interaction_uid: -1,
        })
        .is_ok()
    {
        queued += 1;
        assert!(queued < 10_000, "the host's queue has no bound");
    }
    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    assert_eq!(open_dialog(&host), Some(first));
    assert!(
        host.auto_answer_running(),
        "the refused answer's timer runs again"
    );

    // The queue drains; the timer, run out again, answers.
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert_eq!(open_dialog(&host), Some(first));
    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_some_and(|id| id != first) && open_dialog(h) == open_dialog(p)
    }));
    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_none() && open_dialog(p).is_none()
    }));
    assert_eq!(statuses(&host, phone), [SECOND, SECOND]);
    assert_eq!(statuses(&peer, phone), [SECOND, SECOND]);
    assert_same_worlds(&host, &peer);
}

/// A peer that joins while a blocking dialog is open, and then becomes the
/// host when the host leaves, answers that dialog when its timer runs out:
/// the restore made the widget and its timer, though no dialog-open report
/// came for it.
#[test]
fn a_peer_promoted_with_a_restored_dialog_open_answers_it_on_time() {
    let mut host = open();
    let mut peer = open();
    let phone = object(&host, PHONE);
    patch(&mut host, |world| {
        world.dialogs.records.push(record(phone, true));
        world.dialogs.records.push(record(phone, true));
    });
    let mesh = MemoryMesh::new(7);
    let host_tx = mesh.add_node("mem://host");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer");
    let manifest = ManifestDigest([0x3C; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
            prime_tick_on_start: false,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    for _ in 0..20 {
        if open_dialog(&host).is_some() {
            break;
        }
        host.coop_pump(true, true).expect("host pump");
    }
    let first = open_dialog(&host).expect("the host's dialog open before the join");

    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer join");
    assert!(pump_until(&mesh, &mut host, &mut peer, 40, |_, p| {
        p.coop_controller().snapshot_restore_count() >= 1 && open_dialog(p) == Some(first)
    }));
    assert!(peer.auto_answer_running(), "the restore made the widget");

    host.leave_coop();
    let _ = mesh.step_n(8);
    for _ in 0..20 {
        let _ = mesh.step_n(4);
        let host = peer.coop_is_host();
        peer.coop_pump(host, true).expect("peer pump");
        if peer.coop_is_host() {
            break;
        }
    }
    assert!(peer.coop_is_host(), "the peer took over");
    assert_eq!(open_dialog(&peer), Some(first));
    let _ = peer.advance_while(TIMER_US + 1, 0, |_| false);
    for _ in 0..20 {
        if open_dialog(&peer) != Some(first) {
            break;
        }
        let _ = mesh.step_n(4);
        let host = peer.coop_is_host();
        peer.coop_pump(host, true).expect("peer pump");
    }
    assert_ne!(open_dialog(&peer), Some(first), "the timer answered it");
    // The second prompt has a timer of its own, which answers it too.
    let _ = peer.advance_while(TIMER_US + 1, 0, |_| false);
    for _ in 0..20 {
        if open_dialog(&peer).is_none() {
            break;
        }
        let _ = mesh.step_n(4);
        let host = peer.coop_is_host();
        peer.coop_pump(host, true).expect("peer pump");
    }
    assert_eq!(statuses(&peer, phone), [SECOND, SECOND]);
}

#[test]
fn an_answer_first_cancels_the_hosts_timer_and_leaves_none_for_the_next_dialog() {
    let (mesh, mut host, mut peer, phone) = co_op(true);
    let first = open_dialog(&host).expect("a dialog open");

    // 10 s into the first dialog's timer, the peer answers it.
    let _ = host.advance_while(10_000_000, 0, |_| false);
    peer.answer(phone, 0);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_some_and(|id| id != first) && open_dialog(h) == open_dialog(p)
    }));
    let second = open_dialog(&host).expect("asked again");

    // When the first dialog's timer would have run out, nothing is
    // answered: the second dialog's timer started when it opened.
    let _ = host.advance_while(30_000_001, 0, |_| false);
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert_eq!(open_dialog(&host), Some(second));
    assert_eq!(open_dialog(&peer), Some(second));
    assert_same_worlds(&host, &peer);

    // Its own 40 s run out, and it answers the second dialog alone.
    let _ = host.advance_while(10_000_001, 0, |_| false);
    assert!(pump_until(&mesh, &mut host, &mut peer, 20, |h, p| {
        open_dialog(h).is_none() && open_dialog(p).is_none()
    }));
    assert_eq!(statuses(&host, phone), [FIRST, SECOND]);
    assert_eq!(statuses(&peer, phone), [FIRST, SECOND]);
    assert_same_worlds(&host, &peer);

    // No timer is left over to answer anything later.
    assert!(!host.auto_answer_running());
    let _ = host.advance_while(TIMER_US + 1, 0, |_| false);
    for _ in 0..4 {
        pump(&mesh, &mut host, &mut peer);
    }
    assert_eq!(statuses(&host, phone), [FIRST, SECOND]);
    assert_same_worlds(&host, &peer);
}

/// The tile `[x >> 4, y >> 4, level]` of each part of `cursor`'s held
/// object, from its lead along its chain, as single-player's door cutaway
/// reads them (every part placed on an inner tile here).
fn held_tiles(game: &Game, cursor: &sims_vm::BuyCursor) -> Vec<Option<[i32; 3]>> {
    let world = game.lot().world();
    let last = i32::from(world.size) - 1;
    let lead = world.objects[&cursor.held]
        .multipart
        .as_ref()
        .and_then(|part| u16::try_from(part.parent).ok())
        .filter(|&parent| parent != 0)
        .unwrap_or(cursor.held);
    let mut tiles = Vec::new();
    let mut at = Some(lead);
    while let Some(id) = at {
        let [x, y, level] = world.objects[&id].position;
        assert!((1..last).contains(&(x >> 4)) && (1..last).contains(&(y >> 4)));
        tiles.push(Some([x >> 4, y >> 4, level]));
        at = world.next_parts.get(&id).copied();
    }
    tiles
}

/// The parts the co-op marker covers (`Game::coop_marker_part_tiles`)
/// are those single-player's held chain covers ([`held_tiles`], as the
/// door cutaway reads it) for the same placement: a new double bed
/// bought, and the bed moved by its second tile at each facing. The
/// marker is worked out from the world unchanged, before the single-player
/// cursor takes the bed up.
///
/// The open pack's bed sets no turn step (data word 23), so a new one
/// faces 0 whatever is asked (and a co-op `BuyObject` for another facing
/// is refused); the placed bed is given a turn step of 2 (save, patch,
/// restore) so that moving it turns it.
#[test]
fn the_co_op_marker_covers_the_parts_single_player_holds() {
    let mut game = open();
    game.lot_mut().set_move_objects(true);
    let size = i32::from(game.lot().world().size);
    let at = |tile: [i32; 2]| [tile[0] * 16 + 8, tile[1] * 16 + 8];
    let place = |tile: [i32; 2], level: i32| [tile[0] * 16 + 8, tile[1] * 16 + 8, level];
    let middle = [size / 2, size / 2];
    let level = 1;
    let facing_of = |game: &Game, id: u16| game.lot().world().objects[&id].data[1].rem_euclid(8);

    // A new bed.
    let world_before = game.lot().world().encode();
    let marker = game
        .coop_marker_part_tiles(BED, None, place(middle, level), 0)
        .expect("the marker's parts");
    assert_eq!(game.lot().world().encode(), world_before, "read only");
    assert_eq!(marker.len(), 2, "the bed's two tiles");
    let cursor = {
        let mut cursor = game
            .lot_mut()
            .buy_start(BED, level, 0)
            .expect("buy_start")
            .expect("a cursor");
        assert!(
            game.lot_mut()
                .buy_move(&mut cursor, at(middle), level)
                .expect("buy_move")
        );
        cursor
    };
    assert_eq!(facing_of(&game, cursor.held), 0);
    assert_eq!(held_tiles(&game, &cursor), marker, "a new bed");
    game.lot_mut().buy_commit(&cursor).expect("commit");

    // The bed moved by its second tile.
    let lead = cursor.held;
    let tile = *game
        .lot()
        .world()
        .next_parts
        .get(&lead)
        .expect("the bed's second tile");
    patch(&mut game, |world| {
        for id in [lead, tile] {
            world.objects.get_mut(&id).unwrap().data[23] = 2;
        }
    });
    let guid = game.lot().world().objects[&tile].guid;
    let to = [middle[0] - 3, middle[1] + 2];
    for facing in [0, 2, 4, 6] {
        let world_before = game.lot().world().encode();
        let marker = game
            .coop_marker_part_tiles(guid, Some(tile), place(to, level), facing)
            .expect("the marker's parts");
        assert_eq!(game.lot().world().encode(), world_before, "read only");
        assert_eq!(marker.len(), 2, "the bed's two tiles");
        let mut held = game
            .lot_mut()
            .buy_pick_up(tile)
            .expect("buy_pick_up")
            .expect("picked up");
        game.lot_mut()
            .buy_rotate(&mut held, facing)
            .expect("buy_rotate");
        assert_eq!(facing_of(&game, lead), facing, "turned");
        assert!(
            game.lot_mut()
                .buy_move(&mut held, at(to), level)
                .expect("buy_move")
        );
        assert_eq!(held_tiles(&game, &held), marker, "moved, facing {facing}");
        game.lot_mut().buy_snap_back(&held).expect("snap back");
    }
}

/// A tile whose chain names a lead that is gone (as a decoded lot can hold)
/// gives the co-op marker no parts, not a panic.
#[test]
fn the_co_op_marker_has_no_parts_for_a_tile_whose_lead_is_gone() {
    let mut game = open();
    game.lot_mut().set_move_objects(true);
    let size = i32::from(game.lot().world().size);
    let middle = [size / 2, size / 2];
    let level = 1;
    let mut cursor = game
        .lot_mut()
        .buy_start(BED, level, 0)
        .expect("buy_start")
        .expect("a cursor");
    assert!(
        game.lot_mut()
            .buy_move(&mut cursor, [middle[0] * 16 + 8, middle[1] * 16 + 8], level)
            .expect("buy_move")
    );
    game.lot_mut().buy_commit(&cursor).expect("commit");
    let lead = cursor.held;
    let tile = *game
        .lot()
        .world()
        .next_parts
        .get(&lead)
        .expect("the bed's second tile");
    let gone = (1..i16::MAX)
        .rev()
        .find(|&id| !game.lot().world().objects.contains_key(&(id as u16)))
        .unwrap();
    patch(&mut game, |world| {
        world
            .objects
            .get_mut(&tile)
            .unwrap()
            .multipart
            .as_mut()
            .unwrap()
            .parent = gone;
    });
    let guid = game.lot().world().objects[&tile].guid;
    let position = game.lot().world().objects[&tile].position;
    assert_eq!(
        game.coop_marker_part_tiles(guid, Some(tile), position, 0),
        None
    );
}
