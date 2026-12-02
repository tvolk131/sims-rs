//! The live strip: presses, the gadget's anchor, the back patch, portraits and their badges, and disabled modes.

use super::*;

#[test]
fn help_presses_are_taken_only_on_the_expanded_live_strip() {
    let mut controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    assert!(controls.takes_help_press());
    for mode in [Mode::Buy, Mode::Build, Mode::Options] {
        controls.mode = mode;
        assert!(!controls.takes_help_press(), "{mode:?}");
    }
    controls.mode = Mode::Live;
    controls.expanded = false;
    assert!(!controls.takes_help_press());
}

#[test]
fn mood_segments_and_meters_follow_the_original() {
    assert_eq!(mood_segments(81.9), Some(5));
    assert_eq!(mood_segments(0.), Some(0));
    assert_eq!(mood_segments(-100.), Some(-5));
    assert_eq!(mood_segments(f32::NAN), None);
    // Full, empty and middle meters.
    assert_eq!(meter(100.).0, 60);
    assert_eq!(meter(-100.).0, 0);
    assert_eq!(meter(0.).0, 30);
    assert_eq!(meter(100.).1, [0, 202, 57]);
    assert_eq!(meter(f32::INFINITY).0, 30);
    // `0x513c39` rounds half away from zero before width/color mixing.
    assert_eq!(meter(48.8), meter(49.0));
    assert_eq!(meter(48.5), meter(49.0));
    assert_eq!(meter(-11.5), meter(-12.0));
    assert_eq!(meter(-37.67), meter(-38.0));
    assert_ne!(meter(-11.5).0, meter(-11.0).0);
    // Latched integer meters in `Controls::meters` override live motives.
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Needs),
        meters: Some([10, -20, 30, -40, 50, -60, 70, -80]),
        ..Controls::default()
    };
    let items = layout([800, 600], &snapshot(), &controls);
    let meters: Vec<f32> = items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Meter(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(meters, vec![10., -20., 30., -40., 50., -60., 70., -80.]);
    controls.meters = None;
    let live_items = layout([800, 600], &snapshot(), &controls);
    let live_meters: Vec<f32> = live_items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Meter(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_ne!(live_meters, meters);
}

#[test]
fn presses_give_commands() {
    let controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    let items = layout([800, 600], &snapshot(), &controls);
    // Live is the mode shown, so it opens or closes the strip.
    assert_eq!(press(&items, [30, 440]), Some(Command::TogglePanel));
    assert_eq!(press(&items, [80, 440]), Some(Command::SetMode(Mode::Buy)));
    // The second portrait, from x 229 + 45.
    assert_eq!(press(&items, [280, 520]), Some(Command::Select { sim: 18 }));
    assert_eq!(press(&items, [90, 555]), Some(Command::TogglePause));
    assert_eq!(press(&items, [400, 300]), None);
    assert!(covers(&items, [5, 590]) && !covers(&items, [400, 300]));
    assert_eq!(hovered(&items, None), None);
    // At a widescreen size the 7-button mood/tab gadget stays anchored beside
    // the 4-column portrait block at `x = 413` while the active subpanel
    // expands cleanly into the remaining width.
    let wide = layout([1280, 720], &snapshot(), &controls);
    assert_eq!(
        press(&wide, [413 + 50, 720 - 100 + 15]),
        Some(Command::OpenPanel(Panel::Interests))
    );
    // In a narrow window the cluster covers the gadget, and a press
    // there does not reach the gadget's buttons under it.
    let narrow = layout([400, 600], &snapshot(), &controls);
    assert_eq!(press(&narrow, [60, 530]), None);
    assert_eq!(hovered(&narrow, Some([60, 530])), None);
}

#[test]
fn live_strip_anchors_gadget_at_413_across_all_widescreen_widths() {
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Needs),
        ..Controls::default()
    };
    for [w, h] in [
        [800, 600],
        [1024, 768],
        [1280, 720],
        [1600, 900],
        [1920, 1080],
    ] {
        let items = layout([w, h], &snapshot(), &controls);
        let gauge = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Image(id::GAUGE)))
            .expect("gauge present");
        assert_eq!(
            gauge.rect,
            Rect::new(413, h - STRIP, 108, STRIP),
            "gadget must stay anchored at x=413 at {w}x{h}"
        );
        assert_eq!(
            press(&items, [413 + 50, h - STRIP + 15]),
            Some(Command::OpenPanel(Panel::Interests)),
            "Interests tab hit-target at {w}x{h}"
        );
        // Subpanel fills everything to the right of the gadget (`x = 521..w`).
        let strip = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Stretched(id::STRIP)))
            .expect("strip present");
        assert_eq!(
            strip.rect,
            Rect::new(CLUSTER[0], h - STRIP, w - CLUSTER[0], STRIP)
        );
    }
}

