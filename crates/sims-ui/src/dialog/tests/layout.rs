//! Icons, the frame, and laying out radio, long, entry and icon dialogs.

use super::*;

/// 0x436552..0x436850: the split, the case, `atol` and the six
/// categories, from the instructions.
#[test]
fn a_named_icon_reads_its_category_and_number() {
    for (text, id, button_cell) in [
        ("gz 4500", 4500, true),
        ("GZ 4 5 0 0", 4500, true),
        ("gzi 4500", 4500, false),
        ("GzI \t+4500tail", 4500, false),
        ("gz -1", -1, true),
        ("gz 4294967297", 1, true),
        ("gz  4500", 4500, true),
    ] {
        assert_eq!(
            named_icon(text),
            Some(NamedIcon::Global { id, button_cell }),
            "{text}"
        );
    }
    // No category the original knows, or a number of 0: no icon. A tab
    // is no separator, and a NUL ends the string.
    for text in [
        "",
        "gz",
        "gzi zero",
        "gz 0",
        "gz 4294967296",
        "gz\t4500",
        "pic 5",
        "my 0",
        "gz\0 4500",
    ] {
        assert_eq!(named_icon(text), None, "{text}");
    }
    assert_eq!(named_icon("My 5001"), Some(NamedIcon::Mine(5001)));
    assert_eq!(
        named_icon("guid 0x10"),
        Some(NamedIcon::Type(0)),
        "atol stops at the x"
    );
    assert_eq!(named_icon("GUID -1"), Some(NamedIcon::Type(u32::MAX)));
    assert_eq!(named_icon("rel"), Some(NamedIcon::Relation));
    assert_eq!(named_icon("REL 7"), Some(NamedIcon::Relation));
    for (text, job) in [("JOB -1", -1), ("job", 0), ("Job 2 1", 21), ("job 22", 22)] {
        assert_eq!(named_icon(text), Some(NamedIcon::Job(job)), "{text}");
    }
}

#[test]
fn a_job_icon_is_one_of_22_rows_and_school_is_row_11() {
    assert_eq!(job_row(-1), Some(11));
    assert_eq!(job_row(0), Some(0));
    assert_eq!(job_row(21), Some(21));
    assert_eq!(job_row(22), None);
    assert_eq!(job_row(-2), None);
    let mut art = Art::default();
    let mut strip = Image {
        width: 84,
        height: 22 * 63,
        rgba: vec![0; 84 * 22 * 63 * 4],
    };
    // Mark row 11's first pixel.
    let at = (11 * 63 * 84 * 4) as usize;
    strip.rgba[at..at + 4].copy_from_slice(&[1, 2, 3, 255]);
    art.insert(crate::hud::id::JOB_POPUP, strip);
    let school = job_picture(&art, -1).unwrap();
    assert_eq!((school.width, school.height), (84, 63));
    assert_eq!(&school.rgba[..4], &[1, 2, 3, 255]);
    assert!(job_picture(&art, 22).is_none());
}

#[test]
fn a_gz_icon_keeps_the_first_quarter_and_gzi_all_of_it() {
    let strip = Image {
        width: 260,
        height: 33,
        rgba: vec![255; 260 * 33 * 4],
    };
    let cell = global_picture(strip.clone(), true).unwrap();
    assert_eq!((cell.width, cell.height), (65, 33));
    let whole = global_picture(strip, false).unwrap();
    assert_eq!((whole.width, whole.height), (260, 33));
}

#[test]
fn the_frame_is_mitred_and_filled() {
    assert_eq!(frame_color(0, 50, 100, 100), rgb565(LEFT[0]));
    assert_eq!(frame_color(50, 0, 100, 100), rgb565(TOP[0]));
    assert_eq!(frame_color(99, 50, 100, 100), rgb565(RIGHT[0]));
    assert_eq!(frame_color(50, 99, 100, 100), rgb565(BOTTOM[0]));
    assert_eq!(frame_color(50, 50, 100, 100), FILL);
    assert_eq!(frame_color(1, 3, 100, 100), rgb565(LEFT[1]));
}

