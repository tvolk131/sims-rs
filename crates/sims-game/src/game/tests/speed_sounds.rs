//! The speed buttons' sounds (`0x53a56b..0x53a752` → `0x53b7ea`).

use super::*;
use sims_ui::command::Command;

fn open() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.render();
    let _ = game.take_sounds();
    game
}

/// The speed sounds `game` played since the last call.
fn speed_sounds(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|sound| match sound {
            sims_vm::SoundEvent::Play { name, object } if name.starts_with("UI_speed_") => {
                assert_eq!(object, crate::hud::INTERFACE, "{name}");
                Some(name)
            }
            _ => None,
        })
        .collect()
}

/// Presses and lets go of the panel button that carries `command`.
fn press_button(game: &mut Game, command: Command) {
    let rect = game
        .panel()
        .iter()
        .find(|item| item.command.as_ref() == Some(&command))
        .unwrap_or_else(|| panic!("{command:?} is on the panel"))
        .rect;
    let point = [rect.x + rect.width / 2, rect.y + rect.height / 2];
    game.press(point);
    game.release(point);
}

fn digit(speed: Speed) -> u8 {
    match speed {
        Speed::Normal => 1,
        Speed::Fast => 2,
        Speed::Ultra => 3,
    }
}

/// Puts `game` at `speed`, paused or not, and forgets the sounds.
fn put(game: &mut Game, speed: Speed, paused: bool) {
    game.set_mode(Mode::Live);
    game.set_speed(speed);
    game.set_paused(paused);
    assert_eq!(game.lot.world().speed(), pace::level(speed));
    assert_eq!(game.paused(), paused);
    let _ = game.take_sounds();
}

/// What a press of `to` plays at `from`, paused or not
/// (`0x53a5f8..0x53a748`): the move from the pause, or from the speed,
/// then for the ultra button the move from the speed again.
fn expected(from: Speed, paused: bool, to: Speed) -> Vec<String> {
    let mut names = Vec::new();
    let first = if paused {
        "P".to_owned()
    } else {
        digit(from).to_string()
    };
    if paused || from != to {
        names.push(format!("UI_speed_{first}to{}", digit(to)));
    }
    if to == Speed::Ultra && from != Speed::Ultra {
        names.push(format!("UI_speed_{}to3", digit(from)));
    }
    names
}

#[test]
fn the_speed_table_has_twelve_moves_and_an_empty_diagonal() {
    use sims_sim::speed::{FAST, IDLE, NORMAL, ULTRA};
    let states = [0, NORMAL, FAST, ULTRA];
    let marks = ["P", "1", "2", "3"];
    let mut names = BTreeSet::new();
    for (i, &from) in states.iter().enumerate() {
        for (j, &to) in states.iter().enumerate() {
            let name = pace::speed_sound(from, to);
            if i == j {
                assert_eq!(name, None, "{from} -> {to}");
            } else {
                assert_eq!(name, Some(&*format!("UI_speed_{}to{}", marks[i], marks[j])));
                names.insert(name.unwrap());
            }
        }
    }
    assert_eq!(names.len(), 12);
    // Any other speed is state 1 going from it and state 3 going to it
    // (`0x53b81f..0x53b830`, `0x53b85d..0x53b862`).
    assert_eq!(pace::speed_sound(IDLE, NORMAL), None);
    assert_eq!(pace::speed_sound(IDLE, FAST), Some("UI_speed_1to2"));
    assert_eq!(pace::speed_sound(IDLE, 0), Some("UI_speed_1toP"));
    assert_eq!(pace::speed_sound(0, IDLE), Some("UI_speed_Pto3"));
    assert_eq!(pace::speed_sound(ULTRA, IDLE), None);
}

#[test]
fn the_panels_speed_and_pause_buttons_play_every_move_once_and_ultra_twice() {
    let mut game = open();
    let speeds = [Speed::Normal, Speed::Fast, Speed::Ultra];
    let mut heard = BTreeSet::new();
    for from in speeds {
        for paused in [false, true] {
            for to in speeds {
                put(&mut game, from, paused);
                press_button(&mut game, Command::SetSpeed(to));
                let played = speed_sounds(&mut game);
                assert_eq!(
                    played,
                    expected(from, paused, to),
                    "{to:?} pressed at {from:?}, paused {paused}"
                );
                assert!(!game.paused(), "a speed button runs a Live game again");
                assert_eq!(game.lot.world().speed(), pace::level(to));
                heard.extend(played);
            }
            // The pause button: to the pause, or from it to the speed.
            put(&mut game, from, paused);
            press_button(&mut game, Command::TogglePause);
            let name = if paused {
                format!("UI_speed_Pto{}", digit(from))
            } else {
                format!("UI_speed_{}toP", digit(from))
            };
            assert_eq!(
                speed_sounds(&mut game),
                std::slice::from_ref(&name),
                "pause at {from:?}"
            );
            assert_eq!(game.paused(), !paused);
            heard.insert(name);
        }
    }
    assert_eq!(heard.len(), 12, "{heard:?}");
}

