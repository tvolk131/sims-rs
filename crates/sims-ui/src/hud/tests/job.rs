//! The gadget buttons, the panel following the selection, and the job and house sub-panels.

use super::*;

#[test]
fn the_gadget_buttons_need_a_selected_sim_and_house_a_residential_lot() {
    let controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    let opens = |id: i32| match id {
        id::NEEDS => Panel::Needs,
        id::INTERESTS => Panel::Interests,
        id::RELATIONSHIPS => Panel::Relationships,
        id::PERSONALITY => Panel::Personality,
        id::JOB => Panel::Job,
        id::GIFTS => Panel::Gifts,
        id::HOUSE => Panel::House,
        _ => unreachable!(),
    };
    // Each button asks for its panel, selected or not: the check is
    // the press's. The buttons take the press either way, so they are
    // not drawn disabled.
    let mut s = snapshot();
    for selected in [Some(21), None] {
        s.selected = selected;
        let commands = gadget_commands(&layout([800, 600], &s, &controls));
        assert_eq!(commands.len(), 7);
        for (id, command) in &commands {
            assert_eq!(*command, Command::OpenPanel(opens(*id)));
        }
    }
    // The House button, at (76, 66) in the gadget.
    let house = press(&layout([800, 600], &s, &controls), [413 + 80, 500 + 70]);
    assert_eq!(house, Some(Command::OpenPanel(Panel::House)));
    let check = |panel: Panel, selected: Selected, residential: bool| {
        check_press(Command::OpenPanel(panel), selected, residential)
    };
    for panel in [
        Panel::Needs,
        Panel::Interests,
        Panel::Relationships,
        Panel::Personality,
        Panel::Job,
        Panel::Gifts,
    ] {
        // Human selected: it opens, on any lot.
        assert_eq!(
            check(panel, Selected::Human, true),
            Command::OpenPanel(panel)
        );
        assert_eq!(
            check(panel, Selected::Human, false),
            Command::OpenPanel(panel)
        );
        // Pet selected: Interests and Gifts are refused silently; the rest open.
        let pet_expected = if matches!(panel, Panel::Interests | Panel::Gifts) {
            Command::Refused { error: false }
        } else {
            Command::OpenPanel(panel)
        };
        assert_eq!(check(panel, Selected::Pet, true), pet_expected);
        assert_eq!(check(panel, Selected::Pet, false), pet_expected);
        // Nobody or non-household Sim selected (+0xe8 == -1): refused silently (0x51be6e).
        for missing in [Selected::None, Selected::NonHousehold] {
            for residential in [true, false] {
                assert_eq!(
                    check(panel, missing, residential),
                    Command::Refused { error: false }
                );
            }
        }
    }
    // House needs a household Sim selected and a residential lot, and its refusal sounds (0x51be1a).
    assert_eq!(
        check(Panel::House, Selected::Human, true),
        Command::OpenPanel(Panel::House)
    );
    assert_eq!(
        check(Panel::House, Selected::Pet, true),
        Command::OpenPanel(Panel::House)
    );
    for (selected, residential) in [
        (Selected::Human, false),
        (Selected::Pet, false),
        (Selected::None, true),
        (Selected::None, false),
        (Selected::NonHousehold, true),
        (Selected::NonHousehold, false),
    ] {
        assert_eq!(
            check(Panel::House, selected, residential),
            Command::Refused { error: true }
        );
    }
    // Other commands pass through.
    for command in [Command::TogglePanel, Command::Select { sim: 21 }] {
        assert_eq!(check_press(command.clone(), Selected::None, false), command);
    }
    // A selected person who is not one of the household's counts as
    // nobody.
    s.selected = Some(21);
    assert_eq!(s.selected_resident().map(|r| r.object), Some(21));
    s.selected = Some(999);
    assert!(s.selected_resident().is_none());
    // A refusal changes nothing that shows.
    let mut refused = Controls {
        panel: Some(Panel::Personality),
        help: Some(Help::Sign(3)),
        ..controls
    };
    refused.apply(&Command::Refused { error: true });
    assert_eq!(refused.panel, Some(Panel::Personality));
    assert_eq!(refused.help, Some(Help::Sign(3)));
}