/// `0x52747a..0x527505` and `0x5279dc`: a radio dialog is the generic
/// confirmation plus one row per choice above its OK and Cancel, the
/// first row checked; only a box takes a press, and the checked row
/// draws from the selected strip, a hovered one from cell 2.
#[test]
fn a_radio_dialog_stacks_its_rows_above_ok_and_cancel() {
    let mut art = art();
    art.insert(RADIO, radio_strip(100));
    art.insert(RADIO_SELECTED, radio_strip(200));
    let choices = vec!["Aa".to_string(), "Bbbbbb".to_string()];
    let m = Message::radio("T", "B", choices, "OK", "Cancel");
    assert_eq!(m.buttons, ["OK", "Cancel"]);
    assert_eq!(m.frame, FrameStyle::Generic);
    let plain = Message::confirm("T", "B", vec!["OK".into(), "Cancel".into()])
        .with_frame(FrameStyle::Generic);
    let laid = layout([800, 600], &m, &art).unwrap();
    let base = layout([800, 600], &plain, &art).unwrap();
    assert!(base.choices.is_empty());
    let font = art.font(BODY_FONT).unwrap();
    let row_h = 20.max(font.line_height);
    // 0x40 in place of 0x38, and a row plus 8 per choice.
    assert_eq!(laid.rect.height, base.rect.height + 8 + 2 * (row_h + 8));
    assert_eq!(laid.rect.width, base.rect.width, "labels do not widen it");
    assert_eq!(laid.choices.len(), 2);
    let btn_y = laid.buttons[0].y;
    let (first, first_label) = laid.choices[0];
    let (second, second_label) = laid.choices[1];
    assert_eq!(second.y + row_h + 16, btn_y, "32 up from the bottom");
    assert_eq!(second.y - first.y, row_h, "one row apart");
    assert_eq!((first.width, first.height), (20, 20));
    assert_eq!(first.x, second.x);
    assert_eq!(first_label, [first.x + 28, first.y]);
    assert_eq!(second_label[0], first_label[0]);
    // The box and the widest label are centered together.
    let label_w = font.width("Aa").max(font.width("Bbbbbb"));
    assert_eq!(
        first.x - laid.rect.x,
        (laid.rect.width - 20 - label_w - 8) / 2
    );
    assert_eq!(choice_at(&laid, [first.x + 3, first.y + 3]), Some(0));
    assert_eq!(choice_at(&laid, [second.x + 19, second.y + 19]), Some(1));
    assert_eq!(choice_at(&laid, [first_label[0] + 2, first.y + 3]), None);
    assert_eq!(choice_at(&laid, [first.x - 1, first.y + 3]), None);
    assert_eq!(choice_at(&base, [first.x + 3, first.y + 3]), None);

    let state = DialogState::default();
    assert_eq!(state.choice, 0);
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    let hover = [second.x + 10, second.y + 10];
    draw_with_state(&mut frame, &art, &m, &laid, Some(hover), &state);
    assert_eq!(frame.pixel(first.x + 10, first.y + 10), Some([200, 0, 0]));
    assert_eq!(frame.pixel(hover[0], hover[1]), Some([100, 80, 0]));
    let state = DialogState {
        choice: 1,
        ..DialogState::default()
    };
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw_with_state(&mut frame, &art, &m, &laid, None, &state);
    assert_eq!(frame.pixel(first.x + 10, first.y + 10), Some([100, 0, 0]));
    assert_eq!(frame.pixel(second.x + 10, second.y + 10), Some([200, 0, 0]));
}

#[test]
fn a_long_message_leaves_the_buttons_on_screen() {
    let art = art();
    for text in ["A\n".repeat(60), "A\n".repeat(10_000)] {
        for buttons in 1..=3 {
            for size in [[800, 600], [100, 50], [0, 0]] {
                let layout = layout(size, &message(&text, buttons), &art).unwrap();
                assert!(!layout.lines.is_empty());
                if size[1] >= 200 {
                    assert!(layout.rect.width <= size[0], "{:?}", layout.rect);
                }
            }
        }
    }
}

