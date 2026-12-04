//! How a dialog is presented: modal and non-modal, anchored, large, titles, icons, buttons and presses.

use super::*;

#[test]
fn presentation_reads_the_operands_and_who_asked() {
    // Operand 7 bit 7 set: non-modal; operand 5 bit 7: large.
    let mut operands = [0u8; 8];
    assert_eq!(
        Presentation::from_operands(&operands),
        Presentation::default()
    );
    assert!(Presentation::default().modal);
    operands[7] = 0x80 | (3 << 1);
    operands[5] = 0x80;
    let p = Presentation::from_operands(&operands);
    assert!(!p.modal && p.large && !p.anchored && !p.hide_title);

    let mut world = World::empty();
    world
        .objects
        .insert(9, crate::house::tests::object(9, TUTORIAL_CONTROLLER, 0, 0));
    world
        .objects
        .insert(4, crate::house::tests::object(4, 77, 0, 0));
    let asked = |caller| Dialog {
        caller,
        operands,
        status: 0,
    };
    // Neither owning events nor the tutorial controller.
    let p = Presentation::capture(&asked(4), &world);
    assert!(!p.anchored && !p.hide_title && !p.modal && p.large);
    // The event owner's dialog is anchored.
    world.event_owner = 4;
    assert!(Presentation::capture(&asked(4), &world).anchored);
    // The tutorial controller's has no title.
    let p = Presentation::capture(&asked(9), &world);
    assert!(p.hide_title && !p.anchored);
    // No caller: neither, even when no object owns events.
    world.event_owner = 0;
    let p = Presentation::capture(&asked(0), &world);
    assert!(!p.anchored && !p.hide_title);
}

#[test]
fn the_pending_dialog_is_the_modal_one_the_lot_waits_on() {
    let record = |caller, flags, status| sims_sim::Dialog {
        caller,
        operands: [0, 0, 0, 0, 0, 0, 0, flags],
        status,
    };
    let mut world = World::empty();
    world.dialogs.records = vec![record(10, 0x81, 1), record(11, 0x00, 1)];
    assert_eq!(pending(&world).map(|r| r.caller), Some(11));
    world.dialogs.records = vec![record(10, 0x81, 1), record(11, 0x00, 5)];
    assert_eq!(pending(&world).map(|r| r.caller), Some(10));
    world.dialogs.records = vec![record(12, 0x80, 2)];
    assert_eq!(pending(&world), None);
}

#[test]
fn a_non_modal_dialog_has_a_dismiss_box_and_no_buttons_below() {
    let art = art();
    let modal = layout([800, 600], &message("B", 1), &art).unwrap();
    let laid = layout([800, 600], &presented("B", 1, NON_MODAL), &art).unwrap();
    // One button: the 12 by 11 box 5 in from the top right corner.
    assert_eq!(laid.buttons.len(), 1);
    let r = laid.rect;
    let dismiss = laid.buttons[0];
    assert_eq!(dismiss, dismiss_rect(r));
    assert_eq!(dismiss, Rect::new(r.x + r.width - 12 - 5, r.y + 5, 12, 11));
    // No button row: the dialog is the button's height and 9 shorter
    // (INSET + text + 18 + 12, not + 33 + 9 more).
    assert_eq!(modal.rect.height - r.height, BUTTON_SIZE[1] + PAD);
    // The box answers with the first button; presses elsewhere on it,
    // or just outside the box, answer nothing.
    assert_eq!(
        press(&laid, [dismiss.x, dismiss.y]),
        Some(Command::AnswerDialog {
            caller: 7,
            button: 0
        })
    );
    assert_eq!(
        press(&laid, [dismiss.x + 11, dismiss.y + 10]),
        Some(Command::AnswerDialog {
            caller: 7,
            button: 0
        })
    );
    assert_eq!(press(&laid, [dismiss.x + 12, dismiss.y]), None);
    assert_eq!(press(&laid, [dismiss.x, dismiss.y + 11]), None);
    assert_eq!(press(&laid, [r.x + 2, r.y + r.height - 2]), None);
    // A modal dialog's buttons are along its bottom as before.
    assert_eq!(modal.buttons.len(), 1);
    assert_eq!(
        modal.buttons[0].y + modal.buttons[0].height,
        modal.rect.y + modal.rect.height - 21
    );
    // A non-modal dialog with no buttons has no box.
    let none = layout([800, 600], &presented("B", 0, NON_MODAL), &art).unwrap();
    assert!(none.buttons.is_empty());
}

