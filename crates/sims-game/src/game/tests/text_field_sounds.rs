//! The lot's text fields' error sound (`+0x19c`, `UI_Error`): a typed
//! character with no room left (`0x5f29c3`) and a paste cut short
//! (`0x5f47be`), in the cheat console, Edit Bio and a VM text prompt.
//! Control characters, and a paste that fits, stay silent.

use super::*;
use crate::text_field_sounds::TEXT_FIELD_ERROR;
use sims_ui::cheat_console::MAX_INPUT_LEN;

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    let _ = game.take_sounds();
    game
}

fn heard(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|sound| match sound {
            sims_vm::SoundEvent::Play { name, object } if object == crate::hud::INTERFACE => {
                Some(name)
            }
            _ => None,
        })
        .collect()
}

const ERR: [&str; 1] = [TEXT_FIELD_ERROR];

#[test]
fn the_cheat_console_errs_when_full() {
    let mut game = open_pack();
    // Closed, nothing sounds.
    assert!(!game.cheat_console_char('a'));
    assert!(!game.cheat_console_paste(Some("abc")));
    assert!(heard(&mut game).is_empty());

    game.toggle_cheat_console();
    assert!(game.cheat_console_open());
    let _ = game.take_sounds();
    // A paste that fits is silent; its control characters do not count.
    assert!(game.cheat_console_paste(Some("ab\ncd")));
    assert_eq!(game.cheat_console().input(), "abcd");
    assert!(heard(&mut game).is_empty());
    // A paste cut short errs, though most of it went in.
    let long = "x".repeat(MAX_INPUT_LEN);
    assert!(game.cheat_console_paste(Some(&long)));
    assert_eq!(game.cheat_console().input().chars().count(), MAX_INPUT_LEN);
    assert_eq!(heard(&mut game), ERR);
    // Full: a typed character and a paste err; a control character does not.
    assert!(!game.cheat_console_char('y'));
    assert_eq!(heard(&mut game), ERR);
    assert!(!game.cheat_console_char('\u{7}'));
    assert!(heard(&mut game).is_empty());
    assert!(!game.cheat_console_paste(Some("z")));
    assert_eq!(heard(&mut game), ERR);
}

#[test]
fn edit_bio_errs_when_full() {
    let mut game = open_pack();
    let sim = game
        .lot
        .world()
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("a person on the open-pack lot")
        .id;
    let _ = game.open_edit_bio(sim);
    assert!(game.edit_bio_dialog().is_some());
    let _ = game.take_sounds();
    let bio_len = |game: &Game| game.edit_bio_dialog().unwrap().1.text().chars().count();

    game.dialog_select_all();
    assert!(game.dialog_paste(Some("short\r\nbio")));
    assert!(heard(&mut game).is_empty(), "a paste that fits");
    let room = sims_ui::edit_bio::LIMIT - bio_len(&game);
    let long = "w".repeat(room + 5);
    assert!(game.dialog_paste(Some(&long)));
    assert_eq!(bio_len(&game), sims_ui::edit_bio::LIMIT);
    assert_eq!(heard(&mut game), ERR, "a paste cut short");
    assert!(!game.type_dialog_char('q'));
    assert_eq!(heard(&mut game), ERR, "a character with no room");
    // Return types a newline, which has no room either (`0x5f28b6`).
    let _ = game.dialog_confirm_key(crate::hud::DialogKey::Enter);
    assert_eq!(heard(&mut game), ERR, "Return with no room");
    assert!(!game.type_dialog_char('\u{7}'));
    assert!(heard(&mut game).is_empty(), "a control character");
}

/// Puts one blocking kind-3 (text entry) prompt on the open pack's phone
/// (object guid `0x7f000030`), as `interface_pass.rs` does.
fn open_text_prompt(game: &mut Game) {
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    if let Some(obj) = world.objects.get_mut(&phone) {
        obj.set_flags(1, false);
    }
    world.dialogs.records.push(sims_sim::Dialog {
        caller: phone,
        operands: [0, 0, 2, 0, 0, 3, 0, 0],
        status: 0,
    });
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    assert_eq!(game.run(1), 0, "the tick pauses on the prompt");
    game.render();
    assert!(game.dialog_entry().is_some(), "the prompt has a field");
}

#[test]
fn a_vm_text_prompt_errs_when_full() {
    let mut game = open_pack();
    // No field: typing and pasting are silent.
    assert!(!game.type_dialog_char('a'));
    assert!(!game.dialog_paste(Some("a")));
    assert!(heard(&mut game).is_empty());

    open_text_prompt(&mut game);
    let _ = game.take_sounds();
    assert!(game.dialog_paste(Some("ab")));
    assert!(heard(&mut game).is_empty(), "a paste that fits");
    let mut typed = 0;
    while game.type_dialog_char('m') {
        typed += 1;
        assert!(typed < 4096, "the field has a limit");
    }
    let full = game.dialog_entry().unwrap().chars().count();
    assert!(full >= 2);
    // The refused character that found the field full errs, once.
    assert_eq!(heard(&mut game), ERR);
    assert!(!game.type_dialog_char('\u{7}'));
    assert!(heard(&mut game).is_empty(), "a control character");
    // Select it all (Shift+Home from the end) and paste more than the
    // field holds.
    assert!(game.dialog_home(true, true));
    let long = "p".repeat(full + 3);
    assert!(game.dialog_paste(Some(&long)));
    assert_eq!(game.dialog_entry().unwrap().chars().count(), full);
    assert_eq!(heard(&mut game), ERR, "a paste cut short");
}
