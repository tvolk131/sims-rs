//! Tests for the help balloons: their texts, layout, picture slots, fade
//! and drawing.

use super::texts::REPORT_CARD_PICTURES;
use super::*;

#[test]
fn a_sign_balloon_names_the_signs_it_gets_on_with() {
    let texts: Vec<String> = (0..24).map(|n| format!("t{n}")).collect();
    let names: Vec<String> = (1..=12).map(|n| format!("s{n}")).collect();
    let labels: Vec<String> = (0..8).map(|n| format!("l{n}: ")).collect();
    let t = Texts::signs(&texts, &names, &labels);
    // Taurus: Aries and Libra, then Virgo and Cancer.
    let taurus = t.get(Help::Sign(2)).unwrap();
    assert_eq!(taurus.title, "t2");
    assert_eq!(taurus.body, "t3\nl6: s1, s7\nl7: s6, s4");
    assert!(t.get(Help::Sign(0)).is_none());
    assert!(t.get(Help::Sign(13)).is_none());
    assert_eq!(t.get(Help::Sign(12)).unwrap().title, "t22");
}

#[test]
fn missing_strings_leave_the_balloon_empty_where_they_go() {
    let t = Texts::signs(&[], &[], &[]);
    assert_eq!(t.get(Help::Sign(1)).unwrap().body, "\n, \n, ");
}

#[test]
fn live_and_fame_texts_map_all_variants_and_pictures() {
    let mut t = Texts::default();
    let needs: Vec<String> = (0..17).map(|n| format!("n{n}")).collect();
    let pet_needs: Vec<String> = (0..17).map(|n| format!("pn{n}")).collect();
    let pet_skills: Vec<String> = (0..8).map(|n| format!("ps{n}")).collect();
    let report: Vec<String> = vec!["Report Card".into(), "Grades".into(), "Study hard".into()];
    let skill_popups: Vec<String> = (0..12).map(|n| format!("sk{n}")).collect();
    let fame: Vec<String> = (0..39).map(|n| format!("f{n}")).collect();
    t.set_live(&needs, &pet_needs, &pet_skills, &report, &skill_popups);
    t.set_fame(&fame);

    // Hunger (index 0) skips header n0 -> n1 / n2 with two object GUIDs.
    let hunger = t
        .get(Help::Need {
            pet: false,
            index: 0,
        })
        .unwrap();
    assert_eq!((hunger.title.as_str(), hunger.body.as_str()), ("n1", "n2"));
    assert_eq!(
        hunger.pictures,
        [
            Some(Picture::object(0xb947_55df)),
            Some(Picture::object_zoom(0xff9f_18e0, 2))
        ]
    );
    // Social (index 5) uses UIGraphics bitmap 3750 in slot 0 and none in slot 1.
    let social = t
        .get(Help::Need {
            pet: true,
            index: 5,
        })
        .unwrap();
    assert_eq!(
        (social.title.as_str(), social.body.as_str()),
        ("pn11", "pn12")
    );
    assert_eq!(social.pictures, [Some(Picture::Image(3750)), None]);
    // Dog skill 0 is pair 0 (ps0/ps1); Cat skill 0 is pair 3 (ps6/ps7, Hunting).
    let dog0 = t
        .get(Help::PetSkill {
            cat: false,
            index: 0,
        })
        .unwrap();
    let cat0 = t
        .get(Help::PetSkill {
            cat: true,
            index: 0,
        })
        .unwrap();
    let cat1 = t
        .get(Help::PetSkill {
            cat: true,
            index: 1,
        })
        .unwrap();
    assert_eq!((dog0.title.as_str(), dog0.body.as_str()), ("ps0", "ps1"));
    assert_eq!((cat0.title.as_str(), cat0.body.as_str()), ("ps6", "ps7"));
    assert_eq!((cat1.title.as_str(), cat1.body.as_str()), ("ps2", "ps3"));
    assert_eq!(cat0.pictures, [None, None]);
    // Report Card uses row 11 of JOB_POPUP (4905).
    let rc = t.get(Help::ReportCard).unwrap();
    assert_eq!(
        (rc.title.as_str(), rc.body.as_str()),
        ("Grades", "Study hard")
    );
    assert_eq!(rc.pictures, REPORT_CARD_PICTURES);
    // Superstar fame levels 7/8/9 map to bitmaps 278/280/279.
    assert_eq!(
        t.get(Help::FameLevel(7)).unwrap().pictures,
        [Some(Picture::Image(278)), None]
    );
    assert_eq!(
        t.get(Help::FameLevel(8)).unwrap().pictures,
        [Some(Picture::Image(280)), None]
    );
    assert_eq!(
        t.get(Help::FameLevel(9)).unwrap().pictures,
        [Some(Picture::Image(279)), None]
    );
    assert_eq!(t.get(Help::FameFriends).unwrap().title, "f37");
    assert_eq!(t.get(Help::FameFriends).unwrap().body, "f38");
    assert_eq!(t.get(Help::FameSkill(5)).unwrap().title, "sk10");
    assert_eq!(
        t.get(Help::FameSkill(5)).unwrap().pictures,
        [
            Some(Picture::object(0x9fb2_23ce)),
            Some(Picture::object(0x1120_39a0))
        ]
    );
    // Pet Hunger right slot also carries zoom 2 override (`0x6f3914`).
    assert_eq!(
        t.get(Help::Need {
            pet: true,
            index: 0,
        })
        .unwrap()
        .pictures,
        [
            Some(Picture::object(0x8eec_19f7)),
            Some(Picture::object_zoom(0xffc0_ea58, 2)),
        ]
    );
    // 0x50ff18..0x50ff36: at width 1024, slot 0 subtracts 50 from effective height.
    assert_eq!(slot_vertical(0, 200, 800), (5, 189));
    assert_eq!(slot_vertical(0, 200, 1024), (5, 139));
    assert_eq!(slot_vertical(1, 200, 1024), (5, 189));
}

