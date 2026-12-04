//! A dialog drawn from a real script's strings. Needs the game: set
//! `SIMS_INSTALL` to the install folder.

use crate::common;

use sha2::{Digest, Sha256};
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Catalog, Index, Install, Neighborhood};
use sims_formats::iff::Iff;
use sims_ui::art::Art;
use sims_ui::command::Command;
use sims_ui::dialog::{self, Labels, Message};
use sims_ui::frame::{Frame, Rect};
use sims_vm::boot::{Frames, Lot, StepError};

/// The object whose script shows "Magic Town" a tick after the Goths'
/// house loads, and the operands of that Dialog instruction (read from
/// a snapshot of `sims boot`).
const MAGIC_TOWN: u32 = 0xD557_147B;
const OPERANDS: [u8; 8] = [0, 0, 2, 0, 0, 0, 1, 6];

#[test]
fn magic_town_as_the_original_shows_it() {
    let Some(root) = common::install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to draw a dialog");
        return;
    };
    let install = Install::detect(&root).unwrap();
    let index = Index::build(&install).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    let object = catalog.object(MAGIC_TOWN).expect("the Magic Town object");
    let iff = Iff::parse(index.resources[object.resource].read().unwrap()).unwrap();
    let labels = Labels::load(&install).unwrap();
    let message = Message::from_file(&iff, &labels, 360, &OPERANDS)
        .unwrap()
        .expect("a message dialog");
    assert_eq!(message.title, "Magic Town");
    assert_eq!(message.buttons, ["OK"]);
    let icon = message.icon.as_ref().expect("an icon");
    assert_eq!((icon.width, icon.height), (124, 124));

    let ui = UiGraphics::open(&install).unwrap();
    let art = Art::load(&ui, US_ENGLISH, &dialog::RESOURCES).unwrap();
    assert!(art.missing.is_empty(), "{:?}", art.missing);
    // Where the original put it at 800 by 600, measured on its screen.
    let layout = dialog::layout([800, 600], &message, &art).unwrap();
    assert_eq!(layout.rect, Rect::new(116, 162, 567, 276));
    assert_eq!(layout.title, [403, 183]);
    assert_eq!(layout.icon, Some([137, 183]));
    let starts: Vec<[i32; 2]> = layout.lines.iter().map(|(_, at)| *at).collect();
    assert_eq!(
        starts,
        [
            [279, 228],
            [279, 251],
            [279, 274],
            [279, 297],
            [137, 320],
            [137, 343]
        ]
    );
    // A line keeps the space it breaks after, as the original's do.
    assert_eq!(
        layout.lines[0].0,
        "Recently, there's been talk of strange happenings "
    );
    assert_eq!(layout.buttons, [Rect::new(349, 384, 100, 33)]);
    assert_eq!(
        dialog::press(&layout, [400, 400]),
        Some(Command::AnswerDialog {
            caller: 360,
            button: 0
        })
    );

    // The digest pins the drawing using the original's 9-slice `PopupInfoTiles.bmp`
    // (3008, `0x4efe3b`, `0x524603..0x524645`); see `docs/decisions/20261121-options-and-dialogs.md`.
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    dialog::draw(&mut frame, &art, &message, &layout, None);
    let mut hash = Sha256::new();
    for pixel in frame.rgb() {
        hash.update(pixel);
    }
    assert_eq!(
        format!("{:x}", hash.finalize()),
        "f2a4498bc09ed14faf3b7d198d5e8fd57dec18f52d1545ae8109f27c91885eaf"
    );
}

