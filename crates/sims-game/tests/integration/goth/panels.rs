//! The live panel's sub-panels: job, house, personality, sign, needs, skills and relationships.

use super::*;

#[test]
fn the_job_panel_shows_what_the_next_level_needs() {
    let Some(install) = install() else {
        return;
    };
    let game = Game::open(&options(install)).expect("the Goth house opens");
    let mut world = game.lot().world().clone();
    let mortimer = world.selected().expect("a Sim is selected");
    let needs = |world: &sims_sim::World| {
        game.snapshot(world)
            .resident(mortimer)
            .expect("Mortimer lives here")
            .needs
    };
    // A Science "Test Subject" moves on to a level that needs nothing.
    assert_eq!(needs(&world), [0; 6]);
    // A "Field Researcher" with two points of Logic: "Science Teacher"
    // needs one of Charisma and three of Logic (work.iff).
    let data = &mut world
        .objects
        .get_mut(&mortimer)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data;
    data[57] = 2;
    data[18] = 200;
    assert_eq!(needs(&world), [0, 0, 100, 0, 300, 0]);
}

/// The Goth house is residential, so with Mortimer selected the House
/// button opens the house panel, silently (0x51bdf2 to 0x51be0c).
#[test]
fn the_house_button_opens_the_house_panel_on_the_goths_lot() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    assert!(game.lot().residential());
    game.resize([800, 600]);
    game.render();
    assert!(game.lot().world().selected().is_some());
    let house = |game: &Game| {
        game.panel()
            .iter()
            .any(|item| matches!(item.kind, Kind::House { .. }))
    };
    assert!(!house(&game), "the needs show first");
    let button = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::House,
                ))
        })
        .expect("the House button opens its panel")
        .rect;
    game.take_sounds();
    game.press([button.x + button.width / 2, button.y + button.height / 2]);
    // The enabled button clicks at the press (`0x5e44a8`).
    assert!(matches!(
        &game.take_sounds()[..],
        [SoundEvent::Play { name, .. }] if name == sims_game::hud::CLICK
    ));
    game.render();
    assert!(house(&game));
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The House button's press is checked as the lot is at the press, not
/// as the frame drew it (0x51bdf2, 0x51be03). With nobody selected, or on
/// a lot that is not residential, it is refused with `UI_error` for the
/// interface (0x51be1a) and the panel stays as it was. The panel follows
/// the selection at the next frame. A help balloon that closes then
/// whooshes once (0x50fb7f).
#[test]
fn the_house_button_is_checked_at_the_press() {
    use sims_game::hud::{CLICK, ERROR, Hud, INTERFACE, WHOOSH};
    use sims_game::pace::Pace;
    use sims_ui::balloon::Help;
    use sims_ui::command::{Command, Panel};
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let lot = Lot::load(&install, &house, &[3], Frames::default()).expect("the Goth house boots");
    let opened = open_house(&install, &house).expect("the house opens");
    let mut hud = Hud::open(
        &install,
        &house,
        &opened.assets,
        lot.world(),
        lot.program().autonomy_constants().friendship_threshold,
    )
    .expect("the panel opens");
    let view = View::new([800, 600], [0, 0], opened.rotation);
    let mut canvas = Canvas::new(800, 600, [0; 3]);
    let mut draw = |hud: &mut Hud, world: &sims_sim::World| {
        hud.draw(
            world,
            lot.residential(),
            &opened.assets,
            &view,
            &Pace::default(),
            None,
            &mut canvas,
        );
        hud.take_sounds()
    };
    let selected = lot.world().clone();
    assert!(selected.selected().is_some());
    let mut nobody = selected.clone();
    for object in nobody.objects.values_mut() {
        object.selected = false;
    }
    let sound = |name: &str| SoundEvent::Play {
        object: INTERFACE,
        name: name.into(),
    };

    assert!(draw(&mut hud, &selected).is_empty());
    assert_eq!(hud.controls.panel, Some(Panel::Needs));
    let button = hud
        .items()
        .iter()
        .find(|i| i.command == Some(Command::OpenPanel(Panel::House)))
        .expect("the House button")
        .rect;
    let centre = [button.x + button.width / 2, button.y + button.height / 2];
    // Drawn with Mortimer selected; nobody is by the press.
    // The enabled button clicks at the press (`0x5e44a8`), then the
    // refusal errors (`0x51be1a`).
    let refused = Some(Command::Refused { error: true });
    assert_eq!(hud.press(centre, &nobody, true), refused);
    assert_eq!(hud.take_sounds(), [sound(CLICK), sound(ERROR)]);
    assert_eq!(hud.controls.panel, Some(Panel::Needs));
    // Selected, on a lot that is not residential.
    assert_eq!(hud.press(centre, &selected, false), refused);
    assert_eq!(hud.take_sounds(), [sound(CLICK), sound(ERROR)]);
    assert_eq!(hud.controls.panel, Some(Panel::Needs));

    // A balloon open when the selection goes closes at the next frame,
    // with one whoosh, and no panel is open then.
    hud.controls.panel = Some(Panel::Personality);
    hud.controls.help = Some(Help::Sign(1));
    assert_eq!(draw(&mut hud, &nobody), [sound(WHOOSH)]);
    assert_eq!((hud.controls.panel, hud.controls.help), (None, None));
    assert!(draw(&mut hud, &nobody).is_empty());
    // Drawn with nobody selected; Mortimer is by the press, on the
    // residential Goth lot, so the house panel opens, with the button's
    // click alone.
    assert!(lot.residential());
    assert_eq!(
        hud.press(centre, &selected, lot.residential()),
        Some(Command::OpenPanel(Panel::House))
    );
    assert_eq!(hud.take_sounds(), [sound(CLICK)]);
    assert_eq!(hud.controls.panel, Some(Panel::House));
    assert!(draw(&mut hud, &selected).is_empty());
    assert!(
        hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::House { .. }))
    );
}