#[test]
fn a_balloon_sits_on_its_owner_flush_right() {
    let art = Art::default();
    let b = lay_out(&art, &Text::default(), Rect::new(413, 500, 387, 100));
    assert_eq!(b.rect, Rect::new(241, 373, WIDTH, MIN_HEIGHT));
    assert_eq!(b.text_left, TEXT_LEFT);
    // In a window smaller than the original's least, it goes where
    // the same sum puts it, off the top left, clear of the panel.
    let b = lay_out(&art, &Text::default(), Rect::new(113, 100, 387, 100));
    assert_eq!(b.rect, Rect::new(-59, -27, WIDTH, MIN_HEIGHT));
}

#[test]
fn picture_slots_narrow_body_wrapping_as_the_original_does() {
    let mut art = Art::default();
    let font = crate::font::tests::font();
    art.insert_font(TITLE_FONT, font.clone());
    art.insert_font(BODY_FONT, font);
    let body = "AAAA ".repeat(40);
    let owner = Rect::new(413, 500, 387, 100);
    let plain = lay_out(
        &art,
        &Text {
            title: "T".into(),
            body: body.clone(),
            pictures: [None, None],
        },
        owner,
    );
    let one_pic = lay_out(
        &art,
        &Text {
            title: "T".into(),
            body: body.clone(),
            pictures: [Some(Picture::Image(id::SOCIAL_POPUP)), None],
        },
        owner,
    );
    let two_pics = lay_out(
        &art,
        &Text {
            title: "T".into(),
            body,
            pictures: [
                Some(Picture::object(0xb947_55df)),
                Some(Picture::object_zoom(0xff9f_18e0, 2)),
            ],
        },
        owner,
    );
    assert_eq!(plain.text_left, 5);
    assert_eq!(one_pic.text_left, 168);
    assert_eq!(two_pics.text_left, 168);
    // Narrower text column wraps into more lines and grows taller.
    assert!(plain.lines.len() < one_pic.lines.len());
    assert!(one_pic.lines.len() < two_pics.lines.len());
    assert!(two_pics.rect.height >= one_pic.rect.height);
}