#[test]
fn back_patch_fills_camera_wedge_only_when_expanded() {
    let snap = snapshot();
    let collapsed = Controls::default();
    let closed_items = layout([800, 600], &snap, &collapsed);
    assert!(
        !closed_items
            .iter()
            .any(|i| matches!(i.kind, Kind::Image(id::BACK_PATCH))),
        "BackPatch must not be drawn while strip is collapsed"
    );

    let art = Art::clean_room_procedural();
    let faces = Faces::default();
    let bg = [115u8, 113, 115];
    for mode in [Mode::Live, Mode::Buy, Mode::Build, Mode::Options] {
        let controls = Controls {
            expanded: true,
            mode,
            ..Controls::default()
        };
        let items = layout([1280, 720], &snap, &controls);
        let patch_idx = items
            .iter()
            .position(|i| matches!(i.kind, Kind::Image(id::BACK_PATCH)))
            .expect("BackPatch emitted when expanded");
        let cluster_idx = items
            .iter()
            .position(|i| matches!(i.kind, Kind::Image(id::CLUSTER)))
            .expect("Cluster emitted");
        assert!(
            patch_idx < cluster_idx,
            "BackPatch must draw behind UniversalBack cluster ({mode:?})"
        );
        assert_eq!(
            items[patch_idx].rect,
            Rect::new(168, 720 - STRIP, 52, STRIP),
            "BackPatch native rect (168, h-100, 52, 100)"
        );
        let mut frame = Frame::new(1280, 720, bg);
        draw(&mut frame, &art, &faces, &items, &controls);
        for y in (720 - STRIP)..720 {
            for x in 168..220 {
                assert_ne!(
                    frame.pixel(x, y),
                    Some(bg),
                    "gray background leaked at ({x}, {y}) in {mode:?}"
                );
            }
        }
    }
}

#[test]
fn relationships_scales_per_page_with_subpanel_width() {
    let mut snap = snapshot();
    snap.relations = (0..25)
        .map(|i| Relation {
            id: (100 + i) as i16,
            guid: 100 + i,
            daily: 50,
            lifetime: 50,
            family: false,
            friends: true,
            star: false,
            pink_heart: false,
            red_heart: false,
            ..Relation::default()
        })
        .collect();
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Relationships),
        relations: Relations::Everyone,
        ..Controls::default()
    };
    for ([w, h], expected_per_page) in [
        ([800, 600], 5usize),
        ([1024, 768], 10usize),
        ([1280, 720], 15usize),
        ([1600, 900], 22usize),
    ] {
        let items = layout([w, h], &snap, &controls);
        let rels: Vec<Rect> = items
            .iter()
            .filter_map(|i| matches!(i.kind, Kind::Relation { .. }).then_some(i.rect))
            .collect();
        assert_eq!(
            rels.len(),
            expected_per_page,
            "relationships per page at {w}x{h}"
        );
        let page_on = items
            .iter()
            .find(|i| {
                matches!(
                    i.kind,
                    Kind::Button {
                        id: id::PAGE_ON,
                        ..
                    }
                )
            })
            .expect("next-page arrow shown for 25 relations");
        for r in &rels {
            assert!(
                r.x + r.width <= page_on.rect.x,
                "relation rect {:?} must not overlap PAGE_ON {:?} at {w}x{h}",
                r,
                page_on.rect
            );
        }
    }
}

