//! End-to-end headless integration tests for the playable Neighborhood ↔
//! Family Bin ↔ Lot Save & Leave ↔ Evict/Bulldoze ↔ Streaming Mode Music loop.
//!
//! Requires `SIMS_INSTALL`; skipped cleanly when unset. Never mutates any
//! install file — all state persists inside a temporary REDB file.

use sims_audio::SoundEvent;
use sims_audio::music::MusicMode;
use sims_audio::player::RATE;
use sims_game::hud::DialogKey;
use sims_game::neighborhood::{NeighborhoodShell, ScreenKind};
use sims_game::sound::{self, Input, Mixer};
use sims_render::neighborhood::LotStatus;
use sims_ui::command::{Command, Mode, OptionsAction};
use sims_ui::neighborhood::{BarButton, BarLayout, NeighborhoodMode};
use sims_vm::boot::Frames;
use std::path::{Path, PathBuf};

mod bar_and_credits;
mod lot_loop;
mod magic_town;
mod move_in_and_evict;
mod saves_and_exports;

fn temp_redb(tag: &str) -> (PathBuf, PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("sims-game-nbhd-shell-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let redb = dir.join("saves.redb");
    (dir, redb)
}

fn find_lot_hit_point(shell: &NeighborhoodShell, lot_id: u16) -> Option<[i32; 2]> {
    let viewport = [800u32, 600u32];
    let lot = shell.map().lot(lot_id)?;
    let [left, top, right, bottom] = shell.map().lot_screen_rect(lot, viewport);
    let chrome_bottom = match shell.neighborhood_kind() {
        sims_render::neighborhood::NeighborhoodKind::Downtown
        | sims_render::neighborhood::NeighborhoodKind::Vacation
        | sims_render::neighborhood::NeighborhoodKind::StudioTown
        | sims_render::neighborhood::NeighborhoodKind::MagicTown => {
            let layout = sims_ui::travel::TravelLayout::compute(
                viewport[0],
                viewport[1],
                shell.travel_state(),
            );
            layout.bar_rect.height
        }
        _ => sims_ui::neighborhood::BAR_HEIGHT,
    };
    let y_start = top.max(chrome_bottom);
    for y in (y_start..bottom.min(600)).step_by(2) {
        for x in (left.max(0)..right.min(800)).step_by(2) {
            if shell.map().hit_test(viewport, [x, y]) == Some(lot_id) {
                return Some([x, y]);
            }
        }
    }
    None
}

fn find_bar_button_point(shell: &NeighborhoodShell, button: BarButton) -> [i32; 2] {
    let art = sims_ui::art::Art::default();
    let layout = BarLayout::compute(800, 600, shell.neighborhood_state(), &art);
    let rect = layout
        .button(button)
        .expect("button in 800x600 bar")
        .hit_rect;
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

fn find_game_command_point(game: &sims_game::Game, target: &Command) -> [i32; 2] {
    let item = game
        .panel()
        .iter()
        .find(|i| i.command.as_ref() == Some(target))
        .unwrap_or_else(|| panic!("HUD item {target:?} not found"));
    [
        item.rect.x + item.rect.width / 2,
        item.rect.y + item.rect.height / 2,
    ]
}
