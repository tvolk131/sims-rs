//! Simulator global 2 is the camera zoom (`0x4a7b92` → signal `0xf9` →
//! `0x46d2e9`): 1 far, 2 medium, 3 near. Written when the zoom changes and,
//! forced, at every house load (`0x4a8610`); left at its loaded value in
//! co-op.

use super::*;
use sims_render::camera::Zoom;

fn zoom_global(game: &Game) -> i16 {
    game.lot.world().globals[2]
}

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

#[test]
fn a_house_load_writes_the_zoom_shown_even_when_it_is_unchanged() {
    let mut game = open_pack();
    // The house opens at the far zoom (`View::new`), and the load writes it.
    assert_eq!(game.view.camera.zoom, Zoom::Far);
    assert_eq!(zoom_global(&game), 1);

    // A save made at another zoom loads at the zoom shown: the load's call
    // is forced, so the saved value does not survive it.
    assert!(game.apply(Move::ZoomIn));
    assert_eq!(zoom_global(&game), 2);
    let saved = game.save().expect("save");
    assert_eq!(saved.world().globals[2], 2);
    assert!(game.apply(Move::ZoomIn));
    assert_eq!(game.view.camera.zoom, Zoom::Near);
    game.restore(saved).expect("restore");
    assert_eq!(game.view.camera.zoom, Zoom::Near);
    assert_eq!(zoom_global(&game), 3);

    // Forced: a load at the same zoom writes it again over any other value.
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.globals[2] = 9;
    game.restore(saved.with_world(world)).expect("restore");
    assert_eq!(zoom_global(&game), 3);
}

#[test]
fn each_zoom_that_changes_writes_the_new_zoom_and_no_other_move_does() {
    let mut game = open_pack();
    // A value no zoom gives shows which moves wrote the global.
    let sentinel = |game: &mut Game| game.lot.set_zoom_global(7);

    sentinel(&mut game);
    assert!(game.apply(Move::ZoomIn));
    assert_eq!(game.view.camera.zoom, Zoom::Medium);
    assert_eq!(zoom_global(&game), 2);
    assert!(game.apply(Move::ZoomIn));
    assert_eq!(zoom_global(&game), 3);

    // At the nearest zoom a zoom in changes nothing: `0x4a7b92`'s early
    // return, so no signal.
    sentinel(&mut game);
    assert!(!game.apply(Move::ZoomIn));
    assert_eq!(game.view.camera.zoom, Zoom::Near);
    assert_eq!(zoom_global(&game), 7);

    // Rotating, scrolling and changing floor do not touch the zoom.
    for command in [
        Move::Rotate(true),
        Move::Scroll([8, 4]),
        Move::Floor(2),
        Move::Floor(1),
    ] {
        game.apply(command);
        assert_eq!(zoom_global(&game), 7, "{command:?}");
    }

    assert!(game.apply(Move::ZoomOut));
    assert_eq!(game.view.camera.zoom, Zoom::Medium);
    assert_eq!(zoom_global(&game), 2);
    assert!(game.apply(Move::ZoomOut));
    assert_eq!(game.view.camera.zoom, Zoom::Far);
    assert_eq!(zoom_global(&game), 1);

    sentinel(&mut game);
    assert!(!game.apply(Move::ZoomOut));
    assert_eq!(zoom_global(&game), 7);
}

