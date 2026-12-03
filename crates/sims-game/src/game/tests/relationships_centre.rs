//! A right press on a Relationships card centres the view on its person
//! when that person is on the lot (`0x528bbf` -> `0x4e9608`, `0x434ced(1)`).

use super::*;

/// The open pack with its selected Sim knowing one other Sim on the lot
/// and one neighbor off it, shown on the Relationships panel. Returns the
/// game, the selected Sim, the other Sim on the lot, and the off-lot
/// neighbor's (synthetic) GUID.
fn relationships_shown() -> (Game, u16, u16, u32) {
    let mut game = open_pack_game();
    let (first, second, off_lot_guid) = show_relationships(&mut game);
    (game, first, second, off_lot_guid)
}

fn open_pack_game() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game
}

/// Makes the selected Sim know one other Sim on the lot and one neighbor
/// off it, and shows them on the Relationships panel. Returns the selected
/// Sim, the other Sim on the lot, and the off-lot neighbor's (synthetic)
/// GUID.
fn show_relationships(game: &mut Game) -> (u16, u16, u32) {
    use sims_sim::neighbors::{Neighbor, Row};
    use sims_ui::command::{Panel as UiPanel, Relations};

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second on-lot Sim");
    let first_guid = game.lot.world().objects[&first].guid;
    let second_guid = game.lot.world().objects[&second].guid;
    // A synthetic GUID, never an original one.
    let off_lot_guid: u32 = 0x7F00_8101;

    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();

    let mut next_id = world
        .neighbors
        .slots
        .iter()
        .flatten()
        .map(|n| n.id)
        .max()
        .unwrap_or(0)
        + 1;
    let mut neighbor = |world: &mut sims_sim::World, guid: u32| -> i16 {
        if let Some(n) = world.neighbors.first_of(guid) {
            return n.id;
        }
        let id = next_id;
        next_id += 1;
        let mut data = vec![0i16; 88];
        data[32] = 1;
        data[61] = 1;
        world.neighbors.slots.push(Some(Neighbor {
            id,
            guid,
            revision: 1,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
        id
    };
    let first_nid = neighbor(&mut world, first_guid);
    let second_nid = neighbor(&mut world, second_guid);
    let off_lot_nid = neighbor(&mut world, off_lot_guid);
    let set_rel = |world: &mut sims_sim::World, from: i16, to: i16, values: Vec<i32>| {
        let n = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == from)
            .expect("from neighbor");
        n.relationships.retain(|r| r.target != i32::from(to));
        n.relationships.push(Row {
            target: i32::from(to),
            values,
        });
    };
    set_rel(&mut world, first_nid, second_nid, vec![90, 0, 80, 0]);
    set_rel(&mut world, first_nid, off_lot_nid, vec![50, 0, 40, 0]);

    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    {
        let known = game.hud.known_mut();
        for guid in [first_guid, second_guid, off_lot_guid] {
            known.characters.insert(guid);
            if !known.portraits.contains(&guid) {
                known.portraits.push(guid);
            }
        }
    }
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Relationships);
    game.hud.controls.relations = Relations::Everyone;
    game.render();
    (first, second, off_lot_guid)
}

/// The middle of the laid-out card showing `guid`.
fn card_of(game: &Game, guid: u32) -> [i32; 2] {
    use sims_ui::hud::Kind;
    let rect = game
        .panel()
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Relation { relation, .. } if relation.guid == guid => Some(i.rect),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no card for {guid:#x}"));
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

#[test]
fn a_right_press_on_an_on_lot_card_centres_the_view_and_an_off_lot_one_does_nothing() {
    let (mut game, first, second, off_lot_guid) = relationships_shown();
    let second_guid = game.lot.world().objects[&second].guid;
    let on_lot = card_of(&game, second_guid);
    let off_lot = card_of(&game, off_lot_guid);

    // Start following the selected Sim, centred on them.
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(first));
    game.centre_on(first);
    game.render();
    let start = game.view.camera.origin;
    game.take_sounds();

    // A press on empty lot is not the card's: the host drags the camera.
    assert!(game.right_press([400, 100]).is_none());

    // The off-lot neighbor's card takes the press and does nothing
    // (`0x4e9608` finds no one).
    let out = game.right_press(off_lot).expect("the card takes the press");
    assert!(!out.redraw);
    assert_eq!(game.view.camera.origin, start);
    assert!(!game.camera_panning());

    // The on-lot Sim's card centres on them: the same view a centring on
    // them gives, the follow of the first Sim kept (no 0x51ea7a), no
    // sound, no balloon.
    let out = game.right_press(on_lot).expect("the card takes the press");
    assert!(out.redraw);
    let centred = game.view.camera.origin;
    let level = game.view.camera.level;
    assert_ne!(centred, start, "the two Sims stand apart");
    game.centre_on(second);
    assert_eq!(game.view.camera.origin, centred);
    assert_eq!(game.view.camera.level, level);
    assert_eq!(game.followed(), Some(first));
    assert!(game.take_sounds().is_empty());
    assert_eq!(game.hud.controls.help, None);

    // With the glide on, the view slides there (`0x434ced(1)`).
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None);
    game.set_smooth_camera_pan(true);
    game.centre_on(first);
    game.render();
    assert!(game.right_press(on_lot).is_some());
    assert!(game.camera_panning(), "a right press glides");
}

#[test]
fn a_right_press_on_a_card_is_refused_when_the_card_is_not_live() {
    let (mut game, first, second, _) = relationships_shown();
    let on_lot = card_of(&game, game.lot.world().objects[&second].guid);
    game.centre_on(first);
    game.render();
    let start = game.view.camera.origin;

    // A strip collapsed since the card was laid out shows no card: the
    // press is still the panel's, as a left press there is, and does
    // nothing (no drag, no move).
    let swallowed = |outcome: Option<Outcome>| outcome.is_some_and(|o| !o.redraw);
    game.hud.controls.expanded = false;
    assert!(swallowed(game.right_press(on_lot)));
    game.hud.controls.expanded = true;

    // Another panel opened since then shows no card either.
    game.hud.controls.panel = Some(sims_ui::command::Panel::Needs);
    assert!(swallowed(game.right_press(on_lot)));
    game.hud.controls.panel = Some(sims_ui::command::Panel::Relationships);

    // A shell window in front (the save manager, say) takes every press.
    game.set_shell_modal(true);
    assert!(game.right_press(on_lot).is_none());
    game.set_shell_modal(false);

    // So does the cheat console, as it does the camera drag.
    assert!(game.toggle_cheat_console());
    assert!(game.right_press(on_lot).is_none());
    assert!(!game.toggle_cheat_console());

    assert_eq!(game.view.camera.origin, start);
    // Live again, the card takes the press.
    assert!(game.right_press(on_lot).is_some());
    assert_ne!(game.view.camera.origin, start);
}

#[test]
fn a_right_press_on_a_card_in_co_op_moves_only_the_local_view() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let mut host = open_pack_game();
    let mut peer = open_pack_game();
    let (first, second, _) = show_relationships(&mut host);
    show_relationships(&mut peer);

    let mesh = MemoryMesh::new(31);
    let host_tx = mesh.add_node("mem://host-centre");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-centre");
    let manifest = ManifestDigest([0x3D; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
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
    // `coop_active` is true from the peer's first connecting step, so wait
    // until both sessions list both players: the peer has joined.
    let joined = |game: &Game| game.coop.session().is_some_and(|s| s.players.len() == 2);
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let need_host_tick = !joined(&peer);
        host.coop_pump(need_host_tick, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if joined(&host) && joined(&peer) {
            break;
        }
    }
    assert!(joined(&host) && joined(&peer), "the peer joins");

    host.hud.controls.expanded = true;
    host.render();
    let on_lot = card_of(&host, host.lot.world().objects[&second].guid);
    host.centre_on(first);
    let start = host.view.camera.origin;
    let peer_view = peer.view.camera;
    let headroom = host.coop.local_command_queue_headroom();
    assert!(headroom > 0, "the host can queue commands");

    host.set_smooth_camera_pan(true);
    let out = host.right_press(on_lot).expect("the card takes the press");
    assert!(out.redraw);
    // With the glide on, the view slides (`0x434ced(1)`).
    assert!(host.camera_panning(), "the host's view starts to slide");
    assert_eq!(host.view.camera.origin, start);
    // Nothing is queued for the session, and the peer's view stays.
    assert_eq!(host.coop.local_command_queue_headroom(), headroom);
    for _ in 0..4 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(peer.view.camera, peer_view);
}