#[test]
fn the_panel_follows_the_selection() {
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        help: Some(Help::Sign(3)),
        ..Controls::default()
    };
    // Someone selected: the panel stays, and so does its balloon.
    assert!(!controls.follow(Selected::Human));
    assert_eq!(controls.panel, Some(Panel::Personality));
    assert_eq!(controls.help, Some(Help::Sign(3)));
    // Nobody: no panel (0x51d06e), and the balloon closes with it.
    assert!(controls.follow(Selected::None));
    assert_eq!(controls.panel, None);
    assert_eq!(controls.help, None);
    assert!(!controls.follow(Selected::None));
    // With no panel open nothing is laid out beside the gadget.
    let mut s = snapshot();
    s.house = House {
        square_feet: 1836,
        ..House::default()
    };
    let items = layout([800, 600], &s, &controls);
    assert!(!items.iter().any(|i| i.rect.x >= 520 && i.rect.y >= 500));
    // Someone selected again: the needs open (0x51d082), whichever
    // panel was open before.
    assert!(!controls.follow(Selected::Human));
    assert_eq!(controls.panel, Some(Panel::Needs));
    // The house panel closes too.
    controls.panel = Some(Panel::House);
    controls.follow(Selected::None);
    assert_eq!(controls.panel, None);
    // Pet selected (0x51ce13..0x51ce36): Interests and Gifts switch to
    // Needs (closing any open balloon with a whoosh); other panels stay.
    for disallowed in [Panel::Interests, Panel::Gifts] {
        controls.panel = Some(disallowed);
        controls.help = Some(Help::Sign(3));
        assert!(controls.follow(Selected::Pet));
        assert_eq!(controls.panel, Some(Panel::Needs));
        assert_eq!(controls.help, None);
    }
    controls.panel = Some(Panel::Personality);
    assert!(!controls.follow(Selected::Pet));
    assert_eq!(controls.panel, Some(Panel::Personality));
    // Selecting a pet disables Interests and Gifts (0x51c61f..0x51c9e5),
    // and clearing selection (0x51c5e1 -> 0x51c775) preserves that disabled
    // state until a human household Sim re-enables them.
    assert!(!controls.interests_gifts_enabled);
    assert!(!controls.follow(Selected::None));
    assert_eq!(controls.panel, None);
    assert!(!controls.interests_gifts_enabled);
    let mut nobody_snap = snapshot();
    nobody_snap.selected = None;
    let cleared_items = layout([800, 600], &nobody_snap, &controls);
    for id in [id::INTERESTS, id::GIFTS] {
        let btn = cleared_items
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id: bid, .. } if bid == id))
            .expect("gadget button");
        assert_eq!(btn.command, None);
    }
    // Selecting a human re-enables Interests and Gifts (0x51c6f1..0x51c8b3).
    assert!(!controls.follow(Selected::Human));
    assert!(controls.interests_gifts_enabled);
    assert_eq!(controls.panel, Some(Panel::Needs));
    // Non-household selection (0x4cf9a4 != -1, +0xe8 == -1): keeps the open
    // panel (0x51d06e) while disabling Interests and Gifts (0x51c609..0x51c619).
    controls.panel = Some(Panel::Personality);
    assert!(!controls.follow(Selected::NonHousehold));
    assert_eq!(controls.panel, Some(Panel::Personality));
    assert!(!controls.interests_gifts_enabled);
    let mut visitor_snap = snapshot();
    visitor_snap.selected = Some(999);
    assert_eq!(Selected::of(&visitor_snap), Selected::NonHousehold);
    let visitor_items = layout([800, 600], &visitor_snap, &controls);
    for (id, want_disabled) in [
        (id::INTERESTS, true),
        (id::GIFTS, true),
        (id::NEEDS, false),
        (id::PERSONALITY, false),
    ] {
        let btn = visitor_items
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id: bid, .. } if bid == id))
            .expect("gadget button");
        assert_eq!(btn.command.is_none(), want_disabled);
    }
    // Selecting a pet directly in the snapshot also disables Interests/Gifts.
    controls.follow(Selected::Human);
    let mut pet_snap = snapshot();
    pet_snap.residents[0].pet = true;
    let pet_items = layout([800, 600], &pet_snap, &controls);
    for (id, want_disabled) in [
        (id::INTERESTS, true),
        (id::GIFTS, true),
        (id::NEEDS, false),
        (id::PERSONALITY, false),
    ] {
        let btn = pet_items
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id: bid, .. } if bid == id))
            .expect("gadget button");
        assert_eq!(btn.command.is_none(), want_disabled);
    }
}