#[test]
fn outside_live_mode_the_speed_buttons_play_from_the_pause_and_leave_it() {
    let mut game = open();
    put(&mut game, Speed::Normal, true);
    for mode in [Mode::Buy, Mode::Build, Mode::Options] {
        game.set_mode(mode);
        let _ = game.take_sounds();
        for to in [Speed::Fast, Speed::Fast, Speed::Ultra, Speed::Normal] {
            let from = pace::chosen(game.lot.world().speed()).unwrap();
            game.set_speed(to);
            // 0x53a620: outside Live Mode the pause stays, so each press
            // plays from it again.
            assert_eq!(
                speed_sounds(&mut game),
                expected(from, true, to),
                "{mode:?}"
            );
            assert!(game.paused(), "{mode:?}");
        }
    }
    // Running, outside Live Mode, the moves are the speed's.
    game.set_mode(Mode::Live);
    game.set_paused(false);
    game.set_mode(Mode::Buy);
    let _ = game.take_sounds();
    game.set_speed(Speed::Fast);
    assert_eq!(speed_sounds(&mut game), ["UI_speed_1to2"]);
    game.toggle_pause();
    assert_eq!(speed_sounds(&mut game), ["UI_speed_2toP"]);
}

#[test]
fn at_the_idle_loops_speed_the_panel_plays_from_normal_and_unpauses_to_ultra() {
    let mut game = open();
    put(&mut game, Speed::Fast, false);
    // The idle loop's speed (`0x46d9d6`): the panel re-reads it (`0x4ce926`).
    game.lot
        .set_speed(i32::from(sims_sim::speed::IDLE))
        .unwrap();
    game.set_speed(Speed::Normal);
    assert_eq!(speed_sounds(&mut game), Vec::<String>::new(), "1 to 1");
    game.lot
        .set_speed(i32::from(sims_sim::speed::IDLE))
        .unwrap();
    game.set_speed(Speed::Ultra);
    assert_eq!(speed_sounds(&mut game), ["UI_speed_1to3", "UI_speed_1to3"]);
    game.lot
        .set_speed(i32::from(sims_sim::speed::IDLE))
        .unwrap();
    game.toggle_pause();
    assert_eq!(speed_sounds(&mut game), ["UI_speed_1toP"]);
    game.toggle_pause();
    assert_eq!(speed_sounds(&mut game), ["UI_speed_Pto3"]);
}

#[test]
fn the_speed_sounds_reach_the_mixer_before_the_pause_and_unpause() {
    let mut game = open();
    put(&mut game, Speed::Fast, false);
    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    let events = |feed: &mut crate::sound::Feed, game: &mut Game| {
        let mut sent = Vec::new();
        feed.update(game, |input| sent.push(input));
        sent.into_iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(events) => events,
                _ => Vec::new(),
            })
            .filter(|e| {
                !matches!(e, sims_audio::SoundEvent::Play { name, .. } if !name.starts_with("UI_speed_"))
            })
            .collect::<Vec<_>>()
    };
    let play = |name: &str| sims_audio::SoundEvent::Play {
        object: crate::hud::INTERFACE as u32,
        name: name.into(),
    };

    press_button(&mut game, Command::TogglePause);
    assert_eq!(
        events(&mut feed, &mut game),
        [play("UI_speed_2toP"), sims_audio::SoundEvent::Pause]
    );
    press_button(&mut game, Command::SetSpeed(Speed::Normal));
    assert_eq!(
        events(&mut feed, &mut game),
        [play("UI_speed_Pto1"), sims_audio::SoundEvent::Unpause]
    );
    press_button(&mut game, Command::TogglePause);
    let _ = events(&mut feed, &mut game);
    press_button(&mut game, Command::SetSpeed(Speed::Ultra));
    assert_eq!(
        events(&mut feed, &mut game),
        [
            play("UI_speed_Pto3"),
            play("UI_speed_1to3"),
            sims_audio::SoundEvent::Unpause
        ]
    );
    press_button(&mut game, Command::TogglePause);
    assert_eq!(
        events(&mut feed, &mut game),
        [play("UI_speed_3toP"), sims_audio::SoundEvent::Pause]
    );
    press_button(&mut game, Command::TogglePause);
    assert_eq!(
        events(&mut feed, &mut game),
        [play("UI_speed_Pto3"), sims_audio::SoundEvent::Unpause]
    );
    // A speed already running plays nothing and sends no boundary.
    press_button(&mut game, Command::SetSpeed(Speed::Ultra));
    assert_eq!(events(&mut feed, &mut game), []);
}

#[test]
fn outside_live_mode_the_pause_button_sends_no_pause_after_its_sound() {
    let mut game = open();
    put(&mut game, Speed::Fast, false);
    game.set_mode(Mode::Buy);
    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    let events = |feed: &mut crate::sound::Feed, game: &mut Game| {
        let mut sent = Vec::new();
        feed.update(game, |input| sent.push(input));
        sent.into_iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(events) => events,
                _ => Vec::new(),
            })
            .filter(|e| {
                !matches!(e, sims_audio::SoundEvent::Play { name, .. } if !name.starts_with("UI_speed_"))
            })
            .collect::<Vec<_>>()
    };
    let play = |name: &str| sims_audio::SoundEvent::Play {
        object: crate::hud::INTERFACE as u32,
        name: name.into(),
    };
    // 0x4ce5a5: outside Live Mode the update sends no pause or unpause
    // (kind 21 or 22), so nothing holds the sound the button started.
    game.toggle_pause();
    assert!(game.paused());
    assert_eq!(events(&mut feed, &mut game), [play("UI_speed_2toP")]);
    game.toggle_pause();
    assert!(!game.paused());
    assert_eq!(events(&mut feed, &mut game), [play("UI_speed_Pto2")]);
    game.toggle_pause();
    let _ = events(&mut feed, &mut game);
    game.set_speed(Speed::Normal);
    assert!(game.paused(), "outside Live Mode the pause stays");
    assert_eq!(events(&mut feed, &mut game), [play("UI_speed_Pto1")]);
}
