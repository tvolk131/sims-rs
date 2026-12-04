use crate::common::detected_install as install;
use sims_content::ui_graphics::UiGraphics;
use sims_formats::bitmap::Image;
use sims_ui::art::Art;
use sims_ui::family_bin::{
    ColumnHeader, FamilyBin, FamilyBinButton, FamilyBinCommand, FamilyBinLayout, FamilyBinMode,
    FamilyBinStrings, FamilyBinView, FamilyEntry, FamilyMemberPortrait, PORTRAIT_CELL, ROW_HEIGHT,
    ROW_WIDTH, VISIBLE_ROWS, art_id, load_art, member_cell,
};
use sims_ui::frame::{Frame, Rect};

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.width > 0
        && a.height > 0
        && b.width > 0
        && b.height > 0
        && a.x < b.x + b.width
        && a.x + a.width > b.x
        && a.y < b.y + b.height
        && a.y + a.height > b.y
}

fn sample_families(count: usize) -> Vec<FamilyEntry> {
    (0..count)
        .map(|i| FamilyEntry {
            id: (i as u32) + 100,
            name: format!("Family{i}"),
            funds: 20_000 + (i as i32) * 1_000,
            friends: i as i32,
            magic_coins: (i as i32) * 50,
            members: vec![FamilyMemberPortrait {
                name: format!("Sim{i}"),
                portrait: Some(Image {
                    width: 16,
                    height: 16,
                    rgba: [180, 140, 110, 255].repeat(16 * 16),
                }),
            }],
        })
        .collect()
}

fn synthetic_strings() -> FamilyBinStrings {
    FamilyBinStrings {
        entries: (0..20).map(|i| format!("fb_str_{i}")).collect(),
    }
}

#[test]
fn native_and_compact_layouts_have_zero_overlaps() {
    for (w, h) in [
        (800u32, 600u32),
        (1024, 768),
        (640, 480),
        (600, 480),
        (500, 480),
    ] {
        for mode in [FamilyBinMode::Standard, FamilyBinMode::MagicTown] {
            let layout = FamilyBinLayout::compute(w, h, 10, 2, mode);
            assert!(layout.visible_rows >= 1 && layout.visible_rows <= VISIBLE_ROWS);
            assert!(
                layout.scrollbar.is_some(),
                "10 families need a scrollbar at {w}x{h}"
            );

            // Collect all interactive rects and verify strict pairwise disjointness
            // and containment within viewport.
            let mut all_rects: Vec<Rect> = Vec::new();
            all_rects.extend(layout.row_rects.iter().copied());
            all_rects.extend(layout.buttons.iter().map(|&(_, r)| r));
            if let Some(sb) = layout.scrollbar {
                all_rects.push(sb.up_arrow);
                all_rects.push(sb.down_arrow);
                all_rects.push(sb.track);
            }
            for (i, &r) in all_rects.iter().enumerate() {
                assert!(r.width > 0 && r.height > 0, "empty rect {i} at {w}x{h}");
                assert!(
                    r.x >= 0 && r.y >= 0 && r.x + r.width <= w as i32 && r.y + r.height <= h as i32,
                    "rect {i} ({r:?}) outside {w}x{h}"
                );
                for (j, &other) in all_rects.iter().enumerate().skip(i + 1) {
                    assert!(
                        !rects_overlap(r, other),
                        "rects {i} ({r:?}) and {j} ({other:?}) overlap at {w}x{h}"
                    );
                }
            }
        }
    }

    // Native 800x600 exact coordinates check (`0x563284..0x5632f9`).
    let native = FamilyBinLayout::compute(800, 600, 3, 0, FamilyBinMode::Standard);
    assert!(
        native.scrollbar.is_none(),
        "3 families do not show scrollbar"
    );
    assert_eq!(
        native.row_rects[0],
        Rect::new(41, 76, ROW_WIDTH, ROW_HEIGHT)
    );
    assert_eq!(
        native.row_rects[5],
        Rect::new(41, 76 + 5 * ROW_HEIGHT, ROW_WIDTH, ROW_HEIGHT)
    );
    assert_eq!(
        native.button_rect(FamilyBinButton::CreateNewFamily),
        Some(Rect::new(322, 530, 92, 62))
    );
    assert_eq!(
        native.button_rect(FamilyBinButton::DeleteFamily),
        Some(Rect::new(414, 530, 92, 62))
    );
    assert_eq!(
        native.button_rect(FamilyBinButton::MoveInFamily),
        Some(Rect::new(506, 530, 164, 62))
    );
    // The shell's Export button sits right of Move In, on screen.
    assert_eq!(
        native.button_rect(FamilyBinButton::ExportFamily),
        Some(Rect::new(676, 530, 100, 62))
    );
    assert_eq!(native.buttons.len(), FamilyBinButton::ALL.len());
}

