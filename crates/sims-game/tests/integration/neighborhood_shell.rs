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

#[test]
fn end_to_end_neighborhood_lot_save_move_in_evict_bulldoze_loop() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping neighborhood shell integration test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("e2e");

    // 1. Open Neighborhood Shell on slot 1 (imports UserData into REDB).
    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    assert_eq!(shell.neighborhood_slot(), 1);
    assert_eq!(shell.neighborhood_id(), "UserData");

    // Initial audio queue sets volumes and Neighborhood mode music.
    let initial_audio = shell.take_audio_inputs();
    assert!(initial_audio.contains(&Input::MusicMode(MusicMode::Neighborhood)));

    // Render Neighborhood map and verify non-blank output.
    shell.resize([800, 600]);
    shell.render();
    assert!(shell.canvas().color.iter().any(|&px| px != 0));

    // 2. Hover Goth lot (House 5) and verify debounced StreetNames.iff address & popup metadata.
    let goth_pt = find_lot_hit_point(&shell, 5).expect("Goth lot 5 is hit-testable on map");
    assert!(shell.hover(goth_pt));
    assert_eq!(shell.hovered_lot_id(), Some(5));
    assert!(
        shell.neighborhood_state().hovered_lot.is_none(),
        "hover card must wait for the steady-hover debounce delay before popping"
    );
    assert!(shell.tick_shell(sims_game::neighborhood::HOVER_CARD_DELAY_US));
    let hovered = shell
        .neighborhood_state()
        .hovered_lot
        .as_ref()
        .expect("hovered lot popup populated after steady hover");
    assert_eq!(hovered.lot_number, 5);
    assert!(
        hovered
            .address
            .as_deref()
            .is_some_and(|a| a.starts_with("5 ")),
        "expected StreetNames.iff address for lot 5, got {:?}",
        hovered.address
    );
    let goth_occ = hovered.occupant.as_ref().expect("Goth lot is occupied");
    assert!(!goth_occ.family_name.is_empty());
    assert!(
        !goth_occ.portraits.is_empty(),
        "Goth hover popup should include occupant portraits"
    );
    shell.render();

    // 3. Click Goth lot to enter live Game via sims_vm::lifecycle::enter_lot.
    let before_revision = shell.stored_neighborhood().revision;
    shell.press(goth_pt);
    shell.release(goth_pt);
    assert_eq!(shell.screen(), ScreenKind::Lot);
    assert_eq!(shell.active_lot_house(), Some(5));
    {
        let game = shell.game_mut().expect("lot is open");
        assert_eq!(game.lot().lot_id(), 5);
        assert_eq!(game.mode(), Mode::Live);
        let ran = game.run(30);
        assert_eq!(ran, 30);
        assert!(game.dirty(), "ticking the lot marks it dirty");
    }

    // 4. Open Options -> Neighborhood confirmation dialog (Save / Don't Save / Cancel).
    let nbhd_btn = {
        let game = shell.game_mut().expect("lot open");
        game.set_mode(Mode::Options);
        game.render();
        find_game_command_point(game, &Command::OptionsAction(OptionsAction::Neighborhood))
    };
    shell.press(nbhd_btn);
    shell.release(nbhd_btn);
    assert!(
        shell.has_dialog(),
        "dirty lot opens Neighborhood save dialog"
    );

    // Cancel (Escape) keeps the player on the lot.
    shell.key_dialog(DialogKey::Escape);
    assert!(!shell.has_dialog());
    assert_eq!(shell.screen(), ScreenKind::Lot);

    // Trigger Options -> Neighborhood again and accept Yes (Save & Return).
    shell.press(nbhd_btn);
    shell.release(nbhd_btn);
    assert!(shell.has_dialog());
    shell.key_dialog(DialogKey::Enter);
    assert_eq!(
        shell.screen(),
        ScreenKind::Neighborhood,
        "Yes saves and returns cleanly to Neighborhood"
    );
    assert!(
        shell.stored_neighborhood().revision > before_revision,
        "REDB neighborhood revision should advance after Save & Leave"
    );
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", 5)
            .expect("query saved lot")
            .is_some(),
        "House 5 saved lot blob should be persisted in REDB"
    );
    let return_audio = shell.take_audio_inputs();
    assert!(return_audio.contains(&Input::Events(vec![SoundEvent::StopAll])));
    assert!(return_audio.contains(&Input::MusicMode(MusicMode::Neighborhood)));

    // 5. Switch neighborhood 1 -> 2 -> 1 using top-bar switcher buttons.
    let next_btn = find_bar_button_point(&shell, BarButton::NextNeighborhood);
    shell.press(next_btn);
    shell.release(next_btn);
    assert_eq!(shell.neighborhood_slot(), 2);
    assert_eq!(shell.neighborhood_id(), "UserData2");
    assert!(
        shell
            .store()
            .list_neighborhoods()
            .expect("list neighborhoods")
            .contains(&"UserData2".to_owned())
    );
    let prev_btn = find_bar_button_point(&shell, BarButton::PreviousNeighborhood);
    shell.press(prev_btn);
    shell.release(prev_btn);
    assert_eq!(shell.neighborhood_slot(), 1);
    assert_eq!(shell.neighborhood_id(), "UserData");

    // 6. Open Family Bin, pick a bin household, enter Move-In mode, and move onto an affordable vacant residential lot.
    let bin_btn = find_bar_button_point(&shell, BarButton::SelectFamily);
    shell.press(bin_btn);
    shell.release(bin_btn);
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    assert!(
        shell
            .take_audio_inputs()
            .contains(&Input::MusicMode(MusicMode::FamilyBin))
    );
    shell.render();
    assert!(
        !shell.family_bin_entries().is_empty(),
        "UserData should have Family Bin households"
    );
    let chosen = shell.family_bin_entries()[0].clone();
    let chosen_id = chosen.id as u16;
    assert!(!chosen.name.is_empty());
    assert!(chosen.funds > 0);

    // Find an affordable vacant residential lot on the map.
    shell
        .start_move_in(chosen_id)
        .expect("start Move-In placement mode");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    assert!(matches!(
        shell.neighborhood_state().mode,
        NeighborhoodMode::MoveIn { .. }
    ));

    let target_lot = shell
        .map()
        .lots
        .iter()
        .find(|lot| {
            lot.status == LotStatus::Vacant
                && shell
                    .stored_neighborhood()
                    .is_residential(u32::from(lot.id))
                && sims_vm::lifecycle::lot_price(
                    shell.store(),
                    "UserData",
                    u32::from(lot.id),
                    sims_sim::neighborhood_store::DEFAULT_ARCH_VALUE_MULTIPLIER,
                )
                .is_ok_and(|price| price <= chosen.funds)
                && find_lot_hit_point(&shell, lot.id).is_some()
        })
        .expect("an affordable vacant residential lot exists")
        .id;

    let target_pt = find_lot_hit_point(&shell, target_lot).expect("target lot hit point");
    shell.press(target_pt);
    shell.release(target_pt);
    assert!(
        shell.has_dialog(),
        "Move-In should open confirmation dialog"
    );

    // Confirm Move-In (Yes) -> moves household onto lot in REDB and enters the lot!
    shell.key_dialog(DialogKey::Enter);
    assert_eq!(shell.screen(), ScreenKind::Lot);
    assert_eq!(shell.active_lot_house(), Some(u32::from(target_lot)));
    {
        let stored_after = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (occ_id, occ_fam) = stored_after
            .family_in(u32::from(target_lot))
            .expect("moved-in family occupies target lot");
        assert_eq!(occ_id, chosen_id);
        assert!(
            occ_fam.budget < chosen.funds,
            "lot price deducted from budget"
        );
    }

    // Leave the newly moved-in lot back to Neighborhood (saving it).
    shell
        .leave_lot(true)
        .expect("leave newly moved-in lot with save");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    assert!(
        !shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(chosen_id)),
        "moved-in family should no longer appear in Family Bin"
    );

    // 7. Evict the household back to Family Bin via Bulldoze tool + confirmation dialog.
    let bdoze_btn = find_bar_button_point(&shell, BarButton::Bulldoze);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    let target_pt = find_lot_hit_point(&shell, target_lot).expect("target lot hit point");
    shell.press(target_pt);
    shell.release(target_pt);
    assert!(
        shell.has_dialog(),
        "clicking occupied lot in Bulldoze opens Evict confirmation"
    );
    shell.key_dialog(DialogKey::Enter);
    // On built residential lots, 1.91 chains Evict -> `STR# 131[0..1]`
    // (`0x5589bc..0x5589e1`). Answering No (Escape) evicts the household while
    // leaving the house standing so Step 8 can bulldoze it separately.
    if shell.has_dialog() {
        shell.key_dialog(DialogKey::Escape);
    }
    assert!(!shell.has_dialog());
    assert!(
        shell
            .stored_neighborhood()
            .family_in(u32::from(target_lot))
            .is_none(),
        "lot should be vacant after Evict"
    );
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(chosen_id)),
        "evicted household should return immediately to Family Bin"
    );
    assert_eq!(
        shell.map().lot(target_lot).unwrap().status,
        LotStatus::Vacant
    );

    // 8. Bulldoze a built vacant house (e.g. House 2 if built, else target_lot if built).
    let built_vacant = [target_lot, 2, 3, 4]
        .into_iter()
        .find(|&id| {
            shell
                .map()
                .lot(id)
                .is_some_and(|l| l.status == LotStatus::Vacant)
                && find_lot_hit_point(&shell, id).is_some()
        })
        .expect("a vacant lot exists for bulldoze check");
    let bdoze_report = shell
        .execute_bulldoze(u32::from(built_vacant))
        .expect("bulldoze vacant lot succeeds");
    assert_eq!(bdoze_report.house, u32::from(built_vacant));
    assert_eq!(bdoze_report.evicted_family, None);
    shell.render();

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn streaming_mode_music_and_volume_slider_wire_through_mixer_and_feed() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping mode music integration test");
        return;
    };
    let install = Path::new(&root);
    let mut mixer = Mixer::open(install).expect("Mixer opens");

    // Starts silent with MusicMode::None.
    assert_eq!(mixer.music_mode(), MusicMode::None);
    assert!(!mixer.music_playing());
    assert!(mixer.render(512).iter().all(|&s| s == 0));

    // Neighborhood music streams non-zero stereo audio (2 s clears ~1 s MP3 lead-in).
    mixer.input(Input::MusicMode(MusicMode::Neighborhood));
    assert_eq!(mixer.music_mode(), MusicMode::Neighborhood);
    assert!(mixer.music_playing());
    let pcm = mixer.render(2 * RATE as usize);
    assert!(
        pcm.iter().any(|&s| s.unsigned_abs() > 64),
        "Neighborhood mode music should stream audible PCM"
    );

    // Music volume slider step 0 (kind 38) silences music immediately; non-zero restores it.
    mixer.input(Input::MusicVolume(0));
    assert_eq!(mixer.volume_steps()[1], 0);
    assert!(
        mixer.render(1024).iter().all(|&s| s == 0),
        "MusicVolume(0) should mute mode music output"
    );
    mixer.input(Input::MusicVolume(8));
    assert_eq!(mixer.volume_steps()[1], 8);

    // Switching to Buy and Build updates active station; Buy -> Live stops immediately.
    mixer.input(Input::MusicMode(MusicMode::Buy));
    assert_eq!(mixer.music_mode(), MusicMode::Buy);
    assert!(mixer.music_playing());
    mixer.input(Input::MusicMode(MusicMode::Build));
    assert_eq!(mixer.music_mode(), MusicMode::Build);
    assert!(mixer.music_playing());
    mixer.input(Input::MusicMode(MusicMode::Live));
    assert_eq!(mixer.music_mode(), MusicMode::Live);
    assert!(
        !mixer.music_playing(),
        "Build -> Live should stop music immediately per 1.91"
    );

    // Feed::lot_music_mode maps standard and Magic Town modes accurately.
    assert_eq!(sound::lot_music_mode(Mode::Live, 5), MusicMode::Live);
    assert_eq!(sound::lot_music_mode(Mode::Buy, 5), MusicMode::Buy);
    assert_eq!(sound::lot_music_mode(Mode::Build, 5), MusicMode::Build);
    assert_eq!(sound::lot_music_mode(Mode::Options, 5), MusicMode::Options);
    assert_eq!(
        sound::lot_music_mode(Mode::Buy, 91),
        MusicMode::MagicTownBuy
    );
    assert_eq!(
        sound::lot_music_mode(Mode::Build, 91),
        MusicMode::MagicTownBuild
    );

    // StopAll stops streaming mode music cleanly too.
    mixer.input(Input::MusicMode(MusicMode::Neighborhood));
    assert!(mixer.music_playing());
    mixer.input(Input::Events(vec![SoundEvent::StopAll]));
    assert!(!mixer.music_playing());
}

