//! The job panel's balloons and tables, and the help balloons.

use super::*;

#[test]
fn an_adults_job_skill_labels_open_the_skill_balloons() {
    let mut s = snapshot();
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let mut texts = Texts::default();
    let skill_popups: Vec<String> = (0..12).map(|n| format!("K{n}")).collect();
    texts.set_live(&[], &[], &[], &[], &skill_popups);
    let items = layout([800, 600], &s, &controls);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Work { .. }))
        .expect("the adult job panel")
        .rect;
    // `0x6f4420`: the labels are 62 by 16 from (93, 6), 15 apart.
    assert_eq!(
        press(&items, [panel.x + 93, panel.y + 6 + 30]),
        Some(Command::Help(Help::JobSkill(2)))
    );
    assert_eq!(
        press(&items, [panel.x + 154, panel.y + 6 + 75 + 15]),
        Some(Command::Help(Help::JobSkill(5)))
    );
    assert_eq!(press(&items, [panel.x + 92, panel.y + 6]), None);
    assert_eq!(press(&items, [panel.x + 93, panel.y + 5]), None);
    // The text and pictures are the Superstar skill's.
    assert_eq!(texts.get(Help::JobSkill(2)), texts.get(Help::FameSkill(2)));
    assert_eq!(texts.get(Help::JobSkill(2)).unwrap().title, "K4");
    // Another label replaces the balloon; the same one closes it.
    controls.apply(&Command::Help(Help::JobSkill(2)));
    assert_eq!(controls.help, Some(Help::JobSkill(2)));
    controls.apply(&Command::Help(Help::JobSkill(4)));
    assert_eq!(controls.help, Some(Help::JobSkill(4)));
    let items = layout([800, 600], &s, &controls);
    assert!(items.iter().any(|i| matches!(
        i.kind,
        Kind::Help { help: Help::JobSkill(4), owner } if owner == panel
    )));
    assert!(help_matches_snapshot(
        Help::JobSkill(4),
        &s,
        Some(Panel::Job)
    ));
    assert!(!help_matches_snapshot(
        Help::JobSkill(4),
        &s,
        Some(Panel::Needs)
    ));
    controls.apply(&Command::Help(Help::JobSkill(4)));
    assert_eq!(controls.help, None);
}

#[test]
fn an_adults_job_gadgets_open_balloons_made_for_the_person() {
    let art = Art::clean_room_procedural();
    let mut s = snapshot();
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    s.residents[0].performance = 45;
    s.residents[0].work = Work {
        icon: 9,
        level: Some(crate::household::WorkLevel {
            title: "T".into(),
            salary: 155,
            hours: [9, 17],
            description: "D".into(),
        }),
        friends: 3,
        promotes: true,
    };
    s.family_friends = 1;
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let mut texts = Texts::default();
    let table: Vec<String> = (0..32).map(|n| format!("J{n}")).collect();
    texts.set_live(&[], &[], &[], &[], &table);
    let faces = Faces::default();
    let laid = |controls: &Controls, s: &Snapshot| {
        let mut items = layout([800, 600], s, controls);
        fit(&mut items, &art, &texts, &faces);
        items
    };
    let items = laid(&controls, &s);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Work { .. }))
        .expect("the adult job panel")
        .rect;
    // Stacked down the column from (3, 4), 95 wide, as `draw_work`
    // draws them.
    let rects: Vec<Rect> = JobGadget::ALL
        .map(|gadget| job_gadget_rect(&art, panel, gadget).unwrap())
        .to_vec();
    let [career, salary, rating, friends] = WORK_FONTS.map(|n| art.font(n).unwrap().line_height);
    let cell = work_icon(&art, id::CAREERS, CAREER_ROWS, 0).map_or(22, |(_, r)| r.height);
    let heights = [cell + 2 * career, salary, rating, friends];
    let mut y = panel.y + 4;
    for (rect, height) in rects.iter().zip(heights) {
        assert_eq!(*rect, Rect::new(panel.x + 3, y, 95, height));
        y += height;
    }
    for (gadget, rect) in JobGadget::ALL.into_iter().zip(&rects) {
        assert_eq!(
            press(&items, [rect.x + 1, rect.y + rect.height / 2]),
            Some(Command::Help(Help::JobGadget(gadget))),
            "{gadget:?}"
        );
        assert!(help_matches_snapshot(
            Help::JobGadget(gadget),
            &s,
            Some(Panel::Job)
        ));
    }
    assert_eq!(press(&items, [panel.x + 2, rects[0].y + 1]), None);

    // A press opens the balloon over the job subpanel, made for the
    // person; another gadget replaces it, the same one closes it.
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Performance)));
    let balloon = |items: &[Item]| {
        items.iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
    };
    let open = balloon(&laid(&controls, &s)).expect("the performance balloon");
    assert_eq!(open.title, "J16");
    assert_eq!(open.lines.concat(), "J25");
    let expected = balloon::lay_out(
        &art,
        &texts
            .job(JobGadget::Performance, &s.residents[0].work, 45)
            .unwrap(),
        panel,
    );
    assert_eq!(open, expected, "owned by the job subpanel");
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Career)));
    let career = balloon(&laid(&controls, &s)).expect("the career balloon");
    assert_eq!(career.title, "T");
    assert!(career.pictures[0].is_some());
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Career)));
    assert_eq!(controls.help, None);

    // The friends gadget shows, and takes presses, only while the
    // family has fewer than the next level needs.
    s.family_friends = 3;
    let items = laid(&controls, &s);
    assert!(!items.iter().any(|i| matches!(
        i.kind,
        Kind::JobGadget {
            gadget: JobGadget::Friends,
            ..
        }
    )));
    assert_eq!(press(&items, [rects[3].x + 1, rects[3].y + 1]), None);
    // Once the friends gadget hides (`0x531050`), new presses are rejected
    // (`help_matches_snapshot`), while an already-open friends balloon
    // stays visible (`help_stays_open`, `cTSWinBalloon` is not dismissed).
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Friends)));
    assert!(balloon(&laid(&controls, &s)).is_some());
    assert!(help_stays_open(
        Help::JobGadget(JobGadget::Friends),
        &s,
        Some(Panel::Job)
    ));
    assert!(!help_matches_snapshot(
        Help::JobGadget(JobGadget::Friends),
        &s,
        Some(Panel::Job)
    ));
    s.family_friends = 2;
    assert!(help_matches_snapshot(
        Help::JobGadget(JobGadget::Friends),
        &s,
        Some(Panel::Job)
    ));
    s.family_friends = 3;
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Friends)));
    assert!(!help_matches_snapshot(
        Help::JobGadget(JobGadget::Friends),
        &s,
        Some(Panel::Job)
    ));
    // Not on another panel; for a child, new presses are rejected while an
    // already-open job gadget balloon stays open on the Job tab.
    assert!(!help_matches_snapshot(
        Help::JobGadget(JobGadget::Salary),
        &s,
        Some(Panel::Needs)
    ));
    assert!(!help_stays_open(
        Help::JobGadget(JobGadget::Salary),
        &s,
        Some(Panel::Needs)
    ));
    s.residents[0].child = true;
    s.residents[0].school_age = true;
    assert!(!help_matches_snapshot(
        Help::JobGadget(JobGadget::Salary),
        &s,
        Some(Panel::Job)
    ));
    assert!(help_stays_open(
        Help::JobGadget(JobGadget::Salary),
        &s,
        Some(Panel::Job)
    ));
    assert!(
        !laid(&controls, &s)
            .iter()
            .any(|i| matches!(i.kind, Kind::JobGadget { .. }))
    );
}