#[test]
fn a_balloon_grows_with_its_body() {
    let mut art = Art::default();
    let font = crate::font::tests::font();
    let line = font.line_height;
    art.insert_font(TITLE_FONT, font.clone());
    art.insert_font(BODY_FONT, font);
    let text = |lines: usize| Text {
        title: "A".into(),
        body: vec!["A"; lines].join("\n"),
        pictures: [None, None],
    };
    let owner = Rect::new(413, 500, 387, 100);
    // Short text takes the least height.
    assert_eq!(lay_out(&art, &text(1), owner).rect.height, MIN_HEIGHT);
    // Enough lines to pass it: the title's, the body's and 24.
    let n = usize::try_from((MIN_HEIGHT / line) + 1).unwrap();
    let b = lay_out(&art, &text(n), owner);
    assert_eq!(b.lines.len(), n);
    let height = line * (1 + i32::try_from(n).unwrap()) + PADDING;
    assert_eq!(b.rect, Rect::new(241, 500 - height, WIDTH, height));
}

#[test]
fn balloon_fade_state_ramps_over_250ms_and_reverses_smoothly() {
    let mut fade = BalloonFadeState::default();
    assert!(!fade.is_visible(0));
    assert_eq!(fade.alpha(0), 0);

    fade.open(1000);
    assert!(fade.is_visible(1000));
    assert_eq!(fade.alpha(1000), 0);
    assert_eq!(fade.alpha(1125), 128);
    assert_eq!(fade.alpha(1250), 255);
    assert_eq!(fade.alpha(2000), 255);
    assert_eq!(fade.slide_offset_y(1000, 128), 128);
    assert_eq!(fade.slide_offset_y(1125, 128), 64);
    assert_eq!(fade.slide_offset_y(1250, 128), 0);

    // Close from fully open: 250 ms ramp back to 0.
    fade.close(2000);
    assert!(fade.is_visible(2125));
    assert_eq!(fade.alpha(2125), 128);
    assert_eq!(fade.alpha(2250), 0);
    assert!(!fade.is_visible(2250));

    // Reopen mid-close (at 2125 ms -> progress 0.5): resumes smoothly from
    // 0.5 -> 1.0 over (1 - 0.5) * 250 = 125 ms.
    fade.open(2125);
    assert_eq!(fade.alpha(2125), 128);
    assert_eq!(fade.alpha(2250), 255);

    // Dismissing mid-open (`0x50fb91..0x50fbb1`) starts a full 250 ms
    // `1.0 -> 0.0` ramp.
    let mut mid = BalloonFadeState::default();
    mid.open(1000);
    mid.close(1125);
    assert_eq!(mid.alpha(1125), 255);
    assert_eq!(mid.alpha(1250), 128);
    assert_eq!(mid.alpha(1375), 0);
    assert!(!mid.is_visible(1375));

    // A close and reopen on the same clock (`0x50fad3`: the fade-out is
    // still in flight) stays fully lit instead of flashing to 0.
    let mut same = BalloonFadeState::default();
    same.open(1000);
    same.close(2000);
    same.open(2000);
    assert!(same.is_open());
    assert_eq!(same.alpha(2000), 255);
    assert_eq!(same.alpha(2001), 255);
}

#[test]
fn draw_with_alpha_blends_balloon_over_backdrop() {
    let mut art = Art::default();
    let font = crate::font::tests::font();
    art.insert_font(TITLE_FONT, font.clone());
    art.insert_font(BODY_FONT, font);
    art.insert(
        BACKGROUND,
        sims_formats::bitmap::Image {
            width: 36,
            height: 36,
            rgba: [200, 100, 50, 255].repeat(36 * 36),
        },
    );
    let balloon = lay_out(
        &art,
        &Text {
            title: "T".into(),
            body: "Body".into(),
            pictures: [None, None],
        },
        Rect::new(413, 500, 387, 100),
    );
    let bg = [20, 40, 60];
    let mut zero = Frame::new(800, 600, bg);
    draw_with_alpha(&mut zero, &art, None, &balloon, 0);
    assert_eq!(
        zero.pixel(balloon.rect.x + 20, balloon.rect.y + 20),
        Some(bg)
    );

    let mut half = Frame::new(800, 600, bg);
    draw_with_alpha(&mut half, &art, None, &balloon, 128);
    let px = half
        .pixel(balloon.rect.x + 20, balloon.rect.y + 20)
        .unwrap();
    assert!(px[0] > bg[0] && px[0] < 200);
    assert_eq!(half.pixel(0, 0), Some(bg));

    let mut full = Frame::new(800, 600, bg);
    let mut direct = Frame::new(800, 600, bg);
    draw_with_alpha(&mut full, &art, None, &balloon, 255);
    draw_with_thumbnails(&mut direct, &art, None, &balloon);
    assert_eq!(full.rgb(), direct.rgb());
}