#[test]
fn moving_into_previously_edited_vacant_lot_enters_live_mode_and_preserves_funds() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping edited-lot Move-In regression test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("p0-edit-movein");

    let mut shell =
        NeighborhoodShell::open(install, saves_path, 1, true, vec![3], Frames::default())
            .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);

    let chosen = shell.family_bin_entries()[0].clone();
    let chosen_id = chosen.id as u16;
    let target_lot = shell
        .map()
        .lots
        .iter()
        .find(|lot| {
            lot.status == LotStatus::Vacant
                && shell
                    .stored_neighborhood()
                    .is_residential(u32::from(lot.id))
                && sims_vm::lifecycle::lot_price(
                    shell.store(),
                    "UserData",
                    u32::from(lot.id),
                    sims_sim::neighborhood_store::DEFAULT_ARCH_VALUE_MULTIPLIER,
                )
                .is_ok_and(|price| price <= chosen.funds)
        })
        .expect("affordable vacant residential lot exists")
        .id;

    // 1. Enter vacant residential lot in edit mode, save via F5 path (also
    // updating thumbnail), then leave without re-saving.
    shell
        .enter_lot(u32::from(target_lot))
        .expect("enter vacant lot");
    {
        let game = shell.game().expect("vacant lot open");
        assert_eq!(
            game.lot().world().globals.get(32).copied().unwrap_or(0),
            1,
            "vacant residential lot opens with global[32] == 1 edit mode"
        );
        assert_ne!(game.mode(), Mode::Live);
    }
    shell.save_current_lot().expect("F5 save on vacant lot");
    shell
        .leave_lot(false)
        .expect("leave vacant lot after F5 save");

    // Verify saved vacant lot persisted global[32] == 1.
    let saved_bytes = shell
        .store()
        .load_saved_lot("UserData", u32::from(target_lot))
        .unwrap()
        .expect("vacant lot saved in REDB");
    let saved = sims_vm::boot::save::Saved::decode(&saved_bytes).unwrap();
    assert_eq!(saved.world().globals.get(32).copied().unwrap_or(0), 1);

    // 2. Move a Family Bin household into that previously edited lot.
    let move_report = shell
        .execute_move_in(chosen_id, u32::from(target_lot))
        .expect("move into previously edited lot succeeds");
    assert_eq!(shell.screen(), ScreenKind::Lot);
    {
        let game = shell.game().expect("occupied lot open");
        assert_eq!(
            game.mode(),
            Mode::Live,
            "occupied residential lot must enter Live mode, not remain locked in edit mode"
        );
        assert_eq!(
            game.lot().world().globals.get(32).copied().unwrap_or(0),
            0,
            "global[32] must be cleared for an occupied residential lot"
        );
        assert_eq!(
            game.lot().world().budget.funds,
            move_report.budget_after,
            "moving-in family funds must be applied to the live world"
        );
    }

    // 3. Save & Leave and verify the household's funds were NOT overwritten by
    // the vacant lot's old balance.
    shell
        .leave_lot(true)
        .expect("Save & Leave after moving into edited lot");
    let after = shell
        .store()
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    let (_, fam) = after
        .family_in(u32::from(target_lot))
        .expect("family still occupies target lot");
    assert_eq!(
        fam.budget, move_report.budget_after,
        "Save & Leave must preserve moved-in household funds"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn move_in_rollback_magic_town_magicoins_pace_sync_and_family_bin_clicks() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Round 1 regression suite");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("r1-fixes");

    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);

    // 1. Magic Town residential MagiCoin cost & validation (P1 #4) + MTDesc.iff lookup (P2 #2).
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 90),
        1000
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 91),
        1500
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 92),
        1000
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 5),
        0
    );

    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to Magic Town");
    let lot92_pt = find_lot_hit_point(&shell, 92).expect("Magic Town lot 92 hit point");
    shell.hover(lot92_pt);
    assert!(shell.neighborhood_state().hovered_lot.is_none());
    shell.tick_shell(sims_game::neighborhood::HOVER_CARD_DELAY_US);
    let hovered92 = shell
        .neighborhood_state()
        .hovered_lot
        .as_ref()
        .expect("lot 92 hover card after steady hover");
    assert_eq!(hovered92.magic_cost, 1000);
    assert!(
        !hovered92.house_name.is_empty(),
        "MTDesc.iff STR# 2092 lot name should populate hover card"
    );

    let chosen = shell.family_bin_entries()[0].clone();
    let chosen_id = chosen.id as u16;
    // Give chosen household plenty of Simoleons, 0 MagiCoins.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let origin = (nh.instance_id, nh.revision);
        nh.families.get_mut(&chosen_id).unwrap().budget = 50_000;
        shell
            .store()
            .save_neighborhood_checked("UserData", origin.0, origin.1, &nh)
            .unwrap()
            .expect("commit boosted budget");
    }
    shell.refresh_from_store().unwrap();

    // Insufficient secondary currency must open the native 1-button unaffordable
    // notice (`STR# 132[2..3]`, `0x55618b..0x5561bc -> 0x55623a`) instead of a
    // 2-button Move-In confirmation, and lifecycle::move_in must also reject it.
    shell.start_move_in(chosen_id).unwrap();
    shell.press(lot92_pt);
    shell.release(lot92_pt);
    let notice = shell
        .shell_dialog_message()
        .expect("lot 92 must open unaffordable notice when family lacks secondary currency");
    assert_eq!(
        notice.buttons.len(),
        1,
        "unaffordable notice must be a 1-button OK dialog, not a 2-button Move-In confirm"
    );
    shell.key_dialog(DialogKey::Enter);
    assert!(!shell.has_dialog());
    assert!(
        shell.stored_neighborhood().family_in(92).is_none(),
        "lot 92 must remain vacant after unaffordable notice"
    );
    let err = sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", chosen_id, 92)
        .expect_err("lifecycle::move_in must reject insufficient MagiCoins");
    assert!(
        matches!(
            err,
            sims_vm::lifecycle::LifecycleError::InsufficientMagicCoins {
                available: 0,
                required: 1000,
                ..
            }
        ),
        "expected InsufficientMagicCoins, got {err}"
    );

    // Grant 1,250 MagiCoins to the family's first member in NGBH inventories.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let origin = (nh.instance_id, nh.revision);
        let first_guid = nh.families[&chosen_id].members[0];
        let neighbor_id = nh
            .neighbors
            .iter()
            .flatten()
            .find(|r| r.guid == first_guid)
            .expect("member neighbor record")
            .id;
        if let Some(inv) = nh
            .inventories
            .iter_mut()
            .flatten()
            .find(|inv| inv.neighbor == neighbor_id)
        {
            inv.items.push(sims_formats::neighborhood::InventoryItem {
                kind: sims_vm::lifecycle::MAGIC_COIN_TOKEN_KIND,
                guid: sims_vm::lifecycle::MAGIC_COIN_TOKEN_GUID,
                count: 1250,
            });
        } else {
            nh.inventories
                .push(Some(sims_formats::neighborhood::Inventory {
                    neighbor: neighbor_id,
                    items: vec![sims_formats::neighborhood::InventoryItem {
                        kind: sims_vm::lifecycle::MAGIC_COIN_TOKEN_KIND,
                        guid: sims_vm::lifecycle::MAGIC_COIN_TOKEN_GUID,
                        count: 1250,
                    }],
                }));
        }
        shell
            .store()
            .save_neighborhood_checked("UserData", origin.0, origin.1, &nh)
            .unwrap()
            .expect("commit MagiCoins");
    }
    shell.refresh_from_store().unwrap();
    assert_eq!(
        sims_vm::lifecycle::family_magic_coins(shell.stored_neighborhood(), chosen_id),
        1250
    );
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(chosen_id) && e.magic_coins == 1250)
    );

    // Now Move-In to Magic Town lot 92 succeeds and deducts 1,000 MagiCoins.
    sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", chosen_id, 92)
        .expect("Magic Town Move-In succeeds with sufficient MagiCoins");
    shell.refresh_from_store().unwrap();
    assert_eq!(
        sims_vm::lifecycle::family_magic_coins(shell.stored_neighborhood(), chosen_id),
        250,
        "Magic Town lot 92 purchase must deduct 1,000 MagiCoins"
    );

    // Evict back to bin for the rollback test.
    shell.execute_evict(92).expect("evict from lot 92");

    // 2. Move-In rollback on failed lot boot (P1 #2).
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back to main neighborhood");
    let bad_lot = shell
        .map()
        .lots
        .iter()
        .find(|lot| {
            lot.status == LotStatus::Vacant
                && shell
                    .stored_neighborhood()
                    .is_residential(u32::from(lot.id))
                && sims_vm::lifecycle::lot_price(
                    shell.store(),
                    "UserData",
                    u32::from(lot.id),
                    sims_sim::neighborhood_store::DEFAULT_ARCH_VALUE_MULTIPLIER,
                )
                .is_ok_and(|price| price <= 50_000)
        })
        .expect("vacant residential lot for rollback test")
        .id;
    let budget_before = shell.stored_neighborhood().families[&chosen_id].budget;
    // Corrupt base house bytes AFTER price check won't run if corrupt, so keep
    // valid SIMI or break enter_lot via a bogus saved lot blob so lot_price
    // fails? Wait: lot_price reads saved_lot first! Instead, store a minimal
    // SIMI-only IFF (passes lot_price, fails House::open during enter_lot!).
    let base_bytes = shell
        .store()
        .load_base_house("UserData", u32::from(bad_lot))
        .unwrap()
        .unwrap();
    let iff = sims_formats::iff::Iff::parse(base_bytes).unwrap();
    let simi_chunk = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"SIMI")
        .expect("SIMI chunk");
    let simi_only = sims_formats::iff::write(&[sims_formats::iff::ChunkData {
        tag: *b"SIMI",
        id: simi_chunk.id,
        flags: 0,
        label: String::new(),
        data: iff.data(simi_chunk).to_vec(),
    }])
    .unwrap();
    shell
        .store()
        .save_base_house("UserData", u32::from(bad_lot), &simi_only)
        .unwrap();
    let err = shell
        .execute_move_in(chosen_id, u32::from(bad_lot))
        .expect_err("move-in must fail when lot boot fails");
    assert!(
        err.contains("rolled back"),
        "error should report rollback: {err}"
    );
    let after_rb = shell
        .store()
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert!(after_rb.family_in(u32::from(bad_lot)).is_none());
    assert_eq!(after_rb.families[&chosen_id].house, 0);
    assert_eq!(after_rb.families[&chosen_id].budget, budget_before);

    // 3. F9 / reopen pace sync (P2 #3).
    shell.enter_lot(5).expect("enter Goth house");
    {
        let game = shell.game_mut().unwrap();
        game.set_speed(sims_ui::command::Speed::Fast);
    }
    shell.save_current_lot().expect("save at Fast speed");
    shell.restore_current_lot().expect("F9 restore");
    let mut feed = sound::Feed::default();
    let mut inputs = Vec::new();
    feed.update(shell.game_mut().unwrap(), |input| inputs.push(input));
    assert!(
        inputs.contains(&Input::Speed(sims_ui::command::Speed::Fast)),
        "restoring a Fast-speed save must sync Pace/audio speed to Fast: {inputs:?}"
    );
    shell.leave_lot(false).unwrap();

    // 4. Family Bin rapid double-click on Cancel button is NOT swallowed (P2 #5).
    shell.open_family_bin();
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let bin_layout = sims_ui::family_bin::FamilyBinLayout::compute(
        800,
        600,
        shell.family_bin_entries().len(),
        0,
        sims_ui::family_bin::FamilyBinMode::Standard,
    );
    let cancel_rect = bin_layout
        .button_rect(sims_ui::family_bin::FamilyBinButton::Cancel)
        .expect("Cancel button rect");
    let cancel_pt = [
        cancel_rect.x + cancel_rect.width / 2,
        cancel_rect.y + cancel_rect.height / 2,
    ];
    shell.double_click(cancel_pt);
    shell.release(cancel_pt);
    assert_eq!(
        shell.screen(),
        ScreenKind::Neighborhood,
        "rapid second click on Family Bin Cancel button must fall through to press/release"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// The files in `dir`, sorted so the listing does not depend on the
/// filesystem.
#[allow(clippy::disallowed_methods)]
fn sorted_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("export dir made")
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

/// The Family Bin's Export button, clicked like a player would: select a
/// family, press and release Export, and the shell writes
/// `<saves>.userdata/<neighborhood>/Export/<Name>_<id>.FAM`, says so in a
/// notice, and offers the file in the Import picker.
#[test]
fn family_bin_export_button_writes_an_importable_fam_and_says_where() {
    use sims_ui::family_bin::{FamilyBinButton, FamilyBinLayout, FamilyBinMode};
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Family Bin export");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("bin-export");
    let mut shell = NeighborhoodShell::open(
        install,
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell.open_family_bin();
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let entries = shell.family_bin_entries().to_vec();
    assert!(
        !entries.is_empty(),
        "the stock neighborhood has bin families"
    );
    let layout = FamilyBinLayout::compute(800, 600, entries.len(), 0, FamilyBinMode::Standard);
    let centre = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];

    // Export is disabled until a family is chosen.
    let export = layout
        .button_rect(FamilyBinButton::ExportFamily)
        .expect("Export button rect");
    shell.press(centre(export));
    shell.release(centre(export));
    let export_dir = shell.family_export_dir();
    assert!(
        !export_dir.exists(),
        "nothing is exported with no family selected"
    );

    // Select the first row, then Export.
    let row = centre(layout.row_rects[0]);
    shell.press(row);
    shell.release(row);
    let family = entries[0].clone();
    shell.press(centre(export));
    shell.release(centre(export));

    let id = u16::try_from(family.id).unwrap();
    let files = sorted_files(&export_dir);
    assert_eq!(
        files.len(),
        1,
        "exactly one file, no partial left: {files:?}"
    );
    let path = &files[0];
    assert!(
        path.starts_with(sims_game::user_files::userdata_dir(&saves_path)),
        "exports go beside the saves file, never into the install: {}",
        path.display()
    );
    let file_name = path.file_name().unwrap().to_str().unwrap();
    assert!(
        file_name.ends_with(&format!("_{id}.FAM")),
        "named <Name>_<id>.FAM: {file_name}"
    );
    let bytes = std::fs::read(path).unwrap();
    let parsed = sims_formats::family_file::FamilyFile::parse(&bytes).expect("export parses");
    assert_eq!(parsed.export_info.family_id, id);
    assert!(
        parsed.export_info.member_ids.iter().any(|&m| m != 0),
        "the export carries its members"
    );

    // The player is told where it went.
    assert!(shell.has_dialog(), "a notice reports the export");
    let note = shell.note().expect("status note");
    assert!(
        note.contains(&path.display().to_string()),
        "the notice names the file: {note}"
    );

    // The Import picker offers it back.
    assert!(shell.importable_family_paths().contains(path));
    assert!(shell.has_importable_family());

    // Exporting again replaces the file rather than adding a second.
    shell.export_family(id).expect("re-export");
    assert_eq!(sorted_files(&export_dir), files);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn neighborhood_shell_resizes_cleanly_across_non_native_viewports() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping neighborhood shell resize test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("resize");
    let dump_dir = std::env::var_os("SIMS_DUMP_NBHD_SHELL_DIR").map(PathBuf::from);
    if let Some(dir) = &dump_dir {
        std::fs::create_dir_all(dir).expect("create shell dump dir");
    }

    let mut shell =
        NeighborhoodShell::open(install, saves_path, 1, true, vec![3], Frames::default())
            .expect("NeighborhoodShell opens");

    let sizes = [
        [800i32, 600i32],
        [1024, 768],
        [800, 800],
        [960, 720],
        [1024, 860],
        [1440, 768],
    ];
    for size in sizes {
        let [w, h] = size;
        shell.resize(size);
        shell.leave();
        shell.render();

        let canvas = shell.canvas();
        assert_eq!((canvas.width, canvas.height), (w as usize, h as usize));

        if let Some(dir) = &dump_dir {
            let path = dir.join(format!("shell-nbhd-{w}x{h}.png"));
            std::fs::write(&path, sims_render::png::encode(canvas)).expect("write shell png");
        }

        // At every size > 800×600, outer margins outside the centered 800×600 map
        // and centered 800×52 top bar must have zero pure-black voids.
        if w > 800 || h > 600 {
            let [ox, oy] = shell.map().map_origin_for([w as u32, h as u32]);
            for y in 0..h {
                for x in 0..w {
                    let in_map = x >= ox && x < ox + 800 && y >= oy && y < oy + 600;
                    let in_bar = x >= ox && x < ox + 800 && y < sims_ui::neighborhood::BAR_HEIGHT;
                    if in_map || in_bar {
                        continue;
                    }
                    assert_ne!(
                        canvas.color[y as usize * w as usize + x as usize],
                        0,
                        "shell {w}x{h} has black void pixel at ({x}, {y})"
                    );
                }
            }
        }
    }

    // Hover Goth lot 5 near its interior at 1440×768, verify hover popup opens with
    // centered anchor, then test both resize outcomes for a stationary cursor:
    // 1. Small resize (1440×768 -> 1442×768) where the cursor stays on lot 5: preserves
    //    the open popup card and updates its anchor to the new centered origin.
    // 2. Large resize (1442×768 -> 1024×860) where lot 5 shifts away from the cursor:
    //    clears the stale lot 5 hover and stale popup card immediately.
    shell.resize([1440, 768]);
    let goth_lot = shell.map().lot(5).expect("Goth lot 5");
    let goth_anchor_1440 = {
        let [ox, oy] = shell.map().map_origin_for([1440, 768]);
        [ox + goth_lot.anchor[0], oy + goth_lot.anchor[1]]
    };
    let goth_rect_1440 = shell.map().lot_screen_rect(goth_lot, [1440, 768]);
    let mut goth_pt_1440 = None;
    'search: for y in (goth_rect_1440[1].max(sims_ui::neighborhood::BAR_HEIGHT)
        ..goth_rect_1440[3].min(768))
        .step_by(2)
    {
        for x in (goth_rect_1440[0].max(0)..goth_rect_1440[2].min(1440)).step_by(2) {
            if shell.map().hit_test([1440, 768], [x, y]) == Some(5)
                && shell.map().hit_test([1442, 768], [x, y]) == Some(5)
                && shell.map().hit_test([1024, 860], [x, y]) != Some(5)
            {
                goth_pt_1440 = Some([x, y]);
                break 'search;
            }
        }
    }
    let goth_pt_1440 = goth_pt_1440.expect("hit-testable Goth lot 5 pixel at 1440x768");
    assert!(shell.hover(goth_pt_1440));
    assert_eq!(shell.hovered_lot_id(), Some(5));
    assert!(shell.tick_shell(sims_game::neighborhood::HOVER_CARD_DELAY_US));
    assert_eq!(
        shell
            .neighborhood_state()
            .hovered_lot
            .as_ref()
            .expect("Goth popup visible at 1440x768")
            .anchor,
        goth_anchor_1440
    );

    // 1. Stationary cursor still hits Goth lot 5 after 1440×768 -> 1442×768 resize.
    shell.resize([1442, 768]);
    let goth_anchor_1442 = {
        let [ox, oy] = shell.map().map_origin_for([1442, 768]);
        let lot = shell.map().lot(5).expect("Goth lot 5");
        [ox + lot.anchor[0], oy + lot.anchor[1]]
    };
    assert_eq!(shell.hovered_lot_id(), Some(5));
    assert_eq!(
        shell
            .neighborhood_state()
            .hovered_lot
            .as_ref()
            .expect("Goth popup preserved when cursor stays on lot 5")
            .anchor,
        goth_anchor_1442,
        "open lot hover popup anchor must track centered map origin on resize"
    );

    // 2. Stationary cursor moves off Goth lot 5 after 1442×768 -> 1024×860 resize.
    shell.resize([1024, 860]);
    assert_ne!(
        shell.hovered_lot_id(),
        Some(5),
        "stale Goth lot 5 highlight must clear when resize moves lot away from cursor"
    );
    assert!(
        shell.neighborhood_state().hovered_lot.is_none(),
        "stale Goth lot 5 popup card must close when resize moves lot away from cursor"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// Magic Town's bar through the real shell: what the shell draws on the bar
/// is exactly `TravelChrome`'s native bar (no shell-added buttons or text),
/// Family Bin → choose household → map latches Move In down (`0x55478a`),
/// and the Sims logo switches to `music_magictown_credits` (`0x552f5d`) and
/// back to `music_magictown` on close (`0x552fc5`).
#[test]
fn magic_town_bar_is_native_through_the_shell_with_move_in_latch_and_credits_music() {
    use sims_ui::frame::{Frame, Rect};
    use sims_ui::travel::{
        TravelBarMode, TravelChrome, TravelCommand, TravelControl, TravelStrings,
    };
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Magic Town bar shell test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("magic-bar");
    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to Magic Town");

    let content = sims_content::Install::detect(&install).expect("open install");
    let ui = sims_content::ui_graphics::UiGraphics::open(&content).expect("open UIGraphics");
    let art =
        sims_ui::travel::load_art(&ui, sims_content::ui_graphics::US_ENGLISH).expect("travel art");
    let strings = TravelStrings::load(&content, sims_content::ui_graphics::US_ENGLISH)
        .expect("travel strings");

    // The whole composited shell frame must be exactly the map (rendered
    // independently with the shell's options) under the native chrome:
    // a shell-drawn button, badge or chip anywhere (on the bar or below
    // it) is a mismatch.
    fn mismatches(actual: &Frame, expected: &Frame) -> (usize, Option<(i32, i32)>) {
        let (mut count, mut first) = (0, None);
        for y in 0..600 {
            for x in 0..800 {
                if actual.pixel(x, y) != expected.pixel(x, y) {
                    count += 1;
                    first.get_or_insert((x, y));
                }
            }
        }
        (count, first)
    }
    let assert_shell_frame_is_map_under_native_chrome =
        |shell: &mut NeighborhoodShell, label: &str| {
            // Off the bar, so no hover tooltip or hovered lot is drawn.
            shell.leave();
            shell.render();
            let state = shell.travel_state().clone();
            let shell_frame =
                Frame::from_packed(800, 600, shell.canvas().color.clone()).expect("shell frame");
            let mut canvas = sims_render::canvas::Canvas::new(800, 600, [0, 0, 0]);
            let options = sims_render::neighborhood::RenderOptions {
                viewport: [800, 600],
                hover_roofs_off: true,
                highlight_hovered: shell.should_highlight_hovered_lot(),
                water_frame: Some(shell.water_frame()),
                filter_frame: shell.water_frame(),
                show_occupancy_markers: state.mode == TravelBarMode::MoveIn,
                ..Default::default()
            };
            shell.map().render_into(&mut canvas, &options);
            let mut expected = Frame::from_packed(800, 600, canvas.color).expect("map frame");
            let layout = TravelChrome::new().draw(&mut expected, &state, &art, &strings);
            let (count, first) = mismatches(&shell_frame, &expected);
            assert_eq!(
                count, 0,
                "{label}: the shell frame differs from map + native chrome at {count} \
                 pixels, first at {first:?}"
            );
            // The guard is sensitive below the bar: a 20×10 chip at row 60
            // would fail it.
            let mut chipped = expected.clone();
            chipped.fill(
                Rect {
                    x: 100,
                    y: 60,
                    width: 20,
                    height: 10,
                },
                [200, 180, 40],
            );
            assert!(mismatches(&chipped, &expected).0 > 0);
            layout
        };

    let browse = assert_shell_frame_is_map_under_native_chrome(&mut shell, "browse");
    let mut controls: Vec<_> = browse.controls.iter().map(|c| c.control).collect();
    controls.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(
        controls,
        vec![
            TravelControl::Bulldoze,
            TravelControl::Credits,
            TravelControl::ImportLot,
            TravelControl::MoveIn,
            TravelControl::ReturnHome,
            TravelControl::Web,
        ]
    );

    // Move In → Family Bin → choose a household → back on the map with
    // Move In held down.
    let move_in = browse
        .controls
        .iter()
        .find(|c| c.control == TravelControl::MoveIn)
        .expect("Move In");
    let pt = [
        move_in.rect.x + move_in.rect.width / 2,
        move_in.rect.y + move_in.rect.height / 2,
    ];
    // Magic Town's Move In acts on mouse-down (0x551e49, 0x5e4506): the bin
    // is open before the button is released.
    shell.press(pt);
    assert_eq!(
        shell.screen(),
        ScreenKind::FamilyBin,
        "Move In acts on press"
    );
    shell.release(pt);
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let chosen = shell.family_bin_entries()[0].id as u16;
    shell.start_move_in(chosen).expect("start Move-In");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    let placing = assert_shell_frame_is_map_under_native_chrome(&mut shell, "move-in");
    assert_eq!(shell.travel_state().mode, TravelBarMode::MoveIn);
    assert!(
        placing
            .controls
            .iter()
            .any(|c| c.control == TravelControl::MoveIn && c.active),
        "Move In must be latched while placing a family"
    );
    shell.escape();
    shell.render();
    assert_eq!(
        shell.travel_state().mode,
        TravelBarMode::Browse,
        "cancelling placement releases Move In"
    );

    // Credits music in and out.
    shell.render();
    shell.take_audio_inputs();
    shell.handle_travel_command(TravelCommand::OpenCredits);
    assert!(shell.credits_open());
    assert!(
        shell
            .take_audio_inputs()
            .contains(&Input::MusicMode(MusicMode::MagicTownCredits)),
        "Magic Town credits play music_magictown_credits"
    );
    shell.escape();
    assert!(!shell.credits_open());
    assert_eq!(
        shell.take_audio_inputs().last(),
        Some(&Input::MusicMode(MusicMode::MagicTown)),
        "closing credits restores music_magictown"
    );
    // The public close restores the station as well (0x552fc5).
    shell.handle_travel_command(TravelCommand::OpenCredits);
    shell.take_audio_inputs();
    shell.close_credits_modal();
    assert!(!shell.credits_open());
    assert_eq!(
        shell.take_audio_inputs(),
        vec![Input::MusicMode(MusicMode::MagicTown)],
        "close_credits_modal restores music_magictown"
    );
    // Closing when nothing is open changes no music.
    shell.close_credits_modal();
    assert!(shell.take_audio_inputs().is_empty());

    drop(shell);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// The Credits screen (vtable `0x66af1c`) through the shell, from the
/// install's own `GameData/Credits.iff`: the lines start 750 ms apart after
/// a 1 s lead, fade in at the bottom row, rise and fade out at the top row,
/// and the window closes itself after the last one (`0x50bbfd`). Escape,
/// Enter (`0x50bcbe`) and the OK button (`0x50bc93`) close it early. Every
/// close restores the map's music. No credit text is read by the test.
#[test]
fn credits_roll_rises_from_the_install_and_closes_by_key_button_and_end() {
    use sims_ui::credits::{self, Phase};
    use sims_ui::travel::TravelCommand;
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping credits roll shell test");
        return;
    };
    let (tmp_dir, saves_path) = temp_redb("credits-roll");
    let mut shell = NeighborhoodShell::open(
        PathBuf::from(root),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell.leave();
    shell.render();
    let map = shell.canvas().color.clone();
    let tick = |shell: &mut NeighborhoodShell, ms: u64| {
        for _ in 0..ms / credits::FRAME_MS {
            shell.tick_shell(credits::FRAME_MS * 1_000);
        }
    };
    let open = |shell: &mut NeighborhoodShell| {
        shell.take_audio_inputs();
        shell.handle_travel_command(TravelCommand::OpenCredits);
        assert!(shell.credits_open());
        assert_eq!(
            shell.take_audio_inputs().first(),
            Some(&Input::MusicMode(MusicMode::Credits)),
            "the credits play their own music"
        );
    };
    let closed_with_map_music = |shell: &mut NeighborhoodShell, how: &str| {
        assert!(!shell.credits_open(), "{how} closes the credits");
        assert_eq!(
            shell.take_audio_inputs().last(),
            Some(&Input::MusicMode(MusicMode::Neighborhood)),
            "{how} restores the map's music"
        );
    };

    // The lines, read now from the install.
    open(&mut shell);
    let roll = shell.credits().expect("credits");
    let layout = roll.layout();
    let lines = roll.lines().to_vec();
    assert!(lines.len() > 20, "Credits.iff gives many lines");
    let first = lines[0].start;
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(line.phase, Phase::Waiting);
        assert_eq!(line.start, first + i as u64 * credits::LINE_MS);
        if line.text.is_empty() {
            assert_eq!(line.rect.width, 0);
        } else {
            assert!(line.rect.width > 0 && line.rect.height > 0);
            assert_eq!(line.rect.y, layout.bottom.y);
            assert_eq!(
                line.rect.x,
                layout.bottom.x + (layout.bottom.width - line.rect.width) / 2,
                "lines are centred in the bottom row"
            );
        }
    }
    assert!(lines.iter().any(|line| !line.text.is_empty()));

    // Nothing shows during the lead, but the window covers the map.
    tick(&mut shell, 600);
    assert!(
        shell
            .credits()
            .unwrap()
            .lines()
            .iter()
            .all(|line| line.phase == Phase::Waiting)
    );
    shell.render();
    let empty = shell.canvas().color.clone();
    let covered = map.iter().zip(&empty).filter(|(a, b)| a != b).count();
    assert!(covered > 400_000, "the window covers the map ({covered})");

    // The first line fades in, then rises.
    tick(&mut shell, credits::LEAD_MS - 600 + 60);
    assert_eq!(shell.credits().unwrap().lines()[0].phase, Phase::FadingIn);
    tick(&mut shell, credits::FADE_MS + 60);
    assert_eq!(shell.credits().unwrap().lines()[0].phase, Phase::Rising);
    tick(&mut shell, 2_000);
    let roll = shell.credits().unwrap();
    let line = roll
        .lines()
        .iter()
        .find(|line| !line.text.is_empty() && line.phase == Phase::Rising)
        .expect("a rising line");
    assert!(line.rect.y < layout.bottom.y && line.rect.y > layout.top.y);
    shell.render();
    let rising = shell.canvas().color.clone();
    assert_ne!(rising, empty, "rising lines are drawn");

    // A second open while it runs changes nothing (`0x552eff`).
    let before = shell.credits().unwrap().lines().to_vec();
    shell.take_audio_inputs();
    shell.handle_travel_command(TravelCommand::OpenCredits);
    assert_eq!(shell.credits().unwrap().lines(), before.as_slice());
    assert!(shell.take_audio_inputs().is_empty());

    // Following the window's size at once, before any tick.
    shell.resize([1024, 768]);
    let roll = shell.credits().unwrap();
    assert_eq!(roll.size(), [1024, 768]);
    assert_eq!(roll.layout().bottom.y, 768 - 200);
    shell.resize([800, 600]);
    assert_eq!(shell.credits().unwrap().layout(), layout);

    // Escape and Enter close it.
    shell.escape();
    closed_with_map_music(&mut shell, "Escape");
    open(&mut shell);
    shell.key_enter();
    closed_with_map_music(&mut shell, "Enter");

    // The OK button closes it on release over it; a press elsewhere or a
    // release off it does not.
    open(&mut shell);
    let button = shell.credits().unwrap().layout().button;
    let ok = [button.x + button.width / 2, button.y + button.height / 2];
    shell.press([20, 20]);
    shell.release([20, 20]);
    assert!(shell.credits_open(), "a click off the button is ignored");
    shell.press(ok);
    shell.release([20, 20]);
    assert!(shell.credits_open(), "a release off the button is ignored");
    shell.hover(ok);
    shell.press(ok);
    assert!(shell.credits_open(), "the button acts on release");
    shell.release(ok);
    closed_with_map_music(&mut shell, "OK");

    // Left alone, it closes itself once the last line has faded out at the
    // top row: 400 ms of fade in, the rise from row to row at 0.035 px/ms,
    // then 400 ms of fade out.
    open(&mut shell);
    let roll = shell.credits().unwrap();
    let start = roll.lines()[0].start - credits::LEAD_MS;
    let last = roll.lines().last().unwrap().start - start;
    let rise_ms = (f64::from(layout.bottom.y - layout.top.y) / 0.035) as u64;
    let expected = last + credits::FADE_MS + rise_ms + credits::FADE_MS;
    let mut elapsed = 0;
    while shell.credits_open() {
        assert!(elapsed < expected + 2_000, "the credits never end");
        shell.tick_shell(credits::FRAME_MS * 1_000);
        elapsed += credits::FRAME_MS;
    }
    assert!(
        elapsed.abs_diff(expected) <= 200,
        "the credits end {elapsed} ms after opening, expected about {expected}"
    );
    closed_with_map_music(&mut shell, "the end");

    // Leaving the map takes it down.
    open(&mut shell);
    shell.open_family_bin();
    assert!(
        !shell.credits_open(),
        "the Family Bin takes the credits down"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn pump_auto_save_persists_home_lot_once_and_respects_fences() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping pump_auto_save integration test");
        return;
    };
    let install = PathBuf::from(root);
    let tmp_dir = crate::common::TempDir::new("autosave-req");
    let saves_path = tmp_dir.join("saves.redb");

    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open neighborhood shell");

    let occupied_lot = shell
        .map()
        .lots
        .iter()
        .find(|l| matches!(l.status, LotStatus::Occupied { .. }))
        .expect("occupied residential lot")
        .id as u32;
    shell.enter_lot(occupied_lot).expect("enter occupied lot");
    assert_eq!(shell.screen(), ScreenKind::Lot);

    // No request pending initially.
    assert!(!shell.pump_auto_save());

    // Advance one tick so the lot is dirty, then set the transient simulator
    // auto-save flag (`cSimulator + 0xe0`) and drain via `pump_auto_save()`.
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", occupied_lot)
            .expect("query saved lot before")
            .is_none(),
        "no saved lot blob should exist before auto-save"
    );
    let rev_before = shell
        .store()
        .load_neighborhood("UserData")
        .expect("load nh before")
        .expect("UserData")
        .revision;
    let expected_globals = {
        let game = shell.game_mut().expect("active lot");
        game.run(1);
        game.lot_mut().request_auto_save();
        assert!(game.auto_save_requested());
        game.lot().world().globals.clone()
    };

    // While Save Manager is open, `pump_auto_save()` must defer without
    // clearing the request or writing behind the captured slot list.
    assert!(shell.open_save_manager(None));
    assert!(
        !shell.pump_auto_save(),
        "Save Manager modal must defer auto-save"
    );
    assert!(
        shell.game().expect("active lot").auto_save_requested(),
        "deferral during Save Manager must preserve cSimulator+0xe0"
    );
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", occupied_lot)
            .expect("query saved lot during modal")
            .is_none(),
        "deferred auto-save must not write while Save Manager is open"
    );
    shell.close_save_manager();

    assert!(
        shell.pump_auto_save(),
        "pump_auto_save must save and redraw once Save Manager closes"
    );
    {
        let game = shell.game_mut().expect("active lot");
        assert!(
            !game.auto_save_requested(),
            "pump_auto_save must clear cSimulator+0xe0 immediately (0x46dabf)"
        );
        assert!(
            !game.dirty(),
            "successful auto-save must clear dirty flag (0x4f28ab)"
        );
    }
    let rev_after = shell
        .store()
        .load_neighborhood("UserData")
        .expect("load nh after")
        .expect("UserData")
        .revision;
    assert!(
        rev_after > rev_before,
        "auto-save must advance neighborhood revision ({rev_before} -> {rev_after})"
    );
    let saved_bytes = shell
        .store()
        .load_saved_lot("UserData", occupied_lot)
        .expect("load saved lot")
        .expect("auto-save must persist the lot into the neighborhood store");
    let saved = sims_vm::boot::save::Saved::decode(&saved_bytes).expect("decode saved lot");
    assert_eq!(saved.world().globals, expected_globals);
    // Calling `pump_auto_save()` again with no new request is a no-op.
    assert!(!shell.pump_auto_save());

    drop(shell);
    drop(tmp_dir);
}