#[test]
fn a_non_modal_dialog_draws_its_dismiss_box_not_a_button() {
    let mut art = art();
    // Cells 0..3 of the dismiss art in distinct colours.
    let mut sheet = Image {
        width: 48,
        height: 11,
        rgba: vec![0; 48 * 11 * 4],
    };
    for (n, px) in sheet.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let cell = (n % 48) / 12;
        px.copy_from_slice(&[10 + cell as u8, 20, 30, 255]);
    }
    art.insert(DISMISS, sheet);
    let m = presented("B", 1, NON_MODAL);
    let laid = layout([800, 600], &m, &art).unwrap();
    let d = laid.buttons[0];
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut frame, &art, &m, &laid, None);
    assert_eq!(frame.pixel(d.x, d.y), Some([10, 20, 30]), "normal cell");
    assert_eq!(frame.pixel(d.x + 11, d.y + 10), Some([10, 20, 30]));
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut frame, &art, &m, &laid, Some([d.x + 1, d.y + 1]));
    assert_eq!(frame.pixel(d.x, d.y), Some([12, 20, 30]), "hover cell");
    // Without the art an outline still marks it.
    let bare = super::tests::art();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut frame, &bare, &m, &laid, None);
    assert_eq!(frame.pixel(d.x, d.y), Some(LABEL));
}

#[test]
fn an_anchored_dialog_sits_by_the_event_icon_home() {
    let art = art();
    let anchored = Presentation {
        anchored: true,
        ..NON_MODAL
    };
    for size in [[800, 600], [1024, 768]] {
        let laid = layout(size, &presented("B B B", 1, anchored), &art).unwrap();
        // The icon's home is (w - 46, 1)..(w - 1, 46), in the top right
        // quarter: the dialog's top right goes on its top right
        // (0x523e83), so at 800 wide it is at (799 - w, 1).
        assert_eq!(laid.rect.x + laid.rect.width, size[0] - 1);
        assert_eq!(laid.rect.y, 1);
        let home = crate::tutorial_icon::home(Rect::new(0, 0, size[0], size[1]));
        let explicit = layout_with_anchor(size, &presented("B B B", 1, anchored), &art, Some(home));
        assert_eq!(explicit, Some(laid.clone()));
        // The lines move with it.
        assert!(
            laid.lines
                .iter()
                .all(|(_, [x, y])| *x >= laid.rect.x && *y >= 0)
        );
    }
    // Taller than the window: kept to its bottom, so its buttons are
    // reachable.
    let modal_anchored = Presentation {
        anchored: true,
        ..Presentation::default()
    };
    let tall = layout(
        [800, 60],
        &presented("B B B B B B B B B B", 1, modal_anchored),
        &art,
    )
    .unwrap();
    assert!(tall.rect.height > 60, "{:?}", tall.rect);
    assert_eq!(tall.rect.y + tall.rect.height, 60);
    let b = tall.buttons[0];
    assert!(b.y >= 0 && b.y + b.height <= 60, "{b:?}");
    // Non-modal and taller than the window: kept to its top, so its
    // dismiss box is reachable, anchored or not.
    for anchored in [true, false] {
        let p = Presentation {
            anchored,
            ..NON_MODAL
        };
        let tall = layout([800, 20], &presented("B B B B B B B B B B", 1, p), &art).unwrap();
        assert!(tall.rect.height > 20, "{:?}", tall.rect);
        assert_eq!(tall.rect.y, 0);
        let d = tall.buttons[0];
        assert!(d.y >= 0 && d.y + d.height <= 20, "{d:?}");
    }
    // Not anchored: centered, modal or not.
    let centered = layout([800, 600], &presented("B", 1, NON_MODAL), &art).unwrap();
    assert_eq!(
        centered.rect.x,
        (800 - centered.rect.width) / 2,
        "a non-anchored non-modal dialog is centered"
    );
}

