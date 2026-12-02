//! Generic Sims Call routines 24 (0x44ff6e), 29 (0x4501bd), 30
//! (0x450528) and 31 (0x4503f2), the outfit editor, against a synthetic
//! wardrobe: made-up suit and texture names only.

use crate::support::*;
use std::collections::BTreeMap;

const BODY_0: &str = "b100mafit_x,BODY=b100mafitlgt_one";
const BODY_1: &str = "b100mafit_x,BODY=b100mafitlgt_two";
const HEAD: &str = "c100ma_x,HEAD-HEAD=c100malgt_face";
const FORMAL_0: &str = "f100mafit_x,BODY=f100mafitlgt_one";
const FORMAL_1: &str = "f100mafit_x,BODY=f100mafitlgt_two";
const SWIM: &str = "s100mafit_x,BODY=s100mafitlgt_one";
const PAJAMAS: &str = "l100mafit_x,BODY=l100mafitlgt_one";
const WINTER: &str = "w100mafit_x,BODY=w100mafitlgt_one";
const FASHION: &str = "h100mafit_x,BODY=h100mafitlgt_one";

/// The Sim as an adult man of light skin wearing the first body and the
/// second formal outfit, with one suit of every other category, so the
/// commit's check (0x40a588) keeps every row.
fn dressed_sim() -> Fixture {
    let mut fx = Fixture::new();
    for suit in [
        "b100mafit_x",
        "c100ma_x",
        "f100mafit_x",
        "s100mafit_x",
        "l100mafit_x",
        "w100mafit_x",
        "h100mafit_x",
    ] {
        fx.program.people.eager_suits.insert(suit.into());
    }
    fx.program.people.textures = [
        "b100mafitlgt_one",
        "b100mafitlgt_two",
        "c100malgt_face",
        "f100mafitlgt_one",
        "f100mafitlgt_two",
        "s100mafitlgt_one",
        "l100mafitlgt_one",
        "w100mafitlgt_one",
        "h100mafitlgt_one",
    ]
    .map(String::from)
    .to_vec();
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some(BODY_0.into()),
            head: Some(HEAD.into()),
            gender: Some("male".into()),
            age: Some("30".into()),
            skin: Some("lgt".into()),
            suit_rows: BTreeMap::from([
                (30, FORMAL_1.into()),
                (31, SWIM.into()),
                (32, PAJAMAS.into()),
                (33, WINTER.into()),
                (34, FASHION.into()),
            ]),
            ..Default::default()
        },
    );
    fx
}

/// Runs routine 24 as `me` with temps 0 and 1 at `category` and `index`.
fn generic_24(
    fx: &mut Fixture,
    me: u16,
    category: i16,
    index: i16,
) -> Result<bool, sims_vm::Fault> {
    generic(fx, 24, me, 0, category, index)
}

/// Runs `routine` as `me`, with `stack` as the stack object and `me`'s
/// temps 0 and 1 at `category` and `index`.
fn generic(
    fx: &mut Fixture,
    routine: u8,
    me: u16,
    stack: i16,
    category: i16,
    index: i16,
) -> Result<bool, sims_vm::Fault> {
    let file = if me == SIM { SIM_FILE } else { LAMP_FILE };
    let object = fx.world.objects.get_mut(&me).unwrap();
    (object.temps[0], object.temps[1]) = (category, index);
    fx.add(
        file,
        4096,
        tree(vec![ins(
            1,
            RETURN_TRUE,
            RETURN_FALSE,
            [routine, 0, 0, 0, 0, 0, 0, 0],
        )]),
    );
    fx.run_with(me, 4096, stack, &[], 10)
}

/// Runs `routine` as the lamp on the Sim.
fn on_sim(
    fx: &mut Fixture,
    routine: u8,
    category: i16,
    index: i16,
) -> Result<bool, sims_vm::Fault> {
    generic(fx, routine, LAMP, SIM as i16, category, index)
}

