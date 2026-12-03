//! Later parity fixes: blinks, relationship cards, wide layouts, page clamping and the report card.

use super::*;

#[test]
fn ultra_speed_blink_duplicate_selection_and_non_residential_house() {
    // State-3 ultra-speed blink (`0x53b4c9..0x53b7e7`):
    assert_eq!(
        clock_blink_mode(false, Mode::Live, true, Some(Speed::Normal)),
        ClockBlinkMode::Ultra
    );
    assert_eq!(
        clock_blink_mode(false, Mode::Live, true, Some(Speed::Ultra)),
        ClockBlinkMode::Off
    );
    assert_eq!(
        clock_blink_mode(true, Mode::Live, true, Some(Speed::Normal)),
        ClockBlinkMode::Pause
    );
    assert_eq!(
        clock_blink_mode(false, Mode::Buy, true, Some(Speed::Normal)),
        ClockBlinkMode::Off
    );

    let mut s = snapshot();
    s.idle_speed = true;
    let mut controls = Controls {
        expanded: true,
        speed: Some(Speed::Normal),
        ultra_lit: false,
        ..Controls::default()
    };
    let speed_selected = |items: &[Item], target: i32| {
        items
            .iter()
            .find_map(|i| match i.kind {
                Kind::Button { id, selected, .. } if id == target => Some(selected),
                _ => None,
            })
            .expect("speed button")
    };
    let off_items = layout([800, 600], &s, &controls);
    assert!(speed_selected(&off_items, id::NORMAL));
    assert!(!speed_selected(&off_items, id::ULTRA));

    controls.ultra_lit = true;
    let on_items = layout([800, 600], &s, &controls);
    assert!(speed_selected(&on_items, id::NORMAL));
    assert!(speed_selected(&on_items, id::ULTRA));

    // Paused or non-Live suppresses ultra blink even if ultra_lit were true.
    s.paused = true;
    let paused_items = layout([800, 600], &s, &controls);
    assert!(!speed_selected(&paused_items, id::ULTRA));
    s.paused = false;

    // Duplicate live instance matching by GUID (`0x51c5ef -> 0x4e97dc`):
    // object 999 shares resident 0's GUID (21) -> still Human & highlights portrait.
    s.selected = Some(999);
    s.selected_guid = Some(21);
    assert_eq!(Selected::of(&s), Selected::Human);
    let dup_items = layout([800, 600], &s, &controls);
    let first_portrait_selected = dup_items
        .iter()
        .find_map(|i| match i.kind {
            Kind::Portrait {
                guid: 21, selected, ..
            } => Some(selected),
            _ => None,
        })
        .expect("first portrait");
    assert!(first_portrait_selected);

    // Non-residential House panel suppression (`0x51d3f9..0x51d40f`):
    s.residential = false;
    controls.panel = Some(Panel::House);
    let nonres_items = layout([800, 600], &s, &controls);
    assert!(
        !nonres_items
            .iter()
            .any(|i| matches!(i.kind, Kind::House { .. }))
    );
    assert!(!speed_selected(&nonres_items, id::HOUSE));
}

