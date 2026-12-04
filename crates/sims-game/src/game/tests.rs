//! The game tests and the fixtures they share.

use super::*;

use sims_vm::{Fault, Location, Trap};

mod buy_subcategory_selection;
mod camera_and_errors;
mod coop_build;
mod coop_disconnect;
mod coop_focus_failover;
mod coop_focus_pause;
mod coop_focus_resume;
mod coop_focus_teardown;
mod coop_resync;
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
mod speed_sounds;
mod text_field_sounds;
mod tutorial_and_portraits;
mod ui_sounds;
mod wall_sale;
mod wall_snap;
mod zoom_global;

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