/// Texts whose job table entry `n` is `J{n}`, but for the hours
/// template, with a line break and a second `$Start`.
fn job_texts() -> Texts {
    let mut table: Vec<String> = (0..32).map(|n| format!("J{n}")).collect();
    table[23] = "H $Start-$End/$CarTime\r\n$Start".into();
    let mut texts = Texts::default();
    texts.set_live(&[], &[], &[], &[], &table);
    texts
}

fn employed(promotes: bool) -> Work {
    Work {
        icon: 9,
        level: Some(crate::household::WorkLevel {
            title: "T".into(),
            salary: 155,
            hours: [9, 17],
            description: "D".into(),
        }),
        friends: 3,
        promotes,
    }
}

#[test]
fn job_gadget_balloons_are_made_for_the_person() {
    let texts = job_texts();
    let text = |gadget, work: &Work, performance| texts.job(gadget, work, performance).unwrap();
    let row = |row| {
        Some(Picture::Row {
            id: id::JOB_POPUP,
            rows: 22,
            row,
        })
    };
    let work = employed(true);
    // The level's title; each token once, the car one hour before the
    // shift; then a line break and the description.
    assert_eq!(
        text(JobGadget::Career, &work, 0),
        Text {
            title: "T".into(),
            body: "H  9:00 am- 5:00 pm/ 8:00 am\r\n$Start\nD".into(),
            pictures: [row(9), None],
        }
    );
    let midnight = Work {
        level: work.level.clone().map(|level| crate::household::WorkLevel {
            hours: [0, 24],
            ..level
        }),
        ..work.clone()
    };
    assert!(
        text(JobGadget::Career, &midnight, 0)
            .body
            .starts_with("H 12:00 am-12:00 am/11:00 pm")
    );
    let salary = text(JobGadget::Salary, &work, 0);
    assert_eq!(
        (salary.title.as_str(), salary.body.as_str()),
        ("J14", "J15")
    );
    assert_eq!(salary.pictures, [None, None]);
    let friends = text(JobGadget::Friends, &work, 0);
    assert_eq!(
        (friends.title.as_str(), friends.body.as_str()),
        ("J18", "J19")
    );

    // The performance's band, at each edge, with a next level and at
    // the top of the career.
    let band = |work: &Work, performance| text(JobGadget::Performance, work, performance).body;
    let top = employed(false);
    for (performance, next, last) in [
        (-100, "J17", "J27"),
        (-61, "J17", "J27"),
        (-60, "J20", "J28"),
        (-31, "J20", "J28"),
        (-30, "J21", "J29"),
        (29, "J21", "J29"),
        (30, "J25", "J30"),
        (59, "J25", "J30"),
        (60, "J26", "J31"),
        (100, "J26", "J31"),
    ] {
        assert_eq!(band(&work, performance), next, "{performance}");
        assert_eq!(band(&top, performance), last, "{performance}");
    }
    assert_eq!(text(JobGadget::Performance, &work, 0).title, "J16");

    // Without a job: the unemployed pairs, and the first row's picture.
    let none = Work::default();
    assert_eq!(
        text(JobGadget::Career, &none, 0),
        Text {
            title: "J12".into(),
            body: "J13".into(),
            pictures: [row(0), None],
        }
    );
    assert_eq!(text(JobGadget::Salary, &none, 0).body, "J24");
    assert_eq!(text(JobGadget::Performance, &none, 99).body, "J22");
    // Past the career's levels the icon is still there: row 0 anyway.
    let past = Work {
        icon: 9,
        ..none.clone()
    };
    assert_eq!(text(JobGadget::Career, &past, 0).pictures, [row(0), None]);
    // A career the strip has no row for gets no picture.
    let odd = Work {
        icon: 22,
        level: work.level.clone(),
        ..none
    };
    assert_eq!(text(JobGadget::Career, &odd, 0).pictures, [None, None]);
    // An hour far out of range is still an hour of the day: i32::MAX
    // is 7 mod 24, i32::MIN 16, and the car leaves at 6.
    let huge = Work {
        level: work.level.clone().map(|level| crate::household::WorkLevel {
            hours: [i32::MAX, i32::MIN],
            ..level
        }),
        ..work.clone()
    };
    assert!(
        text(JobGadget::Career, &huge, 0)
            .body
            .starts_with("H  7:00 am- 4:00 pm/ 6:00 am")
    );

    // A distinct balloon for each gadget, apart from every other help.
    let ids: Vec<u32> = JobGadget::ALL
        .map(|gadget| Help::JobGadget(gadget).balloon())
        .to_vec();
    assert_eq!(ids, [39, 40, 41, 42]);
    assert!(
        JobGadget::ALL
            .iter()
            .all(|&g| Help::JobGadget(g).is_valid())
    );
    assert_eq!(texts.get(Help::JobGadget(JobGadget::Career)), None);
    // Without the install's table there is no balloon; a table too
    // short leaves the missing strings empty.
    assert_eq!(Texts::default().job(JobGadget::Career, &work, 0), None);
    let mut short = Texts::default();
    short.set_live(&[], &[], &[], &[], &["S0".to_owned()]);
    let bare = short.job(JobGadget::Salary, &work, 0).unwrap();
    assert_eq!((bare.title.as_str(), bare.body.as_str()), ("", ""));
}