#[test]
fn selection_buttons_double_click_and_empty_slots() {
    let families = sample_families(3);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, view.mode);
    let mut bin = FamilyBin::new();

    let click_btn = |bin: &mut FamilyBin, btn: FamilyBinButton| {
        let r = layout.button_rect(btn).unwrap();
        let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
        assert_eq!(bin.press(cx, cy, size, &view), None);
        bin.release(cx, cy, size, &view)
    };

    // Without selection, Delete and MoveIn are disabled; Create & Cancel work.
    assert_eq!(click_btn(&mut bin, FamilyBinButton::DeleteFamily), None);
    assert_eq!(click_btn(&mut bin, FamilyBinButton::MoveInFamily), None);
    assert_eq!(click_btn(&mut bin, FamilyBinButton::ExportFamily), None);
    assert_eq!(
        click_btn(&mut bin, FamilyBinButton::CreateNewFamily),
        Some(FamilyBinCommand::CreateNewFamily)
    );
    assert_eq!(
        click_btn(&mut bin, FamilyBinButton::Cancel),
        Some(FamilyBinCommand::Cancel)
    );

    // Clicking empty slot #4 (index 4 >= len 3) selects nothing.
    let empty_row = layout.row_rects[4];
    assert_eq!(
        bin.press(empty_row.x + 20, empty_row.y + 20, size, &view),
        None
    );
    assert_eq!(bin.selected_index(&families), None);

    // Clicking populated row #2 selects Family2 (id 102).
    let row2 = layout.row_rects[2];
    assert_eq!(
        bin.press(row2.x + 20, row2.y + 20, size, &view),
        Some(FamilyBinCommand::SelectFamily(102))
    );
    assert_eq!(bin.selected_index(&families), Some(2));
    assert_eq!(bin.selected_id(), Some(102));
    assert_eq!(
        click_btn(&mut bin, FamilyBinButton::MoveInFamily),
        Some(FamilyBinCommand::MoveInFamily(102))
    );
    assert_eq!(
        click_btn(&mut bin, FamilyBinButton::DeleteFamily),
        Some(FamilyBinCommand::DeleteFamily(102))
    );
    assert_eq!(
        click_btn(&mut bin, FamilyBinButton::ExportFamily),
        Some(FamilyBinCommand::ExportFamily(102))
    );
    // A press that leaves Export before the release does nothing.
    let export = layout.button_rect(FamilyBinButton::ExportFamily).unwrap();
    assert_eq!(bin.press(export.x + 5, export.y + 5, size, &view), None);
    assert_eq!(bin.release(export.x - 20, export.y + 5, size, &view), None);

    // Removing a preceding row keeps selection pinned to stable ID 102 (never retargets!).
    let shifted: Vec<FamilyEntry> = families[1..].to_vec(); // ids 101, 102
    let shifted_view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &shifted,
    };
    assert_eq!(bin.selected_index(&shifted), Some(1));
    let del_r = layout.button_rect(FamilyBinButton::DeleteFamily).unwrap();
    let (dx, dy) = (del_r.x + del_r.width / 2, del_r.y + del_r.height / 2);
    assert_eq!(bin.press(dx, dy, size, &shifted_view), None);
    assert_eq!(
        bin.release(dx, dy, size, &shifted_view),
        Some(FamilyBinCommand::DeleteFamily(102))
    );

    // Removing the selected household itself clears selection so Delete does nothing.
    let without_102: Vec<FamilyEntry> = vec![families[0].clone(), families[1].clone()];
    let without_view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &without_102,
    };
    assert_eq!(bin.press(dx, dy, size, &without_view), None);
    assert_eq!(bin.release(dx, dy, size, &without_view), None);
    assert_eq!(bin.selected_id(), None);

    // Double-clicking row #1 immediately emits MoveInFamily(101).
    let row1 = layout.row_rects[1];
    assert_eq!(
        bin.double_click(row1.x + 20, row1.y + 20, size, &view),
        Some(FamilyBinCommand::MoveInFamily(101))
    );
    assert_eq!(bin.selected_index(&families), Some(1));

    // Escape cancels cleanly.
    assert_eq!(bin.cancel(), FamilyBinCommand::Cancel);
}

