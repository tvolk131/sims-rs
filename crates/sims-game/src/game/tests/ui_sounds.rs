//! The interface sounds of the lot panels, as a table: every button the
//! panel lays out in every mode, and the mode keys, the pie menu and the
//! queue (the 1.91 sound audit's L2–L6, X1–X4, C1, C2). The open pack's
//! catalog has no items, so the Buy popup's whoosh (L7) is tested on the
//! install (`tests/integration/sound.rs`).
//!
//! A `cTSWinBtn` (`0x5e3844`) plays through its mask (`+0x150`, default 9,
//! `0x5e4855`): `UI_click` (event 1) when an enabled button is pressed
//! (`0x5e44a8`), `UI_error` (event 8) when a disabled one is
//! (`0x5e4486`); its other calls (events 2 and 4) are outside mask 9, so
//! nothing else sounds. The pause, speed and help buttons clear the mask
//! (`0x538d23..0x538fd7`). Keys press no button, so they never click.

use super::*;
use crate::hud::{CLICK, ERROR, PIE_APPEAR, PIE_HIGHLIGHT, PIE_SELECT, QUEUED, WHOOSH};
use sims_ui::command::{Camera, Command, OptionsTab, Panel};
use sims_ui::hud::{Item, Kind, id};

/// Where a row of the table is pressed from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// The mode, the panel expanded or collapsed.
    Mode(Mode, bool),
    /// The Options panel with a tab open.
    Tab(OptionsTab),
    /// Live Mode with the camera strip open.
    Camera,
}

/// What a row presses: the panel item with this command, or the
/// disabled button with this id.
#[derive(Debug, Clone, PartialEq)]
enum Target {
    Command(Command),
    Disabled(i32),
}

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    game
}

fn centre(item: &Item) -> [i32; 2] {
    [
        item.rect.x + item.rect.width / 2,
        item.rect.y + item.rect.height / 2,
    ]
}

/// Presses and lets go of the panel item that carries `command`.
fn press_command(game: &mut Game, command: &Command) {
    let at = centre(
        game.panel()
            .iter()
            .find(|i| i.command.as_ref() == Some(command))
            .unwrap_or_else(|| panic!("{command:?} is on the panel")),
    );
    game.press(at);
    game.release(at);
}

/// The open pack in `state`, drawn, its sounds forgotten.
fn open(state: State) -> Game {
    let mut game = open_pack();
    match state {
        State::Mode(mode, expanded) => {
            game.set_mode(mode);
            game.render();
            if !expanded {
                assert!(game.toggle_panel());
                game.render();
            }
            assert_eq!(game.hud.controls.expanded, expanded);
        }
        State::Tab(tab) => {
            game.set_mode(Mode::Options);
            game.render();
            press_command(&mut game, &Command::OpenOptionsTab(tab));
            game.render();
        }
        State::Camera => {
            press_command(&mut game, &Command::Camera(Camera::Photo));
            game.render();
            assert!(game.camera_strip_open());
        }
    }
    assert_eq!(
        game.mode(),
        match state {
            State::Mode(mode, _) => mode,
            State::Tab(_) => Mode::Options,
            State::Camera => Mode::Live,
        }
    );
    let _ = game.take_sounds();
    game
}

/// The interface sounds `game` played since the last call, but for the
/// speed moves (`0x53b7ea`, `speed_sounds.rs`).
fn heard(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|sound| match sound {
            sims_vm::SoundEvent::Play { name, object }
                if object == crate::hud::INTERFACE && !name.starts_with("UI_speed_") =>
            {
                Some(name)
            }
            _ => None,
        })
        .collect()
}

fn names(sounds: &[&str]) -> Vec<String> {
    sounds.iter().map(|&s| s.to_owned()).collect()
}

/// Every item a press can land on, by what the table calls it. The
/// needs meters' help areas are left out: they are help balloon triggers,
/// whose window classes the audit did not check, and they make no button
/// sound (`help_balloon_triggers_are_silent`).
fn pressables(game: &Game) -> Vec<(Target, [i32; 2])> {
    game.panel()
        .iter()
        .filter(|item| match &item.kind {
            Kind::Button { .. }
            | Kind::Toggle { .. }
            | Kind::Portrait { .. }
            | Kind::Pause { .. }
            | Kind::Slider { .. } => true,
            Kind::Area => item.command == Some(Command::OpenBudget),
            _ => false,
        })
        .map(|item| {
            let target = match (&item.command, &item.kind) {
                (Some(command), _) => Target::Command(command.clone()),
                (None, Kind::Button { id, .. }) => Target::Disabled(*id),
                (None, kind) => panic!("{kind:?} without a command"),
            };
            (target, centre(item))
        })
        .collect()
}

