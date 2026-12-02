//! The Goths' house played headless: it boots, ticks, draws its people
//! over the lot and the panel over both. Needs `SIMS_INSTALL`; skipped
//! when it is unset. Nothing from the game is kept.

use crate::common::goth_options as options;
use sims_game::game::goth_house;
use sims_game::people::People;
use sims_game::pick;
use sims_game::view::View;
use sims_game::{Game, Options};
use sims_render::{Canvas, open_house};
use sims_ui::frame::Rect;
use sims_ui::household::Snapshot;
use sims_ui::hud::Kind;
use sims_ui::queue::Picture;
use sims_vm::SoundEvent;
use sims_vm::boot::{Frames, Lot};
use std::path::PathBuf;

mod build_mode;
mod buy_hand_tool;
mod buy_mode;
mod buy_selling;
mod control_panel;
mod drawing;
mod more_replays;
mod orders;
mod panels;
mod play;
mod pointer;
mod replays;

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping the Goth house tests");
            None
        }
    }
}

/// What the panel shows of the lot, as text, and the selected Sim's
/// hunger meter, which must be what the world holds.
/// Clicks each object on the lot until one opens a pie with Have A Snack
/// (the fridge), and leaves that pie open. Returns the object clicked,
/// where Have A Snack is, and its menu number.
fn snack_pie(game: &mut Game) -> (u16, [i32; 2], u32) {
    let points: Vec<([i32; 2], u16)> = (0..600)
        .step_by(6)
        .flat_map(|y| (0..800).step_by(6).map(move |x| [x, y]))
        .filter(|&p| !game.over_panel(p))
        .filter_map(|p| game.under(p).map(|id| (p, id)))
        .collect();
    let mut tried = std::collections::BTreeSet::new();
    for (point, id) in points {
        if !tried.insert(id) {
            continue;
        }
        game.hover(point);
        game.press(point);
        game.release(point);
        // The pie is laid out when it is drawn.
        game.render();
        let snack = game.menu().and_then(|menu| {
            assert!(!menu.labels().is_empty(), "object {id}'s pie shows nothing");
            let at = menu
                .labels()
                .into_iter()
                .find(|(text, _)| *text == "Have A Snack")
                .map(|(_, r)| [r.x + r.width / 2, r.y + r.height / 2])?;
            let entry = menu.entries.iter().find(|e| e.label == "Have A Snack")?;
            Some((at, entry.menu))
        });
        if let Some((at, number)) = snack {
            return (id, at, number);
        }
        game.close_menu();
    }
    panic!("no pie offers Have A Snack");
}

/// Moves the pointer straight onto `object` where the frame shows it
/// (listing its pie), presses it, and presses `label` on the pie.
fn order(game: &mut Game, object: u16, label: &str) {
    let at = (0..600)
        .step_by(4)
        .flat_map(|y| (0..800).step_by(4).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(object))
        .unwrap_or_else(|| panic!("object {object} is not on screen"));
    game.hover(at);
    game.press(at);
    game.release(at);
    game.render();
    let entry = {
        let menu = game
            .menu()
            .unwrap_or_else(|| panic!("object {object}'s pie"));
        let (_, r) = menu
            .labels()
            .into_iter()
            .find(|(text, _)| *text == label)
            .unwrap_or_else(|| panic!("{label} on object {object}'s pie"));
        [r.x + r.width / 2, r.y + r.height / 2]
    };
    game.press(entry);
    game.release(entry);
    assert!(game.menu().is_none());
    game.render();
}

/// Where a point of track 2's recordings of the Goth house is in the
/// window at 800 by 600: the original's view shows the lot 97 pixels
/// left of and 46 above ours (the screenshots correlate to the pixel,
/// people too; see docs/decisions/). The panel is not moved.
fn recorded([x, y]: [i32; 2]) -> [i32; 2] {
    [x + 97, y + 46]
}

/// The middle of `label` on the open pie menu.
fn pie_entry(game: &Game, label: &str) -> [i32; 2] {
    let menu = game.menu().expect("a pie menu is open");
    let (_, r) = menu
        .labels()
        .into_iter()
        .find(|(text, _)| *text == label)
        .unwrap_or_else(|| panic!("{label} on the pie"));
    [r.x + r.width / 2, r.y + r.height / 2]
}

/// Runs the lot to `tick`, drawing the house view after the updates
/// `frames` draws a frame after, as the original draws its view: the
/// pointer then picks from the frame the original's picked from (the
/// window draws more often). The lot must not be past `tick` already.
fn run_to(game: &mut Game, frames: &Frames, tick: u32) {
    assert!(game.lot().ticks() <= tick, "already past {tick}");
    while game.lot().ticks() < tick {
        assert_eq!(game.run(1), 1, "{:?}", game.stopped());
        if frames.after(game.lot().ticks()) {
            game.render();
        }
    }
}

/// A person's Room motive (13), as bits.
fn room(game: &Game, id: u16) -> u32 {
    game.lot().world().objects[&id]
        .person
        .as_ref()
        .unwrap()
        .motives[13]
        .to_bits()
}

/// (uid, target, routine, table index, priority, flags) of an action.
fn action(a: &sims_formats::saved_objects::Interaction) -> (i32, i16, u16, i32, i32, u32) {
    (
        a.uid,
        a.target,
        a.action,
        a.table_index,
        a.priority,
        a.flags,
    )
}