fn row(fx: &Fixture, idx: usize) -> Option<&str> {
    fx.world
        .made_outfits
        .get(&SIM_GUID)
        .and_then(|rows| rows.get(&idx))
        .map(String::as_str)
}

#[test]
fn generic_call_24_puts_on_a_body_and_answers_the_one_worn() {
    // Category 0 writes slot 2, row 1 (0x40d10b), and temp 1 becomes the
    // body worn before (0x40d0a4).
    let mut fx = dressed_sim();
    assert_eq!(generic_24(&mut fx, SIM, 0, 1), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_1));
    assert_eq!(fx.sim().temps[..2], [0, 0]);
    // Back again: the kept index is now 1.
    assert_eq!(generic_24(&mut fx, SIM, 0, 0), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_0));
    assert_eq!(fx.sim().temps[..2], [0, 1]);
}

#[test]
fn generic_call_24_changes_a_clothing_category() {
    // Category 1 is formal wear, slot 0x1f (row 30, 0x40d599).
    let mut fx = dressed_sim();
    assert_eq!(generic_24(&mut fx, SIM, 1, 0), Ok(true));
    assert_eq!(row(&fx, 30), Some(FORMAL_0));
    assert_eq!(fx.sim().temps[..2], [1, 1]);
    // The other rows pass the commit's check, so they stay the profile's.
    for idx in [1, 2, 31, 32, 33, 34] {
        assert_eq!(row(&fx, idx), None, "row {idx}");
    }
}

#[test]
fn generic_call_24_writes_nothing_for_a_negative_or_unlisted_index() {
    // A negative temp 1 skips the category (0x44ffd0), an index past the
    // list's end fails its count (0x44fff2 and kin), and so does a
    // category past 5. Temp 1 is then left as it was (natively it gets
    // the low word of a pointer).
    for (category, index) in [(0, -1), (0, 2), (1, 2), (6, 0), (-1, 0)] {
        let mut fx = dressed_sim();
        assert_eq!(generic_24(&mut fx, SIM, category, index), Ok(true));
        assert_eq!(row(&fx, 1), None, "category {category} index {index}");
        assert_eq!(row(&fx, 30), None, "category {category} index {index}");
        assert_eq!(fx.sim().temps[..2], [category, index]);
    }
}

#[test]
fn generic_call_24_replaces_a_body_its_list_does_not_hold() {
    // The commit (0x40ab7f): a body row in no place of the list becomes
    // the first body (0x40ac34) once nothing is written.
    let mut fx = dressed_sim();
    fx.program.people.profiles.get_mut(&SIM_GUID).unwrap().body =
        Some("b100mafit_x,BODY=b100mafitlgt_gone".into());
    assert_eq!(generic_24(&mut fx, SIM, 0, -1), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_0));
}

#[test]
fn generic_call_24_needs_a_person() {
    let mut fx = dressed_sim();
    assert_eq!(trap(generic_24(&mut fx, LAMP, 0, 1)).code(), Some(0x1c));
    assert!(fx.world.made_outfits.is_empty());
}

#[test]
fn generic_call_24_dresses_a_pet_from_its_species_list() {
    // A dog (gender code 2) takes bodies `b???dog` with no skin tone
    // (0x408bf5 → 0x6e488c); the commit writes NONE into rows 2 and 30
    // to 34 (0x40a5d5).
    let mut fx = Fixture::new();
    fx.program.people.eager_suits.insert("b100dog_x".into());
    fx.program.people.textures = ["b100dog_one", "b100dog_two"].map(String::from).to_vec();
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some("b100dog_x,BODY=b100dog_one".into()),
            gender: Some("dogmale".into()),
            age: Some("5".into()),
            ..Default::default()
        },
    );
    assert_eq!(generic_24(&mut fx, SIM, 0, 1), Ok(true));
    assert_eq!(row(&fx, 1), Some("b100dog_x,BODY=b100dog_two"));
    for idx in [2, 30, 31, 32, 33, 34] {
        assert_eq!(row(&fx, idx), Some("NONE"), "row {idx}");
    }
    assert_eq!(fx.sim().temps[..2], [0, 0]);
}