#[test]
fn the_job_gadgets_take_the_overlap_and_their_balloons_keep_the_job_at_the_press() {
    let art = Art::clean_room_procedural();
    let mut s = snapshot();
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    s.residents[0].performance = 45;
    s.residents[0].work = Work {
        icon: 9,
        level: Some(crate::household::WorkLevel {
            title: "T".into(),
            salary: 155,
            hours: [9, 17],
            description: "D".into(),
        }),
        friends: 3,
        promotes: true,
    };
    s.family_friends = 1;
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let mut texts = Texts::default();
    let table: Vec<String> = (0..32).map(|n| format!("J{n}")).collect();
    texts.set_live(&[], &[], &[], &[], &table);
    let faces = Faces::default();
    let laid = |controls: &Controls, s: &Snapshot, press: Option<&JobHelpPress>| {
        let mut items = layout([800, 600], s, controls);
        if let Some(press) = press {
            press.pin(&mut items);
        }
        fit(&mut items, &art, &texts, &faces);
        items
    };
    let balloon = |items: &[Item]| {
        items.iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
    };

    // The first skill label (x 93 to 154) and the career gadget (x 3
    // to 97) overlap at x 93 to 97: the gadget, added later, is in
    // front (`0x5dc33c`, `0x5dccee`).
    let items = laid(&controls, &s, None);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Work { .. }))
        .expect("the adult job panel")
        .rect;
    let career = job_gadget_rect(&art, panel, JobGadget::Career).unwrap();
    let [lx, ly, lw, _] = JOB_SKILL_BUTTON;
    let y = panel.y + ly + 2;
    assert!(career.contains(panel.x + lx, y) && career.contains(panel.x + 97, y));
    for x in lx..=97 {
        assert_eq!(
            press(&items, [panel.x + x, y]),
            Some(Command::Help(Help::JobGadget(JobGadget::Career))),
            "x {x}"
        );
    }
    for x in [98, lx + lw - 1] {
        assert_eq!(
            press(&items, [panel.x + x, y]),
            Some(Command::Help(Help::JobSkill(0))),
            "x {x}"
        );
    }

    // A performance balloon taken at the press keeps its band after
    // the person's performance falls; laid out live it would not.
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Performance)));
    let press_now = JobHelpPress::take(controls.help, &s).expect("a job balloon");
    let before = balloon(&laid(&controls, &s, Some(&press_now))).unwrap();
    assert_eq!(before.lines.concat(), "J25");
    s.residents[0].performance = -45;
    s.residents[0].work.level.as_mut().unwrap().title = "U".into();
    assert_eq!(
        balloon(&laid(&controls, &s, Some(&press_now))).unwrap(),
        before
    );
    assert_ne!(balloon(&laid(&controls, &s, None)).unwrap(), before);

    // It pins only the gadget it was taken for: the career balloon
    // pressed now reads the job as it stands now.
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Career)));
    let pinned_career = balloon(&laid(&controls, &s, Some(&press_now))).unwrap();
    assert_eq!(pinned_career.title, "U");
    let press_career = JobHelpPress::take(controls.help, &s).unwrap();
    s.residents[0].work.level.as_mut().unwrap().title = "V".into();
    assert_eq!(
        balloon(&laid(&controls, &s, Some(&press_career))).unwrap(),
        pinned_career
    );

    // A press that closes the balloon, or opens another kind, takes
    // nothing.
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Career)));
    assert_eq!(JobHelpPress::take(controls.help, &s), None);
    controls.apply(&Command::Help(Help::JobSkill(2)));
    assert_eq!(JobHelpPress::take(controls.help, &s), None);
    // An open friends balloon stays open with its press-time text even
    // after its gadget hides (`0x531050` never calls `0x50fb7f`) and even
    // after switching to a child (`0x51cb81..0x51ccfc` hides the adult
    // subpanel without dismissing `cTSWinBalloon`).
    controls.apply(&Command::Help(Help::JobGadget(JobGadget::Friends)));
    let press_friends = JobHelpPress::take(controls.help, &s).unwrap();
    let expected_friends = balloon(&laid(&controls, &s, Some(&press_friends))).unwrap();
    s.family_friends = 3;
    assert_eq!(
        balloon(&laid(&controls, &s, Some(&press_friends))),
        Some(expected_friends.clone())
    );
    s.residents[0].child = true;
    s.residents[0].school_age = true;
    assert_eq!(
        balloon(&laid(&controls, &s, Some(&press_friends))),
        Some(expected_friends)
    );
}

