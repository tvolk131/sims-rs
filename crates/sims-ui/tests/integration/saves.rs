use crate::common::install_dir as install;
use crate::common::intersects;
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_ui::art::Art;
use sims_ui::frame::{Frame, Rect};
use sims_ui::saves::{
    SaveHealth, SaveManagerCommand, SaveManagerDialog, SaveManagerSnapshot, SaveSlotKind,
    SaveSlotSummary, load_art,
};

fn center(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

fn sample_snapshot() -> SaveManagerSnapshot {
    SaveManagerSnapshot {
        neighborhood: 1,
        lot: 1,
        lot_label: "Neighborhood 1 - Lot 1".into(),
        slots: vec![
            SaveSlotSummary {
                slot_id: "n1-l1-auto-1".into(),
                neighborhood: 1,
                lot: 1,
                label: "Autosave #1".into(),
                kind: SaveSlotKind::Autosave { rotation_index: 1 },
                sim_day: 2,
                sim_hour: 9,
                sim_minute: 15,
                tick: 4_200,
                saved_at_epoch_secs: Some(1_700_000_100),
                household_name: Some("Goth".into()),
                health: SaveHealth::Intact,
            },
            SaveSlotSummary {
                slot_id: "n1-l1-auto-3".into(),
                neighborhood: 1,
                lot: 1,
                label: "Autosave #3".into(),
                kind: SaveSlotKind::Autosave { rotation_index: 3 },
                sim_day: 3,
                sim_hour: 18,
                sim_minute: 45,
                tick: 9_600,
                saved_at_epoch_secs: Some(1_700_000_300),
                household_name: Some("Goth".into()),
                health: SaveHealth::Corrupt {
                    reason: "BLAKE3 checksum mismatch".into(),
                },
            },
            SaveSlotSummary {
                slot_id: "n1-l1-manual".into(),
                neighborhood: 1,
                lot: 1,
                label: "Manual Save".into(),
                kind: SaveSlotKind::Manual,
                sim_day: 3,
                sim_hour: 12,
                sim_minute: 0,
                tick: 8_000,
                saved_at_epoch_secs: Some(1_700_000_200),
                household_name: Some("Goth".into()),
                health: SaveHealth::Intact,
            },
            SaveSlotSummary {
                slot_id: "n1-l1-auto-2".into(),
                neighborhood: 1,
                lot: 1,
                label: "Autosave #2".into(),
                kind: SaveSlotKind::Autosave { rotation_index: 2 },
                sim_day: 3,
                sim_hour: 15,
                sim_minute: 30,
                tick: 8_900,
                saved_at_epoch_secs: Some(1_700_000_250),
                household_name: Some("Goth".into()),
                health: SaveHealth::Intact,
            },
            SaveSlotSummary {
                slot_id: "n1-l1-auto-0".into(),
                neighborhood: 1,
                lot: 1,
                label: "Autosave #0".into(),
                kind: SaveSlotKind::Autosave { rotation_index: 0 },
                sim_day: 1,
                sim_hour: 8,
                sim_minute: 0,
                tick: 1_000,
                saved_at_epoch_secs: Some(1_700_000_050),
                household_name: Some("Goth".into()),
                health: SaveHealth::Unsupported {
                    schema_version: 99,
                    reason: "Schema v99 not supported".into(),
                },
            },
        ],
        active_error: None,
    }
}

#[test]
fn manual_first_then_newest_first_autosaves_and_newest_intact_resolution() {
    let snap = sample_snapshot();
    let ordered: Vec<&str> = snap
        .ordered_slots()
        .into_iter()
        .map(|s| s.slot_id.as_str())
        .collect();
    assert_eq!(
        ordered,
        vec![
            "n1-l1-manual",
            "n1-l1-auto-3",
            "n1-l1-auto-2",
            "n1-l1-auto-1",
            "n1-l1-auto-0",
        ]
    );
    assert_eq!(
        snap.newest_intact().map(|s| s.slot_id.as_str()),
        Some("n1-l1-auto-2")
    );
    let warning = snap.warning_banner_text().expect("warning banner");
    assert!(warning.contains("corrupt"));
    assert!(warning.contains("unsupported"));
    assert!(warning.contains("Existing saves were preserved."));
    let (line1, line2) = snap.warning_banner_lines().expect("warning banner lines");
    assert!(line1.contains("corrupt"));
    assert_eq!(line2, "Existing saves were preserved.");
}

#[test]
fn delete_and_load_cancel_if_snapshot_refreshes_between_press_and_release() {
    let snap = sample_snapshot();
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let size = [800, 600];

    // Select corrupt Autosave #3 and press Delete.
    assert!(dialog.select_next(&snap));
    assert_eq!(
        dialog.selected_slot(&snap).map(|s| s.slot_id.as_str()),
        Some("n1-l1-auto-3")
    );
    let layout = dialog.layout(size, &snap);
    let (dx, dy) = center(layout.delete_btn);
    assert!(dialog.pointer_down(size, &snap, dx, dy));

    // Refresh removes Autosave #3 before release; selection falls back to Manual Save.
    let mut refreshed = snap.clone();
    refreshed.slots.retain(|s| s.slot_id != "n1-l1-auto-3");
    assert_eq!(
        dialog.pointer_up(size, &refreshed, dx, dy),
        None,
        "releasing Delete after target disappeared must NOT delete the fallback Manual Save"
    );

    // Same guard for Load: press on Manual Save, then remove Manual Save before release.
    dialog.select_slot("n1-l1-manual");
    let layout2 = dialog.layout(size, &refreshed);
    let (lx, ly) = center(layout2.load_btn);
    assert!(dialog.pointer_down(size, &refreshed, lx, ly));
    let mut no_manual = refreshed.clone();
    no_manual.slots.retain(|s| s.slot_id != "n1-l1-manual");
    assert_eq!(dialog.pointer_up(size, &no_manual, lx, ly), None);
}

#[test]
fn keyboard_selection_stays_visible_at_compact_viewport() {
    let snap = sample_snapshot();
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let size = [320, 240];

    // Walk down through all 5 slots at 320x240 (where only ~2 rows fit).
    for expected_idx in 0..snap.slots.len() {
        let layout = dialog.layout(size, &snap);
        assert!(
            layout
                .visible_rows
                .iter()
                .any(|&(idx, _)| idx == expected_idx),
            "selected row {expected_idx} must be visible in {:?}",
            layout.visible_rows
        );
        if expected_idx + 1 < snap.slots.len() {
            assert!(dialog.select_next(&snap));
        }
    }
}

#[test]
fn load_fallback_delete_and_cancel_actions_respect_health_badges() {
    let snap = sample_snapshot();
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    assert!(dialog.is_open());

    let size = [800, 600];
    // Default selection is first ordered slot (Manual Save, Intact).
    assert_eq!(
        dialog.selected_slot(&snap).map(|s| s.slot_id.as_str()),
        Some("n1-l1-manual")
    );
    assert!(dialog.can_load(&snap));
    assert!(dialog.can_fallback(&snap));

    let layout = dialog.layout(size, &snap);
    let (lx, ly) = center(layout.load_btn);
    assert!(dialog.pointer_down(size, &snap, lx, ly));
    assert_eq!(
        dialog.pointer_up(size, &snap, lx, ly),
        Some(SaveManagerCommand::LoadSlot {
            slot_id: "n1-l1-manual".into()
        })
    );

    // Select the corrupt Autosave #3 (index 1 in ordered list).
    assert!(dialog.select_next(&snap));
    assert_eq!(
        dialog.selected_slot(&snap).map(|s| s.slot_id.as_str()),
        Some("n1-l1-auto-3")
    );
    assert!(!dialog.can_load(&snap));
    assert!(dialog.can_fallback(&snap));

    // Clicking Load on a corrupt slot emits nothing.
    dialog.pointer_down(size, &snap, lx, ly);
    assert_eq!(dialog.pointer_up(size, &snap, lx, ly), None);

    // Clicking Fallback (or pressing Enter) falls back to newest intact (Autosave #2).
    let (fx, fy) = center(layout.fallback_btn);
    dialog.pointer_down(size, &snap, fx, fy);
    assert_eq!(
        dialog.pointer_up(size, &snap, fx, fy),
        Some(SaveManagerCommand::FallbackToNewestIntact {
            slot_id: "n1-l1-auto-2".into()
        })
    );
    assert_eq!(
        dialog.submit(&snap),
        Some(SaveManagerCommand::FallbackToNewestIntact {
            slot_id: "n1-l1-auto-2".into()
        })
    );

    // Delete works on the selected corrupt slot.
    let (dx, dy) = center(layout.delete_btn);
    dialog.pointer_down(size, &snap, dx, dy);
    assert_eq!(
        dialog.pointer_up(size, &snap, dx, dy),
        Some(SaveManagerCommand::DeleteSlot {
            slot_id: "n1-l1-auto-3".into()
        })
    );

    // Cancel closes the dialog.
    let (cx, cy) = center(layout.cancel_btn);
    dialog.pointer_down(size, &snap, cx, cy);
    assert_eq!(
        dialog.pointer_up(size, &snap, cx, cy),
        Some(SaveManagerCommand::Cancel)
    );
    assert!(!dialog.is_open());
}

#[test]
fn scrolling_and_responsive_layout_never_overlap_across_viewports() {
    let mut snap = sample_snapshot();
    for i in 4..14u32 {
        snap.slots.push(SaveSlotSummary {
            slot_id: format!("n1-l1-auto-{i}"),
            neighborhood: 1,
            lot: 1,
            label: format!("Autosave #{i}"),
            kind: SaveSlotKind::Autosave { rotation_index: i },
            sim_day: i,
            sim_hour: 10,
            sim_minute: 0,
            tick: u64::from(i) * 1000,
            saved_at_epoch_secs: Some(1_700_000_000 + u64::from(i)),
            household_name: Some("Goth".into()),
            health: SaveHealth::Intact,
        });
    }

    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let art = Art::default();

    for size in [
        [320, 240],
        [640, 480],
        [800, 600],
        [1280, 720],
        [1920, 1080],
    ] {
        let layout = dialog.layout(size, &snap);
        assert!(layout.scroll_up.is_some());
        assert!(layout.scroll_down.is_some());
        if let Some(banner) = layout.warning_banner {
            assert!(!intersects(layout.title_bar, banner));
            assert!(!intersects(banner, layout.list_area));
        }
        assert!(!intersects(layout.list_area, layout.load_btn));
        assert!(!intersects(layout.load_btn, layout.fallback_btn));
        assert!(!intersects(layout.fallback_btn, layout.delete_btn));
        assert!(!intersects(layout.delete_btn, layout.cancel_btn));

        let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
        dialog.draw(&mut frame, &snap, &art);
        assert!(frame.rgb().iter().any(|&px| px != [0, 0, 0]));
    }

    assert!(dialog.scroll(2, [800, 600], &snap));
    assert_eq!(dialog.scroll_offset(), 2);
    assert!(dialog.scroll(-1, [800, 600], &snap));
    assert_eq!(dialog.scroll_offset(), 1);
}

#[test]
fn complete_collection_live_install_renders_save_manager_with_native_chrome() {
    let Some(root) = install() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let art = load_art(&ui, 1).expect("load save manager art");
    assert!(
        art.missing.is_empty(),
        "missing native 1.91 save manager resources: {:?}",
        art.missing
    );

    let snap = sample_snapshot();
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    dialog.draw(&mut frame, &snap, &art);

    let non_black = frame.rgb().iter().filter(|&&px| px != [0, 0, 0]).count();
    assert!(
        non_black > 25_000,
        "expected rich 1.91 9-slice save dialog rendering, got {non_black} non-black pixels"
    );

    // Verify recovery labels and 2-line warning banner fit with shipped bitmap fonts at 320x240.
    let compact = dialog.layout([320, 240], &snap);
    let font10 = art.font(10).expect("10pt shipped font");
    let font9 = art.font(9).expect("9pt shipped font");
    assert!(
        font10.width("Newest Intact") <= compact.fallback_btn.width - 8,
        "Newest Intact ({}) must fit inside compact fallback_btn ({})",
        font10.width("Newest Intact"),
        compact.fallback_btn.width - 8
    );
    let banner = compact.warning_banner.expect("compact warning banner");
    let lh = font9.line_height.clamp(12, 18);
    assert!(
        banner.height >= 3 + lh * 2,
        "warning banner ({}) must fit both summary and preservation lines (2 * {lh})",
        banner.height
    );
    assert!(
        font9.width("Unsupported") <= 82,
        "Unsupported ({}) must fit inside 88px badge inner width",
        font9.width("Unsupported")
    );
}

fn long_snapshot() -> SaveManagerSnapshot {
    let mut snap = sample_snapshot();
    for i in 4..14u32 {
        snap.slots.push(SaveSlotSummary {
            slot_id: format!("n1-l1-auto-{i}"),
            neighborhood: 1,
            lot: 1,
            label: format!("Autosave #{i}"),
            kind: SaveSlotKind::Autosave { rotation_index: i },
            sim_day: i,
            sim_hour: 10,
            sim_minute: 0,
            tick: u64::from(i) * 1000,
            saved_at_epoch_secs: Some(1_700_000_000 + u64::from(i)),
            household_name: Some("Goth".into()),
            health: SaveHealth::Intact,
        });
    }
    snap
}

fn saves_pixels(
    dialog: &SaveManagerDialog,
    snap: &SaveManagerSnapshot,
    size: [u32; 2],
) -> Vec<[u8; 3]> {
    let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
    dialog.draw(&mut frame, snap, &Art::default());
    frame.rgb().to_vec()
}

#[test]
fn a_scroll_under_a_still_pointer_lights_the_row_now_under_it() {
    let snap = long_snapshot();
    let size = [800, 600];
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let layout = dialog.layout(size, &snap);
    let (x, y) = center(layout.visible_rows[2].1);
    dialog.pointer_move(size, &snap, x, y);

    for delta in [3, -1] {
        assert!(dialog.scroll(delta, size, &snap));
        let mut fresh = SaveManagerDialog::new();
        fresh.open();
        assert!(fresh.scroll(dialog.scroll_offset() as i32, size, &snap));
        fresh.pointer_move(size, &snap, x, y);
        assert!(
            saves_pixels(&dialog, &snap, size) == saves_pixels(&fresh, &snap, size),
            "after scrolling {delta} the row under the pointer lights up"
        );
    }
}

#[test]
fn a_selection_the_list_follows_lights_the_row_now_under_the_pointer() {
    let snap = long_snapshot();
    let size = [800, 600];
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let layout = dialog.layout(size, &snap);
    assert!(layout.visible_rows.len() >= 2);
    let (x, y) = center(layout.visible_rows[0].1);
    dialog.pointer_move(size, &snap, x, y);

    let mut steps = 0;
    while dialog.select_next(&snap) {
        steps += 1;
    }
    let top = dialog.layout(size, &snap).visible_rows[0].0;
    assert!(top != 0, "the selection scrolled the list");

    let mut fresh = SaveManagerDialog::new();
    fresh.open();
    for _ in 0..steps {
        assert!(fresh.select_next(&snap));
    }
    fresh.pointer_move(size, &snap, x, y);
    assert!(saves_pixels(&dialog, &snap, size) == saves_pixels(&fresh, &snap, size));
}

#[test]
fn a_wheel_after_a_followed_selection_moves_the_list_from_where_it_shows() {
    let snap = long_snapshot();
    let size = [800, 600];
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let (x, y) = center(dialog.layout(size, &snap).visible_rows[0].1);
    dialog.pointer_move(size, &snap, x, y);
    // Wheeled to the bottom, then a selection near the top pulls the list
    // back up to it.
    assert!(dialog.scroll(100, size, &snap));
    let bottom = dialog.layout(size, &snap).visible_rows[0].0;
    assert!(dialog.select_next(&snap));
    let top = dialog.layout(size, &snap).visible_rows[0].0;
    assert!(top < bottom);

    // A wheel back down to the bottom moves the list on show.
    assert!(dialog.scroll((bottom - top) as i32, size, &snap));
    assert_eq!(dialog.layout(size, &snap).visible_rows[0].0, bottom);
    let mut fresh = SaveManagerDialog::new();
    fresh.open();
    assert!(fresh.select_next(&snap));
    assert!(fresh.scroll(100, size, &snap));
    fresh.pointer_move(size, &snap, x, y);
    assert!(saves_pixels(&dialog, &snap, size) == saves_pixels(&fresh, &snap, size));
}

#[test]
fn leaving_the_window_forgets_the_save_managers_pointer() {
    let snap = long_snapshot();
    let size = [800, 600];
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    let (x, y) = center(dialog.layout(size, &snap).visible_rows[1].1);
    dialog.pointer_move(size, &snap, x, y);
    assert!(dialog.clear_hover());
    assert!(!dialog.clear_hover());
    // A later scroll lights no row under the old point.
    assert!(dialog.scroll(2, size, &snap));
    let mut away = SaveManagerDialog::new();
    away.open();
    assert!(away.scroll(2, size, &snap));
    assert!(saves_pixels(&dialog, &snap, size) == saves_pixels(&away, &snap, size));
}

#[test]
fn leaving_after_a_refresh_lit_a_row_under_the_pointer_asks_for_a_redraw() {
    let short = sample_snapshot();
    let long = long_snapshot();
    let size = [800, 600];
    let mut dialog = SaveManagerDialog::new();
    dialog.open();
    // A point in the list below the short list's last row: the long list's
    // last row on show, one of its intact autosaves.
    let rows = dialog.layout(size, &long).visible_rows;
    let below = rows.last().unwrap().1;
    let (x, y) = center(below);
    assert!(
        dialog
            .layout(size, &short)
            .visible_rows
            .iter()
            .all(|(_, r)| !r.contains(x, y))
    );
    dialog.pointer_move(size, &short, x, y);
    // The refreshed list has a row there, which the draw lights; leaving the
    // window takes the light down, so it reports a change.
    let mut away = SaveManagerDialog::new();
    away.open();
    assert!(saves_pixels(&dialog, &long, size) != saves_pixels(&away, &long, size));
    assert!(dialog.clear_hover());
    assert!(saves_pixels(&dialog, &long, size) == saves_pixels(&away, &long, size));
}
