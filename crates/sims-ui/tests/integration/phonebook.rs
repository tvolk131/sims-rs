use crate::common::install_dir as install;
use crate::common::intersects;
use sims_content::Install;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_formats::bitmap::Image;
use sims_ui::art::Art;
use sims_ui::frame::{Frame, Rect};
use sims_ui::phonebook::{
    NATIVE_HEIGHT, NATIVE_WIDTH, OPTIONAL_RESOURCES, PHONE_BOOK_BKG, PHONE_BOOK_ICON,
    PORTRAIT_OFFSET, PhoneBookCommand, PhoneBookDialog, PhoneBookEntry, PhoneBookSnapshot,
    is_portrait_cell, load_art,
};

fn center(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

fn solid_portrait(rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity(45 * 45 * 4);
    for _ in 0..(45 * 45) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: 45,
        height: 45,
        rgba,
    }
}

fn sample_snapshot(count: usize) -> PhoneBookSnapshot {
    let entries = (0..count)
        .map(|i| PhoneBookEntry {
            neighbor_id: (i as i16) + 10,
            name: format!("Neighbor {}", i + 1),
            daily: ((i as i16) * 15 - 30).clamp(-100, 100),
            lifetime: ((i as i16) * 12 - 10).clamp(-100, 100),
            portrait: Some(solid_portrait([
                (40 + i * 17) as u8,
                (90 + i * 11) as u8,
                (140 + i * 9) as u8,
            ])),
            is_friend: i >= 5,
        })
        .collect();
    PhoneBookSnapshot {
        title: "Call Neighbor".into(),
        caller_name: Some("Mortimer".into()),
        entries,
        cancel_label: "Cancel".into(),
        prev_label: "Prev".into(),
        next_label: "Next".into(),
        empty_message: "Mortimer doesn't know anyone.".into(),
    }
}

#[test]
fn phonebook_paging_disjoint_layout_and_call_cancel_commands() {
    let snap = sample_snapshot(12);
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    assert!(dlg.is_open());

    let size = [800, 600];
    let layout = dlg.layout(size, &snap);
    assert!(layout.native_art);
    assert_eq!(layout.dialog.width, NATIVE_WIDTH);
    assert_eq!(layout.dialog.height, NATIVE_HEIGHT);
    assert_eq!(layout.per_page, 8);
    assert_eq!(layout.entry_slots.len(), 8);
    assert_eq!(dlg.page_count(size, &snap), 2);
    assert!(!dlg.can_prev(size, &snap));
    assert!(dlg.can_next(size, &snap));

    // All slots and footer controls must be pairwise disjoint.
    for (i, &(_, a)) in layout.entry_slots.iter().enumerate() {
        assert!(!intersects(a, layout.prev_btn));
        assert!(!intersects(a, layout.next_btn));
        assert!(!intersects(a, layout.cancel_btn));
        for &(_, b) in &layout.entry_slots[i + 1..] {
            assert!(!intersects(a, b), "slots overlapped: {a:?} vs {b:?}");
        }
    }
    assert!(!intersects(layout.prev_btn, layout.next_btn));
    assert!(!intersects(layout.next_btn, layout.cancel_btn));

    // Next page advances to page 1 showing the remaining 4 neighbors (indices 8..12).
    let (nx, ny) = center(layout.next_btn);
    assert!(dlg.pointer_down(size, &snap, nx, ny));
    assert_eq!(dlg.pointer_up(size, &snap, nx, ny), None);
    assert_eq!(dlg.page(), 1);
    let p1 = dlg.layout(size, &snap);
    assert_eq!(p1.entry_slots.len(), 4);
    assert_eq!(p1.entry_slots[0].0, 8);

    // Clicking first slot on page 1 emits Call(neighbor_id = 18).
    let (ex, ey) = center(p1.entry_slots[0].1);
    assert!(dlg.pointer_down(size, &snap, ex, ey));
    assert_eq!(
        dlg.pointer_up(size, &snap, ex, ey),
        Some(PhoneBookCommand::Call(18))
    );

    // Compact viewport (< 620x356) falls back cleanly to non-native responsive layout.
    let compact = dlg.layout([480, 320], &snap);
    assert!(!compact.native_art);
    assert!(compact.dialog.width <= 480 && compact.dialog.height <= 320);
    assert!(!compact.entry_slots.is_empty());

    // Cancel closes the modal and emits Cancel.
    assert_eq!(dlg.escape(), Some(PhoneBookCommand::Cancel));
    assert!(!dlg.is_open());
}