#[test]
fn the_job_panel_takes_its_tables_by_language() {
    let column = |x: i32, y: i32, pitch: i32| -> [[i32; 2]; 6] {
        std::array::from_fn(|n| [x, y + pitch * n as i32])
    };
    // A western language keeps the tables as they start, which the
    // panel is laid out with.
    let western = JobLayout::WESTERN;
    assert_eq!(western.skill_labels, column(93, 6, 15));
    assert_eq!(western.skill_bars, column(157, 7, 15));
    assert_eq!(
        western.gadgets,
        [
            [3, 4, 95, 45],
            [3, 45, 95, 15],
            [3, 65, 95, 15],
            [3, 85, 95, 15]
        ]
    );
    assert_eq!(
        [JOB_SKILL_BUTTON[0], JOB_SKILL_BUTTON[1]],
        western.skill_labels[0]
    );
    assert_eq!(SKILL_BAR, western.skill_bars[0]);
    assert_eq!(
        SKILL_PITCH,
        western.skill_labels[1][1] - western.skill_labels[0][1]
    );
    assert_eq!(
        SKILL_PITCH,
        western.skill_bars[1][1] - western.skill_bars[0][1]
    );
    assert_eq!(WORK_LEFT, [western.gadgets[0][0], western.gadgets[0][1]]);
    assert_eq!((WORK_WIDTH, TITLE_BOTTOM), (95, 45));
    let mut s = snapshot();
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Work { .. }))
        .expect("the adult job panel")
        .rect;
    let labels: Vec<[i32; 2]> = items
        .iter()
        .filter(|i| matches!(i.command, Some(Command::Help(Help::JobSkill(_)))))
        .map(|i| [i.rect.x - panel.x, i.rect.y - panel.y])
        .collect();
    assert_eq!(labels, western.skill_labels);

    // `0x4cfde1`: five languages take the taller tables.
    let tall: Vec<u8> = (0..=u8::MAX).filter(|&l| JobLayout::is_tall(l)).collect();
    assert_eq!(tall, [0x0F, 0x11, 0x12, 0x13, 0x14]);
    for language in (0..=u8::MAX).filter(|&l| !JobLayout::is_tall(l)) {
        assert_eq!(JobLayout::for_language(language), western, "{language:#x}");
    }
    // The skill labels' tables (`0x6f4330`, `0x6f4360`, `0x6f43c0`,
    // `0x6f4390`, and `0x6f43f0` for the rest); one table of bars
    // (`0x6f42d0`) and of sizes (`0x6f41f0`); the gadgets' origins
    // from `0x6f4230` for `0x13`, else `0x6f4250`.
    for (language, label, first) in [
        (0x0F, [93, 20], 25),
        (0x11, [93, 15], 25),
        (0x12, [93, 17], 25),
        (0x13, [91, 15], 15),
        (0x14, [93, 21], 25),
    ] {
        let tables = JobLayout::for_language(language);
        assert_eq!(
            tables.skill_labels,
            column(label[0], label[1], 20),
            "{language:#x}"
        );
        assert_eq!(tables.skill_bars, column(157, 19, 20), "{language:#x}");
        assert_eq!(
            tables.gadgets,
            [
                [10, first, 95, 100],
                [10, 65, 95, 20],
                [10, 95, 95, 20],
                [10, 115, 95, 20],
            ],
            "{language:#x}"
        );
    }
}