#[test]
fn relationships_card_balloon_toggles_switches_lights_card_and_dismisses_on_filter_and_page() {
    let mut s = snapshot();
    s.relations = (0..7)
        .map(|i| Relation {
            guid: 2000 + i,
            id: (10 + i) as i16,
            daily: 70,
            lifetime: if i == 0 { 80 } else { 10 },
            friends: i % 2 == 0,
            pink_heart: i == 0,
            red_heart: false,
            star: false,
            family: i < 2,
            sign: (i as u8 % 12) + 1,
            surname_family: (i != 2).then_some(1),
            surname: if i == 2 {
                String::new()
            } else {
                "Tester".into()
            },
        })
        .collect();

    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&[], &sign_names, &[]);
    let mut rel_table = vec!["Relationships".to_owned()];
    for i in 0..5 {
        rel_table.push(format!("T{i}"));
        rel_table.push(format!("B{i}"));
    }
    rel_table.extend([
        "TFriends".into(),
        "BFriends".into(),
        "TCrush".into(),
        "BCrush".into(),
    ]);
    texts.set_relations(&rel_table);
    let int_titles: Vec<String> = (0..20).map(|i| format!("IT{i}")).collect();
    let int_bodies: Vec<String> = (0..20).map(|i| format!("IB{i}")).collect();
    texts.set_interests(&int_titles, &int_bodies);

    let mut faces = Faces::default();
    faces.insert_name(2000, "Alex");
    faces.insert_bio(2000, "Loves chess.");
    faces.insert_name(2001, "Sam");
    faces.insert_bio(2001, "Plays guitar.");

    let mut art = Art::default();
    art.insert_font(10, crate::font::tests::font());
    art.insert_font(9, crate::font::tests::font());

    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Relationships),
        relations: Relations::Everyone,
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let card0 = items
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("slot 0 card")
        .rect;
    let card1 = items
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(1))))
        .expect("slot 1 card")
        .rect;

    // A right press on a card asks to centre on its person (`0x528bbf`);
    // one on another part of the panel is taken and does nothing, and one
    // off the panel is left to the host.
    assert_eq!(
        right_press(&items, [card0.x + 2, card0.y + 2]),
        Some(Command::CentreOnRelation {
            slot: 0,
            guid: 2000
        })
    );
    assert_eq!(
        right_press(&items, [card1.x + 2, card1.y + 2]),
        Some(Command::CentreOnRelation {
            slot: 1,
            guid: 2001
        })
    );
    assert_eq!(right_press(&items, [400, 100]), None);
    let not_a_card = items
        .iter()
        .find(|i| {
            i.command.is_some() && !matches!(i.kind, Kind::Relation { .. } | Kind::Portrait { .. })
        })
        .expect("another panel button")
        .rect;
    assert_eq!(
        right_press(&items, [not_a_card.x + 1, not_a_card.y + 1]),
        Some(Command::Refused { error: false })
    );

    // Pressing slot 0 opens its balloon and keeps card 0 lit even with no hover.
    assert_eq!(
        press(&items, [card0.x + 2, card0.y + 2]),
        Some(Command::Help(Help::Relation(0)))
    );
    controls.apply(&Command::Help(Help::Relation(0)));
    assert_eq!(controls.help, Some(Help::Relation(0)));
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &faces);
    let lit_flags: Vec<bool> = items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Relation { lit, .. } => Some(lit),
            _ => None,
        })
        .collect();
    assert_eq!(lit_flags, [true, false, false, false, false]);
    let balloon = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("relation balloon laid out");
    assert_eq!(balloon.title, "TCrush");
    // The fitted balloon keeps its person, which presses their entry.
    let card0_guid = items.iter().find_map(|i| match &i.kind {
        Kind::Relation { relation, .. } if i.rect == card0 => Some(relation.guid),
        _ => None,
    });
    assert_eq!(balloon.relation, card0_guid);
    assert!(card0_guid.is_some());
    assert!(
        balloon
            .lines
            .join(" ")
            .contains("Alex Tester (Sign1) -- Loves chess.")
    );
    // Anchored to the right/top of the live strip (`0x51c0e8` -> `0x50fa95`).
    assert_eq!(balloon.rect.x + balloon.rect.width, 800);
    assert_eq!(balloon.rect.y + balloon.rect.height, 600 - STRIP);

    // Pressing slot 1 switches in place; re-pressing slot 1 toggles closed.
    assert_eq!(
        press(&items, [card1.x + 2, card1.y + 2]),
        Some(Command::Help(Help::Relation(1)))
    );
    controls.apply(&Command::Help(Help::Relation(1)));
    assert_eq!(controls.help, Some(Help::Relation(1)));
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &faces);
    let balloon = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("slot 1 balloon");
    assert_eq!(balloon.title, "T1");
    assert!(
        balloon
            .lines
            .join(" ")
            .contains("Sam Tester (Sign2) -- Plays guitar.")
    );

    controls.apply(&Command::Help(Help::Relation(1)));
    assert_eq!(controls.help, None);

    // Re-open slot 0, then page change dismisses it (`0x51c122`).
    controls.apply(&Command::Help(Help::Relation(0)));
    assert_eq!(controls.help, Some(Help::Relation(0)));
    controls.apply(&Command::RelationsPage(1));
    assert_eq!(controls.help, None);
    assert_eq!(controls.relations_page, 1);

    // Re-open slot 0 on page 1, then filter change resets page to 0 and dismisses (`0x51c197`).
    controls.apply(&Command::Help(Help::Relation(0)));
    controls.apply(&Command::ShowRelations(Relations::Family));
    assert_eq!(controls.help, None);
    assert_eq!(controls.relations_page, 0);
    assert_eq!(controls.relations, Relations::Family);

    // Interests panel cards open balloons and survive paging & human selection switches.
    controls.apply(&Command::OpenPanel(Panel::Interests));
    let items = layout([800, 600], &s, &controls);
    let int0 = items
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Interest(0))))
        .expect("interest 0")
        .rect;
    assert_eq!(
        press(&items, [int0.x + 2, int0.y + 2]),
        Some(Command::Help(Help::Interest(0)))
    );
    controls.apply(&Command::Help(Help::Interest(0)));
    assert!(help_stays_open(
        Help::Interest(0),
        &s,
        Some(Panel::Interests)
    ));
    controls.apply(&Command::InterestsPage(1));
    assert_eq!(
        controls.help,
        Some(Help::Interest(0)),
        "Interests paging keeps open balloon (`0x51c2b0..0x51c2f5`)"
    );
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &faces);
    let int_balloon = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("interest balloon laid out");
    assert_eq!(int_balloon.title, "IT1");
    assert_eq!(int_balloon.lines.join(" "), "IB1");
}

