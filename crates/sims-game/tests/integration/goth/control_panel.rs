//! The control panel: pause blink, help, budget, pet sub-panels, the job gadgets and the report
//! card.

use super::*;

/// Control-panel fidelity integration test against the Goth house:
/// 1. Live-mode pause starts unlit (cyan row 0, `0x53b707..0x53b74d`) and
///    toggles lit (red row 1) every 500 ms (`0x53b500..0x53b528`), setting
///    `blink_due()`.
/// 2. Pressing `?` (`id::HELP`) hovers and dispatches `Command::OpenHelp`.
/// 3. Budget mode (`globals[32] == 1`) hides both money and family friends.
/// 4. Selecting a pet (`person.data[KIND] > 1`) switches open Interests/Gifts
///    to Needs (playing `UI_whoosh` when a balloon closes) and disables those
///    buttons.
#[test]
fn the_control_panel_pause_blink_help_budget_mode_and_pet_refresh() {
    use sims_game::hud::{Hud, INTERFACE, WHOOSH};
    use sims_game::pace::Pace;
    use sims_ui::balloon::Help;
    use sims_ui::command::{Command, Panel};
    use sims_ui::hud::{self, Kind, id};
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut game = Game::open(&Options {
        install: install.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the Goth house opens");
    game.render();

    let pause_kind = |game: &Game| {
        game.panel()
            .iter()
            .find_map(|i| match i.kind {
                Kind::Pause { paused, lit } => Some((paused, lit)),
                _ => None,
            })
            .expect("pause button")
    };
    assert_eq!(pause_kind(&game), (false, false));

    // Pause in Live mode: starts selected unlit (cyan row 0), blinks every 500 ms.
    game.toggle_pause();
    game.render();
    assert_eq!(pause_kind(&game), (true, false));
    assert!(!game.blink_due());
    game.advance(499_999);
    assert!(!game.blink_due());
    game.advance(1);
    assert!(game.blink_due());
    game.render();
    assert!(!game.blink_due());
    assert_eq!(pause_kind(&game), (true, true));
    game.advance(hud::PAUSE_BLINK_US);
    assert!(game.blink_due());
    game.render();
    assert_eq!(pause_kind(&game), (true, false));
    game.toggle_pause();
    game.render();
    assert_eq!(pause_kind(&game), (false, false));

    // Help button hovers and accepts clicks (`Command::OpenHelp`).
    let help = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::OpenHelp))
        .expect("help button")
        .rect;
    let help_center = [help.x + help.width / 2, help.y + help.height / 2];
    assert!(game.hover(help_center));
    assert!(game.press(help_center).redraw);

    // Budget mode (`globals[32] == 1`) and pet selection (`person.data[KIND] > 1`)
    // exercised directly on `Hud`.
    let opened = open_house(&install, &house).expect("the house opens");
    let lot = game.lot();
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
    hud.draw(
        lot.world(),
        lot.residential(),
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert_eq!(
        hud.press(help_center, lot.world(), lot.residential()),
        Some(Command::OpenHelp)
    );

    let mut budget = lot.world().clone();
    if budget.globals.len() <= 32 {
        budget.globals.resize(33, 0);
    }
    budget.globals[32] = 1;
    hud.draw(
        &budget,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::Friends(_)))
    );
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(&i.kind, Kind::Text { text, .. } if text.starts_with('$')))
    );

    let mut pet_world = lot.world().clone();
    let selected_id = pet_world.selected().expect("Mortimer selected");
    pet_world
        .objects
        .get_mut(&selected_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::KIND] = 2;
    hud.controls.panel = Some(Panel::Interests);
    hud.controls.help = Some(Help::Sign(2));
    hud.draw(
        &pet_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert_eq!(hud.controls.panel, Some(Panel::Needs));
    assert_eq!(hud.controls.help, None);
    assert_eq!(
        hud.take_sounds(),
        [SoundEvent::Play {
            object: INTERFACE,
            name: WHOOSH.into(),
        }]
    );
    for id in [id::INTERESTS, id::GIFTS] {
        let btn = hud
            .items()
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id: bid, .. } if bid == id))
            .expect("gadget button");
        assert_eq!(btn.command, None);
    }

    // Drawn while a pet is selected (Interests disabled), then switching
    // selection back to human before the press still opens Interests.
    let interests = hud
        .items()
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                Kind::Button {
                    id: id::INTERESTS,
                    ..
                }
            )
        })
        .expect("interests button")
        .rect;
    let interests_center = [
        interests.x + interests.width / 2,
        interests.y + interests.height / 2,
    ];
    assert_eq!(hud.press(interests_center, &pet_world, true), None);
    assert_eq!(
        hud.press(interests_center, lot.world(), true),
        Some(Command::OpenPanel(Panel::Interests))
    );
    assert_eq!(hud.controls.panel, Some(Panel::Interests));

    // Removing the selected Sim from the live family's roster (`world.families`,
    // 0x51c5ef -> 0x4e97dc) disables Interests on redraw and refuses clicks.
    let mut removed = lot.world().clone();
    let mortimer_guid = removed.objects[&selected_id].guid;
    let family_id = i32::from(removed.globals[9]);
    removed
        .families
        .iter_mut()
        .find(|f| f.id == family_id)
        .expect("Goth family")
        .members
        .retain(|&g| g != mortimer_guid);
    hud.draw(
        &removed,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    let interests_btn = hud
        .items()
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                Kind::Button {
                    id: id::INTERESTS,
                    ..
                }
            )
        })
        .expect("interests button");
    assert_eq!(interests_btn.command, None);
    assert_eq!(hud.press(interests_center, &removed, true), None);
}