#[test]
fn report_card_superstar_and_subpanel_help_balloons_match_disassembly() {
    use crate::balloon::{Picture, Text};
    let mut s = snapshot();
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let mut art = Art::default();
    let font = crate::font::tests::font();
    for size in [7, 8, 9, 10, 11, 18] {
        art.insert_font(size, font.clone());
    }
    let solid = |w: u32, h: u32, rgb: [u8; 3]| Image {
        width: w,
        height: h,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((w * h) as usize),
    };
    art.insert(id::SKILL_EMPTY, solid(40, 10, [10, 10, 10]));
    art.insert(id::SKILL_FULL, solid(40, 10, [20, 20, 20]));
    art.insert(id::FAME_BAR_EMPTY, solid(80, 16, [30, 30, 30]));
    art.insert(id::FAME_BAR_FULL, solid(80, 16, [250, 200, 0]));
    art.insert(id::FAME_FRIENDS, solid(88, 20, [0, 180, 250]));
    art.insert(id::SOCIAL_POPUP, solid(40, 40, [90, 140, 210]));
    art.insert(id::JOB_POPUP, solid(84, 22 * 63, [120, 90, 180]));

    let mut texts = Texts::default();
    let needs: Vec<String> = (0..17).map(|n| format!("A{n}")).collect();
    let pet_needs: Vec<String> = (0..17).map(|n| format!("P{n}")).collect();
    let pet_skills: Vec<String> = (0..8).map(|n| format!("S{n}")).collect();
    let report: Vec<String> = vec!["Report Card".into(), "Grades".into(), "A".into()];
    let skill_popups: Vec<String> = (0..12).map(|n| format!("K{n}")).collect();
    let fame_strs: Vec<String> = (0..39).map(|n| format!("F{n}")).collect();
    texts.set_live(&needs, &pet_needs, &pet_skills, &report, &skill_popups);
    texts.set_fame(&fame_strs);

    // 1. Child Report Card: layout -> fit -> press grade button -> balloon with row 11 icon.
    s.residents[0].school_age = true;
    s.residents[0].child = true;
    s.residents[0].school_grade = "A+".into();
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    let btn = items
        .iter()
        .find(|i| matches!(i.kind, Kind::ReportCardButton { .. }))
        .expect("grade button");
    assert_eq!(btn.command, Some(Command::Help(Help::ReportCard)));
    assert_eq!(
        press(&items, [btn.rect.x + 10, btn.rect.y + 1]),
        Some(Command::Help(Help::ReportCard))
    );
    controls.apply(&Command::Help(Help::ReportCard));
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    let balloon = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("Report Card balloon");
    assert_eq!(balloon.title, "Grades");
    assert_eq!(balloon.text_left, 168);
    assert_eq!(
        balloon.pictures[0],
        Some(Picture::Row {
            id: id::JOB_POPUP,
            rows: 22,
            row: 11,
        })
    );
    // Pressing again closes it.
    controls.apply(&Command::Help(Help::ReportCard));
    assert_eq!(controls.help, None);

    // 2. Superstar / Fame routing (`0x4cfe2c`): requires superstar pack +
    //    fame_score > 0 + !has_career, and loses to school_age and pet_kind.
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    s.residents[0].fame_score = 40;
    s.residents[0].fame_level = 3; // 1.5 stars -> 24 px of 80 px bar
    s.residents[0].fame_title = "Name Dropper".into();
    s.residents[0].fame_friends_text = "1.5 (Need 2)".into();
    s.residents[0].skills = [0, 0, 100, 0, 0, 200];
    s.residents[0].fame_needs = [0, 0, 3, 2, 0, 3];
    s.superstar = false;
    assert!(
        layout([800, 600], &s, &controls)
            .iter()
            .any(|i| matches!(i.kind, Kind::Work { .. })),
        "without Superstar pack, stays on Adult Job"
    );
    s.superstar = true;
    s.residents[0].has_career = true;
    assert!(
        layout([800, 600], &s, &controls)
            .iter()
            .any(|i| matches!(i.kind, Kind::Work { .. })),
        "with an active regular career, stays on Adult Job"
    );
    s.residents[0].has_career = false;
    let fame_items = layout([800, 600], &s, &controls);
    assert!(
        fame_items
            .iter()
            .any(|i| matches!(i.kind, Kind::Fame { .. }))
    );
    let panel = fame_items
        .iter()
        .find(|i| matches!(i.kind, Kind::Fame { .. }))
        .unwrap()
        .rect;
    // Clicking skill 2 (Charisma), fame level title, and friends starpower.
    assert_eq!(
        press(&fame_items, [panel.x + 150, panel.y + 6 + 30 + 4]),
        Some(Command::Help(Help::FameSkill(2)))
    );
    assert_eq!(
        press(&fame_items, [panel.x + 10, panel.y + 50]),
        Some(Command::Help(Help::FameLevel(3)))
    );
    assert_eq!(
        press(&fame_items, [panel.x + 10, panel.y + 80]),
        Some(Command::Help(Help::FameFriends))
    );
    // Switching directly between FameSkill(2) and FameFriends replaces the
    // balloon; clicking FameFriends again closes it.
    controls.apply(&Command::Help(Help::FameSkill(2)));
    assert_eq!(controls.help, Some(Help::FameSkill(2)));
    controls.apply(&Command::Help(Help::FameFriends));
    assert_eq!(controls.help, Some(Help::FameFriends));
    controls.apply(&Command::Help(Help::FameFriends));
    assert_eq!(controls.help, None);

    // Draw Superstar panel: verify 24px fame star fill at (3, 30), skill
    // target mark for Charisma (row 2, need = 3 -> mark at 210 + 12 - 1 = 221),
    // and 4-cell Fame friends smiley hover cell 2 (`0x52c369`, `0x5e3be6`).
    let mut art_with_smiley = art.clone();
    let mut smiley_rgba = Vec::with_capacity(88 * 20 * 4);
    for _y in 0..20u32 {
        for x in 0..88u32 {
            let px: [u8; 4] = match x / 22 {
                0 => [10, 20, 30, 255],
                1 => [40, 50, 60, 255],
                2 => [200, 100, 50, 255],
                _ => [80, 80, 80, 255],
            };
            smiley_rgba.extend_from_slice(&px);
        }
    }
    art_with_smiley.insert(
        id::FAME_FRIENDS,
        Image {
            width: 88,
            height: 20,
            rgba: smiley_rgba,
        },
    );
    let mut fame_frame = Frame::new(280, 100, [0; 3]);
    draw_fame(
        &mut fame_frame,
        &art_with_smiley,
        Rect::new(0, 0, 280, 100),
        None,
        3,
        "A",
        &[0, 0, 100, 0, 0, 200],
        &[0, 0, 3, 2, 0, 3],
        "A",
    );
    assert_eq!(fame_frame.pixel(3 + 23, 30), Some([250, 200, 0]));
    assert_eq!(fame_frame.pixel(3 + 24, 30), Some([30, 30, 30]));
    assert_eq!(fame_frame.pixel(221, 7 + 30), Some(LABEL));
    assert_eq!(fame_frame.pixel(210 - 16, 7 + 30 + 9), Some(LABEL));
    assert_eq!(fame_frame.pixel(5, 77), Some([10, 20, 30]));
    // Hovering the friends button selects cell 2.
    let mut fame_hover = Frame::new(280, 100, [0; 3]);
    draw_fame(
        &mut fame_hover,
        &art_with_smiley,
        Rect::new(0, 0, 280, 100),
        Some([10, 80]),
        3,
        "A",
        &[0, 0, 100, 0, 0, 200],
        &[0, 0, 3, 2, 0, 3],
        "A",
    );
    assert_eq!(fame_hover.pixel(5, 77), Some([200, 100, 50]));

    // 3. Needs & Pet Needs click hitboxes (`100x20` at 19px stride) and
    //    balloon owner matching + outside-live-panel dismissal.
    controls.panel = Some(Panel::Needs);
    let need_items = layout([800, 600], &s, &controls);
    let need_panel = need_items
        .iter()
        .find(|i| matches!(i.kind, Kind::Needs { pet: false }))
        .unwrap()
        .rect;
    // Index 0 (Hunger, col 0 row 0), index 5 (Social, col 1 row 2), and
    // bottom-row scanline y=97 (`21 + 19*3 + 19 = 97`, `0x513330`).
    assert_eq!(
        press(&need_items, [need_panel.x + 25, need_panel.y + 30]),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 0,
        }))
    );
    assert_eq!(
        press(
            &need_items,
            [need_panel.x + 125, need_panel.y + 21 + 38 + 5]
        ),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 5,
        }))
    );
    assert_eq!(
        press(&need_items, [need_panel.x + 125, need_panel.y + 97]),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 7,
        }))
    );
    assert!(in_subpanel(
        &need_items,
        [need_panel.x + 10, need_panel.y + 10]
    ));
    assert!(!in_subpanel(&need_items, [10, 550]));
    assert!(!in_subpanel(
        &need_items,
        [need_panel.x + 10, need_panel.y - 1]
    ));
    assert!(!in_subpanel(
        &need_items,
        [need_panel.x - 10, need_panel.y + 10]
    ));
    // At 1024x768 (`0x518f40..0x518f48`, `0x51f258..0x51f260`), the western
    // subpanel stays anchored at x=520 (strip + 300, `0x517e3d`) and extends its right edge by 224px.
    let need_1024 = layout([1024, 768], &s, &controls);
    let panel_1024 = need_1024
        .iter()
        .find(|i| matches!(i.kind, Kind::Needs { pet: false }))
        .unwrap()
        .rect;
    assert_eq!(panel_1024, Rect::new(520, 668, 504, 100));
    assert!(in_subpanel(&need_1024, [650, 700]));
    // Report Card grade button spans the full 504px subpanel at 1024px (`0x532c08`).
    let mut rc_snap = s.clone();
    rc_snap.residents[0].school_age = true;
    rc_snap.residents[0].child = true;
    let rc_controls = Controls {
        expanded: true,
        panel: Some(Panel::Job),
        ..Controls::default()
    };
    let mut rc_1024 = layout([1024, 768], &rc_snap, &rc_controls);
    fit(&mut rc_1024, &art, &texts, &Faces::default());
    let rc_btn_1024 = rc_1024
        .iter()
        .find(|i| matches!(i.kind, Kind::ReportCardButton { .. }))
        .unwrap()
        .rect;
    assert_eq!((rc_btn_1024.x, rc_btn_1024.width), (520, 504));
    controls.help = Some(Help::Need {
        pet: false,
        index: 0,
    });
    controls.apply(&Command::SetSpeed(Speed::Fast));
    assert_eq!(controls.help, None);
    assert!(help_matches_snapshot(
        Help::Need {
            pet: false,
            index: 5,
        },
        &s,
        Some(Panel::Needs)
    ));
    assert!(!help_matches_snapshot(
        Help::Need {
            pet: true,
            index: 5,
        },
        &s,
        Some(Panel::Needs)
    ));

    // Unused import check prevention for Text.
    let _ = Text::default();
}

