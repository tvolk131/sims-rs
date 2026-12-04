//! Control-click with the Door or Window Tool: selling a door or window
//! from its wall while another is in hand (`0x48654d..0x4866e2`,
//! `Interpreter::sell_wall_object`).

use super::wall_refunds::{PICKED_UP, portal_interpreter_with, standing, wide_portal_window};
use super::*;
use sims_vm::{BuyActionKind, SellRefund, ToolClass, WallObjectSale};

/// Definition word 69 (`+0x8a`): the catalog master's build type, which
/// puts it in a build list (`0x485870`).
const BUILD_TYPE: usize = 69;
/// Definition word 20: the type's SLOT chunk.
const SLOT_CHUNK: usize = 20;
/// Data word 40: the pick's flags (`0x4aa8a8..0x4aa8b4`).
const FLAGS: usize = 40;
/// Data word 41: the value (`0x43219a`).
const VALUE: usize = 41;
/// Data word 43: what Buy Mode may do with the object (2 move, 8 delete).
const BUY_FLAGS: usize = 43;
/// Data word 15: halves the value when set.
const HALVED: usize = 15;
const DOOR: i16 = 0x8000_u16 as i16;
const WINDOW: i16 = 0x4000;

/// The door tool's class and the window tool's, as either tool arms with
/// one in hand (`0x4878f3`: modes 3 and 4, scaled and refunding).
fn door_tool() -> ToolClass {
    ToolClass::armed(Some(1), false)
}
fn window_tool() -> ToolClass {
    ToolClass::armed(Some(2), false)
}

/// The two-tile window of the portal type, in build list `list` (the
/// type's own master), each tile flagged `flag` in data word 40 and worth
/// 125, movable and deletable (data word 43 bits 2 and 8), with the
/// interpreter that runs its `USER_PICKUP`.
fn wall_object(list: i16, flag: i16) -> (World, sims_vm::Program, sims_content::Catalog) {
    wall_object_editing(list, flag, |_| {})
}

/// [`wall_object`], its library also changed by `edit`.
fn wall_object_editing(
    list: i16,
    flag: i16,
    edit: impl FnOnce(&mut sims_vm::LibraryData),
) -> (World, sims_vm::Program, sims_content::Catalog) {
    let (program, catalog) = portal_interpreter_with(|library| {
        library.definitions.get_mut(&2).unwrap()[BUILD_TYPE] = list;
        edit(library);
    });
    let (mut world, _) = wide_portal_window();
    for id in [104, 105] {
        let object = world.objects.get_mut(&id).unwrap();
        object.data[FLAGS] |= flag;
        object.data[VALUE] = 125;
        object.data[BUY_FLAGS] = 0x000a;
    }
    (world, program, catalog)
}

/// Sells `id` with `held`, into the architecture category, and returns
/// the sale.
fn sell(
    program: &sims_vm::Program,
    catalog: &sims_content::Catalog,
    world: &mut World,
    id: u16,
    held: ToolClass,
) -> Option<WallObjectSale> {
    Interpreter::new(program, catalog, Stream::Global)
        .sell_wall_object(world, id, held, ARCHITECTURE_BUDGET)
        .unwrap()
}