#[test]
fn a_large_dialog_aims_at_1_2_not_2() {
    let art = art();
    // A long text gives the search room to reach either aim.
    let text = "B ".repeat(400);
    let plain = layout(
        [4000, 4000],
        &presented(&text, 1, Presentation::default()),
        &art,
    )
    .unwrap();
    let large = layout(
        [4000, 4000],
        &presented(
            &text,
            1,
            Presentation {
                large: true,
                ..Presentation::default()
            },
        ),
        &art,
    )
    .unwrap();
    let ratio = |r: Rect| f64::from(r.width) / f64::from(r.height);
    assert!(
        (ratio(plain.rect) - ASPECT).abs() < (ratio(plain.rect) - LARGE_ASPECT).abs(),
        "plain {:?}",
        plain.rect
    );
    assert!(
        (ratio(large.rect) - LARGE_ASPECT).abs() < (ratio(large.rect) - ASPECT).abs(),
        "large {:?}",
        large.rect
    );
    assert!(large.rect.width < plain.rect.width);
}

#[test]
fn a_hidden_title_takes_no_room_and_is_not_drawn() {
    let art = art();
    let hidden = Presentation {
        hide_title: true,
        ..Presentation::default()
    };
    let mut untitled = message("B", 1);
    untitled.title.clear();
    let shown = layout([800, 600], &message("B", 1), &art).unwrap();
    let laid = layout([800, 600], &presented("B", 1, hidden), &art).unwrap();
    let none = layout([800, 600], &untitled, &art).unwrap();
    // Laid out as if it had no title.
    assert_eq!(laid.rect, none.rect);
    assert_eq!(laid.lines, none.lines);
    assert!(laid.rect.height < shown.rect.height);
    // Nothing drawn where the title would go: the frame is the same
    // as the untitled dialog's.
    let m = presented("B", 1, hidden);
    let mut a = Frame::new(800, 600, [0, 0, 0]);
    let mut b = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut a, &art, &m, &laid, None);
    draw(&mut b, &art, &untitled, &none, None);
    assert!(a == b, "a hidden title draws nothing");
}

#[test]
fn a_picture_icon_is_bmp_5000_plus_operand_1() {
    // Icon mode 3 (operand 7 bits 1 to 3) loads `BMP_` 5000 + operand 1
    // from the caller's file; the 5000 to 5024 pictures a tutorial
    // dialog shows are that range.
    let picture = |id: u16, w: u16, h: u16| {
        let mut bmp = Vec::new();
        let row = (usize::from(w) * 3).div_ceil(4) * 4;
        let size = 54 + row * usize::from(h);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(size as u32).to_le_bytes());
        bmp.extend_from_slice(&[0; 4]);
        bmp.extend_from_slice(&54u32.to_le_bytes());
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&i32::from(w).to_le_bytes());
        bmp.extend_from_slice(&i32::from(h).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&24u16.to_le_bytes());
        bmp.extend_from_slice(&[0; 24]);
        bmp.resize(size, 0x40);
        sims_formats::iff::ChunkData {
            tag: *b"BMP_",
            id,
            flags: 0x10,
            label: String::new(),
            data: bmp,
        }
    };
    let bytes = sims_formats::iff::write(&[picture(5000, 3, 2), picture(5024, 5, 4)]).unwrap();
    let iff = Iff::parse(bytes).unwrap();
    let labels = Labels::default();
    let mut operands = [0u8; 8];
    operands[7] = 0x80 | (3 << 1);
    for (n, size) in [(0u8, (3, 2)), (24, (5, 4))] {
        operands[1] = n;
        let m = Message::from_file(&iff, &labels, 3, &operands)
            .unwrap()
            .unwrap();
        let icon = m.icon.expect("picture");
        assert_eq!((icon.width, icon.height), size);
        assert!(!m.presentation.modal);
    }
    // Another icon mode loads no picture.
    operands[7] = 0x80 | (2 << 1);
    operands[1] = 0;
    let m = Message::from_file(&iff, &labels, 3, &operands)
        .unwrap()
        .unwrap();
    assert!(m.icon.is_none());
    // A picture that is not there: none.
    operands[7] = 3 << 1;
    operands[1] = 7;
    let m = Message::from_file(&iff, &labels, 3, &operands)
        .unwrap()
        .unwrap();
    assert!(m.icon.is_none() && m.presentation.modal);
}

