//! Unit and Complete Collection install tests for [`sims_ui::album`].

use crate::common::install_dir as install;
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_formats::bitmap::Image;
use sims_ui::album::{
    AlbumCommand, AlbumEntry, AlbumKey, AlbumSnapshot, AlbumStrings, EditFocus, PhotoAlbumDialog,
    PhotoId, load_art,
};
use sims_ui::art::Art;
use sims_ui::dialog::CARET_BLINK_US;
use sims_ui::frame::{Frame, Rect};

fn center(r: Rect) -> [i32; 2] {
    [r.x + r.width / 2, r.y + r.height / 2]
}

fn click(
    dialog: &mut PhotoAlbumDialog,
    rect: Rect,
    screen: [i32; 2],
    snapshot: &AlbumSnapshot,
) -> Vec<AlbumCommand> {
    let pos = center(rect);
    assert!(dialog.handle_pointer_down(pos, screen, snapshot));
    dialog.handle_pointer_up(pos, screen, snapshot)
}

fn solid_image(width: u32, height: u32, rgb: [u8; 3]) -> Image {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width,
        height,
        rgba: pixels,
    }
}

fn sample_snapshot() -> AlbumSnapshot {
    AlbumSnapshot {
        family_name: "TestFamily".to_owned(),
        entries: vec![
            AlbumEntry {
                id: PhotoId(10),
                title: "First Day".to_owned(),
                caption: "Moved into the starter lot.".to_owned(),
                image: Some(solid_image(64, 48, [200, 80, 60])),
                sim_day: Some(1),
            },
            AlbumEntry {
                id: PhotoId(20),
                title: "Dinner Party".to_owned(),
                caption: "Neighbors visited for supper and music.".to_owned(),
                image: Some(solid_image(48, 64, [60, 180, 90])),
                sim_day: Some(3),
            },
            AlbumEntry {
                id: PhotoId(30),
                title: "Garden".to_owned(),
                caption: "Planted hedges along the front walk.".to_owned(),
                image: None,
                sim_day: Some(5),
            },
        ],
    }
}

#[test]
fn browse_prev_next_first_last() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    assert!(!dialog.is_open());

    dialog.open(&snapshot);
    assert!(dialog.is_open());
    assert_eq!(dialog.selected_id(), Some(PhotoId(10)));
    assert_eq!(dialog.draft_title(), "First Day");

    let layout = dialog.layout(screen[0], screen[1]);

    // Prev/First disabled on index 0
    assert!(click(&mut dialog, layout.btn_prev, screen, &snapshot).is_empty());
    assert!(click(&mut dialog, layout.btn_first, screen, &snapshot).is_empty());

    // Next -> index 1 (PhotoId(20))
    assert_eq!(
        click(&mut dialog, layout.btn_next, screen, &snapshot),
        vec![AlbumCommand::SelectEntry(PhotoId(20))]
    );
    assert_eq!(dialog.selected_id(), Some(PhotoId(20)));
    assert_eq!(dialog.draft_title(), "Dinner Party");

    // Last -> index 2 (PhotoId(30))
    assert_eq!(
        click(&mut dialog, layout.btn_last, screen, &snapshot),
        vec![AlbumCommand::SelectEntry(PhotoId(30))]
    );
    assert_eq!(dialog.selected_id(), Some(PhotoId(30)));
    assert!(click(&mut dialog, layout.btn_next, screen, &snapshot).is_empty());

    // First -> PhotoId(10)
    assert_eq!(
        click(&mut dialog, layout.btn_first, screen, &snapshot),
        vec![AlbumCommand::SelectEntry(PhotoId(10))]
    );
    assert_eq!(dialog.selected_id(), Some(PhotoId(10)));
}