/// With the window tool in hand, Control-click sells a window for 80 %
/// of its value, rounded (`0x48663c..0x486665`), into the tool's budget
/// category (`0x4929fb` → `0x46d91c`). The group goes off the lot through
/// its `UserPickup(0)` (`0x422ff5`), which runs `USER_PICKUP`, and the
/// Undo record keeps the scaled refund (`0x48ba19` kind 3), which Undo
/// charges back and Redo refunds again.
#[test]
fn control_click_with_the_window_tool_sells_a_window_for_80_percent() {
    let (mut world, program, catalog) = wall_object(2, WINDOW);
    let asked = std::cell::RefCell::new(Vec::new());
    let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
    interp.asked = Some(&asked);
    let funds = world.budget.funds;
    let spent = arch_spend(&world);
    let placed = world.objects[&104].position;

    // Clicking the second tile sells the group by its lead.
    let sale = interp
        .sell_wall_object(&mut world, 105, window_tool(), ARCHITECTURE_BUDGET)
        .unwrap()
        .expect("the window is sold");
    assert_eq!(sale.refund, 100, "ftol(125 * 0.8 + 0.5)");
    assert_eq!(sale.refund, SellRefund::Scaled.refund(125));
    let record = &sale.record;
    assert_eq!(record.kind, BuyActionKind::Sell);
    assert_eq!(record.object, 104);
    assert_eq!(record.guid, 0x1234_5679);
    assert_eq!(record.position, placed);
    assert_eq!(record.price, 100);
    assert_eq!(record.budget_category, ARCHITECTURE_BUDGET);
    assert!(!record.placed);
    assert!(record.before.is_some() && record.after.is_none());

    assert_eq!(world.budget.funds, funds + 100);
    assert_eq!(arch_spend(&world), spent - 100);
    assert!(standing(&world, 104).is_none() && standing(&world, 105).is_none());
    // Still registered, for Undo.
    assert!(world.objects.contains_key(&104) && world.objects.contains_key(&105));
    assert_eq!(world.objects[&104].data[PICKED_UP], 99);
    assert!(asked.borrow().iter().any(|a| a.function == 12));

    let mut record = sale.record;
    assert!(interp.buy_undo_purchase(&mut world, &mut record).unwrap());
    assert_eq!(standing(&world, 104), Some(placed));
    assert!(standing(&world, 105).is_some());
    assert_eq!(world.budget.funds, funds);
    assert_eq!(arch_spend(&world), spent);
    assert!(interp.buy_redo_purchase(&mut world, &mut record).unwrap());
    assert!(standing(&world, 104).is_none() && standing(&world, 105).is_none());
    assert_eq!(world.budget.funds, funds + 100);
}

/// The door tool asks the pick for bit 0x8000 and the window tool for
/// bit 0x4000 (`0x4865a2`): each sells only its own kind, and a door or a
/// window in either build list (`0x4865d3`, `0x4865e4`).
#[test]
fn each_tool_sells_only_what_its_pick_finds() {
    for (list, flag, tool, sells) in [
        (1, DOOR, door_tool(), true),
        (1, DOOR, window_tool(), false),
        (2, WINDOW, window_tool(), true),
        (2, WINDOW, door_tool(), false),
        // The list need not match the tool: the pick decides.
        (2, DOOR, door_tool(), true),
        (1, WINDOW, window_tool(), true),
    ] {
        let (mut world, program, catalog) = wall_object(list, flag);
        let before = world.hash();
        let sale = sell(&program, &catalog, &mut world, 104, tool);
        assert_eq!(sale.is_some(), sells, "{list} {flag:#x} {}", tool.mode);
        if !sells {
            assert_eq!(world.hash(), before);
        }
    }
}

/// A refusal case: its name, the edit that makes it (giving the object
/// clicked and the class in hand), and the build list of the window.
type Refusal = (
    &'static str,
    Box<dyn Fn(&mut World) -> (u16, ToolClass)>,
    i16,
);

