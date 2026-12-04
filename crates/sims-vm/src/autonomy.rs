//! Find Best Interaction (primitive 3, 0x45dd39): a person picks, by
//! itself, an interaction with an object on the lot.
//!
//! An *advertisement* is what an interaction promises a person's motives:
//! for each motive, an amount it would add. An interaction table (TTAB)
//! entry holds sixteen of them. The person weighs each motive with a
//! *score curve*, and the *score* of a set of motive values is the mean of
//! the curves' values.
//!
//! The primitive runs synchronously and takes the true branch when it has
//! chosen; it then has written the interaction's menu entry into the
//! person's object data word 20 and the object into the frame's stack
//! object.
//!
//! 1. **Gates** (0x45dd46 to 0x45dde2). See [`Machine::find_best_interaction`].
//! 2. **The baseline**: the score of the person's motives as they are
//!    (0x42144e), stored as a float.
//! 3. **The scan** (0x45dedc to 0x45e1a7): every object by rising ID, but
//!    those without an interaction table, those whose scheduler flag
//!    "advertises" is clear, on community/vacation lots (`0x45e2db`) those
//!    whose master definition (`0x45728d`) has word 69 equal to 4 or 5, the
//!    person itself (unless `person.data[65] > 1`, e.g. a pet), those whose
//!    data word 25 is above zero, on Vacation Island (`40..50`, `0x4074c8`)
//!    indoor category 5/6/7 objects for non-family Sims when any lot object
//!    has category `0x2e` (46), and on unzoned lots (`zoning == 0`) a 4-phase
//!    `(world.ticks + me) & 3` filter (`0x45de60`, `0x45e024`: 0 = all,
//!    1 = distance `<= 7.0`, 2 = even IDs, 3 = odd IDs).
//! 4. For each object, its interaction target's table entries that the
//!    person may choose ([`Machine::autonomy_entries`], 0x458826), from
//!    the last entry to the first.
//! 5. For each entry, whether it is allowed now
//!    ([`Machine::autonomy_allows`], 0x458319): rules on the person and
//!    the object, then the entry's check tree, run synchronously on the
//!    person's stack.
//! 6. An allowed entry's *improvement* is its score with the
//!    advertisements added, less the baseline, times the attenuation
//!    factor `1 / (attenuation · distance + 1)`. An entry whose score is
//!    exactly 0 is dropped; one whose improvement is at least the
//!    threshold (family or visitor) is a candidate.
//! 7. The candidates are sorted by falling improvement with the C
//!    runtime's `qsort` ([`sort`], 0x6356ba), whose order of equal
//!    elements the choice depends on. A visitor, or a first candidate
//!    whose entry has flag bit 8, takes the first candidate on a
//!    residential lot. Otherwise one draw from the active random stream
//!    picks among the first few (0x45e1de to 0x45e258).
//! 8. A person whose person data word 0 is not 0 refuses a candidate below
//!    the sitting threshold; the primitive then fails.
//!
//! The FPU runs in single precision here (`docs/decisions/`): every add,
//! subtract, multiply and divide rounds to 24 bits.
//!
//! Ported from the original's code at the addresses given, with the old
//! prototype's `select`, `sort` and `Enumeration::permits`
//! (legacy-final:crates/sims-vm/src/autonomy.rs), `Query::score`
//! (legacy-final:crates/sims-vm/src/autonomy/query.rs) and `score_extended`
//! (legacy-final:crates/sims-vm/src/motives.rs) as guides. Every step was
//! compared with the original's code run on a memory image of the Goth
//! house at the entry of its update 233, where person 21 runs it
//! (`docs/decisions/`).

use crate::factory::{TURN_BUDGET, flag};
use crate::fault::Trap;
use crate::interpreter::{Flow, Machine};
use crate::primitives::distance;
use sims_core::{Ext, F32};
use sims_formats::behavior::{Interaction, InteractionTable};
use sims_sim::motives::Curve;
use std::cmp::Ordering;

/// The motives the score curves weigh, in the order of their string
/// table's entries.
pub const SCORE_MOTIVES: [usize; 9] = [5, 6, 7, 8, 9, 3, 13, 14, 15];

/// How many points a score curve holds at most.
pub const SCORE_POINTS: usize = 4;

/// The constants Find Best Interaction reads ([`crate::Program::autonomy_constants`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Constants {
    /// The least improvement a resident's candidate needs (0x6c4384).
    pub family_threshold: F32,
    /// The same for a visitor (0x6c4388).
    pub visitor_threshold: F32,
    /// The attenuations of codes 2, 3 and 4 (0x6c4d80).
    pub attenuation: [F32; 3],
    /// The same for a visitor (0x6c4d8c).
    pub visitor_attenuation: [F32; 3],
    /// The least improvement a person whose word 0 is set takes
    /// (0x6c438c).
    pub sitting_threshold: F32,
    /// How many of the best candidates the draw picks among (0x6c4390).
    pub random_count: i32,
    /// How much each tile of distance takes from an object's score in
    /// Find Best Object for Function (0x6c4394).
    pub distance_attenuation: F32,
    /// The least value both of two people's relationship rows need for
    /// them to be friends (0x6c4398), stored as a whole number,
    /// truncated. Not read by Find Best Interaction: a family's friend
    /// count reads it ([`sims_sim::World::count_family_friends`]).
    pub friendship_threshold: i32,
}

/// The attenuation of an entry whose code is none of 0 to 4 (0x667368).
const DEFAULT_ATTENUATION: u32 = 0x3ca3_d70a;

/// The float 0.001 (0x666a24 and 0x666b7c).
const THOUSANDTH: u32 = 0x3a83_126f;

/// The comparison's tolerance (0x66734c).
const EPSILON: u32 = 0x33d6_bf95;

/// The float 7.0 (0x666a50), maximum distance in unzoned scan phase 1 (0x45e057).
const UNZONED_NEAR_DISTANCE: u32 = 0x40e0_0000;

/// Object category 0x2e (46): presence on a Vacation Island lot (`40..50`)
/// gates indoor category 5/6/7 objects from non-family visitors (0x45dec7).
const VACATION_HOTEL_CATEGORY: i16 = 0x2e;

/// Definition word 69 (+0x8a): skipped on community/vacation lots when 4 or 5
/// (0x45df68, 0x45df80).
const DEFINITION_BUILD_KIND: usize = 69;

pub(crate) use sims_sim::ADVERTISEMENTS;

/// Object data words.
pub(crate) mod data {
    /// Bit 9: the object takes no interactions now.
    pub const FLAGS: usize = 8;
    /// Takes the chosen interaction's menu entry.
    pub const CHOSEN: usize = 20;
    /// Above zero: the object is not to be chosen by itself.
    pub const IN_USE: usize = 25;
    pub const ROOM: usize = 29;
    /// Cleared before each entry is looked at; a check tree may set it.
    pub const CHECKED: usize = 50;
    pub const CATEGORY: usize = 59;
}

/// Person data words.
pub(crate) mod person {
    /// Not 0: the sitting threshold applies.
    pub const POSTURE: usize = 0;
    /// Each 2000 takes one from the random selection count.
    pub const SELECTION: usize = 18;
    /// The person's neighbor record ID (+0x5ca).
    pub const NEIGHBOR: usize = 31;
    /// 0 for a member of the household that lives on the lot.
    pub const VISITOR: usize = 32;
    pub const PETS_OUTSIDE: usize = 34;
    /// The highest autonomy threshold of an entry the person takes.
    pub const AUTONOMY: usize = 36;
    pub const AGE: usize = 58;
    /// The person's family ID (+0x606).
    pub const FAMILY: usize = 61;
    /// Bit 1: a dog; bit 2: a cat.
    pub const KIND: usize = 65;
}