#[test]
fn panel_back_stretch_preserves_right_bezel_above_1024() {
    let mut art = Art::default();
    let w = 804u32;
    let h = STRIP as u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let rgb = if x >= w - 8 { [0, 0, 49] } else { [0, 0, 82] };
            let off = ((y * w + x) * 4) as usize;
            rgba[off..off + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    art.insert(
        id::STRIP,
        Image {
            width: w,
            height: h,
            rgba,
        },
    );
    let faces = Faces::default();
    let controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    let mut frame = Frame::new(1280, 720, [0, 0, 0]);
    let item = Item {
        rect: Rect::new(CLUSTER[0], 620, 1280 - CLUSTER[0], STRIP),
        kind: Kind::Stretched(id::STRIP),
        command: None,
    };
    draw(&mut frame, &art, &faces, &[item], &controls);
    // No dark vertical seam at x = 1024 (old `220 + 804`), and bezel sits at right edge.
    assert_eq!(frame.pixel(1020, 670), Some([0, 0, 82]));
    assert_eq!(frame.pixel(1024, 670), Some([0, 0, 82]));
    assert_eq!(frame.pixel(1271, 670), Some([0, 0, 82]));
    assert_eq!(frame.pixel(1272, 670), Some([0, 0, 49]));
    assert_eq!(frame.pixel(1279, 670), Some([0, 0, 49]));
}

#[test]
fn the_pointer_on_a_portrait_shows_no_name_box() {
    // The original's hover over a portrait shows nothing until a press
    // arms its balloon (0x5e46bb with the portraits' tooltip mode 2).
    let controls = Controls {
        expanded: true,
        pointer: Some([280, 520]),
        ..Controls::default()
    };
    let items = layout([800, 600], &snapshot(), &controls);
    assert!(!items.iter().any(|i| matches!(i.kind, Kind::Help { .. })));
    assert_eq!(portrait_at(&items, [280, 520]).map(|p| p.0), Some(18));
    assert_eq!(portrait_at(&items, [400, 300]), None);
    // The block the balloon stays open in: from the first portrait,
    // 180 across and 95 down.
    assert_eq!(portrait_block(&items), Some(Rect::new(229, 505, 180, 95)));
}

#[test]
fn a_portraits_balloon_is_the_sign_and_the_bio_over_the_strip() {
    let mut snapshot = snapshot();
    let (object, guid) = (snapshot.residents[1].object, snapshot.residents[1].guid);
    snapshot.residents[1].sign_word = 4;
    assert_eq!(snapshot.residents[1].balloon_sign(), 4);
    let help = Help::Portrait {
        object,
        guid,
        sign: snapshot.residents[1].balloon_sign(),
    };
    let controls = Controls {
        expanded: true,
        help: Some(help),
        ..Controls::default()
    };
    assert!(help_matches_snapshot(help, &snapshot, None));
    let mut items = layout([800, 600], &snapshot, &controls);
    let names: Vec<String> = ["A", "B", "C", "D"].map(String::from).to_vec();
    let texts = Texts::signs(&[], &names, &[]);
    let mut faces = Faces::default();
    faces.insert_bio(guid, "words");
    let art = Art::default();
    fit(&mut items, &art, &texts, &faces);
    let balloon = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
        .expect("a balloon");
    assert_eq!(balloon.title, " (D)");
    // 559 wide and at least 127 high, right on the strip's right end
    // and bottom on its top, as the original's at (241, 373).
    assert_eq!(balloon.rect, Rect::new(241, 373, 559, 127));
    // Its person gone, it goes.
    let mut gone = snapshot.clone();
    gone.residents.remove(1);
    assert!(!help_matches_snapshot(help, &gone, None));
    assert!(
        !layout([800, 600], &gone, &controls)
            .iter()
            .any(|i| matches!(i.kind, Kind::Help { .. }))
    );
}

#[test]
fn the_followed_persons_portrait_gets_the_follow_marker() {
    let snapshot = snapshot();
    let followed = snapshot.residents[0].object;
    let controls = Controls {
        expanded: true,
        followed: Some(followed),
        ..Controls::default()
    };
    let items = layout([800, 600], &snapshot, &controls);
    let badges: Vec<PortraitBadge> = items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Portrait { badge, .. } => Some(badge),
            _ => None,
        })
        .collect();
    assert_eq!(badges[0], PortraitBadge::Followed);
    assert!(badges[1..].iter().all(|&b| b == PortraitBadge::None));
    // The replacement picture wins over the marker (0x51ee1b before 0x51eecc).
    let mut transformed = snapshot.clone();
    transformed.residents[0].portrait_words = [1, 0];
    let items = layout([800, 600], &transformed, &controls);
    assert!(items.iter().any(|i| matches!(
        i.kind,
        Kind::Portrait {
            badge: PortraitBadge::Transformed,
            ..
        }
    )));
    // Drawn whole at the portrait's top left.
    let mut art = Art::default();
    art.insert(id::FOLLOW_MARKER, solid(10, 6, [0, 200, 0]));
    let rect = Rect::new(20, 10, 45, 45);
    let mut frame = Frame::new(80, 80, [9; 3]);
    draw_portrait_badge(&mut frame, &art, PortraitBadge::Followed, rect);
    assert_eq!(frame.pixel(20, 10), Some([0, 200, 0]));
    assert_eq!(frame.pixel(29, 15), Some([0, 200, 0]));
    assert_eq!(frame.pixel(30, 10), Some([9; 3]));
    assert_eq!(frame.pixel(19, 10), Some([9; 3]));
    // Without the art, a frame round the portrait.
    let mut frame = Frame::new(80, 80, [9; 3]);
    draw_portrait_badge(
        &mut frame,
        &Art::clean_room_procedural(),
        PortraitBadge::Followed,
        rect,
    );
    assert_eq!(frame.pixel(20, 10), Some(LABEL));
    assert_eq!(frame.pixel(64, 54), Some(LABEL));
    assert_eq!(frame.pixel(30, 30), Some([9; 3]));
    assert_eq!(frame.pixel(19, 10), Some([9; 3]));
}