#[test]
fn a_dialogs_strings_end_at_a_zero_byte() {
    // Each string is fetched through `strlen` (0x4369de, 0x436a3d): the
    // message ends at its zero byte, and a title that is then empty
    // takes the default.
    let mut table = 2u16.to_le_bytes().to_vec();
    for text in [&b"A\n\0B\nC"[..], b"\0X"] {
        table.push(u8::try_from(text.len()).unwrap());
        table.extend_from_slice(text);
    }
    let bytes = sims_formats::iff::write(&[sims_formats::iff::ChunkData {
        tag: *b"STR#",
        id: STRINGS,
        flags: 0x10,
        label: String::new(),
        data: table,
    }])
    .unwrap();
    let iff = Iff::parse(bytes).unwrap();
    let labels = Labels::default();
    let mut operands = [0u8; 8];
    operands[2] = 1;
    let plain = Message::from_file(&iff, &labels, 3, &operands)
        .unwrap()
        .unwrap();
    assert_eq!(plain.text, "A\n");
    operands[6] = 2;
    let cut = Message::from_file(&iff, &labels, 3, &operands)
        .unwrap()
        .unwrap();
    assert_eq!(cut.title, plain.title);
}

#[test]
fn the_title_is_centered_on_the_last_passs_width() {
    // With no icon the title is centered on the dialog's width as the
    // search's last pass left it, not the width it ends at (0x5243b5).
    let laid = layout([800, 600], &message("B", 1), &art()).unwrap();
    assert_eq!(laid.title[0] - laid.rect.x, 106);
    assert_eq!(laid.title[1] - laid.rect.y, 21);
}

#[test]
fn buttons_spread_evenly_across_the_text() {
    // The text is at least 130 a button wide: 390 for three, so the
    // dialog is 432, with gaps of (390 - 300) / 4 = 22 around them.
    let laid = layout([800, 600], &message("B", 3), &art()).unwrap();
    let r = laid.rect;
    assert_eq!(r.width, 432);
    let starts: Vec<i32> = laid.buttons.iter().map(|b| b.x - r.x).collect();
    assert_eq!(starts, [21 + 22, 21 + 22 + 100 + 22, 21 + 22 + 200 + 44]);
    // Two: (260 - 200) / 3 = 20.
    let laid = layout([800, 600], &message("B", 2), &art()).unwrap();
    let starts: Vec<i32> = laid.buttons.iter().map(|b| b.x - laid.rect.x).collect();
    assert_eq!(laid.rect.width, 302);
    assert_eq!(starts, [41, 161]);
    // 18 under the text, and 21 from the bottom.
    for b in &laid.buttons {
        assert_eq!(b.y + b.height, laid.rect.y + laid.rect.height - 21);
    }
}

#[test]
fn lines_go_beside_the_icon_then_under_it() {
    let font = crate::font::tests::font();
    let chars = |t: &str| t.chars().collect::<Vec<char>>();
    // A 2-high line, a band of one line and 1 across: "B " beside
    // (2 wide), then "B B" under it at the full 3.
    let b = text_box(&font, &chars("B B B"), 3, [1, 2]);
    assert_eq!(
        (b.beside, b.below, b.height),
        (vec!["B ".to_owned()], vec!["B B".to_owned()], 4)
    );
    // One line left over that fits beside the icon stays there.
    let b = text_box(&font, &chars("B B"), 3, [1, 2]);
    assert_eq!(b.beside, ["B ", "B"]);
    assert!(b.below.is_empty());
    assert_eq!(b.height, 4);
    // All of it beside: the band's height.
    let b = text_box(&font, &chars("B"), 3, [1, 6]);
    assert_eq!((b.beside.len(), b.height), (1, 6));
    // No text, no icon: nothing.
    assert_eq!(text_box(&font, &[], 3, [0, 0]).height, 0);
}