/// Interaction table entry flags.
pub(crate) mod entry {
    pub const VISITORS: u32 = 1;
    /// Ruled out for a child.
    pub const NOT_CHILD: u32 = 0x10;
    /// Visitors may take it on a lot that is not residential.
    pub const COMMUNITY: u32 = 0x20;
    /// Ruled out for a human adult.
    pub const NOT_ADULT: u32 = 0x40;
    /// Never chosen by a person by itself.
    pub const NOT_AUTONOMOUS: u32 = 0x80;
    /// A visitor, or this entry as the best, skips the draw.
    pub const FIRST: u32 = 0x100;
    pub const CATS: u32 = 0x200;
    pub const DOGS: u32 = 0x400;
    /// Another person may join the interaction.
    pub const JOINABLE: u32 = 2;
}

/// Definition word 7: the interaction table's ID.
const TABLE: usize = 7;
/// Definition word 9: the object type. A person is 2; type 7 has no
/// distance and no interactions with people; type 0xd is the hotel-key
/// token 0x43e21a looks up.
const TYPE: usize = 9;
const HOTEL_KEY_TYPE: u16 = 0xd;

/// Global 10: the lot's number.
const LOT: usize = 10;
/// Global 30: free will.
const FREE_WILL: usize = 30;
/// Global 9: the family that lives on the lot.
const FAMILY: usize = 9;

/// The person data word, and whether it is taken from 1000, that each
/// personality number of an advertisement scales it by (0x666a68).
const PERSONALITY: [(usize, bool); 22] = [
    (2, false),
    (2, true),
    (3, false),
    (3, true),
    (4, false),
    (4, true),
    (5, false),
    (5, true),
    (6, false),
    (6, true),
    (7, false),
    (7, true),
    (9, false),
    (10, false),
    (11, false),
    (12, false),
    (55, false),
    (55, false),
    (15, false),
    (55, false),
    (17, false),
    (18, false),
];

pub use sims_sim::Advertisement;

/// An entry the scan looks at (0x41f00e): the interaction target, the
/// entry's menu number (its TTAB string index), its attenuation and
/// whether its flag bit 8 is set. `join` marks the entry that joins a
/// person's running interaction (0x41ee99), whose word +0 is 1 rather
/// than 0, and holds its word +0x18 (its third argument); the check
/// (0x458372) reads both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    target: u16,
    menu: u32,
    attenuation: F32,
    first: bool,
    join: Option<i16>,
}

/// The arguments of an entry's check tree (0x458354 to 0x458385): 1 (the
/// scan's flag), then 1 for the entry that joins a running interaction
/// and 0 for any other, then the join entry's word +0x18 (0 for any
/// other), and 0; then the tree's ID, the word that follows the four in
/// the original's memory.
fn check_arguments(join: Option<i16>, tree: u16) -> [i16; 5] {
    [
        1,
        i16::from(join.is_some()),
        join.unwrap_or(0),
        0,
        tree as i16,
    ]
}

/// The check tree's arguments for an action the player chose
/// ([`Machine::check_chosen`]): 0, then 1 and the joined action's word for
/// an action that joins ([`JOINS`]) or 0 and 0, then 0 and the tree.
fn menu_check_arguments(action: &sims_formats::saved_objects::Interaction, tree: u16) -> [i16; 5] {
    let joins = action.join == JOINS;
    [
        0,
        i16::from(joins),
        if joins { action.args[2] } else { 0 },
        0,
        tree as i16,
    ]
}

/// A candidate (16 bytes at person +0x814): the object, the menu entry,
/// the improvement and the entry's flag bit 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub object: u16,
    pub menu: u32,
    pub improvement: F32,
    pub first: bool,
}

/// The score of a person's motives (0x42144e), or, with `ads`, of its
/// motives with the advertisements added (0x4214a1), left in an FPU
/// register. Each curve's motive value is `motive + amount · 0.001`
/// stored as a float, where the amount is the advertisement's minimum
/// plus its delta, or, with a personality number, `delta · word · 0.001 +
/// minimum` for the person data word the number names. The curves'
/// values are summed into a float, and the sum is divided by the number
/// of curves.
pub fn score(
    curves: &[Curve],
    motives: &[F32; 16],
    words: &[i16],
    ads: Option<&[Advertisement; ADVERTISEMENTS]>,
) -> Result<Ext, Trap> {
    let thousandth = F32::from_bits(THOUSANDTH).ext();
    let mut sum = F32::ZERO;
    for curve in curves {
        let value = motives
            .get(curve.motive)
            .copied()
            .ok_or_else(|| Trap::invalid(format!("no motive {}", curve.motive)))?;
        let value = match ads {
            None => value,
            Some(ads) => {
                let ad = ads
                    .get(curve.motive)
                    .ok_or_else(|| Trap::invalid(format!("no advertisement {}", curve.motive)))?;
                let amount = if ad.personality != 0 {
                    let &(word, inverted) = usize::try_from(ad.personality)
                        .ok()
                        .and_then(|p| PERSONALITY.get(p.wrapping_sub(1)))
                        .ok_or_else(|| {
                            Trap::unsupported(format!(
                                "personality number {} lies outside the original's table \
                                 (0x666a68)",
                                ad.personality
                            ))
                        })?;
                    let mut scale = i32::from(words.get(word).copied().unwrap_or(0));
                    if inverted {
                        scale = 1000 - scale;
                    }
                    let scaled =
                        (Ext::from_i32(i32::from(ad.delta)) * Ext::from_i32(scale)).single();
                    ((scaled * thousandth).single() + Ext::from_i32(i32::from(ad.minimum))).single()
                } else {
                    Ext::from_i32(i32::from(ad.minimum) + i32::from(ad.delta))
                };
                ((amount * thousandth).single() + value.ext()).to_f32()
            }
        };
        sum = (curve.weight(value) + sum.ext()).to_f32();
    }
    let count = i32::try_from(curves.len()).unwrap_or(i32::MAX);
    Ok((sum.ext() / Ext::from_i32(count)).single())
}

/// The comparison the candidates are sorted with (0x45e2fb): `b`'s
/// improvement less `a`'s, rounded to single precision; above the
/// tolerance `a` goes after `b`, below minus the tolerance before it, and
/// otherwise they are equal. A difference that is not a number puts `a`
/// first.
fn compare(a: &Candidate, b: &Candidate) -> i32 {
    let epsilon = F32::from_bits(EPSILON).ext();
    let difference = (b.improvement.ext() - a.improvement.ext()).single();
    if difference.partial_cmp(&epsilon) == Some(Ordering::Greater) {
        1
    } else if matches!(
        difference.partial_cmp(&-epsilon),
        Some(Ordering::Greater | Ordering::Equal)
    ) {
        0
    } else {
        -1
    }
}

/// The C runtime's `qsort` (0x6356ba) with the candidates' comparison.
pub fn sort(candidates: &mut [Candidate]) {
    qsort(candidates, &compare);
}