#[test]
fn the_job_panels_left_column_follows_the_original() {
    use crate::household::WorkLevel;
    let mut s = snapshot();
    s.residents[0].performance = -31;
    s.residents[0].work = Work {
        icon: 9,
        level: Some(WorkLevel {
            title: "Test Subject".into(),
            salary: 155,
            ..WorkLevel::default()
        }),
        friends: 1,
        promotes: true,
    };
    s.family_friends = 4;
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let work: Vec<&Item> = items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Work { .. }))
        .collect();
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].rect, Rect::new(520, 500, 280, 100));
    assert_eq!(
        work[0].kind,
        Kind::Work {
            work: s.residents[0].work.clone(),
            performance: -31,
            family_friends: 4,
        }
    );
    assert_eq!(press(&items, [530, 510]), None);

    // The names of performance, at the original's bounds.
    let names: Vec<_> = [i16::MIN, -61, -60, -31, -30, 29, 30, 59, 60, i16::MAX]
        .map(performance_name)
        .into();
    assert_eq!(
        names,
        [
            "Dismal",
            "Dismal",
            "Poor",
            "Poor",
            "Average",
            "Average",
            "Good",
            "Good",
            "Excellent",
            "Excellent"
        ]
    );

    // The icons: the career's grid colored by (state, row), the
    // others plain. The fonts have only an `M`, 3 by 4, so a line is
    // 4 high.
    let mut careers = Image {
        width: 112,
        height: 484,
        rgba: Vec::new(),
    };
    for y in 0..484u32 {
        for x in 0..112u32 {
            careers
                .rgba
                .extend_from_slice(&[(x / 28) as u8 + 1, (y / 22) as u8 + 1, 9, 255]);
        }
    }
    let (salary, rating, friends) = ([3, 3, 3], [4, 4, 4], [5, 5, 5]);
    let mut art = art_with_a_font();
    let font = art.font(8).unwrap().clone();
    art.insert_font(7, font.clone());
    art.insert_font(8, font.clone());
    art.insert(id::CAREERS, careers);
    art.insert(id::SALARY, solid(52, 11, salary));
    art.insert(id::PERFORMANCE, solid(52, 12, rating));
    art.insert(id::FRIENDS_NEEDED, solid(40, 11, friends));
    let draw = |work: &Work, family_friends: i32| {
        let mut frame = Frame::new(120, 60, [0; 3]);
        draw_work(
            &mut frame,
            &art,
            Rect::new(0, 0, 120, 60),
            work,
            0,
            family_friends,
            false,
            &JobLayout::WESTERN,
        );
        frame
    };
    let mut work = Work {
        icon: 9,
        level: Some(WorkLevel {
            title: "M".into(),
            salary: 155,
            ..WorkLevel::default()
        }),
        friends: 5,
        promotes: true,
    };
    let frame = draw(&work, 4);
    // Row 9, state 0, 28 by 22 at (3, 4), and the title under it.
    assert_eq!(frame.pixel(3, 4), Some([1, 10, 9]));
    assert_eq!(frame.pixel(30, 25), Some([1, 10, 9]));
    assert_eq!(frame.pixel(31, 4), Some([0; 3]));
    assert_eq!(frame.pixel(3, 26), Some(LABEL));
    assert_eq!(frame.pixel(5, 29), Some(LABEL));
    // The gadget is 22 and two lines high: the salary's line from 34,
    // its icon (13 by 11) centered on it, from 31; the font has none
    // of the text's characters.
    assert_eq!(frame.pixel(3, 30), Some([0; 3]));
    assert_eq!(frame.pixel(3, 31), Some(salary));
    assert_eq!(frame.pixel(15, 37), Some(salary));
    assert_eq!(frame.pixel(16, 37), Some([0; 3]));
    // The performance's line from 38, its icon (13 by 12) at its top.
    assert_eq!(frame.pixel(3, 38), Some(rating));
    assert_eq!(frame.pixel(3, 49), Some(rating));
    assert_eq!(frame.pixel(3, 50), Some([0; 3]));
    // "Need 5" from 42; its icon (10 by 11) 3 past the text, 2 down.
    let at = 3 + font.width("Need 5") + 3;
    assert_eq!(frame.pixel(at, 43), Some(rating));
    assert_eq!(frame.pixel(at, 44), Some(friends));
    assert_eq!(frame.pixel(at + 9, 54), Some(friends));
    // A family with enough friends: none.
    assert_eq!(draw(&work, 5).pixel(at + 9, 54), Some([0; 3]));
    assert_eq!(draw(&work, 5).pixel(at, 44), Some(rating));
    // A title wraps at 95: seven lines of 16 `M`s, of which the six
    // that start above the box's bottom (45) show.
    let word = "M".repeat(16);
    let mut title = |title: String| {
        work.level = Some(WorkLevel {
            title,
            ..WorkLevel::default()
        });
        draw(&work, 5)
    };
    let frame = title([word.as_str(); 7].join(" "));
    for n in 0..6 {
        assert_eq!(frame.pixel(40, 26 + 4 * n), Some(LABEL), "line {n}");
    }
    assert_eq!(frame.pixel(40, 50), Some([0; 3]));
    // After a hyphen, and mid-word when a word is wider than the box.
    let frame = title(format!("{word}-{word}"));
    assert_eq!(frame.pixel(40, 30), Some(LABEL));
    let frame = title("M".repeat(40));
    assert_eq!(frame.pixel(3, 30), Some(LABEL));
    assert_eq!(frame.pixel(98, 26), Some([0; 3]));
    // Rows the icons lack, school's -1 and past the 22, draw none.
    for icon in [-1, 22] {
        work.icon = icon;
        let frame = draw(&work, 5);
        assert_eq!(frame.pixel(3, 4), Some([0; 3]), "icon {icon}");
        assert_eq!(frame.pixel(3, 26), Some(LABEL));
    }
    // Without a level, "Unemployed" and "n/a": the font has none of
    // their letters, so only the icons show.
    work.level = None;
    work.icon = 0;
    let frame = draw(&work, 5);
    assert_eq!(frame.pixel(3, 4), Some([1, 1, 9]));
    assert_eq!(frame.pixel(3, 26), Some([0; 3]));
    assert_eq!(frame.pixel(3, 31), Some(salary));
    assert_eq!(frame.pixel(3, 38), Some(rating));
}