#[test]
fn native_dialog_chrome_loads_nine_slice_and_sim_stub_art() {
    let Some(root) = common::install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to verify dialog chrome art");
        return;
    };
    let install = Install::detect(&root).unwrap();
    let ui = UiGraphics::open(&install).unwrap();
    let ids = [
        dialog::BUTTON,
        dialog::BACKGROUND,
        dialog::GENERIC_FRAME,
        dialog::ICON_STUB,
    ];
    let art = Art::load(&ui, US_ENGLISH, &ids).unwrap();
    assert!(art.missing.is_empty(), "{:?}", art.missing);
    let bg = art.image(dialog::BACKGROUND).unwrap();
    assert_eq!((bg.width, bg.height), (36, 36));
    let gen_dlg = art.image(dialog::GENERIC_FRAME).unwrap();
    assert_eq!((gen_dlg.width, gen_dlg.height), (30, 30));
    let stub = art.image(dialog::ICON_STUB).unwrap();
    assert_eq!((stub.width, stub.height), (133, 103));

    // Confirm a 45x45 portrait gets SimStub.BMP backing and prompt renders cTSWinTextEdit2.
    let portrait = sims_formats::bitmap::Image {
        width: 45,
        height: 45,
        rgba: [180, 90, 40, 255].repeat(45 * 45),
    };
    let msg = Message::prompt(
        "Name",
        "Enter a name",
        "Bella",
        vec!["OK".into(), "Cancel".into()],
    )
    .with_icon(Some(portrait));
    let laid = dialog::layout([800, 600], &msg, &art).unwrap();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    let mut state = dialog::DialogState::default();
    state.pressed_button = Some(0);
    dialog::draw_with_state(&mut frame, &art, &msg, &laid, None, &state);
    // Top-left corner of frame matches PopupInfoTiles.bmp's highlight pixel (149, 149, 204).
    assert_eq!(frame.pixel(laid.rect.x, laid.rect.y), Some([149, 149, 204]));
    // 45x45 portrait centered inside 133x103 SimStub.BMP at offset (+44, +29).
    let icon_at = laid.icon.unwrap();
    assert_eq!(
        frame.pixel(icon_at[0] + 44, icon_at[1] + 29),
        Some([180, 90, 40])
    );

    // Native `cTSWinGenDlg` Neighborhood Save prompt (`0x5e542f..0x5e589b`,
    // slot 5 -> `PopupInfoTiles.bmp` 3008 at `0x5e5441`) matches the Complete
    // Collection 1.91 capture at 800x600: exact 396x135 frame with upper-left
    // title at (rect.x + 16, rect.y + 16) and PopupInfoTiles.bmp frame pixels.
    let opt_texts = sims_ui::options::OptionsTexts::load(&install).unwrap();
    let labels = Labels::load(&install).unwrap();
    assert_eq!(labels.yes_key(), 'y');
    assert_eq!(labels.no_key(), 'n');
    let nbhd_confirm = Message::confirm(
        opt_texts.confirm_save.0.clone(),
        opt_texts.confirm_save.1.clone(),
        vec![
            labels.get(3).to_owned(),
            labels.get(4).to_owned(),
            labels.get(2).to_owned(),
        ],
    )
    .with_frame(dialog::FrameStyle::Generic);
    let gen_layout = dialog::layout([800, 600], &nbhd_confirm, &art).unwrap();
    assert_eq!(gen_layout.rect.width, 396);
    assert_eq!(gen_layout.rect.height, 135);
    assert_eq!(
        gen_layout.title,
        [gen_layout.rect.x + 16, gen_layout.rect.y + 16]
    );
    assert_eq!(gen_layout.buttons.len(), 3);
    dialog::draw(&mut frame, &art, &nbhd_confirm, &gen_layout, None);
    // Top-left corner matches PopupInfoTiles.bmp (3008), not GenDlg.bmp (22).
    assert_eq!(
        frame.pixel(gen_layout.rect.x, gen_layout.rect.y),
        Some([149, 149, 204])
    );

    // Edit-mode Save Card (`cWinEditLotInfo`, `0x50d68a..0x50de10`) lays out
    // both Lot Name and multiline Lot Description `cTSWinTextEdit2` fields,
    // includes the 3-button confirmation prompt (`0x50dcc8..0x50dcec`), and
    // supports Tab switching and newline insertion in Lot Description.
    let mut art_with_card = art;
    art_with_card.load_optional(&ui, US_ENGLISH, sims_ui::options::id::SAVE_CARD);
    let card_art = art_with_card
        .image(sims_ui::options::id::SAVE_CARD)
        .cloned();
    assert!(card_art.is_some());
    let mut save_card = Message::save_card(
        "Old Name",
        "Old Desc",
        Some(opt_texts.confirm_save.1.clone()),
        vec![
            labels.get(3).to_owned(),
            labels.get(4).to_owned(),
            labels.get(2).to_owned(),
        ],
        card_art,
    );
    let card_layout = dialog::layout([800, 600], &save_card, &art_with_card).unwrap();
    assert!(card_layout.icon.is_some());
    let name_rect = card_layout.entry.unwrap();
    let card_desc_rect = card_layout.secondary_entry.unwrap();
    // `0x50da8f..0x50dac3` and `0x50dbb2..0x50dc16` with installed 337x164 card art.
    assert_eq!((name_rect.width, name_rect.height), (329, 20));
    assert_eq!((card_desc_rect.width, card_desc_rect.height), (329, 96));
    assert_eq!(card_layout.lines.len(), 1);
    assert_eq!(card_layout.buttons.len(), 3);
    let mut card_state = dialog::DialogState::for_message(&save_card);
    // Initial selection on Lot Name replaces on first typed char.
    assert!(card_state.insert(&mut save_card, 'N'));
    assert!(card_state.insert(&mut save_card, 'e'));
    assert!(card_state.insert(&mut save_card, 'w'));
    assert_eq!(save_card.entry.as_deref(), Some("New"));
    // Tab switches to multiline Lot Description with initial all-selection.
    assert!(card_state.switch_field(&save_card));
    assert!(card_state.is_multiline(&save_card));
    assert!(card_state.insert(&mut save_card, 'L'));
    assert!(card_state.insert(&mut save_card, '1'));
    assert!(card_state.insert(&mut save_card, '\n'));
    assert!(card_state.insert(&mut save_card, 'L'));
    assert!(card_state.insert(&mut save_card, '2'));
    assert_eq!(save_card.secondary_entry.as_deref(), Some("L1\nL2"));
    dialog::draw_with_state(
        &mut frame,
        &art_with_card,
        &save_card,
        &card_layout,
        None,
        &card_state,
    );

    // Row-aware multiline caret hit-testing and navigation (`0x5f2475..0x5f2522`,
    // `0x5f29f2..0x5f2c13`): clicking the start of wrapped row 1 keeps the caret
    // on row 1 (not row 0), and Home/End/Up/Down navigate per visual row.
    let wrapped_text = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let mut wrap_card = Message::save_card(
        "Wrap Lot",
        wrapped_text,
        None,
        vec![labels.get(1).to_owned()],
        art_with_card
            .image(sims_ui::options::id::SAVE_CARD)
            .cloned(),
    );
    let wrap_layout = dialog::layout([800, 600], &wrap_card, &art_with_card).unwrap();
    let desc_rect = wrap_layout.secondary_entry.unwrap();
    // `0x50db67`: Save Card Lot Description uses font slot 10 (`[0x6f2aec]`).
    let line_h = art_with_card.font(10).unwrap().line_height;
    let mut wrap_state = dialog::DialogState::for_message(&wrap_card);
    // Click near the left edge of row 1 (second visual wrapped row).
    let row1_click = [desc_rect.x + 2, desc_rect.y + 3 + line_h + 2];
    assert!(wrap_state.click_entry(&wrap_layout, &wrap_card, &art_with_card, row1_click, false));
    assert_eq!(wrap_state.active_field, 1);
    assert_eq!(wrap_state.caret_line, Some(1));
    let row1_start = wrap_state.caret.unwrap();
    assert!(row1_start > 0);
    // Render with caret visible and verify caret pixels appear on row 1, not row 0.
    let mut before_caret = Frame::new(800, 600, [0, 0, 0]);
    wrap_state.caret_visible = false;
    dialog::draw_with_state(
        &mut before_caret,
        &art_with_card,
        &wrap_card,
        &wrap_layout,
        None,
        &wrap_state,
    );
    let mut with_caret = Frame::new(800, 600, [0, 0, 0]);
    wrap_state.caret_visible = true;
    dialog::draw_with_state(
        &mut with_caret,
        &art_with_card,
        &wrap_card,
        &wrap_layout,
        None,
        &wrap_state,
    );
    let mut row0_diff = 0;
    let mut row1_diff = 0;
    for y in (desc_rect.y + 3)..(desc_rect.y + 3 + line_h) {
        for x in desc_rect.x..(desc_rect.x + desc_rect.width) {
            if before_caret.pixel(x, y) != with_caret.pixel(x, y) {
                row0_diff += 1;
            }
        }
    }
    for y in (desc_rect.y + 3 + line_h)..(desc_rect.y + 3 + line_h * 2) {
        for x in desc_rect.x..(desc_rect.x + desc_rect.width) {
            if before_caret.pixel(x, y) != with_caret.pixel(x, y) {
                row1_diff += 1;
            }
        }
    }
    assert_eq!(row0_diff, 0);
    assert!(row1_diff > 0);

    // End moves to end of row 1 (not end of entire multi-row text); Home returns to row1_start.
    assert!(wrap_state.end_in_layout(&wrap_card, Some(&wrap_layout), Some(&art_with_card), false));
    assert_eq!(wrap_state.caret_line, Some(1));
    let row1_end = wrap_state.caret.unwrap();
    assert!(row1_end > row1_start);
    assert!(wrap_state.home_in_layout(&wrap_card, Some(&wrap_layout), Some(&art_with_card), false));
    assert_eq!(wrap_state.caret, Some(row1_start));
    assert_eq!(wrap_state.caret_line, Some(1));
    // Up moves from row 1 to row 0, and Down returns to row 1.
    assert!(wrap_state.move_up(&wrap_card, Some(&wrap_layout), &art_with_card, false));
    assert_eq!(wrap_state.caret_line, Some(0));
    assert!(wrap_state.move_down(&wrap_card, Some(&wrap_layout), &art_with_card, false));
    assert_eq!(wrap_state.caret_line, Some(1));
    // Inserting at row1_start keeps the rest of the text intact.
    assert!(wrap_state.insert(&mut wrap_card, '!'));
    assert!(wrap_card.secondary_entry.as_deref().unwrap().contains('!'));

    // `0x5f37f4..0x5f38cd`: vertical caret movement carries character column
    // (not pixel distance) across proportional-width lines and clamps to row length.
    let col_card = Message::save_card(
        "Col Lot",
        "WWWW\niiiiiiii",
        None,
        vec![labels.get(1).to_owned()],
        art_with_card
            .image(sims_ui::options::id::SAVE_CARD)
            .cloned(),
    );
    let col_layout = dialog::layout([800, 600], &col_card, &art_with_card).unwrap();
    let mut col_state = dialog::DialogState::for_message(&col_card);
    assert!(col_state.switch_field(&col_card));
    col_state.selection = None;
    col_state.caret = Some(2);
    col_state.caret_line = Some(0);
    assert!(col_state.move_down(&col_card, Some(&col_layout), &art_with_card, false));
    assert_eq!(col_state.caret_line, Some(1));
    assert_eq!(col_state.caret, Some(5 + 2));

    // `0x5f27ae..0x5f2887`: dragging across text inside `cTSWinTextEdit2`
    // updates the selection range, and typing replaces the selected text.
    let mut drag_card = Message::save_card(
        "abc",
        "line1\nline2",
        None,
        vec![labels.get(1).to_owned()],
        art_with_card
            .image(sims_ui::options::id::SAVE_CARD)
            .cloned(),
    );
    let drag_layout = dialog::layout([800, 600], &drag_card, &art_with_card).unwrap();
    let drag_name = drag_layout.entry.unwrap();
    let drag_desc = drag_layout.secondary_entry.unwrap();
    let mut drag_state = dialog::DialogState::for_message(&drag_card);
    assert!(drag_state.click_entry(
        &drag_layout,
        &drag_card,
        &art_with_card,
        [drag_name.x + 2, drag_name.y + 10],
        false,
    ));
    assert_eq!(drag_state.selection, None);
    assert!(drag_state.drag_entry(
        &drag_layout,
        &drag_card,
        &art_with_card,
        [drag_name.x + drag_name.width - 2, drag_name.y + 10],
    ));
    assert_eq!(drag_state.selection, Some((0, 3)));
    assert!(drag_state.release_entry());
    assert!(drag_state.insert(&mut drag_card, 'X'));
    assert_eq!(drag_card.entry.as_deref(), Some("X"));

    // Multiline drag selection across both rows replaces the full range.
    assert!(drag_state.click_entry(
        &drag_layout,
        &drag_card,
        &art_with_card,
        [drag_desc.x + 2, drag_desc.y + 4],
        false,
    ));
    assert!(drag_state.drag_entry(
        &drag_layout,
        &drag_card,
        &art_with_card,
        [
            drag_desc.x + drag_desc.width - 2,
            drag_desc.y + drag_desc.height - 4
        ],
    ));
    assert_eq!(drag_state.selection, Some((0, 11)));
    assert!(drag_state.release_entry());
    assert!(drag_state.insert(&mut drag_card, 'Y'));
    assert_eq!(drag_card.secondary_entry.as_deref(), Some("Y"));
}