/// The C runtime's `qsort` (0x6356ba): below nine elements a selection
/// sort that moves the greatest to the end (0x63580e); otherwise the
/// middle element is swapped to the front as the pivot and the rest
/// partitioned around it, and each side sorted the same way. It is not
/// stable, so which of two equal elements comes first is this order's.
/// Ported from the old prototype's `sort`
/// (legacy-final:crates/sims-vm/src/autonomy.rs) and checked against the code.
pub(crate) fn qsort<T>(items: &mut [T], compare: &impl Fn(&T, &T) -> i32) {
    let n = items.len();
    if n < 2 {
        return;
    }
    if n <= 8 {
        for end in (1..n).rev() {
            let mut greatest = 0;
            for i in 1..=end {
                if compare(&items[i], &items[greatest]) > 0 {
                    greatest = i;
                }
            }
            items.swap(greatest, end);
        }
        return;
    }
    items.swap(0, n / 2);
    let (mut low, mut high) = (0, n);
    loop {
        low += 1;
        while low < n && compare(&items[low], &items[0]) <= 0 {
            low += 1;
        }
        high -= 1;
        while high > 0 && compare(&items[high], &items[0]) >= 0 {
            high -= 1;
        }
        if high < low {
            break;
        }
        items.swap(low, high);
    }
    items.swap(0, high);
    qsort(&mut items[..high], compare);
    if low < n {
        qsort(&mut items[low..], compare);
    }
}

/// What the scan needs of the person.
struct Chooser {
    me: u16,
    visitor: bool,
    child: bool,
    dog: bool,
    cat: bool,
    kind: i16,
    pets_outside: bool,
    autonomy: i16,
    residential: bool,
    vacation: bool,
    community_or_vacation: bool,
    vacation_filter: bool,
    quarter: u32,
    constants: Constants,
}

impl Machine<'_, '_> {
    /// Find Best Interaction (0x45dd39). See the module's documentation.
    ///
    /// The gates, before anything is written:
    ///
    /// - With free will off (global 30, which the lot's setup copies from
    ///   the option byte 0x6c2980 the original reads, 0x46d24c), a
    ///   resident that is not a pet fails. A resident pet (word 65 bit 1
    ///   or 2) fails only while 0x6e4f68 is set (0x45dd79); only a
    ///   cheat-console command writes that flag (case 85 of the switch at
    ///   0x4f8815, the store at 0x4fa5b6), so it is taken as clear, as the
    ///   pie menu's pet gate takes it (0x4585b1), and the pet goes on as
    ///   with free will on (0x45ddb0). A visitor fails if its family
    ///   (person word 61) matches the controlled family's number (`game
    ///   +0x10 -> +0x10c`, taken to be global 9 as the lot load writes it,
    ///   0x42830d) and its kind (word 65) is `<= 1` (`0x45dd87..0x45ddaa`).
    ///   Global 9 can be 0 while the game still holds another family
    ///   (0x4278f6 clears it and leaves `game +0x10`), so with global 9 at
    ///   0 and no held family known this fails loudly.
    /// - The original also fails for the first member of the family the
    ///   player controls when that family's number is 0, and while two
    ///   interface flags are set (0x6f2a54 here, 0x6e5134 in the
    ///   enumeration). The family's number is taken to be global 9; when
    ///   global 9 is 0, `self.active_family` supplies the controlled family's
    ///   members (`game +0x10`) if known and fails loudly if `None`. The
    ///   interface flags, which only interface code writes, are taken to be
    ///   clear. A memory image of the original at its first call agrees with
    ///   both.
    pub(crate) fn find_best_interaction(&mut self) -> Result<Flow, Trap> {
        let me = self.me;
        let object = self.me()?;
        let person = object.person.as_ref().ok_or_else(|| {
            Trap::native(
                5,
                "Find Best Interaction on an object that is not a person: the general primitive \
                 table has no entry for it",
            )
        })?;
        let word = |index: usize| person.data.get(index).copied().unwrap_or(0);
        let kind = word(person::KIND);
        let (dog, cat) = (kind & 2 != 0, kind & 4 != 0);
        let visitor = word(person::VISITOR) != 0;
        let global = |index: usize| self.world.globals.get(index).copied().unwrap_or(0);
        let family = global(FAMILY);
        if global(FREE_WILL) == 0 {
            if !visitor {
                // 0x45dd5e..0x45dd82: a resident that is not a pet fails; a
                // resident pet fails only while the cheat-console flag
                // 0x6e4f68 is set, which is taken as clear (only the store
                // at 0x4fa5b6, case 85 of 0x4f8815, writes it), so it goes
                // on to 0x45ddb0 as with free will on.
                if !dog && !cat {
                    return Ok(Flow::Branch(false));
                }
            } else {
                // 0x45dd87..0x45ddaa: a visitor skips free-will-off unless
                // its family matches the controlled family (`game +0x10 ->
                // +0x10c`) and `person.data[65] <= 1`. Global 9 stands in
                // for that number only while the held family is known:
                // 0x4278f6 zeroes global 9 but leaves `game +0x10`.
                if family == 0
                    && crate::person_factory::family_zero_members(self.active_family, self.world)
                        .is_none()
                {
                    return Err(Trap::unsupported(
                        "Find Best Interaction with free will off for a visitor with global 9 \
                         at 0, where the controlled family (game +0x10) is not kept"
                            .into(),
                    ));
                }
                if word(person::FAMILY) == family && kind <= 1 {
                    return Ok(Flow::Branch(false));
                }
            }
        }
        // 0x45ddb0..0x45ddd5: when the controlled family's ID (`+0x10c`) is 0,
        // refuse autonomy for that family's first member (`0x4e97dc(0)` ->
        // `0x4e9608`).
        if family == 0 {
            let Some(members) =
                crate::person_factory::family_zero_members(self.active_family, self.world)
            else {
                return Err(Trap::unsupported(
                    "Find Best Interaction with no family on the lot, where the original compares \
                     the person with the controlled family's first member (0x4e9608)"
                        .into(),
                ));
            };
            if let Some(&first_guid) = members.first()
                && self.in_portrait_table(first_guid)?
            {
                let first_on_lot = self.world.people.iter().copied().find(|id| {
                    self.world
                        .objects
                        .get(id)
                        .is_some_and(|o| o.guid == first_guid)
                });
                if first_on_lot == Some(me) {
                    return Ok(Flow::Branch(false));
                }
            }
        }
        let lot = global(LOT);
        let zoning = self.zoning(lot);
        // 0x45de58..0x45de72: unzoned lots (`0x45e2be == 0`) cycle through
        // four scan filters indexed by `(world.ticks + me) & 3`.
        let quarter = if zoning != 0 {
            0
        } else {
            self.world.ticks.wrapping_add(u32::from(me)) & 3
        };
        // 0x4074c8: Vacation Island lots 40..50; 0x45e2db: community (zoning 2)
        // or Vacation Island.
        let vacation = (40..50).contains(&lot);
        let community_or_vacation = zoning == 2 || vacation;
        // 0x45de77..0x45ded8: on Vacation Island lots, a Sim whose family word
        // differs from global 9 skips indoor category 5/6/7 objects when any
        // object on the lot has category 0x2e (46).
        let vacation_filter = vacation
            && word(person::FAMILY) != family
            && self.world.objects.values().any(|o| {
                o.data.get(data::CATEGORY).copied().unwrap_or(0) == VACATION_HOTEL_CATEGORY
            });
        let custom = self.definition_words(object.guid)?[51] as u16;
        let (global_table, table) = crate::people::curve_table(word(person::AGE), custom);
        let resource = self.definition(object.guid)?.resource;
        let curves = self
            .program
            .score_curves_ref(global_table, resource, table)
            .map_err(Trap::unsupported)?;
        let motives = person.motives.map(F32::from_f32);
        let baseline = score(&curves, &motives, &person.data, None)?.to_f32();
        let constants = self.program.autonomy_constants();
        let threshold = if visitor {
            constants.visitor_threshold
        } else {
            constants.family_threshold
        };
        let age = word(person::AGE);
        let chooser = Chooser {
            me,
            visitor,
            child: age != 0 && age < 18,
            dog,
            cat,
            kind,
            pets_outside: word(person::PETS_OUTSIDE) != 0,
            autonomy: word(person::AUTONOMY),
            residential: zoning == 1,
            vacation,
            community_or_vacation,
            vacation_filter,
            quarter,
            constants,
        };
        let (posture, selection) = (word(person::POSTURE), word(person::SELECTION));
        let position = object.position;
        let mut saved = None;
        let mut candidates = Vec::new();
        let scanned = self.scan(
            &chooser,
            position,
            &curves,
            baseline,
            threshold,
            &mut saved,
            &mut candidates,
        );
        // The enumeration's destructor puts the temps back (0x4582dd).
        if let Some(temps) = saved {
            self.me_mut()?.temps = temps;
        }
        scanned?;
        if candidates.is_empty() {
            return Ok(Flow::Branch(false));
        }
        sort(&mut candidates);
        let n = candidates.len();
        let count = constants
            .random_count
            .wrapping_sub(i32::from(selection) / 2000)
            .max(1) as u32;
        let index = if (visitor || candidates[0].first) && chooser.residential {
            0
        } else {
            let draw = self.draw();
            (draw % if count > n as u32 { n as u32 } else { count }) as usize
        };
        let chosen = candidates[index];
        if posture != 0
            && chosen
                .improvement
                .ext()
                .partial_cmp(&constants.sitting_threshold.ext())
                != Some(Ordering::Greater)
            && chosen
                .improvement
                .ext()
                .partial_cmp(&constants.sitting_threshold.ext())
                != Some(Ordering::Equal)
        {
            return Ok(Flow::Branch(false));
        }
        self.me_mut()?.data[data::CHOSEN] = chosen.menu as i16;
        self.frame_mut()?.stack_object = chosen.object as i16;
        Ok(Flow::Branch(true))
    }