#[test]
fn the_house_panel_draws_each_rating_in_tenths() {
    let mut s = snapshot();
    s.selected = None;
    s.house = House {
        ratings: [Some(75), None, Some(150), Some(-3), Some(9)],
        square_feet: 1836,
        bedrooms: 2,
        bathrooms: 1,
        lot: 2,
        ..House::default()
    };
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::House),
        ..Controls::default()
    };
    // With nobody selected too.
    let items = layout([800, 600], &s, &controls);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::House { .. }))
        .unwrap();
    assert_eq!(panel.rect, Rect::new(520, 500, 280, 100));
    let title = items
        .iter()
        .find(|i| matches!(&i.kind, Kind::Text { text, .. } if text == "House"))
        .unwrap();
    assert_eq!((title.rect.x, title.rect.y), (520 + 5, 500));
    assert_eq!(press(&items, [700, 520]), None);

    // Empty bars 40 by 14 and full ones 40 by 16, from (157, y).
    let (empty, full) = ([1, 1, 1], [2, 2, 2]);
    let mut art = Art::default();
    art.insert_font(HOUSE_FONT, crate::font::tests::hanging_font());
    art.insert(id::RATING_EMPTY, solid(40, 14, empty));
    art.insert(id::TRAIT_FULL, solid(40, 16, full));
    let mut frame = Frame::new(220, 110, [0; 3]);
    draw_house(
        &mut frame,
        &art,
        Rect::new(0, 0, 220, 100),
        &s.house,
        Pointer::default(),
        None,
    );
    // 7 tenths, none, all 10, none (kept to 0), none (9 is 0 tenths).
    for (n, tenths) in [7, 0, 10, 0, 0].into_iter().enumerate() {
        let [x, y] = RATING_BARS[n];
        let y = y + 5;
        assert_eq!(frame.pixel(x - 1, y), Some([0; 3]), "bar {n}");
        let first = if tenths > 0 { full } else { empty };
        assert_eq!(frame.pixel(x, y), Some(first), "bar {n}");
        if tenths > 0 {
            assert_eq!(frame.pixel(x + 4 * tenths - 1, y), Some(full));
        }
        if tenths < 10 {
            assert_eq!(frame.pixel(x + 4 * tenths, y), Some(empty));
        }
        assert_eq!(frame.pixel(x + 40, y), Some([0; 3]));
        // The full bar is drawn from the empty one's top, and runs
        // two rows below it.
        let below = if tenths > 0 { full } else { [0; 3] };
        assert_eq!(frame.pixel(x, y - 5 + 15), Some(below), "bar {n}");
    }
}

