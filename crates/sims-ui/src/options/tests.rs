//! Tests for the Options panel: coordinate parsing, the settings state,
//! the slider and toggle drawing, and the strip layout.

use super::*;
use sims_formats::bitmap::Image;

#[test]
fn parses_native_coordinate_pairs() {
    assert_eq!(parse_pair("(88;6)"), Some([88, 6]));
    assert_eq!(parse_pair(" ( 275 ; 9 ) "), Some([275, 9]));
    assert_eq!(parse_pair("(130;0)"), Some([130, 0]));
    assert_eq!(parse_pair("bad"), None);
}

#[test]
fn slider_thumb_and_hit_math_match_original_range() {
    let rect = Rect::new(350, 513, 130, 14);
    assert_eq!(slider_thumb_x(rect, 0), 350);
    assert_eq!(slider_thumb_x(rect, 5), 350 + 59);
    assert_eq!(slider_thumb_x(rect, 10), 350 + 119);
    assert_eq!(slider_thumb_x(rect, 99), 350 + 119);

    assert_eq!(slider_value_at(rect, 350), 0);
    assert_eq!(slider_value_at(rect, 300), 0);
    assert_eq!(slider_value_at(rect, 350 + 65), 5);
    assert_eq!(slider_value_at(rect, 350 + 129), 10);
    assert_eq!(slider_value_at(rect, 500), 10);
}

#[test]
fn options_state_toggles_tabs_checkboxes_radios_and_volumes() {
    let mut state = OptionsState::default();
    assert_eq!(state.tab, None);
    assert!(state.apply(&Command::OpenOptionsTab(OptionsTab::Sound)));
    assert_eq!(state.tab, Some(OptionsTab::Sound));
    // Clicking the active tab closes the subpanel (`0x5167d5..0x5167fb`).
    assert!(state.apply(&Command::OpenOptionsTab(OptionsTab::Sound)));
    assert_eq!(state.tab, None);

    assert!(state.graphics.shadows);
    assert!(state.apply(&Command::ToggleOption(OptionsToggle::Shadows)));
    assert!(!state.graphics.shadows);

    assert_eq!(state.graphics.terrain_detail, DetailLevel::High);
    assert!(state.apply(&Command::SetDetail {
        radio: OptionsRadio::TerrainDetail,
        level: DetailLevel::Low,
    }));
    assert_eq!(state.graphics.terrain_detail, DetailLevel::Low);
    assert!(!state.apply(&Command::SetDetail {
        radio: OptionsRadio::TerrainDetail,
        level: DetailLevel::Low,
    }));

    assert!(state.apply(&Command::SetVolume {
        channel: VolumeChannel::Music,
        step: 4,
    }));
    assert_eq!(state.sound.music, 4);
    assert!(state.apply(&Command::SetVolume {
        channel: VolumeChannel::Fx,
        step: 3,
    }));
    assert_eq!(state.sound.fx, 3);
    assert!(state.apply(&Command::SetVolume {
        channel: VolumeChannel::Fx,
        step: 99,
    }));
    assert_eq!(state.sound.fx, 10);
    assert!(!state.apply(&Command::SetVolume {
        channel: VolumeChannel::Fx,
        step: 10,
    }));
}

#[test]
fn six_cell_toggle_selects_native_cells() {
    let mut art = Art::default();
    // Six 1x1 cells colored [10..60].
    art.insert(
        id::CHECKBOX,
        Image {
            width: 6,
            height: 1,
            rgba: [
                [10, 0, 0, 255],
                [20, 0, 0, 255],
                [30, 0, 0, 255],
                [40, 0, 0, 255],
                [50, 0, 0, 255],
                [60, 0, 0, 255],
            ]
            .concat(),
        },
    );
    let sample = |checked, enabled, hover| {
        let mut frame = Frame::new(1, 1, [0; 3]);
        draw_toggle(
            &mut frame,
            &art,
            Rect::new(0, 0, 1, 1),
            id::CHECKBOX,
            checked,
            enabled,
            hover,
        );
        frame.pixel(0, 0).unwrap()[0]
    };
    assert_eq!(sample(false, true, false), 10); // cell 0
    assert_eq!(sample(true, true, false), 20); // cell 1
    assert_eq!(sample(false, true, true), 30); // cell 2
    assert_eq!(sample(true, true, true), 40); // cell 3
    assert_eq!(sample(false, false, false), 50); // cell 4
    assert_eq!(sample(true, false, false), 60); // cell 5
}

#[test]
fn slider_draw_switches_between_on_and_off_bitmaps() {
    let make_strip = |tag: u8| Image {
        width: 44,
        height: 14,
        rgba: (0..44 * 14)
            .flat_map(|i| {
                let cell = ((i % 44) / 11) as u8;
                [tag, cell, 0, 255]
            })
            .collect(),
    };
    let mut art = Art::default();
    art.insert(id::SLIDER_ON, make_strip(100));
    art.insert(id::SLIDER_OFF, make_strip(200));

    let rect = Rect::new(0, 0, 130, 14);
    let mut off_frame = Frame::new(130, 14, [0; 3]);
    draw_slider(&mut off_frame, &art, rect, 0);
    // Step 0 uses SLIDER_OFF (tag 200); thumb (cell 3) sits at x=0..11.
    assert_eq!(off_frame.pixel(5, 7), Some([200, 3, 0]));
    assert_eq!(off_frame.pixel(50, 7), Some([200, 1, 0]));
    assert_eq!(off_frame.pixel(125, 7), Some([200, 2, 0]));

    let mut on_frame = Frame::new(130, 14, [0; 3]);
    draw_slider(&mut on_frame, &art, rect, 10);
    // Step 10 uses SLIDER_ON (tag 100); left cap (cell 0) at x=0..11,
    // thumb (cell 3) at x=119..130.
    assert_eq!(on_frame.pixel(5, 7), Some([100, 0, 0]));
    assert_eq!(on_frame.pixel(50, 7), Some([100, 1, 0]));
    assert_eq!(on_frame.pixel(125, 7), Some([100, 3, 0]));
}