/// The Yes/No "Help System" dialog the Goths' house asks in its second
/// lot update, as the original laid it out at 800 by 600 (measured on its
/// screen: docs/decisions/20261115-help-system-dialog-matches-original.md).
#[test]
fn the_help_system_as_the_original_shows_it() {
    let Some(root) = common::install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to draw a dialog");
        return;
    };
    let house = root.join(common::GOTH_HOUSE);
    let frames = Frames {
        after: Vec::new(),
        every: Vec::new(),
    };
    let mut lot = Lot::load(&root, &house, &[], frames).unwrap();
    lot.wait_for_answers();
    // The first update runs through; the second waits for the player.
    lot.step().expect("the first update");
    let stop = lot.step().expect_err("the second update asks");
    assert!(matches!(stop, StepError::Asking { tick: 2 }), "{stop:?}");
    let asked = &lot.asking().unwrap().world;
    let record = dialog::pending(asked).expect("the dialog asked");
    let install = Install::detect(&root).unwrap();
    let mut index = Index::build(&install).unwrap();
    let neighborhood = Neighborhood::open(house.parent().unwrap().parent().unwrap()).unwrap();
    if let Some(characters) = neighborhood.characters().unwrap() {
        index.add_characters(&characters).unwrap();
    }
    let labels = Labels::load(&install).unwrap();
    let message = Message::read(asked, &index, lot.catalog(), &labels, record)
        .unwrap()
        .expect("a message dialog");
    assert_eq!(message.title, "Help System");
    assert_eq!(message.buttons, ["Yes", "No"]);
    let icon = message.icon.as_ref().expect("an icon");
    assert_eq!((icon.width, icon.height), (133, 103));

    let ui = UiGraphics::open(&install).unwrap();
    let art = Art::load(&ui, US_ENGLISH, &dialog::RESOURCES).unwrap();
    let layout = dialog::layout([800, 600], &message, &art).unwrap();
    assert_eq!(layout.rect, Rect::new(156, 185, 488, 230));
    assert_eq!(layout.title, [404, 206]);
    assert_eq!(layout.icon, Some([177, 206]));
    let starts: Vec<[i32; 2]> = layout.lines.iter().map(|(_, at)| *at).collect();
    assert_eq!(starts, [[328, 251], [328, 274], [328, 297], [177, 320]]);
    // The last line, under the icon, by its digest: the game's prose is
    // not kept in the repository (docs/legal-and-provenance.md).
    assert_eq!(
        format!("{:x}", Sha256::digest(layout.lines[3].0.as_bytes())),
        "c6da3959e6ad3235004d9662458a497876cafddada3bd520d475c581b39337d0"
    );
    assert_eq!(
        layout.buttons,
        [Rect::new(259, 361, 100, 33), Rect::new(441, 361, 100, 33)]
    );
    assert_eq!(
        dialog::press(&layout, [450, 370]),
        Some(Command::AnswerDialog {
            caller: record.caller,
            button: 1
        })
    );
}