/// A help balloon takes no press, release or move of its own
/// (`cWinHelpBalloon` keeps the base window's `+0xe4` `0x5dd85f`, `+0xe8`
/// `0x5dd89e` and `+0xfc` `0x5dd948`, which hand them to the lot view, its
/// parent). Where the panel lies under it, the
/// press is the panel's (the lot view lists the control panel ahead of the
/// balloons). A right press on a portrait asks to toggle the follow
/// (`0x5e4bd6` -> `0x1b` -> `0x51c4c3`); on any other part of the panel it
/// is taken and does nothing (`0x525be1`).
#[test]
fn a_balloon_takes_no_press_and_the_panel_takes_right_presses() {
    let art = Art::default();
    let back = Rect::new(0, 450, 800, 150);
    let portrait = Rect::new(10, 500, 40, 40);
    let button = Rect::new(700, 500, 30, 30);
    let owner = Rect::new(400, 500, 400, 100);
    let laid = crate::balloon::lay_out(&art, &crate::balloon::Text::default(), owner);
    let balloon = laid.rect;
    let items = vec![
        Item {
            rect: back,
            kind: Kind::Image(1),
            command: None,
        },
        Item {
            rect: portrait,
            kind: Kind::Portrait {
                guid: 7,
                selected: false,
                badge: crate::household::PortraitBadge::None,
            },
            command: Some(Command::Select { sim: 21 }),
        },
        Item {
            rect: button,
            kind: Kind::Button {
                id: 1,
                cells: 4,
                selected: false,
            },
            command: Some(Command::TogglePanel),
        },
        Item {
            rect: balloon,
            kind: Kind::Balloon(laid),
            command: None,
        },
    ];
    // The balloon sits on the panel's top edge and reaches above it.
    assert!(balloon.y < back.y && balloon.y + balloon.height > back.y);
    let above = [balloon.x + 5, balloon.y + 1];
    let over_panel = [balloon.x + 5, back.y + 1];
    assert!(on_balloon(&items, above) && on_balloon(&items, over_panel));
    // Above the panel the balloon is over the lot: a press, a release or
    // a move of the pointer there is the lot's.
    assert!(!covers(&items, above));
    assert_eq!(press(&items, above), None);
    assert_eq!(right_press(&items, above), None);
    // Over the panel, the panel takes both presses.
    assert!(covers(&items, over_panel));
    assert_eq!(press(&items, over_panel), None);
    assert_eq!(
        right_press(&items, over_panel),
        Some(Command::Refused { error: false })
    );
    // A balloon drawn over a button does not hide it from a press.
    let mut stacked = items.clone();
    stacked.last_mut().expect("the balloon").rect = button;
    let on_button = [button.x + 1, button.y + 1];
    assert_eq!(press(&stacked, on_button), Some(Command::TogglePanel));
    // Nor from the pointer: the button under it is the one hovered, and
    // the balloon over the lot is not the panel's to hover.
    assert_eq!(hovered(&stacked, Some(on_button)), Some(2));
    assert_eq!(hovered(&items, Some(above)), None);
    // A right press on a portrait toggles the follow; on a button it is
    // taken and does nothing; off the panel it is the host's.
    assert_eq!(
        right_press(&items, [portrait.x + 1, portrait.y + 1]),
        Some(Command::ToggleFollow { sim: 21 })
    );
    assert_eq!(
        right_press(&items, on_button),
        Some(Command::Refused { error: false })
    );
    assert_eq!(right_press(&items, [5, 5]), None);
    assert!(!covers(&items, [5, 5]));
}