/// The live panel's Personality button shows the selected Sim's
/// personality as the world holds it (person data words 7, 6, 3, 5 and
/// 2: Neat, Outgoing, Active, Playful, Nice), and follows a press on
/// another Goth's portrait.
#[test]
fn the_personality_panel_shows_the_selected_goths_traits() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    game.render();
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let button = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Personality,
                ))
        })
        .expect("the Personality button")
        .rect;
    game.press(centre(button));
    let shown = |game: &mut Game| {
        game.render();
        let shown: Vec<[i16; 5]> = game
            .panel()
            .iter()
            .filter_map(|item| match item.kind {
                Kind::Personality { traits, .. } => Some(traits),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 1, "one personality panel");
        shown[0]
    };
    let traits = |game: &Game, sim: u16| {
        let data = &game.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .data;
        [7, 6, 3, 5, 2].map(|word| data[word])
    };
    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    assert_eq!(shown(&mut game), traits(&game, mortimer));
    // Another Goth's portrait: the panel stays open and shows hers.
    let (other, portrait) = game
        .panel()
        .iter()
        .find_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) if sim != mortimer => {
                Some((sim, item.rect))
            }
            _ => None,
        })
        .expect("another Goth's portrait");
    game.press(centre(portrait));
    assert_eq!(game.lot().world().selected(), Some(other));
    let hers = shown(&mut game);
    assert_eq!(hers, traits(&game, other));
    assert_ne!(hers, traits(&game, mortimer), "the two Goths differ");
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The live panel writes the selected person's sign of the zodiac into
/// their data 70 when it shows them, if it is 0 (0x51c5a6,
/// 0x51cd2d..0x51cd44): on the first live frame, and on the first frame
/// after a press on another portrait. The Goths' house saves every Goth's
/// sign, so whichever way the save has them, the selected Goth ends with
/// the sign their traits give or the one saved, and no one else's word
/// changes. (`Lot::save_sign`'s own test writes over a 0.)
#[test]
fn the_live_panel_saves_the_selected_persons_sign() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    let people: Vec<u16> = game.lot().world().people.clone();
    let word = |game: &Game, sim: u16| {
        game.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .data[70]
    };
    let first = game.lot().world().selected().expect("a Sim is selected");
    let saved: Vec<(u16, i16)> = people.iter().map(|&p| (p, word(&game, p))).collect();
    game.resize([800, 600]);
    game.render();
    let expected = |game: &Game, sim: u16| {
        let data = &game.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .data;
        let mut zero = data.clone();
        zero[70] = 0;
        sims_ui::household::zodiac(|n| zero.get(n).copied().unwrap_or(0))
            .map(i16::from)
            .unwrap()
    };
    let before = |sim: u16| saved.iter().find(|(p, _)| *p == sim).unwrap().1;
    let want_first = if before(first) == 0 {
        expected(&game, first)
    } else {
        before(first)
    };
    assert_eq!(word(&game, first), want_first);
    assert!(want_first >= 1);
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let portraits: Vec<(u16, Rect)> = game
        .panel()
        .iter()
        .filter_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) => Some((sim, item.rect)),
            _ => None,
        })
        .collect();
    let (other, portrait) = *portraits
        .iter()
        .find(|(sim, _)| *sim != first)
        .expect("another Goth's portrait");
    // Not yet selected: nothing is written for them.
    assert_eq!(word(&game, other), before(other));
    game.press(centre(portrait));
    assert_eq!(game.lot().world().selected(), Some(other));
    game.render();
    let want_other = if before(other) == 0 {
        expected(&game, other)
    } else {
        before(other)
    };
    assert_eq!(word(&game, other), want_other);
    // Every other person keeps what they had.
    for &(sim, was) in &saved {
        if sim != first && sim != other {
            assert_eq!(word(&game, sim), was, "person {sim}");
        }
    }
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// A press on Mortimer's sign of the zodiac opens its help balloon over
/// the lot, with the whoosh the original plays, and a second press
/// closes it with another (0x51bfb3, 0x50fb3f, 0x50fbc5).
#[test]
fn the_sign_opens_and_closes_its_help_balloon() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    game.render();
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let find = |game: &Game, wanted: fn(&Kind) -> bool| {
        game.panel()
            .iter()
            .find(|item| wanted(&item.kind))
            .map(|item| item.rect)
    };
    let button = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Personality,
                ))
        })
        .expect("the Personality button")
        .rect;
    game.press(centre(button));
    game.render();
    game.take_sounds();
    let sign = find(&game, |k| matches!(k, Kind::Sign { .. })).expect("the sign");
    assert!(sign.width > 0, "the sign is sized to its name");
    let whoosh = SoundEvent::Play {
        object: -4,
        name: "UI_whoosh".into(),
    };
    let whooshes = |game: &mut Game| game.take_sounds().iter().filter(|s| **s == whoosh).count();
    game.press(centre(sign));
    assert_eq!(whooshes(&mut game), 1);
    game.render();
    // The press is carried out: no status band says otherwise.
    assert!(!game.over_panel([400, 2]), "a status band shows");
    assert_eq!(
        find(&game, |k| matches!(k, Kind::Balloon(_))),
        Some(Rect::new(241, 373, 559, 127))
    );
    // The sign's press again shuts it.
    game.press(centre(sign));
    assert_eq!(whooshes(&mut game), 1);
    game.render();
    assert!(!game.over_panel([400, 2]), "a status band shows");
    assert_eq!(find(&game, |k| matches!(k, Kind::Balloon(_))), None);
    // The balloon takes no press of its own (`0x5dd85f` hands it to the
    // lot view): over the lot, a press on it is the lot's, which shuts it.
    game.press(centre(sign));
    assert_eq!(whooshes(&mut game), 1);
    game.render();
    assert!(sims_ui::hud::on_balloon(game.panel(), [300, 400]));
    assert!(!sims_ui::hud::covers(game.panel(), [300, 400]));
    game.press([300, 400]);
    assert_eq!(whooshes(&mut game), 1);
    game.render();
    assert_eq!(find(&game, |k| matches!(k, Kind::Balloon(_))), None);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The live panel's Needs meters are the selected Sim's motives as the
