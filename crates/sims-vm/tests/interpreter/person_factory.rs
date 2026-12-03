//! The person factory (the person path of 0x440b2d): a script makes a new
//! person with Create New Object Instance mode 8, or the factory is asked
//! for one directly.

use crate::support::*;
use sims_content::{Profile, Skeleton};
use sims_core::CrtRng;
use sims_formats::tuning::{Constant, Constants};
use sims_sim::neighbors::Neighbor;
use sims_vm::Interpreter;

const ADULT: u32 = 0x6001;
const DOG: u32 = 0x6002;
const MAIN: u16 = 4097;

/// A lot with the lamp and the Sim (IDs 1 and 2), and two person types
/// [`equip`]ped with records whose words are all `record_word`: an adult
/// and a dog. Each one's Main sets its first argument to 100 and sleeps
/// on it.
fn lot(record_word: i16) -> Fixture {
    lot_with_init(record_word, 0).0
}

/// [`lot`], with the adult's Init callback naming tree `init`. Gives the
/// adult's file too.
fn lot_with_init(record_word: i16, init: u16) -> (Fixture, usize) {
    let mut fx = Fixture::new();
    let file = fx.add_type(ADULT, 2, init, MAIN);
    fx.words(file)[word::PRICE] = 250;
    fx.add(
        file,
        MAIN,
        tree(vec![
            assign(scope::PARAMETERS, 0, scope::LITERAL, 100, 1),
            ins(0, 0, 0, [0; 8]),
        ]),
    );
    let dog = fx.add_type(DOG, 2, 0, MAIN);
    fx.add(
        dog,
        MAIN,
        tree(vec![
            assign(scope::PARAMETERS, 0, scope::LITERAL, 100, 1),
            ins(0, 0, 0, [0; 8]),
        ]),
    );
    equip(&mut fx, ADULT, "adult", record_word);
    equip(&mut fx, DOG, "Dog", record_word);
    fx.world.crt_rng = CrtRng::from_state(77);
    (fx, file)
}

/// Gives a fixture what making a person of type `guid` needs beyond its
/// definition: a place in the lot's type table, a neighborhood record of
/// revision 7 whose words are all `record_word`, a skeleton named `name`,
/// an empty profile, and the global file's motive tuning.
pub fn equip(fx: &mut Fixture, guid: u32, name: &str, record_word: i16) {
    let next = fx.world.types.keys().max().copied().unwrap_or(0) + 1;
    fx.world.types.insert(next, guid);
    let id = 40 + fx.world.neighbors.slots.len() as i16;
    fx.world.neighbors.slots.push(Some(Neighbor {
        id,
        guid,
        revision: 7,
        data: vec![record_word; 256],
        relationships: Vec::new(),
        friends: 0,
        stale: false,
    }));
    fx.program.people.skeletons.insert(
        guid,
        Skeleton {
            name: name.into(),
            file: format!("{name}.bcf"),
            place: 0,
            scales: vec![vec![1]],
            bones: Vec::new(),
        },
    );
    fx.program.people.profiles.insert(guid, Profile::default());
    fx.program.people.portrait_head.insert(guid, true);
    let global = fx.program.libraries.get_mut(&GLOBAL).unwrap();
    for id in [1, 5, 6] {
        global.tuning.insert(
            id,
            Constants {
                version: 0,
                entries: Vec::<Constant>::new(),
            },
        );
    }
    for id in [502, 504] {
        global
            .strings
            .insert(id, vec!["(-100;1)(100;1)".to_owned(); 7]);
    }
}

#[test]
fn a_walk_of_the_person_vector_while_a_person_is_made_sees_the_new_person() {
    // 0x440e05 calls RegisterObject (0x4434cd -> 0x4436b8..0x4436d9) before
    // Init (0x440e22), so Init walking the person vector (Set To Next mode 1)
    // already sees the new person appended at the end.
    const INIT: u16 = 4098;
    let (mut fx, file) = lot_with_init(11, INIT);
    fx.add(
        file,
        INIT,
        tree(vec![
            // Step from 0 -> SIM (2), then from SIM (2) -> new person (3),
            // and record it in my data word 20.
            ins(31, 1, RETURN_FALSE, [0, 0, 0, 0, 0x81, scope::TEMPS, 0, 0]),
            ins(31, 2, RETURN_FALSE, [0, 0, 0, 0, 0x81, scope::TEMPS, 0, 0]),
            assign(scope::MY_DATA, 20, scope::TEMPS, 0, RETURN_TRUE),
        ]),
    );
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(fx.world.objects[&id].data[20], id as i16);
    assert_eq!(fx.world.people.last(), Some(&id));
}

