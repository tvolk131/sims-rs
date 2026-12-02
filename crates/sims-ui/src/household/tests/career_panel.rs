//! The job panel, the next career level and grade strings.

use super::*;

#[test]
fn the_next_level_needs_what_the_person_lacks() {
    let level = |values: [i32; 6]| {
        let mut level = Level {
            values: [0; 21],
            strings: Default::default(),
        };
        level.values[1..7].copy_from_slice(&values);
        level
    };
    let mut careers = Careers::default();
    careers.insert(
        9,
        vec![level([0; 6]), level([100, 0, 300, 40_000, 200, -5])],
    );
    let resident = |job: [i16; 2]| Resident {
        object: 1,
        guid: 1,
        motives: [0.0; 16],
        personality: [0; 5],
        zodiac: None,
        skills: [0, 0, 300, 1000, 199, 0],
        job,
        has_career: false,
        needs: [7; 6],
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
    };
    let mut s = snapshot(0, 0, 0);
    s.residents = vec![resident([9, 0]), resident([9, 1]), resident([0, 0])];
    let needs: Vec<[i32; 6]> = s
        .with_careers(&careers)
        .residents
        .iter()
        .map(|r| r.needs)
        .collect();
    // Only more than the skill counts, and as the career has it, past
    // the 16-bit range too; at the top level, or with no career,
    // nothing.
    assert_eq!(needs, [[100, 0, 0, 40_000, 200, 0], [0; 6], [0; 6]]);
}

#[test]
fn the_job_panel_shows_the_level_the_person_is_at() {
    let level = |friends: i32, salary: i32| {
        let mut level = Level {
            values: [0; 21],
            strings: Default::default(),
        };
        level.values[FRIENDS_NEEDED] = friends;
        level.values[SALARY] = salary;
        level.values[SHIFT_HOURS[0]] = 9;
        level.values[SHIFT_HOURS[1]] = salary / 10;
        level
    };
    let mut careers = Careers::default();
    careers.insert(9, vec![level(0, 155), level(2, 230)]);
    careers.insert_descriptions(9, vec!["First".into(), String::new()]);
    careers.insert(SCHOOL, vec![level(0, 0), level(0, 0)]);
    careers.insert(3, vec![level(0, 240)]);
    careers.insert_titles(
        9,
        vec![
            ["Test Subject".into(), String::new()],
            ["Lab Assistant".into(), "Lab Lady".into()],
        ],
    );
    // A woman's title only where the level has one; none for a level
    // past the titles, or a career without them.
    assert_eq!(careers.title(9, 0, true), Some("Test Subject"));
    assert_eq!(careers.title(9, 1, true), Some("Lab Lady"));
    assert_eq!(careers.title(9, 1, false), Some("Lab Assistant"));
    assert_eq!(careers.title(9, 2, false), None);
    assert_eq!(careers.title(9, -1, false), None);
    assert_eq!(careers.title(3, 0, false), None);
    assert!(careers.has(SCHOOL) && !careers.has(0) && !careers.has(4));

    let resident = |job: [i16; 2], child: bool, female: bool| Resident {
        object: 1,
        guid: 1,
        motives: [0.0; 16],
        personality: [0; 5],
        zodiac: None,
        skills: [0; 6],
        job,
        has_career: false,
        needs: [0; 6],
        child,
        school_age: child,
        female,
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
    };
    let mut s = snapshot(0, 0, 0);
    s.residents = vec![
        resident([9, 0], false, false),
        resident([9, 1], false, true),
        resident([9, 2], false, false),
        resident([3, 0], false, false),
        resident([4, 0], false, false),
        resident([0, 0], false, false),
        resident([SCHOOL, 4], true, false),
        resident([9, 0], true, false),
    ];
    let work: Vec<_> = s
        .with_careers(&careers)
        .residents
        .into_iter()
        .map(|r| r.work)
        .collect();
    let at = |title: &str, salary: i32, description: &str| {
        Some(WorkLevel {
            title: title.into(),
            salary,
            hours: [9, salary / 10],
            description: description.into(),
        })
    };
    let shown = |icon: i16, level: Option<WorkLevel>, friends: i32, promotes: bool| Work {
        icon,
        level,
        friends,
        promotes,
    };
    assert_eq!(
        work,
        [
            // The next level needs two friends.
            shown(9, at("Test Subject", 155, "First"), 2, true),
            shown(9, at("Lab Lady", 230, ""), 0, false),
            // Past the career's levels: no level.
            shown(9, None, 0, false),
            // A career without titles shows an empty one.
            shown(3, at("", 240, ""), 0, false),
            // A career work.iff lacks: the first icon, no level.
            shown(0, None, 0, false),
            shown(0, None, 0, false),
            // A child is at school, level 0, whatever the words say;
            // the icon, the friends and the next level follow the
            // words.
            shown(SCHOOL, at("", 0, ""), 0, false),
            shown(9, at("", 0, ""), 2, true),
        ]
    );
}
#[test]
fn career_grade_strings_map_index_zero_through_f_and_out_of_range() {
    let mut careers = Careers::default();
    careers.insert_grades(vec![
        "A+".into(),
        "A".into(),
        "A-".into(),
        "B+".into(),
        "B".into(),
    ]);
    assert_eq!(careers.grade(0), "A+");
    assert_eq!(careers.grade(4), "B");
    assert_eq!(careers.grade(-1), "");
    assert_eq!(careers.grade(5), "");
}