    /// The lot's zoning (0x42b9e3): lot 0 is residential, and any other
    /// lot has the neighborhood's zoning, or 0 if it has none.
    fn zoning(&self, lot: i16) -> i32 {
        if lot == 0 {
            1
        } else {
            self.program.zoning.get(&lot).copied().unwrap_or(0)
        }
    }

    /// One draw from the active random stream (0x46f457).
    pub(crate) fn draw(&mut self) -> u32 {
        match self.stream {
            crate::interpreter::Stream::Lot => self.world.lot_rng.next_u32(),
            crate::interpreter::Stream::Global => self.world.global_rng.next_u32(),
        }
    }

    /// The scan (0x45dedc to 0x45e1a7). `saved` takes the person's temps
    /// before the first check tree runs.
    ///
    /// The original walks the registry's table of objects by ID (person
    /// +0xdc, table +0x18, slot `id - 1`) from 1 to the table's length
    /// read once as the scan starts (0x45de43 to 0x45de55,
    /// [`sims_sim::World::registry_len`]), reading each slot again as it
    /// comes to it and passing over a free one (0x45defc to 0x45df1a). So
    /// an object a check tree makes in a free slot the scan has yet to
    /// reach is scanned, and one it makes past the length or in a slot
    /// already passed is not. (A check tree's Remove Object Instance only
    /// queues the removal, so no slot is freed during the scan.)
    #[allow(clippy::too_many_arguments)]
    fn scan(
        &mut self,
        chooser: &Chooser,
        position: [i32; 3],
        curves: &[Curve],
        baseline: F32,
        threshold: F32,
        saved: &mut Option<sims_formats::inline_words::InlineWords>,
        candidates: &mut Vec<Candidate>,
    ) -> Result<(), Trap> {
        let end = self.world.registry_len();
        for id in 1..=end {
            let Some(object) = self.world.objects.get(&id) else {
                continue;
            };
            let words = self.definition_words(object.guid)?;
            if words[TABLE] == 0 || object.flags() & flag::ADVERTISES == 0 {
                continue;
            }
            // 0x45df43..0x45df8e: on community (zoning 2) and Vacation Island
            // (40..50) lots, skip objects whose master definition (`0x45728d`)
            // has word 69 (+0x8a) equal to 4 or 5.
            if chooser.community_or_vacation {
                let interpreter = self.interpreter();
                let master = interpreter.master_words(
                    self.world,
                    id,
                    "Find Best Interaction's community/vacation scan",
                )?;
                if matches!(master[DEFINITION_BUILD_KIND], 4 | 5) {
                    continue;
                }
            }
            // 0x45df8e..0x45dfbe: skip self unless `person.data[65] > 1`.
            if id == chooser.me && chooser.kind <= 1 {
                continue;
            }
            let object = &self.world.objects[&id];
            if object.data.get(data::IN_USE).is_some_and(|&w| w > 0) {
                continue;
            }
            // 0x45dfca..0x45e024: Vacation Island non-family filter skips
            // indoor objects of category 5, 6, or 7 when a category-0x2e
            // object is on the lot.
            if chooser.vacation_filter {
                let room_id = object.data.get(data::ROOM).copied().unwrap_or(0);
                if room_id != sims_sim::rooms::NO_ROOM
                    && self
                        .world
                        .rooms
                        .rooms
                        .get(&room_id)
                        .is_some_and(|room| !room.outdoors)
                    && matches!(object.data.get(data::CATEGORY).copied().unwrap_or(0), 5..=7)
                {
                    continue;
                }
            }
            // 0x45e024..0x45e066: unzoned lot 4-phase object filter.
            match chooser.quarter {
                0 => {}
                1 => {
                    let near = F32::from_bits(UNZONED_NEAR_DISTANCE).ext();
                    let d = distance(position, object.position, words[TYPE] == 7);
                    if d.partial_cmp(&near) == Some(Ordering::Greater) {
                        continue;
                    }
                }
                2 => {
                    if id & 1 != 0 {
                        continue;
                    }
                }
                _ => {
                    if id & 1 == 0 {
                        continue;
                    }
                }
            }
            let target = self.interaction_target(id)?;
            let entries = self.autonomy_entries(chooser, target)?;
            if entries.is_empty() {
                continue;
            }
            let object = &self.world.objects[&id];
            let zero = words[TYPE] == 7;
            let distance = distance(position, object.position, zero).to_f32();
            for entry in entries {
                let allows = self.autonomy_allows(chooser, entry, saved)?;
                let Some(ads) = allows else {
                    continue;
                };
                let one = Ext::from_i32(1);
                let factor = (one
                    / ((entry.attenuation.ext() * distance.ext()).single() + one).single())
                .to_f32();
                let me = self.me()?;
                let (words, motives) = match me.person.as_ref() {
                    Some(p) => (p.data.as_slice(), p.motives.map(F32::from_f32)),
                    None => (&[][..], [F32::ZERO; 16]),
                };
                let prospective = score(curves, &motives, words, Some(&ads))?;
                if matches!(
                    prospective.partial_cmp(&Ext::ZERO),
                    None | Some(Ordering::Equal)
                ) {
                    continue;
                }
                let improvement = ((prospective - baseline.ext()).single() * factor.ext()).single();
                if !matches!(
                    improvement.partial_cmp(&threshold.ext()),
                    Some(Ordering::Greater | Ordering::Equal)
                ) {
                    continue;
                }
                candidates.push(Candidate {
                    object: entry.target,
                    menu: entry.menu,
                    improvement: improvement.to_f32(),
                    first: entry.first,
                });
            }
        }
        Ok(())
    }