/// The table: for `state`, every item the panel lays out and what its
/// press plays.
fn table(state: State) -> Vec<(Target, Vec<String>)> {
    use Target::{Command as C, Disabled as D};
    let click = || names(&[CLICK]);
    let expand = || names(&[CLICK, WHOOSH]);
    let silent = Vec::new;
    let expanded = !matches!(state, State::Mode(_, false));
    let mut rows = vec![
        // The cluster (`+0xd8..+0x114`, handler `0x53a2c3`): C1.
        (C(Command::Camera(Camera::RotateRight)), click()),
        (C(Command::Camera(Camera::RotateLeft)), click()),
        (C(Command::Camera(Camera::ZoomIn)), click()),
        (C(Command::Camera(Camera::FloorDown)), click()),
        (C(Command::Camera(Camera::Roof)), click()),
        (
            C(Command::Camera(Camera::Walls(sims_ui::command::Walls::Up))),
            click(),
        ),
        (
            C(Command::Camera(Camera::Walls(
                sims_ui::command::Walls::Cutaway,
            ))),
            click(),
        ),
        (
            C(Command::Camera(Camera::Walls(
                sims_ui::command::Walls::Down,
            ))),
            click(),
        ),
        // Zoomed all the way out and on the only floor, these two are
        // disabled: event 8 (`0x5e4486`).
        (D(id::ZOOM_OUT), names(&[ERROR])),
        (D(id::FLOOR_UP), names(&[ERROR])),
        // Mask 0: pause, the speeds and help make no button sound.
        (C(Command::TogglePause), silent()),
        (C(Command::SetSpeed(Speed::Normal)), silent()),
        (C(Command::SetSpeed(Speed::Fast)), silent()),
        (C(Command::SetSpeed(Speed::Ultra)), silent()),
        (C(Command::OpenHelp), silent()),
        // The money box (`+0x108`, enabled at `0x5390e2`) clicks, and the
        // Budget dialog it opens whooshes.
        (C(Command::OpenBudget), names(&[CLICK, WHOOSH])),
    ];
    // The mode buttons. A collapsed panel expands first (`0x4cfc75(0,
    // 0)`), which whooshes (`0x4cfca6`); the press clicks either way.
    let mode_button = |rows: &mut Vec<(Target, Vec<String>)>, command: Command| {
        rows.push((C(command), if expanded { click() } else { expand() }));
    };
    let current = match state {
        State::Mode(mode, _) => mode,
        State::Tab(_) => Mode::Options,
        State::Camera => Mode::Live,
    };
    // The Live button: in Live Mode it is the collapse button; in Camera
    // Mode it goes back to Live Mode, the panel as it is.
    mode_button(
        &mut rows,
        if current == Mode::Live {
            Command::TogglePanel
        } else {
            Command::SetMode(Mode::Live)
        },
    );
    mode_button(
        &mut rows,
        if current == Mode::Buy {
            Command::BuyToggleSort
        } else {
            Command::SetMode(Mode::Buy)
        },
    );
    // The Build button in Build Mode, and the Options button in Options
    // Mode, set their own mode (`0x4cea5d`), which returns at once: they
    // only click, or expand a collapsed panel.
    mode_button(
        &mut rows,
        if current == Mode::Build {
            Command::TogglePanel
        } else {
            Command::SetMode(Mode::Build)
        },
    );
    mode_button(&mut rows, Command::SetMode(Mode::Options));
    // The camera button opens the strip, expanding the panel first
    // (`0x53a54d..0x53a55e`); in Camera Mode it is a no-op that clicks.
    mode_button(&mut rows, Command::Camera(Camera::Photo));
    match state {
        State::Mode(Mode::Live, true) | State::Camera => {
            // In Camera Mode the strip covers the live panel's buttons,
            // and the strip's own buttons are not wired to sounds yet.
            let strip = if state == State::Camera {
                silent()
            } else {
                click()
            };
            // A portrait clicks as a button, then selects with a click of
            // its own (`0x4cfa51`).
            let portrait = if state == State::Camera {
                silent()
            } else {
                names(&[CLICK, CLICK])
            };
            for sim in [21, 22] {
                rows.push((C(Command::Select { sim }), portrait.clone()));
            }
            for panel in [
                Panel::Needs,
                Panel::Interests,
                Panel::Relationships,
                Panel::Personality,
                Panel::Job,
                Panel::Gifts,
                Panel::House,
            ] {
                rows.push((C(Command::OpenPanel(panel)), strip.clone()));
            }
        }
        State::Mode(Mode::Options, true) | State::Tab(_) => {
            use sims_ui::command::OptionsAction as A;
            // The actions click at their press and act at their release.
            for action in [A::Neighborhood, A::Save, A::Quit] {
                rows.push((C(Command::OptionsAction(action)), click()));
            }
            for tab in [OptionsTab::Graphics, OptionsTab::Sound, OptionsTab::Play] {
                rows.push((C(Command::OpenOptionsTab(tab)), click()));
            }
        }
        _ => {}
    }
    match state {
        State::Tab(OptionsTab::Graphics) => {
            use sims_ui::command::{DetailLevel as L, OptionsRadio as R, OptionsToggle as T};
            for toggle in [T::Shadows, T::Lighting, T::InterfaceEffects] {
                rows.push((C(Command::ToggleOption(toggle)), click()));
            }
            for radio in [R::TerrainDetail, R::CharacterDetail] {
                for level in [L::Low, L::Med, L::High] {
                    rows.push((C(Command::SetDetail { radio, level }), click()));
                }
            }
        }
        State::Tab(OptionsTab::Sound) => {
            // A `cTSWinSlider`, not a button: no button sound.
            for channel in [VolumeChannel::Fx, VolumeChannel::Music, VolumeChannel::Vox] {
                rows.push((C(Command::SetVolume { channel, step: 10 }), silent()));
            }
        }
        State::Tab(OptionsTab::Play) => {
            use sims_ui::command::OptionsToggle as T;
            for toggle in [
                T::AutoCentering,
                T::FreeWill,
                T::EdgeScrolling,
                T::SimInBackground,
                T::QuickTips,
                T::AutoSnapshot,
                T::LivePip,
                T::ExportHtml,
            ] {
                rows.push((C(Command::ToggleOption(toggle)), click()));
            }
            rows.push((
                C(Command::OptionsAction(
                    sims_ui::command::OptionsAction::TutorialReset,
                )),
                click(),
            ));
        }
        _ => {}
    }
    rows
}