/// Every check the press makes before it pays (`0x486606`, `0x48662f`)
/// leaves the lot as it was when it fails.
#[test]
fn a_refused_sale_changes_nothing() {
    let refusals: Vec<Refusal> = vec![
        // The Control drag runs only in modes 3 and 4 (+0x79).
        (
            "mode 5",
            Box::new(|_| (104, ToolClass::armed(Some(3), false))),
            2,
        ),
        (
            "mode 1",
            Box::new(|_| (104, ToolClass::armed(None, false))),
            2,
        ),
        // ... and with +0x77 set.
        (
            "unscaled",
            Box::new(|_| {
                (
                    104,
                    ToolClass {
                        scaled: false,
                        ..window_tool()
                    },
                )
            }),
            2,
        ),
        // The pick finds nothing without the flag.
        (
            "no flag",
            Box::new(|w| {
                for id in [104, 105] {
                    w.objects.get_mut(&id).unwrap().data[FLAGS] &= !WINDOW;
                }
                (104, window_tool())
            }),
            2,
        ),
        ("gone", Box::new(|_| (999, window_tool())), 2),
        (
            "off the lot",
            Box::new(|w| {
                w.objects.get_mut(&104).unwrap().position[0] = -1;
                (104, window_tool())
            }),
            2,
        ),
        // Not in the door or window list.
        ("list 3", Box::new(|_| (104, window_tool())), 3),
        ("no list", Box::new(|_| (104, window_tool())), 0),
        // CanDelete refuses: not deletable (data word 43 without bit 8)
        // or not movable (without bit 2, `0x25`).
        (
            "undeletable",
            Box::new(|w| {
                for id in [104, 105] {
                    w.objects.get_mut(&id).unwrap().data[BUY_FLAGS] = 0x0002;
                }
                (104, window_tool())
            }),
            2,
        ),
        (
            "unmovable",
            Box::new(|w| {
                w.objects.get_mut(&105).unwrap().data[BUY_FLAGS] = 0x0008;
                (104, window_tool())
            }),
            2,
        ),
    ];
    for (name, edit, list) in refusals {
        let (mut world, program, catalog) = wall_object(list, WINDOW);
        let (id, held) = edit(&mut world);
        let before = world.hash();
        assert_eq!(
            sell(&program, &catalog, &mut world, id, held),
            None,
            "{name}"
        );
        assert_eq!(world.hash(), before, "{name}");
    }
}

/// The refund is the object's value as `0x43219a` reads it, halved when
/// data word 15 is set, and nothing when the class does not refund
/// (`+0x78` clear): the sale goes on with no payment.
#[test]
fn the_refund_follows_the_value_and_the_class() {
    let (mut world, program, catalog) = wall_object(2, WINDOW);
    world.objects.get_mut(&104).unwrap().data[HALVED] = 1;
    let funds = world.budget.funds;
    let sale = sell(&program, &catalog, &mut world, 104, window_tool()).unwrap();
    assert_eq!(sale.refund, 50, "ftol(62 * 0.8 + 0.5)");
    assert_eq!(world.budget.funds, funds + 50);

    let (mut world, program, catalog) = wall_object(2, WINDOW);
    let funds = world.budget.funds;
    let free = ToolClass {
        refunds: false,
        ..window_tool()
    };
    let sale = sell(&program, &catalog, &mut world, 104, free).unwrap();
    assert_eq!(sale.refund, 0);
    assert_eq!(sale.record.price, 0);
    assert_eq!(world.budget.funds, funds);
    assert!(standing(&world, 104).is_none());
}

/// The two-tile window of [`wall_object`] with one container slot (its
/// SLOT, named by definition word 20, so it keeps two slot records) and
/// object 201 in that slot.
fn occupied_window() -> (World, sims_vm::Program, sims_content::Catalog) {
    let (mut world, program, catalog) = wall_object_editing(2, WINDOW, |library| {
        library.definitions.get_mut(&2).unwrap()[SLOT_CHUNK] = 77;
        library.slots.insert(
            77,
            vec![sims_formats::execution::Slot {
                kind: 0,
                offset: [0.0; 3],
                standing: 0,
                sitting: 0,
                ground: 0,
                flags: 0,
                snap_target: -1,
                proximity: [0; 3],
                max_size: 100,
                unknown: 0,
                gradient: 0.0,
                height: 0,
                facing: -2,
                resolution: 16,
            }],
        );
        library.containers.insert(77, 1);
    });
    let at = world.objects[&104].position;
    place_slot_child_object(&mut world, 201, 104, [at[0] >> 4, at[1] >> 4], at[2]);
    world.objects.get_mut(&104).unwrap().slots[1].object = 201;
    (world, program, catalog)
}

/// Whether object 201 stands on the lot in slot 1 of window 104.
fn in_the_window(world: &World) -> bool {
    standing(world, 201).is_some()
        && world.objects[&201].data[2] == 104
        && world.objects[&201].data[14] == 1
        && world.objects[&104].slots[1].object == 201
}