/// Install-backed verification of pet Personality/Skills subpanels, state-3
/// ultra-speed blinking, duplicate live household instance selection, and
/// non-residential House panel suppression on the Complete Collection install.
#[test]
fn pet_subpanels_ultra_speed_blink_and_duplicate_instance_selection() {
    use sims_game::hud::Hud;
    use sims_game::pace::Pace;
    use sims_ui::command::{Command, Panel};
    use sims_ui::hud::{Kind, id};
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut game = Game::open(&Options {
        install: install.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(2), 2);
    let opened = open_house(&install, &house).expect("the Goth house opens");
    let lot = game.lot();
    let mut hud = Hud::open(
        &install,
        &house,
        &opened.assets,
        lot.world(),
        lot.program().autonomy_constants().friendship_threshold,
    )
    .expect("HUD opens");
    let view = View::new([800, 600], [0, 0], opened.rotation);
    let mut canvas = Canvas::new(800, 600, [0; 3]);

    // 1. State-3 ultra-speed blink (`0x53b4c9..0x53b7e7`): put the lot into
    //    idle speed (`return_speed = NORMAL`, `speed = IDLE`), verify Normal
    //    stays selected while Ultra blinks unselected -> selected at 500 ms
    //    and back at 1000 ms, and stays steady when return_speed == ULTRA.
    let mut idle_world = lot.world().clone();
    idle_world.globals[16] = sims_sim::speed::IDLE;
    idle_world.globals[18] = sims_sim::speed::NORMAL;
    let speed_btn = |hud: &Hud, target: i32| {
        hud.items()
            .iter()
            .find_map(|i| match i.kind {
                Kind::Button { id, selected, .. } if id == target => Some(selected),
                _ => None,
            })
            .expect("speed button")
    };
    assert!(!hud.sync_clock_blink(&idle_world, 0));
    hud.draw(
        &idle_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(speed_btn(&hud, id::NORMAL));
    assert!(!speed_btn(&hud, id::ULTRA));
    assert!(!hud.sync_clock_blink(&idle_world, 499_999));
    assert!(hud.sync_clock_blink(&idle_world, 500_000));
    hud.draw(
        &idle_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(speed_btn(&hud, id::NORMAL));
    assert!(speed_btn(&hud, id::ULTRA));
    assert!(hud.sync_clock_blink(&idle_world, 1_000_000));
    hud.draw(
        &idle_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(!speed_btn(&hud, id::ULTRA));
    // When return_speed is already ULTRA, Ultra stays steady selected (no blink).
    let mut ultra_idle = idle_world.clone();
    ultra_idle.globals[18] = sims_sim::speed::ULTRA;
    assert!(!hud.sync_clock_blink(&ultra_idle, 1_500_000));
    assert!(!hud.sync_clock_blink(&ultra_idle, 2_000_000));
    hud.draw(
        &ultra_idle,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(speed_btn(&hud, id::ULTRA));

    // Scripted Special Effect `0x10c` speed reset (`0x4f6856..0x4f687a`):
    // changes speed & return_speed from (IDLE, FAST) -> (NORMAL, NORMAL)
    // WITHOUT clearing `[control_panel + 0x1ec]`: `0x53b0d3` preserves state 3
    // and its running 500 ms timer (`since = 2_600_000`), `0x53b121..0x53b128`
    // immediately clears Ultra's selected bit, and the next scheduled callback
    // at 3_100_000 turns Ultra back on. A manual Live-mode speed click
    // (`0x53a5e3`) clears `[+0x1ec]`, stopping the blink even though the speed
    // globals are identical.
    let mut scripted_world = idle_world.clone();
    scripted_world.globals[18] = sims_sim::speed::FAST;
    assert!(!hud.sync_clock_blink(&scripted_world, 2_100_000));
    assert!(hud.sync_clock_blink(&scripted_world, 2_600_000));
    assert!(hud.controls.ultra_lit);
    scripted_world.set_speed(i32::from(sims_sim::speed::NORMAL));
    assert_eq!(
        (scripted_world.speed(), scripted_world.return_speed()),
        (sims_sim::speed::NORMAL, sims_sim::speed::NORMAL)
    );
    // Speed refresh clears Ultra's selected bit (`0x53b121..0x53b128`) while
    // keeping state 3's scheduled 500 ms timer (`since = 2_600_000`).
    assert!(hud.sync_clock_blink(&scripted_world, 2_800_000));
    assert!(!hud.controls.ultra_lit);
    // Next scheduled callback at 3_100_000 turns Ultra back on.
    assert!(hud.sync_clock_blink(&scripted_world, 3_100_000));
    assert!(hud.controls.ultra_lit);
    hud.draw(
        &scripted_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(speed_btn(&hud, id::NORMAL));
    assert!(speed_btn(&hud, id::ULTRA));
    // Manual Live-mode speed click clears `[control_panel + 0x1ec]`.
    hud.set_idle_speed(false);
    assert!(hud.sync_clock_blink(&scripted_world, 3_200_000));
    assert!(!hud.controls.ultra_lit);
    assert!(!hud.sync_clock_blink(&scripted_world, 3_700_000));
    assert!(!hud.controls.ultra_lit);

    // 2. Dog (`KIND = 2`) and Cat (`KIND = 4`) Personality and Pet Skills panels
    //    drawn with real UIGraphics art and fonts.
    let mut dog_world = lot.world().clone();
    let selected_id = dog_world.selected().expect("Mortimer selected");
    {
        let p = dog_world
            .objects
            .get_mut(&selected_id)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        p.data[sims_sim::neighbors::KIND] = 2;
        p.data[10] = 500; // House Breaking / Hunting
        p.data[12] = 800; // Tricks
        p.data[11] = 300; // Obedience
    }
    let mut cat_world = dog_world.clone();
    cat_world
        .objects
        .get_mut(&selected_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[sims_sim::neighbors::KIND] = 4;

    // Personality panel: pet traits differ from human traits, and no zodiac sign.
    hud.controls.panel = Some(Panel::Personality);
    let mut human_canvas = Canvas::new(800, 600, [0; 3]);
    hud.draw(
        lot.world(),
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut human_canvas,
    );
    let mut dog_pers_canvas = Canvas::new(800, 600, [0; 3]);
    hud.draw(
        &dog_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut dog_pers_canvas,
    );
    assert!(hud.items().iter().any(|i| matches!(
        i.kind,
        Kind::Personality {
            pet: true,
            zodiac: None,
            ..
        }
    )));
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::Sign { .. }))
    );
    assert_ne!(human_canvas.color, dog_pers_canvas.color);

    // Job panel: Dog shows Dog Pet Skills, Cat shows Cat Pet Skills, distinct pixels.
    hud.controls.panel = Some(Panel::Job);
    let mut dog_skills_canvas = Canvas::new(800, 600, [0; 3]);
    hud.draw(
        &dog_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut dog_skills_canvas,
    );
    assert!(hud.items().iter().any(|i| matches!(
        i.kind,
        Kind::PetSkills {
            kind: sims_ui::household::PetKind::Dog,
            skills: [500, 800, 300],
        }
    )));
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::Skills { .. } | Kind::Work { .. }))
    );

    let mut cat_skills_canvas = Canvas::new(800, 600, [0; 3]);
    hud.draw(
        &cat_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut cat_skills_canvas,
    );
    assert!(hud.items().iter().any(|i| matches!(
        i.kind,
        Kind::PetSkills {
            kind: sims_ui::household::PetKind::Cat,
            skills: [500, 800, 300],
        }
    )));
    assert_ne!(dog_skills_canvas.color, cat_skills_canvas.color);

    // 3. Stale Sign press guard (`0x51cd17 -> 0x51ce05`, `0x51d1cc..0x51d1ee`):
    //    draw human Personality so `Kind::Sign` is in `hud.items()`, then click
    //    that stale Sign rect against `dog_world` before redraw — must return
    //    None and emit no `UI_whoosh`.
    hud.controls.panel = Some(Panel::Personality);
    hud.draw(
        lot.world(),
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    let _ = hud.take_sounds();
    let sign_rect = hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, Kind::Sign { .. }))
        .expect("human zodiac sign")
        .rect;
    let sign_center = [
        sign_rect.x + sign_rect.width / 2,
        sign_rect.y + sign_rect.height / 2,
    ];
    assert_eq!(hud.press(sign_center, &dog_world, true), None);
    assert!(hud.controls.help.is_none());
    assert!(hud.take_sounds().is_empty());

    // 4. Duplicate live household Sim instance (`0x51c5ef -> 0x4e97dc`,
    //    `0x4e9608`): a clone with a LOWER object ID appended later in
    //    `world.people` still resolves Mortimer's resident slot to the first
    //    person in `world.people`, highlights their portrait, and keeps
    //    Interests enabled.
    let mut dup_world = lot.world().clone();
    let clone_id = (1..selected_id)
        .find(|id| dup_world.objects.get(id).is_none_or(|o| o.person.is_none()))
        .expect("lower non-person object ID");
    let mut clone = dup_world.objects[&selected_id].clone();
    clone.id = clone_id;
    clone.selected = true;
    dup_world.objects.get_mut(&selected_id).unwrap().selected = false;
    dup_world.objects.insert(clone_id, clone);
    dup_world.people.push(clone_id);
    hud.controls.panel = Some(Panel::Needs);
    hud.draw(
        &dup_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    let interests = hud
        .items()
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                Kind::Button {
                    id: id::INTERESTS,
                    ..
                }
            )
        })
        .expect("interests button");
    assert_eq!(
        interests.command,
        Some(Command::OpenPanel(Panel::Interests))
    );
    assert!(
        hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::Portrait { selected: true, .. })
                && i.command == Some(Command::Select { sim: selected_id })),
        "duplicate household instance must highlight the resident's portrait"
    );

    // 5. Non-residential House panel suppression (`0x51d3f9..0x51d412`): clears
    //    stored `controls.panel` to `None` so reusing the HUD on a residential
    //    lot does not reopen House.
    hud.controls.panel = Some(Panel::House);
    hud.draw(
        lot.world(),
        false,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::House { .. }))
    );
    assert_eq!(hud.controls.panel, None);
    hud.draw(
        lot.world(),
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(
        !hud.items()
            .iter()
            .any(|i| matches!(i.kind, Kind::House { .. }))
    );
}