#[test]
fn the_job_panel_shows_the_skills_and_what_the_next_level_needs() {
    let mut s = snapshot();
    s.residents[0].skills = [250, -5, 1000, 0, 999, 380];
    s.residents[0].needs = [0, 300, 0, 0, 0, 700];
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let panels: Vec<&Item> = items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Skills { .. }))
        .collect();
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].rect, Rect::new(520, 500, 280, 100));
    assert_eq!(
        panels[0].kind,
        Kind::Skills {
            skills: [250, -5, 1000, 0, 999, 380],
            needs: [0, 300, 0, 0, 0, 700],
        }
    );
    let title = items
        .iter()
        .find(|i| matches!(&i.kind, Kind::Text { text, .. } if text == "Job"))
        .unwrap();
    assert_eq!((title.rect.x, title.rect.y), (520 + 35, 500 + 3));
    assert_eq!(press(&items, [700, 520]), None);
    s.selected = None;
    let items = layout([800, 600], &s, &controls);
    assert!(!items.iter().any(|i| matches!(i.kind, Kind::Skills { .. })));

    // Bars 40 by 11 from (157, 7), 15 apart. The labels' font has
    // only a `g`, 1 wide and 2 high, hanging so that a line under
    // an `A` falls inside the line: "Cooking" and "Logic" draw it.
    let (empty, full) = ([1, 1, 1], [2, 2, 2]);
    let mut art = Art::default();
    art.insert_font(SKILL_FONT, crate::font::tests::hanging_font());
    art.insert(id::SKILL_EMPTY, solid(40, 11, empty));
    art.insert(id::SKILL_FULL, solid(40, 11, full));
    let mut frame = Frame::new(220, 110, [0; 3]);
    draw_skills(
        &mut frame,
        &art,
        Rect::new(0, 0, 220, 100),
        &[250, -5, 1000, 0, 450, 380],
        &[0, 300, 0, 0, 700, 700],
        &JobLayout::WESTERN,
    );
    // 4 pixels a point: 2, none, 10 (all 40), none, 4, 3.
    for (n, points) in [2, 0, 10, 0, 4, 3].into_iter().enumerate() {
        let y = 7 + 15 * n as i32 + 5;
        let row: Vec<_> = (140..200).map(|x| frame.pixel(x, y).unwrap()).collect();
        let at = |x: i32| row[(x - 140) as usize];
        assert_eq!(at(156), [0; 3], "bar {n}");
        assert_eq!(at(157), if points > 0 { full } else { empty });
        assert_eq!(
            at(157 + 4 * points - 1),
            if points > 0 { full } else { [0; 3] }
        );
        // Logic's and Creativity's need lines are at 7 points.
        if points < 10 && n < 4 {
            assert_eq!(at(157 + 4 * points), empty, "bar {n}");
        }
        assert_eq!(at(196), if points == 10 { full } else { empty });
        assert_eq!(at(197), [0; 3]);
    }
    // Mechanical needs 3 points: a line down the bar's last pixel of
    // the third point (168), and along its bottom row (y 32) from 141.
    for y in 22..=32 {
        assert_eq!(frame.pixel(168, y), Some(LABEL), "y {y}");
    }
    assert_eq!(frame.pixel(168, 21), Some([0; 3]));
    for x in 141..=168 {
        assert_eq!(frame.pixel(x, 32), Some(LABEL), "x {x}");
    }
    assert_eq!(frame.pixel(140, 32), Some([0; 3]));
    assert_eq!(frame.pixel(169, 32), Some(empty));
    // Creativity needs 7, past its 3: the line is on the empty part.
    assert_eq!(frame.pixel(157 + 28 - 1, 7 + 75), Some(LABEL));
    assert_eq!(frame.pixel(157 + 28 - 1, 7 + 75 + 10), Some(LABEL));
    // No need, no line: Cooking's bottom row left of its bar is clear.
    assert_eq!(frame.pixel(150, 7 + 10), Some([0; 3]));
    // Every label is drawn, right-aligned in its 62 by 16 box from
    // (93, 5): the `g` at x 154, rows 2 and 3 of the 4-high line
    // centred in the box. Logic's, with a need, is underlined (on the
    // row under an `A`, 2 wide for the `g`'s advance); Cooking's is
    // not.
    let g = |row: i32| [154, 5 + 15 * row + 6 + 2];
    for row in [0, 4] {
        let [x, y] = g(row);
        assert_eq!(frame.pixel(x, y), Some(LABEL), "row {row}");
        assert_eq!(frame.pixel(x, y + 1), Some(LABEL), "row {row}");
        assert_eq!(frame.pixel(x - 1, y), Some([0; 3]), "row {row}");
    }
    let [x, y] = g(0);
    assert_eq!(frame.pixel(x + 1, y), Some([0; 3]));
    let [x, y] = g(4);
    assert_eq!(frame.pixel(x + 1, y), Some(LABEL));
    assert_eq!(frame.pixel(x + 2, y), Some([0; 3]));
    // A need past the panel's 16-bit range is kept: 400 points mark
    // 1,600 pixels on.
    let mut wide = Frame::new(1800, 110, [0; 3]);
    draw_skills(
        &mut wide,
        &art,
        Rect::new(0, 0, 220, 100),
        &[0; 6],
        &[0, 0, 0, 0, 40_000, 0],
        &JobLayout::WESTERN,
    );
    assert_eq!(wide.pixel(157 + 1600 - 1, 67), Some(LABEL));
    assert_eq!(wide.pixel(157 + 1600, 67), Some([0; 3]));
    // Far coordinates do not overflow.
    let mut frame = Frame::new(4, 4, [0; 3]);
    for at in [i32::MAX - 10, i32::MIN + 200] {
        draw_skills(
            &mut frame,
            &art,
            Rect::new(at, at, 220, 100),
            &[1000; 6],
            &[i32::MAX; 6],
            &JobLayout::WESTERN,
        );
    }
}