/// A window holding an object in a slot fails `CanDelete` (`0x423135`),
/// so without the placement bypass it is not sold.
#[test]
fn an_occupied_window_is_not_sold_without_the_placement_bypass() {
    let (mut world, program, catalog) = occupied_window();
    assert!(in_the_window(&world));
    let interp = Interpreter::new(&program, &catalog, Stream::Global);
    assert!(!interp.can_delete(&world, 104).unwrap());
    let before = world.hash();
    assert_eq!(
        interp
            .sell_wall_object(&mut world, 104, window_tool(), ARCHITECTURE_BUDGET)
            .unwrap(),
        None
    );
    assert_eq!(world.hash(), before);
}

/// With the placement bypass on, `CanDelete` passes at once (`0x435440`,
/// `0x43544c`), occupied slots included. The sale's record keeps the
/// occupant (`0x48ba19` → `0x48bb79`), which goes off the lot in its slot
/// with the window (`UserPickup(0)`, `0x422ff5`); only the window's value
/// is refunded. (The Goths' lot has the sale's Undo and Redo:
/// `buy_history.rs`.)
#[test]
fn the_placement_bypass_sells_an_occupied_window_with_its_occupant() {
    let (mut world, program, catalog) = occupied_window();
    let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
    interp.move_objects = true;
    assert!(interp.can_delete(&world, 104).unwrap());
    let funds = world.budget.funds;
    let placed = world.objects[&104].position;
    let child_at = world.objects[&201].position;

    let sale = interp
        .sell_wall_object(&mut world, 104, window_tool(), ARCHITECTURE_BUDGET)
        .unwrap()
        .expect("the bypass sells the occupied window");
    assert_eq!(sale.refund, 100, "the window's value alone");
    assert_eq!(world.budget.funds, funds + 100);
    let before = sale.record.before.as_ref().unwrap();
    assert_eq!(before.object, 104);
    assert_eq!(before.position, placed);
    assert_eq!(before.children.len(), 1);
    assert_eq!(before.children[0].object, 201);
    // Container slot 0: the first slot after the object's own record.
    assert_eq!(before.children[0].container, Some((104, 0)));
    assert_eq!(before.children[0].position, child_at);
    for id in [104, 105, 201] {
        assert!(standing(&world, id).is_none(), "{id} is off the lot");
    }
    assert_eq!(world.objects[&201].data[2], 104, "still in the window");
    assert_eq!(world.objects[&104].slots[1].object, 201);
}

/// An Undo of that sale puts the window back even though its occupant
/// cannot go back (this synthetic object never fits the slot): the
/// record's own object first (`0x48bd45`), then the occupant's record on
/// its own, its refusal ignored (`0x48bd95..0x48bda8`). The refused
/// occupant is picked up again (`0x48c0ea`) and stays off the lot, and
/// the window's price is charged back. Redo sells the window again.
#[test]
fn a_refused_occupant_stays_off_the_lot_when_the_window_goes_back() {
    let (mut world, program, catalog) = occupied_window();
    let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
    interp.move_objects = true;
    let sale = interp
        .sell_wall_object(&mut world, 104, window_tool(), ARCHITECTURE_BUDGET)
        .unwrap()
        .unwrap();
    let funds = world.budget.funds;
    let mut record = sale.record;
    assert!(interp.buy_undo_purchase(&mut world, &mut record).unwrap());
    assert!(record.placed);
    for id in [104, 105] {
        assert!(standing(&world, id).is_some(), "{id} is back");
    }
    assert!(standing(&world, 201).is_none(), "the occupant stays off");
    assert_ne!(world.objects[&104].slots[1].object, 201);
    assert_eq!(world.budget.funds, funds - record.price);
    assert!(interp.buy_redo_purchase(&mut world, &mut record).unwrap());
    for id in [104, 105, 201] {
        assert!(standing(&world, id).is_none(), "{id} is off the lot");
    }
    assert_eq!(world.budget.funds, funds);
}