#[test]
fn scrolling_arrows_track_drag_and_list_shrink() {
    let families = sample_families(10);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let mut bin = FamilyBin::new();

    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, view.mode);
    let sb = layout.scrollbar.unwrap();

    // Down arrow increments scroll_offset.
    bin.press(
        sb.down_arrow.x + sb.down_arrow.width / 2,
        sb.down_arrow.y + sb.down_arrow.height / 2,
        size,
        &view,
    );
    assert_eq!(bin.scroll_offset(), 1);

    // Clicking slot 0 now selects family index 1 (id 101).
    let row0 = layout.row_rects[0];
    assert_eq!(
        bin.press(row0.x + 30, row0.y + 30, size, &view),
        Some(FamilyBinCommand::SelectFamily(101))
    );

    // Up arrow decrements scroll_offset back to 0.
    bin.press(
        sb.up_arrow.x + sb.up_arrow.width / 2,
        sb.up_arrow.y + sb.up_arrow.height / 2,
        size,
        &view,
    );
    assert_eq!(bin.scroll_offset(), 0);

    // Track click below thumb pages down and clamps at max (10 - 6 = 4).
    bin.press(
        sb.track.x + sb.track.width / 2,
        sb.track.y + sb.track.height - 4,
        size,
        &view,
    );
    assert_eq!(bin.scroll_offset(), 4);

    // Drag thumb back to top.
    let layout_bottom = FamilyBinLayout::compute(800, 600, families.len(), 4, view.mode);
    let sb_b = layout_bottom.scrollbar.unwrap();
    bin.press(sb_b.thumb.x + 4, sb_b.thumb.y + 4, size, &view);
    bin.hover(sb_b.thumb.x + 4, sb_b.track.y, size, &view);
    bin.release(sb_b.thumb.x + 4, sb_b.track.y, size, &view);
    assert_eq!(bin.scroll_offset(), 0);

    // Wheel scroll and sync after shrinking list.
    bin.scroll(100, families.len(), VISIBLE_ROWS);
    assert_eq!(bin.scroll_offset(), 4);
    bin.select(Some(9), &families);
    bin.sync(&families[..3], VISIBLE_ROWS);
    assert_eq!(bin.selected_id(), None);
    assert_eq!(bin.scroll_offset(), 0);
}

#[test]
fn tiny_and_extreme_viewports_do_not_overlap_or_overflow() {
    // 190x240 Magic Town: column headers must not overlap.
    let tiny = FamilyBinLayout::compute(190, 240, 10, 0, FamilyBinMode::MagicTown);
    for i in 0..tiny.headers.len() {
        for j in (i + 1)..tiny.headers.len() {
            assert!(
                !rects_overlap(tiny.headers[i].1, tiny.headers[j].1),
                "headers overlap at 190x240: {:?} vs {:?}",
                tiny.headers[i],
                tiny.headers[j]
            );
        }
    }
    // 190x110: scrollbar either stays absent or leaves draggable travel.
    let short = FamilyBinLayout::compute(190, 110, 10, 0, FamilyBinMode::Standard);
    if let Some(sb) = short.scrollbar {
        assert!(sb.thumb.height < sb.track.height);
        assert!(!rects_overlap(sb.up_arrow, sb.track));
        assert!(!rects_overlap(sb.down_arrow, sb.track));
    }
    // Extreme width u32::MAX must not overflow in debug builds.
    let _ = FamilyBinLayout::compute(u32::MAX, 599, 10, 0, FamilyBinMode::MagicTown);
}

#[test]
fn magic_town_mode_and_zero_size_frame_safety() {
    let layout = FamilyBinLayout::compute(800, 600, 2, 0, FamilyBinMode::MagicTown);
    assert!(
        layout
            .headers
            .iter()
            .any(|&(h, _)| h == ColumnHeader::MagicCoins)
    );

    let families = sample_families(2);
    let view = FamilyBinView {
        mode: FamilyBinMode::MagicTown,
        families: &families,
    };
    let bin = FamilyBin::new();
    let art = Art::default();
    let strings = synthetic_strings();
    let mut zero = Frame::new(0, 0, [0, 0, 0]);
    let zero_layout = bin.draw(&mut zero, &view, &art, &strings);
    assert_eq!(zero_layout.visible_rows, 0);
}