#[test]
#[allow(clippy::disallowed_methods)]
fn export_html_writes_family_and_index_when_enabled_and_skips_when_disabled() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-export-html");
    let saves = tmp_dir.join("saves.redb");
    let export_root = tmp_dir.join("web-pages");
    let mut shell = NeighborhoodShell::open(install, saves, 1, true, vec![], Frames::default())
        .expect("open NeighborhoodShell");
    shell.resize([800, 600]);
    shell.set_html_export_root(Some(export_root.clone()));

    let occupied_lot = shell
        .stored_neighborhood()
        .families
        .values()
        .find(|f| f.house > 0 && !f.members.is_empty())
        .map(|f| f.house as u32)
        .expect("at least one occupied residential lot");
    shell.enter_lot(occupied_lot).expect("enter occupied lot");

    // 1. With Export HTML enabled (default), saving writes `<export_root>/UserData/index.html`
    //    and `<family_folder>/familyhome.html`, `house.html`, and `familymember0.html`.
    assert!(shell.game().expect("active lot").options().play.export_html);
    shell.save_current_lot().expect("save with export_html on");
    let nh_dir = export_root.join("UserData");
    let index_path = nh_dir.join("index.html");
    assert!(
        index_path.is_file(),
        "Export HTML enabled must write UserData/index.html"
    );
    let mut family_dirs: Vec<_> = std::fs::read_dir(&nh_dir)
        .expect("read nh_dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    family_dirs.sort();
    assert_eq!(family_dirs.len(), 1, "one family folder should be exported");
    let fam_dir = &family_dirs[0];
    assert!(fam_dir.join("familyhome.html").is_file());
    assert!(fam_dir.join("house.html").is_file());
    assert!(fam_dir.join("familymember1.html").is_file());
    let exported_home =
        std::fs::read_to_string(fam_dir.join("familyhome.html")).expect("read familyhome");
    assert!(
        !exported_home.contains("^^^^sims_"),
        "exported native template must not leak unresolved tokens"
    );

    // 2. Disable Export HTML via the Options Play tab checkbox and point at a
    //    fresh export folder: saving must NOT write any HTML files.
    let disabled_root = tmp_dir.join("web-pages-disabled");
    shell.set_html_export_root(Some(disabled_root.clone()));
    {
        let game = shell.game_mut().expect("active lot");
        game.set_mode(sims_ui::command::Mode::Options);
        let _ = game.render();
        let play_tab = game
            .panel()
            .iter()
            .find(|i| {
                i.command
                    == Some(sims_ui::command::Command::OpenOptionsTab(
                        sims_ui::command::OptionsTab::Play,
                    ))
            })
            .map(|i| [i.rect.x + i.rect.width / 2, i.rect.y + i.rect.height / 2])
            .expect("Play options tab");
        let _ = game.press(play_tab);
        let _ = game.render();
        let export_cb = game
            .panel()
            .iter()
            .find(|i| {
                i.command
                    == Some(sims_ui::command::Command::ToggleOption(
                        sims_ui::command::OptionsToggle::ExportHtml,
                    ))
            })
            .map(|i| [i.rect.x + i.rect.width / 2, i.rect.y + i.rect.height / 2])
            .expect("Export HTML checkbox");
        let _ = game.press(export_cb);
        assert!(!game.options().play.export_html);
    }
    shell.save_current_lot().expect("save with export_html off");
    assert!(
        !disabled_root.exists(),
        "Export HTML disabled must not create export directory or files"
    );

    drop(shell);
    drop(tmp_dir);
}

