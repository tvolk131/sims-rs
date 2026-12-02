//! The character names a Make New Character writes while UI Effect sets
//! up a portrait (`Interpreter::character_names`): they are part of the
//! cells a run keeps or drops, whether the factory, the search or a
//! tile's put writes them.

use super::puts_and_faults::placed_callback;
use super::*;
use std::cell::RefCell;

/// A person type Make New Character copies.
const TEMPLATE_PERSON: u32 = 0x7fd9_6b54;

/// An object type with a function 5 (may overlap, 0x4337f6), tree 4300.
const OBSTACLE: u32 = 0x7777;

/// Lets a Make New Character in `fx` make a person: a template person
/// type with a neighbor record, a skin tone and a wardrobe.
fn can_make_characters(fx: &mut Fixture) {
    fx.add_type(TEMPLATE_PERSON, 2, 0, 0);
    fx.world.neighbors.make_record(TEMPLATE_PERSON).unwrap();
    fx.program.people.profiles.insert(
        TEMPLATE_PERSON,
        sims_content::Profile {
            tones: vec!["lgt".to_owned()],
            ..sims_content::Profile::default()
        },
    );
    fx.program.wardrobe = Some(Wardrobe {
        suits: ["b002fafit_01", "c002fa"].map(str::to_owned).into(),
        textures: ["b002fafitlgt.bmp", "c002falgt.bmp"]
            .map(str::to_owned)
            .into(),
        errors: BTreeMap::new(),
    });
}

/// Nodes `first..` set locals 0 to 2 (skin 0, age 30, female) and make a
/// new character, then go to `then`.
fn make(first: u8, then: u8) -> Vec<sims_formats::behavior::Instruction> {
    vec![
        assign(scope::LOCALS, 0, scope::LITERAL, 0, first + 1),
        assign(scope::LOCALS, 1, scope::LITERAL, 30, first + 2),
        assign(scope::LOCALS, 2, scope::LITERAL, 1, first + 3),
        ins(19, then, then, [0, 1, 2, 0, 0, 0, 0, 0]),
    ]
}

/// [`visitors`]' lot ([`indoors_and_out`](crate::portrait::indoors_and_out))
/// whose off-lot person is of kind 2, which marks no room, and that can
/// make characters: the lot, the widget's file and the neighbor record.
fn lot() -> (Fixture, usize, i16) {
    let (mut fx, file, record) = visitors();
    crate::portrait::indoors_and_out(&mut fx);
    fx.world.neighbors.slots[record as usize - 1]
        .as_mut()
        .unwrap()
        .data[65] = 2;
    can_make_characters(&mut fx);
    (fx, file, record)
}

/// Runs a UI Effect showing `record`'s portrait from the view centre
/// `centre`, with "Bella" as the text a new character is named from; what
/// it returns and the names it left.
fn show(
    fx: &mut Fixture,
    record: i16,
    centre: Option<[i8; 2]>,
) -> (Result<bool, sims_vm::Fault>, BTreeMap<u32, String>) {
    let [lo, hi] = record.to_le_bytes();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            UI_EFFECT,
            RETURN_TRUE,
            RETURN_FALSE,
            [1, scope::LITERAL, lo, hi, 1, 0, 0, 0],
        )]),
    );
    let dialog_text = RefCell::new("Bella".to_owned());
    let names = RefCell::new(BTreeMap::new());
    let mut interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.dialog_text = Some(&dialog_text);
    interpreter.character_names = Some(&names);
    interpreter.view_centre = centre;
    let result = interpreter.run_tree(&mut fx.world, LAMP, 4096, 0, &[], 1000);
    (result, names.into_inner())
}

/// Each tile's run of the temporary person's put keeps its own copy of
/// the character names a Make New Character in a callback writes
/// (`Interpreter::character_names`). A run every tile agrees with keeps its
/// name. A run that is tried and dropped, because the tiles differ and
/// the call fails loudly (0x4e96dd), leaves no name behind.
#[test]
fn ui_effect_keeps_only_the_kept_runs_character_names() {
    let room_1 = expr(scope::MY_DATA, 29, op::EQUAL, scope::LITERAL, 1);
    let mut room_1_only = vec![ins(2, 1, RETURN_TRUE, room_1)];
    room_1_only.extend(make(1, RETURN_TRUE));
    for (name, nodes, kept) in [
        ("every tile", make(0, RETURN_TRUE), true),
        ("room 1 only", room_1_only, false),
    ] {
        let (mut fx, file, record) = lot();
        placed_callback(&mut fx, file, nodes);
        let (result, names) = show(&mut fx, record, None);
        if kept {
            assert_eq!(result, Ok(true), "{name}");
            assert_eq!(names.len(), 1, "{name}: {names:?}");
            assert!(names.values().all(|n| n == "Bella"), "{name}: {names:?}");
            assert_eq!(fx.world.characters.made.len(), 1, "{name}");
        } else {
            let fault = result.expect_err(name).to_string();
            assert!(fault.contains("0x4e96dd"), "{name}: {fault}");
            assert!(names.is_empty(), "{name}: {names:?}");
        }
    }
}