/// The clean-room art with the hanging font for the personality labels,
/// a font with every printable ASCII glyph 3 by 4 for the house labels,
/// and an empty bar 40 by 8.
fn label_art() -> Art {
    let mut art = Art::clean_room_procedural();
    art.insert_font(TRAIT_FONT, crate::font::tests::hanging_font());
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
    art.insert_font(
        HOUSE_FONT,
        Font::new(sims_formats::ffn::Font {
            flags: 0,
            glyphs,
            width: 3,
            height: 4,
            coverage: vec![15; 12],
        }),
    );
    art.insert(id::TRAIT_EMPTY, solid(40, 8, [1, 1, 1]));
    art
}

#[test]
fn a_personality_rows_label_opens_its_balloon_with_the_face() {
    let art = label_art();
    let mut s = snapshot();
    s.residents[0].personality = [250, 900, 500, 0, 1000];
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        ..Controls::default()
    };
    let table: Vec<String> = std::iter::once("T".to_owned())
        .chain((0..5).flat_map(|row| {
            std::iter::once(format!("L{row}"))
                .chain((0..3).map(move |b| format!("t{row}{b}")))
                .chain((0..3).map(move |b| format!("b{row}{b}")))
        }))
        .collect();
    let mut texts = Texts::default();
    texts.set_traits(&table, &[]);
    let mut faces = Faces::default();
    faces.insert(s.residents[0].guid, solid(90, 50, [7, 8, 9]));

    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &faces);
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Personality { .. }))
        .unwrap()
        .rect;
    // Each label's hit test is its row's text box (0x521491).
    let rows = trait_rows(&art, panel, US_ENGLISH).unwrap();
    for (n, row) in rows.iter().enumerate() {
        let label = items
            .iter()
            .find(|i| matches!(i.kind, Kind::TraitLabel { index, .. } if usize::from(index) == n))
            .unwrap();
        assert_eq!(label.rect, row.label, "{n}");
        assert_eq!(
            press(&items, [row.label.x, row.label.y]),
            Some(Command::Help(Help::Trait(n as u8)))
        );
    }
    // Left of the box (the bar's gap is the row's too, but the hit test
    // is the label's box; 0x521491) and on the bar, the panel.
    let bar = rows[1].bar;
    assert_ne!(
        press(&items, [bar[0] + 5, bar[1] + 2]),
        Some(Command::Help(Help::Trait(1)))
    );
    assert_ne!(
        press(&items, [rows[1].label.x - 1, rows[1].label.y]),
        Some(Command::Help(Help::Trait(1)))
    );

    // Pressed, its balloon opens over the subpanel: 900 is row 1's top
    // band, with the face cropped on the left.
    controls.apply(&Command::Help(Help::Trait(1)));
    assert!(help_matches_snapshot(
        Help::Trait(1),
        &s,
        Some(Panel::Personality)
    ));
    assert!(!help_matches_snapshot(Help::Trait(1), &s, Some(Panel::Job)));
    let mut items = layout([800, 600], &s, &controls);
    assert!(items.iter().any(|i| i.kind
        == Kind::TraitHelp {
            index: 1,
            value: 900,
            pet: false,
            guid: s.residents[0].guid,
            owner: panel,
        }));
    fit(&mut items, &art, &texts, &faces);
    let laid = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("the row's balloon");
    assert_eq!(laid.title, "t12");
    assert_eq!(
        laid.pictures[0],
        Some(crate::balloon::Picture::Face(s.residents[0].guid))
    );
    // The picture is the portrait atlas's first cell, the template around
    // the face (0x4e92a8 hands back the atlas; 0x52171d shows its
    // (0, 0, 45, 45)), not the bare face.
    let face = laid.face.as_ref().expect("the face");
    assert_eq!((face.width, face.height), (45, 45));
    assert_eq!(
        Some(face),
        faces.portrait(&art, s.residents[0].guid, 0).as_ref()
    );
    assert_ne!(
        face.pixel(0, 0),
        Some([7, 8, 9, 255]),
        "the template's corner"
    );
    // Without the template there is no atlas, and no picture (0x4e9360).
    let mut bare = art.clone();
    assert!(bare.remove(crate::hud::id::TEMPLATE).is_some());
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &bare, &texts, &faces);
    let laid = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .unwrap();
    assert_eq!((laid.pictures[0], laid.face.is_none()), (None, true));
    // Without the face the slot stays empty (0x4e92a8 fails).
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    let laid = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .unwrap();
    assert_eq!((laid.pictures[0], laid.face.is_none()), (None, true));
    // The same label closes it; another replaces it.
    controls.apply(&Command::Help(Help::Trait(3)));
    assert_eq!(controls.help, Some(Help::Trait(3)));
    controls.apply(&Command::Help(Help::Trait(3)));
    assert_eq!(controls.help, None);
}