#[test]
fn a_tall_languages_skill_bars_and_labels_follow_its_tables() {
    // Language 0x13's tables (0x6f43c0, 0x6f42d0): bars from (157, 19)
    // and labels from (91, 15), 20 apart; the label boxes 1 higher than
    // their hit tests as in the western ones.
    let (empty, full) = ([1, 1, 1], [2, 2, 2]);
    let mut art = Art::default();
    art.insert_font(SKILL_FONT, crate::font::tests::hanging_font());
    art.insert(id::SKILL_EMPTY, solid(40, 11, empty));
    art.insert(id::SKILL_FULL, solid(40, 11, full));
    let tables = JobLayout::for_language(0x13);
    let mut frame = Frame::new(220, 160, [0; 3]);
    draw_skills(
        &mut frame,
        &art,
        Rect::new(0, 0, 220, 150),
        &[250, -5, 1000, 0, 450, 380],
        &[0; 6],
        &tables,
    );
    for (n, points) in [2, 0, 10, 0, 4, 3].into_iter().enumerate() {
        let [x, y] = tables.skill_bars[n];
        assert_eq!([x, y], [157, 19 + 20 * n as i32]);
        assert_eq!(frame.pixel(x - 1, y + 5), Some([0; 3]), "bar {n}");
        assert_eq!(
            frame.pixel(x, y + 5),
            Some(if points > 0 { full } else { empty }),
            "bar {n}"
        );
        assert_eq!(frame.pixel(x, y - 1), Some([0; 3]), "bar {n}");
    }
    // Cooking's `g` where the western test finds it, moved by the
    // tables: right-aligned in the 62 by 16 box from (91, 14).
    let [lx, ly] = tables.skill_labels[0];
    let [x, y] = [lx + 61, ly - 1 + 6 + 2];
    assert_eq!(frame.pixel(x, y), Some(LABEL));
    assert_eq!(frame.pixel(x, y + 1), Some(LABEL));
    assert_eq!(frame.pixel(x - 1, y), Some([0; 3]));
}