#[test]
fn the_well_holds_the_shown_photos_caption_and_edits_it() {
    let screen = [800, 600];
    let art = Art::default();
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    dialog.select_entry(&snapshot, PhotoId(20));
    let layout = dialog.layout(screen[0], screen[1]);
    assert_eq!(
        native_rel(layout.caption_box, screen),
        (90, 435, 520, 72),
        "the caption control sits in the well"
    );
    assert_eq!(
        dialog.draft_caption(),
        "Neighbors visited for supper and music."
    );

    // A click anywhere in the well edits the caption; it never chooses
    // another photo.
    for point in [
        [layout.caption_box.x + 4, layout.caption_box.y + 4],
        [layout.caption_box.x + 300, layout.caption_box.y + 36],
        [
            layout.caption_box.x + layout.caption_box.width - 4,
            layout.caption_box.y + layout.caption_box.height - 4,
        ],
    ] {
        assert!(dialog.handle_pointer_down(point, screen, &snapshot));
        assert!(
            dialog
                .handle_pointer_up(point, screen, &snapshot)
                .is_empty()
        );
        assert_eq!(dialog.selected_id(), Some(PhotoId(20)));
        assert_eq!(dialog.focus(), Some(EditFocus::Caption));
    }
    for ch in " Again.".chars() {
        dialog.handle_key(AlbumKey::Char(ch), screen, &snapshot, &art);
    }
    let mut frame = Frame::new(800, 600, [20, 30, 50]);
    dialog.draw(&mut frame, &snapshot, &art);

    // Previous writes the caption back to the shown photo before moving.
    assert_eq!(
        click(&mut dialog, layout.btn_prev, screen, &snapshot),
        vec![
            AlbumCommand::UpdateEntryText {
                id: PhotoId(20),
                title: "Dinner Party".to_owned(),
                caption: "Neighbors visited for supper and music. Again.".to_owned(),
            },
            AlbumCommand::SelectEntry(PhotoId(10)),
        ]
    );
    assert_eq!(dialog.draft_caption(), "Moved into the starter lot.");
}

#[test]
fn edit_title_and_wrapped_caption_and_auto_commit_on_nav_or_done() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let art = Art::default();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);

    // Focus title box and append text
    assert!(click(&mut dialog, layout.title_box, screen, &snapshot).is_empty());
    assert_eq!(dialog.focus(), Some(EditFocus::Title));
    for ch in "!".chars() {
        assert!(
            dialog
                .handle_key(AlbumKey::Char(ch), screen, &snapshot, &art)
                .is_empty()
        );
    }
    assert!(dialog.is_dirty());
    assert_eq!(dialog.draft_title(), "First Day!");

    // Tab moves focus to Caption; type newline + multi-word wrapped line
    assert!(
        dialog
            .handle_key(AlbumKey::Tab, screen, &snapshot, &art)
            .is_empty()
    );
    assert_eq!(dialog.focus(), Some(EditFocus::Caption));
    dialog.handle_key(AlbumKey::Enter, screen, &snapshot, &art);
    for ch in "Second line with wrapping words for testing.".chars() {
        dialog.handle_key(AlbumKey::Char(ch), screen, &snapshot, &art);
    }
    assert!(dialog.draft_caption().contains('\n'));

    // Switching to Next auto-commits UpdateEntryText before SelectEntry
    let cmds = click(&mut dialog, layout.btn_next, screen, &snapshot);
    assert_eq!(cmds.len(), 2);
    assert_eq!(
        cmds[0],
        AlbumCommand::UpdateEntryText {
            id: PhotoId(10),
            title: "First Day!".to_owned(),
            caption: "Moved into the starter lot.\nSecond line with wrapping words for testing."
                .to_owned(),
        }
    );
    assert_eq!(cmds[1], AlbumCommand::SelectEntry(PhotoId(20)));
    assert!(!dialog.is_dirty());

    // Edit entry 20 title and commit via Done -> emits [UpdateEntryText, Close]
    click(&mut dialog, layout.title_box, screen, &snapshot);
    dialog.handle_key(AlbumKey::Backspace, screen, &snapshot, &art);
    assert!(dialog.is_dirty());
    let done_cmds = click(&mut dialog, layout.btn_done, screen, &snapshot);
    assert_eq!(
        done_cmds,
        vec![
            AlbumCommand::UpdateEntryText {
                id: PhotoId(20),
                title: "Dinner Part".to_owned(),
                caption: "Neighbors visited for supper and music.".to_owned(),
            },
            AlbumCommand::Close,
        ]
    );
    assert!(!dialog.is_open());
}