const STATES: [State; 12] = [
    State::Mode(Mode::Live, true),
    State::Mode(Mode::Live, false),
    State::Mode(Mode::Buy, true),
    State::Mode(Mode::Buy, false),
    State::Mode(Mode::Build, true),
    State::Mode(Mode::Build, false),
    State::Mode(Mode::Options, true),
    State::Mode(Mode::Options, false),
    State::Tab(OptionsTab::Graphics),
    State::Tab(OptionsTab::Sound),
    State::Tab(OptionsTab::Play),
    State::Camera,
];

#[test]
fn every_panel_press_plays_its_table_row() {
    let mut pressed = 0;
    for state in STATES {
        let laid_out = pressables(&open(state));
        let rows = table(state);
        let targets = |list: Vec<Target>| {
            let mut list: Vec<String> = list.iter().map(|t| format!("{t:?}")).collect();
            list.sort();
            list
        };
        assert_eq!(
            targets(laid_out.iter().map(|(t, _)| t.clone()).collect()),
            targets(rows.iter().map(|(t, _)| t.clone()).collect()),
            "{state:?}: the table lists every item the panel lays out"
        );
        for (target, at) in laid_out {
            let mut game = open(state);
            game.press(at);
            let mut sounds = heard(&mut game);
            game.release(at);
            game.render();
            let after = heard(&mut game);
            // A button sounds at its press (`0x5e4478`): nothing clicks or
            // errors at the release.
            assert!(
                !after.iter().any(|s| s == CLICK || s == ERROR),
                "{state:?} {target:?}: {after:?} after the press"
            );
            sounds.extend(after);
            let expected = &rows.iter().find(|(t, _)| *t == target).unwrap().1;
            assert_eq!(&sounds, expected, "{state:?} {target:?}");
            pressed += 1;
        }
    }
    assert!(pressed > 200, "{pressed} presses");
}