#[test]
fn install_family_bin_art_strings_and_rendering() {
    let Some(install) = install() else { return };
    let ui = UiGraphics::open(&install).unwrap();
    let art = load_art(&ui, 1).unwrap();
    assert!(
        art.missing.is_empty(),
        "missing family bin resources: {:?}",
        art.missing
    );
    assert!(art.font(16).is_some(), "variablesans_16 should load");
    assert_eq!(art.image(art_id::PICK_BKG).unwrap().width, 800);
    assert_eq!(art.image(art_id::PICK_BKG).unwrap().height, 600);
    assert_eq!(art.image(art_id::ITEM_BKG).unwrap().width, 690);
    assert_eq!(art.image(art_id::ITEM_BKG).unwrap().height, 204);

    let strings = FamilyBinStrings::load(&install, 1).unwrap();
    assert!(strings.entries.len() >= 18);
    assert!(!strings.title().is_empty());
    assert!(!strings.cancel_label().is_empty());

    let families = sample_families(9);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let mut bin = FamilyBin::new();
    bin.select(Some(2), &families);

    // Hover Create button to verify tooltip rendering too.
    let layout_preview = FamilyBinLayout::compute(800, 600, families.len(), 0, view.mode);
    let create_r = layout_preview
        .button_rect(FamilyBinButton::CreateNewFamily)
        .unwrap();
    bin.hover(
        create_r.x + create_r.width / 2,
        create_r.y + create_r.height / 2,
        [800, 600],
        &view,
    );

    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    let layout = bin.draw(&mut frame, &view, &art, &strings);
    assert!(layout.scrollbar.is_some());

    // Selected row 2 must render bright cyan pixels (`[0, 255, 255]`) matching 10-family-selected.png.
    let f = &frame;
    let row2 = layout.row_rects[2];
    let cyan_count = (row2.y..(row2.y + row2.height))
        .flat_map(|y| (row2.x..(row2.x + row2.width)).map(move |x| f.pixel(x, y).unwrap()))
        .filter(|&[r, g, b]| r < 32 && g > 200 && b > 200)
        .count();
    assert!(
        cyan_count > 100,
        "selected family row should have cyan highlight & ink, got {cyan_count}"
    );

    // Cream tooltip must render above the hovered Create button.
    let tooltip_cream = (480..540)
        .flat_map(|y| (220..520).map(move |x| f.pixel(x, y).unwrap()))
        .filter(|&px| px == [255, 255, 230])
        .count();
    assert!(
        tooltip_cream > 100,
        "hovering Create button should render cream tooltip, got {tooltip_cream}"
    );

    // Magic Town variant renders cleanly with `PickBkgMagic.bmp`.
    let magic_view = FamilyBinView {
        mode: FamilyBinMode::MagicTown,
        families: &families[..3],
    };
    let mut magic_frame = Frame::new(800, 600, [0, 0, 0]);
    bin.draw(&mut magic_frame, &magic_view, &art, &strings);
    assert_ne!(frame.rgb(), magic_frame.rgb());
}

fn cell(rgb: [u8; 3]) -> Image {
    let mut cell = Image {
        width: PORTRAIT_CELL,
        height: PORTRAIT_CELL,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(45 * 45),
    };
    // A keyed corner, as the atlas is keyed (0x4e711e).
    cell.rgba[..4].copy_from_slice(&[0, 0, 0, 0]);
    cell
}