    /// An object's interaction table, as its definition names it (0x457cb0).
    /// Every version the parser takes (0..=10) is read as 1.91 reads it
    /// (0x475cc0), so a table before version 7 is used as any other.
    pub(crate) fn table(&self, id: u16) -> Result<Option<&'_ InteractionTable>, Trap> {
        let object = self
            .world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?;
        let definition = self.definition(object.guid)?;
        self.program
            .interactions(definition.resource, definition.chunk)
            .map_err(Trap::unsupported)
    }

    /// The entries of `target`'s table a person may choose by itself
    /// (0x458826), from the last to the first. An entry is left out if:
    ///
    /// - its autonomy threshold, as a signed word, is not above 0, or
    ///   above the person's person data word 36;
    /// - the person is a dog and the entry lacks flag 0x400, or a cat and
    ///   it lacks 0x200;
    /// - the person is a child and the entry has flag 0x10, or a human
    ///   adult and it has 0x40;
    /// - it has flag 0x80;
    /// - the person is a visitor and the entry lacks flag 1, unless the
    ///   lot is not residential and the entry has flag 0x20;
    /// - on a residential lot, the person is a visiting pet whose person
    ///   word 34 is 0 and the target is in a room.
    ///
    /// A target whose type is 7 has no entries for a person that is not a
    /// pet.
    ///
    /// A person target (type 2) whose running interaction has the flag
    /// 0x2 (joinable) in its own table gets one more entry, after the
    /// others (0x458aee, 0x41ee99). That entry goes to the interaction
    /// target of the running interaction's target. Its menu number is the
    /// joining index of that target's first entry with the running
    /// interaction's menu number. The attenuation and flag bit 8 come as
    /// for any entry. If that first entry is missing, or the joining
    /// index is -1, or no entry has the joining index, the original
    /// leaves the entry without a target; the check (0x458319) then
    /// returns at once, before any side effect, so the entry is left out
    /// here. The rest of the entry is copied from the running action;
    /// the scan reads none of it but word +0 (see [`Entry`]).
    fn autonomy_entries(&mut self, chooser: &Chooser, target: u16) -> Result<Vec<Entry>, Trap> {
        let object = &self.world.objects[&target];
        let kind = self.definition_words(object.guid)?[TYPE];
        if kind == 7 && !chooser.dog && !chooser.cat {
            return Ok(Vec::new());
        }
        let room = object.data.get(data::ROOM).copied().unwrap_or(0);
        let category = object.data.get(data::CATEGORY).copied().unwrap_or(0);
        let vacation_hotel_target = chooser.vacation && matches!(category, 4 | 7);
        let Some(table) = self.table(target)? else {
            return Ok(Vec::new());
        };
        let table = table.clone();
        let mut entries = Vec::new();
        for interaction in table.interactions.iter().rev() {
            let flags = interaction.flags;
            let threshold = interaction.autonomy as u16 as i16;
            if threshold <= 0 {
                continue;
            }
            // 0x45891b..0x4589e4: on Vacation Island lots (40..50), category
            // 4 or 7 targets check the caller's hotel-key token (`0x42a8a1` +
            // `0x43e21a` + `0x41f660`, testing `count != 0` via `test ax, ax;
            // je`). A zero count skips the entry; a nonzero count checks only
            // the dog/cat flags and emits the entry immediately.
            if vacation_hotel_target {
                let neighbor = self
                    .checked_person(chooser.me)?
                    .person
                    .as_ref()
                    .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
                    .data
                    .get(person::NEIGHBOR)
                    .copied()
                    .unwrap_or(0);
                let guid = self.hotel_key_guid();
                let has_key = self
                    .find_inventory_token(neighbor, 0, guid)
                    .is_some_and(|(_, count)| (count as i16) != 0);
                if !has_key {
                    continue;
                }
                if (chooser.dog && flags & entry::DOGS == 0)
                    || (chooser.cat && flags & entry::CATS == 0)
                {
                    continue;
                }
                entries.push(self.autonomy_entry(
                    chooser,
                    target,
                    &table,
                    interaction.string_index,
                ));
                continue;
            }
            if (chooser.dog && flags & entry::DOGS == 0)
                || (chooser.cat && flags & entry::CATS == 0)
            {
                continue;
            }
            if chooser.child {
                if flags & entry::NOT_CHILD != 0 {
                    continue;
                }
            } else if !chooser.dog && !chooser.cat && flags & entry::NOT_ADULT != 0 {
                continue;
            }
            if chooser.autonomy < threshold || flags & entry::NOT_AUTONOMOUS != 0 {
                continue;
            }
            let community = !chooser.residential && flags & entry::COMMUNITY != 0;
            if !community && chooser.visitor && flags & entry::VISITORS == 0 {
                continue;
            }
            if chooser.residential
                && chooser.visitor
                && (chooser.dog || chooser.cat)
                && !chooser.pets_outside
                && room != 0
            {
                continue;
            }
            entries.push(self.autonomy_entry(chooser, target, &table, interaction.string_index));
        }
        let object = &self.world.objects[&target];
        if kind == 2
            && let Some(person) = &object.person
            && person.active.target != 0
        {
            let active = &person.active;
            let joinable = u16::try_from(active.target)
                .ok()
                .filter(|id| self.world.objects.contains_key(id))
                .map(|id| self.table(id))
                .transpose()?
                .flatten()
                .and_then(|table| find(table, active.table_index as u32))
                .is_some_and(|record| record.flags & entry::JOINABLE != 0);
            if joinable {
                // `joinable` holds only if the target exists.
                let goes_to = self.interaction_target(active.target as u16)?;
                if let Some(table) = self.table(goes_to)?
                    && let Some(running) = find(table, active.table_index as u32)
                    && running.joining_index != -1
                    && find(table, running.joining_index as u32).is_some()
                {
                    let menu = running.joining_index as u32;
                    let mut entry = self.autonomy_entry(chooser, goes_to, table, menu);
                    // 0x41ee99 clears the arguments, and the scan writes
                    // none (0x458aee).
                    entry.join = Some(0);
                    entries.push(entry);
                }
            }
        }
        Ok(entries)
    }

    /// The entry the scan looks at for a menu number (0x41f00e): its
    /// attenuation and flag bit 8 come from the first entry of the table
    /// with that number (0x41f12c), which need not be the one enumerated.
    /// The attenuation by code (0x475ec6): 0 the entry's own, 1 none, 2
    /// to 4 the low, moderate and high constants (a visitor's own), and
    /// any other code 0.02.
    fn autonomy_entry(
        &self,
        chooser: &Chooser,
        target: u16,
        table: &InteractionTable,
        menu: u32,
    ) -> Entry {
        let (attenuation, first) = match find(table, menu) {
            None => (F32::ZERO, false),
            Some(record) => (
                attenuation(&chooser.constants, chooser.visitor, record),
                record.flags & entry::FIRST != 0,
            ),
        };
        Entry {
            target,
            menu,
            attenuation,
            first,
            join: None,
        }
    }

    /// Whether an entry is allowed now (0x458319), and if so its
    /// advertisements. The table entry is the first with the entry's menu
    /// number. If there is one, the person's object data word 50 is
    /// cleared first, whatever follows. It is ruled out if:
    ///
    /// - the target's data word 8 has bit 9 set, or its data word 25 is
    ///   above 0;
    /// - the person is a visitor, the entry lacks flag 1, and neither is
    ///   the lot not residential with the entry's flag 0x20 set, unless the
    ///   target is of category 4 or 7 and the person's inventory (for
    ///   person data word 31, created empty if absent, 0x42a8a1) holds a
    ///   kind-0 token of the last registered type-0xd definition's GUID
    ///   (0x43e21a, 0 if none) whose first match has a signed count above 0
    ///   (0x41f660, 0x41f721);
    /// - by the person's age and kind, as [`Machine::autonomy_entries`].
    ///
    /// An entry still allowed has its advertisements copied over the one
    /// record ([`sims_sim::World::advertisement_record`], 0x4763c5: as
    /// many as it has, the rest staying), and its check tree, if it has
    /// one, decides: the tree of the target's type runs
    /// synchronously on the person's stack (0x4749b5), with the target as
    /// its stack object and the arguments 1, 0, 0, 0 (for a join entry 1,
    /// 1, its word +0x18 and 0) and the tree's ID
    /// (the word that follows the original's four in memory). The
    /// person's temps are saved before the first check tree of the scan.
    /// The person is `chooser.me`, the check's caller (0x45832e).
    /// Last, whatever the check returned, if the target is in another room
    /// than the person, the record's room motive delta becomes its
    /// minimum negated (0x45853f). The record is returned when the entry
    /// is allowed.
    fn autonomy_allows(
        &mut self,
        chooser: &Chooser,
        entry: Entry,
        saved: &mut Option<sims_formats::inline_words::InlineWords>,
    ) -> Result<Option<[Advertisement; ADVERTISEMENTS]>, Trap> {
        let Some(table) = self.table(entry.target)? else {
            return Ok(None);
        };
        let Some(record) = find(table, entry.menu) else {
            return Ok(None);
        };
        let record = record.clone();
        let me = chooser.me;
        self.checked_person_mut(me)?.data[data::CHECKED] = 0;
        let (visitor, age, kind) = self.checked_person_traits(me)?;
        let target = &self.world.objects[&entry.target];
        let target_data = |index: usize| target.data.get(index).copied().unwrap_or(0);
        let (target_flags, target_in_use, target_category) = (
            target_data(data::FLAGS),
            target_data(data::IN_USE),
            target_data(data::CATEGORY),
        );
        let mut allowed = true;
        if target_flags & 0x200 != 0 || target_in_use > 0 {
            allowed = false;
        } else if record.flags & entry::VISITORS == 0 && visitor {
            let community = !chooser.residential && record.flags & entry::COMMUNITY != 0;
            if !community {
                allowed = matches!(target_category, 4 | 7) && self.visitor_has_hotel_key(me)?;
            }
        }
        if !fits_person(age, kind, record.flags) || !allowed {
            return Ok(None);
        }
        // 0x4763c5 copies as many as both have (the record always has
        // sixteen), so the rest stay as the last copy, or the game's
        // start, left them.
        let mut ads = self.world.advertisement_record.unwrap_or_default();
        for (ad, motive) in ads.iter_mut().zip(&record.motives) {
            *ad = Advertisement {
                personality: motive.personality as i16,
                minimum: motive.minimum,
                delta: motive.delta,
            };
        }
        // The entry is copied over the one record (0x4763c5) before its
        // check tree runs.
        self.world.advertisement_record = Some(ads);
        let resource = self
            .definition(self.world.objects[&entry.target].guid)?
            .resource;
        // A check tree ID below 0x100 names no file: the definition's tree
        // scope (vtable 0x666514, made at 0x43bcd5) resolves only
        // 0x100..=0x2328 (0x402154), so the lookup (0x401ffb) finds no tree
        // and the push fails (0x47484a to 0x4749a2), as for a tree the file
        // lacks.
        // So does a tree PushTree refuses (0x4748f8..0x474921: no
        // instructions, or kind 4 with a negative first argument).
        let found = record.test == 0
            || match self.program.tree(resource, record.test) {
                crate::program::Tree::Behavior(_, behavior) => {
                    crate::interpreter::can_push_behavior(
                        behavior,
                        &check_arguments(entry.join, record.test),
                    )
                }
                _ => false,
            };
        let allowed = if record.test != 0 && !found {
            // The synchronous run writes its mark above the top frame
            // (0x4749d9), fails to push a tree the file lacks (0x47484a),
            // pops the mark and runs the pop hook (0x474ada, 0x474ae5), and
            // returns false.
            if saved.is_none() {
                *saved = Some(self.checked_person(me)?.temps.clone());
            }
            self.refuse_sync_run_on(me)?;
            false
        } else if record.test != 0 {
            if saved.is_none() {
                *saved = Some(self.checked_person(me)?.temps.clone());
            }
            let tree = record.test;
            let args = check_arguments(entry.join, tree);
            self.interpreter()
                .call_as(
                    self.world,
                    me,
                    entry.target,
                    tree,
                    entry.target as i16,
                    &args,
                    args.len(),
                    TURN_BUDGET,
                    true,
                )
                .map_err(|fault| Trap::check_tree(None, tree, entry.target, fault))?
        } else {
            true
        };
        // The check tree may have moved either object: both rooms are read
        // after it (0x45852f, 0x458536), and the record itself is adjusted
        // (0x45853f).
        let room_of = |world: &sims_sim::World, id: u16| {
            world
                .objects
                .get(&id)
                .map(|o| o.data.get(data::ROOM).copied().unwrap_or(0))
                .ok_or_else(|| {
                    Trap::unsupported(format!(
                        "object {id} deleted by a check tree, whose room 0x45852f reads after it"
                    ))
                })
        };
        let mut ads = self.world.advertisement_record.unwrap_or(ads);
        if room_of(self.world, entry.target)? != room_of(self.world, me)? {
            ads[13].delta = ads[13].minimum.wrapping_neg();
        }
        self.world.advertisement_record = Some(ads);
        Ok(allowed.then_some(ads))
    }
}

