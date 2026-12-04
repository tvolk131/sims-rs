//! The cluster, clock, funds box, pet panels and the sub-panel hit area.

use super::*;

#[test]
fn the_cluster_clock_friends_help_and_paused_speed_follow_the_original() {
    let mut s = snapshot();
    s.hour = 8;
    s.minute = 16;
    s.paused = true;
    s.family_friends = 3;
    s.cluster_friends = 12;
    let controls = Controls {
        speed: Some(Speed::Fast),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let cy = 600 - CLUSTER[1];

    // Clock box at (95, 118, 56, 14) with signed-truncation centering.
    let clock = items
        .iter()
        .find(|i| matches!(&i.kind, Kind::Text { text, .. } if text == "AM  8:16"))
        .expect("the clock item");
    assert_eq!(clock.rect, Rect::new(95, cy + 118, 56, 14));
    assert!(matches!(
        clock.kind,
        Kind::Text {
            size: 8,
            align: Align::CenterTrunc,
            ..
        }
    ));

    // Help button at (5, 164, 10, 15) is an enabled 4-cell button that
    // hovers (cell 2) and emits Command::OpenHelp (0x538f41, 0x53aaad).
    let help = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Button { id: id::HELP, .. }))
        .expect("the help button");
    assert_eq!(help.rect, Rect::new(5, cy + 164, 10, 15));
    assert_eq!(
        help.kind,
        Kind::Button {
            id: id::HELP,
            cells: 4,
            selected: false,
        }
    );
    assert_eq!(help.command, Some(Command::OpenHelp));
    assert_eq!(press(&items, [8, cy + 170]), Some(Command::OpenHelp));
    assert!(hovered(&items, Some([8, cy + 170])).is_some());

    // Speed button stays selected while paused (0x53b0d8..0x53b16b).
    let fast = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Button { id: id::FAST, .. }))
        .expect("the fast speed button");
    assert!(matches!(fast.kind, Kind::Button { selected: true, .. }));
    let pause = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Pause { .. }))
        .expect("the pause button");
    assert_eq!(
        pause.kind,
        Kind::Pause {
            paused: true,
            lit: false
        }
    );
    // When pause_lit is true in Live mode (or paused in non-Live mode),
    // Pause draws lit row 1 (0x53b500..0x53b528, 0x53b736..0x53b74d).
    let lit_controls = Controls {
        pause_lit: true,
        ..controls
    };
    let lit_pause = layout([800, 600], &s, &lit_controls)
        .into_iter()
        .find(|i| matches!(i.kind, Kind::Pause { .. }))
        .expect("lit pause");
    assert_eq!(
        lit_pause.kind,
        Kind::Pause {
            paused: true,
            lit: true
        }
    );
    // Outside Live mode: unpaused enters state 1 (steady selected & lit red,
    // 0x53b55c -> 0x53b690); pausing enters state 2 and blinks via pause_lit
    // (0x53b58a -> 0x53b5d5 -> 0x53b5e8).
    let mut unpaused_snap = s.clone();
    unpaused_snap.paused = false;
    let buy_unpaused = layout(
        [800, 600],
        &unpaused_snap,
        &Controls {
            mode: Mode::Buy,
            pause_lit: false,
            ..controls
        },
    )
    .into_iter()
    .find(|i| matches!(i.kind, Kind::Pause { .. }))
    .expect("buy unpaused pause");
    assert_eq!(
        buy_unpaused.kind,
        Kind::Pause {
            paused: true,
            lit: true
        }
    );
    // In Live mode a modal window's hold (`[game + 0x119]`) is state 1
    // too (0x53b67b..0x53b690); a paused lot keeps blinking.
    for (snapshot, pause_lit, expected) in [
        (&unpaused_snap, false, (true, true)),
        (&s, false, (true, false)),
        (&s, true, (true, true)),
    ] {
        let held = layout(
            [800, 600],
            snapshot,
            &Controls {
                mode: Mode::Live,
                pause_lit,
                modal_pause: true,
                ..controls
            },
        )
        .into_iter()
        .find(|i| matches!(i.kind, Kind::Pause { .. }))
        .expect("held pause");
        assert_eq!(
            held.kind,
            Kind::Pause {
                paused: expected.0,
                lit: expected.1
            }
        );
    }
    for pause_lit in [false, true] {
        let buy_paused = layout(
            [800, 600],
            &s,
            &Controls {
                mode: Mode::Buy,
                pause_lit,
                ..controls
            },
        )
        .into_iter()
        .find(|i| matches!(i.kind, Kind::Pause { .. }))
        .expect("buy paused pause");
        assert_eq!(
            buy_paused.kind,
            Kind::Pause {
                paused: true,
                lit: pause_lit
            }
        );
    }
    // Cluster uses cluster_friends (12, 0x4cfcdb), while Job panel keeps
    // family_friends (3, 0x4ea8ed, 0x531095).
    let job_controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..controls
    };
    let job_items = layout([800, 600], &s, &job_controls);
    assert!(job_items.iter().any(|i| matches!(
        i.kind,
        Kind::Work {
            family_friends: 3,
            ..
        }
    )));

    // Buy mode uses the standard 100 px `id::STRIP` (`PanelBack.bmp`, 4910;
    // `Sims.exe` `0x509e6f..0x509e9d`) with zero 50 px overhang into the lot.
    let buy_expanded = layout(
        [800, 600],
        &s,
        &Controls {
            mode: Mode::Buy,
            expanded: true,
            ..controls
        },
    );
    let buy_strip = buy_expanded
        .iter()
        .find(|i| matches!(i.kind, Kind::Stretched(_)))
        .expect("expanded buy strip");
    assert_eq!(buy_strip.kind, Kind::Stretched(id::STRIP));
    assert_eq!(
        buy_strip.rect,
        Rect::new(CLUSTER[0], 600 - STRIP, 800 - CLUSTER[0], STRIP)
    );
    assert!(!covers(&buy_expanded, [300, 470]));
    assert!(covers(&buy_expanded, [300, 520]));
    assert!(job_items.iter().any(|i| i.kind == Kind::Friends(12)));

    // Roof / Walls Up / Cutaway / Walls Down form a strict 4-way radio group
    // (`Sims.exe` `0x53ad4f..0x53adb5`): exactly one button is selected for
    // every `(roof, walls)` combination.
    for roof in [false, true] {
        for walls in [Walls::Down, Walls::Cutaway, Walls::Up] {
            let c = Controls {
                camera: CameraState {
                    roof,
                    walls,
                    ..CameraState::default()
                },
                ..controls
            };
            let radio_items = layout([800, 600], &s, &c);
            let selected_ids: Vec<i32> = radio_items
                .iter()
                .filter_map(|i| match i.kind {
                    Kind::Button {
                        id, selected: true, ..
                    } if matches!(id, id::ROOF | id::WALLS_UP | id::CUTAWAY | id::WALLS_DOWN) => {
                        Some(id)
                    }
                    _ => None,
                })
                .collect();
            let expected_id = if roof {
                id::ROOF
            } else {
                match walls {
                    Walls::Up => id::WALLS_UP,
                    Walls::Cutaway => id::CUTAWAY,
                    Walls::Down => id::WALLS_DOWN,
                }
            };
            assert_eq!(selected_ids, vec![expected_id]);
        }
    }

    // When show_money is false (global 32 == 1, 0x4f24fa -> 0x53b2a4),
    // both the money box and the family-friends counter are omitted.
    let mut hidden_money = s.clone();
    hidden_money.show_money = false;
    let hidden_items = layout([800, 600], &hidden_money, &controls);
    assert!(
        !hidden_items
            .iter()
            .any(|i| matches!(i.kind, Kind::Friends(_)))
    );
    assert!(!hidden_items.iter().any(|i| matches!(
        &i.kind,
        Kind::Text { text, .. } if text == "$2,542"
    )));

    // A change of the funds shows the amount the flash keeps, lit
    // (0x53aeb4..0x53b03b), and unlit once it is over.
    let money_of = |s: &Snapshot, controls: &Controls| {
        layout([800, 600], s, controls)
            .into_iter()
            .find_map(|i| match i.kind {
                Kind::Text { text, rgb, .. } if text.starts_with('$') => Some((text, rgb)),
                _ => None,
            })
    };
    let money = |controls: &Controls| money_of(&s, controls);
    assert_eq!(money(&controls), Some(("$2,542".to_string(), GREEN)));
    // The box shows the funds capped at 9,999,999 (0x4cecf5).
    let mut rich = s.clone();
    rich.funds = 12_345_678;
    assert_eq!(
        money_of(&rich, &controls),
        Some(("$9,999,999".to_string(), GREEN))
    );
    let mut flashing = controls;
    flashing.funds = Some(FundsShown {
        amount: 2_552,
        lit: true,
    });
    assert_eq!(money(&flashing), Some(("$2,552".to_string(), FUNDS_LIT)));
    flashing.funds = Some(FundsShown {
        amount: 2_542,
        lit: false,
    });
    assert_eq!(money(&flashing), Some(("$2,542".to_string(), GREEN)));

    // speed_for reads idle return speed (global 18 >= 0) first, else active
    // speed (global 16), ignoring pause (global 17); unknown speed -> None.
    let mut world = sims_sim::World::empty();
    world.globals.resize(19, 0);
    world.globals[16] = sims_sim::speed::FAST;
    world.globals[17] = 1;
    world.globals[18] = -1;
    assert_eq!(speed_for(&world), Some(Speed::Fast));
    world.globals[16] = sims_sim::speed::IDLE;
    world.globals[18] = sims_sim::speed::ULTRA;
    assert_eq!(speed_for(&world), Some(Speed::Ultra));
    world.globals[16] = sims_sim::speed::IDLE;
    world.globals[18] = -1;
    assert_eq!(speed_for(&world), None);
    let no_speed = Controls {
        speed: None,
        ..Controls::default()
    };
    let none_items = layout([800, 600], &s, &no_speed);
    assert!(
        !none_items.iter().any(|i| matches!(
            i.kind,
            Kind::Button {
                id: id::NORMAL | id::FAST | id::ULTRA,
                selected: true,
                ..
            }
        )),
        "unrecognized speed should select no speed button"
    );

    // Family friends count is right-aligned immediately left of `$9,999,999`
    // ending at x = 178, y = 158, and lets presses pass through to buttons
    // underneath (such as Zoom Out at (26, 149, 27, 27)).
    let friends = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Friends(_)))
        .expect("the friends counter");
    assert_eq!(friends.rect, Rect::new(0, cy + 158, 178, 16));
    assert_eq!(friends.kind, Kind::Friends(12));
    let mut zoom_controls = controls;
    zoom_controls.camera.zoom_out = true;
    let zoom_items = layout([800, 600], &s, &zoom_controls);
    assert_eq!(
        press(&zoom_items, [35, cy + 165]),
        Some(Command::Camera(Camera::ZoomOut))
    );

    // Drawing checks: CenterTrunc puts odd slack on the right (unlike Center),
    // Friends draws right-aligned to `178 - width("$9,999,999")`, and Help draws cell 0.
    let mut art = Art::default();
    let font = crate::font::tests::font(); // A=3 (2x2 at bearing_x=1), B=1 (1x1)
    art.insert_font(8, font.clone());
    art.insert_font(10, font.clone());
    let mut help_strip = Image {
        width: 40,
        height: 15,
        rgba: Vec::new(),
    };
    for _y in 0..15u32 {
        for x in 0..40u32 {
            let cell = (x / 10) as u8;
            help_strip.rgba.extend_from_slice(&[cell + 1, 9, 9, 255]);
        }
    }
    art.insert(id::HELP, help_strip);

    // Help button draws cell 0 unhovered and cell 2 hovered; Pause draws
    // (col, row) from its 4x2 sheet: unpaused normal (0,0), unpaused hover
    // (2,0), paused unlit (1,0), paused lit (1,1), disabled (3,0).
    let mut pause_sheet = Image {
        width: 60,
        height: 30,
        rgba: Vec::new(),
    };
    for y in 0..30u32 {
        for x in 0..60u32 {
            let col = (x / 15) as u8;
            let row = (y / 15) as u8;
            pause_sheet
                .rgba
                .extend_from_slice(&[col + 1, row + 1, 7, 255]);
        }
    }
    art.insert(id::PAUSE, pause_sheet);

    let mut frame = Frame::new(220, 183, [0; 3]);
    // CenterTrunc on width 56 with width-1 "B": (56 - 1) / 2 = 27 (vs 28 for Center).
    let synthetic = [
        Item {
            rect: Rect::new(95, 118, 56, 14),
            kind: Kind::Text {
                text: "B".into(),
                size: 8,
                rgb: GREEN,
                align: Align::CenterTrunc,
            },
            command: None,
        },
        Item {
            rect: Rect::new(5, 164, 10, 15),
            kind: Kind::Button {
                id: id::HELP,
                cells: 4,
                selected: false,
            },
            command: Some(Command::OpenHelp),
        },
        Item {
            rect: Rect::new(85, 135, 15, 15),
            kind: Kind::Pause {
                paused: false,
                lit: false,
            },
            command: Some(Command::TogglePause),
        },
    ];
    draw(&mut frame, &art, &Faces::default(), &synthetic, &controls);
    // `B` lands at x = 95 + 27 = 122, y = 118 + 1 (shifted down by A's -1 bearing).
    assert_eq!(frame.pixel(122, 119), Some(GREEN));
    assert_eq!(frame.pixel(123, 119), Some([0; 3]));
    // Help cell 0 is [1, 9, 9]; unpaused Pause is col 0 row 0 -> [1, 1, 7].
    assert_eq!(frame.pixel(5, 164), Some([1, 9, 9]));
    assert_eq!(frame.pixel(14, 178), Some([1, 9, 9]));
    assert_eq!(frame.pixel(85, 135), Some([1, 1, 7]));

    // Hovering Help draws cell 2 [3, 9, 9]; hovering unpaused Pause draws col 2 row 0 [3, 1, 7].
    let hover_help = Controls {
        pointer: Some([8, 170]),
        ..controls
    };
    draw(&mut frame, &art, &Faces::default(), &synthetic, &hover_help);
    assert_eq!(frame.pixel(5, 164), Some([3, 9, 9]));
    let hover_pause = Controls {
        pointer: Some([90, 140]),
        ..controls
    };
    draw(
        &mut frame,
        &art,
        &Faces::default(),
        &synthetic,
        &hover_pause,
    );
    assert_eq!(frame.pixel(85, 135), Some([3, 1, 7]));

    // Paused unlit -> col 1 row 0 [2, 1, 7] (even when hovered, 0x5e3bea);
    // paused lit -> col 1 row 1 [2, 2, 7]; disabled -> col 3 row 0 [4, 1, 7].
    for (paused, lit, command, want) in [
        (true, false, Some(Command::TogglePause), [2, 1, 7]),
        (true, true, Some(Command::TogglePause), [2, 2, 7]),
        (true, false, None, [4, 1, 7]),
    ] {
        let item = [Item {
            rect: Rect::new(85, 135, 15, 15),
            kind: Kind::Pause { paused, lit },
            command,
        }];
        draw(&mut frame, &art, &Faces::default(), &item, &hover_pause);
        assert_eq!(frame.pixel(85, 135), Some(want));
    }

    // Friends with a font that has digits and `$` / `,` (each 5px wide):
    // "$9,999,999" is 10 * 5 = 50px, so right edge is 178 - 50 = 128;
    // "12" is 10px wide, so it starts at x = 118.
    let mut glyphs = Vec::new();
    for (i, ch) in b"0123456789$,".iter().enumerate() {
        glyphs.push(sims_formats::ffn::Glyph {
            code: u16::from(*ch),
            width: 5,
            height: 2,
            atlas_x: (i as u16) * 5,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 0,
        });
    }
    let digit_font = Font::new(sims_formats::ffn::Font {
        flags: 9,
        glyphs,
        width: 60,
        height: 2,
        coverage: vec![15; 120],
    });
    art.insert_font(10, digit_font);
    let mut frame = Frame::new(220, 183, [0; 3]);
    draw(
        &mut frame,
        &art,
        &Faces::default(),
        &[Item {
            rect: Rect::new(0, 158, 178, 16),
            kind: Kind::Friends(12),
            command: None,
        }],
        &controls,
    );
    assert_eq!(frame.pixel(117, 158), Some([0; 3]));
    assert_eq!(frame.pixel(118, 158), Some(GREEN));
    assert_eq!(frame.pixel(127, 158), Some(GREEN));
    assert_eq!(frame.pixel(128, 158), Some([0; 3]));
}

