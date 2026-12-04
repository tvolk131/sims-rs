//! Doors and windows bought from the Build Mode lists on the Goths' lot:
//! the portal tile's constructor (`0x44099b` → `0x463050`) and the
//! purchase path after it. The held group's place test (`0x463314`) and
//! its put and take-off (`0x4630d9` → `0x463159`, `0x4634f2`) style and
//! restore the walls it stands against at every step.

use super::*;
use sims_vm::{BuyCursor, CatalogSource, SellRefund};

/// Definition word indices: type, group, place in the group, price, build
/// list (1 doors, 2 windows) and room sort.
const TYPE: usize = 9;
const GROUP: usize = 10;
const SUB_INDEX: usize = 11;
const PRICE: usize = 18;
const BUILD_LIST: usize = 69;
const ROOM_SORT: usize = 0x4e / 2;

/// A catalog door or window master: its GUID, build list, the number of
/// tiles its group has (two per tile of wall: one each side) and price.
#[derive(Debug, Clone, Copy)]
struct Portal {
    guid: u32,
    list: i16,
    tiles: usize,
    price: i32,
}

/// Every door and window master the install's Build lists hold, in GUID
/// order.
fn portals(lot: &Lot) -> Vec<Portal> {
    let catalog = lot.catalog();
    let words_of = |guid: u32| {
        let object = &catalog.objects[*catalog.by_guid.get(&guid)?];
        lot.program().definition(object.resource, object.chunk)
    };
    let mut out = Vec::new();
    for (&guid, &index) in &catalog.by_guid {
        let object = &catalog.objects[index];
        let Some(words) = words_of(guid) else {
            continue;
        };
        if words[TYPE] != 8
            || words[GROUP] == 0
            || words[SUB_INDEX] != -1
            || words[ROOM_SORT] != 0
            || !matches!(words[BUILD_LIST], 1 | 2)
        {
            continue;
        }
        let tiles = catalog
            .by_guid
            .iter()
            .filter(|&(&g, &i)| {
                catalog.objects[i].resource == object.resource
                    && words_of(g).is_some_and(|w| w[GROUP] == words[GROUP] && w[SUB_INDEX] != -1)
            })
            .count();
        out.push(Portal {
            guid,
            list: words[BUILD_LIST],
            tiles,
            price: i32::from(words[PRICE]),
        });
    }
    out
}

/// The first master of build list `list` whose group has `tiles` tiles.
fn portal(lot: &Lot, list: i16, tiles: usize) -> Portal {
    *portals(lot)
        .iter()
        .find(|p| p.list == list && p.tiles == tiles)
        .unwrap_or_else(|| panic!("a list {list} master of {tiles} tiles"))
}

/// The Goths' lot, run 60 updates, in Build Mode.
fn goth_build() -> Option<Lot> {
    let root = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    Some(lot)
}

/// Both floors' wall arrays.
fn walls(lot: &Lot) -> [Vec<u8>; 2] {
    WALLS.map(|id| lot.world().arrays[&id].data.clone())
}

/// A tile's ID, GUID, position and route cost list.
type TileState = (u16, u32, [i32; 3], Option<Vec<f32>>);

/// The group led by `lead`, along its list of tiles.
fn group_of(lot: &Lot, lead: u16) -> Vec<u16> {
    let mut parts = vec![lead];
    while let Some(&next) = lot.world().next_parts.get(parts.last().unwrap()) {
        parts.push(next);
    }
    parts
}

/// Each tile of `lead`'s group with its position and route cost list.
fn group_state(lot: &Lot, lead: u16) -> Vec<TileState> {
    group_of(lot, lead)
        .into_iter()
        .map(|id| {
            let o = &lot.world().objects[&id];
            (id, o.guid, o.position, o.portal.clone())
        })
        .collect()
}

/// Moves the held group to the first spot, scanning facing 0, 2, 4, 6
/// and then the tiles in `xs` × `ys` in order, where it fits.
fn first_fit(
    lot: &mut Lot,
    cursor: &mut BuyCursor,
    xs: std::ops::Range<i32>,
    ys: std::ops::RangeInclusive<i32>,
) -> Option<(i16, [i32; 2])> {
    for facing in [0i16, 2, 4, 6] {
        lot.buy_rotate(cursor, facing).unwrap();
        for x in xs.clone() {
            for y in ys.clone() {
                let fine = [x * 16 + 8, y * 16 + 8];
                if lot.buy_move(cursor, fine, 1).unwrap() {
                    return Some((facing, fine));
                }
            }
        }
    }
    None
}