/// The record names the occupant by ID. An object at that ID with another
/// GUID is a deleted occupant's ID taken again: 1.91 names it through the
/// Undo object registry (`0x48c144`) and makes a deleted one again only
/// at its own ID (`0x48c09a`), so Undo and Redo leave that object alone,
/// and the window still goes back and is sold again. Dropping the history
/// deletes the window but not that object.
#[test]
fn an_occupant_id_taken_by_another_object_is_left_alone() {
    let (mut world, program, catalog) = occupied_window();
    let mut interp = Interpreter::new(&program, &catalog, Stream::Global);
    interp.move_objects = true;
    let sale = interp
        .sell_wall_object(&mut world, 104, window_tool(), ARCHITECTURE_BUDGET)
        .unwrap()
        .unwrap();
    let funds = world.budget.funds;
    let mut record = sale.record;
    assert_eq!(record.before.as_ref().unwrap().children[0].object, 201);
    // 201 is deleted out of the window's slot and another object takes
    // its ID.
    world.objects.get_mut(&104).unwrap().slots[1].object = 0;
    let other = world.objects.get_mut(&201).unwrap();
    other.guid ^= 1;
    other.data[2] = 0;
    other.data[14] = 0;
    let other = world.objects[&201].clone();
    assert!(interp.buy_undo_purchase(&mut world, &mut record).unwrap());
    for id in [104, 105] {
        assert!(standing(&world, id).is_some(), "{id} is back");
    }
    assert_eq!(world.objects[&201].position, other.position);
    assert_eq!(world.objects[&201].data, other.data);
    assert_eq!(world.budget.funds, funds - record.price);
    assert!(interp.buy_redo_purchase(&mut world, &mut record).unwrap());
    assert!(standing(&world, 104).is_none());
    assert_eq!(world.objects[&201].position, other.position);
    assert_eq!(world.budget.funds, funds);
    // Dropping the history deletes the sold window, not the object that
    // took the occupant's ID (`0x48c23a..0x48c258`).
    interp
        .buy_purge_detached(
            &mut world,
            std::slice::from_ref(&record),
            &Default::default(),
        )
        .unwrap();
    for id in [104, 105] {
        assert!(!world.objects.contains_key(&id), "{id} is deleted");
    }
    assert_eq!(world.objects[&201].data, other.data);
}

/// The Goths' lot, run 60 updates and its world changed by `edit`, in
/// Build Mode with window 74 picked up: the tool then holds a window
/// (`0x487ae6`, mode 4 with `+0x77`), its cursor on the lot over 74.
/// Window 72 stands on the wall at [26, 21]..[26, 22]. (No door or window
/// can be armed from the catalog yet: each is a group, whose cursor
/// constructor, `0x463050`, is not ported.)
fn goth_window_tool(edit: impl FnOnce(&mut World)) -> Option<(Lot, sims_vm::BuyCursor)> {
    let root = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    let saved = lot.save().unwrap();
    let mut world = saved.world().clone();
    edit(&mut world);
    lot.restore(saved.with_world(world)).unwrap();
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    let cursor = lot
        .buy_pick_up(74)
        .unwrap()
        .expect("window 74 is picked up");
    Some((lot, cursor))
}

/// A pick at object `id`'s tile on level 1 whose rectangles hold the
/// point only for `id`.
fn pick_at(lot: &Lot, id: u16) -> (sims_vm::PickPoint, impl Fn(u16) -> Option<[i32; 4]> + use<>) {
    let position = lot.world().objects[&id].position;
    let at = sims_vm::PickPoint {
        depth: None,
        ground: [position[0], position[1]],
        level: 1,
        rotation: 0,
        point: [0, 0],
    };
    (at, move |found: u16| {
        (found == id).then_some([-1, -1, 1, 1])
    })
}

fn on_the_lot(lot: &Lot, id: u16) -> bool {
    lot.world()
        .objects
        .get(&id)
        .is_some_and(|o| o.position[0] >= 0)
}

