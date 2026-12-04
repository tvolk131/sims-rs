//! The neighborhood's, the Family Bin's and Create-a-Family's interface
//! sounds, driven through the real `sims_ui` controls (no install).

use crate::hud::ERROR;
use crate::neighborhood::ui_sounds::*;
use crate::text_field_sounds::NHOOD_TEXT_ERROR;
use sims_render::neighborhood::NeighborhoodKind;
use sims_ui::caf::{
    CafCommand, CafController, CafLayout, CafScreen, CafTexts, ConfirmKind, FAMILY_NAME_MAX,
    FIRST_NAME_MAX, FocusField, Personality,
};
use sims_ui::family_bin::{
    FamilyBin, FamilyBinButton, FamilyBinLayout, FamilyBinMode, FamilyBinView, FamilyEntry,
    FamilyMemberPortrait,
};
use sims_ui::frame::Rect;
use sims_ui::neighborhood::{BarButton, ExpansionFlags, NeighborhoodMode, NeighborhoodState};
use sims_ui::travel::{Destination, TravelBarMode, TravelControl, TravelLayout, TravelState};

const FRAME: [u32; 2] = [800, 600];

fn mid(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

#[test]
fn the_bar_clicks_its_enabled_buttons_and_errs_on_the_rest() {
    let normal = NeighborhoodState::default();
    let bulldozing = NeighborhoodState {
        mode: NeighborhoodMode::Bulldoze,
        ..NeighborhoodState::default()
    };
    let rezoning = NeighborhoodState {
        mode: NeighborhoodMode::Rezone,
        ..NeighborhoodState::default()
    };
    let no_expansions = NeighborhoodState {
        expansions: ExpansionFlags(0),
        ..NeighborhoodState::default()
    };
    let cases = [
        (&normal, BarButton::NextNeighborhood, NHOOD_CLICK),
        (&normal, BarButton::Bulldoze, NHOOD_CLICK),
        (&normal, BarButton::Credits, NHOOD_CLICK),
        // No importable family: the dimmed Import button.
        (&normal, BarButton::ImportFamily, ERROR),
        (&bulldozing, BarButton::Bulldoze, NHOOD_CLICK),
        (&bulldozing, BarButton::Rezone, ERROR),
        (&bulldozing, BarButton::SelectFamily, ERROR),
        (&rezoning, BarButton::Rezone, NHOOD_CLICK),
        (&rezoning, BarButton::Downtown, ERROR),
        (&no_expansions, BarButton::MagicTown, ERROR),
    ];
    for (state, button, want) in cases {
        assert_eq!(bar_press(Some(button), state), Some(want), "{button:?}");
    }
    assert_eq!(bar_press(None, &normal), None, "the bar's empty strip");
}

#[test]
fn a_destination_bar_clicks_or_errs_on_each_control() {
    for (mode, has_importable_lot) in [
        (TravelBarMode::Browse, false),
        (TravelBarMode::Browse, true),
        (TravelBarMode::Bulldoze, true),
        (TravelBarMode::Visit, false),
    ] {
        let state = TravelState {
            destination: Destination::Downtown,
            mode,
            has_importable_lot,
            ..TravelState::default()
        };
        let layout = TravelLayout::compute(FRAME[0], FRAME[1], &state);
        assert!(!layout.controls.is_empty());
        for control in &layout.controls {
            let (x, y) = mid(control.rect);
            let hit = layout.hit(x, y);
            assert_eq!(hit.map(|c| c.control), Some(control.control));
            let want = if control.enabled { NHOOD_CLICK } else { ERROR };
            assert_eq!(
                travel_press(hit),
                Some(want),
                "{mode:?} {:?}",
                control.control
            );
        }
    }
    // Bulldozing, Return is disabled and Bulldoze held: the exact pair.
    let state = TravelState {
        mode: TravelBarMode::Bulldoze,
        ..TravelState::default()
    };
    let layout = TravelLayout::compute(FRAME[0], FRAME[1], &state);
    let sound = |want: TravelControl| {
        let c = layout.controls.iter().find(|c| c.control == want).unwrap();
        let (x, y) = mid(c.rect);
        travel_press(layout.hit(x, y))
    };
    assert_eq!(sound(TravelControl::ReturnHome), Some(ERROR));
    assert_eq!(sound(TravelControl::Bulldoze), Some(NHOOD_CLICK));
    assert_eq!(travel_press(None), None);
}

#[test]
fn lots_roll_over_except_while_bulldozing_or_rezoning() {
    let move_in = NeighborhoodMode::MoveIn {
        family_name: String::new(),
        family_funds: 0,
        family_magic_coins: 0,
    };
    for (mode, rolls) in [
        (NeighborhoodMode::Normal, true),
        (move_in, true),
        (NeighborhoodMode::Visit, true),
        (NeighborhoodMode::Bulldoze, false),
        (NeighborhoodMode::Rezone, false),
    ] {
        assert_eq!(lots_roll_over(&mode), rolls, "{mode:?}");
    }
}

#[test]
fn escape_leaves_a_tool_mode_with_one_cancel_and_never_clicks() {
    // The screens' Escape calls the mode setter with 0 (`0x54c9d2`,
    // `0x55c660`, ...): one cancel out of Bulldoze or Rezone, no second
    // cancel as from the bar, and no `UI_click` anywhere.
    assert_eq!(escape_mode(&NeighborhoodMode::Bulldoze), Some(BDOZE_CANCEL));
    assert_eq!(escape_mode(&NeighborhoodMode::Rezone), Some(BDOZE_CANCEL));
    for mode in [
        NeighborhoodMode::Normal,
        NeighborhoodMode::Visit,
        NeighborhoodMode::MoveIn {
            family_name: "F".into(),
            family_funds: 0,
            family_magic_coins: 0,
        },
    ] {
        assert_eq!(escape_mode(&mode), None, "{mode:?}");
    }
}

/// The shell's own Escape on the map (with an install): exactly one cancel
/// out of Bulldoze or Rezone, nothing out of the browse mode, and never
/// `UI_click`. In the browse mode Escape does nothing, on the home map
/// and on a destination, as every native map handler passes it over.
#[test]
fn the_map_escape_plays_one_cancel_through_the_shell() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(std::path::PathBuf::from) else {
        return;
    };
    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = Dir(std::env::temp_dir().join(format!(
        "sims-game-map-escape-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    )));
    std::fs::create_dir_all(&dir.0).expect("temp dir");
    let mut shell = crate::neighborhood::NeighborhoodShell::open(
        install,
        dir.0.join("saves.redb"),
        1,
        false,
        Vec::new(),
        crate::Frames::default(),
    )
    .expect("open the neighborhood shell");
    for (mode, cancels) in [
        (NeighborhoodMode::Bulldoze, 1),
        (NeighborhoodMode::Rezone, 1),
        (NeighborhoodMode::Visit, 0),
    ] {
        shell.nbhd_state.mode = mode.clone();
        let _ = shell.take_audio_inputs();
        let _ = shell.escape();
        let heard = format!("{:?}", shell.take_audio_inputs());
        assert_eq!(
            heard.matches(&format!("{BDOZE_CANCEL:?}")).count(),
            cancels,
            "{mode:?}: {heard}"
        );
        assert!(!heard.contains("\"UI_click\""), "{mode:?}: {heard}");
        assert!(
            matches!(shell.nbhd_state.mode, NeighborhoodMode::Normal),
            "{mode:?}"
        );
    }
    for kind in [shell.kind, NeighborhoodKind::Downtown] {
        shell.switch_kind(kind).expect("the map opens");
        assert_eq!(shell.kind, kind);
        let _ = shell.take_audio_inputs();
        let out = shell.escape();
        assert!(!out.redraw, "{kind:?}");
        assert_eq!(shell.kind, kind, "Escape stays on {kind:?}");
        assert!(shell.dialog.is_none(), "{kind:?}: no quit dialog");
        assert!(
            matches!(shell.nbhd_state.mode, NeighborhoodMode::Normal),
            "{kind:?}"
        );
        let heard = format!("{:?}", shell.take_audio_inputs());
        assert!(!heard.contains("UI_"), "{kind:?}: {heard}");
    }
}

#[test]
fn bulldoze_rezone_and_eviction_play_the_audited_lists() {
    // Arming, ending, and a destination bar's second cancel (`0x54c1ee`).
    assert_eq!(bulldoze_toggle(false, false), [BDOZE]);
    assert_eq!(bulldoze_toggle(true, false), [BDOZE]);
    assert_eq!(bulldoze_toggle(false, true), [BDOZE_CANCEL]);
    assert_eq!(bulldoze_toggle(true, true), [BDOZE_CANCEL, BDOZE_CANCEL]);
    assert!(rezone_toggle(false).is_empty());
    assert_eq!(rezone_toggle(true), [BDOZE_CANCEL]);

    for kind in [
        NeighborhoodKind::Unleashed,
        NeighborhoodKind::Classic,
        NeighborhoodKind::Downtown,
        NeighborhoodKind::StudioTown,
        NeighborhoodKind::MagicTown,
    ] {
        assert_eq!(
            unbuilt_bulldoze(kind),
            (&[BDOZE_CANCEL][..], Some(BDOZE)),
            "{kind:?}"
        );
    }
    assert_eq!(
        unbuilt_bulldoze(NeighborhoodKind::Vacation),
        (&[BDOZE_CANCEL, BDOZE][..], None)
    );

    let cases = [
        (NeighborhoodKind::Unleashed, false, Some(BDOZE_EVICT)),
        (NeighborhoodKind::Unleashed, true, Some(BDOZE_DEMOLISH)),
        (NeighborhoodKind::Classic, false, Some(BDOZE_EVICT)),
        (NeighborhoodKind::Classic, true, Some(BDOZE_DEMOLISH)),
        (NeighborhoodKind::MagicTown, false, Some(BDOZE_EVICT)),
        (NeighborhoodKind::MagicTown, true, Some(BDOZE_DEMOLISH)),
        (NeighborhoodKind::Vacation, false, Some(BDOZE_EVICT)),
        (NeighborhoodKind::Vacation, true, Some(BDOZE_DEMOLISH)),
        (NeighborhoodKind::Downtown, false, None),
        (NeighborhoodKind::Downtown, true, None),
        (NeighborhoodKind::StudioTown, false, None),
        (NeighborhoodKind::StudioTown, true, None),
    ];
    for (kind, demolish, want) in cases {
        assert_eq!(evict(kind, demolish), want, "{kind:?} {demolish}");
    }
}

fn families(count: usize, members: usize) -> Vec<FamilyEntry> {
    (0..count)
        .map(|i| FamilyEntry {
            id: i as u32 + 1,
            members: vec![FamilyMemberPortrait::default(); members],
            ..FamilyEntry::default()
        })
        .collect()
}

#[test]
fn the_family_bin_clicks_rows_and_buttons_and_errs_on_disabled_buttons() {
    let entries = families(3, 2);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &entries,
    };
    let mut bin = FamilyBin::new();
    let layout = FamilyBinLayout::compute(FRAME[0], FRAME[1], entries.len(), 0, view.mode);
    let button = |b: FamilyBinButton| mid(layout.buttons.iter().find(|p| p.0 == b).unwrap().1);

    // Nothing selected: Cancel and Create click; Delete, Move In and
    // Export are dimmed.
    let cases = [
        (FamilyBinButton::Cancel, NHOOD_CLICK),
        (FamilyBinButton::CreateNewFamily, NHOOD_CLICK),
        (FamilyBinButton::DeleteFamily, ERROR),
        (FamilyBinButton::MoveInFamily, ERROR),
        (FamilyBinButton::ExportFamily, ERROR),
    ];
    for (b, want) in cases {
        let (x, y) = button(b);
        assert_eq!(
            family_bin_press(&bin, &view, FRAME, x, y),
            Some(want),
            "{b:?}"
        );
    }

    // A row's background clicks and selects it.
    let row = layout.row_rects[1];
    let (x, y) = (row.x + row.width - 40, row.y + row.height / 2);
    assert_eq!(
        family_bin_press(&bin, &view, FRAME, x, y),
        Some(NHOOD_CLICK)
    );
    bin.press(x, y, FRAME, &view);
    assert_eq!(bin.selected_id(), Some(2));
    assert_eq!(
        family_bin_row_double_click(&bin, &view, FRAME, x, y),
        Some(NHOOD_CLICK)
    );

    // With a selection the dimmed buttons click.
    for b in [FamilyBinButton::DeleteFamily, FamilyBinButton::MoveInFamily] {
        let (x, y) = button(b);
        assert_eq!(
            family_bin_press(&bin, &view, FRAME, x, y),
            Some(NHOOD_CLICK),
            "{b:?}"
        );
    }

    // A member portrait (45×45 from +110, +16 at 800×600, `0x5429a6`) is a
    // mask-0 button: silent. The third portrait's place is empty: the row.
    let portrait = |i: i32| (row.x + 110 + i * 48 + 20, row.y + 16 + 20);
    let (x, y) = portrait(0);
    assert_eq!(family_bin_press(&bin, &view, FRAME, x, y), None);
    let (x, y) = portrait(1);
    assert_eq!(family_bin_press(&bin, &view, FRAME, x, y), None);
    assert_eq!(family_bin_row_double_click(&bin, &view, FRAME, x, y), None);
    let (x, y) = portrait(2);
    assert_eq!(
        family_bin_press(&bin, &view, FRAME, x, y),
        Some(NHOOD_CLICK)
    );

    // An empty slot under the last family is silent.
    let (x, y) = mid(layout.row_rects[4]);
    assert_eq!(family_bin_press(&bin, &view, FRAME, x, y), None);
}

#[test]
fn the_family_bin_scrollbar_track_is_silent() {
    let entries = families(10, 1);
    let view = FamilyBinView {
        mode: FamilyBinMode::MagicTown,
        families: &entries,
    };
    let bin = FamilyBin::new();
    let layout = FamilyBinLayout::compute(FRAME[0], FRAME[1], entries.len(), 0, view.mode);
    let track = layout.scrollbar.expect("ten families scroll").track;
    let (x, y) = mid(track);
    assert_eq!(family_bin_press(&bin, &view, FRAME, x, y), None);
}

fn caf() -> (CafController, CafLayout) {
    (
        CafController::new(CafTexts::default()),
        CafLayout::compute(FRAME[0], FRAME[1]),
    )
}

fn press_at(ctrl: &mut CafController, r: Rect) -> (Option<CafCommand>, Option<&'static str>) {
    let (x, y) = mid(r);
    caf_press(ctrl, x, y, FRAME, false)
}

fn type_str(ctrl: &mut CafController, s: &str) -> Vec<Option<&'static str>> {
    s.chars().map(|ch| caf_key_char(ctrl, ch).1).collect()
}

#[test]
fn create_a_family_clicks_its_enabled_buttons_and_errs_on_the_dimmed_ones() {
    let (mut ctrl, layout) = caf();
    // An empty family: Add, Delete, Edit and Done are dimmed.
    for r in [
        layout.family_add,
        layout.family_delete,
        layout.family_edit,
        layout.family_done,
    ] {
        assert_eq!(press_at(&mut ctrl, r), (None, Some(ERROR)));
    }
    // The text fields take the press silently.
    assert_eq!(press_at(&mut ctrl, layout.family_bio_field), (None, None));
    assert_eq!(ctrl.focus(), FocusField::FamilyBio);
    assert_eq!(press_at(&mut ctrl, layout.family_name_field), (None, None));
    assert_eq!(type_str(&mut ctrl, "Ab"), [None, None]);
    // Named, Add clicks and opens Create-a-Sim.
    assert_eq!(
        press_at(&mut ctrl, layout.family_add),
        (
            Some(CafCommand::OpenSimEditor { index: None }),
            Some(NHOOD_CLICK)
        )
    );
    assert_eq!(ctrl.screen(), CafScreen::EditSim);
}

#[test]
fn create_a_sim_cycles_heads_and_bodies_and_clicks_its_buttons() {
    let (mut ctrl, layout) = caf();
    ctrl.begin_add_sim();
    ctrl.set_skin_catalog_counts(3, 3);
    let head = Some(CAC_CYCLE_HEAD);
    let body = Some(CAC_CYCLE_PARTS);
    assert_eq!(press_at(&mut ctrl, layout.head_next).1, head);
    assert_eq!(press_at(&mut ctrl, layout.head_prev).1, head);
    assert_eq!(press_at(&mut ctrl, layout.body_next).1, body);
    assert_eq!(press_at(&mut ctrl, layout.body_prev).1, body);
    // The rotate buttons and the turntable are silent.
    assert_eq!(press_at(&mut ctrl, layout.rotate_left).1, None);
    assert_eq!(press_at(&mut ctrl, layout.rotate_right).1, None);
    assert_eq!(press_at(&mut ctrl, layout.preview_rect).1, None);
    for r in [
        layout.sim_child,
        layout.sim_adult,
        layout.sim_dark,
        layout.sim_female,
        layout.sim_male,
    ] {
        assert_eq!(press_at(&mut ctrl, r).1, Some(NHOOD_CLICK));
    }
    // No first name: Done is dimmed.
    assert_eq!(press_at(&mut ctrl, layout.sim_done).1, Some(ERROR));
    assert_eq!(press_at(&mut ctrl, layout.sim_name_field), (None, None));
    type_str(&mut ctrl, "Bo");
    assert_eq!(press_at(&mut ctrl, layout.sim_done).1, Some(NHOOD_CLICK));
    // Done with points unspent asks first; the dialog's buttons click.
    assert_eq!(ctrl.confirm(), Some(ConfirmKind::MorePersonality));
    assert_eq!(
        press_at(&mut ctrl, layout.dialog_secondary).1,
        Some(NHOOD_CLICK)
    );
    assert_eq!(ctrl.confirm(), None);
    assert_eq!(press_at(&mut ctrl, layout.sim_cancel).1, Some(NHOOD_CLICK));
}

#[test]
fn a_personality_bar_moves_a_point_or_errs_with_none_left() {
    let (mut ctrl, layout) = caf();
    ctrl.begin_add_sim();
    let bar = |i: usize, at_end: bool| {
        let r = layout.trait_sliders[i];
        let x = if at_end { r.x + r.width - 1 } else { r.x };
        (x, r.y + r.height / 2)
    };
    let press = |ctrl: &mut CafController, i: usize, at_end: bool| {
        let (x, y) = bar(i, at_end);
        let sound = caf_press(ctrl, x, y, FRAME, false).1;
        ctrl.pointer_up();
        sound
    };
    let values = |ctrl: &CafController| ctrl.editing_sim().unwrap().personality.values();

    assert_eq!(press(&mut ctrl, 0, true), Some(CAC_PERSONPTS));
    assert_eq!(values(&ctrl)[0], 10);
    // At the level it already has: silent.
    assert_eq!(press(&mut ctrl, 0, true), None);
    // Spend the rest, then ask for more.
    ctrl.editing_sim_mut().unwrap().personality = Personality::from_raw([10, 10, 5, 0, 0]);
    assert_eq!(press(&mut ctrl, 3, true), Some(CAC_POINT_ERROR));
    assert_eq!(values(&ctrl), [10, 10, 5, 0, 0]);
    // Lowering always moves.
    assert_eq!(press(&mut ctrl, 1, false), Some(CAC_PERSONPTS));
    assert_eq!(values(&ctrl)[1], 0);
    // Lowering a bar already empty: silent.
    assert_eq!(press(&mut ctrl, 1, false), None);
}

#[test]
fn the_family_name_filter_and_full_fields_err() {
    let (mut ctrl, _) = caf();
    // The filter refuses its characters (`+0x1a8`) and keeps the name.
    for ch in ['.', '@', '\'', '"', '/'] {
        assert_eq!(caf_key_char(&mut ctrl, ch), (false, Some(NHOOD_TEXT_ERROR)));
    }
    assert!(ctrl.family().last_name.is_empty());
    let name: String = "x".repeat(FAMILY_NAME_MAX);
    assert!(type_str(&mut ctrl, &name).iter().all(Option::is_none));
    // Full (`+0x19c`): a typed character errs, a control character does not.
    assert_eq!(
        caf_key_char(&mut ctrl, 'y'),
        (false, Some(NHOOD_TEXT_ERROR))
    );
    assert_eq!(caf_key_char(&mut ctrl, '\u{7}'), (false, None));

    // The family bio has no 1.91 field: silent even when it refuses.
    ctrl.key_tab();
    assert_eq!(ctrl.focus(), FocusField::FamilyBio);
    assert_eq!(caf_key_char(&mut ctrl, '.'), (true, None));

    // Create-a-Sim's first name takes the filtered characters and errs
    // only when full.
    ctrl.begin_add_sim();
    assert_eq!(ctrl.focus(), FocusField::SimFirstName);
    assert_eq!(caf_key_char(&mut ctrl, '.'), (true, None));
    let rest: String = "z".repeat(FIRST_NAME_MAX - 1);
    assert!(type_str(&mut ctrl, &rest).iter().all(Option::is_none));
    assert_eq!(
        caf_key_char(&mut ctrl, 'q'),
        (false, Some(NHOOD_TEXT_ERROR))
    );
}