#[test]
fn a_tall_languages_personality_labels_stay_on_the_100_high_strip() {
    // The port's live strip is 100 high in every language, so a tall
    // language's rows keep the western tables there (`tall_panel`): every
    // label is hit where it is drawn, and on the screen.
    let art = label_art();
    let s = snapshot();
    for language in [0x0F, 0x12, 0x13] {
        let controls = Controls {
            expanded: true,
            panel: Some(Panel::Personality),
            language,
            ..Controls::default()
        };
        let mut items = layout([800, 600], &s, &controls);
        fit(&mut items, &art, &Texts::default(), &Faces::default());
        let panel = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Personality { .. }))
            .unwrap()
            .rect;
        assert_eq!(panel.height, 100);
        let rows = trait_rows(&art, panel, language).unwrap();
        assert_eq!(rows, trait_rows(&art, panel, US_ENGLISH).unwrap());
        let labels: Vec<Rect> = items
            .iter()
            .filter(|i| matches!(i.kind, Kind::TraitLabel { .. }))
            .map(|i| i.rect)
            .collect();
        assert_eq!(labels, rows.map(|r| r.label), "{language:#x}");
        for label in labels {
            assert!(label.y + label.height <= 600, "{language:#x} {label:?}");
        }
    }
}

#[test]
fn a_label_whose_balloon_has_no_text_is_not_pressed() {
    // Without the install's tables `fit` lays no balloon out; the label
    // then shows no balloon, and is not drawn pressed either.
    let art = label_art();
    let s = snapshot();
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        help: Some(Help::Trait(1)),
        ..Controls::default()
    };
    let draw = |texts: &Texts| {
        let mut items = layout([800, 600], &s, &controls);
        fit(&mut items, &art, texts, &Faces::default());
        let shown = items.iter().any(|i| matches!(i.kind, Kind::Balloon(_)));
        let mut frame = Frame::new(800, 600, [0; 3]);
        crate::hud::draw(&mut frame, &art, &Faces::default(), &items, &controls);
        // Row 1's label box, without the balloon's pixels: the balloon
        // goes over the subpanel, so look only at the label's ink.
        let panel = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Personality { .. }))
            .unwrap()
            .rect;
        let label = trait_rows(&art, panel, US_ENGLISH).unwrap()[1].label;
        let cyan = (label.y - 3..label.y + label.height).any(|y| {
            (label.x..label.x + label.width)
                .any(|x| frame.pixel(x, y) == Some(crate::dialog::BUTTON_SELECTED))
        });
        (shown, cyan)
    };
    assert_eq!(draw(&Texts::default()), (false, false));
    let mut texts = Texts::default();
    let table: Vec<String> = (0..36).map(|n| format!("s{n}")).collect();
    texts.set_traits(&table, &[]);
    let (shown, _) = draw(&texts);
    assert!(shown);
    // With the balloon laid out the label is pressed; the host may draw
    // the items without the balloon while it fades in, and the label
    // stays pressed.
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    items.retain(|i| !matches!(i.kind, Kind::Balloon(_)));
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Personality { .. }))
        .unwrap()
        .rect;
    let label = trait_rows(&art, panel, US_ENGLISH).unwrap()[1].label;
    let mut frame = Frame::new(800, 600, [0; 3]);
    crate::hud::draw(&mut frame, &art, &Faces::default(), &items, &controls);
    assert!((label.y - 3..label.y + label.height).any(|y| {
        (label.x..label.x + label.width)
            .any(|x| frame.pixel(x, y) == Some(crate::dialog::BUTTON_SELECTED))
    }));
}