/// On the Goths' lot: the window pick finds window 72 and the door pick
/// does not (`0x4aa713` types 3 and 2). Control-click sells it for 80 %
/// of its value into the architecture category, takes the held cursor
/// off the lot first and keeps it in hand, and goes on Buy Mode's Undo
/// stack: Undo charges it back and puts the window on its wall, Redo
/// sells it again.
#[test]
fn control_click_on_the_goths_lot_sells_window_72_and_keeps_the_cursor() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|_| {}) else {
        return;
    };
    let window = lot.world().objects[&72].clone();
    assert_ne!(
        window.data[FLAGS] as u16 & 0x4000,
        0,
        "72 is a window to the pick"
    );
    let (at, rect) = pick_at(&lot, 72);
    let pick = |kind| lot.sprite_pick_for(kind, &at, &rect);
    assert_eq!(pick(sims_vm::PickFor::Window), Some(72));
    assert_eq!(pick(sims_vm::PickFor::Any), Some(72));
    assert_ne!(pick(sims_vm::PickFor::Door), Some(72));

    assert!(on_the_lot(&lot, cursor.cursor), "the cursor is on the lot");
    assert_eq!(
        lot.buy_wall_drag(&cursor).unwrap(),
        Some(sims_vm::PickFor::Window),
        "a window in hand runs the window drag"
    );
    let mut stale = cursor.clone();
    stale.cursor = stale.cursor.wrapping_add(1000);
    assert_eq!(lot.buy_wall_drag(&stale).unwrap(), None);
    let value = lot.resale_value(72).unwrap();
    let refund = SellRefund::Scaled.refund(value);
    assert!(value > 2 && refund < value, "value {value}");
    let funds = lot.world().budget.funds;
    let arch = arch_spend(lot.world());

    let sale = lot
        .buy_sell_wall_object(&mut cursor, &at, &rect)
        .unwrap()
        .expect("window 72 is sold");
    assert_eq!(sale.refund, refund);
    assert_eq!(sale.record.object, 72);
    assert_eq!(sale.record.price, refund);
    assert_eq!(sale.record.budget_category, ARCHITECTURE_BUDGET);
    assert!(!on_the_lot(&lot, 72));
    assert_eq!(lot.world().budget.funds, funds + refund);
    assert_eq!(arch_spend(lot.world()), arch - refund);
    // The cursor is still in hand, off the lot with what it holds until
    // it moves again.
    assert!(
        !on_the_lot(&lot, cursor.cursor),
        "the press hides the cursor"
    );
    assert!(!on_the_lot(&lot, 74));
    lot.buy_cancel(&cursor).unwrap();
    assert!(on_the_lot(&lot, 74), "cancelling puts 74 back");

    assert!(lot.undo().unwrap());
    assert!(on_the_lot(&lot, 72), "Undo puts window 72 back");
    assert_eq!(lot.world().objects[&72].position, window.position);
    assert_eq!(lot.world().budget.funds, funds);
    assert_eq!(arch_spend(lot.world()), arch);
    assert!(lot.redo().unwrap());
    assert!(!on_the_lot(&lot, 72));
    assert_eq!(lot.world().budget.funds, funds + refund);
}

/// A stale cursor sells nothing and changes nothing, and a press that
/// finds no door or window to sell still takes the held cursor off the
/// lot (`0x48655f..0x486576` comes first).
#[test]
fn a_control_click_that_sells_nothing_only_hides_the_cursor() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|_| {}) else {
        return;
    };
    let before = lot.world().hash();
    let mut stale = cursor.clone();
    stale.cursor = stale.cursor.wrapping_add(1000);
    let kept = stale.clone();
    let (at, rect) = pick_at(&lot, 72);
    assert_eq!(
        lot.buy_sell_wall_object(&mut stale, &at, &rect).unwrap(),
        None
    );
    assert_eq!(stale, kept);
    assert_eq!(lot.world().hash(), before);

    // Not a door or window: the cursor goes off the lot, nothing is sold.
    let funds = lot.world().budget.funds;
    let not_a_window = lot
        .world()
        .objects
        .values()
        .find(|o| {
            o.person.is_none()
                && o.position[0] >= 0
                && o.data.get(FLAGS).is_some_and(|f| *f as u16 & 0x4000 == 0)
                && o.id != cursor.cursor
        })
        .map(|o| o.id)
        .expect("an object the window pick does not find");
    let (at, rect) = pick_at(&lot, not_a_window);
    assert_eq!(
        lot.buy_sell_wall_object(&mut cursor, &at, &rect).unwrap(),
        None
    );
    assert!(!on_the_lot(&lot, cursor.cursor));
    assert!(on_the_lot(&lot, not_a_window));
    assert_eq!(lot.world().budget.funds, funds);
}