impl Machine<'_, '_> {
    /// The check the pie menu runs on the entry the pointer reaches
    /// (0x48df28, from the menu window's handler at 0x51bb9e): 0x458319 on
    /// the entry's action with a context that 0x458293 makes with the
    /// byte 1, and the advertisement record as its output. So it is
    /// autonomy's check ([`Machine::autonomy_allows`]): the arguments 1,
    /// 0, 0, 0 (for the offer to join, whose word +0 is 1, 1, 1, its third
    /// argument and 0), a target whose data word 25 is above 0 fails, the
    /// entry's advertisements are copied over the one record, and the room
    /// rule applies. The person checked is the action's caller (0x45832e),
    /// which for the offer to join is the person the menu was listed on.
    /// Its temps are saved before the check tree and put back after it
    /// (0x4582dd).
    ///
    /// The action's flags are written as 0x458319 writes them: 8 cleared
    /// and 4 set; then, if the target's table has the action's entry, 8
    /// set if it passed and 0x10 by the person's object data word 50. The
    /// target is the action's interaction target (0x458300 through
    /// 0x435286). What 0x48df28 does with the result is the interface's:
    /// it scores the record for the entry (0x4214a1) and shows it.
    pub(crate) fn highlight(
        &mut self,
        action: &mut sims_formats::saved_objects::Interaction,
    ) -> Result<(), Trap> {
        action.flags = (action.flags & !checked::PASSED) | checked::RAN;
        let Some(target) = u16::try_from(action.target).ok().filter(|&t| t != 0) else {
            return Ok(());
        };
        let target = self.interaction_target(target)?;
        let menu = action.table_index as u32;
        let Some(table) = self.table(target)? else {
            return Ok(());
        };
        if find(table, menu).is_none() {
            return Ok(());
        }
        let me = self.caller(action)?;
        let person = self
            .checked_person(me)?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        let word = |index: usize| person.data.get(index).copied().unwrap_or(0);
        let (kind, age) = (word(person::KIND), word(person::AGE));
        let lot = self.world.globals.get(LOT).copied().unwrap_or(0);
        let chooser = Chooser {
            me,
            visitor: word(person::VISITOR) != 0,
            child: age != 0 && age < 18,
            dog: kind & 2 != 0,
            cat: kind & 4 != 0,
            kind,
            pets_outside: word(person::PETS_OUTSIDE) != 0,
            autonomy: word(person::AUTONOMY),
            residential: self.zoning(lot) == 1,
            vacation: false,
            community_or_vacation: false,
            vacation_filter: false,
            quarter: 0,
            constants: self.program.autonomy_constants(),
        };
        let entry = Entry {
            target,
            menu,
            attenuation: F32::ZERO,
            first: false,
            join: (action.join == JOINS).then_some(action.args[2]),
        };
        let mut saved = None;
        let allowed = self.autonomy_allows(&chooser, entry, &mut saved);
        self.put_back_temps(saved.map(|temps| (me, temps)))?;
        let passed = allowed?.is_some();
        let marked = self
            .checked_person(me)?
            .data
            .get(data::CHECKED)
            .is_some_and(|&w| w != 0);
        action.flags &= !(checked::PASSED | checked::MARKED);
        if passed {
            action.flags |= checked::PASSED;
        }
        if marked {
            action.flags |= checked::MARKED;
        }
        Ok(())
    }
}