#[test]
fn reorder_and_two_step_delete_confirmation() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);

    // Reorder: MoveEarlier disabled at index 0, MoveLater moves 10 -> index 1
    assert!(click(&mut dialog, layout.btn_move_earlier, screen, &snapshot).is_empty());
    assert_eq!(
        click(&mut dialog, layout.btn_move_later, screen, &snapshot),
        vec![AlbumCommand::MoveEntry {
            id: PhotoId(10),
            new_index: 1,
        }]
    );

    // Clicking Delete enters inline confirmation without emitting DeleteEntry yet
    assert!(click(&mut dialog, layout.btn_delete, screen, &snapshot).is_empty());
    assert_eq!(dialog.pending_delete(), Some(PhotoId(10)));

    // Clicking No cancels delete
    assert!(click(&mut dialog, layout.btn_confirm_no, screen, &snapshot).is_empty());
    assert_eq!(dialog.pending_delete(), None);

    // Clicking Delete then Yes emits DeleteEntry(PhotoId(10))
    assert!(click(&mut dialog, layout.btn_delete, screen, &snapshot).is_empty());
    assert_eq!(
        click(&mut dialog, layout.btn_confirm_yes, screen, &snapshot),
        vec![AlbumCommand::DeleteEntry(PhotoId(10))]
    );
    assert_eq!(dialog.pending_delete(), None);
}

#[test]
fn press_bound_pointer_guard_rejects_drag_off() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);

    // Press on Next, release on Done -> neither fires
    assert!(dialog.handle_pointer_down(center(layout.btn_next), screen, &snapshot));
    assert!(
        dialog
            .handle_pointer_up(center(layout.btn_done), screen, &snapshot)
            .is_empty()
    );
    assert!(dialog.is_open());
    assert_eq!(dialog.selected_id(), Some(PhotoId(10)));
}

#[test]
fn draws_empty_and_populated_album_without_panicking_and_blinks_caret() {
    let mut frame = Frame::new(800, 600, [40, 60, 80]);
    let art = Art::default();
    let mut dialog = PhotoAlbumDialog::default();

    // Empty album
    let empty = AlbumSnapshot::default();
    dialog.open(&empty);
    dialog.draw(&mut frame, &empty, &art);

    // Populated album with focused caption & blink cycle
    let snapshot = sample_snapshot();
    dialog.open(&snapshot);
    let layout = dialog.layout(800, 600);
    click(&mut dialog, layout.caption_box, [800, 600], &snapshot);
    dialog.draw(&mut frame, &snapshot, &art);
    dialog.advance_time(CARET_BLINK_US);
    dialog.draw(&mut frame, &snapshot, &art);
}