#[test]
fn the_funds_box_opens_the_budget_over_its_measured_window_only() {
    // 0x53903e..0x53908f: the box is `$9,999,999` wide by the 10-point
    // line, its right edge at 178, y = 158; a press there asks for
    // the Budget dialog (0x53a757).
    let mut glyphs = Vec::new();
    for (i, ch) in b"0123456789$,".iter().enumerate() {
        glyphs.push(sims_formats::ffn::Glyph {
            code: u16::from(*ch),
            width: 5,
            height: 2,
            atlas_x: (i as u16) * 5,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 0,
        });
    }
    let digit_font = Font::new(sims_formats::ffn::Font {
        flags: 9,
        glyphs,
        width: 60,
        height: 2,
        coverage: vec![15; 120],
    });
    let mut art = Art::default();
    let width = digit_font.box_width("$9,999,999");
    let line = digit_font.line_height;
    art.insert_font(10, digit_font);
    let s = snapshot();
    assert!(s.show_money);
    let mut items = layout([800, 600], &s, &Controls::default());
    fit(&mut items, &art, &Texts::default(), &Faces::default());
    let cy = 600 - CLUSTER[1];
    let hotspot = items
        .iter()
        .find(|i| i.command == Some(Command::OpenBudget))
        .expect("the funds box");
    assert_eq!(hotspot.kind, Kind::Area);
    assert_eq!(hotspot.rect, Rect::new(178 - width, cy + 158, width, line));
    assert_eq!(
        press(&items, [178 - width, cy + 158]),
        Some(Command::OpenBudget)
    );
    assert_eq!(
        press(&items, [177, cy + 158 + line - 1]),
        Some(Command::OpenBudget)
    );
    assert_ne!(
        press(&items, [178 - width - 1, cy + 158]),
        Some(Command::OpenBudget)
    );
    assert_ne!(press(&items, [178, cy + 158]), Some(Command::OpenBudget));
    // Under the edit budget (global 32 = 1) the box is hidden, and so
    // is its button.
    let mut edit = snapshot();
    edit.show_money = false;
    let items = layout([800, 600], &edit, &Controls::default());
    assert!(items.iter().all(|i| i.command != Some(Command::OpenBudget)));
}

