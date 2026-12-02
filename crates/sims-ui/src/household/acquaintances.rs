//! Acquaintances, relations and the relationship list, and finding people's
//! person data by GUID.

use super::*;

/// What the relationship panel needs from outside the world: the
/// install's packs, the catalog's types and the autonomy tuning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Acquaintances {
    /// The autonomy tuning's friendship threshold (0x6c4398, read from
    /// the tuning: 50 in the original's capture), which the smiley needs.
    pub friendship: i32,
    /// The GUIDs of the neighborhood's characters: the types whose
    /// definition comes from its `Characters` folder. The original
    /// registers that folder with kind 1, which 0x43ba52 keeps in bits 2
    /// and 3 of the type's record (+0xb4); 0x423f30 tests for 4 there
    /// (`docs/decisions/20261115-household-selection-works-out-again-who-visitor.md`).
    pub characters: BTreeSet<u32>,
    /// Whether the Superstar pack is installed: the installed packs'
    /// mask (`[0x6e48bc]+0x66`) has its bit, 0x40 (0x51a7ea).
    pub superstar: bool,
    /// The interface's table of person types (0x6f2698), by GUID, in its
    /// order: each person definition (`OBJD` type 2) in the definition
    /// registry's order at startup (0x4e8b3d walks the registry's vector
    /// with 0x43ac3a), a GUID's first place kept (0x4e9753 finds the
    /// first). The relationship panel lists only people in it, and breaks
    /// its last tie by their place (0x4e9e80, 0x4ea035). A person type
    /// made while the game runs is appended after these
    /// ([`Acquaintances::portrait_place`]).
    pub portraits: Vec<u32>,
}

impl Acquaintances {
    /// The bit of the Superstar pack in the installed packs' mask.
    pub const SUPERSTAR: u8 = 0x40;

    /// Reads the characters from `catalog` as `index` mounts them (each
    /// GUID's definition, the one it resolves to), and the Superstar
    /// pack from `expansions`.
    pub fn read(index: &Index, catalog: &Catalog, expansions: Expansions, friendship: i32) -> Self {
        let characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();
        let mut portraits = Vec::new();
        for object in &catalog.objects {
            if object.kind == PERSON_KIND && !portraits.contains(&object.guid) {
                portraits.push(object.guid);
            }
        }
        Self {
            friendship,
            characters,
            superstar: expansions.contains(Self::SUPERSTAR),
            portraits,
        }
    }

    /// A person type's place in the interface's table of person types
    /// (0x4e9753), or None when it is not there (-1).
    ///
    /// Types made while the game runs (`world.characters.made`) come
    /// after the startup ones, in the order made: making one appends it
    /// (0x4265fd → 0x4e8a3a, which walks the registry again and appends
    /// each person GUID the table lacks, 0x4e8add, and then only the new
    /// type is missing). The GUID does not give that order: two types
    /// made in one tick can have descending GUIDs.
    pub fn portrait_place(&self, world: &World, guid: u32) -> Option<usize> {
        if let Some(place) = self.portraits.iter().position(|&other| other == guid) {
            return Some(place);
        }
        world
            .characters
            .made
            .keys()
            .filter(|other| !self.portraits.contains(other))
            .position(|&other| other == guid)
            .map(|place| self.portraits.len() + place)
    }
}

/// The `OBJD` type of a person (definition +0x12, 0x4e8b6a).
pub(super) const PERSON_KIND: u16 = 2;

