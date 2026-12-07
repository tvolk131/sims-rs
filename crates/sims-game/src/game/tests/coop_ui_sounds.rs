//! L2 and L4 (the 1.91 sound audit, `#765`) under co-op: a pie pick
//! plays `UI_queued` when the lot takes it and `UI_error` (at most once
//! in 400 ms, `0x492a72`) when it refuses it, as offline
//! (`ui_sounds::a_refused_pick_errors_once_in_400_ms`). The lot decides
//! in the lockstep batch that runs the pick, so the sound waits for it,
//! and only the player who picked hears it.

use super::ui_sounds::{heard, later, names};
use super::*;
use crate::hud::{ERROR, QUEUED};

fn pump(mesh: &sims_net::MemoryMesh, host: &mut Game, peer: &mut Game) {
    let _ = mesh.step_n(4);
    host.coop_pump(true, true).expect("host pump");
    let _ = mesh.step_n(4);
    peer.coop_pump(false, true).expect("peer pump");
}

/// A host and a peer on the open pack's lot, both in Live Mode, every
/// sound so far heard.
fn live_pair(seed: u64) -> (sims_net::MemoryMesh, Game, Game) {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    let mesh = sims_net::MemoryMesh::new(seed);
    start_coop_pair(
        &mesh,
        &mut host,
        &mut peer,
        ["mem://pick-sound-host", "mem://pick-sound-peer"],
        sims_net::ManifestDigest([0x65; 32]),
        "Peer",
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    );
    for _ in 0..40 {
        pump(&mesh, &mut host, &mut peer);
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    // Each player selects a resident of their own, a lockstep command.
    let residents = host.hud.resident_object_ids(host.lot.world());
    assert!(residents.len() >= 2, "{residents:?}");
    for (game, sim) in [(&mut host, residents[0]), (&mut peer, residents[1])] {
        game.coop_submit_command(NetCommand::SelectPerson { sim_id: Some(sim) })
            .expect("select");
    }
    settle(&mesh, &mut host, &mut peer);
    assert_eq!(host.local_selected_sim(), Some(residents[0]));
    assert_eq!(peer.local_selected_sim(), Some(residents[1]));
    assert_eq!(host.mode(), Mode::Live);
    assert_eq!(peer.mode(), Mode::Live);
    let _ = heard(&mut host);
    let _ = heard(&mut peer);
    (mesh, host, peer)
}

/// The interface sounds `game` heard that are L2 or L4.
fn picks_heard(game: &mut Game) -> Vec<String> {
    heard(game)
        .into_iter()
        .filter(|s| s == QUEUED || s == ERROR)
        .collect()
}

/// Pumps the pair a dozen times: enough for a command either sends to
/// run on both.
fn settle(mesh: &sims_net::MemoryMesh, host: &mut Game, peer: &mut Game) {
    for _ in 0..12 {
        pump(mesh, host, peer);
    }
}

/// Both lots are the same bytes.
fn agree(host: &Game, peer: &Game) {
    assert_eq!(host.lot.ticks(), peer.lot.ticks());
    assert!(host.lot.world().encode() == peer.lot.world().encode());
    assert_eq!(host.lot.coop_world_hash(), peer.lot.coop_world_hash());
}

/// An object of `game`'s lot and an entry its co-op pie offers the
/// selected Sim there.
fn offered(game: &Game) -> (u16, u16, menu::Entry) {
    let person = game.local_selected_sim().expect("a selected Sim");
    let player = game.coop.local_player_id().expect("a player");
    let mut objects: Vec<u16> = game.lot.world().objects.keys().copied().collect();
    objects.sort_unstable();
    objects
        .into_iter()
        .find_map(|object| {
            let listing = menu::coop_entries(&game.lot, &game.assets, player, object).ok()?;
            let entry = listing.entries.into_iter().find(|e| e.action.is_some())?;
            Some((person, object, entry))
        })
        .expect("an entry the simulation offers")
}

/// L2: a pick the lot takes plays `UI_queued` for the player who picked,
/// once the batch runs it, and for nobody else, both ways round.
#[test]
fn a_coop_pick_taken_queues_only_for_its_player() {
    let (mesh, mut host, mut peer) = live_pair(7651);
    for host_picks in [true, false] {
        let picker = if host_picks { &mut host } else { &mut peer };
        let (person, object, entry) = offered(picker);
        picker.order(person, object, &entry);
        assert!(
            picker
                .note
                .as_deref()
                .is_some_and(|n| n.starts_with("Sent")),
            "{:?}",
            picker.note
        );
        assert_eq!(picks_heard(picker), Vec::<String>::new(), "sent, not run");
        settle(&mesh, &mut host, &mut peer);
        let (picker, other) = if host_picks {
            (&mut host, &mut peer)
        } else {
            (&mut peer, &mut host)
        };
        assert_eq!(
            picks_heard(picker),
            names(&[QUEUED]),
            "host picked: {host_picks}"
        );
        assert_eq!(
            picks_heard(other),
            Vec::<String>::new(),
            "the other player (host picked: {host_picks})"
        );
    }
    agree(&host, &peer);
}

/// L4: a pick every peer refuses plays `UI_error` for the player who
/// picked, at most once in 400 ms of its interface clock, and never for
/// anyone else.
#[test]
fn a_coop_pick_refused_errors_only_for_its_player_once_in_400_ms() {
    let (mesh, mut host, mut peer) = live_pair(7652);
    let person = peer.local_selected_sim().expect("a selected Sim");
    let nothing = menu::Entry {
        menu: 9_999,
        label: "Nothing".into(),
        action: None,
    };
    let refuse = |host: &mut Game, peer: &mut Game, ms: u64| {
        later(peer, ms);
        peer.order(person, 13, &nothing);
        assert_eq!(picks_heard(peer), Vec::<String>::new(), "sent, not run");
        settle(&mesh, host, peer);
        assert!(
            peer.note.as_deref().is_some_and(|n| n.contains("refused")),
            "{:?}",
            peer.note
        );
        peer.note = None;
        assert_eq!(picks_heard(host), Vec::<String>::new(), "the host");
        picks_heard(peer)
    };
    assert_eq!(refuse(&mut host, &mut peer, 1_000), names(&[ERROR]));
    assert_eq!(
        refuse(&mut host, &mut peer, 400),
        Vec::<String>::new(),
        "400 ms on"
    );
    assert_eq!(
        refuse(&mut host, &mut peer, 1),
        names(&[ERROR]),
        "401 ms on"
    );
    assert_eq!(
        refuse(&mut host, &mut peer, 0),
        Vec::<String>::new(),
        "at once"
    );
    agree(&host, &peer);
}

/// L4: a pick the player's full command queue never sends (for a guest,
/// the host's ingress as far as it can see) is refused at once, for that
/// player alone, and nothing sounds when the queue drains, both ways round.
#[test]
fn a_coop_pick_never_sent_errors_at_once_for_its_player() {
    let (mesh, mut host, mut peer) = live_pair(7653);
    for host_picks in [true, false] {
        let picker = if host_picks { &mut host } else { &mut peer };
        let (person, object, entry) = offered(picker);
        later(picker, 1_000);
        let room = picker.coop.local_command_queue_headroom();
        assert!(room > 0, "host picks: {host_picks}");
        for _ in 0..room {
            picker
                .coop_submit_command(NetCommand::SelectPerson {
                    sim_id: Some(person),
                })
                .expect("a slot");
        }
        picker.order(person, object, &entry);
        assert!(
            picker
                .note
                .as_deref()
                .is_some_and(|n| n.contains("was not sent")),
            "host picks: {host_picks}: {:?}",
            picker.note
        );
        assert_eq!(
            picks_heard(picker),
            names(&[ERROR]),
            "at once (host picks: {host_picks})"
        );
        settle(&mesh, &mut host, &mut peer);
        settle(&mesh, &mut host, &mut peer);
        let (picker, other) = if host_picks {
            (&mut host, &mut peer)
        } else {
            (&mut peer, &mut host)
        };
        assert_eq!(picks_heard(picker), Vec::<String>::new(), "drained");
        assert_eq!(picks_heard(other), Vec::<String>::new(), "the other");
        picker.note = None;
    }
    agree(&host, &peer);
}

/// L4: a pick the lot takes no more of, its Sim's queue full
/// (`QueuedInteraction { uid: None }`, not a refusal), errors for the
/// player who picked after the picks it took queued.
#[test]
fn a_coop_pick_on_a_full_queue_errors_only_for_its_player() {
    let (mesh, mut host, mut peer) = live_pair(7654);
    let mut heard_by_peer = Vec::new();
    for _ in 0..24 {
        let (person, object, entry) = offered(&peer);
        later(&mut peer, 1_000);
        peer.order(person, object, &entry);
        settle(&mesh, &mut host, &mut peer);
        assert!(
            !peer.note.as_deref().is_some_and(|n| n.starts_with("Co-op")),
            "the lot takes or ignores it, refusing nothing: {:?}",
            peer.note
        );
        assert_eq!(picks_heard(&mut host), Vec::<String>::new(), "the host");
        let heard = picks_heard(&mut peer);
        assert_eq!(heard.len(), 1, "{heard:?}");
        let full = heard[0] == ERROR;
        heard_by_peer.extend(heard);
        if full {
            break;
        }
    }
    let queued = heard_by_peer.iter().filter(|s| *s == QUEUED).count();
    assert!(queued > 0, "{heard_by_peer:?}");
    assert_eq!(
        heard_by_peer.last().map(String::as_str),
        Some(ERROR),
        "{heard_by_peer:?}"
    );
    agree(&host, &peer);
}