/// world holds them, in the panel's order (Hunger, Energy, Comfort, Fun,
/// Hygiene, Social, Bladder, Room: motives 7, 5, 6, 15, 8, 14, 9 and 13).
/// They follow the ticks and a press on another Goth's portrait.
#[test]
fn the_needs_panel_follows_the_selected_goths_motives() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    let shown = |game: &mut Game| {
        game.render();
        game.panel()
            .iter()
            .filter_map(|item| match item.kind {
                Kind::Meter(value) => Some(value),
                _ => None,
            })
            .collect::<Vec<f32>>()
    };
    let motives = |game: &Game, sim: u16| {
        let motives = &game.lot().world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .motives;
        [7, 5, 6, 15, 8, 14, 9, 13]
            .map(|motive| motives[motive])
            .to_vec()
    };
    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    let before = shown(&mut game);
    assert_eq!(before, motives(&game, mortimer));
    assert_eq!(game.run(200), 200);
    let after = shown(&mut game);
    assert_eq!(after, motives(&game, mortimer));
    assert_ne!(after, before, "his needs moved in 200 ticks");
    let (other, portrait) = game
        .panel()
        .iter()
        .find_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) if sim != mortimer => {
                Some((sim, item.rect))
            }
            _ => None,
        })
        .expect("another Goth's portrait");
    game.press([
        portrait.x + portrait.width / 2,
        portrait.y + portrait.height / 2,
    ]);
    assert_eq!(game.lot().world().selected(), Some(other));
    let hers = shown(&mut game);
    assert_eq!(hers, motives(&game, other));
    assert_ne!(hers, motives(&game, mortimer), "the two Goths differ");
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The live panel's Job button shows the selected Sim's skills as the
/// world holds them (person data words 10, 12, 11, 17, 18 and 15:
/// Cooking, Mechanical, Charisma, Body, Logic, Creativity) and what the
/// next level of their career needs, and follows a press on another
/// Sim's portrait. The Goths have no skill points yet, so this is
/// checked in house 7, whose two Sims have different skills (Cooking 3
/// and Mechanical 2 against none);
/// `the_job_panel_shows_what_the_next_level_needs` checks the needs.
#[test]
fn the_job_panel_shows_the_selected_sims_skills() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        house: install.join("UserData/Houses/House07.iff"),
        ..options(install)
    })
    .expect("house 7 opens");
    assert_eq!(game.stopped(), None, "the load completes");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    game.render();
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let button = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Job,
                ))
        })
        .expect("the Job button")
        .rect;
    game.press(centre(button));
    let shown = |game: &mut Game| {
        game.render();
        let shown: Vec<([i16; 6], [i32; 6])> = game
            .panel()
            .iter()
            .filter_map(|item| match item.kind {
                Kind::Skills { skills, needs } => Some((skills, needs)),
                _ => None,
            })
            .collect();
        assert_eq!(shown.len(), 1, "one job panel");
        shown[0]
    };
    let held = |game: &Game, sim: u16| {
        let world = game.lot().world();
        let data = &world.objects[&sim].person.as_ref().unwrap().data;
        let needs = game
            .snapshot(world)
            .resident(sim)
            .expect("a Goth lives here")
            .needs;
        ([10, 12, 11, 17, 18, 15].map(|word| data[word]), needs)
    };
    let first = game.lot().world().selected().expect("a Sim is selected");
    let theirs = shown(&mut game);
    assert_eq!(theirs, held(&game, first));
    let (other, portrait) = game
        .panel()
        .iter()
        .find_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) if sim != first => {
                Some((sim, item.rect))
            }
            _ => None,
        })
        .expect("the other Sim's portrait");
    game.press(centre(portrait));
    assert_eq!(game.lot().world().selected(), Some(other));
    let others = shown(&mut game);
    assert_eq!(others, held(&game, other));
    assert_ne!(others.0, theirs.0, "the two Sims' skills differ");
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// The live panel's Relationships button lists the people the selected
/// Sim knows, from the neighborhood records the booted lot holds: the
/// Goths know only each other, the married ones with the pink heart, and
/// each entry's numbers are the selected Sim's row toward that person
/// (values 0 and 2). The list follows a press on another Goth's
/// portrait.
#[test]
fn the_relationship_panel_lists_who_the_selected_goth_knows() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install)
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    game.render();
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let button = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Relationships,
                ))
        })
        .expect("the Relationships button")
        .rect;
    game.press(centre(button));
    let shown = |game: &mut Game| {
        game.render();
        game.panel()
            .iter()
            .filter_map(|item| match &item.kind {
                Kind::Relation { relation, .. } => Some(relation.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    // Each entry's numbers are the selected Sim's row toward the
    // person's record, as the world holds it.
    let check = |game: &Game, sim: u16, shown: &[sims_ui::household::Relation]| {
        let world = game.lot().world();
        let neighbors = &world.neighbors;
        let viewer = neighbors
            .first_of(world.objects[&sim].guid)
            .expect("the Sim's own record");
        for relation in shown {
            let target = neighbors.first_of(relation.guid).expect("a record");
            let row = viewer.row(i32::from(target.id)).expect("a row");
            assert_eq!(relation.daily, row.values[0].clamp(-100, 100));
            assert_eq!(relation.lifetime, row.values[2].clamp(-100, 100));
            assert_eq!(relation.pink_heart, row.values[1] != 0);
        }
    };
    // Who is listed, in order: the type's GUID, the record, the daily
    // and lifetime relationships, then the smiley, the pink and red
    // hearts and the family mark.
    let listed = |shown: &[sims_ui::household::Relation]| {
        shown
            .iter()
            .map(|r| {
                (
                    r.guid,
                    r.id,
                    r.daily,
                    r.lifetime,
                    [r.friends, r.pink_heart, r.red_heart, r.family],
                )
            })
            .collect::<Vec<_>>()
    };
    let (mortimer, bella, cassandra) = (0xc07f_6184, 0xc0c6_298e, 0xc120_7913);
    let selected = game.lot().world().selected().expect("a Sim is selected");
    assert_eq!(game.lot().world().objects[&selected].guid, mortimer);
    let his = shown(&mut game);
    check(&game, selected, &his);
    // His family only, his wife first with the pink heart.
    assert_eq!(
        listed(&his),
        [
            (bella, 33, 100, 100, [true, true, false, true]),
            (cassandra, 32, 75, 75, [true, false, false, true]),
        ]
    );
    let (other, portrait) = game
        .panel()
        .iter()
        .find_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) if sim != selected => {
                Some((sim, item.rect))
            }
            _ => None,
        })
        .expect("another Goth's portrait");
    assert_eq!(game.lot().world().objects[&other].guid, bella);
    game.press(centre(portrait));
    assert_eq!(game.lot().world().selected(), Some(other));
    let hers = shown(&mut game);
    check(&game, other, &hers);
    assert_eq!(
        listed(&hers),
        [
            (mortimer, 34, 100, 100, [true, true, false, true]),
            (cassandra, 32, 85, 85, [true, false, false, true]),
        ]
    );
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

#[test]
fn the_relationship_card_balloon_loads_live_strings_and_writes_zodiac_sign() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install.clone())
    })
    .expect("the installed house opens");
    assert_eq!(game.run(20), 20);
    game.resize([800, 600]);
    game.render();
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];

    let rel_btn = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Relationships,
                ))
        })
        .expect("Relationships button")
        .rect;
    game.press(centre(rel_btn));
    game.render();

    // Clear slot 0's target `data[70]` to 0 before pressing so a preexisting
    // saved sign cannot satisfy the assertion, then verify `0x528c9c` writes
    // its computed zodiac sign synchronously on press before rendering and
    // `Kind::Balloon` renders `Live.iff STR# 132` + `"Name (Sign) -- Bio"`.
    let target_guid = game
        .panel()
        .iter()
        .find_map(|item| match (&item.kind, &item.command) {
            (
                Kind::Relation { relation, .. },
                Some(sims_ui::command::Command::Help(sims_ui::balloon::Help::Relation(0))),
            ) => Some(relation.guid),
            _ => None,
        })
        .expect("slot 0 relationship card");
    {
        let saved = game.save().expect("save lot");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        for obj in world.objects.values_mut() {
            if obj.guid == target_guid
                && let Some(p) = obj.person.as_mut()
            {
                p.data[sims_ui::household::ZODIAC] = 0;
            }
        }
        for n in world.neighbors.slots.iter_mut().flatten() {
            if n.guid == target_guid {
                n.data[sims_ui::household::ZODIAC] = 0;
            }
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore lot");
    }
    game.render();
    let rel_btn = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Relationships,
                ))
        })
        .expect("Relationships button after restore")
        .rect;
    game.press(centre(rel_btn));
    game.render();
    let card_rect = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::Help(
                    sims_ui::balloon::Help::Relation(0),
                ))
        })
        .expect("slot 0 relationship card after restore")
        .rect;
    let before_data = sims_ui::household::person_data_for_guid(game.lot().world(), target_guid)
        .expect("target person data");
    assert_eq!(
        before_data[sims_ui::household::ZODIAC],
        0,
        "target data[70] must start at 0 before pressing its Relationships card"
    );
    let expected_sign = i16::from(sims_ui::household::nearest_zodiac_sign(|n| {
        before_data.get(n).copied().unwrap_or(0)
    }));
    assert!(game.press(centre(card_rect)).redraw);
    let data = sims_ui::household::person_data_for_guid(game.lot().world(), target_guid)
        .expect("target person data");
    assert_eq!(
        data[sims_ui::household::ZODIAC],
        expected_sign,
        "0x528c9c must write computed zodiac sign synchronously on press"
    );
    assert!((1..=12).contains(&data[sims_ui::household::ZODIAC]));
    game.render();

    let balloon = game
        .panel()
        .iter()
        .find_map(|item| match &item.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
        .expect("Relationships card balloon laid out from Live.iff STR# 132");
    assert!(!balloon.title.is_empty(), "STR# 132 title must load");
    let full_body = balloon.lines.join(" ");
    assert!(
        full_body.contains(" -- "),
        "balloon body must include `0x528bdd` name/sign/bio separator: {full_body}"
    );
    assert!(
        full_body.contains('(') && full_body.contains(')'),
        "balloon body must include zodiac sign in parens: {full_body}"
    );

    // Re-pressing the card toggles the balloon closed.
    assert!(game.press(centre(card_rect)).redraw);
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|item| matches!(item.kind, Kind::Balloon(_)))
    );

    // Interests panel loads `Live.iff STR# 140/142` and opens a balloon on press.
    let int_btn = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::OpenPanel(
                    sims_ui::command::Panel::Interests,
                ))
        })
        .expect("Interests button")
        .rect;
    game.press(centre(int_btn));
    game.render();
    let int0 = game
        .panel()
        .iter()
        .find(|item| {
            item.command
                == Some(sims_ui::command::Command::Help(
                    sims_ui::balloon::Help::Interest(0),
                ))
        })
        .expect("Interest 0 button")
        .rect;
    assert!(game.press(centre(int0)).redraw);
    game.render();
    let int_balloon = game
        .panel()
        .iter()
        .find_map(|item| match &item.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
        .expect("Interests balloon laid out from Live.iff STR# 140/142");
    assert!(!int_balloon.title.is_empty());
    assert!(!int_balloon.lines.is_empty());
    assert_eq!(game.caught(), 0, "{:?}", game.errors());

    // Store-backed lot opening (`open_from_store`) must also populate family
    // surnames from `StoredNeighborhood.family_surnames` (`0x4e9af8`) for
    // eligible off-lot neighbors (`data[32] != 0 && data[32] != 4 && data[61] != 0`).
    let open_with_off_lot_relation = |g: &mut Game| -> (u32, String, String) {
        assert_eq!(g.run(5), 5);
        g.resize([800, 600]);
        let selected = g.lot().world().selected().expect("selected Sim");
        let selected_guid = g.lot().world().objects[&selected].guid;
        let saved = g.save().expect("save lot");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        let viewer_nid = world
            .neighbors
            .first_of(selected_guid)
            .expect("selected neighbor")
            .id;
        let on_lot_guids: std::collections::BTreeSet<u32> = world
            .objects
            .values()
            .filter(|o| o.person.is_some())
            .map(|o| o.guid)
            .collect();
        let off_lot = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| {
                n.id != viewer_nid
                    && !on_lot_guids.contains(&n.guid)
                    && n.data.get(61).copied().unwrap_or(0) != 0
            })
            .expect("installed neighborhood has an off-lot family neighbor");
        // Mark as visitor (`data[32] = 1`) so `0x4e9af8` appends its family surname.
        off_lot.data[32] = 1;
        let off_lot_nid = off_lot.id;
        let off_lot_guid = off_lot.guid;
        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == viewer_nid)
        {
            n.relationships
                .retain(|r| r.target != i32::from(off_lot_nid));
            n.relationships.push(sims_sim::neighbors::Row {
                target: i32::from(off_lot_nid),
                values: vec![100, 0, 50, 0],
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        g.restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore lot");
        g.render();
        let rb = g
            .panel()
            .iter()
            .find(|item| {
                item.command
                    == Some(sims_ui::command::Command::OpenPanel(
                        sims_ui::command::Panel::Relationships,
                    ))
            })
            .expect("Relationships button")
            .rect;
        g.press(centre(rb));
        g.render();
        let (rect, surname) = g
            .panel()
            .iter()
            .find_map(|item| match &item.kind {
                Kind::Relation { relation, .. } if relation.guid == off_lot_guid => {
                    Some((item.rect, relation.surname.clone()))
                }
                _ => None,
            })
            .expect("off-lot family neighbor listed on Relationships panel");
        assert!(g.press(centre(rect)).redraw);
        g.render();
        let body_text = g
            .panel()
            .iter()
            .find_map(|item| match &item.kind {
                Kind::Balloon(b) => Some(b.lines.join(" ")),
                _ => None,
            })
            .expect("off-lot neighbor balloon laid out");
        (off_lot_guid, surname, body_text)
    };

    let mut file_game = Game::open(&Options {
        play: true,
        ..options(install.clone())
    })
    .expect("file-backed house opens");
    let (off_lot_guid, file_surname, file_body) = open_with_off_lot_relation(&mut file_game);
    assert!(
        !file_surname.is_empty(),
        "file-backed house must resolve off-lot neighbor surname"
    );
    assert!(
        file_body.contains(&file_surname),
        "file-backed balloon must include surname {file_surname:?}: {file_body}"
    );
    assert_eq!(file_game.caught(), 0, "{:?}", file_game.errors());

    struct StoreGuard(PathBuf);
    impl Drop for StoreGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let store_dir =
        StoreGuard(std::env::temp_dir().join(format!("sims-rel-store-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&store_dir.0);
    std::fs::create_dir_all(&store_dir.0).expect("create temp store dir");
    let store_path = store_dir.0.join("store.redb");
    let shell = sims_game::neighborhood::NeighborhoodShell::open(
        install.clone(),
        store_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open neighborhood shell");
    let mut store_game = Game::open_from_store(
        &install,
        shell.store(),
        "UserData",
        5,
        &[3],
        true,
        Frames::default(),
    )
    .expect("store-backed house opens");
    let (store_guid, store_surname, store_body) = open_with_off_lot_relation(&mut store_game);
    assert_eq!(store_guid, off_lot_guid);
    assert_eq!(
        store_surname, file_surname,
        "store-backed lot must populate the same relation surname as file-backed lot"
    );
    assert!(
        store_body.contains(&store_surname),
        "store-backed balloon must include surname {store_surname:?}: {store_body}"
    );
    assert_eq!(store_game.caught(), 0, "{:?}", store_game.errors());
}

/// A press on the selected Sim's portrait centres the view on him even
/// after the view has been scrolled further than 16 bits of screen hold:
/// where the drawing puts him then is the middle of the screen, a little
/// above his feet.
#[test]
fn a_press_on_the_selected_goths_portrait_centres_him_after_a_long_scroll() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    let portrait = game
        .panel()
        .iter()
        .find(|item| item.command == Some(sims_ui::command::Command::Select { sim: mortimer }))
        .expect("his portrait")
        .rect;
    let press = [
        portrait.x + portrait.width / 2,
        portrait.y + portrait.height / 2,
    ];
    for scroll in [[40_000, 0], [-40_000, 50_000], [0, -60_000]] {
        let origin = game.view.camera.origin;
        game.view.apply(sims_game::view::Move::Scroll(scroll));
        assert!(
            game.view
                .camera
                .origin
                .iter()
                .zip(origin)
                .any(|(n, o)| (n - o).abs() > 1 << 15),
            "{:?}",
            game.view.camera.origin
        );
        game.press(press);
        let camera = game.view.camera;
        let position = game.lot().world().objects[&mortimer].position;
        let lot_shape = sims_render::Lot::from_world(game.lot().world()).expect("lot shape");
        let rotated = camera.rotate_fine([position[0], position[1]]);
        let corners =
            sims_game::sound::tile_corners(&lot_shape, &camera, [rotated[0] >> 4, rotated[1] >> 4]);
        let drawn = camera.project_fine(rotated, position[2], corners[1] * 16);
        let rise = [19, 39, 78][camera.zoom.level() as usize - 1];
        assert!(
            (drawn[0] - 400).abs() <= 2 && (drawn[1] - rise - 250).abs() <= 1,
            "{scroll:?}: drawn at {drawn:?}"
        );
    }
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}