/// A person in the relationship panel: what 0x4ea042 reads of the
/// selected Sim's relationship row toward them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relation {
    /// The GUID of the person's type, for their faces.
    pub guid: u32,
    /// Their neighbor record's ID.
    pub id: i16,
    /// The row's value 0 (the daily relationship, the top bar) and value
    /// 2 (the lifetime one, the bottom bar), each -100 to 100.
    pub daily: i32,
    pub lifetime: i32,
    /// Whether both have a daily relationship of at least the
    /// friendship threshold toward each other: the smiley.
    pub friends: bool,
    /// Whether the row's value 1, and its value 3, are set: the pink
    /// heart is drawn for the first and the red one for the second.
    /// Between the married Goths value 1 is 1.
    pub pink_heart: bool,
    pub red_heart: bool,
    /// Whether their person data word 81 is set: the Superstar button's
    /// list (0x4e9f22). Superstar keeps a person's fame there.
    pub star: bool,
    /// Whether they belong to the selected Sim's family (person data
    /// word 61, [`sims_sim::neighbors::FAMILY`]): the family button's
    /// list.
    pub family: bool,
    /// Zodiac sign shown in the Relationships card balloon (`0x528c6d..0x528cac`):
    /// `0` for none, else `1..=12`.
    pub sign: u8,
    /// Family ID whose surname `0x4e9af8` appends (`data[32] != 0 && data[32] != 4
    /// && data[61] != 0`), if any.
    pub surname_family: Option<i16>,
    /// Family surname resolved via [`Snapshot::with_relation_surnames`], empty
    /// when none.
    pub surname: String,
}

/// Finds the first live person of type `guid` in person-registry order
/// (`0x4e9608`: scans `[registry + 0x84]` = `world.people` and returns `None`
/// on a miss). Falls back to `world.objects` only when `world.people` is empty
/// (for synthetic worlds that never populate the person registry).
pub fn first_person_for_guid(world: &World, guid: u32) -> Option<&sims_sim::Object> {
    if !world.people.is_empty() {
        return world
            .people
            .iter()
            .filter_map(|id| world.objects.get(id))
            .find(|o| o.guid == guid && o.person.is_some());
    }
    world
        .objects
        .values()
        .find(|o| o.guid == guid && o.person.is_some())
}

/// The people `guid`'s Sim has a relationship with, in the relationship
/// panel's order: 0x4e9deb lists the neighbor records, in slot order,
/// that the Sim's own record (the first of its type) has a row toward,
/// and 0x4e9fad sorts them: the household's members first, then people on
/// the lot, then by the daily relationship, highest first, then by their
/// place in the interface's table of person types (0x4ea035 compares the
/// places 0x4e9753 gave, [`Acquaintances::portrait_place`]). A record
/// whose type is not in that table is left out (0x4e9e8c).
///
/// **Not ported:** 0x4e9deb's test of each record (0x423f30, and words
/// of the person on the lot), so a record the original leaves out may be
/// listed. Two records of one type tie completely; the port keeps them
/// in slot order, the original's sort (0x4eb3d1) is not stable.
/// Person data word 32: whether the person lives on the lot. A 6 keeps
/// anyone in the relationship panel (0x4e9eae); what a 6 stands for is
/// not known.
pub(super) const VISITOR: usize = 32;
pub(super) const LISTED_ANYWAY: i16 = 6;
/// Person data word 81: the Superstar button lists those with it set
/// (0x4e9f2a).
pub(super) const FAME: usize = 81;

/// A person's data as the relationship panel reads it (0x4ea662): the
/// first person on the lot of the record's type, in the lot's people
/// order (0x4e9608 walks the lot's people for the first of the GUID),
/// or else the first record of the type.
pub(super) fn pick_title(
    titles: &BTreeMap<i16, Vec<[String; 2]>>,
    career: i16,
    level: i32,
    female: bool,
) -> Option<&str> {
    let [man, woman] = titles.get(&career)?.get(usize::try_from(level).ok()?)?;
    Some(if female && !woman.is_empty() {
        woman
    } else {
        man
    })
}