#[test]
fn pet_personality_and_pet_skills_panels_match_disassembly() {
    // Pet Personality (`0x52157e..0x5215c0`, `0x51d650..0x51d663`):
    // draws pet trait labels (`STR# 170`) with fixed human widest-label
    // alignment and suppresses zodiac + `Kind::Sign` + Sign balloon.
    let mut s = snapshot();
    s.residents[0].pet = true;
    s.residents[0].pet_kind = Some(PetKind::Dog);
    s.residents[0].zodiac = Some(4); // suppressed even if non-None
    s.residents[0].personality = [300, 700, 500, 900, 100];
    s.residents[0].skills = [400, 1000, 200, 0, 0, 0];

    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        help: Some(Help::Sign(4)),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    assert!(items.iter().any(|i| matches!(
        i.kind,
        Kind::Personality {
            traits: [300, 700, 500, 900, 100],
            zodiac: None,
            pet: true,
        }
    )));
    assert!(!items.iter().any(|i| matches!(i.kind, Kind::Sign { .. })));
    assert!(!items.iter().any(|i| matches!(i.kind, Kind::Help { .. })));

    // Build a synthetic font where each character has a distinct width so
    // pet vs human labels render visibly different widths/pixels.
    let mut glyphs = Vec::new();
    let mut atlas_x = 0u16;
    for (idx, ch) in (b' '..=b'z').enumerate() {
        let w = 2 + (idx as u8 % 3);
        glyphs.push(sims_formats::ffn::Glyph {
            code: u16::from(ch),
            width: w,
            height: 2,
            atlas_x,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 0,
        });
        atlas_x += u16::from(w);
    }
    let ffn = sims_formats::ffn::Font {
        flags: 9,
        glyphs,
        width: atlas_x,
        height: 2,
        coverage: vec![15; usize::from(atlas_x) * 2],
    };
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, Font::new(ffn.clone()));
    art.insert_font(SKILL_FONT, Font::new(ffn));
    art.insert(id::TRAIT_EMPTY, solid(40, 14, [1, 1, 1]));
    art.insert(id::TRAIT_FULL, solid(40, 16, [2, 2, 2]));
    art.insert(id::SKILL_EMPTY, solid(40, 10, [10, 10, 10]));
    art.insert(id::SKILL_FULL, solid(40, 10, [20, 20, 20]));

    let panel = Rect::new(0, 0, 280, 100);
    let mut human_frame = Frame::new(280, 100, [0; 3]);
    draw_personality(
        &mut human_frame,
        &art,
        panel,
        &[300, 700, 500, 900, 100],
        false,
        Pointer::default(),
        US_ENGLISH,
        None,
    );
    let mut pet_frame = Frame::new(280, 100, [0; 3]);
    draw_personality(
        &mut pet_frame,
        &art,
        panel,
        &[300, 700, 500, 900, 100],
        true,
        Pointer::default(),
        US_ENGLISH,
        None,
    );
    assert_ne!(human_frame.rgb(), pet_frame.rgb());

    // Pet Skills on Job tab (`0x51d5ca..0x51d5f0`, `0x531469`, `0x531e43`):
    // Dog shows `"Pet Skills"` + `Kind::PetSkills { kind: Dog, .. }` and no
    // human `Kind::Skills` or `Kind::Work`.
    controls.panel = Some(Panel::Job);
    let dog_items = layout([800, 600], &s, &controls);
    assert!(dog_items.iter().any(|i| matches!(
        &i.kind,
        Kind::Text { text, size: 11, .. } if text == "Pet Skills"
            && i.rect.x == 520 + PET_SKILLS_TITLE[0]
            && i.rect.y == 500 + PET_SKILLS_TITLE[1]
    )));
    assert!(dog_items.iter().any(|i| matches!(
        i.kind,
        Kind::PetSkills {
            kind: PetKind::Dog,
            skills: [400, 1000, 200],
        }
    )));
    assert!(
        !dog_items
            .iter()
            .any(|i| matches!(i.kind, Kind::Skills { .. } | Kind::Work { .. }))
    );

    // Cat (`PetKind::Cat`) selects Cat skills panel; school-age (`age in 1..18`)
    // takes precedence (`0x51d5af..0x51d5bf`) and falls back to Job.
    s.residents[0].pet_kind = Some(PetKind::Cat);
    let cat_items = layout([800, 600], &s, &controls);
    assert!(cat_items.iter().any(|i| matches!(
        i.kind,
        Kind::PetSkills {
            kind: PetKind::Cat,
            skills: [400, 1000, 200],
        }
    )));

    let mut dog_frame = Frame::new(280, 100, [0; 3]);
    draw_pet_skills(&mut dog_frame, &art, panel, PetKind::Dog, &[400, 1000, 200]);
    let mut cat_frame = Frame::new(280, 100, [0; 3]);
    draw_pet_skills(&mut cat_frame, &art, panel, PetKind::Cat, &[400, 1000, 200]);
    assert_ne!(dog_frame.rgb(), cat_frame.rgb());
    // Labels are top-aligned (`local top = 0`, `0x53180d..0x531826`) in
    // `(103, 25 + 15 * row, 102, 16)`: row 0 draws at y = 25 (not centered).
    assert_eq!(dog_frame.pixel(204, 25), Some(LABEL));
    assert_eq!(dog_frame.pixel(204, 24), Some([0, 0, 0]));
    assert_eq!(dog_frame.pixel(204, 27), Some([0, 0, 0]));
    // Row 0 bar (400 -> 4 pts -> 16 px full, rest empty) at (207, 27).
    assert_eq!(dog_frame.pixel(207, 27), Some([20, 20, 20]));
    assert_eq!(dog_frame.pixel(207 + 15, 27), Some([20, 20, 20]));
    assert_eq!(dog_frame.pixel(207 + 16, 27), Some([10, 10, 10]));
    // Row 1 bar (1000 -> 10 pts -> full 40 px) at (207, 42).
    assert_eq!(dog_frame.pixel(207 + 39, 42), Some([20, 20, 20]));
    // Row 2 bar (200 -> 2 pts -> 8 px full, rest empty) at (207, 57).
    assert_eq!(dog_frame.pixel(207 + 7, 57), Some([20, 20, 20]));
    assert_eq!(dog_frame.pixel(207 + 8, 57), Some([10, 10, 10]));

    // School-age takes priority over pet bits (`0x51d5af..0x51d5bf`),
    // routing to the Child Report Card subpanel (`[esi + 0x124]`).
    s.residents[0].school_age = true;
    let school_items = layout([800, 600], &s, &controls);
    assert!(
        school_items
            .iter()
            .any(|i| matches!(i.kind, Kind::ReportCard { .. }))
    );
    assert!(
        !school_items
            .iter()
            .any(|i| matches!(i.kind, Kind::PetSkills { .. }))
    );
}

