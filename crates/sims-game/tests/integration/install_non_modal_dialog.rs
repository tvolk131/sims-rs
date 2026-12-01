//! A dialog that does not stop the game (Dialog operand 7 bit 7), raised
//! by a real install object on the suite's default install house, in play
//! mode, end to end through [`Game`]: it is drawn while the ticks go on, a
//! press of its button closes it, it goes through a save kept in a
//! temporary folder (removed after, leaving the system's temporary folder
//! as it was), and the 40 s timer answers the kind that has one.
//!
//! The install's only non-modal dialogs are informs (operand 7 bit 0)
//! asked by its help object and its tutorial object, which no house holds.
//! Each is of kind 4 (a message), which the original gives no timer
//! (`0x436c89` arms kinds 0 to 2), but for four of the tutorial object's,
//! of kind 0. So the test takes the help object (the object that asks the
//! house's first dialog) into its own routine that asks one, tree 4123:
//! the routine shows the dialog and then waits, never asking it again, for
//! a press. For the timer, the same record is then made kind 0, as the
//! tutorial object's are.
//!
//! Skipped without `SIMS_INSTALL`.

use crate::common::{TempDir, goth_options, install_root};
use sims_game::{Game, Options};
use sims_sim::World;
use sims_ui::dialog_timer::AUTO_ANSWER_US;
use sims_vm::boot::save::Saved;
use std::collections::BTreeSet;
use std::ffi::OsString;

/// The help object's routine that asks a non-modal dialog and then waits.
const ASKS_AND_WAITS: u16 = 4123;
/// Its locals.
const LOCALS: usize = 3;
/// Record statuses (`sims_vm` `primitives::dialog`).
const SHOWN: u8 = 1;
const DONE: u8 = 5;
/// The bits of operand 7 the dialog has: it only informs, and does not
/// stop the game.
const INFORMS: u8 = 1;
const NON_MODAL: u8 = 0x80;
/// Kinds (operand 5): a message, and a one-button dialog.
const MESSAGE: u8 = 4;
const ONE_BUTTON: u8 = 0;