/// Arms `portal` from its Build list, which makes its whole group as
/// portal tiles, each with an empty route cost list, off the lot.
fn arm(lot: &mut Lot, portal: Portal) -> BuyCursor {
    let cursor = lot
        .buy_start_from(portal.guid, 1, 0, CatalogSource::Build)
        .unwrap()
        .expect("armed");
    assert_eq!(cursor.price, portal.price);
    let group = group_state(lot, cursor.held);
    assert_eq!(group.len(), portal.tiles);
    for (id, _, position, costs) in &group {
        assert_eq!(costs.as_deref(), Some(&[][..]), "tile {id}");
        assert!(position[0] < 0, "tile {id} starts off the lot");
    }
    cursor
}

/// Buys `portal` at the first spot in `xs` × `ys` it fits, checking every
/// step of the way, and then undoes, redoes, saves, reloads and sells it.
fn buy_place_undo_redo_save_sell(
    mut lot: Lot,
    portal: Portal,
    xs: std::ops::Range<i32>,
    ys: std::ops::RangeInclusive<i32>,
) {
    let plain = walls(&lot);
    let funds = lot.world().budget.funds;

    // Hovering: the held group's put styles its walls; hiding it gives
    // them back plain.
    let mut cursor = arm(&mut lot, portal);
    let (facing, spot) = first_fit(&mut lot, &mut cursor, xs.clone(), ys.clone())
        .unwrap_or_else(|| panic!("{portal:x?} fits somewhere"));
    assert!(cursor.valid);
    let styled = walls(&lot);
    assert_ne!(styled, plain, "the held {portal:x?} styles its walls");
    lot.buy_hide(&mut cursor).unwrap();
    assert_eq!(walls(&lot), plain, "hidden, its walls are plain again");

    // Turning it where it stands takes it off and puts it back as the new
    // facing allows: its walls are never left styled for a facing it no
    // longer has.
    assert!(lot.buy_move(&mut cursor, spot, 1).unwrap());
    for turn in [2i16, 4, 6] {
        lot.buy_rotate(&mut cursor, (facing + turn) % 8).unwrap();
        lot.buy_hide(&mut cursor).unwrap();
        assert_eq!(walls(&lot), plain, "turned by {turn} and hidden");
        lot.buy_move(&mut cursor, spot, 1).unwrap();
    }
    lot.buy_rotate(&mut cursor, facing).unwrap();
    assert!(lot.buy_move(&mut cursor, spot, 1).unwrap());
    assert_eq!(walls(&lot), styled);

    // Cancelling deletes the whole group and leaves the walls plain.
    let held = group_of(&lot, cursor.held);
    lot.buy_cancel(&cursor).unwrap();
    assert_eq!(walls(&lot), plain, "cancelled");
    for id in &held {
        assert!(
            !lot.world().objects.contains_key(id),
            "tile {id} is deleted"
        );
    }
    assert_eq!(lot.world().budget.funds, funds);
    assert!(!lot.can_buy_undo());

    // Buying charges the master's price and keeps the walls styled.
    let mut cursor = arm(&mut lot, portal);
    lot.buy_rotate(&mut cursor, facing).unwrap();
    assert!(lot.buy_move(&mut cursor, spot, 1).unwrap());
    let arch = arch_spend(lot.world());
    let lead = lot.buy_commit(&cursor).unwrap();
    assert_eq!(lot.world().budget.funds, funds - portal.price);
    // A Build list master is bought into the architecture category
    // (`0x487b09`).
    assert_eq!(arch_spend(lot.world()), arch + portal.price);
    assert_eq!(walls(&lot), styled, "bought");
    let bought = group_state(&lot, lead);
    assert!(bought.iter().all(|(_, _, p, c)| p[0] >= 0 && c.is_some()));

    // Undo refunds it in full, takes it off and gives the walls back; Redo
    // buys it again where it stood.
    assert!(lot.buy_undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds);
    assert_eq!(walls(&lot), plain, "undone");
    assert!(
        group_of(&lot, lead).iter().all(|id| lot
            .world()
            .objects
            .get(id)
            .is_none_or(|o| o.position[0] < 0)),
        "undone, the group is off the lot"
    );
    assert!(lot.buy_redo().unwrap());
    assert_eq!(lot.world().budget.funds, funds - portal.price);
    assert_eq!(walls(&lot), styled, "redone");
    let redone = lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == bought[0].1 && o.position == bought[0].2)
        .map(|(&id, _)| id)
        .expect("the lead is back");
    let positions = |state: &[TileState]| {
        state
            .iter()
            .map(|(_, guid, position, costs)| (*guid, *position, costs.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(positions(&group_state(&lot, redone)), positions(&bought));

    // A save and reload keeps the group, its route cost lists and walls.
    let saved = lot.save().unwrap();
    let bytes = saved.encode();
    let mut reloaded = goth_build().unwrap();
    reloaded
        .restore(sims_vm::boot::save::Saved::decode(&bytes).unwrap())
        .unwrap();
    reloaded.set_mode(sims_vm::PanelMode::Build).unwrap();
    assert_eq!(walls(&reloaded), styled, "reloaded");
    assert_eq!(
        positions(&group_state(&reloaded, redone)),
        positions(&bought)
    );
    assert_eq!(reloaded.world().budget.funds, funds - portal.price);

    // Picked up and sold, it refunds its resale value and gives its walls
    // back; Undo of the sale charges back the unscaled value the sale's
    // record keeps (`0x487e85`, `0x48bd45`) and styles them again.
    for lot in [&mut lot, &mut reloaded] {
        let (value, mode) = lot.sell_refund(redone).unwrap();
        assert_eq!(value, portal.price, "nothing has worn it");
        assert_eq!(mode, SellRefund::Scaled, "a Build list object sells scaled");
        let refund = SellRefund::Scaled.refund(value);
        let before = lot.world().budget.funds;
        let cursor = lot.buy_pick_up(redone).unwrap().expect("picked up");
        assert!(lot.buy_sell(&cursor).unwrap());
        assert_eq!(lot.world().budget.funds, before + refund);
        assert_eq!(walls(lot), plain, "sold");
        assert!(lot.buy_undo().unwrap());
        assert_eq!(lot.world().budget.funds, before + refund - value);
        assert_eq!(walls(lot), styled, "sale undone");
        assert_eq!(positions(&group_state(lot, redone)), positions(&bought));
    }
}

/// A one-tile door: two portal tiles, one each side of the wall.
#[test]
fn a_catalog_door_is_bought_placed_turned_undone_redone_saved_and_sold() {
    let Some(lot) = goth_build() else {
        return;
    };
    let door = portal(&lot, 1, 2);
    buy_place_undo_redo_save_sell(lot, door, 1..51, 1..=50);
}

/// A one-tile window.
#[test]
fn a_catalog_window_is_bought_placed_turned_undone_redone_saved_and_sold() {
    let Some(lot) = goth_build() else {
        return;
    };
    let window = portal(&lot, 2, 2);
    buy_place_undo_redo_save_sell(lot, window, 1..51, 1..=50);
}

/// Windows two and three tiles wide: four and six portal tiles.
#[test]
fn wide_catalog_windows_are_bought_placed_turned_undone_redone_saved_and_sold() {
    let Some(lot) = goth_build() else {
        return;
    };
    for tiles in [4, 6] {
        let window = portal(&lot, 2, tiles);
        let lot = goth_build().unwrap();
        buy_place_undo_redo_save_sell(lot, window, 1..51, 1..=50);
    }
}

/// A door two tiles wide fits nowhere on the furnished house, so it goes
/// on a new wall outside, from corner [20, 10] to [24, 10].
#[test]
fn a_wide_catalog_door_is_bought_on_a_new_wall() {
    let Some(mut lot) = goth_build() else {
        return;
    };
    let door = portal(&lot, 1, 4);
    let plan = plan_wall_drag(
        lot.world(),
        [20, 10],
        [24, 10],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &BuildPrices::default(),
    );
    assert!(plan.valid);
    assert!(lot.build_commit_wall(&plan).unwrap());
    buy_place_undo_redo_save_sell(lot, door, 20..24, 9..=10);
}

/// The door's own wall test (`0x463314`, code 0x16): at a spot where it
/// fits, the same door refuses once only the style words of the walls it
/// styled there (cell bytes 2..6) are set as its put left them, with no
/// other object, wall segment or flag changed.
#[test]
fn a_catalog_door_refuses_a_wall_whose_style_is_not_plain() {
    let Some(mut lot) = goth_build() else {
        return;
    };
    let door = portal(&lot, 1, 2);
    let plain = walls(&lot);
    let mut cursor = arm(&mut lot, door);
    let (facing, spot) = first_fit(&mut lot, &mut cursor, 1..51, 1..=50).expect("fits");
    let styled = walls(&lot);
    lot.buy_cancel(&cursor).unwrap();
    assert_eq!(walls(&lot), plain);

    let mut changed = 0;
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    for (level, id) in WALLS.into_iter().enumerate() {
        let data = &mut world.arrays.get_mut(&id).unwrap().data;
        for (at, byte) in data.iter_mut().enumerate() {
            if (2..6).contains(&(at % 14)) && styled[level][at] != plain[level][at] {
                *byte = styled[level][at];
                changed += 1;
            }
        }
    }
    assert!(changed > 0, "the door's put changed a style word");
    lot.restore(saved.with_world(world)).unwrap();
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();

    let mut cursor = arm(&mut lot, door);
    lot.buy_rotate(&mut cursor, facing).unwrap();
    assert!(!lot.buy_move(&mut cursor, spot, 1).unwrap(), "refused");
    lot.buy_cancel(&cursor).unwrap();
}

/// A door or window in hand that is not on a plain wall does not fit:
/// against no wall (code 6 from its tiles' own tests) or against a wall
/// another door or window already styled (`0x463314`, code 0x16).
#[test]
fn a_catalog_door_fits_only_against_a_plain_wall() {
    let Some(mut lot) = goth_build() else {
        return;
    };
    let door = portal(&lot, 1, 2);
    // Window 72 stands on the wall at [26, 21]..[26, 22].
    let window = lot.world().objects[&72].position;
    let mut cursor = arm(&mut lot, door);
    for facing in [0i16, 2, 4, 6] {
        lot.buy_rotate(&mut cursor, facing).unwrap();
        assert!(
            !lot.buy_move(&mut cursor, [window[0], window[1]], 1)
                .unwrap(),
            "facing {facing}"
        );
        // Out in the garden, no wall.
        assert!(
            !lot.buy_move(&mut cursor, [5 * 16 + 8, 5 * 16 + 8], 1)
                .unwrap(),
            "facing {facing}"
        );
    }
    lot.buy_cancel(&cursor).unwrap();
}

/// [`Lot::snap_wall_corner`] rounds in the lot's view: at rotation 1 the
/// lot point [128, 136] is view [888, 128], a tie the view rounds up.
#[test]
fn the_lot_snaps_a_wall_corner_in_its_view() {
    let Some(mut lot) = goth_build() else {
        return;
    };
    assert_eq!(lot.snap_wall_corner([128, 136]), [8, 9]);
    lot.set_view_rotation(1);
    assert_eq!(lot.snap_wall_corner([128, 136]), [8, 8]);
    assert_eq!(
        lot.snap_wall_corner([128, 136]),
        sims_vm::snap_wall_corner_turned([128, 136], 52, 1)
    );
}

/// A bought door that Undo took off waits off the lot for Redo; a new
/// purchase clears the Redo stack and deletes the whole group, every
/// portal tile of it (`0x493259` → `0x48c20e`), and the new door styles
/// the same wall.
#[test]
fn a_new_purchase_deletes_every_tile_of_an_undone_door() {
    let Some(mut lot) = goth_build() else {
        return;
    };
    let door = portal(&lot, 1, 2);
    let plain = walls(&lot);
    let mut cursor = arm(&mut lot, door);
    let (facing, spot) = first_fit(&mut lot, &mut cursor, 1..51, 1..=50).unwrap();
    let lead = lot.buy_commit(&cursor).unwrap();
    let styled = walls(&lot);
    let tiles = group_of(&lot, lead);
    assert_eq!(tiles.len(), 2);
    assert!(lot.buy_undo().unwrap());
    assert!(lot.can_buy_redo());
    assert_eq!(walls(&lot), plain);
    for id in &tiles {
        assert!(
            lot.world().objects[id].position[0] < 0,
            "tile {id} waits off the lot"
        );
    }

    let mut cursor = arm(&mut lot, door);
    lot.buy_rotate(&mut cursor, facing).unwrap();
    assert!(lot.buy_move(&mut cursor, spot, 1).unwrap());
    let again = lot.buy_commit(&cursor).unwrap();
    assert!(!lot.can_buy_redo());
    for id in &tiles {
        let reused = group_of(&lot, again).contains(id);
        assert!(
            reused || !lot.world().objects.contains_key(id),
            "tile {id} is deleted or taken again by the new door"
        );
    }
    assert!(
        lot.world()
            .objects
            .values()
            .filter(|o| o.portal.is_some() && o.position[0] < 0)
            .count()
            == 0,
        "no portal tile is left off the lot"
    );
    assert_eq!(walls(&lot), styled);
}