const PET_FORMAL_0: &str = "f100adog_x,BODY=f100adoglgt_one";
const PET_FORMAL_1: &str = "f100adog_x,BODY=f100adoglgt_two";

/// The Sim as an adult dog of light skin (as the install's pets are),
/// with a wardrobe holding clothing for a sexless adult (`f100a…`,
/// `s100a…`) and a man's formal suit.
fn dressed_dog() -> Fixture {
    let mut fx = Fixture::new();
    for suit in ["b100dog_x", "f100adog_x", "s100adog_x", "f100mafit_x"] {
        fx.program.people.eager_suits.insert(suit.into());
    }
    fx.program.people.textures = [
        "b100dog_one",
        "f100adoglgt_one",
        "f100adoglgt_two",
        "f100adogdrk_one",
        "s100adoglgt_one",
        "f100mafitlgt_one",
    ]
    .map(String::from)
    .to_vec();
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some("b100dog_x,BODY=b100dog_one".into()),
            gender: Some("dogmale".into()),
            age: Some("27".into()),
            skin: Some("lgt".into()),
            suit_rows: BTreeMap::from([(30, PET_FORMAL_1.into())]),
            ..Default::default()
        },
    );
    fx
}

#[test]
fn generic_call_31_counts_a_pets_clothing_without_a_sex_step() {
    // The clothing fill (0x4098f1 and kin) adds the sex step for gender
    // codes 0 and 1 only, so a pet's list is the letter, any three, the
    // age letter and any three, with textures of those eight characters
    // and its skin tone: two formal, one swimwear, no pajamas. The man's
    // suit has `m` where the age letter goes.
    let mut fx = dressed_dog();
    for (category, count) in [(0, 1), (1, 2), (2, 1), (3, 0), (4, 0), (5, -1)] {
        assert_eq!(on_sim(&mut fx, 31, category, 9), Ok(true));
        assert_eq!(
            fx.lamp().temps[..2],
            [category, count],
            "category {category}"
        );
    }
    assert!(row(&fx, 30).is_none(), "the commit with 0 writes nothing");
}