#[test]
fn loads_complete_collection_art_and_uitext_strings() {
    let Some(path) = install() else {
        return;
    };
    let install = Install::detect(&path).expect("open Complete Collection install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let art = load_art(&ui, 1).expect("load album UIGraphics art");
    for &id in &sims_ui::album::SCRAP_RESOURCES {
        assert!(
            art.image(id).is_some(),
            "Complete Collection must load native Scrapbook bitmap ID {id}"
        );
    }
    let strings = AlbumStrings::load_from_install(&install, 1).expect("load UIText.iff strings");
    let uitext_bytes = std::fs::read(install.file("GameData/UIText.iff").expect("UIText.iff"))
        .expect("read UIText.iff");
    let uitext_iff = sims_formats::iff::Iff::parse(uitext_bytes).expect("parse UIText.iff");
    let scrap_chunk = uitext_iff
        .get(b"STR#", sims_ui::album::SCRAPBOOK_STRINGS)
        .expect("STR# 144");
    let scrap_table = sims_formats::strings::StringTable::parse_chunk(
        uitext_iff.data(scrap_chunk),
        uitext_iff.resource_flags(scrap_chunk),
    )
    .expect("parse STR# 144");

    assert!(!strings.title.is_empty());
    assert!(!strings.done.is_empty());
    assert!(!strings.delete.is_empty());
    assert!(!strings.empty_caption.is_empty());
    assert_eq!(
        strings.delete_confirm_title,
        scrap_table.get(20, 1).expect("STR# 144[20]").trim()
    );
    assert_eq!(
        strings.delete_confirm_body,
        scrap_table.get(21, 1).expect("STR# 144[21]").trim()
    );
    assert_eq!(
        strings.empty_album,
        scrap_table.get(22, 1).expect("STR# 144[22]").trim()
    );
    assert!(!strings.done.starts_with('&'));
    assert!(!strings.delete.starts_with('*'));

    let mut dialog = PhotoAlbumDialog::new(strings);
    let snapshot = sample_snapshot();
    dialog.open(&snapshot);
    let layout = dialog.layout(800, 600);
    let mut frame = Frame::new(800, 600, [20, 40, 60]);
    dialog.draw(&mut frame, &snapshot, &art);

    // Enter delete confirmation and verify both title and full body fit without
    // clipping in both native (800×600) and fallback (640×480) layouts (`0x52b07a..0x52b091`).
    assert!(click(&mut dialog, layout.btn_delete, [800, 600], &snapshot).is_empty());
    assert_eq!(dialog.pending_delete(), Some(PhotoId(10)));
    let body_text = scrap_table.get(21, 1).expect("STR# 144[21]").trim();
    let title_text = scrap_table.get(20, 1).expect("STR# 144[20]").trim();
    let body_w = art.font(9).map_or_else(
        || body_text.chars().count() as i32 * 6,
        |f| f.width(body_text),
    );
    let title_w = art.font(10).map_or_else(
        || title_text.chars().count() as i32 * 6,
        |f| f.width(title_text),
    );
    let native_text_w = layout.btn_confirm_yes.x - layout.confirm_bar.x - 12;
    assert!(
        title_w <= native_text_w && body_w <= native_text_w,
        "native confirm_bar text width ({native_text_w}px) must fit title ({title_w}px) and body ({body_w}px)"
    );
    let fallback_layout = dialog.layout(640, 480);
    assert!(!fallback_layout.native_scrap);
    let fallback_text_w = fallback_layout.btn_confirm_yes.x - fallback_layout.confirm_bar.x - 12;
    assert!(
        title_w <= fallback_text_w && body_w <= fallback_text_w,
        "fallback 640x480 confirm_bar text width ({fallback_text_w}px) must fit title ({title_w}px) and body ({body_w}px)"
    );
    let mut confirm_frame = Frame::new(800, 600, [20, 40, 60]);
    dialog.draw(&mut confirm_frame, &snapshot, &art);
    let confirm_bg = confirm_frame.pixel(layout.confirm_bar.x + 2, layout.confirm_bar.y + 2);
    let body_has_glyphs = (layout.confirm_bar.y + 20
        ..layout.confirm_bar.y + layout.confirm_bar.height - 2)
        .any(|y| {
            (layout.confirm_bar.x + 8..layout.btn_confirm_yes.x - 4)
                .any(|x| confirm_frame.pixel(x, y) != confirm_bg)
        });
    assert!(
        body_has_glyphs,
        "delete confirmation bar must render STR# 144[21] body text below the title"
    );
}

/// The modal-relative rect of `rect` in the 800×600 native layout.
fn native_rel(rect: Rect, screen: [i32; 2]) -> (i32, i32, i32, i32) {
    let dialog = PhotoAlbumDialog::default();
    let modal = dialog.layout(screen[0], screen[1]).modal;
    (rect.x - modal.x, rect.y - modal.y, rect.width, rect.height)
}

#[test]
fn native_layout_puts_done_and_the_caption_where_str_144_does() {
    for screen in [[800, 600], [1024, 768]] {
        let dialog = PhotoAlbumDialog::default();
        let layout = dialog.layout(screen[0], screen[1]);
        assert!(layout.native_scrap);
        // `STR# 144[0]` "(129;512)", not `STR# 141`'s (150, 512).
        assert_eq!(native_rel(layout.btn_done, screen).0, 129);
        assert_eq!(native_rel(layout.btn_done, screen).1, 512);
        // The caption control: entry 15's origin and entry 14's size
        // (`0x52a8e9`, `0x52a921`).
        assert_eq!(native_rel(layout.caption_box, screen), (90, 435, 520, 72));
    }
}

#[test]
fn str_144_holds_the_positions_the_layout_uses() {
    let Some(path) = install() else {
        return;
    };
    let install = Install::detect(&path).expect("open Complete Collection install");
    let bytes = std::fs::read(install.file("GameData/UIText.iff").expect("UIText.iff"))
        .expect("read UIText.iff");
    let iff = sims_formats::iff::Iff::parse(bytes).expect("parse UIText.iff");
    let chunk = iff
        .get(b"STR#", sims_ui::album::SCRAPBOOK_STRINGS)
        .expect("STR# 144");
    let table =
        sims_formats::strings::StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .expect("parse STR# 144");
    let pair = |index: usize| -> (i32, i32) {
        let text = table.get(index, 1).expect("entry");
        let (a, b) = text
            .trim_matches(|c| c == '(' || c == ')')
            .split_once(';')
            .expect("(a;b)");
        (a.trim().parse().unwrap(), b.trim().parse().unwrap())
    };
    let layout = PhotoAlbumDialog::default().layout(800, 600);
    let screen = [800, 600];
    let done = native_rel(layout.btn_done, screen);
    assert_eq!(pair(0), (done.0, done.1), "Done");
    let delete = native_rel(layout.btn_delete, screen);
    assert_eq!(pair(3), (delete.0, delete.1), "Delete");
    let well = native_rel(layout.caption_box, screen);
    assert_eq!(pair(14), (well.2, well.3), "the well's size");
    assert_eq!(pair(15), (well.0, well.1), "the well's origin");
}

#[test]
fn caption_accepts_4096_chars_and_empty_album_clears_focus() {
    assert_eq!(sims_ui::album::MAX_CAPTION_LEN, 4096);
    let screen = [800, 600];
    let art = Art::default();
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);

    // Focus the caption editor and type 4200 chars; it must clamp at 4096.
    click(&mut dialog, layout.caption_box, screen, &snapshot);
    assert_eq!(dialog.focus(), Some(EditFocus::Caption));
    for _ in 0..4200 {
        dialog.handle_key(AlbumKey::Char('x'), screen, &snapshot, &art);
    }
    assert_eq!(
        dialog.draft_caption().chars().count(),
        sims_ui::album::MAX_CAPTION_LEN
    );
    // Navigating to Next flushes the 4096-char caption update.
    let save_cmds = click(&mut dialog, layout.btn_next, screen, &snapshot);
    let updated_caption = save_cmds
        .into_iter()
        .find_map(|c| match c {
            AlbumCommand::UpdateEntryText { caption, .. } => Some(caption),
            _ => None,
        })
        .expect("navigating away commits UpdateEntryText");
    assert_eq!(
        updated_caption.chars().count(),
        sims_ui::album::MAX_CAPTION_LEN
    );

    // Transitioning to an empty album clears text focus (`0x52b119..0x52b280`)
    // and draws cleanly using the empty-album message.
    click(&mut dialog, layout.caption_box, screen, &snapshot);
    assert_eq!(dialog.focus(), Some(EditFocus::Caption));
    let empty = AlbumSnapshot::default();
    dialog.sync_snapshot(&empty);
    assert_eq!(dialog.focus(), None);
    let mut frame = Frame::new(800, 600, [16, 24, 32]);
    dialog.draw(&mut frame, &empty, &art);
}