#[test]
fn a_hovered_member_shows_its_hover_cell_and_cells_draw_one_to_one() {
    let mut families = sample_families(2);
    families[0].members = vec![
        FamilyMemberPortrait {
            name: "A".into(),
            portrait: Some(cell([200, 10, 10])),
        },
        FamilyMemberPortrait {
            name: "B".into(),
            portrait: Some(cell([10, 200, 10])),
        },
    ];
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, FamilyBinMode::Standard);
    let row = layout.row_rects[0];
    // The members' buttons: from (110, 14) in the row, 48 apart, 45 wide
    // and cut at the row's bottom (68 high natively, 0x542c4a).
    let first = [row.x + 110, row.y + 14];

    let mut bin = FamilyBin::new();
    assert_eq!(bin.hovered_member(), None);
    bin.hover(first[0] + 20, first[1] + 20, size, &view);
    assert_eq!(bin.hovered_member(), Some((0, 0)));
    assert_eq!(bin.member_cell(0, 0), member_cell::HOVERED);
    assert_eq!(bin.member_cell(0, 1), member_cell::NORMAL);
    bin.hover(first[0] + 48 + 44, row.y + row.height - 1, size, &view);
    assert_eq!(bin.hovered_member(), Some((0, 1)));
    // The 3-pixel gap between buttons is no member's.
    bin.hover(first[0] + 46, first[1] + 20, size, &view);
    assert_eq!(bin.hovered_member(), None);
    bin.hover(first[0] + 20, first[1] + 20, size, &view);
    bin.clear_pointer();
    assert_eq!(bin.hovered_member(), None);

    // A press dragged off the button is dropped with the hover
    // (0x5e475c → 0x5e480a(0)): cell 0 while still held.
    bin.press(first[0] + 20, first[1] + 20, size, &view);
    bin.hover(first[0] + 20, first[1] + 20, size, &view);
    assert_eq!(bin.member_cell(0, 0), member_cell::HOVERED);
    bin.hover(10, 10, size, &view);
    assert_eq!(bin.member_cell(0, 0), member_cell::NORMAL);
    bin.release(10, 10, size, &view);

    // A 45×45 cell is the button's whole picture: 1:1, keyed, no frame,
    // 6 below the button's top ((68 - 45) / 2 - 5, 0x542cd4..0x542ced).
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    bin.draw(&mut frame, &view, &Art::default(), &synthetic_strings());
    let cell_y = first[1] + 6;
    assert_eq!(frame.pixel(first[0] + 1, cell_y), Some([200, 10, 10]));
    assert_eq!(frame.pixel(first[0] + 44, cell_y + 44), Some([200, 10, 10]));
    assert_ne!(frame.pixel(first[0] + 1, cell_y - 1), Some([200, 10, 10]));
    assert_ne!(frame.pixel(first[0], cell_y), Some([200, 10, 10]));
    assert_eq!(frame.pixel(first[0] + 48, cell_y + 1), Some([10, 200, 10]));
}

#[test]
fn scrolling_drops_the_member_hover() {
    let families = sample_families(VISIBLE_ROWS + 3);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, FamilyBinMode::Standard);
    let row = layout.row_rects[1];
    let mut bin = FamilyBin::new();
    bin.hover(row.x + 120, row.y + 30, size, &view);
    assert_eq!(bin.hovered_member(), Some((1, 0)));
    // The row under the pointer now holds family 2: family 1's button is
    // no longer under it.
    bin.scroll(1, families.len(), layout.visible_rows);
    assert_eq!(bin.hovered_member(), None);
    assert_eq!(bin.member_cell(1, 0), member_cell::NORMAL);

    // A family that is gone takes its hover with it.
    let row = layout.row_rects[0];
    let mut bin = FamilyBin::new();
    bin.hover(row.x + 120, row.y + 30, size, &view);
    assert_eq!(bin.hovered_member(), Some((0, 0)));
    bin.sync(&[], layout.visible_rows);
    assert_eq!(bin.hovered_member(), None);
}

/// Draws `bin` into a `size` frame with no art.
fn drawn(bin: &FamilyBin, view: &FamilyBinView<'_>, size: [u32; 2]) -> Frame {
    let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
    bin.draw(&mut frame, view, &Art::default(), &synthetic_strings());
    frame
}

fn same_pixels(a: &Frame, b: &Frame) -> bool {
    a.width() == b.width()
        && a.height() == b.height()
        && (0..a.height() as i32)
            .all(|y| (0..a.width() as i32).all(|x| a.pixel(x, y) == b.pixel(x, y)))
}