#[test]
fn the_subpanel_is_where_its_hit_test_starts_at_every_width() {
    let s = snapshot();
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Needs),
        ..Controls::default()
    };
    for (size, x) in [([640, 480], 360), ([800, 600], 520), ([1024, 768], 520)] {
        let items = layout(size, &s, &controls);
        let panel = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Needs { pet: false }))
            .expect("the needs panel")
            .rect;
        assert_eq!(panel.x, x, "{size:?}");
        let [right, bottom] = [panel.x + panel.width, panel.y + panel.height];
        assert_eq!(right, size[0], "{size:?}");
        assert_eq!(bottom, size[1], "{size:?}");
        assert!(in_subpanel(&items, [panel.x, panel.y]), "{size:?}");
        assert!(in_subpanel(&items, [right - 1, bottom - 1]), "{size:?}");
        assert!(!in_subpanel(&items, [panel.x - 1, panel.y]), "{size:?}");
        assert!(!in_subpanel(&items, [panel.x, panel.y - 1]), "{size:?}");
        assert!(!in_subpanel(&items, [right, panel.y]), "{size:?}");
        assert!(!in_subpanel(&items, [panel.x, bottom]), "{size:?}");
    }
}

#[test]
fn the_performance_blinks_only_for_a_job_below_zero() {
    let kind = |level: bool, performance: i16| Kind::Work {
        work: Work {
            icon: 1,
            level: level.then(|| crate::household::WorkLevel {
                title: "M".into(),
                salary: 1,
                ..Default::default()
            }),
            friends: 0,
            promotes: true,
        },
        performance,
        family_friends: 0,
    };
    assert!(performance_blinks(&kind(true, -1)));
    assert!(!performance_blinks(&kind(true, 0)));
    assert!(!performance_blinks(&kind(false, -50)));
    assert!(!performance_blinks(&Kind::Area));
    // `[0x6f2ab0]` is RGB (0, 202, 57) in 16 bits.
    assert_eq!(PERFORMANCE_LIT, [0, 203, 57]);
}