/// The factory (0x440b2d) runs the temporary person's Init (the widget's
/// tree 4096, which [`placeable`](crate::find_location::placeable) gives
/// it) on the same
/// cells as the put that follows it. A name its Init makes is kept with a
/// put that is kept, and leaves with a put whose fault is passed on
/// (0x4e9652): before, the factory wrote the caller's names directly, and
/// the name stayed although the lot did not.
#[test]
fn a_name_the_factory_makes_leaves_with_a_put_that_faults() {
    for (name, placed, kept) in [
        (
            "put kept",
            vec![ins(2, RETURN_TRUE, RETURN_TRUE, [0; 8])],
            true,
        ),
        ("put faults", vec![ins(2, ERROR, ERROR, [0; 8])], false),
    ] {
        let (mut fx, file, record) = lot();
        let mut init = vec![
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
            assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
        ];
        init.extend(make(2, RETURN_TRUE));
        fx.add(file, 4096, tree(init));
        placed_callback(&mut fx, file, placed);
        let made = fx.world.characters.made.len();
        let (result, names) = show(&mut fx, record, None);
        if kept {
            assert_eq!(result, Ok(true), "{name}");
            assert!(!names.is_empty(), "{name}: {names:?}");
            assert!(names.values().all(|n| n == "Bella"), "{name}: {names:?}");
            assert!(fx.world.characters.made.len() > made, "{name}");
        } else {
            let fault = result.expect_err(name).to_string();
            assert!(fault.contains("0x4e9652"), "{name}: {fault}");
            assert!(names.is_empty(), "{name}: {names:?}");
            assert_eq!(fx.world.characters.made.len(), made, "{name}");
        }
    }
}

/// An [`OBSTACLE`] at 3,3 on `fx`'s lot whose function 5 (asked by the
/// search's place test beside it, 0x433a1a) runs `nodes`.
fn obstacle(fx: &mut Fixture, nodes: Vec<sims_formats::behavior::Instruction>) -> u16 {
    let file = fx.add_type(OBSTACLE, 4, 4096, 4097);
    fx.add(
        file,
        4096,
        tree(vec![
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
            assign(scope::MY_DATA, 42, scope::LITERAL, 2, RETURN_TRUE),
        ]),
    );
    fx.add(file, 4097, sleeper());
    crate::visits::function(fx, file, 5, 4300);
    fx.add(file, 4300, tree(nodes));
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, OBSTACLE).unwrap();
    let cell = (3 * 64 + 3) * 2;
    let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
    grid[cell..cell + 2].copy_from_slice(&id.to_le_bytes());
    let position = [3 * 16 + 8, 3 * 16 + 8, 1];
    let room = fx.world.room_at(position).unwrap();
    let object = fx.world.objects.get_mut(&id).unwrap();
    object.position = position;
    object.data[29] = room;
    id
}

/// With a view centre given, the search for the temporary person's tile
/// runs once from it (0x4e96dd, 0x4347f0) and asks the callbacks it meets
/// as the original does, on the setup's cells. A name a callback makes is
/// kept when the setup is, and leaves when the callback then faults and
/// the fault is passed on: before, the search wrote the caller's names
/// directly.
#[test]
fn a_name_the_view_centre_search_makes_leaves_with_its_fault() {
    for (name, then, kept) in [
        ("returns false", RETURN_FALSE, true),
        ("faults", ERROR, false),
    ] {
        let (mut fx, _, record) = lot();
        let id = obstacle(&mut fx, make(0, then));
        let made = fx.world.characters.made.len();
        let (result, names) = show(&mut fx, record, Some([3, 4]));
        if kept {
            assert_eq!(result, Ok(true), "{name}");
            assert!(!names.is_empty(), "{name}: {names:?}");
            assert!(names.values().all(|n| n == "Bella"), "{name}: {names:?}");
            assert!(fx.world.characters.made.len() > made, "{name}");
        } else {
            let fault = result.expect_err(name).to_string();
            assert!(
                fault.contains(&format!("object {id}, tree 0x10cc")),
                "{name}: {fault}"
            );
            assert!(fault.contains("0x4e9652"), "{name}: {fault}");
            assert!(names.is_empty(), "{name}: {names:?}");
            assert_eq!(fx.world.characters.made.len(), made, "{name}");
        }
    }
}
