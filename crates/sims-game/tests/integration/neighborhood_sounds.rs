//! The neighborhood's, Create-a-Family's and the text fields' interface
//! sounds (the 1.91 sound audit's N1–N8, O1, O2) on the install: the main
//! map's bar, lots and bulldoze notice through the shell, and every name
//! played through the mixer.

use sims_audio::SoundEvent;
use sims_audio::player::RATE;
use sims_game::hud::{self, DialogKey};
use sims_game::neighborhood::NeighborhoodShell;
use sims_game::neighborhood::ui_sounds::{ALL, BDOZE, BDOZE_CANCEL, NHOOD_CLICK, NHOOD_ROLLOVER};
use sims_game::sound::{Input, Mixer};
use sims_game::text_field_sounds::TEXT_FIELD_ERROR;
use sims_ui::art::Art;
use sims_ui::neighborhood::{BarButton, BarLayout, NeighborhoodMode};
use sims_vm::boot::Frames;

const VIEW: [u32; 2] = [800, 600];

/// The interface sounds the shell queued since the last call.
fn played(shell: &mut NeighborhoodShell) -> Vec<String> {
    let interface = i32::from(hud::INTERFACE) as u32;
    shell
        .take_audio_inputs()
        .into_iter()
        .flat_map(|input| match input {
            Input::Events(events) => events,
            _ => Vec::new(),
        })
        .filter_map(|event| match event {
            SoundEvent::Play { object, name } if object == interface => Some(name),
            _ => None,
        })
        .collect()
}

fn bar_point(shell: &NeighborhoodShell, button: BarButton) -> [i32; 2] {
    let layout = BarLayout::compute(
        VIEW[0],
        VIEW[1],
        shell.neighborhood_state(),
        &Art::default(),
    );
    let r = layout.button(button).expect("on the bar").hit_rect;
    [r.x + r.width / 2, r.y + r.height / 2]
}

fn lot_point(shell: &NeighborhoodShell, lot_id: u16) -> Option<[i32; 2]> {
    let lot = shell.map().lot(lot_id)?;
    let [left, top, right, bottom] = shell.map().lot_screen_rect(lot, VIEW);
    let top = top.max(sims_ui::neighborhood::BAR_HEIGHT + 2);
    (top..bottom.min(600)).step_by(2).find_map(|y| {
        (left.max(0)..right.min(800))
            .step_by(2)
            .find(|&x| shell.map().hit_test(VIEW, [x, y]) == Some(lot_id))
            .map(|x| [x, y])
    })
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|&s| s.to_owned()).collect()
}

#[test]
fn the_main_map_plays_its_bar_lot_and_bulldoze_sounds() {
    let Some(install) = crate::common::install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the neighborhood sound test");
        return;
    };
    let tmp = crate::common::TempDir::new("sims-game-nbhd-sounds");
    let mut shell = NeighborhoodShell::open(
        install,
        tmp.join("saves.redb"),
        1,
        true,
        vec![],
        Frames::default(),
    )
    .expect("open the neighborhood");
    shell.resize([800, 600]);
    shell.render();
    let _ = played(&mut shell);

    // A lot entered rolls over (`0x54f14e`, mask 5); its press clicks.
    let occupied = lot_point(&shell, 5).expect("lot 5 on the map");
    shell.hover(occupied);
    assert_eq!(played(&mut shell), names(&[NHOOD_ROLLOVER]));
    shell.hover(occupied);
    assert!(played(&mut shell).is_empty(), "still on the same lot");
    shell.press(occupied);
    assert_eq!(played(&mut shell), names(&[NHOOD_CLICK]));
    shell.release_outside();
    let _ = played(&mut shell);

    // Bulldoze clicks at the press and arms at the release (`0x55b815`).
    let bulldoze = bar_point(&shell, BarButton::Bulldoze);
    shell.press(bulldoze);
    assert_eq!(played(&mut shell), names(&[NHOOD_CLICK]));
    shell.release(bulldoze);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);
    assert_eq!(played(&mut shell), names(&[BDOZE]));

    // Rezone is dimmed while bulldozing: `UI_error` at the press.
    let rezone = bar_point(&shell, BarButton::Rezone);
    shell.press(rezone);
    assert_eq!(played(&mut shell), names(&[hud::ERROR]));
    shell.release(rezone);
    assert!(played(&mut shell).is_empty());

    // Bulldozing, lots do not roll over (mask 1) but still click.
    let unbuilt = [50u16, 51, 65, 79]
        .into_iter()
        .find_map(|id| lot_point(&shell, id))
        .expect("an unbuilt lot on the main map");
    shell.hover(unbuilt);
    assert!(played(&mut shell).is_empty());
    shell.press(unbuilt);
    assert_eq!(played(&mut shell), names(&[NHOOD_CLICK]));
    // An empty lot: the cancel, the notice, and the bulldoze again when it
    // closes (`0x558876`, `0x5588a3`).
    shell.release(unbuilt);
    assert!(
        shell.shell_dialog_message().is_some(),
        "the empty lot notice"
    );
    assert_eq!(played(&mut shell), names(&[BDOZE_CANCEL]));
    shell.key_dialog(DialogKey::Enter);
    assert!(shell.shell_dialog_message().is_none());
    assert_eq!(played(&mut shell), names(&[BDOZE]));
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    // Bulldoze again ends the mode (`0x55b328`).
    shell.press(bulldoze);
    shell.release(bulldoze);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Normal);
    assert_eq!(played(&mut shell), names(&[NHOOD_CLICK, BDOZE_CANCEL]));
}

/// Every name the neighborhood and the text fields play is the install's,
/// from the interface (object −4, `0x57a54c`).
#[test]
fn the_neighborhood_sounds_play() {
    let Some(root) = crate::common::install_root() else {
        eprintln!("SIMS_INSTALL is not set; skipping the sound test");
        return;
    };
    let interface = i32::from(hud::INTERFACE) as u32;
    for name in ALL.into_iter().chain([TEXT_FIELD_ERROR]) {
        let mut mixer = Mixer::open(&root).expect("the sound files");
        mixer.input(Input::Hour(12));
        mixer.input(Input::Speed(sims_sim::speed::NORMAL));
        mixer.input(Input::Events(vec![SoundEvent::Play {
            object: interface,
            name: name.into(),
        }]));
        let frames = mixer.render(RATE as usize / 4);
        assert!(frames.iter().any(|&s| s != 0), "{name} is silent");
        assert!(mixer.new_faults().is_empty(), "{name}");
    }
}
