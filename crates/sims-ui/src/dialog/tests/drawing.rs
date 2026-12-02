//! Drawing a dialog: initial selections, held buttons, nine-slice art and the save card.

use super::*;

#[test]
fn initial_text_selection_replaces_on_first_key_and_draws_generic_frame() {
    let mut msg = Message::prompt("Name", "Enter name:", ENTRY_START, vec!["OK".into()])
        .with_frame(FrameStyle::Generic);
    let mut state = DialogState::for_message(&msg);
    assert_eq!(state.selection, Some((0, ENTRY_START.len())));

    let mut art = art();
    // `FrameStyle::Generic` (`cTSWinGenDlg`) requests slot 5 (`0x5e5441`),
    // which binds to `PopupInfoTiles.bmp` (`3008`, `0x4efe3b..0x4efe59`).
    art.insert(
        BACKGROUND,
        Image {
            width: 36,
            height: 36,
            rgba: [0x20, 0x40, 0x60, 255].repeat(36 * 36),
        },
    );
    let laid = layout([800, 600], &msg, &art).unwrap();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw_with_state(&mut frame, &art, &msg, &laid, None, &state);
    assert_eq!(
        frame.pixel(laid.rect.x, laid.rect.y),
        Some([0x20, 0x40, 0x60])
    );

    // `Home` and `End` MUST clear the initial selection even when the caret
    // moves (`0x5f2c13`), so typing after `Home` prepends instead of replacing.
    let mut home_msg = msg.clone();
    let mut home_state = DialogState::for_message(&home_msg);
    assert!(home_state.home(&home_msg));
    assert_eq!(home_state.selection, None);
    assert_eq!(home_state.caret, Some(0));
    assert!(home_state.insert(&mut home_msg, 'X'));
    assert_eq!(home_msg.entry.as_deref(), Some("XHello world"));

    let mut end_msg = msg.clone();
    let mut end_state = DialogState::for_message(&end_msg);
    assert!(end_state.end(&end_msg));
    assert_eq!(end_state.selection, None);
    assert!(end_state.insert(&mut end_msg, '!'));
    assert_eq!(end_msg.entry.as_deref(), Some("Hello world!"));

    // First typed character replaces the entire initial selection (`0x5f462f`).
    assert!(state.insert(&mut msg, 'B'));
    assert_eq!(msg.entry.as_deref(), Some("B"));
    assert_eq!(state.selection, None);
    assert_eq!(state.caret, Some(1));

    // Backspace on an active selection clears the selected span.
    state.selection = Some((0, 1));
    assert!(state.backspace(&mut msg));
    assert_eq!(msg.entry.as_deref(), Some(""));
    assert_eq!(state.selection, None);
    assert_eq!(state.caret, Some(0));
}

#[test]
fn held_dialog_button_only_draws_pressed_while_pointer_is_inside() {
    let msg = Message::notice("Title", "Body", "OK");
    let mut art = art();
    // 4 distinct 20x33 button cells (cells 0..4 colored [10, 20, 30, 40]).
    let mut rgba = Vec::with_capacity(80 * 33 * 4);
    for _y in 0..33 {
        for cell in 0..4u8 {
            let v = (cell + 1) * 10;
            for _x in 0..20 {
                rgba.extend_from_slice(&[v, 0, 0, 255]);
            }
        }
    }
    art.insert(
        BUTTON,
        Image {
            width: 80,
            height: 33,
            rgba,
        },
    );
    let laid = layout([800, 600], &msg, &art).unwrap();
    let btn = laid.buttons[0];
    let state = DialogState {
        pressed_button: Some(0),
        ..DialogState::default()
    };

    // Pointer inside button -> cell 1 (pressed, r=20).
    let mut inside = Frame::new(800, 600, [0, 0, 0]);
    draw_with_state(
        &mut inside,
        &art,
        &msg,
        &laid,
        Some([btn.x + 2, btn.y + 2]),
        &state,
    );
    assert_eq!(inside.pixel(btn.x + 1, btn.y + 1), Some([20, 0, 0]));

    // Pointer outside button -> cell 0 (normal, r=10).
    let mut outside = Frame::new(800, 600, [0, 0, 0]);
    draw_with_state(&mut outside, &art, &msg, &laid, Some([0, 0]), &state);
    assert_eq!(outside.pixel(btn.x + 1, btn.y + 1), Some([10, 0, 0]));

    // Pointer left window (`None`) -> cell 0 (normal, r=10).
    let mut left = Frame::new(800, 600, [0, 0, 0]);
    draw_with_state(&mut left, &art, &msg, &laid, None, &state);
    assert_eq!(left.pixel(btn.x + 1, btn.y + 1), Some([10, 0, 0]));
}