fn mark_base_house_tutorial(shell: &mut NeighborhoodShell, house: u32) {
    let mut bytes = shell
        .store()
        .load_base_house("UserData", house)
        .expect("load base house")
        .expect("base house bytes");
    let mut pos = 64usize;
    let mut patched = false;
    while pos + 76 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let size = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        assert!(size >= 76 && pos + size <= bytes.len());
        if tag == b"SIMI" {
            // 76-byte chunk header + 4 outer + 4 version + 4 "IMIS" + 26 * 2 bytes.
            let g26_off = pos + 76 + 12 + 26 * 2;
            bytes[g26_off..g26_off + 2].copy_from_slice(&1i16.to_le_bytes());
            patched = true;
            break;
        }
        pos += size;
    }
    assert!(patched, "base house {house} must contain a SIMI chunk");
    shell
        .store()
        .save_base_house("UserData", house, &bytes)
        .expect("save patched tutorial base house");
    shell
        .refresh_from_store()
        .expect("refresh tutorial metadata");
}

fn load_uitext_str_table(install_root: &Path, table_id: u16) -> Vec<String> {
    let install = sims_content::Install::detect(install_root).expect("detect install");
    let bytes = std::fs::read(install.file("GameData/UIText.iff").expect("UIText.iff"))
        .expect("read UIText.iff");
    let iff = sims_formats::iff::Iff::parse(bytes).expect("parse UIText.iff");
    let chunk = iff.get(b"STR#", table_id).expect("STR# chunk");
    let table =
        sims_formats::strings::StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .expect("parse STR#");
    (0..32)
        .map(|i| table.get(i, 1).unwrap_or("").to_owned())
        .collect()
}