#[test]
fn a_large_family_wraps_before_the_gadget() {
    let mut big = snapshot();
    big.residents = (1..=9)
        .map(|object| Resident {
            object,
            guid: u32::from(object),
            motives: [0.; 16],
            personality: [0; 5],
            zodiac: None,
            skills: [0; 6],
            job: [0; 2],
            has_career: false,
            needs: [0; 6],
            child: false,
            school_age: false,
            female: false,
            pet: false,
            pet_kind: None,
            performance: 0,
            school_grade: String::new(),
            fame_score: 0,
            fame_level: 0,
            fame_title: String::new(),
            fame_needs: [0; 6],
            fame_friends_text: String::new(),
            work: Work::default(),
            interests: [0; 19],
            portrait_words: [0; 2],
            sign_word: 0,
        })
        .collect();
    let controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    let items = layout([800, 600], &big, &controls);
    let portraits: Vec<Rect> = items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Portrait { .. }))
        .map(|i| i.rect)
        .collect();
    // Four columns and two rows; the ninth is left out.
    assert_eq!(portraits.len(), 8);
    assert_eq!(portraits[4], Rect::new(229, 550, 45, 45));
    assert!(portraits.iter().all(|r| r.x + r.width <= 800 - 387));
    // The buttons are laid out once, four to a row (0x518ca6, 0x4ebdfa):
    // a wider window keeps the grid.
    let wide: Vec<Rect> = layout([1024, 768], &big, &controls)
        .iter()
        .filter(|i| matches!(i.kind, Kind::Portrait { .. }))
        .map(|i| i.rect)
        .collect();
    assert_eq!(wide.len(), 8);
    assert_eq!(wide[4].x, wide[0].x);
    assert_eq!(wide[4].y, wide[0].y + 45);
    assert_eq!(wide[3].x, wide[0].x + 3 * 45);
    // A window narrower than the original's keeps the portraits clear
    // of the gadget: three columns at 760.
    let narrow: Vec<Rect> = layout([760, 600], &big, &controls)
        .iter()
        .filter(|i| matches!(i.kind, Kind::Portrait { .. }))
        .map(|i| i.rect)
        .collect();
    assert_eq!(narrow.len(), 6);
    assert!(narrow.iter().all(|r| r.x + r.width <= 760 - 387));
}