#[test]
fn relation_balloon_formats_all_five_bands_friends_crush_sign_and_empty_guards() {
    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&[], &sign_names, &[]);
    // Without STR# 132 loaded there is no balloon.
    assert_eq!(
        texts.relation(&Relation::default(), "Alex Doe", 2, "Bio"),
        None
    );

    let mut table = vec!["PanelTitle".to_owned()];
    for i in 0..5 {
        table.push(format!("T{i}"));
        table.push(format!("B{i}"));
    }
    table.push("TFriends".to_owned());
    table.push("BFriends".to_owned());
    table.push("TCrush".to_owned());
    table.push("BCrush".to_owned());
    texts.set_relations(&table);

    // Exact `0x528bdd` thresholds: [-59, -19, 20, 60, 100] -> [0, 3, 1, 4, 2].
    for (lifetime, expected_title, expected_desc) in [
        (-100, "T0", "B0"),
        (-59, "T0", "B0"),
        (-58, "T3", "B3"),
        (-19, "T3", "B3"),
        (-18, "T1", "B1"),
        (20, "T1", "B1"),
        (21, "T4", "B4"),
        (60, "T4", "B4"),
        (61, "T2", "B2"),
        (100, "T2", "B2"),
    ] {
        let rel = Relation {
            lifetime,
            ..Relation::default()
        };
        let got = texts
            .relation(&rel, "Alex Doe", 2, "Bio text.")
            .expect("relation balloon");
        assert_eq!(got.title, expected_title, "lifetime={lifetime}");
        assert_eq!(
            got.body,
            format!("{expected_desc}\n\nAlex Doe (Sign2) -- Bio text."),
            "lifetime={lifetime}"
        );
        assert_eq!(got.pictures, [None, None]);
    }

    // At lifetime >= 61 (band 4 / table_idx 2), pink_heart beats friends,
    // and friends beats plain band 2; at lifetime == 60 neither overrides.
    let both_high = Relation {
        lifetime: 61,
        friends: true,
        pink_heart: true,
        ..Relation::default()
    };
    assert_eq!(
        texts.relation(&both_high, "Alex", 1, "Bio").unwrap().title,
        "TCrush"
    );
    let friends_high = Relation {
        lifetime: 61,
        friends: true,
        pink_heart: false,
        ..Relation::default()
    };
    assert_eq!(
        texts
            .relation(&friends_high, "Alex", 1, "Bio")
            .unwrap()
            .title,
        "TFriends"
    );
    let both_mid = Relation {
        lifetime: 60,
        friends: true,
        pink_heart: true,
        ..Relation::default()
    };
    assert_eq!(
        texts.relation(&both_mid, "Alex", 1, "Bio").unwrap().title,
        "T4"
    );

    // sign == 0 omits " (Sign)"; sign > 12 clamps to 12; empty full_name omits " -- ".
    let rel = Relation {
        lifetime: 0,
        ..Relation::default()
    };
    assert_eq!(
        texts.relation(&rel, "Alex", 0, "Bio").unwrap().body,
        "B1\n\nAlex -- Bio"
    );
    assert_eq!(
        texts.relation(&rel, "Alex", 99, "Bio").unwrap().body,
        "B1\n\nAlex (Sign12) -- Bio"
    );
    assert_eq!(
        texts.relation(&rel, "", 3, "Only bio").unwrap().body,
        "B1\n\nOnly bio"
    );

    // Empty description omits leading "\n\n" (`0x528e19..0x528e46`).
    let mut empty_desc_table = table.clone();
    empty_desc_table[4] = String::new(); // B1
    texts.set_relations(&empty_desc_table);
    assert_eq!(
        texts.relation(&rel, "Alex", 3, "Bio").unwrap().body,
        "Alex (Sign3) -- Bio"
    );

    // Interests STR# 140 / STR# 142 (19 entries at 1..=19) and balloon IDs.
    let titles: Vec<String> = (0..20).map(|i| format!("IT{i}")).collect();
    let bodies: Vec<String> = (0..20).map(|i| format!("IB{i}")).collect();
    texts.set_interests(&titles, &bodies);
    assert_eq!(texts.get(Help::Interest(0)).unwrap().title, "IT1");
    assert_eq!(texts.get(Help::Interest(0)).unwrap().body, "IB1");
    assert_eq!(texts.get(Help::Interest(18)).unwrap().title, "IT19");
    assert_eq!(texts.get(Help::Interest(18)).unwrap().body, "IB19");
    assert_eq!(texts.get(Help::Interest(19)), None);
    assert!(!Help::Interest(19).is_valid());
    assert_eq!(Help::Interest(0).balloon(), 43);
    assert_eq!(Help::Interest(18).balloon(), 61);
    assert_eq!(Help::Relation(0).balloon(), 62);
    assert_eq!(Help::Relation(4).balloon(), 66);
    assert_eq!(Help::Relation(190).balloon(), 252);
    assert_eq!(Help::Relation(191).balloon(), 253);
    assert_eq!(Help::Relation(256).balloon(), 318);
    assert!(!Help::Relation(190).same_balloon(Help::Relation(191)));
    assert!(!Help::Relation(0).same_balloon(Help::Relation(256)));
    assert!(Help::Relation(256).same_balloon(Help::Relation(256)));
    assert_eq!(format_relation_full_name("Alex", "Doe"), "Alex Doe");
    assert_eq!(format_relation_full_name("Rex", ""), "Rex");
    assert_eq!(format_relation_full_name("", "Doe"), " Doe");
    assert_eq!(format_relation_full_name("", ""), "");
    assert_eq!(
        texts
            .relation(&rel, &format_relation_full_name("", "Doe"), 3, "Bio")
            .unwrap()
            .body,
        " Doe (Sign3) -- Bio"
    );
}