#[test]
fn a_house_label_opens_its_pair_over_the_house_panel() {
    let art = label_art();
    let s = snapshot();
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::House),
        ..Controls::default()
    };
    let mut texts = Texts::default();
    texts.set_house(&(0..18).map(|n| format!("h{n}")).collect::<Vec<_>>());
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    let panel = items
        .iter()
        .find(|i| matches!(i.kind, Kind::House { .. }))
        .unwrap()
        .rect;
    let boxes = house_labels(&art, panel).unwrap();
    for (n, rect) in boxes.iter().enumerate() {
        assert!(rect.width > 0 && rect.height > 0, "{n} {rect:?}");
        assert_eq!(
            press(&items, [rect.x, rect.y]),
            Some(Command::Help(Help::House(n as u8))),
            "{n}"
        );
    }
    // The facts' boxes are 80 by 16 at the panel's left (0x52df06..).
    assert_eq!(boxes[5], Rect::new(panel.x, panel.y + 18, 80, 16));
    assert_eq!(boxes[8], Rect::new(panel.x, panel.y + 78, 80, 16));

    controls.apply(&Command::Help(Help::House(6)));
    let mut items = layout([800, 600], &s, &controls);
    assert!(items.iter().any(|i| i.kind
        == Kind::Help {
            help: Help::House(6),
            owner: panel,
        }));
    fit(&mut items, &art, &texts, &Faces::default());
    let laid = items
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b),
            _ => None,
        })
        .expect("the label's balloon");
    assert_eq!(laid.title, "h12");
    // Only over a residential lot's open house panel.
    assert!(help_matches_snapshot(
        Help::House(6),
        &s,
        Some(Panel::House)
    ));
    assert!(!help_matches_snapshot(
        Help::House(6),
        &s,
        Some(Panel::Personality)
    ));
    let mut community = s.clone();
    community.residential = false;
    assert!(!help_matches_snapshot(
        Help::House(6),
        &community,
        Some(Panel::House)
    ));
    // The panel shows the lot, so its labels take a press, and an open
    // balloon stays, while someone outside the family is selected.
    let mut visitor = s.clone();
    visitor.selected = None;
    visitor.selected_guid = None;
    assert!(visitor.selected_resident().is_none());
    assert!(help_matches_snapshot(
        Help::House(5),
        &visitor,
        Some(Panel::House)
    ));
    assert!(help_stays_open(
        Help::House(5),
        &visitor,
        Some(Panel::House)
    ));
}

#[test]
fn the_job_panel_is_laid_out_in_the_controls_language() {
    // `Controls::language` picks the job panel's tables (0x52f4c5,
    // 0x4cfde1): the skill labels, the gadgets' column and the title. The
    // tall tables go with the tall strip's 150-high subpanels; in the
    // port's 100-high one every language keeps the western tables
    // (`job_layout`), so nothing goes below the screen.
    let tall = Rect::new(0, 0, 280, 150);
    let short = Rect::new(0, 0, 280, 100);
    for language in 0..=u8::MAX {
        assert_eq!(
            job_layout(short, language),
            JobLayout::WESTERN,
            "{language:#x}"
        );
        assert_eq!(job_title(short, language), [35, 3], "{language:#x}");
        assert_eq!(
            job_layout(tall, language),
            JobLayout::for_language(language),
            "{language:#x}"
        );
        let title = if JobLayout::is_tall(language) {
            [13, 8]
        } else {
            [35, 3]
        };
        assert_eq!(job_title(tall, language), title, "{language:#x}");
        assert_eq!(
            tall_panel(tall, language),
            JobLayout::is_tall(language),
            "{language:#x}"
        );
        assert!(!tall_panel(short, language), "{language:#x}");
    }
    let art = Art::clean_room_procedural();
    let mut s = snapshot();
    s.residents[0].school_age = false;
    s.residents[0].child = false;
    // A job whose next level needs more family friends: all four
    // gadgets.
    s.residents[0].work = Work {
        icon: 9,
        level: Some(crate::household::WorkLevel {
            title: "T".into(),
            salary: 155,
            hours: [9, 17],
            description: "D".into(),
        }),
        friends: 3,
        promotes: true,
    };
    s.family_friends = 1;
    for (language, title) in [
        (US_ENGLISH, [35, 3]),
        (0x02, [35, 3]),
        (0x12, [35, 3]),
        (0x13, [35, 3]),
    ] {
        let controls = Controls {
            expanded: true,
            panel: Some(Panel::Job),
            language,
            ..Controls::default()
        };
        let tables = JobLayout::WESTERN;
        let mut items = layout([800, 600], &s, &controls);
        fit(&mut items, &art, &Texts::default(), &Faces::default());
        let panel = items
            .iter()
            .find(|i| matches!(i.kind, Kind::Work { .. }))
            .expect("the adult job panel")
            .rect;
        let labels: Vec<Rect> = items
            .iter()
            .filter(|i| matches!(i.command, Some(Command::Help(Help::JobSkill(_)))))
            .map(|i| i.rect)
            .collect();
        let expected: Vec<Rect> = (0..6)
            .map(|n| {
                let [x, y] = tables.skill_labels[n];
                Rect::new(panel.x + x, panel.y + y, 62, 16)
            })
            .collect();
        assert_eq!(labels, expected, "{language:#x}");
        let job_title = items
            .iter()
            .find(|i| matches!(&i.kind, Kind::Text { text, .. } if text == "Job"))
            .expect("the title")
            .rect;
        assert_eq!(
            [job_title.x - panel.x, job_title.y - panel.y],
            title,
            "{language:#x}"
        );
        // The gadgets stack from the first gadget's origin, as wide as it.
        for gadget in JobGadget::ALL {
            let fitted = items
                .iter()
                .find(|i| matches!(i.kind, Kind::JobGadget { gadget: g, .. } if g == gadget))
                .unwrap()
                .rect;
            let want = job_gadget_rect_in(&art, panel, gadget, &tables).unwrap();
            assert_eq!(fitted, want, "{language:#x} {gadget:?}");
            assert_eq!(
                [fitted.x - panel.x, fitted.width],
                [tables.gadgets[0][0], tables.gadgets[0][2]],
                "{language:#x} {gadget:?}"
            );
        }
        let career = job_gadget_rect_in(&art, panel, JobGadget::Career, &tables).unwrap();
        assert_eq!(career.y - panel.y, tables.gadgets[0][1], "{language:#x}");
        if !JobLayout::is_tall(language) {
            assert_eq!(
                Some(career),
                job_gadget_rect(&art, panel, JobGadget::Career),
                "western is the old rect"
            );
        }
    }
}