#[test]
fn the_buttons_are_on_screen_in_any_window_wide_enough_for_them() {
    let art = art();
    let icon = |w: u32, h: u32| Image {
        width: w,
        height: h,
        rgba: vec![255; (w * h * 4) as usize],
    };
    let texts = ["B".to_owned(), "A\n".repeat(60), vec!["B"; 3000].join(" ")];
    let icons = [
        None,
        Some(icon(10, 7)),
        Some(icon(124, 256)),
        Some(icon(700, 900)),
    ];
    for text in &texts {
        for picture in &icons {
            for buttons in 1..=3 {
                let wide = 100 * buttons as i32;
                for size in [
                    [800, 600],
                    [800, 200],
                    [wide, 54],
                    [wide + 7, 600],
                    [640, 54],
                ] {
                    if size[0] < wide {
                        continue;
                    }
                    let mut m = message(text, buttons);
                    m.icon = picture.clone();
                    let laid = layout(size, &m, &art).unwrap();
                    assert_eq!(laid.buttons.len(), buttons);
                    for b in &laid.buttons {
                        let on = b.x >= 0
                            && b.x + b.width <= size[0]
                            && b.y >= 0
                            && b.y + b.height <= size[1];
                        assert!(
                            on,
                            "{size:?} {buttons} {:?} {b:?}",
                            picture.as_ref().map(|i| i.height)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_dialog_that_asks_for_text_has_an_entry_under_it() {
    let art = art();
    let mut m = message("B", 1);
    let plain = layout([800, 600], &m, &art).unwrap();
    assert_eq!(plain.entry, None);
    m.entry = Some(ENTRY_START.to_owned());
    let laid = layout([800, 600], &m, &art).unwrap();
    // 9 under the text (21 + 2 + 18 + 2 high), as wide as it, 36
    // high; the button 18 + 36 + 18 under the text.
    let field = laid.entry.unwrap();
    let text_bottom = laid.rect.y + 21 + 2 + 18 + 2;
    assert_eq!(field.y, text_bottom + 9);
    assert_eq!(
        (field.x, field.width),
        (laid.rect.x + 21, laid.rect.width - 42)
    );
    assert_eq!(field.height, 36);
    assert_eq!(laid.buttons[0].y, text_bottom + 18 + 36 + 18);
    assert_eq!(laid.rect.height, plain.rect.height + 54);
    // Drawn: its outline, at any place, without a panic.
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut frame, &art, &m, &laid, None);
    assert_eq!(frame.pixel(field.x, field.y), Some(LABEL));
    let mut far = laid.clone();
    far.entry = Some(Rect::new(i32::MAX - 3, i32::MIN, i32::MAX, i32::MAX));
    draw(&mut frame, &art, &m, &far, None);
}

#[test]
fn the_entry_takes_64_characters_and_no_control_characters() {
    let mut m = message("B", 1);
    assert!(!type_into(&mut m, 'a'));
    assert!(!erase(&mut m));
    m.entry = Some(String::new());
    for _ in 0..70 {
        type_into(&mut m, 'é');
    }
    assert_eq!(m.entry.as_ref().unwrap().chars().count(), ENTRY_MOST);
    assert!(!type_into(&mut m, 'x'));
    assert!(erase(&mut m));
    assert!(!type_into(&mut m, '\n'));
    assert!(type_into(&mut m, 'x'));
    assert!(m.entry.as_ref().unwrap().ends_with('x'));
    m.entry = Some(String::new());
    assert!(!erase(&mut m));
}

#[test]
fn a_long_entry_stays_inside_its_field_with_the_caret_in_view() {
    let font = crate::font::tests::font();
    let field = Rect::new(10, 10, 30, 36);
    let state = DialogState::default();
    let mut frame = Frame::new(100, 60, [0, 0, 0]);
    draw_entry(&mut frame, &font, field, &"A".repeat(ENTRY_MOST), &state);
    for y in 0..60 {
        for x in 0..100 {
            if !field.contains(x, y) {
                assert_eq!(frame.pixel(x, y), Some([0, 0, 0]), "{x}, {y}");
            }
        }
    }
    // The caret 3 short of the inside's right edge: x 11 + 28 - 3.
    assert!((11..45).any(|y| frame.pixel(36, y) == Some(LABEL)));
    assert!((11..45).all(|y| frame.pixel(37, y) == Some(ENTRY_FILL)));
    // A short entry starts 4 in, its caret right after it.
    let mut frame = Frame::new(100, 60, [0, 0, 0]);
    draw_entry(&mut frame, &font, field, "", &state);
    assert!((11..45).any(|y| frame.pixel(15, y) == Some(LABEL)));
}

#[test]
fn nine_slice_draws_corners_edges_and_center() {
    // 9x9 tile sheet (3x3 tiles of 3x3), each tile filled with its index 1..=9.
    let mut rgba = vec![0u8; 9 * 9 * 4];
    for y in 0..9 {
        for x in 0..9 {
            let tile = ((y / 3) * 3 + (x / 3) + 1) as u8;
            let idx = (y * 9 + x) * 4;
            rgba[idx..idx + 4].copy_from_slice(&[tile * 20, tile * 10, tile, 255]);
        }
    }
    let sheet = Image {
        width: 9,
        height: 9,
        rgba,
    };
    let mut frame = Frame::new(30, 24, [0, 0, 0]);
    draw_nine_slice(&mut frame, &sheet, Rect::new(2, 3, 20, 14));
    // Corners (tiles 1, 3, 7, 9).
    assert_eq!(frame.pixel(2, 3).unwrap()[2], 1);
    assert_eq!(frame.pixel(21, 3).unwrap()[2], 3);
    assert_eq!(frame.pixel(2, 16).unwrap()[2], 7);
    assert_eq!(frame.pixel(21, 16).unwrap()[2], 9);
    // Edges (tiles 2, 4, 6, 8) and center (tile 5).
    assert_eq!(frame.pixel(10, 3).unwrap()[2], 2);
    assert_eq!(frame.pixel(2, 9).unwrap()[2], 4);
    assert_eq!(frame.pixel(21, 9).unwrap()[2], 6);
    assert_eq!(frame.pixel(10, 16).unwrap()[2], 8);
    assert_eq!(frame.pixel(10, 9).unwrap()[2], 5);
}

#[test]
fn forty_five_square_icon_uses_sim_stub_size_and_centers_portrait() {
    let mut art = art();
    art.insert(
        ICON_STUB,
        Image {
            width: 133,
            height: 103,
            rgba: [10, 20, 30, 255].repeat(133 * 103),
        },
    );
    let portrait = Image {
        width: 45,
        height: 45,
        rgba: [200, 100, 50, 255].repeat(45 * 45),
    };
    let m = Message::notice("Sim", "Hello", "OK").with_icon(Some(portrait));
    let laid = layout([800, 600], &m, &art).unwrap();
    let at = laid.icon.unwrap();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(&mut frame, &art, &m, &laid, None);
    // Outer corner of 133x103 stub shows stub color; center (dx=44, dy=29) shows portrait.
    assert_eq!(frame.pixel(at[0], at[1]), Some([10, 20, 30]));
    assert_eq!(frame.pixel(at[0] + 44, at[1] + 29), Some([200, 100, 50]));
}