fn album_pixels(dialog: &mut PhotoAlbumDialog, snapshot: &AlbumSnapshot) -> Vec<[u8; 3]> {
    let mut frame = Frame::new(800, 600, [40, 60, 80]);
    dialog.draw(&mut frame, snapshot, &Art::default());
    frame.rgb().to_vec()
}

#[test]
fn a_key_that_changes_the_photo_hovers_the_control_now_under_the_pointer() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let art = Art::default();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);
    // On the first photo, Move Earlier is disabled; on the second it is
    // enabled and is a different control (it names the photo).
    let pos = center(layout.btn_move_earlier);
    dialog.handle_pointer_move(pos, screen, &snapshot);
    dialog.handle_key(AlbumKey::Right, screen, &snapshot, &art);
    assert_eq!(dialog.selected_id(), Some(PhotoId(20)));

    let mut fresh = PhotoAlbumDialog::default();
    fresh.open(&snapshot);
    fresh.handle_key(AlbumKey::Right, screen, &snapshot, &art);
    fresh.handle_pointer_move(pos, screen, &snapshot);
    assert!(album_pixels(&mut dialog, &snapshot) == album_pixels(&mut fresh, &snapshot));

    // The delete question puts its own buttons up under a still pointer.
    let yes = center(layout.btn_confirm_yes);
    dialog.handle_pointer_move(yes, screen, &snapshot);
    dialog.handle_key(AlbumKey::Delete, screen, &snapshot, &art);
    fresh.handle_key(AlbumKey::Delete, screen, &snapshot, &art);
    fresh.handle_pointer_move(yes, screen, &snapshot);
    assert!(album_pixels(&mut dialog, &snapshot) == album_pixels(&mut fresh, &snapshot));

    // Closing forgets the pointer: reopened, nothing is hovered until it
    // moves, not even the Done button it was on.
    dialog.handle_pointer_move(center(layout.btn_done), screen, &snapshot);
    dialog.close();
    dialog.open(&snapshot);
    // The same steps without the pointer.
    let mut reopened = PhotoAlbumDialog::default();
    reopened.open(&snapshot);
    reopened.handle_key(AlbumKey::Right, screen, &snapshot, &art);
    reopened.handle_key(AlbumKey::Delete, screen, &snapshot, &art);
    reopened.close();
    reopened.open(&snapshot);
    assert!(album_pixels(&mut dialog, &snapshot) == album_pixels(&mut reopened, &snapshot));
}

#[test]
fn leaving_the_window_or_reopening_forgets_the_albums_pointer() {
    let screen = [800, 600];
    let snapshot = sample_snapshot();
    let mut dialog = PhotoAlbumDialog::default();
    dialog.open(&snapshot);
    let layout = dialog.layout(screen[0], screen[1]);
    let mut untouched = PhotoAlbumDialog::default();
    untouched.open(&snapshot);

    // The pointer leaves the window: nothing is hovered, and the draw
    // re-hits nothing.
    dialog.handle_pointer_move(center(layout.btn_done), screen, &snapshot);
    assert!(dialog.clear_hover());
    assert!(!dialog.clear_hover());
    assert!(album_pixels(&mut dialog, &snapshot) == album_pixels(&mut untouched, &snapshot));

    // An open without a close first (the host reopening it) starts with
    // no pointer either.
    dialog.handle_pointer_move(center(layout.btn_done), screen, &snapshot);
    dialog.open(&snapshot);
    assert!(album_pixels(&mut dialog, &snapshot) == album_pixels(&mut untouched, &snapshot));
}
