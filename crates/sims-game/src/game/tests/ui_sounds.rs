//! The interface sounds of the lot panels, as a table: every button the
//! panel lays out in every mode, and the mode keys, the pie menu and the
//! queue (the 1.91 sound audit's L2–L6, X1–X4, C1, C2). The open pack's
//! Buy catalog has no items, so the Buy popup's whoosh (L7) is tested on
//! the install (`tests/integration/sound.rs`). The Build popup's is tested
//! here, on the built-in floors and the Roof controls.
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
    let mut game = open_pack_drawn();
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
pub(super) fn heard(game: &mut Game) -> Vec<String> {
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

pub(super) fn names(sounds: &[&str]) -> Vec<String> {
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
    let floor_up =
        if state == State::Mode(Mode::Build, true) || state == State::Mode(Mode::Build, false) {
            // Build Mode lets the view go up over the starter house's closed
            // rooms, which can hold an upper floor.
            (C(Command::Camera(Camera::FloorUp)), click())
        } else {
            // On the only floor, outside Build Mode, it is disabled like Zoom
            // Out.
            (D(id::FLOOR_UP), names(&[ERROR]))
        };
    let mut rows = vec![
        floor_up,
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
        // Zoomed all the way out, Zoom Out is disabled: event 8
        // (`0x5e4486`).
        (D(id::ZOOM_OUT), names(&[ERROR])),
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
            // In Camera Mode the strip covers the live panel's buttons: the
            // press lands on the strip, and sounds as what is there does
            // ([`STRIP`]).
            let strip = if state == State::Camera {
                names(&[STRIP])
            } else {
                click()
            };
            // A portrait clicks as a button, then selects with a click of
            // its own (`0x4cfa51`).
            let portrait = if state == State::Camera {
                names(&[STRIP])
            } else {
                names(&[CLICK, CLICK])
            };
            // The open pack's two Sims, loaded after its 21 pieces of
            // furniture, its doorways' four two-tile archways and its five
            // windows.
            for sim in [35, 36] {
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

/// A table row for an item under the camera strip: the press sounds as
/// the strip's button there ([`strip_sound`]).
const STRIP: &str = "<the camera strip>";

/// What a press at `at` on the open camera strip plays: a click on an
/// enabled button, an error on a disabled one (the album without one,
/// Custom while another size is chosen), nothing between the buttons.
fn strip_sound(game: &Game, at: [i32; 2]) -> Vec<String> {
    use sims_ui::camera::{CameraButton, SnapshotSize};
    let state = game.hud.camera_state();
    let layout = game.hud.camera_layout().expect("the strip is laid out");
    match layout.hit(at[0], at[1]) {
        None => Vec::new(),
        Some(CameraButton::ViewAlbum) if !state.album_enabled => names(&[ERROR]),
        Some(CameraButton::Custom) if state.size != SnapshotSize::Custom => names(&[ERROR]),
        Some(_) => names(&[CLICK]),
    }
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
            let mut expected = rows.iter().find(|(t, _)| *t == target).unwrap().1.clone();
            if expected == names(&[STRIP]) {
                expected = strip_sound(&game, at);
            }
            assert_eq!(sounds, expected, "{state:?} {target:?}");
            pressed += 1;
        }
    }
    assert!(pressed > 200, "{pressed} presses");
}

/// The needs meters' help areas are `cWinMotive` buttons (a `cTSWinBtn`
/// with mask 9): the press clicks (`0x5e44a8`), then the balloon
/// opens (`UI_whoosh`).
#[test]
fn help_balloon_triggers_click_once() {
    let game = open(State::Mode(Mode::Live, true));
    let areas: Vec<[i32; 2]> = game
        .panel()
        .iter()
        .filter(|i| matches!(i.command, Some(Command::Help(_))))
        .map(centre)
        .collect();
    assert_eq!(areas.len(), 8, "the eight needs");
    for &at in &areas {
        let mut game = open(State::Mode(Mode::Live, true));
        game.press(at);
        assert_eq!(heard(&mut game), names(&[CLICK, WHOOSH]), "{at:?}");
        game.release(at);
        game.render();
        assert!(heard(&mut game).is_empty(), "{at:?}: the release");
    }
    // A trigger laid out before the strip collapsed (`F10`) is gone: its
    // press plays nothing.
    let mut game = open(State::Mode(Mode::Live, true));
    assert!(game.toggle_panel());
    let _ = heard(&mut game);
    game.press(areas[0]);
    game.release(areas[0]);
    assert!(heard(&mut game).is_empty(), "a stale trigger");
}

/// Each Options help label is a plain `cTSWinBtn` toggle with mask 9
/// (`0x514578`, `0x514867`, `0x515067`, `0x5155c3`, `0x515b88`): the press
/// clicks (`0x5e44a8`), and then the panel opens the balloon, whooshing
/// (`0x50fa95`), or closes it when its own label is pressed again
/// (`0x516732` → `0x50fb7f`, whooshing). Another label swaps the balloon
/// in place (`0x50fab1`): only the click.
#[test]
fn options_help_labels_click_and_then_open_or_close_the_balloon() {
    let labels = |game: &Game| -> Vec<(Command, [i32; 2])> {
        game.panel()
            .iter()
            .filter(|i| matches!(i.command, Some(Command::OptionsHelp(_))))
            .map(|i| (i.command.clone().unwrap(), centre(i)))
            .collect()
    };
    let mut pressed = 0;
    for tab in [OptionsTab::Graphics, OptionsTab::Sound, OptionsTab::Play] {
        let all = labels(&open(State::Tab(tab)));
        assert!(all.len() >= 3, "{tab:?}: {} labels", all.len());
        for (command, at) in &all {
            let mut game = open(State::Tab(tab));
            game.press(*at);
            assert_eq!(heard(&mut game), names(&[CLICK, WHOOSH]), "{command:?}");
            game.release(*at);
            game.render();
            assert!(heard(&mut game).is_empty(), "{command:?}: the release");
            assert!(game.hud.controls.options.help.is_some(), "{command:?}");
            // The same label again closes the balloon.
            game.press(*at);
            assert_eq!(
                heard(&mut game),
                names(&[CLICK, WHOOSH]),
                "{command:?}: the close"
            );
            game.release(*at);
            assert!(game.hud.controls.options.help.is_none(), "{command:?}");
            pressed += 1;
        }
        // A second label while the first's balloon is open swaps it.
        let mut game = open(State::Tab(tab));
        game.press(all[0].1);
        game.release(all[0].1);
        game.render();
        let _ = heard(&mut game);
        game.press(all[1].1);
        assert_eq!(heard(&mut game), names(&[CLICK]), "{tab:?}: the swap");
        game.release(all[1].1);
        assert_eq!(
            game.hud.controls.options.help.map(Command::OptionsHelp),
            Some(all[1].0.clone())
        );
    }
    assert!(pressed >= 10, "{pressed} labels");
}

/// An Options help label laid out before the strip collapsed (`F10`),
/// before another tab opened or before the mode changed is gone: its
/// press neither clicks nor opens a balloon.
#[test]
fn a_stale_options_help_label_is_silent() {
    let label = |game: &Game| {
        centre(
            game.panel()
                .iter()
                .find(|i| matches!(i.command, Some(Command::OptionsHelp(_))))
                .expect("a help label"),
        )
    };
    let stale = |game: &mut Game, at: [i32; 2], why: &str| {
        let _ = heard(game);
        game.press(at);
        game.release(at);
        assert!(heard(game).is_empty(), "{why}");
        assert!(game.hud.controls.options.help.is_none(), "{why}");
    };

    let mut game = open(State::Tab(OptionsTab::Graphics));
    let at = label(&game);
    assert!(game.toggle_panel());
    stale(&mut game, at, "collapsed");

    let mut game = open(State::Tab(OptionsTab::Graphics));
    let at = label(&game);
    press_command(&mut game, &Command::OpenOptionsTab(OptionsTab::Sound));
    assert_eq!(game.hud.controls.options.tab, Some(OptionsTab::Sound));
    stale(&mut game, at, "another tab");

    let mut game = open(State::Tab(OptionsTab::Graphics));
    let at = label(&game);
    game.set_mode(Mode::Live);
    stale(&mut game, at, "another mode");

    // Drawn again on its own tab, the label clicks once more.
    let mut game = open(State::Tab(OptionsTab::Graphics));
    let at = label(&game);
    assert!(game.toggle_panel());
    game.render();
    assert!(game.toggle_panel());
    game.render();
    let _ = heard(&mut game);
    game.press(at);
    assert_eq!(heard(&mut game), names(&[CLICK, WHOOSH]), "redrawn");
}

/// Every Options control (the Neighborhood, Save and Quit buttons, the tab
/// buttons, the checkboxes, the detail radios, the volume sliders, Reset
/// Tutorial and the help labels) laid out before the strip collapsed
/// (`F10`) or the mode changed is gone, and so is a subpanel control laid
/// out before another tab opened. Its press neither clicks nor acts: no
/// setting, tab or balloon changes, no action button is held for its
/// release, and no slider captures a drag.
#[test]
fn every_stale_options_control_is_silent_and_inert() {
    use sims_ui::command::OptionsAction as A;
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Stale {
        Collapsed,
        AnotherTab(OptionsTab),
        AnotherMode,
    }
    // Whether the control sits on one tab's subpanel rather than on the
    // panel whatever tab is open.
    let on_subpanel = |command: &Command| match command {
        Command::OpenOptionsTab(_) => false,
        Command::OptionsAction(action) => *action == A::TutorialReset,
        _ => true,
    };
    let mut pressed = 0;
    let tabs = [OptionsTab::Graphics, OptionsTab::Sound, OptionsTab::Play];
    for tab in tabs {
        let others = tabs
            .into_iter()
            .filter(|&t| t != tab)
            .map(Stale::AnotherTab);
        for stale in [Stale::Collapsed, Stale::AnotherMode]
            .into_iter()
            .chain(others)
        {
            let mut game = open(State::Tab(tab));
            let controls: Vec<(Command, [i32; 2])> = game
                .panel()
                .iter()
                .filter_map(|i| {
                    let command = i.command.clone()?;
                    matches!(
                        command,
                        Command::OpenOptionsTab(_)
                            | Command::ToggleOption(_)
                            | Command::SetDetail { .. }
                            | Command::SetVolume { .. }
                            | Command::OptionsAction(_)
                            | Command::OptionsHelp(_)
                    )
                    .then(|| (command, centre(i)))
                })
                .filter(|(command, _)| {
                    !matches!(stale, Stale::AnotherTab(_)) || on_subpanel(command)
                })
                .collect();
            assert!(controls.len() >= 4, "{tab:?} {stale:?}: {controls:?}");
            match stale {
                Stale::Collapsed => assert!(game.toggle_panel()),
                // A tab press relays the panel out at once
                // (`Game::command`), so the tab has to change before the
                // next draw some other way for a subpanel control to go
                // stale.
                Stale::AnotherTab(other) => game.hud.controls.options.tab = Some(other),
                // `Game::set_mode` relays the panel out at once too.
                Stale::AnotherMode => game.hud.controls.mode = Mode::Live,
            }
            let _ = heard(&mut game);
            let before = game.hud.controls.options;
            let mode = (game.hud.controls.mode, game.hud.controls.expanded);
            for (command, at) in controls {
                let why = format!("{tab:?} {stale:?} {command:?}");
                game.press(at);
                assert!(!game.hud.has_pointer_capture(), "{why}: held");
                // A slider drag would follow the pointer to the far end.
                game.hover([at[0] + 200, at[1]]);
                game.release([at[0] + 200, at[1]]);
                assert!(heard(&mut game).is_empty(), "{why}: heard");
                assert_eq!(game.hud.controls.options, before, "{why}: acted");
                assert_eq!(
                    (game.hud.controls.mode, game.hud.controls.expanded),
                    mode,
                    "{why}: the panel"
                );
                pressed += 1;
            }
        }
    }
    assert!(pressed >= 60, "{pressed} presses");
}

/// An Options control captured by a press that was not stale is let go
/// without acting when the panel goes stale before the release (`F10`, a
/// mode change, or another tab for Reset Tutorial and the sliders): no
/// action button fires, no slider moves, and the Saves and Co-op buttons
/// open nothing. Those two buttons also take no stale press.
#[test]
fn an_options_capture_gone_stale_before_its_release_does_not_act() {
    use sims_ui::command::{OptionsAction as A, VolumeChannel};
    let find = |game: &Game, command: &Command| {
        centre(
            game.panel()
                .iter()
                .find(|i| i.command.as_ref() == Some(command))
                .unwrap_or_else(|| panic!("{command:?} is on the panel")),
        )
    };
    let collapse = |game: &mut Game| assert!(game.toggle_panel());
    let leave = |game: &mut Game| game.hud.controls.mode = Mode::Live;
    let retab = |game: &mut Game| game.hud.controls.options.tab = Some(OptionsTab::Graphics);
    type Go = fn(&mut Game);
    let stale_ways: [(&str, Go); 2] = [("collapsed", collapse), ("another mode", leave)];

    // The action buttons: held at a fresh press, gone at the release.
    for (tab, action) in [
        (OptionsTab::Play, A::Neighborhood),
        (OptionsTab::Play, A::Save),
        (OptionsTab::Play, A::Quit),
        (OptionsTab::Play, A::TutorialReset),
    ] {
        let mut ways: Vec<(&str, Go)> = stale_ways.to_vec();
        if action == A::TutorialReset {
            ways.push(("another tab", retab));
        }
        for (why, go) in ways {
            let mut game = open(State::Tab(tab));
            let at = find(&game, &Command::OptionsAction(action));
            game.press(at);
            assert!(game.hud.has_pointer_capture(), "{action:?}: held");
            go(&mut game);
            assert_eq!(
                game.hud.release_options_action(Some(at)),
                (true, None),
                "{action:?} {why}"
            );
        }
        // Not stale, the same release acts.
        let mut game = open(State::Tab(tab));
        let at = find(&game, &Command::OptionsAction(action));
        game.press(at);
        assert_eq!(
            game.hud.release_options_action(Some(at)),
            (true, Some(Command::OptionsAction(action))),
            "{action:?}"
        );
    }

    // A slider: dragged and released at the far left, it would go to 0.
    let slider = |game: &Game| {
        game.panel()
            .iter()
            .find(|i| {
                matches!(
                    i.command,
                    Some(Command::SetVolume {
                        channel: VolumeChannel::Fx,
                        ..
                    })
                )
            })
            .map(|i| (centre(i), i.rect.x - 50))
            .expect("the Fx slider")
    };
    let mut ways: Vec<(&str, Go)> = stale_ways.to_vec();
    ways.push(("another tab", retab));
    for (why, go) in ways {
        let mut game = open(State::Tab(OptionsTab::Sound));
        let (at, left) = slider(&game);
        game.press(at);
        assert!(game.hud.dragging_slider(), "{why}");
        let before = game.hud.controls.options.sound;
        go(&mut game);
        game.hover([left, at[1]]);
        game.release([left, at[1]]);
        assert_eq!(game.hud.controls.options.sound, before, "{why}");
        assert!(!game.hud.dragging_slider(), "{why}");
    }
    let mut game = open(State::Tab(OptionsTab::Sound));
    let (at, left) = slider(&game);
    game.press(at);
    let before = game.hud.controls.options.sound;
    game.release([left, at[1]]);
    assert_ne!(
        game.hud.controls.options.sound, before,
        "a fresh drag moves"
    );

    // The Saves and Co-op buttons.
    for button in ["saves", "co-op"] {
        let rect = |game: &Game| {
            if button == "saves" {
                game.hud.options_saves_button_rect()
            } else {
                game.hud.options_coop_button_rect()
            }
            .expect("the button is laid out")
        };
        let opened = |outcome: &crate::Outcome| {
            if button == "saves" {
                outcome.open_save_manager
            } else {
                outcome.open_coop_lobby
            }
        };
        for (why, go) in stale_ways {
            // Pressed after the strip went stale.
            let mut game = open(State::Mode(Mode::Options, true));
            let r = rect(&game);
            let at = [r.x + r.width / 2, r.y + r.height / 2];
            go(&mut game);
            game.press(at);
            assert!(!game.hud.has_pointer_capture(), "{button} {why}: held");
            assert!(!opened(&game.release(at)), "{button} {why}: the press");
            // Held, then the strip went stale.
            let mut game = open(State::Mode(Mode::Options, true));
            game.press(at);
            assert!(game.hud.has_pointer_capture(), "{button} {why}");
            go(&mut game);
            assert!(!opened(&game.release(at)), "{button} {why}: the release");
        }
        let mut game = open(State::Mode(Mode::Options, true));
        let r = rect(&game);
        let at = [r.x + r.width / 2, r.y + r.height / 2];
        game.press(at);
        assert!(opened(&game.release(at)), "{button}: fresh");
    }
}

/// An inventory item is a `cWinGift` button: its press clicks and
/// selects. One laid out before the strip collapsed, or before another
/// panel opened, is gone: its press neither clicks nor selects.
#[test]
fn an_inventory_item_clicks_and_a_stale_one_is_silent() {
    use sims_ui::household::InventoryEntry;
    let gift = |game: &mut Game| {
        let item = Item {
            rect: sims_ui::frame::Rect::new(380, 200, 20, 20),
            kind: Kind::InventoryItem {
                entry: InventoryEntry {
                    kind: 0,
                    guid: 7,
                    count: 1,
                    name: String::new(),
                },
                selected: false,
            },
            command: Some(Command::SelectInventoryItem(Some(7))),
        };
        game.hud.items_mut().insert(0, item);
        [390, 210]
    };
    let mut game = open(State::Mode(Mode::Live, true));
    press_command(&mut game, &Command::OpenPanel(Panel::Gifts));
    game.render();
    let at = gift(&mut game);
    let _ = heard(&mut game);
    game.press(at);
    assert_eq!(heard(&mut game), names(&[CLICK]));
    assert_eq!(game.hud.controls.inventory_selected, Some(7));
    game.release(at);

    let at = gift(&mut game);
    assert!(game.toggle_panel());
    let _ = heard(&mut game);
    game.press(at);
    game.release(at);
    assert!(heard(&mut game).is_empty(), "collapsed");
    assert_eq!(game.hud.controls.inventory_selected, Some(7));

    assert!(game.toggle_panel());
    game.render();
    game.hud.controls.apply(&Command::OpenPanel(Panel::Needs));
    let at = gift(&mut game);
    let _ = heard(&mut game);
    game.press(at);
    game.release(at);
    assert!(heard(&mut game).is_empty(), "another panel");
    assert_eq!(game.hud.controls.inventory_selected, Some(7));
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
pub(super) fn later(game: &mut Game, ms: u64) {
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
    let mut game = open_pack_drawn();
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
    let mut game = open_pack_drawn();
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
    let mut game = open_pack_drawn();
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
    let mut game = open_pack_drawn();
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

/// The camera strip's buttons are `cTSWinBtn`s: each clicks at its press,
/// a disabled one (the album with no album, Custom while another size is
/// chosen) errors, and the release plays nothing (Batch 4).
#[test]
fn the_camera_strip_sounds_at_the_press() {
    use sims_ui::camera::CameraButton;
    let game = open(State::Camera);
    let buttons = game
        .hud
        .camera_layout()
        .expect("the strip is laid out")
        .buttons
        .clone();
    assert_eq!(buttons.len(), 8, "{buttons:?}");
    let mut errors = 0;
    for placement in buttons {
        let mut game = open(State::Camera);
        let r = placement.rect;
        let at = [r.x + r.width / 2, r.y + r.height / 2];
        let expected = strip_sound(&game, at);
        assert!(!expected.is_empty(), "{:?} is a button", placement.button);
        errors += usize::from(expected == names(&[ERROR]));
        game.press(at);
        assert_eq!(heard(&mut game), expected, "{:?}", placement.button);
        game.release(at);
        let after = heard(&mut game);
        assert!(
            !after.iter().any(|s| s == CLICK || s == ERROR),
            "{:?}: {after:?} at the release",
            placement.button
        );
        if placement.button == CameraButton::Small {
            assert_eq!(
                game.hud.camera_state().size,
                sims_ui::camera::SnapshotSize::Small,
                "the release still acts"
            );
        }
    }
    assert!(errors > 0, "the open pack has a disabled button");
}

/// The Buy and Build catalog strips' buttons and item cells are
/// `cTSWinBtn`s: the press clicks before the strip acts on it, and a
/// disabled button errors (Batch 4).
#[test]
fn the_catalog_strips_sound_at_the_press() {
    for mode in [Mode::Buy, Mode::Build] {
        let game = open(State::Mode(mode, true));
        let widgets: Vec<([i32; 2], bool)> = if mode == Mode::Buy {
            game.hud
                .buy_layout()
                .widgets
                .iter()
                .map(|w| {
                    let enabled = !matches!(
                        w.kind,
                        sims_ui::buy::BuyWidgetKind::Button { enabled: false, .. }
                    );
                    (
                        [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2],
                        enabled,
                    )
                })
                .collect()
        } else {
            game.hud
                .build_layout()
                .widgets
                .iter()
                .map(|w| {
                    let enabled = !matches!(
                        w.kind,
                        sims_ui::build::BuildWidgetKind::Button { enabled: false, .. }
                    );
                    (
                        [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2],
                        enabled,
                    )
                })
                .collect()
        };
        assert!(widgets.len() > 3, "{mode:?}: {widgets:?}");
        for (at, enabled) in widgets {
            let mut game = open(State::Mode(mode, true));
            game.press(at);
            let sounds = heard(&mut game);
            let first = if enabled { CLICK } else { ERROR };
            assert_eq!(
                sounds.first().map(String::as_str),
                Some(first),
                "{mode:?} {at:?}"
            );
            if !enabled {
                assert_eq!(sounds, names(&[ERROR]), "{mode:?} {at:?}");
            }
            game.release(at);
            let after = heard(&mut game);
            assert!(
                !after.iter().any(|s| s == CLICK || s == ERROR),
                "{mode:?} {at:?}: {after:?} at the release"
            );
        }
    }
}

/// Build Mode with `tool`, the camera moved so that lot point `fine`
/// (level 1) is drawn at the returned screen point.
pub(super) fn build_at(game: &mut Game, tool: BuildTool, fine: [i32; 2]) -> [i32; 2] {
    if game.hud.controls.mode != Mode::Build {
        game.set_mode(Mode::Build);
    }
    game.select_build_tool(tool);
    let at = lot_point(&game.view.camera, &game.lot_shape, [fine[0], fine[1], 1]);
    game.view.camera.origin[0] += 400 - at[0] - pick::ORIGIN_COLUMN;
    game.view.camera.origin[1] += 200 - at[1];
    let _ = heard(game);
    [400, 200]
}

/// The screen point of lot point `fine` (level 1) as the camera stands.
fn screen(game: &Game, fine: [i32; 2]) -> [i32; 2] {
    let at = lot_point(&game.view.camera, &game.lot_shape, [fine[0], fine[1], 1]);
    [at[0] + pick::ORIGIN_COLUMN, at[1]]
}

/// A vertex the Raise tool can raise, and its neighbour to the east.
pub(super) fn raisable(game: &Game) -> [i32; 2] {
    let world = game.lot.world();
    let prices = sims_vm::ToolPrices::default();
    let tiles = 3..i32::from(world.size) - 4;
    tiles
        .clone()
        .flat_map(|x| tiles.clone().map(move |y| [x, y]))
        .find(|&v| {
            let plan = sims_vm::plan_terrain_edit(world, v, v, TerrainMode::Raise, &prices);
            plan.valid && plan.affordable
        })
        .expect("an editable terrain vertex")
}

/// B2, B3: the terrain tools play no drag tool sound; a Raise or Lower
/// step plays `Ui_terrain_raise` or `Ui_terrain_lower` by the way the
/// ground went (`0x491f63..0x491f80`), Ctrl turning the tool around, and
/// the Level tool `Ui_terrain_level` (`0x485050`). Neither is limited.
#[test]
fn the_terrain_tools_sound_their_step() {
    use crate::hud::{TERRAIN_LEVEL, TERRAIN_LOWER, TERRAIN_RAISE};
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let point = build_at(&mut game, BuildTool::Terrain, v.map(|n| n * 16 + 1));
    // The press is silent; the step sounds once, at the release.
    let step = |game: &mut Game, subtool, ctrl: bool, from: [i32; 2]| {
        game.hud.build_state.terrain_subtool = subtool;
        game.ctrl_held = ctrl;
        game.press_build(from);
        assert_eq!(heard(game), Vec::<String>::new(), "at the press");
        let _ = game.hover_build(point);
        game.release_build(point);
        heard(game)
    };
    assert_eq!(
        step(&mut game, TerrainSubtool::Raise, false, point),
        names(&[TERRAIN_RAISE])
    );
    assert_eq!(
        step(&mut game, TerrainSubtool::Raise, false, point),
        names(&[TERRAIN_RAISE]),
        "not limited"
    );
    assert_eq!(
        step(&mut game, TerrainSubtool::Lower, false, point),
        names(&[TERRAIN_LOWER])
    );
    assert_eq!(
        step(&mut game, TerrainSubtool::Raise, true, point),
        names(&[TERRAIN_LOWER])
    );
    assert_eq!(
        step(&mut game, TerrainSubtool::Lower, true, point),
        names(&[TERRAIN_RAISE])
    );
    // Level from the untouched vertex to the east flattens the raised one.
    let east = screen(&game, [(v[0] + 1) * 16 + 1, v[1] * 16 + 1]);
    assert_eq!(
        step(&mut game, TerrainSubtool::Level, false, east),
        names(&[TERRAIN_LEVEL])
    );
}

/// A Raise step the ground floor cannot take (a wall, an object or the
/// slope holds the vertex) plays the tool's limited `UI_error` (`0x491fd4`) and no step sound.
#[test]
fn a_blocked_terrain_step_errs_once_in_400_ms() {
    let mut game = open_pack_drawn();
    let blocked = {
        let world = game.lot.world();
        let prices = sims_vm::ToolPrices::default();
        let tiles = 3..i32::from(world.size) - 4;
        tiles
            .clone()
            .flat_map(|x| tiles.clone().map(move |y| [x, y]))
            .find(|&v| !sims_vm::plan_terrain_edit(world, v, v, TerrainMode::Raise, &prices).valid)
            .expect("a vertex that cannot be raised")
    };
    let point = build_at(&mut game, BuildTool::Terrain, blocked.map(|n| n * 16 + 1));
    game.hud.build_state.terrain_subtool = TerrainSubtool::Raise;
    later(&mut game, 1_000);
    let step = |game: &mut Game| {
        game.press_build(point);
        let pressed = heard(game);
        let _ = game.hover_build(point);
        game.release_build(point);
        (pressed, heard(game))
    };
    assert_eq!(step(&mut game), (vec![], names(&[ERROR])));
    assert_eq!(step(&mut game), (vec![], vec![]), "at once");
    later(&mut game, 401);
    assert_eq!(step(&mut game), (vec![], names(&[ERROR])), "401 ms on");
}

/// M7: each tool plays its refusal through its own limiter: once in 400 ms
/// of the interface clock for that tool (`0x492a72`), whatever another
/// tool played.
#[test]
fn each_build_tool_errors_once_in_400_ms() {
    let mut game = open_pack_drawn();
    game.set_mode(Mode::Build);
    game.view.camera.level = 2;
    later(&mut game, 1_000);
    let refuse = |game: &mut Game, tool, at| {
        game.select_build_tool(tool);
        let _ = heard(game);
        let _ = game.press_build(at);
        game.build_drag = None;
        heard(game)
    };
    let up = [400, 220];
    assert_eq!(refuse(&mut game, BuildTool::Terrain, up), names(&[ERROR]));
    assert_eq!(
        refuse(&mut game, BuildTool::Terrain, up),
        Vec::<String>::new(),
        "at once"
    );
    later(&mut game, 400);
    assert_eq!(
        refuse(&mut game, BuildTool::Terrain, up),
        Vec::<String>::new(),
        "400 ms on"
    );
    later(&mut game, 1);
    assert_eq!(
        refuse(&mut game, BuildTool::Terrain, up),
        names(&[ERROR]),
        "401 ms on"
    );

    // Water and Pool refuse a dig the household cannot pay for with their
    // own limiters, just after Terrain's error (`0x48fa7b`, `0x498310`).
    game.view.camera.level = 1;
    let v = raisable(&game);
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.budget.funds = 0;
    game.restore(saved.with_world(world)).expect("restore");
    let prices = game.hud.tool_prices(&game.assets);
    {
        let world = game.lot.world();
        let water = sims_vm::plan_water_edit(world, v, v, WaterMode::Paint, &prices);
        let pool = sims_vm::plan_pool_edit(world, v, v, PoolMode::Dig, &prices);
        assert!(water.valid && !water.affordable, "{water:?}");
        assert!(pool.valid && !pool.affordable, "{pool:?}");
    }
    let at = build_at(&mut game, BuildTool::Water, v.map(|n| n * 16 + 8));
    let refuse_with = |game: &mut Game, sub, at| {
        game.select_build_tool(BuildTool::Water);
        game.hud.build_state.water_subtool = sub;
        let _ = heard(game);
        let _ = game.press_build(at);
        game.build_drag = None;
        heard(game)
    };
    assert_eq!(
        refuse_with(&mut game, WaterSubtool::Water, at),
        names(&[ERROR]),
        "another tool"
    );
    assert_eq!(
        refuse_with(&mut game, WaterSubtool::Water, at),
        Vec::<String>::new(),
        "Water at once"
    );
    // Pool and Water are two tools (9 and 10).
    assert_eq!(
        refuse_with(&mut game, WaterSubtool::Pool, at),
        names(&[ERROR]),
        "the Pool tool"
    );
    assert_eq!(
        refuse_with(&mut game, WaterSubtool::Pool, at),
        Vec::<String>::new(),
        "Pool at once"
    );

    // Off the lot's inner edge both show message 1 and play nothing
    // (`0x48f286`), whatever their limiters allow.
    later(&mut game, 401);
    let corner = build_at(&mut game, BuildTool::Water, [8, 8]);
    for sub in [WaterSubtool::Water, WaterSubtool::Pool] {
        assert_eq!(
            refuse_with(&mut game, sub, corner),
            Vec::<String>::new(),
            "{sub:?} off the lot"
        );
    }
}

/// Pool and Water (`0x48effb`, `0x497774`): the upper floor is refused
/// with a message and no sound (`0x48f017`, `0x497790`); removing never
/// plays the drag press, refused or not; digging plays it when the press
/// changes a tile. The Wall press (`0x48b1a4..0x48b1cc`) plays it when it
/// builds and not when it demolishes.
#[test]
fn the_wall_pool_and_water_presses_follow_their_handlers() {
    use crate::hud::BLD_DRAG_DOWN;
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let fine = v.map(|n| n * 16 + 8);
    let prices = game.hud.tool_prices(&game.assets);
    {
        let world = game.lot.world();
        let pool = sims_vm::plan_pool_edit(world, v, v, PoolMode::Dig, &prices);
        let water = sims_vm::plan_water_edit(world, v, v, WaterMode::Paint, &prices);
        assert!(pool.valid && !pool.pool_changes.is_empty(), "{pool:?}");
        assert!(water.valid && !water.water_changes.is_empty(), "{water:?}");
    }
    later(&mut game, 1_000);
    let press = |game: &mut Game, tool, sub, ctrl: bool, level: i32| {
        let point = build_at(game, tool, fine);
        game.hud.build_state.water_subtool = sub;
        game.view.camera.level = level;
        game.ctrl_held = ctrl;
        let _ = game.press_build(point);
        game.build_drag = None;
        game.ctrl_held = false;
        game.view.camera.level = 1;
        heard(game)
    };
    for sub in [WaterSubtool::Pool, WaterSubtool::Water] {
        assert_eq!(
            press(&mut game, BuildTool::Water, sub, false, 1),
            names(&[BLD_DRAG_DOWN]),
            "{sub:?} digs"
        );
        assert_eq!(
            press(&mut game, BuildTool::Water, sub, true, 1),
            Vec::<String>::new(),
            "{sub:?} removes"
        );
        assert_eq!(
            press(&mut game, BuildTool::Water, sub, false, 2),
            Vec::<String>::new(),
            "{sub:?} upstairs"
        );
    }
    assert_eq!(
        press(&mut game, BuildTool::Wall, WaterSubtool::Pool, false, 1),
        names(&[BLD_DRAG_DOWN]),
        "a wall"
    );
    assert_eq!(
        press(&mut game, BuildTool::Wall, WaterSubtool::Pool, true, 1),
        Vec::<String>::new(),
        "a demolition"
    );

    // The press's `+[1, 1]` corner must be inside the lot's inner edge as
    // well (`0x48f0d2..0x48f0f6`): the last inner column is silent.
    let edge = i32::from(game.lot.world().size) - 2;
    for sub in [WaterSubtool::Pool, WaterSubtool::Water] {
        later(&mut game, 401);
        let point = build_at(&mut game, BuildTool::Water, [edge * 16 + 8, v[1] * 16 + 8]);
        game.hud.build_state.water_subtool = sub;
        let _ = game.press_build(point);
        game.build_drag = None;
        assert_eq!(
            heard(&mut game),
            Vec::<String>::new(),
            "{sub:?} at the far edge"
        );
    }
}

/// A Pool or Water press on a tile the tool has already dug counts no tile
/// (`0x48fa06`, `0x4980b2`) and is silent, refused by no check.
#[test]
fn a_press_on_an_already_dug_tile_is_silent() {
    for sub in [WaterSubtool::Pool, WaterSubtool::Water] {
        let mut game = open_pack_drawn();
        let v = raisable(&game);
        let point = build_at(&mut game, BuildTool::Water, v.map(|n| n * 16 + 8));
        game.hud.build_state.water_subtool = sub;
        later(&mut game, 1_000);
        let _ = game.press_build(point);
        let _ = game.release_build(point);
        let world = game.lot.world();
        let [x, y] = v.map(|n| n as usize);
        assert!(
            match sub {
                WaterSubtool::Pool => sims_vm::is_pool_tile(world, x, y),
                WaterSubtool::Water => sims_vm::is_water_tile(world, x, y),
            },
            "{sub:?} dug the tile"
        );
        let _ = heard(&mut game);
        later(&mut game, 401);
        let _ = game.press_build(point);
        game.build_drag = None;
        assert_eq!(heard(&mut game), Vec::<String>::new(), "{sub:?} again");
    }
}

/// The Wall press refuses a tile outside the lot's inner edge (`0x484a6e`)
/// or a locked one (`0x4887a4`, `Arry 8` bit `0x20`) before it snaps to a
/// corner: message 1, the tool's limited `UI_error` (`0x48b210..0x48b228`)
/// and no drag, demolishing or not.
#[test]
fn the_wall_press_refuses_the_lot_edge_and_a_locked_tile() {
    use crate::hud::BLD_DRAG_DOWN;
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let inside = build_at(&mut game, BuildTool::Wall, v.map(|n| n * 16 + 8));
    let edge = screen(&game, [8, v[1] * 16 + 8]);
    later(&mut game, 1_000);
    let press = |game: &mut Game, at, ctrl: bool| {
        game.ctrl_held = ctrl;
        let _ = game.press_build(at);
        game.ctrl_held = false;
        let dragging = game.build_drag.take().is_some();
        (heard(game), dragging)
    };
    assert_eq!(
        press(&mut game, inside, false),
        (names(&[BLD_DRAG_DOWN]), true)
    );
    assert_eq!(
        press(&mut game, edge, false),
        (names(&[ERROR]), false),
        "the edge"
    );
    assert_eq!(press(&mut game, edge, true), (vec![], false), "limited");
    later(&mut game, 401);
    assert_eq!(
        press(&mut game, edge, true),
        (names(&[ERROR]), false),
        "demolishing"
    );

    // Lock the inside tile: the same press is refused.
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let flags = world.arrays.get_mut(&8).expect("Arry 8");
    let [x, y] = v.map(|n| n as usize);
    flags.data[x * sims_render::lot::FULL + y] |= sims_vm::FLAG_LOCKED;
    game.restore(saved.with_world(world)).expect("restore");
    let inside = build_at(&mut game, BuildTool::Wall, v.map(|n| n * 16 + 8));
    later(&mut game, 401);
    assert_eq!(
        press(&mut game, inside, false),
        (names(&[ERROR]), false),
        "locked"
    );

    // The placement bypass skips the lock (`0x4887bc`), not the bounds.
    game.lot.set_move_objects(true);
    later(&mut game, 401);
    assert_eq!(
        press(&mut game, inside, false),
        (names(&[BLD_DRAG_DOWN]), true),
        "bypassed"
    );
    let edge = screen(&game, [8, v[1] * 16 + 8]);
    assert_eq!(
        press(&mut game, edge, false),
        (names(&[ERROR]), false),
        "bypassed edge"
    );
}

/// The open pack with `Arry 108` bit 0 (an upper floor's support) on tile
/// `v` only, so that upstairs a Wall corner touching `v` is supported and
/// one three tiles away is not; and the farther corner.
fn upstairs_support_at(game: &mut Game, v: [i32; 2]) -> [i32; 2] {
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let mut upper = world.arrays.get(&8).expect("Arry 8").clone();
    upper.data.fill(0);
    let [x, y] = v.map(|n| n as usize);
    upper.data[x * sims_render::lot::FULL + y] = 1;
    world.arrays.insert(108, upper);
    game.restore(saved.with_world(world)).expect("restore");
    let half = i32::from(game.lot.world().size) / 2;
    [v[0] + if v[0] > half { -3 } else { 3 }, v[1]]
}

/// A Wall press at the corner nearest lot point `fine` on `level` (the
/// camera moved so that the point is drawn at the press), with Shift and
/// Control as given: what it played and whether it dragged.
fn wall_press(
    game: &mut Game,
    fine: [i32; 2],
    level: i32,
    shift: bool,
    ctrl: bool,
) -> (Vec<String>, bool) {
    let _ = build_at(game, BuildTool::Wall, fine);
    game.view.camera.level = level;
    let at = lot_point(
        &game.view.camera,
        &game.lot_shape,
        [fine[0], fine[1], level],
    );
    game.view.camera.origin[0] += 400 - at[0] - pick::ORIGIN_COLUMN;
    game.view.camera.origin[1] += 200 - at[1];
    let point = [400, 200];
    let size = game.lot_shape.size;
    assert_eq!(
        sims_vm::snap_wall_corner_turned(
            game.unproject_build_fine(point),
            size,
            game.wall_snap_rotation()
        ),
        sims_vm::snap_wall_corner_turned(fine, size, game.wall_snap_rotation()),
        "the press's corner"
    );
    // Co-op leaves the lot's rotation alone: its press asks in rotation 0.
    if !game.coop.is_active() {
        game.lot.set_view_rotation(game.view.camera.rotation);
    }
    game.shift_held = shift;
    game.ctrl_held = ctrl;
    let _ = game.press_build(point);
    game.shift_held = false;
    game.ctrl_held = false;
    game.view.camera.level = 1;
    let dragging = game.build_drag.take().is_some();
    (heard(game), dragging)
}

/// Past the press tile's checks, the Wall press asks the corner
/// (`Lot::wall_press`, #808): upstairs a build needs an open, supported
/// tile among the corner's four (`0x48b055..0x48b146`), or it plays the
/// limited `UI_error` and starts no drag (message `0x20`, `0x48b209`); a
/// closed own tile otherwise ends the press silently (`0x48b22d`). Only
/// mode 1 (Control without Shift) skips the support and the press sound
/// (`0x48b1a4`): a Shift+Control room-box demolition (mode 2) asks one
/// and plays the other.
#[test]
fn the_wall_press_asks_the_corner_upstairs_and_mode_2_clicks() {
    use crate::hud::BLD_DRAG_DOWN;
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let far = upstairs_support_at(&mut game, v);
    // `+4` rounds down: the corner is `v`, whose four tiles hold `v`.
    let at = |c: [i32; 2]| c.map(|n| n * 16 + 4);
    later(&mut game, 1_000);
    assert_eq!(
        wall_press(&mut game, at(far), 2, false, false),
        (names(&[ERROR]), false),
        "unsupported"
    );
    assert_eq!(
        wall_press(&mut game, at(v), 2, false, false),
        (names(&[BLD_DRAG_DOWN]), true),
        "supported"
    );
    assert_eq!(
        wall_press(&mut game, at(far), 2, false, true),
        (vec![], true),
        "a mode 1 demolition upstairs"
    );
    later(&mut game, 401);
    assert_eq!(
        wall_press(&mut game, at(far), 2, true, true),
        (names(&[ERROR]), false),
        "a mode 2 demolition upstairs, unsupported"
    );
    assert_eq!(
        wall_press(&mut game, at(v), 2, true, true),
        (names(&[BLD_DRAG_DOWN]), true),
        "a mode 2 demolition upstairs, supported"
    );
    assert_eq!(
        wall_press(&mut game, at(far), 1, true, true),
        (names(&[BLD_DRAG_DOWN]), true),
        "a mode 2 demolition"
    );
    assert_eq!(
        wall_press(&mut game, at(far), 1, true, false),
        (names(&[BLD_DRAG_DOWN]), true),
        "a room box"
    );

    // A closed own tile with the press tile open: silent, no drag. `+12`
    // rounds up, so the corner is `v + 1` and the press tile `v`.
    let corner = [v[0] + 1, v[1] + 1];
    let own = match game.view.camera.rotation & 3 {
        0 => corner,
        1 => [corner[0], corner[1] - 1],
        2 => [corner[0] - 1, corner[1] - 1],
        _ => [corner[0] - 1, corner[1]],
    };
    assert_ne!(own, v, "the press tile stays open");
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let flags = world.arrays.get_mut(&8).expect("Arry 8");
    let [x, y] = own.map(|n| n as usize);
    flags.data[x * sims_render::lot::FULL + y] |= sims_vm::FLAG_LOCKED;
    game.restore(saved.with_world(world)).expect("restore");
    game.lot.set_view_rotation(game.view.camera.rotation);
    assert_eq!(
        game.lot.wall_press(corner, 1, false),
        sims_vm::WallPress::Ignored
    );
    later(&mut game, 401);
    assert_eq!(
        wall_press(&mut game, v.map(|n| n * 16 + 12), 1, false, false),
        (vec![], false),
        "a closed own tile"
    );
}

/// The co-op host's Wall press asks the corner the same way.
#[test]
fn the_coop_wall_press_asks_the_corner_upstairs() {
    use crate::hud::BLD_DRAG_DOWN;
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let far = upstairs_support_at(&mut game, v);
    let mesh = sims_net::MemoryMesh::new(1_908);
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(mesh.add_node("mem://wall-press-host")),
        sims_net::ManifestDigest([0x19; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    assert!(game.coop.is_active());
    let at = |c: [i32; 2]| c.map(|n| n * 16 + 4);
    later(&mut game, 1_000);
    assert_eq!(
        wall_press(&mut game, at(far), 2, false, false),
        (names(&[ERROR]), false),
        "unsupported"
    );
    assert_eq!(
        wall_press(&mut game, at(v), 2, false, false),
        (names(&[BLD_DRAG_DOWN]), true),
        "supported"
    );

    // Peers plan wall edits in rotation 0, so the press asks there too,
    // whatever the host's view rotation: the own tile of the corner `v + 1`
    // is `v + 1` itself, closed here, while rotation 2's would be the open
    // `v`.
    let corner = [v[0] + 1, v[1] + 1];
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let flags = world.arrays.get_mut(&8).expect("Arry 8");
    let [x, y] = corner.map(|n| n as usize);
    flags.data[x * sims_render::lot::FULL + y] |= sims_vm::FLAG_LOCKED;
    game.restore(saved.with_world(world)).expect("restore");
    game.lot.set_view_rotation(2);
    assert_eq!(
        game.lot.wall_press(corner, 1, false),
        sims_vm::WallPress::Drag,
        "rotation 2 would drag"
    );
    later(&mut game, 401);
    assert_eq!(
        wall_press(&mut game, v.map(|n| n * 16 + 12), 1, false, false),
        (vec![], false),
        "rotation 0's closed own tile"
    );
    game.leave_coop();
}

/// A Pool or Water press that is off the lot's inner edge, or that its
/// build check refuses, returns before the drag starts (`0x48f286`,
/// `0x48f17a`; Water `0x4979ff`, `0x4978f3`): the release commits
/// nothing, even on a tile the tool could dig. A press that gets through
/// drags.
#[test]
fn a_refused_or_off_lot_pool_or_water_press_starts_no_drag() {
    for sub in [WaterSubtool::Pool, WaterSubtool::Water] {
        let mut game = open_pack_drawn();
        let v = raisable(&game);
        let inside = build_at(&mut game, BuildTool::Water, v.map(|n| n * 16 + 8));
        game.hud.build_state.water_subtool = sub;
        let edge = i32::from(game.lot.world().size) - 2;
        let outside = screen(&game, [edge * 16 + 8, v[1] * 16 + 8]);
        let funds = game.lot.world().budget.funds;

        // Off the inner edge: no drag, and a release on a diggable tile
        // digs nothing.
        let _ = game.press_build(outside);
        assert!(game.build_drag.is_none(), "{sub:?} off the lot");
        let _ = game.release_build(inside);
        assert_eq!(game.lot.world().budget.funds, funds, "{sub:?} dug nothing");

        // Refused (the household cannot pay): no drag either.
        let saved = game.save().expect("save");
        let mut world = saved.world().clone();
        world.budget.funds = 0;
        game.restore(saved.with_world(world)).expect("restore");
        game.select_build_tool(BuildTool::Water);
        game.hud.build_state.water_subtool = sub;
        let _ = game.press_build(inside);
        assert!(game.build_drag.is_none(), "{sub:?} refused");

        // Affordable again: the same press drags.
        let saved = game.save().expect("save");
        let mut world = saved.world().clone();
        world.budget.funds = funds;
        game.restore(saved.with_world(world)).expect("restore");
        game.select_build_tool(BuildTool::Water);
        game.hud.build_state.water_subtool = sub;
        let _ = game.press_build(inside);
        assert!(game.build_drag.is_some(), "{sub:?} digs");
    }
}

/// Floor (`0x488850..0x48888e`, `0x488a8a..0x488aed`): laying sounds the
/// drag tool at the press and the release; removing is silent at the
/// press and plays the limited `UI_archtool_delete` at the release,
/// whatever it refunds.
#[test]
fn the_floor_tool_lays_with_the_drag_sounds_and_removes_with_a_limited_delete() {
    use crate::hud::{ARCHTOOL_DELETE, BLD_DRAG_DOWN, BLD_DRAG_UP};
    let mut game = open_pack_drawn();
    let v = raisable(&game);
    let point = build_at(&mut game, BuildTool::Floor, v.map(|n| n * 16 + 8));
    let drag = |game: &mut Game, ctrl: bool| {
        game.ctrl_held = ctrl;
        game.press_build(point);
        let pressed = heard(game);
        game.release_build(point);
        (pressed, heard(game))
    };
    later(&mut game, 1_000);
    assert_eq!(
        drag(&mut game, false),
        (names(&[BLD_DRAG_DOWN]), names(&[BLD_DRAG_UP]))
    );
    let funds = game.lot.world().budget.funds;
    assert_eq!(drag(&mut game, true), (vec![], names(&[ARCHTOOL_DELETE])));
    assert!(game.lot.world().budget.funds > funds, "the removal refunds");
    assert_eq!(
        drag(&mut game, false),
        (names(&[BLD_DRAG_DOWN]), names(&[BLD_DRAG_UP]))
    );
    assert_eq!(drag(&mut game, true), (vec![], vec![]), "at once");
    later(&mut game, 401);
    let _ = drag(&mut game, false);
    assert_eq!(drag(&mut game, true), (vec![], names(&[ARCHTOOL_DELETE])));
}

/// B1: dragging the held object past 6 px turns it to face the pointer
/// and plays `UI_object_rotate` through the object tool's limiter
/// (`0x485dce..0x485dd7` → `0x492b36`); the `,` and `.` keys turn it
/// without a sound (`0x486ca2..0x486cbf`).
#[test]
fn turning_the_held_object_by_dragging_plays_the_rotate_sound() {
    use crate::hud::OBJECT_ROTATE;
    let mut game = open_pack_drawn();
    game.set_mode(Mode::Buy);
    let funds = sims_vm::available_funds(game.lot.world());
    let guid = {
        let catalog = game.hud.ensure_buy_catalog(&game.assets);
        let mut guids: Vec<u32> = game
            .lot
            .world()
            .objects
            .values()
            .filter(|o| {
                o.person.is_none()
                    && o.multipart.is_none()
                    && catalog
                        .get(o.guid)
                        .is_some_and(|item| item.price > 0 && item.price <= funds)
            })
            .map(|o| o.guid)
            .collect();
        guids.sort_unstable();
        *guids.first().expect("a catalog object on the lot")
    };
    game.lot.set_move_objects(true);
    let cursor = game
        .lot
        .buy_start(guid, 1, 0)
        .expect("buy start")
        .expect("a preview");
    let held = cursor.held;
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    let anchor = [400, 300];
    game.buy_dragging = Some(anchor);
    // `0x485da2..0x485dab`: the tool turns the object when the way the
    // pointer went (upper left 6, upper right 4, lower left 0, lower right
    // 2, less twice the view's rotation) is not the facing it has.
    let turns = |game: &Game, way: [i32; 2]| {
        let quad = match (way[0] < 0, way[1] < 0) {
            (true, true) => 6,
            (false, true) => 4,
            (true, false) => 0,
            (false, false) => 2,
        };
        let desired = (quad - 2 * i16::from(game.view.camera.rotation & 3)).rem_euclid(8);
        let facing = game
            .lot
            .world()
            .objects
            .get(&held)
            .map(|o| o.data[1].rem_euclid(8));
        facing != Some(desired)
    };
    later(&mut game, 1_000);
    let _ = heard(&mut game);
    let mut turned = 0;
    for way in [[-20, -20], [20, -20], [20, 20], [-20, 20]] {
        let turn = turns(&game, way);
        let _ = game.hover_buy([anchor[0] + way[0], anchor[1] + way[1]]);
        let sounds = heard(&mut game);
        if !turn {
            assert_eq!(sounds, Vec::<String>::new(), "{way:?}: no turn");
            continue;
        }
        turned += 1;
        assert_eq!(sounds, names(&[OBJECT_ROTATE]), "{way:?}");
        // At once, a way it turns for again (the same one, if the
        // object's facing offset keeps it from ever matching): it turns
        // without a sound.
        let other = [[-20, -20], [20, -20], [20, 20], [-20, 20]]
            .into_iter()
            .find(|&other| turns(&game, other))
            .expect("a way it turns for");
        let _ = game.hover_buy([anchor[0] + other[0], anchor[1] + other[1]]);
        assert_eq!(heard(&mut game), Vec::<String>::new(), "{way:?}: at once");
        later(&mut game, 401);
    }
    assert!(turned >= 2, "{turned}");
    assert!(game.rotate_held(true));
    assert_eq!(
        heard(&mut game),
        Vec::<String>::new(),
        "the key turns silently"
    );
}

/// The destination picker's Enter and Escape play nothing: the map
/// screens' key handlers (`0x54c985`, `0x566cb4`, `0x56b934`, `0x554de2`)
/// never click, and Enter goes to the focused child (`0x5dd823`).
#[test]
fn the_destination_pickers_enter_and_escape_are_silent() {
    let mut game = open_pack_800x600();
    let world = game.lot.world().clone();
    let request = SpecialPanelRequest::DowntownLotPicker;

    game.preview_special_panel(request.clone(), &world);
    assert!(game.destination_picker_open(), "the Downtown picker opens");
    // The open pack has no Downtown lots: offer one, drawn as a chip.
    let lot = 21;
    let entry = SpecialLotEntry {
        lot_id: lot,
        name: "Lot".into(),
        address: None,
        description: String::new(),
        zoning: 2,
    };
    game.destination_picker = Some(
        DestinationMapPicker::open(game.hud.install(), 1, request.clone(), vec![entry], 0, 0, 0)
            .expect("a picker with one lot"),
    );
    let picker = game.destination_picker().expect("the picker");
    assert!(picker.visitable_lots().contains(&lot));
    let point = picker
        .hit_point_for_lot(game.view.size, lot)
        .expect("a point on the lot");
    let _ = game.hover(point);
    assert_eq!(
        game.destination_picker().and_then(|p| p.hovered_lot()),
        Some(lot)
    );
    game.take_sounds();
    let _ = game.destination_picker_submit();
    assert!(!game.destination_picker_open(), "Enter answers the picker");
    let played = game.take_sounds();
    assert!(
        !played
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == CLICK || name == ERROR)),
        "Enter: {played:?}"
    );

    game.preview_special_panel(request, &world);
    game.take_sounds();
    let _ = game.destination_picker_escape();
    assert!(!game.destination_picker_open(), "Escape answers the picker");
    let played = game.take_sounds();
    assert!(
        !played
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == CLICK || name == ERROR)),
        "Escape: {played:?}"
    );
}

/// The Build catalog's popup card whooshes as it comes up (L7:
/// `cWinCatalogPopup::Show` `0x508387` → `0x5083e3`, from cWinArch's hover
/// at `0x529c5e`), only when it was not already up (`0x5083b3`): moving
/// the pointer from one entry to the next keeps the card up in silence,
/// and the card put down (the pointer off the strip, or a mode change)
/// whooshes again when it next comes up.
#[test]
fn the_build_popup_whooshes_when_it_comes_up() {
    use sims_ui::build::BuildWidgetKind;
    let mut game = open(State::Mode(Mode::Build, true));
    // The open pack's Build catalog has built-in floors.
    game.select_build_tool(BuildTool::Floor);
    game.render();
    let _ = heard(&mut game);
    let slots: Vec<[i32; 2]> = game
        .build_layout()
        .widgets
        .iter()
        .filter(|w| matches!(w.kind, BuildWidgetKind::Slot { .. }))
        .map(|w| [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2])
        .collect();
    assert!(slots.len() >= 2, "floor slots: {slots:?}");
    let off = [400, 200];
    assert!(!game.over_panel(off));
    let hover = |game: &mut Game, at: [i32; 2]| {
        game.hover(at);
        game.render();
        (
            heard(game),
            game.build_layout().popup.as_ref().map(|c| c.item),
        )
    };
    let (sounds, first) = hover(&mut game, slots[0]);
    assert!(first.is_some(), "the card is up over the first slot");
    assert_eq!(sounds, names(&[WHOOSH]), "the card comes up");
    let (sounds, still) = hover(&mut game, [slots[0][0] + 1, slots[0][1]]);
    assert_eq!(
        (sounds, still),
        (Vec::new(), first),
        "a move within the slot"
    );
    let (sounds, second) = hover(&mut game, slots[1]);
    assert!(
        second.is_some() && second != first,
        "the card shows the next slot"
    );
    assert_eq!(
        sounds,
        Vec::<String>::new(),
        "a card already up only changes"
    );
    // A frame drawn with the pointer still on the slot plays nothing.
    game.render();
    assert_eq!(heard(&mut game), Vec::<String>::new());
    // Off the strip the card goes down; back on, it whooshes again.
    let (sounds, gone) = hover(&mut game, off);
    assert_eq!(gone, None);
    assert!(!sounds.iter().any(|s| s == WHOOSH), "{sounds:?}");
    let (sounds, back) = hover(&mut game, slots[1]);
    assert!(back.is_some());
    assert_eq!(sounds, names(&[WHOOSH]), "the card comes up again");
    // A layout no frame draws plays nothing: off the strip and back
    // between two frames.
    game.hover(off);
    game.layout_build();
    game.hover(slots[1]);
    game.layout_build();
    assert_eq!(heard(&mut game), Vec::<String>::new(), "between frames");
    game.render();
    assert_eq!(heard(&mut game), Vec::<String>::new(), "still up");
    // A mode change puts the card down too; the first frame back in
    // Build Mode, with the pointer still on the slot, shows it again.
    game.set_mode(Mode::Live);
    game.render();
    let _ = heard(&mut game);
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Floor);
    let _ = heard(&mut game);
    game.render();
    assert!(
        game.build_layout().popup.is_some(),
        "the pointer is still on the slot"
    );
    assert_eq!(heard(&mut game), names(&[WHOOSH]), "back in Build Mode");
    game.hover(off);
    game.render();
    let _ = heard(&mut game);
    let (sounds, _) = hover(&mut game, slots[0]);
    assert_eq!(sounds, names(&[WHOOSH]), "after a mode change");
    // A Roof control's card is the same popup: it comes up with a whoosh,
    // and moving onto the next control keeps it up in silence.
    game.hover(off);
    game.select_build_tool(BuildTool::Roof);
    game.render();
    let _ = heard(&mut game);
    let controls: Vec<[i32; 2]> = game
        .build_layout()
        .subtools
        .iter()
        .filter(|w| !matches!(w.action, sims_ui::build::BuildSubtoolAction::ToolPage(_)))
        .map(|w| [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2])
        .collect();
    assert!(controls.len() >= 2, "roof controls: {controls:?}");
    game.hover(controls[0]);
    game.render();
    assert!(game.build_layout().subtool_popup.is_some());
    assert_eq!(heard(&mut game), names(&[WHOOSH]), "a roof control's card");
    game.hover(controls[1]);
    game.render();
    assert!(game.build_layout().subtool_popup.is_some());
    assert_eq!(heard(&mut game), Vec::<String>::new(), "the next control");
}

/// While an object picked up in Build Mode is held, its dispose prompt
/// takes the strip's place and no Build card is drawn, so a pointer over
/// where a catalog slot lies lays out no card and plays no whoosh. Once the
/// object is put back, the card comes up with its whoosh.
#[test]
fn no_build_popup_whooshes_under_the_dispose_prompt() {
    use sims_ui::build::BuildWidgetKind;
    let mut game = open_pack_800x600();
    let _ = game.render();
    let ((target, _), _) = find_two_pickable_objects(&mut game);
    game.lot.set_move_objects(true);
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Floor);
    game.render();
    let slot = game
        .build_layout()
        .widgets
        .iter()
        .find(|w| matches!(w.kind, BuildWidgetKind::Slot { .. }))
        .map(|w| [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2])
        .expect("a floor slot");
    let cursor = game
        .lot
        .buy_pick_up(target)
        .expect("buy_pick_up")
        .expect("picked up object in Build Mode");
    game.buy_cursor = Some(cursor);
    game.layout_build();
    game.render();
    assert!(game.dispose_popup().is_some(), "the dispose prompt is up");
    let _ = heard(&mut game);
    game.hud.hover(slot);
    game.layout_build();
    game.render();
    assert!(game.dispose_popup().is_some(), "the prompt is still up");
    assert!(
        !heard(&mut game).iter().any(|s| s == WHOOSH),
        "no card under the prompt"
    );
    // The object put back: the strip and its card return.
    game.cancel_buy();
    assert!(game.buy_cursor().is_none());
    let _ = heard(&mut game);
    game.render();
    assert!(game.build_layout().popup.is_some());
    assert_eq!(heard(&mut game), names(&[WHOOSH]), "the card comes up");
}