mod word {
    /// The definition word that holds the price.
    pub const PRICE: usize = 18;
}

fn create(fx: &mut Fixture, guid: u32) -> Result<u16, sims_vm::Fault> {
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.create_person(&mut fx.world, guid)
}

#[test]
fn a_new_person_gets_the_lowest_unused_id_and_runs_its_init_and_first_update() {
    let mut fx = lot(11);
    let start = fx.world.crt_rng;
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(id, 3);
    // Registered at the head of the list, and at the end of the person
    // vector.
    assert_eq!(fx.world.order[0], 3);
    assert_eq!(fx.world.people.last(), Some(&3));
    assert_eq!(fx.world.people.iter().filter(|&&p| p == 3).count(), 1);
    let object = &fx.world.objects[&3];
    assert_eq!(object.guid, ADULT);
    // Made off the lot (0x433e50 at 0x431b73).
    assert_eq!(object.position, [-16, -16, 1]);
    // The price, and the scheduler's ready flag.
    assert_eq!(object.data[41], 250);
    // Its thread is Main, which sleeps.
    assert_eq!(
        object
            .stack
            .iter()
            .map(|f| (f.tree, f.node))
            .collect::<Vec<_>>(),
        [(MAIN, 1)]
    );
    let person = object.person.as_ref().unwrap();
    // The record's ID; on a lot that is not residential, a visitor.
    assert_eq!(person.data[31], 40);
    assert_eq!(person.data[32], 1);
    // The record's interests, 11, were copied when the person was
    // attached to it after its Init.
    assert_eq!(person.data[46..54], [11; 8]);
    assert_ne!(fx.world.crt_rng, start);
    assert!(fx.world.skeleton_files.contains("adult.bcf"));
    assert!(fx.world.animators.contains_key(&3));
    let drawn = fx.world.crt_rng;
    // With interests of 10 or less in the record they stay low, and
    // default interests and personality are drawn: the stream goes
    // further.
    let mut fx = lot(10);
    create(&mut fx, ADULT).unwrap();
    assert_ne!(fx.world.crt_rng, drawn);
    let mut stream = drawn;
    let further = (0..1000).any(|_| {
        stream.next_u15();
        stream == fx.world.crt_rng
    });
    assert!(further);
}

/// The base constructor makes record 0 and one record for each container
/// entry of the definition's SLOT, then the person's constructor its five
/// (0x431aaf, 0x46e2d1, 0x45962b): with two container entries, record 2
/// is the second entry's, which the head-slot flag reads
/// (`Interpreter::head_slot_flag`, the selection tests). The port's
/// records carry no kind, so only the count is checked; the order is the
/// readers' (record 2 is slot 1 whatever made it).
#[test]
fn a_person_gets_a_record_for_each_container_entry_and_five_of_its_own() {
    for (containers, records) in [(0, 6), (1, 7), (2, 8)] {
        let (mut fx, file) = lot_with_init(11, 0);
        fx.words(file)[20] = 5;
        let library = fx.program.libraries.get_mut(&file).unwrap();
        library.containers.insert(5, containers);
        let id = create(&mut fx, ADULT).unwrap();
        assert_eq!(fx.world.objects[&id].slots.len(), records, "{containers}");
    }
}

#[test]
fn a_pet_is_made_when_unleashed_or_makin_magic_is_installed() {
    // 0x440d8b: with bit 0x20 (Unleashed) or 0x80 (Makin' Magic) of the
    // application's word +0x66 set, a person whose skeleton is "dog" (any
    // case) is made like any other.
    for expansions in [0x20, 0x80, 0xa0, 0xffff] {
        let mut fx = lot(11);
        fx.program.expansions = expansions;
        assert_eq!(create(&mut fx, DOG), Ok(3), "mask {expansions:#x}");
        assert_eq!(fx.world.objects[&3].guid, DOG);
    }
}

#[test]
fn what_the_person_factory_does_not_port_fails_loudly() {
    // A pet the installed-expansions mask does not allow: the factory
    // makes no person (0x440dd5), and what its caller does then is not
    // ported. Bits other than 0x20 and 0x80 do not allow one.
    for expansions in [0, 0x5f] {
        let mut fx = lot(11);
        fx.program.expansions = expansions;
        let fault = create(&mut fx, DOG).unwrap_err();
        assert!(fault.to_string().contains("0x440dd5"), "{fault}");
        assert_eq!(fx.world.objects.len(), 2);
    }
    // No skeleton.
    let mut fx = lot(11);
    fx.program.people.skeletons.remove(&ADULT);
    let fault = create(&mut fx, ADULT).unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Unsupported(m) if m.contains("skeleton"))
    );
    // No neighborhood record: the original makes one.
    let mut fx = lot(11);
    fx.world.neighbors.slots[0] = None;
    assert!(create(&mut fx, ADULT).is_err());
    // No profile.
    let mut fx = lot(11);
    fx.program.people.profiles.remove(&ADULT);
    let fault = create(&mut fx, ADULT).unwrap_err();
    assert!(fault.to_string().contains("profile"), "{fault}");
}