#[test]
fn no_room_beside_the_icon_is_one_line_there() {
    // 0x5352e0: the line count at a width of exactly 0 is 1 (0x60b793),
    // which a band of one line holds, so the text goes beside the icon in
    // a box one line high; its draw (0x60b4a1) stops at the box's bottom
    // (0x60b510), so the first word alone shows, nothing goes under, and
    // the box keeps the band's height.
    let font = crate::font::tests::font();
    let chars = |t: &str| t.chars().collect::<Vec<char>>();
    let b = text_box(&font, &chars("B B B"), 1, [1, 2]);
    assert_eq!(
        (b.beside, b.below, b.height, b.promoted),
        (vec!["B ".to_owned()], Vec::<String>::new(), 2, false)
    );
    // A band shorter than a line holds none: all of it goes under, at the
    // full width (0x535321).
    let b = text_box(&font, &chars("B B B"), 1, [1, 1]);
    assert!(b.beside.is_empty());
    assert_eq!(b.below.len(), 3);
    // One less across is counted as usual: one word a line, the first
    // beside, the rest under.
    let b = text_box(&font, &chars("B B B"), 1, [2, 2]);
    assert_eq!(b.beside, ["B "]);
    assert_eq!(b.below.len(), 2);
}

#[test]
fn the_line_left_over_fits_beside_the_icon_by_the_fonts_measure() {
    // 0x5350ad measures it with 0x60b7e2: its advances and the font's
    // `width_extra`. Digits advance 1; "11" left over is 2 + 1 wide,
    // past the 2 beside a 1-wide icon in a box 3 wide, so it goes under.
    let chars = |t: &str| t.chars().collect::<Vec<char>>();
    let font = crate::font::tests::digit_font(6);
    let line = font.line_height;
    let b = text_box(&font, &chars("11\n11"), 3, [1, line]);
    assert!(!b.promoted);
    assert_eq!(
        (b.beside, b.below),
        (vec!["11".to_owned()], vec!["11".to_owned()])
    );
    // Without the extra it fits, and is drawn beside.
    let font = crate::font::tests::digit_font(0);
    let b = text_box(&font, &chars("11\n11"), 3, [1, line]);
    assert!(b.promoted);
    assert_eq!(b.beside, ["11", "11"]);
}

#[test]
fn the_icons_band_rounds_to_whole_lines() {
    // An icon 10 by 11 at 21 reaches 18 under it, to 50. The text is
    // first put 18 under the title's box as it was made, the title's
    // line (2) and 4 more (0x524006): 21 + 6 + 18 = 45. So 5, which
    // rounds down to 2 lines (4) beside the icon, from where the text
    // is finally put, 21 + 2 + 18 = 41.
    let mut m = message(&vec!["B"; 2000].join(" "), 1);
    m.icon = Some(Image {
        width: 10,
        height: 11,
        rgba: vec![255; 10 * 11 * 4],
    });
    let laid = layout([800, 600], &m, &art()).unwrap();
    let at: Vec<[i32; 2]> = laid
        .lines
        .iter()
        .map(|(_, [x, y])| [x - laid.rect.x, y - laid.rect.y])
        .collect();
    assert_eq!(&at[..3], [[49, 41], [49, 43], [21, 45]]);
    assert_eq!(laid.icon, Some([laid.rect.x + 21, laid.rect.y + 21]));
    // An icon 4 shorter reaches 1 past that first top, which rounds to
    // no line: all the text goes under the icon's band.
    m.icon = Some(Image {
        width: 10,
        height: 7,
        rgba: vec![255; 10 * 7 * 4],
    });
    let laid = layout([800, 600], &m, &art()).unwrap();
    let [x, y] = laid.lines[0].1;
    assert_eq!([x - laid.rect.x, y - laid.rect.y], [21, 41]);
    // The band is measured down from the frame's vertical inset, not
    // its horizontal one: a frame 60 by 36 has insets 20 across and 12
    // down, which moves the lines across only.
    m.icon = Some(Image {
        width: 10,
        height: 11,
        rgba: vec![255; 10 * 11 * 4],
    });
    let mut wide_frame = art();
    wide_frame.insert(
        m.frame.resource_id(),
        Image {
            width: 60,
            height: 36,
            rgba: vec![255; 60 * 36 * 4],
        },
    );
    let laid = layout([800, 600], &m, &wide_frame).unwrap();
    let at: Vec<[i32; 2]> = laid
        .lines
        .iter()
        .map(|(_, [x, y])| [x - laid.rect.x, y - laid.rect.y])
        .collect();
    assert_eq!(&at[..3], [[57, 41], [57, 43], [29, 45]]);
}