/// A fault while selling (window 72's group loops) leaves the
/// lot as it was, the cursor included: the press's hiding of the cursor
/// is not kept either.
#[test]
fn a_fault_while_selling_leaves_the_lot_and_the_cursor_as_they_were() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|world| {
        let next = world
            .next_parts
            .get(&72)
            .copied()
            .expect("72 leads a group");
        world.next_parts.insert(next, 72);
    }) else {
        return;
    };
    assert!(on_the_lot(&lot, cursor.cursor));
    let before = lot.world().hash();
    let held = cursor.clone();
    // The fault comes from the sale's walk of the group, after the press
    // took the cursor off the lot.
    let (at, rect) = pick_at(&lot, 72);
    let error = lot
        .buy_sell_wall_object(&mut cursor, &at, &rect)
        .unwrap_err();
    assert!(format!("{error:?}").contains("loop"), "{error:?}");
    assert_eq!(cursor, held);
    assert_eq!(lot.world().hash(), before);
    assert!(on_the_lot(&lot, cursor.cursor));
    assert!(on_the_lot(&lot, 72));
}

/// The press picks after it has taken the held cursor off the lot
/// (`0x48655f..0x486576`, then `0x4865a8`), so the window in hand is never
/// what it finds, even where its rectangle holds the point: a pick that
/// only the held window would answer finds nothing.
#[test]
fn the_press_never_finds_the_window_in_hand() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|_| {}) else {
        return;
    };
    let funds = lot.world().budget.funds;
    let (at, rect) = pick_at(&lot, 74);
    assert_eq!(
        lot.buy_sell_wall_object(&mut cursor, &at, &rect).unwrap(),
        None
    );
    assert!(lot.world().objects.contains_key(&74));
    assert!(!on_the_lot(&lot, 74), "hidden, still in hand");
    assert_eq!(lot.world().budget.funds, funds);
    lot.buy_cancel(&cursor).unwrap();
    assert!(on_the_lot(&lot, 74));
}

/// A sale clears the Redo stacks, purging what only they name, but not
/// the object in hand. Sell 72 with 74 in hand, cancel, Undo the sale (its
/// record goes to Redo), pick 72 up and sell 74 with it: the Redo record
/// still names 72, which the press has taken off the lot, and it stays.
#[test]
fn a_sale_keeps_the_window_in_hand_that_a_redo_record_names() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|_| {}) else {
        return;
    };
    let (at, rect) = pick_at(&lot, 72);
    lot.buy_sell_wall_object(&mut cursor, &at, &rect)
        .unwrap()
        .expect("window 72 is sold");
    lot.buy_cancel(&cursor).unwrap();
    assert!(lot.undo().unwrap());
    assert!(on_the_lot(&lot, 72));

    assert!(lot.can_redo(), "the sale waits on the Redo stack");
    let mut cursor = lot.buy_pick_up(72).unwrap().expect("72 is picked up");
    assert!(lot.can_redo(), "picking up keeps the Redo stack");
    let (at, rect) = pick_at(&lot, 74);
    lot.buy_sell_wall_object(&mut cursor, &at, &rect)
        .unwrap()
        .expect("window 74 is sold");
    assert!(!lot.redo().unwrap(), "the Redo stack is cleared");
    assert!(
        lot.world().objects.contains_key(&72),
        "the window in hand is kept"
    );
    assert!(lot.world().objects.contains_key(&cursor.cursor));
    lot.buy_cancel(&cursor).unwrap();
    assert!(on_the_lot(&lot, 72), "cancelling puts 72 back");
    assert!(lot.undo().unwrap());
    assert!(on_the_lot(&lot, 74), "Undo puts 74 back");
}