/// `0x524603` -> `0x5df45d`: an opaque sheet's corners land unblended,
/// pixel for pixel, at the rect's four corners.
#[test]
fn the_nine_slice_copies_its_corners_exactly() {
    let mut rgba = Vec::new();
    for y in 0..9u8 {
        for x in 0..9u8 {
            rgba.extend_from_slice(&[x * 20, y * 20, 7, 255]);
        }
    }
    let sheet = Image {
        width: 9,
        height: 9,
        rgba,
    };
    let rect = Rect::new(5, 4, 20, 14);
    let mut frame = Frame::new(32, 24, [255, 255, 255]);
    draw_nine_slice(&mut frame, &sheet, rect);
    for (sx, sy, x, y) in [
        (0, 0, 5, 4),
        (2, 2, 7, 6),
        (8, 0, 24, 4),
        (6, 2, 22, 6),
        (0, 8, 5, 17),
        (8, 8, 24, 17),
        (6, 6, 22, 15),
    ] {
        let p = sheet.pixel(sx, sy).unwrap();
        assert_eq!(frame.pixel(x, y), Some([p[0], p[1], p[2]]), "({sx},{sy})");
    }
    // Nothing outside the rect.
    assert_eq!(frame.pixel(4, 4), Some([255, 255, 255]));
    assert_eq!(frame.pixel(25, 17), Some([255, 255, 255]));
}

#[test]
fn draw_nine_slice_alpha_and_dialog_fade_state_blend_corners_cleanly() {
    let mut fade = DialogFadeState::hidden();
    assert_eq!(fade.alpha(0), 0);
    assert!(!fade.is_animating(0));
    fade.fade_to(1.0, 100, 200);
    assert!(fade.is_animating(100));
    assert_eq!(fade.alpha(100), 0);
    assert_eq!(fade.alpha(200), 128);
    assert_eq!(fade.alpha(300), 255);
    assert!(!fade.is_animating(300));
    fade.fade_to(0.0, 400, 200);
    assert_eq!(fade.alpha(500), 128);
    assert_eq!(fade.alpha(600), 0);
    assert!(!fade.is_animating(600));

    // 36x36 nine-slice with corner pixel [200, 100, 50, 128] and opaque fill [200, 100, 50, 255].
    let mut rgba = [200, 100, 50, 255].repeat(36 * 36);
    rgba[3] = 128; // top-left corner half-alpha
    let sheet = Image {
        width: 36,
        height: 36,
        rgba,
    };
    let mut frame = Frame::new(60, 60, [0, 0, 0]);
    draw_nine_slice_alpha(&mut frame, &sheet, Rect::new(10, 10, 40, 40), 128);
    let corner = frame.pixel(10, 10).unwrap();
    let center = frame.pixel(25, 25).unwrap();
    // Corner combines sheet alpha (128) with global alpha (128) -> ~64/255.
    assert!(corner[0] > 0 && corner[0] < center[0]);
    assert!(center[0] > 80 && center[0] < 120);

    // `draw_with_state_alpha` at 0 is a no-op and at 255 matches `draw_with_state`.
    let msg = Message::notice("Title", "Body", "OK");
    let art = art();
    let laid = layout([800, 600], &msg, &art).unwrap();
    let state = DialogState::default();
    let mut f0 = Frame::new(800, 600, [10, 20, 30]);
    draw_with_state_alpha(&mut f0, &art, &msg, &laid, None, &state, 0);
    assert_eq!(
        f0.pixel(laid.rect.x + 15, laid.rect.y + 15),
        Some([10, 20, 30])
    );
    let mut f255 = Frame::new(800, 600, [10, 20, 30]);
    let mut direct = Frame::new(800, 600, [10, 20, 30]);
    draw_with_state_alpha(&mut f255, &art, &msg, &laid, None, &state, 255);
    draw_with_state(&mut direct, &art, &msg, &laid, None, &state);
    assert_eq!(f255.rgb(), direct.rgb());
}

#[test]
fn save_card_description_uses_black_fill_white_text_and_no_focus_outline() {
    let msg = Message::save_card(
        "Maple House",
        "A bright cottage",
        None,
        vec!["OK".into()],
        None,
    );
    let art = Art::clean_room_procedural();
    let laid = layout([800, 600], &msg, &art).expect("save card layout");
    let desc_rect = laid.secondary_entry.expect("description field");
    let mut state = DialogState::for_message(&msg);
    assert!(state.switch_field(&msg));
    assert_eq!(state.active_field, 1);
    state.selection = None;
    state.focused = true;
    state.caret_visible = true;

    let mut frame = Frame::new(800, 600, [10, 20, 30]);
    draw_with_state(&mut frame, &art, &msg, &laid, None, &state);

    // Native `0x50db85` + `0x50dc29` + `0x50dc45`: black fill `[0, 0, 0]`
    // and no focus outline (`outline = false`), so border pixels stay black.
    assert_eq!(frame.pixel(desc_rect.x, desc_rect.y), Some([0, 0, 0]));
    assert_eq!(
        frame.pixel(
            desc_rect.x + desc_rect.width - 1,
            desc_rect.y + desc_rect.height - 1
        ),
        Some([0, 0, 0])
    );
    // White text/caret pixels `[255, 255, 255]` (`[0x6f2a98]`) drawn inside.
    let white_pixels = (desc_rect.y..desc_rect.y + desc_rect.height)
        .flat_map(|y| (desc_rect.x..desc_rect.x + desc_rect.width).map(move |x| (x, y)))
        .filter(|&(x, y)| frame.pixel(x, y) == Some([255, 255, 255]))
        .count();
    assert!(
        white_pixels > 10,
        "Save Card description should draw white ink on black fill"
    );
}