#[test]
fn layout_hides_save_and_tutorial_reset_on_community_lots() {
    let strip = Rect::new(220, 500, 580, 100);
    let state = OptionsState {
        tab: Some(OptionsTab::Play),
        ..OptionsState::default()
    };
    let mut res_items = Vec::new();
    layout_strip(&mut res_items, strip, true, &state);
    assert!(
        res_items
            .iter()
            .any(|i| i.command == Some(Command::OptionsAction(OptionsAction::Save)))
    );
    assert!(
        res_items
            .iter()
            .any(|i| i.command == Some(Command::OptionsAction(OptionsAction::TutorialReset)))
    );

    let mut comm_items = Vec::new();
    layout_strip(&mut comm_items, strip, false, &state);
    assert!(
        !comm_items
            .iter()
            .any(|i| i.command == Some(Command::OptionsAction(OptionsAction::Save)))
    );
    assert!(
        !comm_items
            .iter()
            .any(|i| i.command == Some(Command::OptionsAction(OptionsAction::TutorialReset)))
    );
}

/// A font with every printable ASCII glyph 3 wide, for wrapping tests.
fn ascii_font() -> crate::font::Font {
    let glyphs = (32u16..127)
        .map(|code| sims_formats::ffn::Glyph {
            code,
            width: 3,
            height: 4,
            atlas_x: 0,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 0,
        })
        .collect();
    crate::font::Font::new(sims_formats::ffn::Font {
        flags: 0,
        glyphs,
        width: 3,
        height: 4,
        coverage: vec![15; 12],
    })
}

#[test]
fn the_help_balloon_is_laid_out_by_the_live_panels_balloon_rule() {
    let help = OptionsHelp::Shadows;
    let mut texts = OptionsTexts::default();
    let body = "Shadows make every object and person cast a soft shape on the \
        floor beneath them, which looks better but asks more of the machine. "
        .repeat(40);
    texts.help_entries = std::array::from_fn(|_| ("Shadows".to_owned(), body.clone()));
    let mut art = Art::default();
    // The balloon's title and body fonts (10 and 9), with line heights
    // taller than their 4-row glyphs and unlike each other, so the drawn
    // lines show where each one starts.
    let (title_step, body_step) = (9, 6);
    let mut title_font = ascii_font();
    title_font.line_height = title_step;
    let mut body_font = ascii_font();
    body_font.line_height = body_step;
    art.insert_font(10, title_font);
    art.insert_font(9, body_font);
    let strip = Rect::new(0, 500, 800, 100);

    for picture in [false, true] {
        if picture {
            art.insert(
                help_bitmap(help),
                Image {
                    width: 4,
                    height: 4,
                    rgba: vec![255; 64],
                },
            );
        }
        let ours = layout_balloon(strip, help, &texts, Some(&art));
        let shared = crate::balloon::lay_out(
            &art,
            &crate::balloon::Text {
                title: "Shadows".to_owned(),
                body: body.clone(),
                pictures: [
                    picture.then_some(crate::balloon::Picture::Image(help_bitmap(help))),
                    None,
                ],
            },
            strip,
        );
        assert!(ours.lines.len() > 2, "{picture}: the body wraps");
        assert_eq!(ours.lines, shared.lines, "picture: {picture}");
        assert_eq!(ours.rect, shared.rect, "picture: {picture}");
        assert_eq!(ours.text_left, shared.text_left, "picture: {picture}");
        // The title's line and the body's lines plus 24, past the minimum.
        let lines = i32::try_from(ours.lines.len()).unwrap();
        assert_eq!(ours.rect.height, title_step + body_step * lines + 24);
        assert!(ours.rect.height > 127, "picture: {picture}");

        // Drawn, the body's first line starts one title line below the
        // title, and each next line one body line further.
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_balloon(&mut frame, &art, &ours);
        let x = ours.rect.x + ours.text_left + 10;
        let back = frame.rgb()[(ours.rect.y as usize + 1) * 800 + x as usize];
        let painted: Vec<i32> = (ours.rect.y..ours.rect.y + ours.rect.height)
            .filter(|&y| frame.rgb()[y as usize * 800 + x as usize] != back)
            .collect();
        let starts: Vec<i32> = painted
            .iter()
            .enumerate()
            .filter(|&(i, &y)| i == 0 || painted[i - 1] != y - 1)
            .map(|(_, &y)| y)
            .take(3)
            .collect();
        assert_eq!(starts.len(), 3, "picture: {picture}");
        assert_eq!(starts[1] - starts[0], title_step, "picture: {picture}");
        assert_eq!(starts[2] - starts[1], body_step, "picture: {picture}");
    }
}