#[test]
fn the_personality_and_house_balloons_are_distinct_and_toggle_alone() {
    // Each row and each label its own balloon (`[row + 0x19c]`,
    // 0x52e8fd), apart from every other help's.
    let rows: Vec<u32> = (0..5).map(|n| Help::Trait(n).balloon()).collect();
    let labels: Vec<u32> = (0..9).map(|n| Help::House(n).balloon()).collect();
    assert_eq!(rows, [0x2_0000, 0x2_0001, 0x2_0002, 0x2_0003, 0x2_0004]);
    assert_eq!(labels, (0x2_0010..0x2_0019).collect::<Vec<u32>>());
    for other in [
        Help::Sign(1),
        Help::ReportCard,
        Help::Interest(0),
        Help::Relation(0),
        Help::JobSkill(0),
    ] {
        assert!(!rows.contains(&other.balloon()), "{other:?}");
        assert!(!labels.contains(&other.balloon()), "{other:?}");
        assert!(!Help::Trait(0).same_balloon(other), "{other:?}");
        assert!(!Help::House(0).same_balloon(other), "{other:?}");
    }
    // The same row or label toggles; another replaces (0x51bf4b,
    // 0x52e857).
    assert!(Help::Trait(2).same_balloon(Help::Trait(2)));
    assert!(!Help::Trait(2).same_balloon(Help::Trait(3)));
    assert!(Help::House(6).same_balloon(Help::House(6)));
    assert!(!Help::House(6).same_balloon(Help::House(0)));
    assert!(!Help::Trait(0).same_balloon(Help::House(0)));
    assert!((0..5).all(|n| Help::Trait(n).is_valid()));
    assert!(!Help::Trait(5).is_valid());
    assert!((0..9).all(|n| Help::House(n).is_valid()));
    assert!(!Help::House(9).is_valid());
}