/// A co-op peer's pickup is only a preview, so the window it shows in
/// hand (74) stays placed in the shared world. The co-op pick takes 74's
/// group off a copy first, as the press hides the cursor: a pick only 74
/// would answer finds nothing of its group, the pick at window 72 finds
/// 72, a held object the drag does not run for picks nothing, and the lot
/// does not change.
#[test]
fn the_coop_pick_never_finds_the_previewed_window() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let house_path = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house_path, &[3], Frames::default()).expect("load Goth house");
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Build).unwrap();
    let before = lot.world().hash();
    let lead_of = |lot: &Lot, id: u16| {
        lot.world().objects[&id]
            .multipart
            .as_ref()
            .and_then(|m| u16::try_from(m.parent).ok())
            .filter(|&p| p != 0)
            .unwrap_or(id)
    };
    let (at, rect) = pick_at(&lot, 74);
    assert_eq!(
        lot.sprite_pick_for(sims_vm::PickFor::Window, &at, &rect),
        Some(74),
        "unhidden, the window pick finds 74 itself"
    );
    let found = lot.coop_wall_sale_pick(74, &at, &rect).unwrap();
    assert!(
        found.is_none_or(|id| lead_of(&lot, id) != lead_of(&lot, 74)),
        "{found:?} is of 74's group"
    );
    let (at, rect) = pick_at(&lot, 72);
    assert_eq!(lot.coop_wall_sale_pick(74, &at, &rect).unwrap(), Some(72));
    let not_a_wall_object = lot
        .world()
        .objects
        .values()
        .find(|o| {
            o.person.is_none()
                && o.position[0] >= 0
                && o.data.get(FLAGS).is_some_and(|f| *f as u16 & 0xc000 == 0)
        })
        .map(|o| o.id)
        .expect("an object that is no door or window");
    assert_eq!(
        lot.coop_wall_sale_pick(not_a_wall_object, &at, &rect)
            .unwrap(),
        None
    );
    assert_eq!(lot.world().hash(), before);
}

/// A fault after the refund is paid leaves the lot as it was: window 72's
/// first slot names an object that is gone, which the occupied-slot check
/// does not count but `USER_PICKUP`'s walk of the slots reaches
/// (`Interpreter::run_user_pickup`), after `spend`. On a bare copy the
/// fault leaves the refund paid; through the press, the funds, the
/// architecture spend, both history stacks and the cursor stay as they
/// were.
#[test]
fn a_fault_after_the_refund_leaves_the_funds_and_the_history_as_they_were() {
    let Some((mut lot, mut cursor)) = goth_window_tool(|world| {
        let slots = &mut world.objects.get_mut(&72).unwrap().slots;
        while slots.len() < 2 {
            slots.push(sims_formats::saved_objects::Slot {
                unknown: 0,
                object: 0,
            });
        }
        slots[1].object = i16::MAX;
        assert!(!world.objects.contains_key(&(i16::MAX as u16)));
    }) else {
        return;
    };
    let funds = lot.world().budget.funds;
    let spent = arch_spend(lot.world());

    // On a bare copy, the fault comes after the refund.
    let mut copy = lot.world().clone();
    let error = Interpreter::new(lot.program(), lot.catalog(), Stream::Global)
        .sell_wall_object(&mut copy, 72, window_tool(), cursor.budget_category)
        .unwrap_err();
    assert!(format!("{error:?}").contains("missing object"), "{error:?}");
    assert_ne!(copy.budget.funds, funds, "the refund was paid first");

    let (can_undo, can_redo) = (lot.can_undo(), lot.can_redo());
    let before = lot.world().hash();
    let held = cursor.clone();
    let (at, rect) = pick_at(&lot, 72);
    lot.buy_sell_wall_object(&mut cursor, &at, &rect)
        .unwrap_err();
    assert_eq!(lot.world().budget.funds, funds);
    assert_eq!(arch_spend(lot.world()), spent);
    assert_eq!((lot.can_undo(), lot.can_redo()), (can_undo, can_redo));
    assert_eq!(cursor, held);
    assert_eq!(lot.world().hash(), before);
    assert!(on_the_lot(&lot, 72) && on_the_lot(&lot, cursor.cursor));
}