#[test]
fn a_line_left_over_beside_a_short_icon_goes_up_by_the_band() {
    // An icon 10 by 4 reaches 4 + 21 + 18 = 43, 2 above where the text
    // is first put (45): a band of -1 line (0x5351cc). One line of text
    // fits beside the icon, so it is drawn the band's lines down from
    // the text's top (0x5350b8), 2 above it.
    let mut m = message("B", 1);
    m.icon = Some(Image {
        width: 10,
        height: 4,
        rgba: vec![255; 10 * 4 * 4],
    });
    let laid = layout([800, 600], &m, &art()).unwrap();
    let [x, y] = laid.lines[0].1;
    assert_eq!([x - laid.rect.x, y - laid.rect.y], [49, 39]);
}

#[test]
fn a_dialogs_text_ends_at_a_line_that_starts_with_a_zero_byte() {
    // A message not loaded from a resource can hold a zero byte. Its text
    // is one wrapped draw (0x535176), which stops there (0x60b510); the
    // dialog keeps the height it measured.
    let whole = layout([800, 600], &message("A\nB\nC", 1), &art()).unwrap();
    let cut = layout([800, 600], &message("A\n\0B\nC", 1), &art()).unwrap();
    let texts: Vec<&str> = cut.lines.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(texts, ["A"]);
    assert_eq!(cut.rect, whole.rect);
}

#[test]
fn the_width_is_searched_for_twice_the_height() {
    // A dialog of a 2-high line per `B` 1 wide: the search ends within
    // 20 of where the dialog is twice as wide as tall.
    let text = vec!["B"; 400].join(" ");
    let laid = layout([4000, 3000], &message(&text, 1), &art()).unwrap();
    let r = laid.rect;
    let ratio = f64::from(r.width) / f64::from(r.height);
    assert!((1.8..2.4).contains(&ratio), "{r:?}");
    // A short one grows to it: 21 + 2 + 18 + 2 + 18 + 33 + 21 = 115
    // high, from 172 wide (the 130 one button needs and 42).
    let laid = layout([800, 600], &message("B", 1), &art()).unwrap();
    assert_eq!(laid.rect.height, 115);
    assert!((210..=250).contains(&laid.rect.width), "{:?}", laid.rect);
}

#[test]
fn buttons_at_the_edges_of_i32_do_not_overflow() {
    let art = art();
    let mut frame = Frame::new(40, 40, [0, 0, 0]);
    let layout = Layout {
        caller: 1,
        rect: Rect::new(i32::MAX - 5, i32::MIN, i32::MAX, 10),
        icon: None,
        title: [0, 0],
        lines: Vec::new(),
        entry: None,
        secondary_entry: None,
        choices: Vec::new(),
        buttons: vec![
            Rect::new(i32::MAX - 5, i32::MAX - 2, i32::MAX, 33),
            Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX),
            Rect::new(-50, 0, 100, 33),
        ],
    };
    draw(
        &mut frame,
        &art,
        &message("", 3),
        &layout,
        Some([i32::MAX, i32::MAX]),
    );
    assert_eq!(frame.pixel(10, 10), Some([255, 255, 255]));
}

#[test]
fn labels_count_from_one() {
    let labels = Labels::new(vec!["OK".into(), "Cancel".into()]);
    assert_eq!(labels.get(1), "OK");
    assert_eq!(labels.get(0), MISSING);
    assert_eq!(labels.get(9), MISSING);
}

#[test]
fn a_press_answers_with_the_button_under_it() {
    let layout = Layout {
        caller: 15,
        rect: Rect::new(0, 0, 300, 200),
        icon: None,
        title: [0, 0],
        lines: Vec::new(),
        entry: None,
        secondary_entry: None,
        choices: Vec::new(),
        buttons: vec![Rect::new(10, 150, 100, 33), Rect::new(128, 150, 100, 33)],
    };
    assert_eq!(
        press(&layout, [130, 160]),
        Some(Command::AnswerDialog {
            caller: 15,
            button: 1
        })
    );
    assert_eq!(press(&layout, [5, 5]), None);
}