#[test]
fn a_personality_balloon_takes_its_band_kind_and_face() {
    // Each table: the title, then seven strings a row: the label, three
    // titles, three bodies (0x51dfb5..0x51e060, 0x520b18).
    let table = |tag: &str| -> Vec<String> {
        let mut out = vec![format!("{tag}title")];
        for row in 0..5 {
            out.push(format!("{tag}{row}label"));
            out.extend((0..3).map(|b| format!("{tag}{row}t{b}")));
            out.extend((0..3).map(|b| format!("{tag}{row}b{b}")));
        }
        out
    };
    let mut texts = Texts::default();
    assert_eq!(texts.personality(0, false, 500, None), None);
    texts.set_traits(&table("h"), &table("p"));
    // 0x5215c2: value / 100, as `idiv` rounds: under 3, 3 to 7, over 7.
    for (value, band) in [
        (-150, 0),
        (0, 0),
        (299, 0),
        (300, 1),
        (799, 1),
        (800, 2),
        (1000, 2),
    ] {
        let t = texts.personality(3, false, value, None).unwrap();
        assert_eq!(t.title, format!("h3t{band}"), "{value}");
        assert_eq!(t.body, format!("h3b{band}"), "{value}");
        assert_eq!(t.pictures, [None, None]);
    }
    // A pet's from the pet table; the face on the left where there is
    // one.
    let pet = texts.personality(4, true, 900, Some(0xBEEF)).unwrap();
    assert_eq!((pet.title.as_str(), pet.body.as_str()), ("p4t2", "p4b2"));
    assert_eq!(pet.pictures, [Some(Picture::Face(0xBEEF)), None]);
    assert_eq!(texts.personality(5, false, 0, None), None);
    // Made per person, never from the static table.
    assert_eq!(texts.get(Help::Trait(0)), None);
    // A short table leaves the missing strings empty; a missing one
    // leaves its kind out.
    let mut short = Texts::default();
    short.set_traits(&["x".into(), "l".into(), "t0".into()], &[]);
    let t = short.personality(0, false, 0, None).unwrap();
    assert_eq!((t.title.as_str(), t.body.as_str()), ("t0", ""));
    assert_eq!(short.personality(0, true, 0, None), None);
}

#[test]
fn a_house_label_takes_its_pair() {
    let table: Vec<String> = (0..17).map(|n| format!("s{n}")).collect();
    let mut texts = Texts::default();
    assert_eq!(texts.get(Help::House(0)), None);
    texts.set_house(&table);
    let t = texts.get(Help::House(3)).unwrap();
    assert_eq!((t.title.as_str(), t.body.as_str()), ("s6", "s7"));
    assert_eq!(t.pictures, [None, None]);
    // The odd string out is a title without a body.
    let last = texts.get(Help::House(8)).unwrap();
    assert_eq!((last.title.as_str(), last.body.as_str()), ("s16", ""));
    assert_eq!(texts.get(Help::House(9)), None);
}

#[test]
fn a_face_is_cropped_to_its_first_45_square() {
    let image = |w: u32, h: u32| sims_formats::bitmap::Image {
        width: w,
        height: h,
        rgba: (0..w * h)
            .flat_map(|n| [(n % w) as u8, (n / w) as u8, 0, 255])
            .collect(),
    };
    let face = crop_face(&image(90, 50));
    assert_eq!((face.width, face.height), (45, 45));
    assert_eq!(face.pixel(44, 44), Some([44, 44, 0, 255]));
    assert_eq!(face.pixel(0, 0), Some([0, 0, 0, 255]));
    let small = crop_face(&image(20, 10));
    assert_eq!((small.width, small.height), (20, 10));
    assert_eq!(small.pixel(19, 9), Some([19, 9, 0, 255]));
}