/// A host and a peer joined over memory, after `before` ran on each.
/// With `prime` off the host has not ticked, so the peer joins at tick zero
/// with no snapshot and runs the world it opened.
fn coop_pair(
    seed: u64,
    prime: bool,
    before: impl Fn(&mut Game, &mut Game),
) -> (Game, Game, sims_net::MemoryMesh, u32) {
    use sims_net::Transport;

    let mut host = open_pack();
    let mut peer = open_pack();
    before(&mut host, &mut peer);
    let mesh = sims_net::MemoryMesh::new(seed);
    let h_tx = mesh.add_node("mem://zoom-global-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("mem://zoom-global-peer");
    let manifest = sims_net::ManifestDigest([0x47; 32]);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: prime,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr,
        manifest,
        "Peer",
    )
    .expect("start peer");
    let mut snapshots = 0;
    for _ in 0..40 {
        snapshots += pump(&mesh, &mut host, &mut peer, prime);
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    assert!(host.coop.is_active() && peer.coop.is_active());
    (host, peer, mesh, snapshots)
}

/// One round of both pumps; the snapshots the peer restored.
fn pump(mesh: &sims_net::MemoryMesh, host: &mut Game, peer: &mut Game, tick: bool) -> u32 {
    let _ = mesh.step_n(4);
    let need_host_tick = tick && peer.coop.session().is_none_or(|s| s.players.len() < 2);
    host.coop_pump(need_host_tick, true).expect("host pump");
    let _ = mesh.step_n(4);
    peer.coop_pump(false, true)
        .expect("peer pump")
        .snapshots_restored
}

#[test]
fn in_co_op_a_local_zoom_leaves_the_shared_global_alone() {
    let (mut host, mut peer, mesh, _) = coop_pair(4407, true, |_, _| {});
    let loaded = zoom_global(&host);
    assert_eq!(loaded, 1);
    assert_eq!(zoom_global(&peer), loaded);

    // Each player zooms their own camera, the host in and the peer twice.
    assert!(host.apply(Move::ZoomIn));
    assert!(peer.apply(Move::ZoomIn));
    assert!(peer.apply(Move::ZoomIn));
    assert_eq!(host.view.camera.zoom, Zoom::Medium);
    assert_eq!(peer.view.camera.zoom, Zoom::Near);
    assert_eq!(zoom_global(&host), loaded);
    assert_eq!(zoom_global(&peer), loaded);
    for _ in 0..10 {
        pump(&mesh, &mut host, &mut peer, true);
    }
    assert_eq!(zoom_global(&host), loaded);
    assert_eq!(zoom_global(&peer), loaded);
    assert_eq!(host.lot.world().globals, peer.lot.world().globals);

    // Offline again, each lot's global follows its own camera.
    host.leave_coop();
    peer.leave_coop();
    assert!(!host.coop.is_active_or_starting() && !peer.coop.is_active_or_starting());
    assert_eq!(zoom_global(&host), 2);
    assert_eq!(zoom_global(&peer), 3);
}

#[test]
fn a_tick_zero_join_starts_both_worlds_at_the_opening_zoom() {
    // Both zoom before the session: the host to Near, the peer to Medium.
    let (mut host, mut peer, mesh, snapshots) = coop_pair(4408, false, |host, peer| {
        assert!(host.apply(Move::ZoomIn) && host.apply(Move::ZoomIn));
        assert!(peer.apply(Move::ZoomIn));
        assert_eq!((zoom_global(host), zoom_global(peer)), (3, 2));
    });
    // The peer attached its own world before any tick: no snapshot.
    assert_eq!(
        (host.lot.ticks(), peer.lot.ticks()),
        (0, 0),
        "a tick-zero join"
    );
    assert!(peer.lot.coop().is_some(), "the peer runs its own world");
    assert_eq!(snapshots, 0);
    // Neither camera's zoom: the value a freshly opened lot has.
    assert_eq!(zoom_global(&host), 1);
    assert_eq!(zoom_global(&peer), 1);
    let mut later = 0;
    for _ in 0..10 {
        later += pump(&mesh, &mut host, &mut peer, true);
    }
    assert!(host.lot.ticks() > 0, "the session ran");
    assert_eq!(later, 0, "the peer never took a snapshot");
    assert_eq!(host.lot.world().globals, peer.lot.world().globals);
    host.leave_coop();
    assert_eq!(zoom_global(&host), 3);
}

#[test]
fn a_start_refused_during_a_session_leaves_the_shared_global_alone() {
    use sims_net::Transport;

    let (mut host, mut peer, mesh, _) = coop_pair(4410, true, |_, _| {});
    // Say a script set the shared global to another value on both peers.
    host.lot.set_zoom_global(5);
    peer.lot.set_zoom_global(5);
    let tx = mesh.add_node("mem://zoom-global-second-host");
    let refused = host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(tx),
        sims_net::ManifestDigest([0x47; 32]),
        crate::coop::CoopStartOptions::default(),
    );
    assert!(refused.is_err(), "a session is already running");
    let tx = mesh.add_node("mem://zoom-global-second-peer");
    let addr = mesh
        .add_node("mem://zoom-global-elsewhere")
        .local_address()
        .clone();
    assert!(
        peer.coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(tx),
            addr,
            sims_net::ManifestDigest([0x47; 32]),
            "Peer",
        )
        .is_err()
    );
    assert!(host.coop.is_active() && peer.coop.is_active());
    assert_eq!((zoom_global(&host), zoom_global(&peer)), (5, 5));
}

#[test]
fn a_co_op_start_left_before_it_connects_gives_the_global_back_to_the_camera() {
    use sims_net::Transport;

    let mut game = open_pack();
    assert!(game.apply(Move::ZoomIn));
    assert_eq!(zoom_global(&game), 2);
    let mesh = sims_net::MemoryMesh::new(4409);
    let tx = mesh.add_node("mem://zoom-global-lonely-peer");
    // A join to a host that never answers: it stays starting.
    let absent = mesh.add_node("mem://zoom-global-absent");
    game.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(tx),
        absent.local_address().clone(),
        sims_net::ManifestDigest([0x47; 32]),
        "Peer",
    )
    .expect("start the join");
    assert!(game.coop.is_active_or_starting());
    assert_eq!(
        zoom_global(&game),
        1,
        "a session starts from the opening zoom"
    );
    // While it starts a zoom does not reach the global.
    assert!(game.apply(Move::ZoomIn));
    let _ = game.coop_pump(false, true);
    assert_eq!(zoom_global(&game), 1);
    game.leave_coop();
    assert!(!game.coop.is_active_or_starting());
    assert_eq!(zoom_global(&game), 3);
}