/// Resolves a person's data words for `guid` as `0x4ea662` does: the first
/// live person on the lot (`0x4e9608`), falling back to the first neighbor
/// record (`0x4ea192`).
pub fn person_data_for_guid(world: &World, guid: u32) -> Option<&[i16]> {
    first_person_for_guid(world, guid)
        .and_then(|o| o.person.as_ref())
        .map(|p| p.data.as_slice())
        .or_else(|| world.neighbors.first_of(guid).map(|r| r.data.as_slice()))
}

fn person_data(world: &World, guid: u32) -> Option<&[i16]> {
    person_data_for_guid(world, guid)
}

/// The person `guid`'s Sim's relationship list starts with, in the
/// panel's order ([`relations`]): what a `rel` dialog icon shows
/// (0x436762..0x4367ae takes the first of 0x4e9deb's sorted list).
pub fn first_relation(
    world: &World,
    guid: u32,
    members: &[u32],
    known: &Acquaintances,
) -> Option<u32> {
    relations(world, guid, members, known)
        .first()
        .map(|relation| relation.guid)
}

pub(super) fn relations(
    world: &World,
    guid: u32,
    members: &[u32],
    known: &Acquaintances,
) -> Vec<Relation> {
    let friendship = known.friendship;
    let neighbors = &world.neighbors;
    let Some(viewer) = neighbors.first_of(guid) else {
        return Vec::new();
    };
    let family = viewer.data.get(sims_sim::neighbors::FAMILY).copied();
    let on_lot = |guid: u32| {
        world
            .objects
            .values()
            .any(|o| o.guid == guid && o.person.is_some())
    };
    let mut listed = Vec::new();
    for record in neighbors.slots.iter().flatten() {
        if record.id == viewer.id {
            continue;
        }
        // 0x4e9e9b..0x4e9ed8: a person the panel lists is a neighborhood
        // character of a family, or anyone whose word 32 is 6. Their data
        // is the person's on the lot, or else the first record's.
        let data = person_data(world, record.guid).unwrap_or_default();
        let word = |n: usize| data.get(n).copied().unwrap_or(0);
        let anyway = word(VISITOR) == LISTED_ANYWAY;
        if !anyway
            && (!known.characters.contains(&record.guid) || word(sims_sim::neighbors::FAMILY) == 0)
        {
            continue;
        }
        // As the original (0x4e9e77..0x4e9f69), a record stands for its
        // type: its GUID gives a person (0x4e9753), and the row asked for
        // is toward that person's record, the first of the type
        // (0x4ea192). So a second record of a type is listed with the
        // first's row, or not at all where only it has a row; 0x4ea042
        // reads friendship between the first records too.
        let Some(place) = known.portrait_place(world, record.guid) else {
            continue;
        };
        let Some(target) = neighbors.first_of(record.guid) else {
            continue;
        };
        let Some(row) = viewer.row(i32::from(target.id)) else {
            continue;
        };
        let value = |n: usize| row.values.get(n).copied().unwrap_or(0);
        if row.values.is_empty() {
            continue;
        }
        let fam_word = word(sims_sim::neighbors::FAMILY);
        let person_type = word(VISITOR);
        let surname_family =
            (person_type != 0 && person_type != 4 && fam_word != 0).then_some(fam_word);
        let relation = Relation {
            guid: record.guid,
            id: record.id,
            daily: value(0).clamp(-100, 100),
            lifetime: value(2).clamp(-100, 100),
            friends: sims_sim::neighbors::mutual_friends(viewer, target, friendship),
            pink_heart: value(1) != 0,
            red_heart: value(3) != 0,
            star: word(FAME) != 0,
            family: family.is_some()
                && record.data.get(sims_sim::neighbors::FAMILY).copied() == family,
            sign: relation_zodiac(data),
            surname_family,
            surname: String::new(),
        };
        let order = (
            !members.contains(&record.guid),
            !on_lot(record.guid),
            std::cmp::Reverse(value(0)),
            place,
        );
        listed.push((order, relation));
    }
    listed.sort_by_key(|a| a.0);
    listed.into_iter().map(|(_, r)| r).collect()
}