#[test]
fn move_in_refusal_notices_and_hover_highlight_parity() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-movein-notices");
    let saves = tmp_dir.join("saves.redb");
    let mut shell =
        NeighborhoodShell::open(install.clone(), saves, 1, true, vec![], Frames::default())
            .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    let move_in_strings = load_uitext_str_table(&install, 132);

    // Pick a Family Bin household and set its budget to 100 so built/vacant lots are unaffordable.
    let bin_fam_id = shell
        .family_bin_entries()
        .first()
        .expect("at least one Family Bin household")
        .id as u16;
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&bin_fam_id).unwrap().budget = 100;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("commit low budget");
    }
    shell.refresh_from_store().unwrap();
    mark_base_house_tutorial(&mut shell, 1);
    shell.start_move_in(bin_fam_id).expect("enter Move-In mode");

    // 1. Tutorial lot 1 (`GLOBAL_26 != 0`) -> refuses with `STR# 132[16..17]`
    //    and suppresses hover highlight (`0x558614`, `0x55c787`).
    if let Some(tut_pt) = find_lot_hit_point(&shell, 1) {
        shell.hover(tut_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "tutorial lot 1 must not highlight in Move-In mode"
        );
        shell.press(tut_pt);
        shell.release(tut_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("tutorial Move-In notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[16]);
        assert_eq!(msg.text, move_in_strings[17]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 2. Occupied residential lot 5 -> refuses with `STR# 132[14..15]` and no highlight.
    let occ_pt = find_lot_hit_point(&shell, 5).expect("lot 5 hit point");
    shell.hover(occ_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "occupied lot 5 must not highlight in Move-In mode"
    );
    shell.press(occ_pt);
    shell.release(occ_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("occupied Move-In notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[14]);
    assert_eq!(msg.text, move_in_strings[15]);
    shell.key_dialog(DialogKey::Enter);

    // 3. Vacant residential lot 4 with $100 budget -> refuses with `STR# 132[2..3]` and no highlight.
    let vac_pt = find_lot_hit_point(&shell, 4).expect("lot 4 hit point");
    shell.hover(vac_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unaffordable vacant lot 4 must not highlight in Move-In mode"
    );
    shell.press(vac_pt);
    shell.release(vac_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("unaffordable Move-In notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[2]);
    assert_eq!(msg.text, move_in_strings[3]);
    shell.key_dialog(DialogKey::Enter);

    // 4. Community lot on Neighborhood 1 -> `STR# 132[12..13]` and no highlight.
    if let Some(comm_lot) = shell
        .map()
        .lots
        .iter()
        .find(|l| {
            !shell.stored_neighborhood().is_residential(u32::from(l.id))
                && find_lot_hit_point(&shell, l.id).is_some()
        })
        .map(|l| l.id)
    {
        let comm_pt = find_lot_hit_point(&shell, comm_lot).unwrap();
        shell.hover(comm_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "community lot {comm_lot} must not highlight in Move-In mode"
        );
        shell.press(comm_pt);
        shell.release(comm_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("community Move-In notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[12]);
        assert_eq!(msg.text, move_in_strings[13]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 5. Boost funds and re-enter Move-In -> vacant lot 4 now highlights!
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&bin_fam_id).unwrap().budget = 50_000;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("commit high budget");
    }
    shell.refresh_from_store().unwrap();
    shell.start_move_in(bin_fam_id).unwrap();
    shell.hover(vac_pt);
    assert!(
        shell.should_highlight_hovered_lot(),
        "affordable vacant residential lot 4 must highlight in Move-In mode"
    );

    // 6. Switch to MagicTown: non-residential lot (93..=98) refuses with
    //    `STR# 132[22..23]` (`cWinMagicTown::MoveInClick` `0x5560d7..0x5560e5`) and no highlight.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to MagicTown");
    shell.start_move_in(bin_fam_id).unwrap();
    if let Some(mt_comm) = (93u16..=98).find(|&id| find_lot_hit_point(&shell, id).is_some()) {
        let mt_pt = find_lot_hit_point(&shell, mt_comm).unwrap();
        shell.hover(mt_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "community lot {mt_comm} must not highlight in Move-In mode"
        );
        shell.press(mt_pt);
        shell.release(mt_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("community Move-In notice on MagicTown");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[22]);
        assert_eq!(msg.text, move_in_strings[23]);
        shell.key_dialog(DialogKey::Enter);
    }
}

#[test]
fn evict_bulldoze_two_step_chain_tutorial_and_trip_guards() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-evict-chain");
    let saves = tmp_dir.join("saves.redb");
    let mut shell =
        NeighborhoodShell::open(install.clone(), saves, 1, true, vec![], Frames::default())
            .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    let bulldoze_strings = load_uitext_str_table(&install, 131);
    let move_in_strings = load_uitext_str_table(&install, 132);
    mark_base_house_tutorial(&mut shell, 1);
    let bdoze_btn = find_bar_button_point(&shell, BarButton::Bulldoze);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    // 1. Tutorial lot 1 refuses Bulldoze/Evict with `STR# 131[12..13]` and does not highlight.
    if let Some(tut_pt) = find_lot_hit_point(&shell, 1) {
        shell.hover(tut_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "tutorial lot 1 must not highlight in Bulldoze mode"
        );
        shell.press(tut_pt);
        shell.release(tut_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("tutorial bulldoze notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, bulldoze_strings[12]);
        assert_eq!(msg.text, bulldoze_strings[13]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 2. Unbuilt vacant lot (`SIMI` global 22 == 0, e.g. lot 50/51/65/79) does
    //    not highlight in Bulldoze or Rezone mode (`0x55c775`, `0x55c792`), and
    //    clicking it on the main map opens `STR# 132[4..5]` regardless of zoning (`0x55888b`).
    let unbuilt_lot = [50u16, 51, 65, 79]
        .into_iter()
        .find(|&id| find_lot_hit_point(&shell, id).is_some())
        .expect("at least one unbuilt lot (g22 == 0) exists on main map");
    let empty_pt = find_lot_hit_point(&shell, unbuilt_lot).expect("unbuilt lot hit point");
    shell.hover(empty_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unbuilt vacant lot {unbuilt_lot} must not highlight in Bulldoze mode"
    );
    shell.press(empty_pt);
    shell.release(empty_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("empty lot bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[4]);
    assert_eq!(msg.text, move_in_strings[5]);
    shell.key_dialog(DialogKey::Enter);

    // Check Rezone hover parity (`0x55c792 -> 0x55c775`): unbuilt vacant lot does not highlight.
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Normal);
    let rezone_btn = find_bar_button_point(&shell, BarButton::Rezone);
    shell.press(rezone_btn);
    shell.release(rezone_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Rezone);
    shell.hover(empty_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unbuilt vacant lot {unbuilt_lot} must not highlight in Rezone mode"
    );
    shell.press(rezone_btn);
    shell.release(rezone_btn);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    // 3. Resident away on a trip (`secondary_house != 0`) -> refuses with `STR# 131[17]`/`[16]`.
    let lot5_pt = find_lot_hit_point(&shell, 5).expect("lot 5 hit point");
    let lot5_fam_id = shell
        .stored_neighborhood()
        .family_in(5)
        .expect("lot 5 occupied")
        .0;
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families
            .get_mut(&lot5_fam_id)
            .unwrap()
            .set_secondary_house(21);
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("mark family away at lot 21");
    }
    shell.refresh_from_store().unwrap();
    shell.press(lot5_pt);
    shell.release(lot5_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("away-family bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, bulldoze_strings[17]);
    assert_eq!(msg.text, bulldoze_strings[16]);
    shell.key_dialog(DialogKey::Enter);

    // 4. Visitor present on destination lot 21 (`NeighborhoodKind::Downtown`) ->
    //    refuses with 1-button `STR# 131[19]`/`[20]`.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map");
    let dt_bdoze_btn = sims_ui::travel::TravelLayout::compute(800, 600, shell.travel_state())
        .controls
        .iter()
        .find(|c| c.control == sims_ui::travel::TravelControl::Bulldoze)
        .map(|c| [c.rect.x + c.rect.width / 2, c.rect.y + c.rect.height / 2])
        .expect("destination bulldoze button");
    shell.press(dt_bdoze_btn);
    shell.release(dt_bdoze_btn);
    let lot21_pt = find_lot_hit_point(&shell, 21).expect("lot 21 hit point");
    shell.press(lot21_pt);
    shell.release(lot21_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("visiting-family bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, bulldoze_strings[19]);
    assert_eq!(msg.text, bulldoze_strings[20]);
    shell.key_dialog(DialogKey::Enter);

    // Clear the simulated trip and check built destination lot 21 prompts `STR# 131[14..15]`.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families
            .get_mut(&lot5_fam_id)
            .unwrap()
            .set_secondary_house(0);
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("clear simulated trip");
    }
    shell.refresh_from_store().unwrap();
    shell.press(lot21_pt);
    shell.release(lot21_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("destination built lot bulldoze confirm");
    assert_eq!(msg.buttons.len(), 2);
    assert_eq!(msg.title, bulldoze_strings[14]);
    assert_eq!(msg.text, bulldoze_strings[15]);
    shell.key_dialog(DialogKey::Escape);

    // 4b. Visitor present on `NeighborhoodKind::Vacation` lot 40 (`0x56a317..0x56a3a6`):
    //     prompts 2-button `STR# 131[19]` / `[18]`, chains into `STR# 131[14..15]`,
    //     and answering No returns the household home (clearing both `secondary_house`
    //     and `FAMILY_FLAG_BIT_3` at `0x427920..0x427932`) and saves destination cleanup
    //     while keeping lot 40 standing.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        let fam = nh.families.get_mut(&lot5_fam_id).unwrap();
        fam.set_secondary_house(40);
        fam.flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("mark family visiting lot 40");
    }
    shell.refresh_from_store().unwrap();
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Vacation)
        .expect("switch to vacation destination map");
    let vac_bdoze_btn = sims_ui::travel::TravelLayout::compute(800, 600, shell.travel_state())
        .controls
        .iter()
        .find(|c| c.control == sims_ui::travel::TravelControl::Bulldoze)
        .map(|c| [c.rect.x + c.rect.width / 2, c.rect.y + c.rect.height / 2])
        .expect("vacation bulldoze button");
    shell.press(vac_bdoze_btn);
    shell.release(vac_bdoze_btn);
    let lot40_pt = find_lot_hit_point(&shell, 40).expect("lot 40 hit point");
    shell.press(lot40_pt);
    shell.release(lot40_pt);
    let vac_msg = shell
        .shell_dialog_message()
        .expect("vacation visitor eviction confirm");
    assert_eq!(vac_msg.buttons.len(), 2);
    assert_eq!(vac_msg.title, bulldoze_strings[19]);
    assert_eq!(vac_msg.text, bulldoze_strings[18]);
    shell.key_dialog(DialogKey::Enter);
    if let Some(vac_bdoze_msg) = shell.shell_dialog_message() {
        assert_eq!(vac_bdoze_msg.buttons.len(), 2);
        assert_eq!(vac_bdoze_msg.title, bulldoze_strings[14]);
        assert_eq!(vac_bdoze_msg.text, bulldoze_strings[15]);
        shell.key_dialog(DialogKey::Escape);
    }
    assert!(!shell.has_dialog());
    let fam_after_vac = &shell.stored_neighborhood().families[&lot5_fam_id];
    assert_eq!(
        fam_after_vac.secondary_house(),
        0,
        "vacation visitor eviction must return visiting household home"
    );
    assert_eq!(
        fam_after_vac.flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "vacation visitor eviction must clear family flag bit 3 (0x427920..0x427932)"
    );
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", 40)
            .unwrap()
            .is_some(),
        "vacation return-only eviction must save cleaned destination lot state"
    );

    // 5. Return to main map and test two-step Evict -> `STR# 131[0..1]` chain on built
    //    lot 5: answering Yes evicts, demolishes, and triggers HTML export (`0x4e29c8`).
    let export_root = tmp_dir.join("evict-bulldoze-html");
    shell.set_html_export_root(Some(export_root.clone()));
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("return to main map");
    let bdoze_btn = find_bar_button_point(&shell, BarButton::Bulldoze);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    shell.hover(lot5_pt);
    assert!(
        shell.should_highlight_hovered_lot(),
        "occupied built lot 5 must highlight in Bulldoze mode"
    );
    shell.press(lot5_pt);
    shell.release(lot5_pt);
    let evict_msg = shell.shell_dialog_message().expect("Evict confirm");
    assert_eq!(evict_msg.title, bulldoze_strings[2]);
    assert_eq!(evict_msg.buttons.len(), 2);

    // Confirm Evict (Yes) -> chains into `STR# 131[0..1]`.
    shell.key_dialog(DialogKey::Enter);
    let bdoze_msg = shell
        .shell_dialog_message()
        .expect("Evict on built lot must chain into STR# 131[0..1] confirm");
    assert_eq!(bdoze_msg.title, bulldoze_strings[0]);
    assert_eq!(bdoze_msg.text, bulldoze_strings[1]);
    assert_eq!(bdoze_msg.buttons.len(), 2);

    // Answer Yes -> household evicted, house demolished, and HTML exported.
    shell.key_dialog(DialogKey::Enter);
    assert!(!shell.has_dialog());
    assert!(shell.stored_neighborhood().family_in(5).is_none());
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(lot5_fam_id)),
        "evicted household must be in Family Bin"
    );
    assert!(
        export_root.join("UserData").join("index.html").is_file(),
        "Evict + Bulldoze must trigger option-gated HTML export (0x4e29c8)"
    );
    let saved_lot5 = shell
        .store()
        .load_saved_lot("UserData", 5)
        .unwrap()
        .expect("bulldozed lot 5 saved");
    let decoded_lot5 = sims_vm::boot::save::Saved::decode(&saved_lot5).unwrap();
    assert_eq!(
        decoded_lot5.world().budget.objects_value,
        0,
        "Yes on chained STR# 131[0..1] must clear all valued objects"
    );
    assert_eq!(
        decoded_lot5.world().budget.architecture_value,
        0,
        "Yes on chained STR# 131[0..1] must demolish all architecture"
    );

    // 6. Test the No/Escape branch of chained Evict -> `STR# 131[0..1]` on occupied
    //    built lot 7: answering No still evicts the household while keeping the
    //    house architecture standing (`0x5589bf..0x558a2f`).
    let lot7_pt = find_lot_hit_point(&shell, 7).expect("lot 7 hit point");
    let lot7_fam_id = shell
        .stored_neighborhood()
        .family_in(7)
        .expect("lot 7 occupied")
        .0;
    shell.press(lot7_pt);
    shell.release(lot7_pt);
    let evict7_msg = shell.shell_dialog_message().expect("lot 7 Evict confirm");
    assert_eq!(evict7_msg.title, bulldoze_strings[2]);
    shell.key_dialog(DialogKey::Enter);
    let bdoze7_msg = shell
        .shell_dialog_message()
        .expect("lot 7 Evict chains into STR# 131[0..1]");
    assert_eq!(bdoze7_msg.title, bulldoze_strings[0]);
    shell.key_dialog(DialogKey::Escape);
    assert!(!shell.has_dialog());
    assert!(shell.stored_neighborhood().family_in(7).is_none());
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(lot7_fam_id)),
        "answering No on chained STR# 131[0..1] must still evict household to Family Bin"
    );
    let saved_lot7 = shell
        .store()
        .load_saved_lot("UserData", 7)
        .unwrap()
        .expect("evicted lot 7 saved");
    let decoded_lot7 = sims_vm::boot::save::Saved::decode(&saved_lot7).unwrap();
    assert!(
        decoded_lot7.world().budget.architecture_value > 0,
        "answering No on chained STR# 131[0..1] must keep the house standing"
    );

    // 7. Stale confirmation fence: open vacant-lot Bulldoze confirmation on lot 7,
    //    move a household into lot 7 directly via the store while the dialog is open,
    //    then confirm -> fence must reject the stale confirmation with `STR# 131[10..11]`
    //    and leave the newly moved-in household intact!
    let lot7_vacant_pt = find_lot_hit_point(&shell, 7).expect("vacant lot 7 hit point");
    shell.press(lot7_vacant_pt);
    shell.release(lot7_vacant_pt);
    let stale_confirm = shell
        .shell_dialog_message()
        .expect("vacant built lot 7 opens ConfirmBulldoze");
    assert_eq!(stale_confirm.buttons.len(), 2);
    assert_eq!(stale_confirm.title, bulldoze_strings[0]);
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&lot7_fam_id).unwrap().budget = 100_000;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("boost funds");
    }
    sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", lot7_fam_id, 7)
        .expect("concurrent move_in into lot 7");
    shell.key_dialog(DialogKey::Enter);
    let err_notice = shell
        .shell_dialog_message()
        .expect("stale ConfirmBulldoze must open STR# 131[10..11] error notice");
    assert_eq!(err_notice.buttons.len(), 1);
    assert_eq!(err_notice.title, bulldoze_strings[10]);
    assert_eq!(err_notice.text, bulldoze_strings[11]);
    shell.key_dialog(DialogKey::Enter);
    let live_after_stale = shell
        .store()
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(
        live_after_stale.family_in(7).map(|(id, _)| id),
        Some(lot7_fam_id),
        "stale Bulldoze confirmation must not evict a newly moved-in household"
    );
}

#[test]
fn switch_kind_clears_open_modals_and_album_skips_townie_family_zero() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-modal-album-cleanup");
    let saves = tmp_dir.join("saves.redb");
    let mut shell = NeighborhoodShell::open(install, saves, 1, true, vec![], Frames::default())
        .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    // 1. Opening Photo Album from Neighborhood map with no hovered/selected lot
    //    must skip family 0 (townie pool) and open a real playable household's album.
    assert!(
        shell.stored_neighborhood().families.contains_key(&0),
        "imported UserData contains family 0 (townie pool)"
    );
    shell
        .open_photo_album()
        .expect("open_photo_album on Neighborhood map must skip family 0");
    assert!(shell.has_dialog(), "photo album modal should be open");

    // 2. Switching map kind must close the open photo album so no stale modal leaks.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map");
    assert!(
        !shell.has_dialog(),
        "switch_kind must close open photo album modal"
    );

    // 3. Also verify a shell dialog (Quit confirmation) is cleared by switch_kind.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back to main map");
    let quit_btn = find_bar_button_point(&shell, BarButton::Quit);
    shell.press(quit_btn);
    shell.release(quit_btn);
    assert!(shell.has_shell_dialog(), "Quit button opens shell dialog");
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map while dialog open");
    assert!(
        !shell.has_shell_dialog(),
        "switch_kind must clear any open shell dialog"
    );

    // 4. Verify `switch_kind` also closes an open co-op lobby modal.
    shell.open_coop_lobby(None);
    assert!(shell.coop_lobby_open() && shell.has_dialog());
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back while co-op lobby open");
    assert!(
        !shell.coop_lobby_open() && !shell.has_dialog(),
        "switch_kind must close open co-op lobby"
    );

    // 5. Hovering a lot whose family record is family 0 must still fall back to a
    //    playable household rather than failing on family_id == 0.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&0).unwrap().house = 4;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("associate family 0 with lot 4");
    }
    shell.refresh_from_store().unwrap();
    let lot4_pt = find_lot_hit_point(&shell, 4).expect("lot 4 hit point");
    shell.hover(lot4_pt);
    assert_eq!(shell.hovered_lot_id(), Some(4));
    shell
        .open_photo_album()
        .expect("open_photo_album must skip hovered lot assigned to family 0");
    assert!(shell.has_dialog());
}