#[test]
fn generic_call_30_answers_a_pets_clothing_worn_and_commits_none() {
    // The current accessor finds the second formal outfit; the commit's
    // pet branch (0x40a5d5) then writes NONE into rows 2 and 30 to 34, so
    // asked again it is in no place.
    let mut fx = dressed_dog();
    assert_eq!(on_sim(&mut fx, 30, 1, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [1, 1]);
    for idx in [2, 30, 31, 32, 33, 34] {
        assert_eq!(row(&fx, idx), Some("NONE"), "row {idx}");
    }
    assert_eq!(on_sim(&mut fx, 30, 1, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [1, -1]);
}

#[test]
fn generic_calls_24_and_29_dress_a_pet_in_clothing_the_commit_takes_off() {
    // The set accessor writes the entry and keeps the place worn (1); the
    // commit's pet branch then writes NONE over the row.
    for routine in [24, 29] {
        let mut fx = dressed_dog();
        let result = if routine == 24 {
            generic_24(&mut fx, SIM, 1, 0)
        } else {
            on_sim(&mut fx, 29, 1, 0)
        };
        assert_eq!(result, Ok(true), "routine {routine}");
        let temps = if routine == 24 {
            fx.sim().temps[..2].to_vec()
        } else {
            fx.lamp().temps[..2].to_vec()
        };
        assert_eq!(temps, [1, 1], "routine {routine}");
        assert_eq!(row(&fx, 30), Some("NONE"), "routine {routine}");
        assert_ne!(row(&fx, 30), Some(PET_FORMAL_0));
    }
}

#[test]
fn generic_call_29_dresses_the_stack_object_from_the_running_objects_temps() {
    // The lamp's temps pick body 1 for the Sim; the lamp's temp 1 becomes
    // the body the Sim wore (0x4503e3).
    let mut fx = dressed_sim();
    assert_eq!(on_sim(&mut fx, 29, 0, 1), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_1));
    assert_eq!(fx.lamp().temps[..2], [0, 0]);
    assert_eq!(fx.sim().temps[..2], [0, 0]);
    assert_eq!(on_sim(&mut fx, 29, 1, 0), Ok(true));
    assert_eq!(row(&fx, 30), Some(FORMAL_0));
    assert_eq!(fx.lamp().temps[..2], [1, 1]);
}

#[test]
fn generic_call_29_knows_no_high_fashion() {
    // Its switch stops at category 4: 5 writes nothing, as 6 does, and
    // temp 1 is left as it was.
    let mut fx = dressed_sim();
    fx.program.people.textures.push("h100mafitlgt_two".into());
    assert_eq!(on_sim(&mut fx, 29, 5, 1), Ok(true));
    assert_eq!(row(&fx, 34), None);
    assert_eq!(fx.lamp().temps[..2], [5, 1]);
    // Routine 24 writes it.
    assert_eq!(generic_24(&mut fx, SIM, 5, 1), Ok(true));
    assert_eq!(row(&fx, 34), Some("h100mafit_x,BODY=h100mafitlgt_two"));
    assert_eq!(fx.sim().temps[..2], [5, 0]);
}

#[test]
fn generic_calls_29_to_31_need_a_person_on_the_stack() {
    // The stack object is cast (0x635abe): no object, an object not on
    // the lot, or one that is not a person throws native error 0x1c.
    for routine in [29, 30, 31] {
        for stack in [0, -1, 77, LAMP as i16] {
            let mut fx = dressed_sim();
            let result = generic(&mut fx, routine, LAMP, stack, 0, 0);
            assert_eq!(
                trap(result).code(),
                Some(0x1c),
                "routine {routine} stack {stack}"
            );
            assert!(fx.world.made_outfits.is_empty());
        }
    }
}

#[test]
fn generic_call_30_answers_the_place_worn_and_commits() {
    // The current accessors (0x40d0a4, 0x40d52f): body 0, formal 1.
    let mut fx = dressed_sim();
    assert_eq!(on_sim(&mut fx, 30, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, 0]);
    assert_eq!(on_sim(&mut fx, 30, 1, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [1, 1]);
    // A row in no place of its list answers -1, and so does a category
    // past 4 (0x4505c6).
    for category in [5, 6, -1] {
        assert_eq!(on_sim(&mut fx, 30, category, 9), Ok(true));
        assert_eq!(fx.lamp().temps[..2], [category, -1]);
    }
    // The commit with 1 runs its check (0x40a588): a body the list does
    // not hold is answered as -1 first, then replaced by the first.
    let mut fx = dressed_sim();
    fx.program.people.profiles.get_mut(&SIM_GUID).unwrap().body =
        Some("b100mafit_x,BODY=b100mafitlgt_gone".into());
    assert_eq!(on_sim(&mut fx, 30, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, -1]);
    assert_eq!(row(&fx, 1), Some(BODY_0));
}

#[test]
fn generic_call_31_counts_without_committing() {
    // The count accessors (0x40d077, 0x40d4ff and kin): two bodies, two
    // formal outfits, one of each other category, -1 past 4.
    let mut fx = dressed_sim();
    for (category, count) in [(0, 2), (1, 2), (2, 1), (3, 1), (4, 1), (5, -1), (6, -1)] {
        assert_eq!(on_sim(&mut fx, 31, category, 9), Ok(true));
        assert_eq!(
            fx.lamp().temps[..2],
            [category, count],
            "category {category}"
        );
    }
    // The commit with 0 checks nothing: a body the list does not hold
    // stays.
    let mut fx = dressed_sim();
    fx.program.people.profiles.get_mut(&SIM_GUID).unwrap().body =
        Some("b100mafit_x,BODY=b100mafitlgt_gone".into());
    assert_eq!(on_sim(&mut fx, 31, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, 2]);
    assert_eq!(row(&fx, 1), None);
}

#[test]
fn generic_call_31_reads_a_cats_bodies_for_an_unnamed_gender() {
    // A gender row of none of the five names is code 5 (0x40ce27..
    // 0x40ce3c), whose body list is a cat's (0x408bf5): the man's bodies
    // are not in it.
    let mut fx = dressed_sim();
    fx.program
        .people
        .profiles
        .get_mut(&SIM_GUID)
        .unwrap()
        .gender = Some("robot".into());
    assert_eq!(on_sim(&mut fx, 31, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, 0]);
    // Routine 30 then finds nothing worn.
    assert_eq!(on_sim(&mut fx, 30, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, -1]);
}

#[test]
fn generic_call_31_counts_clothing_for_an_unnamed_gender() {
    // Code 5's clothing lists leave out the sex step (0x4098f1), as for
    // a pet, and routines 29 and 30 read them as for any pet.
    let mut fx = dressed_dog();
    fx.program
        .people
        .profiles
        .get_mut(&SIM_GUID)
        .unwrap()
        .gender = Some("robot".into());
    assert_eq!(on_sim(&mut fx, 31, 1, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [1, 2]);
    assert_eq!(on_sim(&mut fx, 31, 0, 9), Ok(true));
    assert_eq!(fx.lamp().temps[..2], [0, 0]);
    let mut dog = dressed_dog();
    assert_eq!(on_sim(&mut fx, 30, 1, 0), Ok(true));
    assert_eq!(on_sim(&mut dog, 30, 1, 0), Ok(true));
    assert_eq!(fx.lamp().temps[..2], dog.lamp().temps[..2]);
    assert_eq!(on_sim(&mut fx, 29, 1, 1), Ok(true));
    assert_eq!(on_sim(&mut dog, 29, 1, 1), Ok(true));
    assert_eq!(fx.lamp().temps[..2], dog.lamp().temps[..2]);
    // Both commit (0x40a588); the dog's body is no cat's, so the rows
    // differ from the dog's.
    assert!(!fx.world.made_outfits.is_empty());
}

#[test]
fn generic_call_16_puts_on_the_next_body_and_wraps() {
    // 0x44fea8: the body after the one worn (0x40d0a4 + 1, modulo the
    // count 0x40d077) goes into row 1 (0x40d10b), then the commit.
    let mut fx = dressed_sim();
    fx.world.portraits.insert(SIM_GUID);
    assert_eq!(generic(&mut fx, 16, SIM, 0, 7, 7), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_1));
    // 0x44ff3d: 0x45810c(1) drops the type's portrait and marks it dirty.
    assert!(!fx.world.portraits.contains(&SIM_GUID));
    assert!(fx.world.dirty_portraits.contains(&SIM_GUID));
    // The temps are not touched.
    assert_eq!(fx.sim().temps[..2], [7, 7]);
    assert_eq!(generic(&mut fx, 16, SIM, 0, 7, 7), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_0));
    // A body in no place of the list counts as -1: the first is next.
    let mut fx = dressed_sim();
    fx.program.people.profiles.get_mut(&SIM_GUID).unwrap().body =
        Some("b100mafit_x,BODY=b100mafitlgt_gone".into());
    assert_eq!(generic(&mut fx, 16, SIM, 0, 0, 0), Ok(true));
    assert_eq!(row(&fx, 1), Some(BODY_0));
}

#[test]
fn generic_call_16_with_no_bodies_commits_nothing() {
    // An empty body list counts 0: the commit with 0 changes nothing
    // (0x44ff2c).
    let mut fx = dressed_sim();
    fx.program.people.textures.retain(|t| !t.starts_with('b'));
    assert_eq!(generic(&mut fx, 16, SIM, 0, 0, 0), Ok(true));
    assert_eq!(row(&fx, 1), None);
    // The portrait is reset all the same (0x44ff3d).
    assert!(fx.world.dirty_portraits.contains(&SIM_GUID));
}

#[test]
fn generic_call_16_dresses_an_unnamed_gender_from_the_cat_bodies() {
    // An empty gender row is code 5 (the null row reads as empty at
    // 0x46f754, which 0x40ccac answers with 5), so the bodies are a
    // cat's (0x408bf5) and the cycle wraps through them.
    let mut fx = Fixture::new();
    fx.program.people.eager_suits.insert("b100cat_x".into());
    fx.program.people.textures = ["b100cat_one", "b100cat_two"].map(String::from).to_vec();
    fx.program.people.profiles.insert(
        SIM_GUID,
        sims_content::Profile {
            body: Some("b100cat_x,BODY=b100cat_one".into()),
            age: Some("5".into()),
            ..Default::default()
        },
    );
    assert_eq!(generic(&mut fx, 16, SIM, 0, 0, 0), Ok(true));
    assert_eq!(row(&fx, 1), Some("b100cat_x,BODY=b100cat_two"));
    assert_eq!(generic(&mut fx, 16, SIM, 0, 0, 0), Ok(true));
    assert_eq!(row(&fx, 1), Some("b100cat_x,BODY=b100cat_one"));
}

#[test]
fn generic_call_16_needs_a_running_person() {
    let mut fx = dressed_sim();
    assert_eq!(
        trap(generic(&mut fx, 16, LAMP, SIM as i16, 0, 0)).code(),
        Some(0x1c)
    );
    assert!(fx.world.made_outfits.is_empty());
}

#[test]
fn generic_call_37_only_checks_the_stack_object_is_a_person() {
    // 0x4511a2: the cast, then the true branch.
    let mut fx = dressed_sim();
    let lamp = fx.world.objects.get_mut(&LAMP).unwrap();
    (lamp.temps[0], lamp.temps[1]) = (3, 4);
    let mut expected = fx.world.clone();
    expected.objects.get_mut(&LAMP).unwrap().last_result = true;
    assert_eq!(generic(&mut fx, 37, LAMP, SIM as i16, 3, 4), Ok(true));
    assert_eq!(hash_without_frames(&fx.world), expected.hash());
    for stack in [LAMP as i16, 0, -3, 999] {
        assert_eq!(
            trap(generic(&mut fx, 37, SIM, stack, 0, 0)).code(),
            Some(0x1c),
            "{stack}"
        );
    }
}

#[test]
fn generic_calls_30_and_31_reset_the_portrait() {
    // 0x45062e (30) and 0x4504ff (31): 0x45810c(1) on the stack person's
    // type drops its portrait and marks it dirty (0x4eb0eb → 0x4e895e).
    for routine in [30, 31] {
        let mut fx = dressed_sim();
        fx.world.portraits.insert(SIM_GUID);
        assert_eq!(on_sim(&mut fx, routine, 0, 9), Ok(true));
        assert!(!fx.world.portraits.contains(&SIM_GUID), "{routine}");
        assert!(fx.world.dirty_portraits.contains(&SIM_GUID), "{routine}");
    }
}

#[test]
fn generic_calls_24_and_29_drop_the_portrait_and_clear_its_dirty_mark() {
    // 0x45017e (24) and 0x4503b3 (29): 0x4eb0cc on the person's type
    // (0x4572af) drops its portrait and clears the dirty mark (0x4e897e).
    let mut fx = dressed_sim();
    fx.world.portraits.insert(SIM_GUID);
    assert_eq!(generic_24(&mut fx, SIM, 0, 1), Ok(true));
    assert!(!fx.world.portraits.contains(&SIM_GUID));
    assert!(!fx.world.dirty_portraits.contains(&SIM_GUID));
    let mut fx = dressed_sim();
    fx.world.dirty_portraits.insert(SIM_GUID);
    assert_eq!(on_sim(&mut fx, 29, 0, 1), Ok(true));
    assert!(!fx.world.portraits.contains(&SIM_GUID));
    assert!(!fx.world.dirty_portraits.contains(&SIM_GUID));
}

#[test]
fn generic_calls_24_and_29_delete_the_bmp_portraits_of_a_writable_file() {
    // 0x450178 (24) and 0x4503ad (29): 0x4e90c9 deletes `BMP_` 2002 to
    // 2007 from the person type's file when it is writable, so the
    // portrait a put wrote there (`generated_portrait_2002`,
    // `saved_portraits`) is gone, for every type of that file (`SHARED`
    // is another type in the person's file); a type of another file
    // (`OTHER`) and a file that is not writable keep theirs.
    const SHARED: u32 = 0x5252_5252;
    const OTHER: u32 = 0x5151_5151;
    for (routine, writable) in [(24, true), (29, true), (24, false), (29, false)] {
        let mut fx = dressed_sim();
        let resource = fx.catalog.object(SIM_GUID).unwrap().resource;
        for (guid, resource) in [(SHARED, resource), (OTHER, resource + 1000)] {
            let mut object = fx.catalog.object(SIM_GUID).unwrap().clone();
            object.guid = guid;
            object.resource = resource;
            fx.catalog.by_guid.insert(guid, fx.catalog.objects.len());
            fx.catalog.objects.push(object);
        }
        fx.program.libraries.get_mut(&resource).unwrap().writable = writable;
        let file = sims_sim::PortraitFile::Resource(resource);
        let elsewhere = sims_sim::PortraitFile::Resource(resource + 1000);
        fx.world.generated_portrait_2002 = [file, elsewhere].into();
        fx.world.saved_portraits = [SIM_GUID, SHARED, OTHER].into();
        let result = match routine {
            24 => generic_24(&mut fx, SIM, 0, 1),
            _ => on_sim(&mut fx, routine, 0, 1),
        };
        assert_eq!(result, Ok(true), "{routine}");
        let name = format!("{routine}, writable {writable}");
        if writable {
            assert_eq!(
                fx.world.generated_portrait_2002,
                [elsewhere].into(),
                "{name}"
            );
            assert_eq!(fx.world.saved_portraits, [OTHER].into(), "{name}");
        } else {
            assert_eq!(
                fx.world.generated_portrait_2002,
                [file, elsewhere].into(),
                "{name}"
            );
            assert_eq!(
                fx.world.saved_portraits,
                [SIM_GUID, SHARED, OTHER].into(),
                "{name}"
            );
        }
    }
}

#[test]
fn the_outfit_editor_fails_loudly_without_a_wardrobe_to_list() {
    // With no texture list and a native-ordered wardrobe that did not
    // load, the editor's lists cannot be built: each routine fails loudly
    // before the load, changing no rows and leaving the portrait alone.
    for routine in [16, 24, 29, 30, 31] {
        let mut fx = dressed_sim();
        fx.program.people.textures.clear();
        fx.program.ordered_wardrobe = Some(Err("unreadable".into()));
        fx.world.portraits.insert(SIM_GUID);
        let result = match routine {
            16 => generic(&mut fx, 16, SIM, 0, 0, 0),
            24 => generic_24(&mut fx, SIM, 0, 1),
            _ => on_sim(&mut fx, routine, 0, 1),
        };
        assert!(
            matches!(
                trap(result),
                sims_vm::TrapKind::Unsupported(m)
                    if m.contains(&format!("Generic Sims Call {routine}"))
                        && m.contains("unreadable")
            ),
            "{routine}"
        );
        assert!(fx.world.made_outfits.is_empty(), "{routine}");
        assert!(fx.world.portraits.contains(&SIM_GUID), "{routine}");
        assert!(fx.world.dirty_portraits.is_empty(), "{routine}");
    }
}