/// The needs meters' help areas open a balloon (`UI_whoosh`) and make no
/// button sound.
#[test]
fn help_balloon_triggers_are_silent() {
    let game = open(State::Mode(Mode::Live, true));
    let areas: Vec<[i32; 2]> = game
        .panel()
        .iter()
        .filter(|i| matches!(i.command, Some(Command::Help(_))))
        .map(centre)
        .collect();
    assert_eq!(areas.len(), 8, "the eight needs");
    for at in areas {
        let mut game = open(State::Mode(Mode::Live, true));
        game.press(at);
        game.release(at);
        game.render();
        let played = heard(&mut game);
        assert!(
            !played.iter().any(|n| n == CLICK || n == ERROR),
            "{at:?}: {played:?}"
        );
    }
}

/// X1: a mode button laid out enabled whose mode has since been locked
/// is the disabled button it now is: `UI_error` (`0x5e4486`), no click.
#[test]
fn a_stale_mode_button_errors_without_a_click() {
    for (state, command) in [
        (State::Mode(Mode::Live, true), Command::SetMode(Mode::Buy)),
        (State::Mode(Mode::Live, true), Command::SetMode(Mode::Build)),
        (State::Mode(Mode::Buy, true), Command::BuyToggleSort),
        (State::Mode(Mode::Build, true), Command::TogglePanel),
    ] {
        let mut game = open(state);
        game.hud.set_emergency_override(true);
        press_command(&mut game, &command);
        game.render();
        assert_eq!(heard(&mut game), names(&[ERROR]), "{state:?} {command:?}");
        assert_eq!(
            game.mode(),
            match state {
                State::Mode(mode, _) => mode,
                _ => unreachable!(),
            }
        );
    }
}