#[test]
fn a_resize_under_a_still_pointer_measures_the_hover_again() {
    let families = sample_families(3);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let small = [800, 600];
    let large = [1280, 960];
    let old = FamilyBinLayout::compute(800, 600, families.len(), 0, FamilyBinMode::Standard);
    let new = FamilyBinLayout::compute(1280, 960, families.len(), 0, FamilyBinMode::Standard);
    // The first member's button in the 800×600 layout.
    let point = [old.row_rects[0].x + 130, old.row_rects[0].y + 30];

    // What a pointer at `point` is over in each layout.
    let mut at_small = FamilyBin::new();
    at_small.hover(point[0], point[1], small, &view);
    assert_eq!(at_small.hovered_member(), Some((0, 0)));
    let mut at_large = FamilyBin::new();
    at_large.hover(point[0], point[1], large, &view);
    assert_ne!(
        at_large.hovered_member(),
        Some((0, 0)),
        "the rows move when the window grows"
    );
    assert_ne!(old.row_rects[0], new.row_rects[0]);

    // The window grows under the still pointer. The draw already shows
    // what the pointer is over now, not the row it was over.
    let mut bin = at_small.clone();
    assert!(same_pixels(
        &drawn(&bin, &view, large),
        &drawn(&at_large, &view, large)
    ));
    // `relayout` brings the stored hover along, and says it changed.
    assert!(bin.relayout(large, &view));
    assert_eq!(bin.hovered_member(), at_large.hovered_member());
    assert!(!bin.relayout(large, &view), "nothing moved this time");
    // And back again.
    assert!(same_pixels(
        &drawn(&bin, &view, small),
        &drawn(&at_small, &view, small)
    ));
    assert!(bin.relayout(small, &view));
    assert_eq!(bin.hovered_member(), Some((0, 0)));

    // Over a button: the tooltip and the hover cell follow the button.
    let cancel = old.button_rect(FamilyBinButton::Cancel).unwrap();
    let point = [cancel.x + 2, cancel.y + 2];
    let mut bin = FamilyBin::new();
    bin.hover(point[0], point[1], small, &view);
    let mut fresh = FamilyBin::new();
    fresh.hover(point[0], point[1], large, &view);
    assert!(same_pixels(
        &drawn(&bin, &view, large),
        &drawn(&fresh, &view, large)
    ));

    // A press after the resize, with no move between, is measured in the
    // new layout too.
    let mut bin = at_small.clone();
    let _ = bin.press(point[0], point[1], large, &view);
    let mut fresh = FamilyBin::new();
    let _ = fresh.press(point[0], point[1], large, &view);
    assert_eq!(bin.hovered_member(), fresh.hovered_member());
    assert!(same_pixels(
        &drawn(&bin, &view, large),
        &drawn(&fresh, &view, large)
    ));

    // With the pointer gone there is nothing to measure.
    let mut bin = at_small.clone();
    bin.clear_pointer();
    assert!(!bin.relayout(large, &view));
    assert_eq!(bin.hovered_member(), None);
}

#[test]
fn a_wheel_scroll_keeps_the_row_hover_on_the_row_under_the_pointer() {
    let families = sample_families(VISIBLE_ROWS + 2);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, FamilyBinMode::Standard);
    let row = layout.row_rects[1];
    // On the row, clear of the members' buttons.
    let point = [row.x + row.width - 60, row.y + row.height / 2];

    let mut bin = FamilyBin::new();
    bin.hover(point[0], point[1], size, &view);
    // The host's wheel: a scroll with no pointer move.
    bin.scroll(1, families.len(), layout.visible_rows);
    let mut fresh = FamilyBin::new();
    fresh.scroll(1, families.len(), layout.visible_rows);
    fresh.hover(point[0], point[1], size, &view);
    assert!(same_pixels(
        &drawn(&bin, &view, size),
        &drawn(&fresh, &view, size)
    ));
    // Back up again.
    bin.scroll(-1, families.len(), layout.visible_rows);
    let mut fresh = FamilyBin::new();
    fresh.hover(point[0], point[1], size, &view);
    assert!(same_pixels(
        &drawn(&bin, &view, size),
        &drawn(&fresh, &view, size)
    ));

    // The list shrinks until the slot under the pointer is empty: no row
    // is hovered.
    let last = layout.row_rects[layout.visible_rows - 1];
    let point = [last.x + last.width - 60, last.y + last.height / 2];
    let mut bin = FamilyBin::new();
    bin.scroll(2, families.len(), layout.visible_rows);
    bin.hover(point[0], point[1], size, &view);
    let fewer = &families[..VISIBLE_ROWS - 1];
    let shrunk = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: fewer,
    };
    bin.sync(fewer, layout.visible_rows);
    assert_eq!(bin.scroll_offset(), 0);
    let mut fresh = FamilyBin::new();
    fresh.hover(point[0], point[1], size, &shrunk);
    assert!(same_pixels(
        &drawn(&bin, &shrunk, size),
        &drawn(&fresh, &shrunk, size)
    ));
}