#[test]
fn an_anchored_dialog_goes_by_the_corner_of_the_quarter_its_anchor_overlaps_most() {
    let size = [800, 600];
    let dialog = [200, 100];
    // Each quarter, an anchor wholly inside it.
    for (anchor, at) in [
        (Rect::new(10, 20, 30, 40), [10, 20]),
        (Rect::new(700, 20, 30, 40), [730 - 200, 20]),
        (Rect::new(10, 500, 30, 40), [10, 540 - 100]),
        (Rect::new(700, 500, 30, 40), [730 - 200, 540 - 100]),
    ] {
        assert_eq!(anchored_origin(size, dialog, anchor), at, "{anchor:?}");
    }
    // The event icon's home at 800 wide: (799 - w, 1).
    let home = crate::tutorial_icon::home(Rect::new(0, 0, 800, 600));
    assert_eq!(anchored_origin(size, dialog, home), [599, 1]);
    // Across the middle: the larger share wins (here the bottom right).
    let straddle = Rect::new(390, 290, 30, 30);
    assert_eq!(
        anchored_origin(size, dialog, straddle),
        [420 - 200, 320 - 100]
    );
    // A tie keeps the earlier quarter: split evenly left and right, top.
    let tie = Rect::new(390, 10, 20, 20);
    assert_eq!(anchored_origin(size, dialog, tie), [390, 10]);
    // No overlap: the top left rule. Nothing is clamped to the window.
    let outside = Rect::new(-500, -500, 10, 10);
    assert_eq!(anchored_origin(size, dialog, outside), [-500, -500]);
    let edge = Rect::new(790, 590, 10, 10);
    assert_eq!(anchored_origin(size, dialog, edge), [600, 500]);
    // The middle is truncated: a 801-wide window splits at 400.
    let right_of_middle = Rect::new(400, 0, 1, 1);
    assert_eq!(
        anchored_origin([801, 600], dialog, right_of_middle),
        [401 - 200, 0]
    );
}

#[test]
fn an_anchored_dialog_takes_the_anchor_it_is_given_and_a_centered_one_ignores_it() {
    let art = art();
    let anchored = Presentation {
        anchored: true,
        ..NON_MODAL
    };
    let m = presented("B B B", 1, anchored);
    let anchor = Rect::new(40, 450, 120, 60);
    let laid = layout_with_anchor([800, 600], &m, &art, Some(anchor)).unwrap();
    // Bottom left quarter: its bottom left on the anchor's.
    assert_eq!(
        [laid.rect.x, laid.rect.y + laid.rect.height],
        [40, 510],
        "{:?}",
        laid.rect
    );
    assert_eq!(laid.buttons, vec![dismiss_rect(laid.rect)]);
    // Not anchored: centered whatever the anchor.
    let plain = presented("B B B", 1, NON_MODAL);
    assert_eq!(
        layout_with_anchor([800, 600], &plain, &art, Some(anchor)),
        layout([800, 600], &plain, &art)
    );
}

#[test]
fn an_anchored_dialog_cut_down_to_the_window_keeps_to_its_top_right() {
    let art = art();
    let anchored = Presentation {
        anchored: true,
        ..NON_MODAL
    };
    // Narrower than the dialog's own margins: flush right, so the dismiss
    // box at its top right is on screen.
    let narrow = layout([20, 600], &presented("B B B", 1, anchored), &art).unwrap();
    assert_eq!(narrow.rect.x + narrow.rect.width, 20, "{:?}", narrow.rect);
    assert_eq!(narrow.rect.y, 0);
    let d = narrow.buttons[0];
    assert!(d.x >= 0 && d.x + d.width <= 20, "{d:?}");
}

#[test]
fn an_extreme_anchor_does_not_overflow_the_layout() {
    let art = art();
    let anchored = Presentation {
        anchored: true,
        ..NON_MODAL
    };
    let m = presented("B B B", 1, anchored);
    for anchor in [
        Rect::new(i32::MAX, 0, 1, 1),
        Rect::new(i32::MIN, i32::MIN, 1, 1),
        Rect::new(500, 10, i32::MAX, 20),
        Rect::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX),
    ] {
        let laid = layout_with_anchor([800, 600], &m, &art, Some(anchor)).unwrap();
        let bound = -(1 << 20)..=1 << 20;
        assert!(
            bound.contains(&laid.rect.x) && bound.contains(&laid.rect.y),
            "{anchor:?}"
        );
    }
    // The corner is exact while it is representable: right - width,
    // with a right edge (500 + i32::MAX) beyond `i32` itself.
    assert_eq!(
        anchored_origin([800, 600], [600, 100], Rect::new(500, 10, i32::MAX, 20)),
        [i32::MAX - 100, 10]
    );
}