/// A key, where it is pressed, its press, and what it plays.
type KeyRow = (&'static str, State, fn(&mut Game), &'static [&'static str]);

/// X2–X4, C2: keys press no button, so they never click; a key that
/// expands the panel whooshes (`0x4cfc75(0, 0)`, `0x4cfca6`).
#[test]
fn the_keys_never_click_and_whoosh_only_when_they_expand() {
    let keys: [KeyRow; 22] = [
        // F1: Live Mode's collapse and expand, and Camera Mode's close.
        (
            "F1",
            State::Mode(Mode::Live, true),
            |g| g.hotkey_mode(Mode::Live),
            &[],
        ),
        (
            "F1",
            State::Mode(Mode::Live, false),
            |g| g.hotkey_mode(Mode::Live),
            &[WHOOSH],
        ),
        ("F1", State::Camera, |g| g.hotkey_mode(Mode::Live), &[]),
        (
            "F1",
            State::Mode(Mode::Buy, true),
            |g| g.hotkey_mode(Mode::Live),
            &[],
        ),
        // F2: Buy Mode, or its sort (`0x4cf3af` plays nothing).
        (
            "F2",
            State::Mode(Mode::Live, true),
            |g| g.hotkey_mode(Mode::Buy),
            &[],
        ),
        (
            "F2",
            State::Mode(Mode::Live, false),
            |g| g.hotkey_mode(Mode::Buy),
            &[WHOOSH],
        ),
        (
            "F2",
            State::Mode(Mode::Buy, true),
            |g| g.hotkey_mode(Mode::Buy),
            &[],
        ),
        (
            "F2",
            State::Mode(Mode::Buy, false),
            |g| g.hotkey_mode(Mode::Buy),
            &[WHOOSH],
        ),
        // F3 and F5.
        (
            "F3",
            State::Mode(Mode::Live, true),
            |g| g.hotkey_mode(Mode::Build),
            &[],
        ),
        (
            "F3",
            State::Mode(Mode::Live, false),
            |g| g.hotkey_mode(Mode::Build),
            &[WHOOSH],
        ),
        (
            "F3",
            State::Mode(Mode::Build, true),
            |g| g.hotkey_mode(Mode::Build),
            &[],
        ),
        (
            "F3",
            State::Mode(Mode::Build, false),
            |g| g.hotkey_mode(Mode::Build),
            &[WHOOSH],
        ),
        (
            "F5",
            State::Mode(Mode::Live, true),
            |g| g.hotkey_mode(Mode::Options),
            &[],
        ),
        (
            "F5",
            State::Mode(Mode::Live, false),
            |g| g.hotkey_mode(Mode::Options),
            &[WHOOSH],
        ),
        (
            "F5",
            State::Mode(Mode::Options, true),
            |g| g.hotkey_mode(Mode::Options),
            &[],
        ),
        // F4 opens the camera strip, expanding the panel first.
        (
            "F4",
            State::Mode(Mode::Live, true),
            |g| {
                let _ = g.open_camera_strip();
            },
            &[],
        ),
        (
            "F4",
            State::Mode(Mode::Live, false),
            |g| {
                let _ = g.open_camera_strip();
            },
            &[WHOOSH],
        ),
        // F10.
        (
            "F10",
            State::Mode(Mode::Live, true),
            |g| {
                let _ = g.toggle_panel();
            },
            &[],
        ),
        (
            "F10",
            State::Mode(Mode::Live, false),
            |g| {
                let _ = g.toggle_panel();
            },
            &[WHOOSH],
        ),
        // C2: the camera keys.
        (
            "<",
            State::Mode(Mode::Live, true),
            |g| {
                let _ = g.apply(Move::Rotate(true));
            },
            &[],
        ),
        (
            "+",
            State::Mode(Mode::Live, true),
            |g| {
                let _ = g.apply(Move::ZoomIn);
            },
            &[],
        ),
        (
            "Home",
            State::Mode(Mode::Live, true),
            |g| {
                let _ = g.step_walls(true);
            },
            &[],
        ),
    ];
    for (key, state, press, expected) in keys {
        let mut game = open(state);
        press(&mut game);
        game.render();
        assert_eq!(heard(&mut game), names(expected), "{key} in {state:?}");
    }
}

/// The interface clock `game` reads, moved on by `ms`.
fn later(game: &mut Game, ms: u64) {
    game.clock_us += ms * 1_000;
}

/// A point on the label `text` of the open pie.
fn label(game: &Game, n: usize) -> [i32; 2] {
    let labels = game.menu().expect("an open pie").labels();
    let (_, r) = labels.get(n).expect("the entry is shown");
    [r.x + r.width / 2, r.y + r.height / 2]
}

/// Opens object `object`'s pie with a press and release on it.
fn open_pie_on(game: &mut Game, object: u16) {
    let at = (40..420)
        .step_by(2)
        .flat_map(|y| (20..780).step_by(2).map(move |x| [x, y]))
        .find(|&at| game.under(at) == Some(object))
        .expect("the object is on screen");
    game.hover(at);
    game.press(at);
    game.release(at);
    game.render();
}

/// L5, L2, L3: the pie appears, highlights an entry the pointer moves
/// onto, and selects; a pick the lot takes queues (`0x4d2cb7`) and its
/// new icon queues again (`0x4d2cfd`).
#[test]
fn the_pie_appears_highlights_selects_and_queues() {
    let mut game = open_pack();
    let _ = game.take_sounds();
    // Object 13 offers three entries.
    open_pie_on(&mut game, 13);
    assert_eq!(heard(&mut game), names(&[PIE_APPEAR]));
    let (first, second) = (label(&game, 0), label(&game, 1));
    game.hover(first);
    assert_eq!(heard(&mut game), names(&[PIE_HIGHLIGHT]));
    // The same entry again, then the dead zone, play nothing
    // (`0x5eb598` sounds only a new entry).
    game.hover([first[0] + 1, first[1]]);
    assert_eq!(heard(&mut game), Vec::<String>::new());
    game.hover(second);
    assert_eq!(heard(&mut game), names(&[PIE_HIGHLIGHT]));
    game.press(second);
    game.release(second);
    game.render();
    assert_eq!(heard(&mut game), names(&[PIE_SELECT, QUEUED, QUEUED]));
    assert!(game.menu().is_none());
    // The icon is up: later frames play nothing more.
    assert_eq!(game.run(1), 1);
    game.render();
    assert_eq!(heard(&mut game), Vec::<String>::new());
}

/// L5: a submenu opening, and the first menu shown again on the way
/// back, each show the menu window again (`0x48da4f`, `0x48db38` →
/// `0x48d8d0`; vtable `+0x254`), which plays its appear sound
/// (`0x5eba1b`).
#[test]
fn a_submenu_and_the_way_back_each_appear() {
    let mut game = open_pack();
    let person = game.local_selected_sim().expect("a selected Sim");
    let entries = ["Read", "Study/Cooking", "Study/Mechanical"]
        .iter()
        .enumerate()
        .map(|(n, label)| menu::Entry {
            menu: u32::try_from(n).unwrap(),
            label: (*label).into(),
            action: None,
        })
        .collect();
    let at = [400, 300];
    game.hud.menu = Some(menu::Menu::new(
        person,
        13,
        entries,
        at,
        &game.hud.art,
        [800, 600],
    ));
    game.release(at);
    let _ = heard(&mut game);
    let study = label(&game, 1);
    game.hover(study);
    game.press(study);
    let _ = heard(&mut game);
    game.release(study);
    assert_eq!(heard(&mut game), names(&[PIE_APPEAR]), "the submenu");
    let pie = game.menu().expect("the pie");
    assert_ne!(pie.active_center(), pie.main_center(), "a submenu is open");
    let back = pie.active_center().expect("the submenu's middle");
    game.hover(back);
    game.press(back);
    let _ = heard(&mut game);
    game.release(back);
    assert_eq!(heard(&mut game), names(&[PIE_APPEAR]), "the way back");
    let pie = game.menu().expect("the pie");
    assert_eq!(pie.active_center(), pie.main_center(), "the first menu");
    // Tab pages the menu and runs it again (`0x48dac2` -> `0x48d8d0`).
    assert!(game.pie_key(crate::game::PieKey::Tab).is_some());
    assert_eq!(heard(&mut game), names(&[PIE_APPEAR]), "Tab");
    // Escape at a submenu's middle goes back (`0x48daf4` -> `0x48db38`).
    let study = label(&game, 1);
    game.hover(study);
    game.press(study);
    game.release(study);
    let _ = heard(&mut game);
    let pie = game.menu().expect("the pie");
    assert_ne!(pie.active_center(), pie.main_center(), "a submenu again");
    let middle = pie.active_center().expect("the submenu's middle");
    game.hover(middle);
    let _ = heard(&mut game);
    assert!(game.pie_key(crate::game::PieKey::Escape).is_some());
    assert_eq!(heard(&mut game), names(&[PIE_APPEAR]), "Escape back");
    let pie = game.menu().expect("the pie");
    assert_eq!(pie.active_center(), pie.main_center(), "the first menu");
}

/// L3: the queue shows only in Live Mode, so an action queued while it is
/// hidden sounds its new icon when it first shows, not before.
#[test]
fn a_queue_icon_sounds_when_it_first_shows() {
    let mut game = open_pack();
    let person = game.local_selected_sim().expect("a selected Sim");
    open_pie_on(&mut game, 13);
    let entry = game.menu().expect("the pie").entries[1].clone();
    game.close_menu();
    game.render();
    game.set_mode(Mode::Options);
    game.render();
    let _ = heard(&mut game);
    game.order(person, 13, &entry);
    assert_eq!(heard(&mut game), names(&[QUEUED]), "the pick queues");
    game.render();
    assert_eq!(heard(&mut game), Vec::<String>::new(), "the icon is hidden");
    game.set_mode(Mode::Live);
    game.render();
    let queued = heard(&mut game).iter().filter(|s| *s == QUEUED).count();
    assert_eq!(queued, 1, "the icon shows");
}

/// L4: a pick the lot refuses plays `UI_error`, at most once in 400 ms
/// of the interface clock (`0x48de48` → `0x492a72`).
#[test]
fn a_refused_pick_errors_once_in_400_ms() {
    let mut game = open_pack();
    let person = game.local_selected_sim().expect("a selected Sim");
    let refuse = |game: &mut Game| {
        let entry = menu::Entry {
            menu: 9_999,
            label: "Nothing".into(),
            action: None,
        };
        game.order(person, 13, &entry);
        heard(game)
    };
    later(&mut game, 1_000);
    assert_eq!(refuse(&mut game), names(&[ERROR]));
    later(&mut game, 400);
    assert_eq!(refuse(&mut game), Vec::<String>::new(), "400 ms on");
    later(&mut game, 1);
    assert_eq!(refuse(&mut game), names(&[ERROR]), "401 ms on");
    assert_eq!(refuse(&mut game), Vec::<String>::new(), "at once");
}
