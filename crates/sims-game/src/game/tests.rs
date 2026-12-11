//! The game tests and the fixtures they share.

use super::*;

use sims_vm::{Fault, Location, Trap};

mod build_bypass;
mod buy_subcategory_selection;
mod camera_and_errors;
mod coop_build;
mod coop_disconnect;
mod coop_focus_failover;
mod coop_focus_pause;
mod coop_focus_resume;
mod coop_focus_teardown;
mod coop_resync;
mod coop_ui_sounds;
mod dialogs;
mod door_window_tool;
mod drag_and_hover;
mod drawn_terrain;
mod edits_and_catalog;
mod grab_offset;
mod host_191_followups;
mod hotkeys;
mod interface_pass;
mod language_and_next_sim;
mod lot_catalog_splice;
mod lot_character_keys;
#[cfg(unix)]
mod open_errors;
mod panel_presses;
mod pause_refresh;
mod pick_clickability;
mod picker_notice;
mod pie_keys;
mod pip;
mod queue_tooltips;
mod relationships_card;
mod relationships_centre;
mod relationships_regressions;
mod render_and_tier2;
mod roof_and_scroll_limits;
mod scroll_redraw;
mod speed_sounds;
mod text_field_sounds;
mod tutorial_and_portraits;
mod ui_sounds;
mod wall_sale;
mod wall_snap;
mod zoom_global;

/// The open pack in play mode, waiting for answers, at 800×600, before its
/// first tick.
#[track_caller]
fn open_pack_800x600() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

/// Changes the lot's world as `f` does, through a save and a restore of
/// the save with that world.
#[track_caller]
fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
    let saved = game.lot.save().expect("save");
    let mut world = saved.world().clone();
    f(&mut world);
    game.lot.restore(saved.with_world(world)).expect("restore");
}

/// Changes the lot's world as `f` does, through a save and a restore of
/// the save's bytes with the world's encoding spliced in. Returns what
/// `f` returns.
#[track_caller]
fn splice_world<R>(game: &mut Game, f: impl FnOnce(&mut sims_sim::World) -> R) -> R {
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    let out = f(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    out
}

/// The open pack as [`open_pack_800x600`] opens it, after its first tick,
/// drawn.
#[track_caller]
fn open_pack_drawn() -> Game {
    let mut game = open_pack_800x600();
    assert_eq!(game.run(1), 1);
    game.render();
    game
}

/// The interface sounds `game` played since the last call.
fn interface_sounds(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|sound| match sound {
            sims_vm::SoundEvent::Play { name, object } if object == crate::hud::INTERFACE => {
                Some(name)
            }
            _ => None,
        })
        .collect()
}

/// Starts `host` hosting on `mesh` with `options` and `peer` joining it
/// as `peer_name`, on two new nodes named `nodes` (the host's first), both
/// with `manifest`.
#[track_caller]
fn start_coop_pair(
    mesh: &sims_net::MemoryMesh,
    host: &mut Game,
    peer: &mut Game,
    [host_node, peer_node]: [&str; 2],
    manifest: sims_net::ManifestDigest,
    peer_name: &str,
    options: crate::coop::CoopStartOptions,
) {
    use sims_net::Transport as _;
    let host_tx = mesh.add_node(host_node);
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node(peer_node);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        manifest,
        options,
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        peer_name,
    )
    .expect("peer join");
}

fn find_two_pickable_objects(game: &mut Game) -> ((u16, [i32; 2]), (u16, [i32; 2])) {
    let mut found: Vec<(u16, [i32; 2])> = Vec::new();
    for y in (40..460).step_by(8) {
        for x in (40..760).step_by(8) {
            let pt = [x, y];
            if game.over_panel(pt) {
                continue;
            }
            let Some(id) = game.under(pt) else {
                continue;
            };
            if found.iter().any(|&(seen, _)| seen == id) {
                continue;
            }
            if game
                .lot
                .world()
                .objects
                .get(&id)
                .is_none_or(|o| o.person.is_some())
            {
                continue;
            }
            game.hover(pt);
            if game.pointed() == Some(id) {
                found.push((id, pt));
                if found.len() == 2 {
                    return (found[0], found[1]);
                }
            }
        }
    }
    panic!(
        "expected at least two interactive non-person objects on the open-pack lot, found {}",
        found.len()
    );
}

fn played(game: &mut Game, name: &str) -> bool {
    game.take_sounds()
        .iter()
        .any(|s| matches!(s, SoundEvent::Play { name: n, .. } if n == name))
}