/// The adult job panel's four gadgets on the test house: each opens a
/// balloon made from the install's job table for the selected adult
/// (`0x530af1`); another gadget replaces it in place, and the same one
/// closes it, as the skill labels' do.
#[test]
fn the_job_panels_gadgets_open_balloons_from_the_install() {
    use sims_game::hud::{CLICK, Hud, INTERFACE, WHOOSH};
    use sims_game::pace::Pace;
    use sims_ui::balloon::{Help, JobGadget, Picture, Texts};
    use sims_ui::command::{Command, Panel};

    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let game = Game::open(&options(install.clone())).expect("the test house opens");
    let opened = open_house(&install, &house).expect("the test house opens");
    let lot = game.lot();
    let mut hud = Hud::open(
        &install,
        &house,
        &opened.assets,
        lot.world(),
        lot.program().autonomy_constants().friendship_threshold,
    )
    .expect("HUD opens");
    let view = View::new([800, 600], [0, 0], opened.rotation);
    let mut canvas = Canvas::new(800, 600, [0; 3]);
    let mut draw = |hud: &mut Hud| {
        hud.draw(
            lot.world(),
            true,
            &opened.assets,
            &view,
            &Pace::default(),
            None,
            &mut canvas,
        );
    };
    hud.controls.panel = Some(Panel::Job);
    draw(&mut hud);
    let (work, performance, family_friends) = hud
        .items()
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Work {
                work,
                performance,
                family_friends,
            } => Some((work.clone(), *performance, *family_friends)),
            _ => None,
        })
        .expect("the selected adult's job panel");
    let level = work.level.clone().expect("the selected adult has a job");
    let gadget = |hud: &Hud, wanted: JobGadget| {
        hud.items().iter().find_map(|i| match i.kind {
            Kind::JobGadget { gadget, .. } if gadget == wanted => Some(i.rect),
            _ => None,
        })
    };
    let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
    let balloon = |hud: &Hud| {
        hud.items().iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.clone()),
            _ => None,
        })
    };
    let whoosh = [SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }];
    // A gadget is a `cFlashyBtn`: its press clicks (`0x5e44a8`) before the
    // balloon opens or closes.
    let click_whoosh = [
        SoundEvent::Play {
            object: INTERFACE,
            name: CLICK.into(),
        },
        whoosh[0].clone(),
    ];
    let _ = hud.take_sounds();

    // The career: the level's title over its hours and description, with
    // the career's row of the popup strip.
    let career = gadget(&hud, JobGadget::Career).expect("the career gadget");
    assert!(career.width == 95 && career.height > 0);
    assert_eq!(
        hud.press(centre(career), lot.world(), true),
        Some(Command::Help(Help::JobGadget(JobGadget::Career)))
    );
    assert_eq!(hud.take_sounds(), click_whoosh);
    draw(&mut hud);
    let shown = balloon(&hud).expect("the career balloon");
    assert_eq!(shown.title, level.title);
    assert!(!level.description.is_empty() && !shown.lines.is_empty());
    assert_eq!(
        shown.pictures[0],
        Some(Picture::Row {
            id: sims_ui::hud::id::JOB_POPUP,
            rows: 22,
            row: u32::try_from(work.icon).unwrap(),
        })
    );
    let texts = Texts::load(&sims_content::Install::detect(&install).unwrap()).unwrap();
    let job = |gadget, work: &sims_ui::household::Work| {
        texts
            .job(gadget, work, performance)
            .expect("the install's job table")
    };
    let text = job(JobGadget::Career, &work);
    assert!(text.body.ends_with(&level.description));
    assert!(!text.body.contains('$'), "every token is replaced");

    // The salary replaces it in place, with no sound, laid out from the
    // install's text.
    let salary = gadget(&hud, JobGadget::Salary).expect("the salary gadget");
    assert_eq!(
        hud.press(centre(salary), lot.world(), true),
        Some(Command::Help(Help::JobGadget(JobGadget::Salary)))
    );
    assert_eq!(hud.take_sounds(), click_whoosh[..1]);
    draw(&mut hud);
    let shown = balloon(&hud).expect("the salary balloon");
    let text = job(JobGadget::Salary, &work);
    assert!(!text.title.is_empty() && !text.body.is_empty());
    assert_eq!(shown.title, text.title);
    assert_eq!(
        shown.lines.concat().replace(' ', ""),
        text.body.replace([' ', '\n', '\r'], "")
    );
    assert_ne!(
        text.body,
        job(JobGadget::Salary, &Default::default()).body,
        "a job's salary text, not the unemployed one"
    );

    // The performance replaces it in place, with no sound; its body is
    // the person's band.
    let rating = gadget(&hud, JobGadget::Performance).expect("the performance gadget");
    assert_eq!(
        hud.press(centre(rating), lot.world(), true),
        Some(Command::Help(Help::JobGadget(JobGadget::Performance)))
    );
    assert_eq!(hud.take_sounds(), click_whoosh[..1]);
    draw(&mut hud);
    let shown = balloon(&hud).expect("the performance balloon");
    let text = job(JobGadget::Performance, &work);
    assert_eq!(shown.title, text.title);
    assert!(!text.title.is_empty() && !text.body.is_empty());
    assert_ne!(
        text.body,
        job(JobGadget::Performance, &Default::default()).body,
        "a job's band, not the unemployed text"
    );

    // The same gadget closes it.
    assert_eq!(
        hud.press(centre(rating), lot.world(), true),
        Some(Command::Help(Help::JobGadget(JobGadget::Performance)))
    );
    assert_eq!(hud.take_sounds(), click_whoosh);
    draw(&mut hud);
    assert_eq!(balloon(&hud), None);
    assert_eq!(hud.controls.help, None);

    // The friends gadget, while the family has fewer than the next level
    // needs; otherwise it is not there to press.
    let friends = gadget(&hud, JobGadget::Friends);
    assert_eq!(friends.is_some(), work.friends > family_friends);
    if let Some(friends) = friends {
        assert_eq!(
            hud.press(centre(friends), lot.world(), true),
            Some(Command::Help(Help::JobGadget(JobGadget::Friends)))
        );
        draw(&mut hud);
        let text = job(JobGadget::Friends, &work);
        assert_eq!(
            balloon(&hud).expect("the friends balloon").title,
            text.title
        );
        assert!(hud.hover([5, 5]), "the pointer leaves the subpanel");
        assert_eq!(hud.controls.help, None);
        let _ = hud.take_sounds();
        draw(&mut hud);
    }

    // The pointer leaving the subpanel closes an open gadget balloon.
    assert!(hud.press(centre(career), lot.world(), true).is_some());
    draw(&mut hud);
    assert!(balloon(&hud).is_some());
    let _ = hud.take_sounds();
    assert!(hud.hover([5, 5]));
    assert_eq!(hud.controls.help, None);
    assert_eq!(hud.take_sounds(), whoosh);
    draw(&mut hud);

    // A press laid out before the strip collapsed (F10) opens nothing.
    hud.controls.apply(&Command::TogglePanel);
    assert!(!hud.controls.expanded);
    assert_eq!(hud.press(centre(career), lot.world(), true), None);
    assert_eq!(hud.controls.help, None);
    assert!(hud.take_sounds().is_empty());
}