#[test]
fn ordinary_dialogs_format_tokens_resolve_icon_modes_and_caller_title_fallback() {
    let Some(root) = common::install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to test dialog formatting and icon modes");
        return;
    };
    let house = root.join(common::GOTH_HOUSE);
    let frames = Frames {
        after: Vec::new(),
        every: Vec::new(),
    };
    let lot = Lot::load(&root, &house, &[], frames).unwrap();
    let install = Install::detect(&root).unwrap();
    let mut index = Index::build(&install).unwrap();
    let neighborhood = Neighborhood::open(house.parent().unwrap().parent().unwrap()).unwrap();
    if let Some(characters) = neighborhood.characters().unwrap() {
        index.add_characters(&characters).unwrap();
    }
    let labels = Labels::load(&install).unwrap();
    let careers = sims_ui::household::Careers::load(&index).unwrap();
    let fame = sims_ui::household::Fame::load(&install).unwrap();
    let ui = UiGraphics::open(&install).unwrap();
    let art = Art::load(&ui, US_ENGLISH, &dialog::RESOURCES).unwrap();

    // Pick a real Goth household Sim (Mortimer) and a real buyable object on the lot.
    let base_world = lot.world();
    let sim_obj = base_world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("a Sim on Goth lot");
    let sim_id = sim_obj.id;
    let sim_guid = sim_obj.guid;
    let other_neighbor = base_world
        .neighbors
        .slots
        .iter()
        .flatten()
        .find(|n| n.guid != sim_guid)
        .expect("another neighbor record");
    let mut probe_thumbs = sims_ui::thumbnail::Thumbnails::default();
    let non_person_obj = base_world
        .objects
        .values()
        .find(|o| {
            o.person.is_none()
                && lot.catalog().object(o.guid).is_some()
                && probe_thumbs.read(&index, lot.catalog(), o.guid).is_ok()
                && probe_thumbs
                    .item(o.guid)
                    .and_then(|i| i.thumbnail.as_ref())
                    .is_some()
        })
        .expect("a non-person object with a thumbnail on Goth lot");

    let faces =
        sims_ui::household::Faces::load(&index, lot.catalog(), &[sim_guid, other_neighbor.guid])
            .unwrap();
    let sim_name = faces
        .name(sim_guid)
        .expect("Sim has a localized name")
        .to_owned();
    let other_name = faces
        .name(other_neighbor.guid)
        .expect("Neighbor has a localized name")
        .to_owned();

    // Find a real STR# 301 entry in the install that uses `$Me` / `$Local` / `$Object` / `$TimeLocal` / `$Job`!
    let mut found_token_dialog = None;
    for (&guid, &idx) in &lot.catalog().by_guid {
        let obj = &lot.catalog().objects[idx];
        let Some(res) = index.resources.get(obj.resource) else {
            continue;
        };
        let Ok(bytes) = res.read() else { continue };
        let Ok(iff) = Iff::parse(bytes) else { continue };
        let Some(chunk) = iff.get(b"STR#", dialog::STRINGS) else {
            continue;
        };
        let Ok(table) = sims_formats::strings::StringTable::parse(iff.data(chunk)) else {
            continue;
        };
        for (i, entry) in table.entries.iter().enumerate() {
            if entry.language == US_ENGLISH
                && (entry.text.contains("$Me") || entry.text.contains("$Local:"))
                && entry.text.contains('$')
                && i < 250
            {
                found_token_dialog = Some((guid, (i + 1) as u8, entry.text.clone()));
                break;
            }
        }
        if found_token_dialog.is_some() {
            break;
        }
    }
    let (code_owner_guid, msg_str_id, raw_template) = found_token_dialog
        .expect("Complete Collection must contain a real STR# 301 dialog with $Me/$Local tokens");

    // Clone world (read-only w.r.t. simulation) to stage synthetic dialog records
    // pointing to real Complete Collection objects/characters and verify formatting,
    // caller title fallback (operands[6] == 0), and all icon modes 0, 1, 2, 4!
    let mut world = base_world.clone();
    let type_slot: u16 = 9999;
    world.types.insert(type_slot, code_owner_guid);
    if let Some(caller) = world.objects.get_mut(&sim_id) {
        if let Some(person) = caller.person.as_mut()
            && person.data.len() > 65
        {
            person.data[56] = 1; // Business career
            person.data[57] = 1;
        }
        caller.stack.push(sims_formats::saved_objects::Frame {
            stack_object: non_person_obj.id as i16,
            tree: 4096,
            node: 0,
            parameters: Default::default(),
            locals: vec![42, 500, other_neighbor.id, 9, 1, 2].into(),
            primitive_state: 0,
            code_owner_type: type_slot as i16,
        });
    }

    let mut families = std::collections::BTreeMap::new();
    let other_fam_id = i32::from(other_neighbor.data.get(61).copied().unwrap_or(0)).max(1);
    families.insert(
        other_fam_id,
        dialog::FamilyInfo {
            name: "Newbie".into(),
            assets: 12_345,
        },
    );
    let mut thumbs = sims_ui::thumbnail::Thumbnails::default();
    let mut ctx = dialog::DialogContext {
        faces: Some(&faces),
        thumbnails: Some(&mut thumbs),
        art: Some(&art),
        careers: Some(&careers),
        fame: Some(&fame),
        families: Some(&families),
        ..Default::default()
    };

    // 1. Real VM-emitted dialog check: step the Goth house to tick 2 where the
    //    real VM executes a Dialog instruction ("Help System"), and verify
    //    `Message::read_with_context` produces the exact title, body, and icon.
    let mut live_lot = Lot::load(
        &root,
        &house,
        &[],
        Frames {
            after: Vec::new(),
            every: Vec::new(),
        },
    )
    .unwrap();
    live_lot.wait_for_answers();
    live_lot.step().expect("tick 1");
    let _ = live_lot.step().expect_err("tick 2 asks Help System");
    let live_world = &live_lot.asking().unwrap().world;
    let live_rec = dialog::pending(live_world).expect("VM-emitted Help System dialog");
    let live_msg = Message::read_with_context(
        live_world,
        &index,
        live_lot.catalog(),
        &labels,
        live_rec,
        &mut ctx,
    )
    .unwrap()
    .expect("VM-emitted dialog read via read_with_context");
    assert_eq!(live_msg.title, "Help System");
    assert_eq!(live_msg.buttons, ["Yes", "No"]);
    assert_eq!(
        live_msg.icon.as_ref().map(|i| (i.width, i.height)),
        Some((133, 103))
    );
    let live_laid = dialog::layout([800, 600], &live_msg, &art).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(live_laid.lines[3].0.as_bytes())),
        "c6da3959e6ad3235004d9662458a497876cafddada3bd520d475c581b39337d0"
    );

    // 2. Native 1.91 token semantics (`0x44bf66`, `0x44c034`, `0x44c861`, `0x44c9c4`):
    //    - `$FamilyAssets:N` uses family ID in local `N` and consumes `:N`
    //    - `$Family` resolves stack neighbor's family name (and matches the
    //      `$Family` prefix of any unresolved `$FamilyAssets:99`, `0x44c034`)
    //    - `$Grade:N` validates `N < locals.len()` and passes `N` to `Careers::grade`
    //    - `$Job` / `$Job:0` (single suffix -> caller career+level) vs `$Job:4:5` (both locals)
    let mut fmt_world = world.clone();
    if let Some(nb) = fmt_world.neighbors.get_mut(other_neighbor.id)
        && nb.data.len() > 61
    {
        nb.data[61] = other_fam_id as i16;
    }
    if let Some(caller) = fmt_world.objects.get_mut(&sim_id)
        && let Some(frame) = caller.stack.last_mut()
    {
        frame.stack_object = other_neighbor.id;
        // locals: [0]=other_fam_id, [1]=500, [2]=other_neighbor.id, [3]=13 (1pm), [4]=2 (Entertainment), [5]=3
        frame.locals = vec![other_fam_id as i16, 500, other_neighbor.id, 13, 2, 3].into();
    }
    let caller_job = careers.title(1, 1, false).expect("career 1 level 1");
    let local_job = careers.title(2, 3, false).expect("career 2 level 3");
    let grade_2 = careers.grade(2);
    let formatted_all = dialog::format_text(
        "fam=$Family assets=$FamilyAssets:0 unresolved=$FamilyAssets:99 grade=$Grade:2 time=$TimeLocal:3 cost=$$Local:1 cur=$Job single=$Job:4 both=$Job:4:5",
        sim_id,
        &fmt_world,
        &index,
        lot.catalog(),
        &ctx,
    );
    assert_eq!(
        formatted_all,
        format!(
            "fam=Newbie assets=12345 unresolved=NewbieAssets:99 grade={grade_2} time= 1:00 pm cost=$500 cur={caller_job} single={caller_job} both={local_job}"
        )
    );
    // Without a matching family for `$Family`, an unresolved `$FamilyAssets:99` stays intact.
    let no_fam_ctx = dialog::DialogContext {
        families: None,
        faces: ctx.faces,
        careers: ctx.careers,
        fame: ctx.fame,
        ..Default::default()
    };
    assert_eq!(
        dialog::format_text(
            "unresolved=$FamilyAssets:99",
            sim_id,
            &fmt_world,
            &index,
            lot.catalog(),
            &no_fam_ctx,
        ),
        "unresolved=$FamilyAssets:99"
    );

    // 3. Exact 1.91 icon-mode dispatch (`0x436279..0x4363b5`) + caller title
    //    fallback (`operands[6] == 0`):
    //    - mode 0: resolves `$Object`/`$Neighbor` or stack object's master icon,
    //      and leaves `None` when neither token nor stack object supplies one.
    //    - mode 1: leaves `icon == None`.
    //    - mode 2: resolves `world.neighbors.get(stack_object)` DIRECTLY (`0x4362f4`)
    //      even when an unrelated live object shares the EXACT SAME numeric ID!
    //    - mode 4: formats operand 1 text and leaves `icon == None`.
    for mode in [0u8, 1, 2, 4] {
        let mut test_world = world.clone();
        if mode == 2 {
            let colliding_id = other_neighbor.id as u16;
            let mut collider = non_person_obj.clone();
            collider.id = colliding_id;
            test_world.objects.insert(colliding_id, collider);
            if let Some(caller) = test_world.objects.get_mut(&sim_id)
                && let Some(frame) = caller.stack.last_mut()
            {
                frame.stack_object = other_neighbor.id;
            }
        }
        let mut operands = [0u8; 8];
        if mode == 4 {
            // Exercise mode 4's operand 1 string formatting path (`0x436297`).
            operands[1] = msg_str_id;
        }
        operands[2] = msg_str_id;
        operands[5] = 0; // kind 0 (OK)
        operands[6] = 0; // title fallback -> caller's display name (`sim_name`)
        operands[7] = (mode & 7) << 1;
        let rec = sims_sim::Dialog {
            caller: sim_id,
            operands,
            status: 0,
        };
        let msg =
            Message::read_with_context(&test_world, &index, lot.catalog(), &labels, &rec, &mut ctx)
                .unwrap()
                .expect("dialog message");
        assert_eq!(
            msg.title, sim_name,
            "operands[6]==0 must fall back to caller display name (mode {mode})"
        );
        assert!(
            !msg.text.contains("$Me")
                && !msg.text.contains("$Local")
                && !msg.text.contains("$Object")
                && !msg.text.contains("$Neighbor")
                && !msg.text.contains("$TimeLocal")
                && !msg.text.contains("$Job"),
            "raw token leaked in mode {mode}: raw={raw_template:?} -> formatted={:?}",
            msg.text
        );
        match mode {
            0 => {
                let icon = msg
                    .icon
                    .as_ref()
                    .expect("icon mode 0 with valid stack object must resolve an icon");
                // 0x4363e8 / 0x436408..0x436533: a person's 45×45 portrait,
                // an object's 120×120 picture. With no `$Object`/`$Neighbor`
                // token the stack object, not a person, is shown.
                let size = (icon.width, icon.height);
                if raw_template.contains("$Object") || raw_template.contains("$Neighbor") {
                    assert!(
                        matches!(size, (45, 45) | (120, 120)),
                        "mode 0 icon {size:?}"
                    );
                } else {
                    assert_eq!(size, (120, 120), "mode 0 object picture");
                }
                if size == (120, 120) {
                    // The navy fill (0x6f2aa4) with the object drawn over it.
                    let fill = sims_ui::thumbnail::DIALOG_PICTURE_FILL;
                    assert_eq!(icon.pixel(0, 0).map(|p| [p[0], p[1], p[2]]), Some(fill));
                    assert!(
                        icon.rgba.chunks(4).any(|p| p[..3] != fill),
                        "the object is drawn on the picture"
                    );
                }
            }
            1 | 4 => assert!(
                msg.icon.is_none(),
                "native 1.91 icon mode {mode} leaves icon None (0x436279)"
            ),
            2 => {
                let icon = msg
                    .icon
                    .as_ref()
                    .expect("icon mode 2 must resolve neighbor portrait");
                assert_eq!(
                    (icon.width, icon.height),
                    (45, 45),
                    "mode 2 must return 45x45 neighbor portrait even on object/neighbor ID collision"
                );
                let laid = dialog::layout([800, 600], &msg, &art).unwrap();
                assert!(laid.icon.is_some());
                if let Some(dir) =
                    std::env::var_os("SIMS_WAVE1_SHOTS_DIR").map(std::path::PathBuf::from)
                {
                    let mut frame = Frame::new(800, 600, [24, 34, 48]);
                    dialog::draw(&mut frame, &art, &msg, &laid, None);
                    let _ = std::fs::create_dir_all(&dir);
                    let _ =
                        std::fs::write(dir.join("dialog_mode2_portrait_800x600.png"), frame.png());
                }
            }
            _ => unreachable!(),
        }
    }

    // Mode 0 with NO `$Object`/`$Neighbor` token and NO stack object (stack_object = 0)
    // must leave `icon == None` (no spurious fallback to caller!).
    let mut empty_stack_world = world.clone();
    if let Some(caller) = empty_stack_world.objects.get_mut(&sim_id)
        && let Some(frame) = caller.stack.last_mut()
    {
        frame.stack_object = 0;
    }
    let rec_mode0_empty = sims_sim::Dialog {
        caller: sim_id,
        operands: [0, 0, msg_str_id, 0, 0, 0, 0, 0],
        status: 0,
    };
    let msg_empty = Message::read_with_context(
        &empty_stack_world,
        &index,
        lot.catalog(),
        &labels,
        &rec_mode0_empty,
        &mut ctx,
    )
    .unwrap()
    .expect("mode 0 empty stack dialog");
    assert!(
        msg_empty.icon.is_none(),
        "mode 0 with no token portrait and stack_object=0 must leave icon None"
    );
    assert!(!other_name.is_empty());
}