#[test]
fn complete_collection_loads_native_phonebook_bitmaps_and_renders() {
    let Some(root) = install() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let art = load_art(&ui, US_ENGLISH).expect("load phonebook art");
    assert!(art.missing.is_empty());
    assert!(art.image(PHONE_BOOK_BKG).is_some());
    assert!(art.image(PHONE_BOOK_ICON).is_some());
    for &id in &OPTIONAL_RESOURCES {
        assert!(art.image(id).is_some(), "missing phonebook resource {id}");
    }

    let snap = sample_snapshot(10);
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    for size in [[800u32, 600u32], [480, 320]] {
        let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
        dlg.draw(&mut frame, &snap, &art);
        let non_black = frame.rgb().iter().filter(|&&px| px != [0, 0, 0]).count();
        assert!(
            non_black > 40_000,
            "expected rich phonebook render at {size:?}, got {non_black}"
        );
    }
    // Synthetic Art::default() fallback renders without panicking too.
    let mut fallback = Frame::new(800, 600, [0, 0, 0]);
    dlg.draw(&mut fallback, &snap, &Art::default());
    assert!(fallback.rgb().iter().any(|&px| px != [0, 0, 0]));
}

#[test]
fn resize_keeps_the_selected_contact_on_screen() {
    let snapshot = sample_snapshot(12);
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    // Native 800×600 holds 8 cards a page: page two starts at entry 8.
    assert!(dlg.next_page([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(8));
    // At 500×600 a page holds 4, so entry 8 is on the third page.
    let layout = dlg.layout([500, 600], &snapshot);
    assert!(
        layout.entry_slots.iter().any(|&(i, _)| i == 8),
        "the selected contact stays visible after a resize: {:?}",
        layout.entry_slots.iter().map(|s| s.0).collect::<Vec<_>>()
    );
    assert_eq!(
        dlg.submit(&snapshot),
        Some(PhoneBookCommand::Call(snapshot.entries[8].neighbor_id))
    );

    // Reopen after transient close keeps current page and selection intact.
    assert_eq!(dlg.escape(), Some(PhoneBookCommand::Cancel));
    assert!(!dlg.is_open());
    dlg.reopen_preserving_state();
    assert!(dlg.is_open());
    assert_eq!(dlg.page(), 1);
    assert_eq!(dlg.selected_index(), Some(8));

    // Relative PageUp / PageDown / Home / End navigation (`0x522679` step 10, `0x5f5bf7`).
    assert!(dlg.select_home([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(0));
    assert!(dlg.select_next([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(1));
    // PageDown from 1 moves by +10 -> 11 (clamping at last entry 11).
    assert!(dlg.select_page_down([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(11));
    assert_eq!(dlg.page(), 1);
    assert!(!dlg.select_page_down([800, 600], &snapshot));
    // PageUp from 11 moves by -10 -> 1 (page 0).
    assert!(dlg.select_page_up([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(1));
    assert_eq!(dlg.page(), 0);
    // PageUp from 1 clamps to 0.
    assert!(dlg.select_page_up([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(0));
    assert!(dlg.select_end([800, 600], &snapshot));
    assert_eq!(dlg.selected_index(), Some(11));
}

/// A 45×45 atlas cell of `rgb` whose top-left pixel is keyed out.
fn keyed_cell(rgb: [u8; 3]) -> Image {
    let mut cell = solid_portrait(rgb);
    cell.rgba[..4].copy_from_slice(&[0, 0, 0, 0]);
    cell
}

fn drawn(dlg: &PhoneBookDialog, snap: &PhoneBookSnapshot) -> (Frame, Rect) {
    let size = [NATIVE_WIDTH as u32, NATIVE_HEIGHT as u32];
    let mut frame = Frame::new(size[0], size[1], [1, 2, 3]);
    dlg.draw(&mut frame, snap, &Art::default());
    (frame, dlg.layout(size, snap).dialog)
}

#[test]
fn the_shown_atlas_cell_is_blitted_keyed_at_10_10() {
    let mut snap = sample_snapshot(3);
    snap.entries[0].portrait = Some(keyed_cell([200, 10, 10]));
    snap.entries[1].portrait = Some(keyed_cell([10, 200, 10]));
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    dlg.set_caller_portrait(Some(keyed_cell([10, 10, 200])));
    assert_eq!(dlg.selected_index(), Some(0));

    // The selected neighbor's cell (0x5231d7), 1:1 from (+10, +10).
    let (frame, dialog) = drawn(&dlg, &snap);
    let [ox, oy] = PORTRAIT_OFFSET;
    assert_eq!(
        frame.pixel(dialog.x + ox + 1, dialog.y + oy),
        Some([200, 10, 10])
    );
    assert_eq!(
        frame.pixel(dialog.x + ox + 44, dialog.y + oy + 44),
        Some([200, 10, 10])
    );
    assert_ne!(
        frame.pixel(dialog.x + ox + 45, dialog.y + oy + 44),
        Some([200, 10, 10])
    );
    // The keyed pixel shows what was under it.
    assert_ne!(
        frame.pixel(dialog.x + ox, dialog.y + oy),
        Some([200, 10, 10])
    );

    // The caller's cell shows while the list is empty: 0x5231d7 returns
    // early on an empty families list, keeping Init's (0x523275).
    let empty = sample_snapshot(0);
    let (frame, dialog) = drawn(&dlg, &empty);
    assert_eq!(
        frame.pixel(dialog.x + ox + 20, dialog.y + oy + 20),
        Some([10, 10, 200])
    );

    // With neighbors but none selected, the slot is reset: no portrait.
    let mut past_end = sample_snapshot(3);
    past_end.entries[0].portrait = Some(keyed_cell([200, 10, 10]));
    let mut unselected = PhoneBookDialog::new();
    unselected.set_caller_portrait(Some(keyed_cell([10, 10, 200])));
    assert_eq!(unselected.selected_index(), None);
    assert_eq!(unselected.shown_portrait(&past_end), None);

    // The compact layout has no room above its cards: nothing is drawn.
    let compact = [600, 340];
    let mut frame = Frame::new(compact[0], compact[1], [1, 2, 3]);
    dlg.draw(&mut frame, &snap, &Art::default());
    let dialog = dlg.layout(compact, &snap).dialog;
    assert!(!dlg.layout(compact, &snap).native_art);
    assert_ne!(
        frame.pixel(dialog.x + ox + 20, dialog.y + oy + 20),
        Some([200, 10, 10])
    );
}

#[test]
fn a_neighbor_without_a_cell_shows_no_portrait_and_a_face_cut_draws_as_before() {
    let mut snap = sample_snapshot(2);
    snap.entries[0].portrait = None;
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    dlg.set_caller_portrait(Some(solid_portrait([10, 10, 200])));
    // 1.91 resets the slot before the lookup, so the caller's does not
    // stand in for a neighbor with no portrait.
    assert_eq!(dlg.shown_portrait(&snap), None);

    // A 35×41 face (what the host passes today) is not an atlas cell:
    // nothing is drawn at (+10, +10), so today's frames are unchanged.
    let face = Image {
        width: 35,
        height: 41,
        rgba: [250, 250, 0, 255].repeat(35 * 41),
    };
    assert!(!is_portrait_cell(&face));
    dlg.set_caller_portrait(Some(face.clone()));
    let empty = sample_snapshot(0);
    assert_eq!(dlg.shown_portrait(&empty), None);
    let without = {
        let mut plain = PhoneBookDialog::new();
        plain.open();
        drawn(&plain, &empty).0
    };
    assert_eq!(drawn(&dlg, &empty).0.rgb(), without.rgb());
    assert_eq!(dlg.caller_portrait(), Some(&face));
}

#[test]
fn a_card_well_draws_an_atlas_cell_at_its_own_size() {
    let mut snap = sample_snapshot(1);
    snap.entries[0].portrait = Some(keyed_cell([200, 10, 10]));
    let mut dlg = PhoneBookDialog::new();
    dlg.open();
    let size = [NATIVE_WIDTH as u32, NATIVE_HEIGHT as u32];
    let (frame, _) = drawn(&dlg, &snap);
    let (_, card) = dlg.layout(size, &snap).entry_slots[0];
    let well = Rect::new(card.x + 6, card.y + (card.height - 45) / 2, 45, 45);
    // Every pixel but the keyed corner is the cell's, edge to edge.
    assert_eq!(frame.pixel(well.x + 1, well.y), Some([200, 10, 10]));
    assert_eq!(frame.pixel(well.x + 44, well.y + 44), Some([200, 10, 10]));
    assert_ne!(frame.pixel(well.x, well.y), Some([200, 10, 10]));
}