#[test]
fn wide_relationships_layout_does_not_alias_slots_190_191_or_256() {
    let mut s = snapshot();
    s.relations = (0u32..270)
        .map(|i| Relation {
            guid: 0x7F00_1000 + i,
            daily: 50,
            lifetime: 50,
            sign: 1,
            ..Relation::default()
        })
        .collect();
    let mut controls = Controls {
        expanded: true,
        mode: Mode::Live,
        panel: Some(Panel::Relationships),
        relations: Relations::Everyone,
        ..Controls::default()
    };
    let wide = [16_000, 600];
    let items = layout(wide, &s, &controls);
    let rect_of = |items: &[Item], slot: u16| {
        items
            .iter()
            .find(|i| i.command == Some(Command::Help(Help::Relation(slot))))
            .unwrap_or_else(|| panic!("missing wide slot {slot}"))
            .rect
    };
    let r0 = rect_of(&items, 0);
    let r190 = rect_of(&items, 190);
    let r191 = rect_of(&items, 191);
    let r256 = rect_of(&items, 256);
    assert_ne!(r0, r256);
    assert_eq!(
        press(&items, [r190.x + 2, r190.y + 2]),
        Some(Command::Help(Help::Relation(190)))
    );
    assert_eq!(
        press(&items, [r191.x + 2, r191.y + 2]),
        Some(Command::Help(Help::Relation(191)))
    );
    assert_eq!(
        press(&items, [r256.x + 2, r256.y + 2]),
        Some(Command::Help(Help::Relation(256)))
    );

    // 190 -> 191 switches in place (never aliases and toggles closed).
    controls.apply(&Command::Help(Help::Relation(190)));
    assert_eq!(controls.help, Some(Help::Relation(190)));
    controls.apply(&Command::Help(Help::Relation(191)));
    assert_eq!(controls.help, Some(Help::Relation(191)));
    // 256 -> 0 switches in place (256 never wraps to 0).
    controls.apply(&Command::Help(Help::Relation(256)));
    assert_eq!(controls.help, Some(Help::Relation(256)));
    let lit_slots: Vec<u16> = layout(wide, &s, &controls)
        .iter()
        .filter_map(|i| match (i.kind.clone(), i.command.clone()) {
            (Kind::Relation { lit: true, .. }, Some(Command::Help(Help::Relation(slot)))) => {
                Some(slot)
            }
            _ => None,
        })
        .collect();
    assert_eq!(lit_slots, [256]);
    controls.apply(&Command::Help(Help::Relation(0)));
    assert_eq!(controls.help, Some(Help::Relation(0)));
}