/// An entry's attenuation by its code (0x475ec6): 0 the entry's own, 1
/// none, 2 to 4 the low, moderate and high constants (a visitor's own),
/// and any other code 0.02.
pub(crate) fn attenuation(constants: &Constants, visitor: bool, record: &Interaction) -> F32 {
    let set = if visitor {
        &constants.visitor_attenuation
    } else {
        &constants.attenuation
    };
    match record.attenuation_code {
        0 => F32::from_f32(record.attenuation),
        1 => F32::ZERO,
        code @ 2..=4 => set[code as usize - 2],
        _ => F32::from_bits(DEFAULT_ATTENUATION),
    }
}

/// Whether a person of `age` (person data word 58) and `kind` (word 65)
/// fits an interaction table entry's `flags` (0x458443 to 0x45848a).
fn fits_person(age: i16, kind: i16, flags: u32) -> bool {
    if age != 0 && age < 18 {
        flags & entry::NOT_CHILD == 0
    } else if kind & 2 != 0 {
        flags & entry::DOGS != 0
    } else if kind & 4 != 0 {
        flags & entry::CATS != 0
    } else {
        flags & entry::NOT_ADULT == 0
    }
}

/// The first entry of a table with a menu number (0x41f12c).
pub(crate) fn find(table: &InteractionTable, menu: u32) -> Option<&Interaction> {
    table
        .interactions
        .iter()
        .find(|interaction| interaction.string_index == menu)
}

/// The flags the check leaves on an action (0x458328, 0x458552): 4 always,
/// 8 when it passes, and 0x10 when the person's object data word 50 is
/// set afterwards.
pub(crate) mod checked {
    pub const RAN: u32 = 4;
    pub const PASSED: u32 = 8;
    pub const MARKED: u32 = 0x10;
}

/// The join word (+0) of the action that joins a person's running
/// interaction (0x41eed4); the check passes the join's arguments when the
/// word is exactly this (0x458372).
pub(crate) const JOINS: i32 = 1;

/// The temps a check saved before its first check tree (the context's
/// +0x1c and +0xa, 0x4584c5): whose they were, and what. They go back to
/// that person when the check's context ends (0x4582dd).
pub(crate) type SavedTemps = Option<(u16, sims_formats::inline_words::InlineWords)>;

