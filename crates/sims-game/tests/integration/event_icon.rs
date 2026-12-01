//! The event owner's icon (`cTutorialIcon`) drawn from an installed
//! object's own `BMP_` 300.

use crate::common::{goth_options, install_root};
use sims_game::Game;
use sims_ui::frame::Rect;

const SIZE: [i32; 2] = [800, 600];

/// Sets the lot's event owner, as the set-event-owner routine (0x444bc8)
/// would, through a save.
fn set_event_owner(game: &mut Game, owner: u16) {
    let lot = game.lot_mut();
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    world.event_owner = owner;
    lot.restore(saved.with_world(world)).unwrap();
}

#[test]
fn the_event_owners_icon_draws_its_own_bitmap_from_the_install() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to draw the event owner's icon");
        return;
    };
    let mut game = Game::open(&goth_options(root)).unwrap();
    game.resize(SIZE);
    game.render();
    assert_eq!(game.event_icon_rect(), None);
    let before = game.render().color.clone();
    let home = Rect::new(754, 1, 45, 45);
    // Every type on the lot: each owner's `BMP_` 300, or the frames.
    let mut types = std::collections::BTreeMap::new();
    for (&id, object) in &game.lot().world().objects {
        types.entry(object.guid).or_insert(id);
    }
    let (mut pictures, mut frames) = (0, 0);
    for (_, id) in types {
        set_event_owner(&mut game, id);
        let canvas = game.render().color.clone();
        assert_eq!(game.event_icon_rect(), Some(home));
        let at = |x: i32, y: i32| y as usize * SIZE[0] as usize + x as usize;
        match game.event_icon_picture() {
            Some(picture) => {
                pictures += 1;
                // Cell (0, 0), drawn opaque at the icon's top left.
                let [r, g, b, _] = picture.image.pixel(0, 0).unwrap();
                let rgb = |c: u8| u32::from(c);
                let want = (rgb(r) << 16) | (rgb(g) << 8) | rgb(b);
                assert_eq!(canvas[at(home.x, home.y)] & 0x00f8_fcf8, want & 0x00f8_fcf8);
            }
            None => {
                frames += 1;
                assert_eq!(canvas[at(home.x, home.y + 20)], 0);
                assert_eq!(canvas[at(home.x + 1, home.y + 20)], 0x00ff_ffff);
            }
        }
    }
    assert!(frames > 0, "most objects have no icon bitmap");
    // The house's lot has types with one, so the loader is exercised.
    assert!(pictures > 0, "some types on the lot have an icon bitmap");
    eprintln!("event icon: {pictures} types with BMP_ 300, {frames} without");
    set_event_owner(&mut game, 0);
    assert_eq!(game.render().color, before);
}
