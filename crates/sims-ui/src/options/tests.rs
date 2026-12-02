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