#[test]
fn a_portrait_carries_its_badge_and_draws_it_in_the_corner() {
    let mut s = snapshot();
    s.residents[0].has_career = true;
    s.residents[0].job = [9, 1];
    s.residents[0].portrait_words = [0, 1];
    let expanded = Controls {
        expanded: true,
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &expanded);
    let badges: Vec<PortraitBadge> = items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Portrait { badge, .. } => Some(badge),
            _ => None,
        })
        .collect();
    assert_eq!(badges.len(), 3);
    assert_eq!(badges[0], PortraitBadge::Career(9));
    assert!(badges[1..].iter().all(|&b| b == PortraitBadge::None));

    // The career sheet: 4 states of 28 across, 22 rows of 22 down,
    // green but for state 2 of row 9.
    let mut sheet = solid(112, 484, [0, 255, 0]);
    for y in 9 * 22..10 * 22 {
        for x in 56..84 {
            let at = (y * 112 + x) * 4;
            sheet.rgba[at..at + 3].copy_from_slice(&[255, 0, 0]);
        }
    }
    let mut art = Art::default();
    art.insert(id::CAREERS, sheet);
    art.insert(id::REPLACEMENT_PORTRAIT, solid(43, 43, [0, 0, 255]));
    let portrait = |badge| Item {
        rect: Rect::new(100, 100, 45, 45),
        kind: Kind::Portrait {
            guid: 1,
            selected: false,
            badge,
        },
        command: None,
    };
    let mut frame = Frame::new(200, 200, [0; 3]);
    let none = &Controls::default();
    draw(
        &mut frame,
        &art,
        &Faces::default(),
        &[portrait(badges[0])],
        none,
    );
    // 21 by 17, four pixels in from the bottom-right: x 120..141,
    // y 124..141.
    assert_eq!(frame.pixel(120, 124), Some([255, 0, 0]));
    assert_eq!(frame.pixel(140, 140), Some([255, 0, 0]));
    for outside in [[119, 124], [120, 123], [141, 140], [140, 141]] {
        assert_eq!(frame.pixel(outside[0], outside[1]), Some([0; 3]));
    }

    let mut frame = Frame::new(200, 200, [0; 3]);
    let replaced = portrait(PortraitBadge::Transformed);
    draw(&mut frame, &art, &Faces::default(), &[replaced], none);
    // 43 by 43, one pixel in: x and y 101..144.
    assert_eq!(frame.pixel(101, 101), Some([0, 0, 255]));
    assert_eq!(frame.pixel(143, 143), Some([0, 0, 255]));
    assert_eq!(frame.pixel(100, 100), Some([0; 3]));
    assert_eq!(frame.pixel(144, 144), Some([0; 3]));
}

#[test]
fn a_disabled_button_shows_its_disabled_cell_under_the_pointer() {
    let mut art = Art::default();
    // Four 1-pixel cells: normal, selected, hover, disabled.
    art.insert(
        id::ZOOM_OUT,
        Image {
            width: 4,
            height: 1,
            rgba: [
                [1, 0, 0, 255],
                [2, 0, 0, 255],
                [3, 0, 0, 255],
                [4, 0, 0, 255],
            ]
            .concat(),
        },
    );
    let item = Item {
        rect: Rect::new(0, 0, 1, 1),
        kind: Kind::Button {
            id: id::ZOOM_OUT,
            cells: 4,
            selected: false,
        },
        command: None,
    };
    let controls = Controls {
        pointer: Some([0, 0]),
        ..Controls::default()
    };
    let mut frame = Frame::new(1, 1, [0; 3]);
    draw(&mut frame, &art, &Faces::default(), &[item], &controls);
    assert_eq!(frame.pixel(0, 0), Some([4, 0, 0]));
}

#[test]
fn floor_up_follows_the_hosts_floor_up() {
    // `0x53acaf..0x53ad0c`: the floor-up button is enabled only while
    // the upper floor can be shown; floor-down stays enabled.
    let s = snapshot();
    let mut art = Art::default();
    for id in [id::FLOOR_UP, id::FLOOR_DOWN] {
        art.insert(
            id,
            Image {
                width: 4,
                height: 1,
                rgba: vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
            },
        );
    }
    for floor_up in [true, false] {
        let controls = Controls {
            camera: CameraState {
                floor_up,
                ..CameraState::default()
            },
            ..Controls::default()
        };
        let items = layout([800, 600], &s, &controls);
        let rect = |want: i32| {
            items
                .iter()
                .find(|i| matches!(i.kind, Kind::Button { id, .. } if id == want))
                .expect("camera button")
                .rect
        };
        let up = rect(id::FLOOR_UP);
        let point = [up.x + up.width / 2, up.y + up.height / 2];
        assert_eq!(
            press(&items, point),
            floor_up.then_some(Command::Camera(Camera::FloorUp))
        );
        let controls = Controls {
            pointer: Some(point),
            ..controls
        };
        let mut frame = Frame::new(800, 600, [0; 3]);
        draw(&mut frame, &art, &Faces::default(), &items, &controls);
        // The one-pixel cell lands on the button's corner.
        assert_eq!(
            frame.pixel(up.x, up.y),
            Some([if floor_up { 3 } else { 4 }, 0, 0])
        );
        let down = rect(id::FLOOR_DOWN);
        assert_eq!(
            press(&items, [down.x + down.width / 2, down.y + down.height / 2]),
            Some(Command::Camera(Camera::FloorDown))
        );
    }
}