/// Changes the lot's world as `edit` does, through a save and a restore.
fn patch(game: &mut Game, edit: impl FnOnce(&mut World)) {
    let lot = game.lot_mut();
    let saved = lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("the world comes first");
    let mut world = saved.world().clone();
    edit(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    lot.restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
}

/// The suite's default install house, in play mode, with the help object's
/// first dialog answered by a press of its last button, and the help
/// object then sent into [`ASKS_AND_WAITS`]. Returns the game and the help
/// object.
fn asking() -> Option<(Game, u16)> {
    let install = install_root()?;
    let mut game = Game::open(&Options {
        answers: Vec::new(),
        play: true,
        ..goth_options(install)
    })
    .expect("the house opens");
    game.resize([800, 600]);
    assert_eq!(game.advance(149_999), 1);
    let helper = game.asking().expect("the first dialog").shown.object;
    press_last_button(&mut game);
    assert!(game.asking().is_none());
    patch(&mut game, |world| {
        let object = world.objects.get_mut(&helper).expect("the help object");
        let mut frame = object.stack[0].clone();
        frame.tree = ASKS_AND_WAITS;
        frame.node = 0;
        frame.locals = vec![0; LOCALS].into();
        frame.parameters.clear();
        frame.primitive_state = 0;
        object.stack = vec![frame];
        world.frame_storage.remove(&helper);
    });
    Some((game, helper))
}

/// Presses and releases the drawn dialog's last button.
fn press_last_button(game: &mut Game) {
    game.render();
    let layout = game.dialog().expect("a dialog drawn");
    let b = *layout.buttons.last().expect("a button");
    let point = [b.x + b.width / 2, b.y + b.height / 2];
    game.press(point);
    game.release(point);
}

/// The help object's non-modal records: their operands and status.
fn records(game: &Game, helper: u16) -> Vec<([u8; 8], u8)> {
    game.lot()
        .world()
        .dialogs
        .records
        .iter()
        .filter(|r| r.caller == helper && r.operands[7] & NON_MODAL != 0)
        .map(|r| (r.operands, r.status))
        .collect()
}

/// The entries of the system's temporary folder whose names start with
/// `prefix`, sorted (the set orders them).
#[allow(clippy::disallowed_methods)]
fn temp_entries(prefix: &str) -> BTreeSet<OsString> {
    std::fs::read_dir(std::env::temp_dir())
        .expect("the temporary folder")
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .filter(|name| name.to_string_lossy().starts_with(prefix))
        .collect()
}

#[test]
fn an_install_objects_non_modal_dialog_is_drawn_while_the_game_goes_on() {
    let Some((mut game, helper)) = asking() else {
        return;
    };
    // The tick runs the routine: the record is made and shown, and its
    // caller goes on (an inform) into its wait; the game is not stopped.
    let ticks = game.lot().ticks();
    assert_eq!(game.run(1), 1);
    let shown = records(&game, helper);
    assert_eq!(shown.len(), 1);
    let (operands, status) = shown[0];
    assert_eq!(status, SHOWN);
    assert_eq!(operands[5] & 0x7f, MESSAGE);
    assert_eq!(operands[7] & (INFORMS | NON_MODAL), INFORMS | NON_MODAL);
    assert!(game.asking().is_none(), "nothing waits for the player");
    game.render();
    let layout = game.dialog().expect("the dialog is drawn");
    assert_eq!(layout.caller, helper);
    assert!(!layout.lines.is_empty(), "with the install's text");
    assert_eq!(layout.buttons.len(), 1);

    // The game goes on with it shown, ticking and timing, and a message
    // has no timer: 40 s and more do not answer it.
    assert!(!game.auto_answer_running());
    let advanced = game.advance(AUTO_ANSWER_US * 2);
    assert!(advanced > 0, "ticks run with the dialog shown");
    assert_eq!(game.lot().ticks(), ticks + 1 + advanced);
    assert_eq!(game.stopped(), None);
    assert_eq!(records(&game, helper), shown, "still shown, unanswered");
    game.render();
    assert!(game.dialog().is_some_and(|l| l.caller == helper));

    // Through a save kept in a temporary folder and a restore from it:
    // shown and drawn the same. The folder goes with its guard, and the
    // system's temporary folder is as it was.
    let prefix = format!("non-modal-install-{}-", std::process::id());
    let before = temp_entries(&prefix);
    {
        let dir = TempDir::new(&format!("non-modal-install-{}", std::process::id()));
        assert!(dir.is_dir());
        let store = sims_sim::Snapshots::open(&dir.join("saves")).expect("a store");
        assert!(game.save_to(&store, "lot"));
        let hash = game.lot().world().hash();
        game.run(3);
        assert!(game.restore_from(&store, "lot"));
        assert_eq!(game.lot().world().hash(), hash);
        assert_eq!(records(&game, helper), shown);
        game.render();
        assert!(game.dialog().is_some_and(|l| l.caller == helper));
        assert_ne!(temp_entries(&prefix), before, "the folder is there");
    }
    assert_eq!(temp_entries(&prefix), before, "and gone with its guard");

    // A press of its button closes it: its caller had gone on, so the
    // answer only closes the record, which is never asked again.
    press_last_button(&mut game);
    assert_eq!(records(&game, helper)[0].1, DONE);
    game.render();
    assert!(game.dialog().is_none());
    assert!(game.run(20) > 0);
    assert!(
        records(&game, helper)
            .iter()
            .all(|&(_, status)| status != SHOWN)
    );
    game.render();
    assert!(game.dialog().is_none(), "not asked again");
}

#[test]
fn the_40_s_timer_answers_an_install_objects_one_button_non_modal_dialog() {
    let Some((mut game, helper)) = asking() else {
        return;
    };
    assert_eq!(game.run(1), 1);
    // The record made a one-button dialog, as the tutorial object's are,
    // and shown again: its timer runs.
    patch(&mut game, |world| {
        for r in &mut world.dialogs.records {
            if r.caller == helper && r.operands[7] & NON_MODAL != 0 {
                r.operands[5] = ONE_BUTTON;
                r.status = 0;
            }
        }
    });
    assert_eq!(game.run(1), 1);
    assert_eq!(records(&game, helper)[0].1, SHOWN);
    game.render();
    assert!(game.dialog().is_some_and(|l| l.caller == helper));
    assert!(game.auto_answer_running());
    // Not before the whole 40 s, with the ticks going on all the while.
    let ticks = game.lot().ticks();
    game.advance(AUTO_ANSWER_US - 1);
    assert!(game.lot().ticks() > ticks);
    assert_eq!(records(&game, helper)[0].1, SHOWN);
    game.advance(1);
    assert_eq!(records(&game, helper)[0].1, DONE, "the timer answered");
    assert!(!game.auto_answer_running());
    game.render();
    assert!(game.dialog().is_none());
}