/// Clean-room VM-to-UI parity test (no `SIMS_INSTALL` required): runs the real
/// `sims_vm::Interpreter` `0x44bf1a` formatter (via `Add/Change Action String`)
/// and `sims_ui::dialog::format_text` / `Message::read_with_context` over the
/// exact same synthetic `World`, `Catalog`, `Careers`, and `Fame`, verifying
/// character-for-character equality across every ported 1.91 token pass.
#[test]
fn vm_and_ui_dialog_formatters_match_across_all_191_token_passes() {
    use sims_formats::behavior::{
        Behavior, Instruction, Interaction as TtabEntry, InteractionTable,
    };
    use sims_formats::career::Level;
    use sims_formats::iff::{ChunkData, Iff};
    use sims_formats::saved_objects::{Frame as StackFrame, Interaction, Person};
    use sims_sim::{Object, World};
    use sims_vm::{Career as VmCareer, Careers as VmCareers, LoadedStrings, Program, Stream};
    use std::collections::BTreeMap;

    const SIM_GUID: u32 = 0x2200_0001;
    const PROP_GUID: u32 = 0x2200_0002;
    const EMPTY_DESC_GUID: u32 = 0x2200_0003;
    const TOKEN_GUID: u32 = 0x2200_0004;
    const SIM_ID: u16 = 1;
    const PROP_ID: u16 = 2;
    const EMPTY_ID: u16 = 3;
    const CTSS_ID: u16 = 200;
    const TTAB_ID: u16 = 1;

    let str_table = |entries: &[(u8, &str)]| {
        let mut out = Vec::new();
        out.extend_from_slice(&(-3i16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(lang, text) in entries {
            out.push(lang);
            out.extend_from_slice(text.as_bytes());
            out.push(0);
            out.push(0);
        }
        out
    };
    let objd_bytes = |guid: u32, kind: u16, ctss: u16, ttab: u16| {
        let mut data = vec![0u8; 0x90];
        data[0x0e..0x10].copy_from_slice(&ttab.to_le_bytes());
        data[0x12..0x14].copy_from_slice(&kind.to_le_bytes());
        data[0x1e..0x22].copy_from_slice(&guid.to_le_bytes());
        data[0x52..0x54].copy_from_slice(&ctss.to_le_bytes());
        data
    };
    let chunk = |tag: [u8; 4], id: u16, data: Vec<u8>| ChunkData {
        tag,
        id,
        flags: 0x10,
        label: String::new(),
        data,
    };
    let templates = [
        "$Me/$Object/$Local:0/$Attrib:0/$NameAttrib:1/$NameLocal:1",
        "$TokenNameLocal:2|$TokenNameLocal:6|$CatalogLocal:1|$CatalogLocal:3",
        "$FameTitleLocal:4|$FameTitleLocal:5|$Grade:0|$Grade:5|$Grade:5$Grade:0",
        "$TimeLocal:0|$JobOffer|$JobDesc|$Job|$Job:7:8|$Job:99:99",
    ];
    let mut str_entries: Vec<(u8, &str)> = templates.iter().map(|&t| (1, t)).collect();
    // Entry 5 (1-based) is a button label for `Message::read_with_context`.
    str_entries.push((1, "Go $TokenNameLocal:2"));
    let sim_iff = sims_formats::iff::write(&[
        chunk(*b"OBJD", 10, objd_bytes(SIM_GUID, 2, CTSS_ID, 0)),
        chunk(
            *b"CTSS",
            CTSS_ID,
            str_table(&[(1, "Wren"), (1, "Bright traveler")]),
        ),
    ])
    .unwrap();
    let prop_iff = sims_formats::iff::write(&[
        chunk(*b"OBJD", 11, objd_bytes(PROP_GUID, 4, CTSS_ID, TTAB_ID)),
        chunk(
            *b"CTSS",
            CTSS_ID,
            str_table(&[(1, "Cedar Bench"), (1, "Carved oak seat.")]),
        ),
        chunk(*b"STR#", dialog::STRINGS, str_table(&str_entries)),
    ])
    .unwrap();
    let empty_iff = sims_formats::iff::write(&[
        chunk(*b"OBJD", 12, objd_bytes(EMPTY_DESC_GUID, 4, CTSS_ID, 0)),
        chunk(*b"CTSS", CTSS_ID, str_table(&[(1, "Plain Box"), (1, "")])),
    ])
    .unwrap();
    let token_iff = sims_formats::iff::write(&[
        chunk(*b"OBJD", 13, objd_bytes(TOKEN_GUID, 4, CTSS_ID, 0)),
        chunk(
            *b"CTSS",
            CTSS_ID,
            str_table(&[(1, "Silver Whistle"), (1, "Clear tone.")]),
        ),
    ])
    .unwrap();

    let mut files = BTreeMap::new();
    files.insert("a_sim.iff".into(), sim_iff);
    files.insert("b_prop.iff".into(), prop_iff);
    files.insert("c_empty.iff".into(), empty_iff);
    files.insert("d_token.iff".into(), token_iff);
    let mut index = Index {
        root: std::path::PathBuf::new(),
        mounts: Vec::new(),
        resources: Vec::new(),
        diagnostics: Vec::new(),
    };
    index.add_character_files(&files).unwrap();
    let mut objects = Vec::new();
    let mut by_guid = BTreeMap::new();
    let mut res_by_guid = BTreeMap::new();
    for (res_idx, res) in index.resources.iter().enumerate() {
        let iff = Iff::parse(res.read().unwrap()).unwrap();
        for c in &iff.chunks {
            if &c.tag == b"OBJD" {
                let d = iff.data(c);
                let kind = u16::from_le_bytes([d[0x12], d[0x13]]);
                let guid = u32::from_le_bytes([d[0x1e], d[0x1f], d[0x20], d[0x21]]);
                let slot = objects.len();
                objects.push(sims_content::Object {
                    guid,
                    resource: res_idx,
                    chunk: c.id,
                    kind,
                    master: 0,
                });
                by_guid.insert(guid, slot);
                res_by_guid.insert(guid, (res_idx, c.id));
            }
        }
    }
    let catalog = sims_content::Catalog {
        global: 0,
        objects,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };

    // Build matching `sims_vm::Program` careers & fame tables and `sims_ui` Careers & Fame.
    let make_level = |title: &str| Level {
        values: [0; 21],
        strings: [
            title.to_owned(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
    };
    let mut career1_strings = vec![String::new(); 33];
    career1_strings[0] = "Track One".into();
    career1_strings[1] = "Offer Male One".into();
    career1_strings[2] = "Offer Female One".into();
    let mut career1_titles = vec![String::new(); 33];
    for k in 0..10 {
        career1_strings[3 + 2 * k] = format!("ListM{k}");
        career1_strings[4 + 2 * k] = if k == 0 {
            "First duty.".into()
        } else {
            String::new()
        };
        career1_strings[23 + k] = format!("ListF{k}");
        career1_titles[3 + 2 * k] = format!("RoleM{k}");
        career1_titles[23 + k] = format!("RoleF{k}");
    }
    let vm_career1 = VmCareer {
        id: 1,
        levels: (0..10).map(|k| make_level(&format!("CarrM{k}"))).collect(),
        strings: LoadedStrings::Loaded(career1_strings),
        titles: LoadedStrings::Loaded(career1_titles),
    };
    let vm_career0 = VmCareer {
        id: 0,
        levels: vec![make_level("ZeroLevel0"), make_level("ZeroLevel1")],
        strings: LoadedStrings::Missing,
        titles: LoadedStrings::Missing,
    };
    let fame_entries: Vec<String> = std::iter::once("Fame".to_owned())
        .chain((0..=10).map(|i| format!("StarRank{i}")))
        .collect();
    let grade_entries = vec!["A+".to_owned(), "A".to_owned(), "B".to_owned()];

    let mut ui_careers = sims_ui::household::Careers::default();
    ui_careers.insert(0, vm_career0.levels.clone());
    ui_careers.insert(1, vm_career1.levels.clone());
    ui_careers.insert_offers(1, ["Offer Male One".into(), "Offer Female One".into()]);
    ui_careers.insert_titles(
        1,
        (0..10)
            .map(|k| [format!("RoleM{k}"), format!("RoleF{k}")])
            .collect(),
    );
    ui_careers.insert_descriptions(
        1,
        (0..10)
            .map(|k| {
                if k == 0 {
                    "First duty.".into()
                } else {
                    String::new()
                }
            })
            .collect(),
    );
    ui_careers.insert_grades(grade_entries.clone());
    let ui_fame = sims_ui::household::Fame::from_tables(&fame_entries, &[], &[], &[]);

    // Link real `Program` from our synthetic in-memory IFFs, then attach careers,
    // STR# 300, TTAB entries, and check trees that set the exact locals.
    // Locals: [0]=14 (2pm), [1]=PROP_ID, [2]=0 (inventory slot 0), [3]=EMPTY_ID,
    //         [4]=3 (fame rank 3), [5]=99 (out-of-range fame rank), [6]=9 (missing slot),
    //         [7]=1 (career 1), [8]=1 (level 1, empty desc).
    let locals: [i16; 9] = [14, PROP_ID as i16, 0, EMPTY_ID as i16, 3, 99, 9, 1, 1];
    let mut program = Program::link(
        &index,
        &catalog,
        [SIM_GUID, PROP_GUID, EMPTY_DESC_GUID, TOKEN_GUID],
    )
    .expect("link synthetic program");
    program.expansions = 0x20;
    program.careers = Some(VmCareers {
        list: vec![vm_career1, vm_career0],
        grades: LoadedStrings::Loaded(grade_entries),
        fame: LoadedStrings::Loaded(fame_entries),
        list_unknown: false,
    });
    let (prop_res, _) = res_by_guid[&PROP_GUID];
    {
        let lib = program.libraries.get_mut(&prop_res).unwrap();
        lib.strings
            .insert(300, templates.iter().map(|&s| s.to_owned()).collect());
        let mut entries = Vec::new();
        for (i, _) in templates.iter().enumerate() {
            let check_tree = 4300 + i as u16;
            let mut instructions: Vec<Instruction> = locals
                .iter()
                .enumerate()
                .map(|(slot, &val)| {
                    // Expression (opcode 2): local[slot] = literal(val)
                    let [l0, l1] = (slot as i16).to_le_bytes();
                    let [r0, r1] = val.to_le_bytes();
                    Instruction {
                        opcode: 2,
                        on_true: (slot + 1) as u8,
                        on_false: (slot + 1) as u8,
                        operands: [l0, l1, r0, r1, 0, 5, 25, 7],
                    }
                })
                .collect();
            // Add/Change Action String (opcode 50): table 300 in [0..2], 1-based entry in [4].
            let mut op = [0u8; 8];
            op[..2].copy_from_slice(&300u16.to_le_bytes());
            op[4] = (i + 1) as u8;
            instructions.push(Instruction {
                opcode: 50,
                on_true: 254,
                on_false: 255,
                operands: op,
            });
            lib.behaviors.insert(
                check_tree,
                Behavior {
                    format: 0x8002,
                    kind: 0,
                    args: 4,
                    locals: locals.len() as u16,
                    revision: 0,
                    instructions,
                },
            );
            entries.push(TtabEntry {
                action: 4096,
                test: check_tree,
                string_index: i as u32,
                flags: 0,
                autonomy: 50,
                attenuation_code: 0,
                attenuation: 0.25,
                joining_index: -1,
                motives: Vec::new(),
                flags2: 0,
            });
        }
        lib.interactions.insert(
            TTAB_ID,
            Some(InteractionTable {
                version: 7,
                interactions: entries,
            }),
        );
    }

    // Build `World` with female Sim (caller, career 1 level 0) and prop (attributes=[-7, SIM_ID]).
    let make_obj = |id: u16, guid: u32| Object {
        id,
        guid,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
        data: vec![0; 128],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    };
    let mut world = World::empty();
    world.types.insert(1, PROP_GUID);
    let mut sim = make_obj(SIM_ID, SIM_GUID);
    let mut pdata = vec![0i16; 88];
    pdata[31] = 1; // neighbor ID 1
    pdata[56] = 1; // career 1
    pdata[57] = 0; // level 0
    pdata[65] = 1; // female
    let idle = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    sim.person = Some(Box::new(Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: pdata,
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }));
    world.objects.insert(SIM_ID, sim);
    let mut prop = make_obj(PROP_ID, PROP_GUID);
    prop.attributes = vec![-7, SIM_ID as i16];
    world.objects.insert(PROP_ID, prop);
    world
        .objects
        .insert(EMPTY_ID, make_obj(EMPTY_ID, EMPTY_DESC_GUID));
    world
        .neighbors
        .inventories
        .push(sims_sim::neighbors::Inventory {
            neighbor: 1,
            items: vec![sims_sim::neighbors::Item {
                kind: 0,
                guid: TOKEN_GUID,
                count: 1,
            }],
        });

    // 1. Run the real VM `0x44bf1a` formatter via `Interpreter::pie_menu`.
    let interpreter = sims_vm::Interpreter::new(&program, &catalog, Stream::Global);
    let vm_menu = interpreter
        .pie_menu(&mut world, SIM_ID, PROP_ID)
        .expect("VM pie_menu formats all templates");
    assert_eq!(vm_menu.len(), templates.len());

    // 2. Push the matching dialog stack frame onto `SIM_ID` and compare `sims-ui`
    //    `format_text` and `Message::read_with_context` byte-for-byte with `sims-vm`!
    world
        .objects
        .get_mut(&SIM_ID)
        .unwrap()
        .stack
        .push(StackFrame {
            stack_object: PROP_ID as i16,
            tree: 4300,
            node: 0,
            parameters: Default::default(),
            locals: locals.to_vec().into(),
            primitive_state: 0,
            code_owner_type: 1,
        });
    let mut ctx = dialog::DialogContext {
        careers: Some(&ui_careers),
        fame: Some(&ui_fame),
        ..Default::default()
    };
    let labels = Labels::new(vec!["OK".into()]);
    for (i, (&raw, entry)) in templates.iter().zip(&vm_menu).enumerate() {
        let vm_text = entry.name.as_deref().expect("VM formatted text");
        let ui_text = dialog::format_text(raw, SIM_ID, &world, &index, &catalog, &ctx);
        assert_eq!(
            ui_text, vm_text,
            "sims-ui format_text drifted from sims-vm 0x44bf1a on template #{i}: {raw:?}"
        );
        let rec = sims_sim::Dialog {
            caller: SIM_ID,
            operands: [0, 0, (i + 1) as u8, 5, 0, 0, (i + 1) as u8, 1 << 1],
            status: 0,
        };
        let msg = Message::read_with_context(&world, &index, &catalog, &labels, &rec, &mut ctx)
            .unwrap()
            .expect("rendered dialog message");
        assert_eq!(msg.title, vm_text, "dialog title mismatch on template #{i}");
        assert_eq!(msg.text, vm_text, "dialog body mismatch on template #{i}");
        assert_eq!(msg.buttons, vec!["Go Silver Whistle"]);
    }
}

/// 1.91's portrait atlas (`0x4e7082`) stretches a face whose third of
/// the `BMP_` 2002 strip is not the 35 by 41 face rect. Every person
/// type in the install has a 105 by 41 strip, so none is stretched: the
/// portrait (the HUD's, and the dialog's first cell, `0x4363e8`) is the
/// template's cell with the face copied pixel for pixel.
#[test]
fn every_installed_persons_face_fits_its_portrait_rect_exactly() {
    let Some(root) = common::install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to read the people's faces");
        return;
    };
    let install = Install::detect(&root).unwrap();
    let mut index = Index::build(&install).unwrap();
    let neighborhood = Neighborhood::open(&root.join("UserData")).unwrap();
    if let Some(characters) = neighborhood.characters().unwrap() {
        index.add_characters(&characters).unwrap();
    }
    let catalog = Catalog::build(&index).unwrap();
    let people: Vec<u32> = catalog
        .objects
        .iter()
        .filter(|object| object.kind == 2)
        .map(|object| object.guid)
        .collect();
    let faces = sims_ui::household::Faces::load(&index, &catalog, &people).unwrap();
    let ui = UiGraphics::open(&install).unwrap();
    let art = Art::load(&ui, US_ENGLISH, &dialog::RESOURCES).unwrap();
    let template = art
        .cell(sims_ui::household::TEMPLATE, 4, 0)
        .expect("the portrait template");
    let mut seen = 0;
    for &guid in &people {
        let Some(face) = faces.face(guid) else {
            continue;
        };
        assert_eq!((face.width, face.height), (35, 41), "{guid:#010x}");
        let portrait = faces.portrait(&art, guid, 0).unwrap();
        for y in 0..45 {
            for x in 0..45 {
                let want = if (5..40).contains(&x) && (2..43).contains(&y) {
                    face.pixel(x - 5, y - 2)
                } else {
                    template.pixel(x, y)
                };
                assert_eq!(portrait.pixel(x, y), want, "{guid:#010x} ({x}, {y})");
            }
        }
        seen += 1;
    }
    assert!(seen >= 150, "{seen} faces");
}