#[test]
fn buy_and_build_are_disabled_during_community_visits() {
    let mut s = snapshot();
    let mut art = Art::default();
    for (id, point, mode) in [
        (id::BUY, [69, 437], Mode::Buy),
        (id::BUILD, [117, 462], Mode::Build),
    ] {
        art.insert(
            id,
            Image {
                width: 4,
                height: 1,
                rgba: vec![1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
            },
        );
        let controls = Controls {
            pointer: Some(point),
            ..Controls::default()
        };
        for (residential, show_money, emergency_active, enabled) in [
            (true, true, false, true),
            (true, true, true, false),
            (false, true, false, false),
            (false, true, true, false),
            (false, false, false, true),
            (false, false, true, false),
        ] {
            s.residential = residential;
            s.show_money = show_money;
            s.emergency_active = emergency_active;
            assert_eq!(
                edit_modes_enabled(residential, show_money, emergency_active),
                enabled
            );
            assert_eq!(
                mode_enabled(mode, residential, !show_money, emergency_active),
                enabled
            );
            assert!(mode_enabled(
                Mode::Options,
                residential,
                !show_money,
                emergency_active
            ));
            let items = layout([800, 600], &s, &controls);
            assert!(covers(&items, point));
            assert_eq!(hovered(&items, Some(point)).is_some(), enabled);
            assert_eq!(
                press(&items, point),
                enabled.then_some(Command::SetMode(mode))
            );
            let mut frame = Frame::new(800, 600, [0; 3]);
            draw(&mut frame, &art, &Faces::default(), &items, &controls);
            assert_eq!(
                frame.pixel(point[0], point[1]),
                Some([if enabled { 3 } else { 4 }, 0, 0])
            );
        }
    }
}

#[test]
fn emergency_lock_keeps_save_neighborhood_and_quit_enabled() {
    let mut s = snapshot();
    s.emergency_active = true;
    let controls = Controls {
        mode: Mode::Options,
        expanded: true,
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    // Buy and Build are disabled while an emergency is active.
    for button_id in [id::BUY, id::BUILD] {
        let item = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id, .. } if id == button_id))
            .expect("mode button laid out");
        assert_eq!(item.command, None);
    }
    // Save, Neighborhood, and Quit are not gated by `+0x64`.
    for expected in [
        Command::OptionsAction(crate::command::OptionsAction::Save),
        Command::OptionsAction(crate::command::OptionsAction::Neighborhood),
        Command::OptionsAction(crate::command::OptionsAction::Quit),
    ] {
        assert!(
            items.iter().any(|i| i.command.as_ref() == Some(&expected)),
            "expected {expected:?} to remain enabled during an emergency"
        );
    }
}

#[test]
fn items_at_the_edges_of_i32_do_not_overflow() {
    let mut art = Art::default();
    art.insert(
        id::STRIP,
        Image {
            width: 1,
            height: 1,
            rgba: vec![9, 9, 9, 255],
        },
    );
    let mut frame = Frame::new(2, 2, [0; 3]);
    let items: Vec<Item> = [i32::MIN, i32::MAX]
        .into_iter()
        .flat_map(|x| {
            [
                Kind::Stretched(id::STRIP),
                Kind::Meter(50.),
                Kind::Text {
                    text: "x".into(),
                    size: 8,
                    rgb: GREEN,
                    align: Align::Right,
                },
            ]
            .map(|kind| Item {
                rect: Rect::new(x, 0, i32::MAX, 1),
                kind,
                command: None,
            })
        })
        .collect();
    draw(
        &mut frame,
        &art,
        &Faces::default(),
        &items,
        &Controls::default(),
    );
    assert_eq!(frame.pixel(1, 1), Some([0; 3]));
}

#[test]
fn a_closed_strip_shows_no_people_and_odd_sizes_do_not_panic() {
    let items = layout([800, 600], &snapshot(), &Controls::default());
    assert!(
        !items
            .iter()
            .any(|i| matches!(i.kind, Kind::Portrait { .. }))
    );
    let mut frame = Frame::new(10, 10, [0; 3]);
    let open = Controls {
        expanded: true,
        ..Controls::default()
    };
    for size in [[0, 0], [10, 10], [-5, -5], [i32::MAX, i32::MAX]] {
        let items = layout(size, &snapshot(), &open);
        draw(
            &mut frame,
            &Art::default(),
            &Faces::default(),
            &items,
            &open,
        );
    }
}