/// Install-backed verification of Child Report Card (`[esi + 0x124]`),
/// Superstar / Fame (`[esi + 0x11c]`), and Needs / Pet Needs / Pet Skills /
/// Report Card / Fame help balloons on the Complete Collection install.
#[test]
fn report_card_superstar_panel_and_help_balloons() {
    use sims_game::hud::{CLICK, Hud, INTERFACE, WHOOSH};
    use sims_game::pace::Pace;
    use sims_ui::balloon::Help;
    use sims_ui::command::{Command, Panel};
    use sims_ui::hud::Kind;
    use sims_vm::SoundEvent;

    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut game = Game::open(&Options {
        install: install.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(2), 2);
    let opened = open_house(&install, &house).expect("the Goth house opens");
    let lot = game.lot();
    let mut hud = Hud::open(
        &install,
        &house,
        &opened.assets,
        lot.world(),
        lot.program().autonomy_constants().friendship_threshold,
    )
    .expect("HUD opens");
    let view = View::new([800, 600], [0, 0], opened.rotation);
    let mut canvas = Canvas::new(800, 600, [0; 3]);

    // 1. Human Needs help balloons: clicking Hunger clicks and opens balloon (+ UI_whoosh),
    //    clicking Social replaces in-place (no extra UI_whoosh, 0x50fbdf), and
    //    clicking Social again closes it (+ UI_whoosh, 0x50fb7f).
    hud.controls.panel = Some(Panel::Needs);
    hud.draw(
        lot.world(),
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    let _ = hud.take_sounds();
    let hunger_rect = hud
        .items()
        .iter()
        .find(|i| {
            i.command
                == Some(Command::Help(Help::Need {
                    pet: false,
                    index: 0,
                }))
        })
        .expect("Hunger hitbox")
        .rect;
    let social_rect = hud
        .items()
        .iter()
        .find(|i| {
            i.command
                == Some(Command::Help(Help::Need {
                    pet: false,
                    index: 5,
                }))
        })
        .expect("Social hitbox")
        .rect;
    let center = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];

    assert_eq!(
        hud.press(center(hunger_rect), lot.world(), true),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 0
        }))
    );
    assert_eq!(
        hud.take_sounds(),
        [
            SoundEvent::Play {
                object: INTERFACE,
                name: CLICK.into(),
            },
            SoundEvent::Play {
                object: INTERFACE,
                name: WHOOSH.into(),
            }
        ]
    );
    assert_eq!(
        hud.press(center(social_rect), lot.world(), true),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 5
        }))
    );
    assert_eq!(
        hud.take_sounds(),
        [SoundEvent::Play {
            object: INTERFACE,
            name: CLICK.into(),
        }],
        "switching between open balloons replaces in place without UI_whoosh"
    );
    assert_eq!(
        hud.press(center(social_rect), lot.world(), true),
        Some(Command::Help(Help::Need {
            pet: false,
            index: 5
        }))
    );
    assert_eq!(hud.controls.help, None);
    assert_eq!(
        hud.take_sounds(),
        [
            SoundEvent::Play {
                object: INTERFACE,
                name: CLICK.into(),
            },
            SoundEvent::Play {
                object: INTERFACE,
                name: WHOOSH.into(),
            }
        ]
    );

    // 2. Child Report Card on Cassandra (object 16): opens grade button ->
    //    Report Card balloon; switching selection to Mortimer closes the
    //    balloon on redraw and emits UI_whoosh; stale click rejected.
    let mut cass_world = lot.world().clone();
    let mortimer = cass_world.selected().expect("Mortimer selected");
    cass_world.objects.get_mut(&mortimer).unwrap().selected = false;
    cass_world.objects.get_mut(&16).unwrap().selected = true;
    hud.controls.panel = Some(Panel::Job);
    hud.draw(
        &cass_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    let _ = hud.take_sounds();
    let rc_btn = hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, Kind::ReportCardButton { .. }))
        .expect("Report Card grade button")
        .rect;
    // Stale press against Mortimer (Adult Job) must be ignored without WHOOSH.
    assert_eq!(hud.press(center(rc_btn), lot.world(), true), None);
    assert!(hud.take_sounds().is_empty());
    // Press against Cassandra opens Report Card balloon + WHOOSH.
    assert_eq!(
        hud.press(center(rc_btn), &cass_world, true),
        Some(Command::Help(Help::ReportCard))
    );
    assert_eq!(hud.controls.help, Some(Help::ReportCard));
    assert_eq!(hud.take_sounds().len(), 2);
    // Drawing with Mortimer selected closes Report Card balloon + WHOOSH.
    hud.draw(
        lot.world(),
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert_eq!(hud.controls.help, None);
    assert_eq!(hud.take_sounds().len(), 1);

    // 3. Superstar / Fame panel on Bella (object 18, unemployed): setting
    //    person.data[80] > 0 routes Job tab to Fame and opens Fame balloons.
    let mut fame_world = lot.world().clone();
    fame_world.objects.get_mut(&mortimer).unwrap().selected = false;
    let bella = fame_world.objects.get_mut(&18).unwrap();
    bella.selected = true;
    let bp = bella.person.as_mut().unwrap();
    bp.data[80] = 50; // FameScore > 0
    bp.data[81] = 4; // 2.0 stars ("Studio Fly")
    hud.controls.panel = Some(Panel::Job);
    hud.draw(
        &fame_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(hud.items().iter().any(|i| matches!(
        &i.kind,
        Kind::Fame {
            fame_level: 4,
            fame_title,
            ..
        } if fame_title == "Studio Fly"
    )));
    let fame_lvl_rect = hud
        .items()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::FameLevel(4))))
        .expect("Fame level button")
        .rect;
    let _ = hud.take_sounds();
    assert_eq!(
        hud.press(center(fame_lvl_rect), &fame_world, true),
        Some(Command::Help(Help::FameLevel(4)))
    );
    assert_eq!(hud.take_sounds().len(), 2);
    hud.draw(
        &fame_world,
        true,
        &opened.assets,
        &view,
        &Pace::default(),
        None,
        &mut canvas,
    );
    assert!(hud.items().iter().any(|i| matches!(
        &i.kind,
        Kind::Balloon(b) if b.title.starts_with("Studio Fly")
    )));
    // The open balloon takes no press of its own (`0x66bd68 -> 0x5dd85f`
    // hands it to the lot view), so a press on it over the lot is the
    // lot's, not the panel's. Hovering onto the balloon itself
    // (`0x51a0a2..0x51a0b5`, `0x51d312`) or outside the subpanel
    // (`0x51f1f2..0x51f3e5`, `0x51d2ee..0x51d329`) dismisses it with `UI_whoosh`.
    let balloon_rect = hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, Kind::Balloon(_)))
        .expect("Fame balloon")
        .rect;
    let _ = hud.take_sounds();
    // The balloon takes no press or move of its own: the lot's.
    assert!(sims_ui::hud::on_balloon(hud.items(), center(balloon_rect)));
    assert!(!hud.covers(center(balloon_rect)));
    assert_eq!(hud.controls.help, Some(Help::FameLevel(4)));
    assert!(hud.hover(center(balloon_rect)));
    assert_eq!(hud.controls.help, None);
    assert_eq!(
        hud.take_sounds(),
        [SoundEvent::Play {
            object: INTERFACE,
            name: WHOOSH.into(),
        }]
    );

    // 4. Moving the pointer onto the lot (`Game::hover`), leaving the window
    //    (`Game::leave`), or clicking directly on the lot (`Game::press`, both
    //    empty ground and an object that opens a pie menu) dismisses an open
    //    help balloon with `UI_whoosh`. At 1024x768 (`0x518f48`, `0x51f260`),
    //    the western subpanel spans x=520..1024 so hovering (650, 700) keeps
    //    Hunger open.
    game.resize([1024, 768]);
    game.render();
    let hunger_1024 = game
        .panel()
        .iter()
        .find_map(|i| {
            (i.command
                == Some(Command::Help(Help::Need {
                    pet: false,
                    index: 0,
                })))
            .then_some(i.rect)
        })
        .expect("Hunger hitbox at 1024x768");
    assert_eq!(hunger_1024.x, 520);
    game.press(center(hunger_1024));
    game.render();
    let _ = game.take_sounds();
    let _ = game.hover([650, 700]);
    assert!(game.take_sounds().is_empty());
    game.render();
    assert!(
        game.panel()
            .iter()
            .any(|i| matches!(&i.kind, Kind::Balloon(b) if b.title == "Hunger"))
    );
    // Moving onto the balloon itself dismisses it + WHOOSH.
    let balloon_1024 = game
        .panel()
        .iter()
        .find(|i| matches!(i.kind, Kind::Balloon(_)))
        .expect("Hunger balloon at 1024x768")
        .rect;
    assert!(game.hover(center(balloon_1024)));
    assert!(game.take_sounds().contains(&SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }));

    game.resize([800, 600]);
    game.render();
    let find_hunger = |game: &Game| {
        game.panel().iter().find_map(|i| {
            (i.command
                == Some(Command::Help(Help::Need {
                    pet: false,
                    index: 0,
                })))
            .then_some(i.rect)
        })
    };
    let need_rect = match find_hunger(&game) {
        Some(rect) => rect,
        None => {
            let toggle_rect = game
                .panel()
                .iter()
                .find(|i| i.command == Some(Command::TogglePanel))
                .expect("TogglePanel button")
                .rect;
            game.press(center(toggle_rect));
            game.render();
            find_hunger(&game).expect("Hunger hitbox on live Game")
        }
    };
    game.press(center(need_rect));
    game.render();
    assert!(
        game.panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    let _ = game.take_sounds();
    // Moving the pointer from the help control onto the lot dismisses it + WHOOSH.
    assert!(game.hover([10, 10]));
    assert!(game.take_sounds().contains(&SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }));
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    // Reopen balloon and leave the window: dismisses + WHOOSH.
    game.press(center(need_rect));
    game.render();
    let _ = game.take_sounds();
    assert!(game.leave());
    assert!(game.take_sounds().contains(&SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }));
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    // Reopen balloon and press empty lot directly: balloon closes + WHOOSH + redraw.
    game.press(center(need_rect));
    game.render();
    assert!(
        game.panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    let _ = game.take_sounds();
    assert!(game.under([10, 10]).is_none(), "[10, 10] is empty floor");
    let markers = |game: &Game| {
        game.lot()
            .world()
            .objects
            .iter()
            .filter(|(_, o)| o.guid == sims_vm::FLOOR_MARKER)
            .map(|(&id, _)| id)
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = markers(&game);
    let outcome = game.press([10, 10]);
    assert!(outcome.redraw);
    assert!(game.take_sounds().contains(&SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }));
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    // The press goes on to the lot as a floor press (`0x48cbec`): with a
    // person selected it puts down a Go Here marker and opens its pie menu.
    // While that menu is open it takes the next press (`0x5eb3d1`), so it is
    // closed with no pick, which removes the marker (`0x48d310`).
    let placed: Vec<u16> = markers(&game).difference(&before).copied().collect();
    assert_eq!(placed.len(), 1, "the floor press put down one marker");
    assert_eq!(
        game.menu().map(|m| m.object),
        Some(placed[0]),
        "the open pie menu is the marker's"
    );
    assert!(game.close_menu());
    assert_eq!(
        markers(&game),
        before,
        "a menu closed with no pick removes its marker"
    );
    // Reopen balloon and press a clickable lot object: balloon dismisses + WHOOSH
    // and the object's pie menu opens.
    game.press(center(need_rect));
    game.render();
    assert!(
        game.panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
    let _ = game.take_sounds();
    let object_pt = (100..700)
        .step_by(12)
        .flat_map(|x| (60..340).step_by(12).map(move |y| [x, y]))
        .find(|&pt| game.under(pt).is_some())
        .expect("a clickable object on the Goth lot");
    let outcome = game.press(object_pt);
    assert!(outcome.redraw);
    assert!(game.take_sounds().contains(&SoundEvent::Play {
        object: INTERFACE,
        name: WHOOSH.into(),
    }));
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );
}