impl Machine<'_, '_> {
    /// Object `id`, the person a check reads.
    pub(crate) fn checked_person(&self, id: u16) -> Result<&sims_sim::Object, Trap> {
        self.world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    /// Reads `(visitor, age, kind)` live from `caller`'s person data
    /// (words 32, 58 and 65), as 0x458319 reads them on every action check.
    fn checked_person_traits(&self, caller: u16) -> Result<(bool, i16, i16), Trap> {
        let person = self
            .checked_person(caller)?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        let word = |index: usize| person.data.get(index).copied().unwrap_or(0);
        Ok((
            word(person::VISITOR) != 0,
            word(person::AGE),
            word(person::KIND),
        ))
    }

    /// The GUID of the last registered object definition of type 0xd
    /// (0x43e21a), or 0 when the catalog has none.
    ///
    /// The original walks the definition registry's vector (+0x20,
    /// 0x43ac3a) and keeps the last matching definition's GUID in a static
    /// cache (0x6e4f5c, filled once while 0). Because neighborhood reload
    /// reregisters `Characters` definitions after the rest (0x43c228;
    /// [`crate::Program::characters`]), any type-0xd definition in
    /// `Characters` comes after non-`Characters` definitions. Complete
    /// Collection registers one such definition (`Token - Hotel Key`,
    /// 0x3ac022d6, in `ExpansionPack4.far::Tokens.iff`); dynamically
    /// created characters are people (type 2).
    fn hotel_key_guid(&self) -> u32 {
        let character =
            |object: &&sims_content::Object| self.program.characters.contains(&object.guid);
        self.catalog
            .objects
            .iter()
            .rev()
            .find(|o| o.kind == HOTEL_KEY_TYPE && character(o))
            .or_else(|| {
                self.catalog
                    .objects
                    .iter()
                    .rev()
                    .find(|o| o.kind == HOTEL_KEY_TYPE && !character(o))
            })
            .map_or(0, |o| o.guid)
    }

    /// Whether visitor `caller` holds a hotel-key token (kind 0, GUID from
    /// [`Machine::hotel_key_guid`], first matching token's signed count
    /// above 0) in the inventory of `caller`'s neighbor ID (person data
    /// word 31, +0x5ca), creating an empty inventory for that ID if none
    /// exists (0x42a8a1, 0x43e21a, 0x41f660, 0x41f721).
    fn visitor_has_hotel_key(&mut self, caller: u16) -> Result<bool, Trap> {
        let neighbor = self
            .checked_person(caller)?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data
            .get(person::NEIGHBOR)
            .copied()
            .unwrap_or(0);
        let guid = self.hotel_key_guid();
        Ok(self
            .find_inventory_token(neighbor, 0, guid)
            .is_some_and(|(_, count)| (count as i16) > 0))
    }

    pub(crate) fn checked_person_mut(&mut self, id: u16) -> Result<&mut sims_sim::Object, Trap> {
        self.world
            .objects
            .get_mut(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    /// The action's caller (+4), the person 0x458319 checks: an object of
    /// the lot that is a person.
    pub(crate) fn caller(
        &self,
        action: &sims_formats::saved_objects::Interaction,
    ) -> Result<u16, Trap> {
        u16::try_from(action.caller)
            .ok()
            .filter(|id| {
                self.world
                    .objects
                    .get(id)
                    .is_some_and(|o| o.person.is_some())
            })
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "an action's caller, object {}, is not a person on the lot",
                    action.caller
                ))
            })
    }

    /// The synchronous run's mark above the top frame of person `id`
    /// (0x4749d9) and its pop hook (0x474ae5), as a check tree the file
    /// lacks leaves them ([`Machine::refuse_sync_run`]).
    fn refuse_sync_run_on(&mut self, id: u16) -> Result<(), Trap> {
        if id == self.me {
            self.refuse_sync_run()?;
        } else {
            self.interpreter()
                .machine(self.world, id, 0, false)
                .refuse_sync_run()?;
        }
        Ok(())
    }

    /// Puts back the temps a check saved (0x4582dd), on the person they
    /// were saved from.
    pub(crate) fn put_back_temps(&mut self, saved: SavedTemps) -> Result<(), Trap> {
        if let Some((id, temps)) = saved {
            self.checked_person_mut(id)?.temps = temps;
        }
        Ok(())
    }

    /// The check of an action the player chose (0x458319 on a context
    /// that 0x4582ad makes with the byte 0, and no advertisements). It
    /// writes its result to the action's flags ([`checked`]). The person
    /// it checks is the action's caller (+4, 0x45832e), which must be a
    /// person on the lot; that is the person whose queue holds the
    /// action, but for the pie menu's offer to join, whose caller is the
    /// person the menu was listed on.
    ///
    /// 1. Flag 8 is cleared and flag 4 set. An action with no target, or
    ///    whose target's table has no entry with its menu number (the
    ///    first such entry is the one read), ends there.
    /// 2. The person's object data word 50 is cleared.
    /// 3. It fails if the target's data word 8 has bit 9 set. Unlike
    ///    autonomy's check, the target's data word 25 is not read.
    /// 4. The visitor rule and the rule by age and kind, as autonomy's
    ///    check ([`Machine::autonomy_allows`]): a visitor needs the
    ///    entry's flag 1, a lot that is not residential with the entry's
    ///    flag 0x20, or a target of category 4 or 7 together with the
    ///    hotel-key token in the caller's inventory (0x42a8a1, 0x43e21a,
    ///    0x41f660).
    /// 5. If it has not failed, the entry's check tree, if it has one,
    ///    decides: it runs synchronously on the person's stack with the
    ///    target as its stack object and the arguments 0, 0, 0, 0 (byte 0
    ///    and an action that does not join; the tree's ID follows). For
    ///    an action whose word +0 is 1 ([`JOINS`]) they are 0, 1, its
    ///    third argument (+0x18) and 0 (0x458372). The person's temps are
    ///    saved into `saved` first, with whose they are, if no temps were
    ///    saved yet; the caller puts them back ([`Machine::put_back_temps`],
    ///    0x4582dd). A tree the file lacks fails. An interface flag
    ///    (0x6e5134) would pass the action after its tree whatever the tree
    ///    returned; only interface code writes it, so it is taken to be
    ///    clear.
    /// 6. Flag 8 is set if it passed, and flag 0x10 is set or cleared by
    ///    whether the person's object data word 50 is set.
    ///
    /// With `menu`, the check is the pie menu's listing's: the check tree
    /// runs with the listing's state ([`crate::Interpreter`]'s `menu`),
    /// holding the action as step 1 left it, and the entries the tree adds
    /// (Add/Change Action String, 0x458789) are added to `menu`.
    pub(crate) fn check_chosen(
        &mut self,
        action: &mut sims_formats::saved_objects::Interaction,
        saved: &mut SavedTemps,
        menu: Option<&mut Vec<crate::orders::MenuEntry>>,
    ) -> Result<(), Trap> {
        action.flags = (action.flags & !checked::PASSED) | checked::RAN;
        let Some(target) = u16::try_from(action.target).ok().filter(|&t| t != 0) else {
            return Ok(());
        };
        if !self.world.objects.contains_key(&target) {
            return Err(Trap::invalid(format!(
                "a queued action's target, object {target}, is not there"
            )));
        }
        let Some(table) = self.table(target)? else {
            return Ok(());
        };
        let Some(record) = find(table, action.table_index as u32) else {
            return Ok(());
        };
        let record = record.clone();
        let caller = self.caller(action)?;
        self.checked_person_mut(caller)?.data[data::CHECKED] = 0;
        let (visitor, age, kind) = self.checked_person_traits(caller)?;
        let target_object = &self.world.objects[&target];
        let target_data = |index: usize| target_object.data.get(index).copied().unwrap_or(0);
        let (target_flags, target_category) =
            (target_data(data::FLAGS), target_data(data::CATEGORY));
        let lot = self.world.globals.get(LOT).copied().unwrap_or(0);
        let mut allowed = target_flags & 0x200 == 0;
        if allowed && record.flags & entry::VISITORS == 0 && visitor {
            let community = self.zoning(lot) != 1 && record.flags & entry::COMMUNITY != 0;
            if !community {
                allowed = matches!(target_category, 4 | 7) && self.visitor_has_hotel_key(caller)?;
            }
        }
        let fits = fits_person(age, kind, record.flags);
        let passed = if !allowed || !fits {
            false
        } else if record.test == 0 {
            true
        } else {
            if saved.is_none() {
                *saved = Some((caller, self.checked_person(caller)?.temps.clone()));
            }
            let resource = self.definition(self.world.objects[&target].guid)?.resource;
            match self.program.tree(resource, record.test) {
                // The synchronous run writes its mark above the top frame
                // (0x4749d9), fails to push a tree the file lacks
                // (0x47484a), pops the mark and runs the pop hook (0x474ae5),
                // and returns false. An ID below 0x100 names no
                // file in the definition's tree scope (0x402154 resolves
                // only 0x100..=0x2328), so its lookup (0x401ffb) fails the
                // same way.
                // So does a tree PushTree refuses (0x4748f8..0x474921: no
                // instructions, or kind 4 with a negative first argument).
                crate::program::Tree::Missing | crate::program::Tree::Primitive(_) => {
                    self.refuse_sync_run_on(caller)?;
                    false
                }
                crate::program::Tree::Behavior(_, behavior)
                    if !crate::interpreter::can_push_behavior(
                        behavior,
                        &menu_check_arguments(action, record.test),
                    ) =>
                {
                    self.refuse_sync_run_on(caller)?;
                    false
                }
                crate::program::Tree::Behavior(..) => {
                    let tree = record.test;
                    let args = menu_check_arguments(action, tree);
                    let checking = menu.is_some().then(|| {
                        std::cell::RefCell::new(crate::orders::Checking {
                            action: action.clone(),
                            added: Vec::new(),
                        })
                    });
                    let outer = self.interpreter();
                    let interpreter = crate::Interpreter {
                        menu: checking.as_ref().or(outer.menu),
                        ..outer
                    };
                    // The check runs at once (0x4749b5), which clears
                    // 0x6c4d6c for the run (0x474a37): outside a listing,
                    // Add/Change Action String names nothing and takes
                    // the true branch, as in autonomy's checks.
                    let passed = interpreter
                        .call_as(
                            self.world,
                            caller,
                            target,
                            tree,
                            target as i16,
                            &args,
                            args.len(),
                            TURN_BUDGET,
                            true,
                        )
                        .map_err(|fault| Trap::check_tree(None, tree, target, fault))?;
                    if let (Some(menu), Some(checking)) = (menu, checking) {
                        menu.extend(checking.into_inner().added);
                    }
                    passed
                }
            }
        };
        let marked = self
            .checked_person(caller)?
            .data
            .get(data::CHECKED)
            .is_some_and(|&w| w != 0);
        action.flags &= !(checked::PASSED | checked::MARKED);
        if passed {
            action.flags |= checked::PASSED;
        }
        if marked {
            action.flags |= checked::MARKED;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_join_entry_runs_its_check_with_a_second_argument_of_1() {
        assert_eq!(check_arguments(None, 0x1234), [1, 0, 0, 0, 0x1234]);
        assert_eq!(check_arguments(Some(0), 0x1234), [1, 1, 0, 0, 0x1234]);
        // The offer to join that the pie menu makes has its third argument
        // (0x4586c7), which the pointer's check passes on.
        assert_eq!(check_arguments(Some(7), 0x1234), [1, 1, 7, 0, 0x1234]);
    }
}