#[test]
fn clamp_pages_commits_relations_and_interests_pages_on_roster_shrink() {
    let mut long_rel = snapshot();
    long_rel.relations = (0u32..12)
        .map(|i| Relation {
            guid: 0x7F00_2000 + i,
            ..Relation::default()
        })
        .collect();
    let mut short_rel = snapshot();
    short_rel.relations = long_rel.relations[..2].to_vec();

    let mut controls = Controls {
        expanded: true,
        mode: Mode::Live,
        panel: Some(Panel::Relationships),
        relations: Relations::Everyone,
        relations_page: 2,
        help: Some(Help::Relation(0)),
        ..Controls::default()
    };
    clamp_pages(&mut controls, &long_rel, [800, 600]);
    assert_eq!(controls.relations_page, 2);
    // Switching to a shorter roster commits page 0 (`0x51db4b`).
    clamp_pages(&mut controls, &short_rel, [800, 600]);
    assert_eq!(controls.relations_page, 0);
    // Switching back to the long roster stays on page 0.
    clamp_pages(&mut controls, &long_rel, [800, 600]);
    assert_eq!(controls.relations_page, 0);

    // Interests: adult page 2 (3 pages at 800 px) -> child (2 pages) -> adult stays on page 1.
    let adult = snapshot();
    let mut child = snapshot();
    child.residents[0].school_age = true;
    controls.panel = Some(Panel::Interests);
    controls.interests_page = 2;
    controls.help = Some(Help::Interest(0));
    clamp_pages(&mut controls, &adult, [800, 600]);
    assert_eq!(controls.interests_page, 2);
    clamp_pages(&mut controls, &child, [800, 600]);
    assert_eq!(controls.interests_page, 1);
    clamp_pages(&mut controls, &adult, [800, 600]);
    assert_eq!(controls.interests_page, 1);
}

#[test]
fn report_card_centers_grade_with_button_a_box_and_box_width() {
    // Synthetic font mirroring `variablesans_16` (`0x532c08..0x532c4a` +
    // `0x5e3f3c..0x5e4017`): `line_height = 24` while `'A'` and `'B'` have
    // `height = 18`, `bearing_y = 5` (so `text_box_y` shifts the grade up
    // by 2 px relative to naive `(panel.height - line_height) / 2`), and
    // `bearing_x = 12` on `'g'` yields `width_extra = 4` (`12 / 3`) so
    // `box_width("B") != width("B")` shifts horizontal centering by 2 px.
    let glyphs = vec![
        sims_formats::ffn::Glyph {
            code: u16::from(b'A'),
            width: 10,
            height: 18,
            atlas_x: 0,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 5,
        },
        sims_formats::ffn::Glyph {
            code: u16::from(b'B'),
            width: 10,
            height: 18,
            atlas_x: 0,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 0,
            bearing_y: 5,
        },
        sims_formats::ffn::Glyph {
            code: u16::from(b'g'),
            width: 10,
            height: 24,
            atlas_x: 0,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 12,
            bearing_y: 0,
        },
    ];
    let font = Font::new(sims_formats::ffn::Font {
        flags: 9,
        glyphs,
        width: 10,
        height: 24,
        coverage: vec![15; 10 * 24],
    });
    let mut art = Art::default();
    art.insert_font(REPORT_CARD_GRADE_FONT, font);

    let rect = Rect::new(0, 0, 80, 60);
    let mut frame = Frame::new(80, 60, [0; 3]);
    draw_report_card(&mut frame, &art, rect, "B");

    let font_ref = art.font(REPORT_CARD_GRADE_FONT).unwrap();
    let button_y = (rect.height - font_ref.line_height) / 2;
    let expected_draw_y = text_box_y(font_ref, button_y, font_ref.line_height);
    // Naive `(panel.height - line_height) / 2` would draw at `button_y`;
    // `'A'`-box centering (`cTSWinButton::Draw`, `0x5e3f3c..0x5e4017`) shifts
    // `expected_draw_y` upward by 2 px (`(24 - 18) / 2 - 5 == -2`).
    assert_eq!(expected_draw_y, button_y - 2);
    // `box_width` includes `width_extra = 4`, shifting x left by 2 px
    // relative to `font.width("B")`.
    assert_eq!(font_ref.box_width("B"), font_ref.width("B") + 4);
    let expected_top = expected_draw_y + 5;
    let expected_x = (rect.width - font_ref.box_width("B")) / 2;
    let naive_x = (rect.width - font_ref.width("B")) / 2;
    assert_eq!(expected_x, naive_x - 2);
    assert_eq!(frame.pixel(expected_x - 1, expected_top), Some([0; 3]));
    assert_eq!(frame.pixel(expected_x, expected_top - 1), Some([0; 3]));
    assert_eq!(frame.pixel(expected_x, expected_top), Some(LABEL));
    assert_eq!(frame.pixel(expected_x + 9, expected_top), Some(LABEL));
    assert_eq!(frame.pixel(expected_x + 10, expected_top), Some([0; 3]));
    assert_eq!(frame.pixel(expected_x, expected_top + 17), Some(LABEL));
    assert_eq!(frame.pixel(expected_x, expected_top + 18), Some([0; 3]));
}