#[test]
fn a_list_scrolled_in_a_short_window_draws_and_hits_the_same_rows_in_a_taller_one() {
    let families = sample_families(VISIBLE_ROWS + 3);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let (short, tall) = ([800, 400], [800, 600]);
    let compact = FamilyBinLayout::compute(800, 400, families.len(), 0, view.mode);
    let native = FamilyBinLayout::compute(800, 600, families.len(), 0, view.mode);
    assert!(compact.visible_rows < native.visible_rows);
    let row = native.row_rects[0];
    let point = [row.x + row.width - 60, row.y + row.height / 2];

    // Scrolled to the bottom in the short window, with the pointer on it.
    let mut bin = FamilyBin::new();
    bin.scroll(100, families.len(), compact.visible_rows);
    bin.hover(point[0], point[1], short, &view);
    // In the tall window the list can only go to `len - rows`: drawn there,
    // with the row under the pointer lit, before any event clamps it.
    let max = families.len() - native.visible_rows;
    assert!(bin.scroll_offset() > max);
    let mut fresh = FamilyBin::new();
    fresh.scroll(max as i32, families.len(), native.visible_rows);
    fresh.hover(point[0], point[1], tall, &view);
    assert!(same_pixels(
        &drawn(&bin, &view, tall),
        &drawn(&fresh, &view, tall)
    ));
    // And the first drawn row is the one a press selects.
    assert_eq!(
        bin.press(point[0], point[1], tall, &view),
        Some(FamilyBinCommand::SelectFamily(families[max].id))
    );
}

#[test]
fn a_thumb_drag_ends_with_the_row_under_the_release_hovered() {
    let families = sample_families(VISIBLE_ROWS + 6);
    let view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &families,
    };
    let size = [800, 600];
    let layout = FamilyBinLayout::compute(800, 600, families.len(), 0, view.mode);
    let sb = layout.scrollbar.unwrap();
    let grab = [sb.thumb.x + sb.thumb.width / 2, sb.thumb.y + 2];

    let mut bin = FamilyBin::new();
    bin.hover(grab[0], grab[1], size, &view);
    assert_eq!(bin.press(grab[0], grab[1], size, &view), None);
    // Dragged down by a row's worth of track, then across onto a row: the
    // moves scroll the list and hover nothing.
    let row = layout.row_rects[1];
    let at = [row.x + row.width - 60, row.y + row.height / 2];
    bin.hover(grab[0], grab[1] + 40, size, &view);
    bin.hover(at[0], grab[1] + 40, size, &view);
    assert!(bin.scroll_offset() > 0);
    let offset = bin.scroll_offset();
    // Released over the row: the bin hovers it, like a fresh pointer there.
    let _ = bin.release(at[0], grab[1] + 40, size, &view);
    let mut fresh = FamilyBin::new();
    fresh.scroll(offset as i32, families.len(), layout.visible_rows);
    fresh.hover(at[0], grab[1] + 40, size, &view);
    assert!(same_pixels(
        &drawn(&bin, &view, size),
        &drawn(&fresh, &view, size)
    ));
}

#[test]
fn relayout_reports_a_hover_the_shrunk_list_moved() {
    let size = [800, 600];
    let long = sample_families(VISIBLE_ROWS + 3);
    let short = sample_families(VISIBLE_ROWS);
    let long_view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &long,
    };
    let short_view = FamilyBinView {
        mode: FamilyBinMode::Standard,
        families: &short,
    };
    let layout = FamilyBinLayout::compute(800, 600, long.len(), 0, long_view.mode);
    let row = layout.row_rects[0];
    let point = [row.x + row.width - 60, row.y + row.height / 2];

    // Scrolled to the bottom, the pointer on the top row (the fourth
    // family).
    let mut bin = FamilyBin::new();
    bin.scroll(100, long.len(), layout.visible_rows);
    assert_eq!(bin.scroll_offset(), 3);
    bin.hover(point[0], point[1], size, &long_view);
    // The list shrinks to fit: it scrolls back to the top, and the row under
    // the pointer is now the first family. `relayout` says the hover moved.
    assert!(bin.relayout(size, &short_view));
    assert!(!bin.relayout(size, &short_view));
    let mut fresh = FamilyBin::new();
    fresh.hover(point[0], point[1], size, &short_view);
    assert!(same_pixels(
        &drawn(&bin, &short_view, size),
        &drawn(&fresh, &short_view, size)
    ));
}
