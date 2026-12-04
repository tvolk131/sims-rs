//! Which Buy subcategory is chosen when the availability matrices
//! (`0x5050e4`, read by the layout `0x506765`) disable buttons: a category
//! press always chooses subcategory 0 (`0x5064fb..0x5065b1`) and lights its
//! button (`0x507086`), enabled or not; the layout never moves the choice.

use super::*;

/// The Buy layout's button for `command`: its centre, whether it is
/// enabled and whether it is lit.
fn button(game: &Game, command: &Command) -> Option<([i32; 2], bool, bool)> {
    game.hud
        .buy_layout()
        .widgets
        .iter()
        .find(|w| w.command.as_ref() == Some(command))
        .and_then(|w| match w.kind {
            sims_ui::buy::BuyWidgetKind::Button {
                enabled, selected, ..
            } => Some((
                [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2],
                enabled,
                selected,
            )),
            _ => None,
        })
}

fn press(game: &mut Game, command: &Command) {
    let (point, ..) = button(game, command).unwrap_or_else(|| panic!("{command:?}'s button"));
    let _ = game.press(point);
    game.render();
}

#[test]
fn a_category_press_chooses_subcategory_zero_even_when_it_is_disabled() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();
    game.set_mode(Mode::Buy);
    if !game.hud.controls.expanded {
        game.toggle_panel();
    }
    game.render();

    press(&mut game, &Command::BuyCategory(0));
    assert_eq!(game.hud.buy_state.subcategory, 0);
    // The open pack sets no function subsort: by function only button 7,
    // which reads no matrix, is enabled. Button 0 stays chosen and lit.
    let (_, enabled, lit) = button(&game, &Command::BuySubcategory(0)).expect("button 0");
    assert!(!enabled, "the open pack disables button 0");
    assert!(lit, "the chosen subcategory is lit, enabled or not");
    let (_, enabled, lit) = button(&game, &Command::BuySubcategory(7)).expect("button 7");
    assert!(enabled && !lit);

    // A disabled button's press errors and keeps the choice.
    let _ = game.take_sounds();
    press(&mut game, &Command::BuySubcategory(1));
    assert!(
        game.take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::ERROR))
    );
    assert_eq!(game.hud.buy_state.subcategory, 0);

    // The enabled one is chosen; leaving and entering the category again
    // goes back to subcategory 0, not to the enabled button or the last
    // choice.
    press(&mut game, &Command::BuySubcategory(7));
    assert_eq!(game.hud.buy_state.subcategory, 7);
    press(&mut game, &Command::BuyBack);
    press(&mut game, &Command::BuyCategory(0));
    assert_eq!(game.hud.buy_state.subcategory, 0);
    assert!(button(&game, &Command::BuySubcategory(0)).is_some_and(|(_, _, lit)| lit));
}