/// Person word 32 (+0x5cc): 0 for a member of the household, 1 for a
/// visitor, 2 kept.
const VISITOR: usize = 32;

fn visitor_word(fx: &Fixture, id: u16) -> i16 {
    fx.world.objects[&id].person.as_ref().unwrap().data[VISITOR]
}

fn set_visitor_word(fx: &mut Fixture, id: u16, value: i16) {
    fx.world
        .objects
        .get_mut(&id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[VISITOR] = value;
}

#[test]
fn a_new_person_works_out_again_who_is_a_visitor() {
    // The factory's signal 0xe2 (0x440ed7) has the lot run the visitor
    // pass (0x42a2b4, from 0x4163f7) over every person, the new one too.
    // The fixture's family (global 9, 109) has the Sim's type as its one
    // member. On a residential lot a member gets 0, and anyone else keeps
    // a word other than 0 and gets 1 for a 0.
    let residential = |fx: &mut Fixture| {
        let lot = fx.world.globals[10];
        fx.program.zoning.insert(lot, 1);
    };
    let mut fx = lot(11);
    residential(&mut fx);
    set_visitor_word(&mut fx, SIM, 2);
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(visitor_word(&fx, SIM), 0);
    assert_eq!(visitor_word(&fx, id), 1);
    // A second person leaves the first a visitor; a 2 that is no member's
    // stays.
    set_visitor_word(&mut fx, id, 2);
    let other = create(&mut fx, ADULT).unwrap();
    assert_eq!(visitor_word(&fx, id), 2);
    assert_eq!(visitor_word(&fx, other), 1);
    // Made as a member, the new person lives here.
    let mut fx = lot(11);
    residential(&mut fx);
    fx.world.families[0].members.push(ADULT);
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(visitor_word(&fx, id), 0);
    // Global 10 at 0 is a residential lot (0x42b9e3 gives 1).
    let mut fx = lot(11);
    fx.world.globals[10] = 0;
    fx.world.families[0].members.push(ADULT);
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(visitor_word(&fx, id), 0);
    // On a lot not zoned residential every 0 becomes 1, a member's too.
    let mut fx = lot(11);
    fx.world.families[0].members.push(ADULT);
    let id = create(&mut fx, ADULT).unwrap();
    assert_eq!(visitor_word(&fx, SIM), 1);
    assert_eq!(visitor_word(&fx, id), 1);
}

#[test]
fn the_visitor_pass_without_a_known_family_fails_loudly() {
    // With global 9 at 0 the World does not say which family the game
    // holds (game +0x10).
    let mut fx = lot(11);
    fx.world.globals[9] = 0;
    let fault = create(&mut fx, ADULT).unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Unsupported(m) if m.contains("0x42a2b4")),
        "{fault}"
    );
    // A global 9 that names no family.
    let mut fx = lot(11);
    fx.world.families.clear();
    let fault = create(&mut fx, ADULT).unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Invalid(_)),
        "{fault}"
    );
}

#[test]
fn the_construction_reset_takes_lot_0_as_residential() {
    // Step 8 of the construction reset (0x4599f8, 0x459a0b) asks 0x40745f,
    // for which lot 0 has zoning 1 (0x42b9e3). An Init that leaves person
    // word 32 at 3 keeps it on lot 0, and the visitor pass keeps a word
    // other than 0 for someone not of the family.
    const INIT: u16 = 4098;
    let made = |lot: i16| {
        let (mut fx, file) = lot_with_init(11, INIT);
        fx.add(
            file,
            INIT,
            tree(vec![assign(
                18,
                VISITOR as i16,
                scope::LITERAL,
                3,
                RETURN_TRUE,
            )]),
        );
        fx.world.globals[10] = lot;
        let id = create(&mut fx, ADULT).unwrap();
        visitor_word(&fx, id)
    };
    assert_eq!(made(0), 3);
    // On a lot not zoned residential, the reset makes it 1.
    assert_eq!(made(110), 1);
}
