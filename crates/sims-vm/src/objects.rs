//! Load step 6e: reading a house's saved objects onto the cleared lot
//! (0x449c5e, 0x43fe0a).
//!
//! The original does not copy saved objects into place. It first
//! constructs every object the file lists, as the factory would, and
//! registers it under its saved ID. Then it reads each object's saved
//! fields into what the constructor made. So what the lot holds afterwards
//! is partly the constructor's doing:
//!
//! - An object has as many attributes as its definition asks for, and never
//!   fewer than 8 (0x43189d). The saved ones fill the front and the rest
//!   stay zero.
//! - It has one slot for its tile and one for each object its definition
//!   says it can hold (0x431aaf). A person has five more (0x45962b). A save
//!   with fewer slots does not shrink that (0x4344d3).
//! - A person's constructor builds its skeleton, attaches the person to
//!   its neighborhood record, and may give it default interests and
//!   personality. The skeleton and the defaults draw from the C runtime's
//!   random stream. The saved person data then replaces the defaults, so
//!   the draws are what is left of them.
//!
//! Ported from the old prototype's `import_saved_storage_inner`
//! (legacy-final:crates/sims-content/src/save_storage.rs), `Object::construct`
//! and `Object::construct_person` (legacy-final:crates/sims-vm/src/construction.rs),
//! `initialize_with_constants`
//! (legacy-final:crates/sims-content/src/character_loading.rs), `WiggleState::new`
//! (legacy-final:crates/sims-sim/src/pose/skeleton.rs), and `default_traits`,
//! `attach_person_neighbor` and `persistent_person_fields`
//! (legacy-final:crates/sims-vm/src/person_factory.rs and loading.rs).
//!
//! For the Goth house the result was compared with a capture of the
//! original taken when the read returns; `docs/decisions/` says what was
//! equal.

use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use sims_content::{People, Skeleton};
use sims_core::CrtRng;
use sims_formats::saved_objects::{Frame, Instance, Objects, Slot};
use sims_sim::neighbors::Neighbors;
use sims_sim::{CowBox, Object, World};
use std::collections::{BTreeMap, BTreeSet};

/// What [`Interpreter::read_objects`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRead {
    /// The IDs read, in the file's order.
    pub objects: Vec<u16>,
    /// How many numbers the people's constructors drew from the C
    /// runtime's random stream.
    pub draws: u32,
}

/// Definition words the constructors read.
mod word {
    pub const TYPE: usize = 9;
    pub const ATTRIBUTES: usize = 58;
    pub const DYNAMIC_SPRITES: usize = 65;
}

/// The slots a person has besides its tile slot and its definition's own:
/// a carried object, the head, and three more (0x45962b).
pub(crate) const PERSON_SLOTS: usize = 5;

/// The words of a person's data. Saves before ObjM version 0x47 hold the
/// first 80.
pub(crate) const PERSON_WORDS: usize = 256;

/// The person data words that hold interests, which decide whether the
/// constructor makes defaults (0x45962b).
pub(crate) const INTERESTS: std::ops::RangeInclusive<usize> = 46..=53;

/// A registry word with countdown -1 and no flags: what registration
/// gives a new object (0x4434cd).
const REGISTERED: i32 = 0xffff;

/// The person data words a new person's default interests and
/// personality go into, in the order they are made, with how many of each
/// category (low, middle, high) the words of a group may take (0x459a9c).
const TRAITS: [(&[usize], [u8; 3]); 2] = [
    (&[46, 47, 48, 49, 50, 51, 52, 53, 54, 55], [4, 3, 3]),
    (&[13, 14, 16, 20, 26], [1, 2, 2]),
];

/// A counting view of the C runtime's random stream.
pub(crate) struct Draws<'a> {
    pub stream: &'a mut CrtRng,
    pub count: u32,
}

impl Draws<'_> {
    pub(crate) fn next(&mut self) -> u16 {
        self.count += 1;
        self.stream.next_u15()
    }

    /// Building one skeleton's bones (0x598a6e, 0x595d65). Each bone gets
    /// four noise records of two random words and a random gradient, which
    /// is 32 draws, since a word is two draws and a gradient two words. A
    /// bone whose wiggle scale is not 1 then has its four gradients made
    /// again at that scale: 16 more. The records are for animation, which
    /// is not modeled, so only the draws are kept.
    pub(crate) fn skeleton(&mut self, scales: &[i32]) {
        for &scale in scales {
            for _ in 0..if scale == 1 { 32 } else { 48 } {
                self.next();
            }
        }
    }

    /// A new person's default interests and personality (0x459a9c): ten
    /// interest words, then five personality words ([`TRAITS`]). Each
    /// takes a category (low, middle or high) that still has room,
    /// drawing again while the drawn one is full, and then one more draw
    /// for its value: 0 to 3 for low, 4 to 6 for middle, 7 to 10 for high,
    /// times 100. Returns each word with its value, in order.
    ///
    /// Ported from the old prototype's `default_traits`
    /// (legacy-final:crates/sims-vm/src/person_factory.rs), which compared it
    /// with the original's code run alone.
    pub(crate) fn default_traits(&mut self) -> Vec<(usize, i16)> {
        let mut traits = Vec::new();
        for (fields, mut room) in TRAITS {
            for &field in fields {
                let category = loop {
                    let category = usize::from(self.next() % 3);
                    if room[category] > 0 {
                        room[category] -= 1;
                        break category;
                    }
                };
                let draw = self.next();
                let value = match category {
                    0 => draw % 4,
                    1 => draw % 3 + 4,
                    _ => draw % 4 + 7,
                };
                traits.push((field, (value * 100) as i16));
            }
        }
        traits
    }
}

/// The types whose saved attributes may outnumber what their constructor
/// allocates (0x43df98, 0x43dfa3, 0x43dfae and 0x43dfb9, read at
/// 0x43fe49): the house read lets each of these grow its attribute array to
/// the saved count. The last two only when the configuration's expansions
/// byte (`[0x6e48bc]+0x66`, the mask global 20 is set from) has Unleashed's
/// bit, 0x20; without it both slots hold the first type (0x43fe9d).
const GROWN: [u32; 4] = [0x3C08_965F, 0x7FD9_6B54, 0x4A70_DF92, 0x7BEA_0977];

/// Whether the house read lets type `guid` grow its attribute array.
fn grows(guid: u32, expansions: i16) -> bool {
    let types = if expansions & 0x20 != 0 { 4 } else { 2 };
    GROWN[..types].contains(&guid)
}

/// The first house file version whose read touches the registration's
/// word after the object's own read (0x440103).
const REGISTRY_WORD_VERSION: u32 = 0x36;

/// The registry word a saved object leaves its registration with
/// (0x440103..0x440155). From version 0x36 the house read asks a type
/// it does not let grow for its saved word (0x464960). A type in
/// `GROWN` saved none: the read sets flag 1 on the word registration
/// gave it instead (`entry |= 0x10000`), and the scheduler runs only
/// objects with that flag, so the placeholders run from their first
/// update (lot 21 of `goth-downtown-date-outfit-20261127` removes its 27
/// in seg2l's second update). Before version 0x36 nothing is read or set.
///
/// The read of the word (0x464960) is not bounded by the record: the bit
/// reader (0x4645a8, 0x4646b3) goes on into whatever follows. A record of
/// another type that ends before its word (fewer than 8 bits left, so
/// [`Instance::registry_word`] is None) reads its padding, which the writer
/// zeroes (0x46474e): a 0 bit is the field encoding of 0, so the word is 0
/// (countdown 0, no flags). A record with no bit left, or a padding bit of
/// 1, reads on past its end; that fails. Verified against the disassembly;
/// no save the original wrote has such a record.
fn registry_word(saved: &Instance, expansions: i16, version: u32) -> Result<i32, Trap> {
    if version >= REGISTRY_WORD_VERSION && grows(saved.guid, expansions) {
        return Ok(REGISTERED | 0x1_0000);
    }
    if let Some(word) = saved.registry_word {
        return Ok(word);
    }
    let at = saved.consumed_bits;
    let padding = saved
        .record
        .get(at / 8)
        .map(|byte| (byte >> (7 - at % 8)) & 1);
    match padding {
        Some(0) => Ok(0),
        _ => Err(Trap::unsupported(format!(
            "object {}'s record ends before its scheduler word with no zero padding bit; the \
             original's read (0x464960) goes on past the record",
            saved.id
        ))),
    }
}

impl Interpreter<'_> {
    /// Load step 6e with no captured frame arena bits. See
    /// [`Interpreter::read_objects_with_frame_tree_bits`].
    pub fn read_objects(
        &self,
        world: &mut World,
        saved: &Objects,
        people: &People,
    ) -> Result<SavedRead, Fault> {
        self.read_objects_with_frame_tree_bits(world, saved, people, &BTreeSet::new())
    }

    /// Load step 6e: reads a house's saved objects onto the lot (0x449c5e).
    /// The lot must hold no objects: the original clears it first.
    ///
    /// Every object is constructed and registered under its saved ID, at
    /// the end of the registration list, in the file's order (0x43fe0a,
    /// 0x4434cd). Then it takes its saved fields: position, attributes,
    /// temps, data, thread, relationships, slots, sprite flags, and the
    /// scheduler word. See the module documentation for what the
    /// constructor leaves. An object whose type already has an instance
    /// list is appended to it. A tile of a multi-tile object is appended
    /// to its lead tile's list in [`World::next_parts`] (0x423223,
    /// 0x4228a9).
    ///
    /// `people` supplies what constructing a person needs: its skeleton
    /// and its neighborhood record. Constructing a person:
    ///
    /// 1. Reads the skeleton's file if the game has not read it yet
    ///    ([`World::skeleton_files`]), which builds every skeleton in the
    ///    file, and then builds the person's own copy.
    /// 2. Attaches the person to the neighborhood record of its type. The
    ///    record's interests are copied to the person if the record holds
    ///    person data.
    /// 3. If every interest word is then below 11, makes default interests
    ///    and personality.
    ///
    /// Steps 1 and 3 draw from [`World::crt_rng`]. Nothing else of the
    /// person's graphics is modeled.
    ///
    /// On an error the lot is unchanged. These fail: a lot that holds
    /// objects; an object or a multi-tile lead without a definition; saved
    /// attributes beyond what the constructor allocates, for a type the
    /// house read does not let grow (`GROWN`); a person type with
    /// no skeleton in `people`; a person with no neighborhood record,
    /// for which the original makes one; and a person whose saved
    /// animator the restore does not port (`crate::restore`), among them
    /// every person whose type's scripts did not change since the save,
    /// which load step 13 does not reset.
    ///
    /// Each person's animator is restored as far as the simulation reads
    /// it (`crate::restore`): what differs from
    /// [`sims_sim::animator::LOADED`] goes into [`World::animators`], and
    /// the pose its saved layers left in the skin into
    /// [`World::held_poses`].
    ///
    /// A person saved part way through a route keeps only the number of
    /// its route contexts; the load makes that many, each as its default
    /// constructor makes it
    /// (`crate::routing::slot::loaded_context`, 0x460443), and the
    /// first run of the route's steps pops it (0x45ae71). A negative
    /// count fails.
    ///
    /// Not modeled: object flags (the constructor sets 0x200 and the read
    /// 0x80), the count
    /// of queued interactions the game keeps, and graphics for objects
    /// that have their own (definition byte 0xcc bit 0), which fail.
    ///
    /// An object whose record has no scheduler word: see `registry_word`
    /// (verified against the disassembly).
    ///
    /// **Kept**: that the game has read no skeleton file before its first
    /// load but those of [`READ_BEFORE_THE_FIRST_LOAD`]. The skeleton
    /// file read (0x598af7, through 0x59f107, 0x59f087 and 0x59fa98) is
    /// reached from 0x59f844, which two code paths call (0x5843b6 and
    /// 0x587194, the latter a virtual method); when they first run before
    /// a load cannot be settled from the disassembly alone and needs a
    /// breakpoint on 0x598af7 in a live run.
    ///
    /// At 0x4750f0 the native loader allocates the stack arena and at
    /// 0x4750fc clears its first four bytes. For each saved frame,
    /// 0x4746e4/0x4746e8 ORs the old high bit into the word read from ObjM.
    /// `frame_tree_bits` supplies the set bits from such an arena as
    /// (saved object ID, zero-based frame index). Other arena bits are
    /// taken as zero. The first frame's arena bit is always zero, so a
    /// captured bit on frame 0 fails. That rule is for captured residue
    /// only: a saved tree word that itself has bit 15 set is read as it
    /// is (0x4746e8), as the native reader does. The native writer masks
    /// the bit (0x4746c0), so a save the original wrote has none.
    pub fn read_objects_with_frame_tree_bits(
        &self,
        world: &mut World,
        saved: &Objects,
        people: &People,
        frame_tree_bits: &BTreeSet<(u16, usize)>,
    ) -> Result<SavedRead, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        if let Some((&id, _)) = world.objects.first_key_value() {
            return Err(fail(
                id,
                Trap::unsupported("reading saved objects onto a lot that holds objects".into()),
            ));
        }
        let mut crt = world.crt_rng;
        let mut registry = SavedPersonRegistry {
            draws: Draws {
                stream: &mut crt,
                count: 0,
            },
            files: world.skeleton_files.clone(),
            loaded_skeletons: world.loaded_indexed_skeletons.clone(),
            loaded_suits: world.loaded_indexed_suits.clone(),
            loaded_suit_bones: world.loaded_indexed_suit_bones.clone(),
            loaded_suit_catalogs: world.loaded_indexed_suit_catalogs.clone(),
            runtime_added_suits: world.runtime_added_suits.clone(),
        };
        let expansions = world.globals.get(20).copied().unwrap_or(0);
        let mut objects = BTreeMap::new();
        let mut order = Vec::new();
        // Pass 1: construct every object in saved file order (`0x45962b` ->
        // `0x58838b` -> `0x5a0384` skeleton resolution + default traits).
        for &id in &saved.order {
            let Some(instance) = saved.instances.get(&id) else {
                continue;
            };
            let object = self
                .construct_saved(
                    instance,
                    people,
                    &world.neighbors,
                    &mut registry,
                    expansions,
                    saved.version,
                )
                .map_err(|trap| fail(id, trap))?;
            if objects.insert(id, object).is_some() {
                return Err(fail(id, Trap::invalid("a saved ID is listed twice".into())));
            }
            order.push(id);
        }
        // Pass 2: bind every saved person's serialized appearance slots
        // (`0x591ab4..0x591aff` -> `0x583541`), dirty portrait on non-empty
        // saved head (`0x591b01..0x591b58` -> `0x4eb0eb`), and bind saved
        // accessories (`0x591b66..0x591bf8` -> `0x583541`) in saved order.
        let mut person_outfits = BTreeMap::new();
        let mut dirtied_portraits = Vec::new();
        for &id in &order {
            let object = &objects[&id];
            let Some(person) = object.person.as_ref() else {
                continue;
            };
            let mut outfit = sims_sim::PersonOutfit::new();
            outfit.initialized = true;
            // 0x591acc / 0x591ad7 deserialize the saved head strings into the
            // live head slot BEFORE `0x591ae2` checks the `GROWN` flag, and
            // `0x591b01..0x591b53` compares those deserialized strings against
            // empty (`""`, `""`) regardless of whether `0x583541` was skipped
            // or failed lookup.
            if !person.appearance[8].is_empty() || !person.appearance[9].is_empty() {
                dirtied_portraits.push(object.guid);
            }
            // 0x4400ef -> 0x45cf79 -> 0x591ae2 / 0x591bdc: for the special
            // types in `GROWN`, native loading sets the flag passed into
            // `cTSPerson::Read`, skipping saved appearance and accessory
            // attachment (`0x583541`).
            if grows(object.guid, expansions) {
                person_outfits.insert(id, outfit);
                continue;
            }
            let mut bind =
                |suit: &str, texture: &str, next_order: &mut u64| -> Option<sims_sim::BoundSlot> {
                    if suit.is_empty() {
                        return None;
                    }
                    // 0x591af3 / 0x591bf3 pass serialized names directly to
                    // `0x5a044d` -> `0x5a27f2` (byte-exact, no case folding).
                    let mut reg = crate::people::RegistryMut {
                        loaded_skeletons: &mut registry.loaded_skeletons,
                        loaded_suits: &mut registry.loaded_suits,
                        loaded_suit_bones: &mut registry.loaded_suit_bones,
                        loaded_suit_catalogs: &mut registry.loaded_suit_catalogs,
                        runtime_added_suits: &mut registry.runtime_added_suits,
                        draws: &mut registry.draws,
                        files: &mut registry.files,
                    };
                    let alloc_order = |next_order: &mut u64| {
                        let seq = (*next_order).max(1);
                        *next_order = seq.saturating_add(1);
                        seq
                    };
                    match crate::people::resolve_suit_into(people, suit, &mut reg) {
                        crate::people::ResolvedSuit::Found(has_head, catalog) => {
                            Some(sims_sim::BoundSlot {
                                suit: suit.to_owned(),
                                texture: texture.to_owned(),
                                has_head: Some(has_head),
                                order: alloc_order(next_order),
                                catalog,
                            })
                        }
                        crate::people::ResolvedSuit::Missing => None,
                        crate::people::ResolvedSuit::Unknown => Some(sims_sim::BoundSlot {
                            suit: suit.to_owned(),
                            texture: texture.to_owned(),
                            has_head: None,
                            order: alloc_order(next_order),
                            catalog: None,
                        }),
                    }
                };
            // 0x591a52..0x591aff: 5 slot pairs in exact native order:
            // body [0..2], body_alt [2..4], extra_left [4..6], extra_right [6..8], head [8..10].
            outfit.body = bind(
                &person.appearance[0],
                &person.appearance[1],
                &mut outfit.next_attachment_order,
            );
            outfit.body_alt = bind(
                &person.appearance[2],
                &person.appearance[3],
                &mut outfit.next_attachment_order,
            );
            outfit.extra_left = bind(
                &person.appearance[4],
                &person.appearance[5],
                &mut outfit.next_attachment_order,
            );
            outfit.extra_right = bind(
                &person.appearance[6],
                &person.appearance[7],
                &mut outfit.next_attachment_order,
            );
            outfit.head = bind(
                &person.appearance[8],
                &person.appearance[9],
                &mut outfit.next_attachment_order,
            );
            // 0x591b66..0x591bf8: bind each serialized accessory via 0x583541
            // (byte-exact); only successfully bound entries attach to `[ebx + 0x274]`.
            for acc in &person.accessories {
                if let Some(bound) =
                    bind(&acc.name, &acc.binding, &mut outfit.next_attachment_order)
                {
                    outfit.accessories.push(bound);
                }
            }
            person_outfits.insert(id, outfit);
        }
        for &(id, index) in frame_tree_bits {
            if index == 0 {
                return Err(fail(
                    id,
                    Trap::invalid("0x4750fc clears the first frame's arena tree bit".into()),
                ));
            }
            let frame = objects
                .get_mut(&id)
                .and_then(|object| object.stack.get_mut(index))
                .ok_or_else(|| {
                    fail(
                        id,
                        Trap::invalid(format!("no saved frame at index {index}")),
                    )
                })?;
            frame.tree |= Frame::TREE_FLAG;
        }
        let next_parts = link_parts(&objects, &order).map_err(|(id, trap)| fail(id, trap))?;
        // Each person's animator, as its read restores it (0x5918ba) and
        // the person's reset in load step 13 leaves it.
        let mut animators = BTreeMap::new();
        let mut held_poses = BTreeMap::new();
        let mut base_layers = BTreeMap::new();
        let mut moved = BTreeMap::new();
        for &id in &order {
            let restored = self
                .restore_animator(
                    world,
                    people,
                    id,
                    &objects[&id],
                    world.ticks,
                    world.changed_types.contains(&objects[&id].guid),
                )
                .map_err(|trap| fail(id, trap))?;
            if let Some(a) = restored.animator {
                animators.insert(id, a);
            }
            if let Some(held) = restored.held {
                held_poses.insert(id, held);
            }
            if let Some(base) = restored.base {
                base_layers.insert(id, base);
            }
            moved.insert(id, restored.moved);
        }
        // Each person's route contexts: as many as the save counts, each
        // as the load makes it (0x460443). A negative count, which the
        // original's resize would take as erasing before the start, fails.
        let mut contexts = BTreeMap::new();
        for &id in &order {
            let Some(person) = objects[&id].person.as_ref() else {
                continue;
            };
            let frames = usize::try_from(person.routing_frames).map_err(|_| {
                fail(
                    id,
                    Trap::unsupported(format!(
                        "the person's saved route context count is {} (0x460443)",
                        person.routing_frames
                    )),
                )
            })?;
            if frames != 0 {
                contexts.insert(id, vec![crate::routing::slot::loaded_context(); frames]);
            }
        }
        let SavedPersonRegistry {
            draws,
            files,
            loaded_skeletons,
            loaded_suits,
            loaded_suit_bones,
            loaded_suit_catalogs,
            runtime_added_suits,
        } = registry;
        let count = draws.count;
        world.crt_rng = crt;
        world.skeleton_files = files;
        world.loaded_indexed_skeletons = loaded_skeletons;
        world.loaded_indexed_suits = loaded_suits;
        world.loaded_indexed_suit_bones = loaded_suit_bones;
        world.loaded_indexed_suit_catalogs = loaded_suit_catalogs;
        world.runtime_added_suits = runtime_added_suits;
        world.person_outfits.extend(person_outfits);
        for guid in dirtied_portraits {
            world.portraits.remove(&guid);
            world.dirty_portraits.insert(guid);
        }
        for &id in &order {
            if let Some(instances) = world.instances.get_mut(&objects[&id].guid) {
                instances.push(id);
            }
        }
        world.objects = objects.into();
        world.order = order.clone();
        world.people = world.registered_people();
        world.next_parts = next_parts.into();
        world.animators.extend(animators);
        // Each person read gets a new body node, at the identity
        // (0x5a0646): the save holds word 85 but no applied scale.
        for &id in &order {
            world.reset_body_scale(id);
        }
        world.held_poses.extend(held_poses);
        world.base_layers.extend(base_layers);
        for (id, bones) in moved {
            Self::note_moved(world, id, bones);
        }
        for (id, contexts) in contexts {
            world.routing.routes.entry(id).or_default().contexts = contexts;
        }
        raise_action_serial(world, &[]);
        Ok(SavedRead {
            objects: order,
            draws: count,
        })
    }

    /// Constructs one saved object and reads its saved fields into it.
    fn construct_saved(
        &self,
        saved: &Instance,
        people: &People,
        neighbors: &Neighbors,
        registry: &mut SavedPersonRegistry<'_>,
        expansions: i16,
        version: u32,
    ) -> Result<Object, Trap> {
        let definition = self
            .catalog
            .object(saved.guid)
            .ok_or_else(|| Trap::invalid(format!("no definition for GUID 0x{:08X}", saved.guid)))?;
        let words = self
            .program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "the program does not hold the definition of GUID 0x{:08X}",
                    saved.guid
                ))
            })?;
        let person = words[word::TYPE] == 2;
        if person != saved.person.is_some() {
            return Err(Trap::invalid(
                "the save and the definition disagree on whether this is a person".into(),
            ));
        }
        if words[102] & 1 != 0 && !person {
            return Err(Trap::unsupported(
                "an object with graphics of its own (definition byte 0xcc bit 0); its \
                 constructor is not ported"
                    .into(),
            ));
        }
        // The base constructor (0x43189d).
        let attributes = usize::try_from(words[word::ATTRIBUTES]).unwrap_or(0).max(8);
        let sprites = usize::try_from(words[word::DYNAMIC_SPRITES]).map_err(|_| {
            Trap::invalid(format!(
                "negative dynamic sprite count {}",
                words[word::DYNAMIC_SPRITES]
            ))
        })?;
        let containers = self
            .program
            .containers(definition.resource, definition.chunk);
        let slots = 1 + containers + if person { PERSON_SLOTS } else { 0 };
        if person {
            construct_person(saved.guid, people, neighbors, registry)?;
        }
        // The read (the object's function at vtable offset 0x7c, 0x4342ae).
        // From version 0x18 the saved attribute count comes first; when it
        // is larger than the array, the array is made that long, zeroed and
        // read whole if the house read asks for it (0x434345), and the
        // house read (0x4400a7) asks only for the types in `GROWN`.
        let attributes = if saved.attributes.len() > attributes {
            if !grows(saved.guid, expansions) {
                return Err(Trap::unsupported(format!(
                    "{} saved attributes of type 0x{:08X}, more than the {attributes} the \
                     constructor allocates: the original reads them past the array's end \
                     (0x43437b)",
                    saved.attributes.len(),
                    saved.guid
                )));
            }
            saved.attributes.len()
        } else {
            attributes
        };
        let mut object = Object {
            id: saved.id,
            guid: saved.guid,
            footprint: saved.footprint,
            position: saved.position,
            unknown_short: saved.unknown_short,
            attributes: saved.attributes.clone(),
            temps: saved.temps.clone().into(),
            data: saved.data.clone(),
            obsolete_word: saved.obsolete_word,
            stack_capacity_bytes: saved.stack_capacity_bytes,
            stack: saved.stack.clone(),
            relationship_flag: saved.relationship_flag,
            relationships: saved.relationships.clone(),
            slots: saved.slots.clone(),
            dynamic_sprites: saved.dynamic_sprites.clone(),
            multipart: saved.multipart.clone().map(Box::new),
            portal: saved.portal.clone(),
            person: saved.person.clone().map(Box::new),
            registry_word: Some(registry_word(saved, expansions, version)?),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        };
        object.attributes.resize(attributes, 0);
        if object.slots.len() < slots {
            object.slots.resize(
                slots,
                Slot {
                    unknown: 0,
                    object: 0,
                },
            );
        }
        if object.dynamic_sprites.len() < sprites {
            object.dynamic_sprites.resize(sprites, 0);
        }
        if let Some(person) = &mut object.person
            && person.data.len() < PERSON_WORDS
        {
            person.data.resize(PERSON_WORDS, 0);
        }
        // The read's last step (0x4344c1..0x4344c7): when the house read
        // asks it to grow (a type in `GROWN`, the flag 0x4400a7..0x4400ec
        // works out and passes at 0x4400ef), it clears data word 1, the
        // facing (+0x4c).
        if grows(saved.guid, expansions)
            && let Some(facing) = object.data.get_mut(1)
        {
            *facing = 0;
        }
        Ok(object)
    }
}

/// Mutable avatar-registry and CRT-RNG state threaded through saved-object
/// construction so saved-house loads fail transactionally on error.
struct SavedPersonRegistry<'a> {
    draws: Draws<'a>,
    files: BTreeSet<String>,
    loaded_skeletons: CowBox<BTreeMap<String, Option<String>>>,
    loaded_suits: CowBox<BTreeMap<String, Option<bool>>>,
    loaded_suit_bones: CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    loaded_suit_catalogs: CowBox<BTreeMap<String, String>>,
    runtime_added_suits: Vec<String>,
}

/// Reads `world`'s house again in the running game as far as the C
/// runtime's random stream goes, starting from `crt`: what the home lot's
/// reload at the end of a trip, or a saved destination's read, draws.
///
/// The original saved the house when the trip left and reads that file
/// back on the way home; the stream is the game thread's, so it goes on
/// from where the visited lot left it. The reload draws as any load does
/// (`Interpreter::read_objects_with_frame_tree_bits`): the indicator pair
/// before the read and again during it (32 draws each, `factory.rs`),
/// and each person's constructor in the order the objects were saved,
/// which is the registration order ([`World::order`]). The skeleton and
/// appearance files the house's people need the game has read since
/// (`world`'s caches, the game's registry), so a person builds
/// only its own copy, and draws default interests when its neighborhood
/// record (as the trip left it) holds none. The saved fields read after
/// the constructor overwrite those interests, so only the draws matter.
/// A character made at run time resolves its skeleton through its
/// template and body strings (`people::resolve_skeleton`), as the
/// running game's registry does. The people in `stripped` are skipped: a
/// load strips a character deleted since the save before it reads.
///
/// A recording of a Magic Town trip home (`goth-magic-town-portal-
/// 20261127`, seg1r to seg1s) moves the stream 7,168 draws: 64, the four
/// adults' and the child's copies (5 × 1,392), the default interests of
/// the two members whose records hold none, and 64. A fresh load of the
/// same file would also read the skeleton and appearance files.
///
/// `world` takes the stream after the read, and the files read and the
/// avatar registry state the read leaves (`crate::travel::AvatarCaches`):
/// they are the game's, so a catalog the read loads is loaded for the
/// people created after it. Nothing else in `world` moves.
pub(crate) fn reread_people(
    people: &People,
    world: &mut World,
    crt: CrtRng,
    stripped: &[u16],
) -> Result<(), Trap> {
    let mut scratch = world.clone();
    scratch.crt_rng = crt;
    let indicators = |scratch: &mut World| {
        let mut draws = Draws {
            stream: &mut scratch.crt_rng,
            count: 0,
        };
        for _ in 0..INDICATOR_PAIR_DRAWS {
            draws.next();
        }
    };
    indicators(&mut scratch);
    for id in &world.order {
        let Some(object) = world.objects.get(id) else {
            continue;
        };
        if object.person.is_none() || stripped.contains(id) {
            continue;
        }
        let skeleton = crate::people::resolve_skeleton(people, &mut scratch, object.guid, None)?;
        let defaults = draws_default_interests(object.guid, &world.neighbors)?;
        let World {
            crt_rng,
            skeleton_files,
            ..
        } = &mut scratch;
        let mut draws = Draws {
            stream: crt_rng,
            count: 0,
        };
        build_skeleton(skeleton, &mut draws, skeleton_files)?;
        if defaults {
            draws.default_traits();
        }
    }
    indicators(&mut scratch);
    let World {
        crt_rng,
        skeleton_files,
        loaded_indexed_skeletons,
        loaded_indexed_suits,
        loaded_indexed_suit_bones,
        loaded_indexed_suit_catalogs,
        runtime_added_suits,
        suit_scan_cache,
        ..
    } = scratch;
    world.crt_rng = crt_rng;
    world.skeleton_files = skeleton_files;
    world.loaded_indexed_skeletons = loaded_indexed_skeletons;
    world.loaded_indexed_suits = loaded_indexed_suits;
    world.loaded_indexed_suit_bones = loaded_indexed_suit_bones;
    world.loaded_indexed_suit_catalogs = loaded_indexed_suit_catalogs;
    world.runtime_added_suits = runtime_added_suits;
    world.suit_scan_cache = suit_scan_cache;
    Ok(())
}

/// The indicator pair's draws: each indicator has graphics of its own,
/// whose root takes 32 (`factory.rs`).
const INDICATOR_PAIR_DRAWS: u32 = 64;

/// A person's constructor, as far as it draws random numbers (0x45962b).
fn construct_person(
    guid: u32,
    people: &People,
    neighbors: &Neighbors,
    registry: &mut SavedPersonRegistry<'_>,
) -> Result<(), Trap> {
    // 0x58838b -> 0x5a073b -> 0x5a0384: saved-house people resolve through the
    // avatar registry in load order, populating sibling skeletons & appearances
    // from any lazy `.ndx` `.bcf` catalog they open.
    let skeleton = {
        let mut reg = crate::people::RegistryMut {
            loaded_skeletons: &mut registry.loaded_skeletons,
            loaded_suits: &mut registry.loaded_suits,
            loaded_suit_bones: &mut registry.loaded_suit_bones,
            loaded_suit_catalogs: &mut registry.loaded_suit_catalogs,
            runtime_added_suits: &mut registry.runtime_added_suits,
            draws: &mut registry.draws,
            files: &mut registry.files,
        };
        crate::people::resolve_skeleton_for_saved(people, guid, &mut reg)?
    };
    build_skeleton(skeleton, &mut registry.draws, &mut registry.files)?;
    if draws_default_interests(guid, neighbors)? {
        registry.draws.default_traits();
    }
    Ok(())
}

/// Whether a new person of type `guid` makes default interests: when the
/// first record of its type, in slot order, holds none.
pub(crate) fn draws_default_interests(guid: u32, neighbors: &Neighbors) -> Result<bool, Trap> {
    let record = neighbors.first_of(guid).ok_or_else(|| {
        Trap::unsupported(format!(
            "the person type 0x{guid:08X} has no neighborhood record; making one during a \
             load is not ported"
        ))
    })?;
    // A record with person data gives the new person its interests (the
    // table at 0x423827 lists them from revision 1). Without, they stay 0.
    let mut defaults = true;
    if record.revision >= 1 {
        for field in INTERESTS {
            let value = record.data.get(field).ok_or_else(|| {
                Trap::invalid(format!(
                    "neighborhood record {} has no person data word {field}",
                    record.id
                ))
            })?;
            defaults &= *value < 11;
        }
    }
    Ok(defaults)
}

/// The skeleton files the game has read before it loads its first house,
/// so that a person of theirs made later builds only its own copy.
///
/// The Goth day (`goth-day-20261115`) makes a cat ("kat" skeleton) at
/// updates 6756, 10358 and 17562, and each time the C runtime's stream
/// moves by 1,920 draws: one skeleton's worth, its own copy (0x598da3).
/// Had the first cat read its file there, that update would take two
/// (0x598af7 builds the file's one skeleton, then the copy). At 24719 a
/// dialog's portrait makes a cat and removes it at once (the Dialog
/// primitive's `dialog_portrait`), with the same 1,920 draws. The stream
/// at the entry of the first lot update is 7,212 draws on from its
/// initial state 1, which the load's own work accounts for (the adult and
/// child files, the three Goths' copies and default interests, and the
/// indicator pair made before the load and again during it). So the file
/// was read without drawing from the stream the simulation draws from
/// (the C runtime keeps one per thread, 0x63e2b3 +0x14). That it was read
/// before the load, and not between the load and the first cat, is
/// **kept** as an inference from the stream; so is where. The only call
/// to the skeleton file read 0x598af7 is at 0x59f107 (through 0x59f087 and
/// 0x59fa98, from 0x59f844), and 0x59f844 is called only at 0x5843b6
/// and 0x587194 (a virtual method); when those first run, and on which
/// thread's stream, the disassembly alone does not settle. A breakpoint on
/// 0x598af7 in a live run would.
///
/// The dog file is read before the first load too. A recording of the
/// first neighborhood's House 69 (`house69-ud1-ticks-20261119`), which
/// holds a dog (object 9) and an adult (object 274), enters the lot with
/// the stream 4,730 draws on from 1. Reading the dog file at the load
/// would make it 6,497. The file costs 1,776 draws, and skipping it
/// changes the adult's default-trait draws from 33 to 42, so the net is
/// 1,767 more. The Goth day's first dog (strict tick 10,358; update
/// 24,766 of the recording) likewise costs 1,776 draws, its own copy, as
/// in the original, where reading the file there would make it 3,552.
/// The startup scan (0x59f844 → 0x59f087 → 0x598af7) walks the
/// Complete Collection's file map with the dog file before the kat file.
/// The list's order has no effect here: the World keeps the files as a
/// set. The rest of that folder, the "effects1" skeleton, no capture has
/// made, and it is not listed.
pub const READ_BEFORE_THE_FIRST_LOAD: &[&str] = &[
    "ExpansionShared/ExpansionShared.far/Skeletons\\dog_skeleton.cmx.bcf",
    "ExpansionShared/ExpansionShared.far/Skeletons\\kat_skeleton.cmx.bcf",
];

/// The files of [`READ_BEFORE_THE_FIRST_LOAD`] as `people` names them.
/// A skeleton's file is its location in the install, spelled as it is on
/// disk (`sims_content::Resource::location`), so a listed file is matched
/// without regard to case. A listed file no person type's skeleton comes
/// from is left out: no person made later would read it.
pub fn read_before_the_first_load(people: &People) -> BTreeSet<String> {
    people
        .skeletons
        .values()
        .map(|skeleton| &skeleton.file)
        .filter(|file| {
            READ_BEFORE_THE_FIRST_LOAD
                .iter()
                .any(|listed| listed.eq_ignore_ascii_case(file))
        })
        .cloned()
        .collect()
}

/// A person's skeleton, as far as building it draws random numbers (in
/// 0x588dcb): the skeleton's file is read if the game has not read it yet
/// (`files`), which builds every skeleton in the file (0x598af7), and then
/// the person's own copy is built (0x598da3). A person type with no
/// skeleton in `people` fails.
pub(crate) fn build_skeleton(
    skeleton: &Skeleton,
    draws: &mut Draws<'_>,
    files: &mut BTreeSet<String>,
) -> Result<(), Trap> {
    let own = skeleton.scales.get(skeleton.place).ok_or_else(|| {
        Trap::invalid(format!(
            "the skeleton {:?} is not in its file",
            skeleton.name
        ))
    })?;
    // Reading a skeleton file builds every skeleton in it (0x598af7).
    if files.insert(skeleton.file.clone()) {
        for scales in &skeleton.scales {
            draws.skeleton(scales);
        }
    }
    // The person's own copy (0x598da3).
    draws.skeleton(own);
    Ok(())
}

/// Appends each tile of a multi-tile object to its lead tile's list, in
/// the file's order (0x423223, 0x4228a9). A tile names its lead by ID; the
/// lead names none.
fn link_parts(
    objects: &BTreeMap<u16, Object>,
    order: &[u16],
) -> Result<BTreeMap<u16, u16>, (u16, Trap)> {
    let mut next = BTreeMap::new();
    for &id in order {
        let Some(part) = &objects[&id].multipart else {
            continue;
        };
        if part.parent == 0 {
            continue;
        }
        let lead = part.parent as u16;
        if objects.get(&lead).is_none_or(|o| o.multipart.is_none()) {
            return Err((
                id,
                Trap::invalid(format!("the lead tile {lead} is not a multi-tile object")),
            ));
        }
        let mut last = lead;
        let mut steps = 0;
        while let Some(&following) = next.get(&last) {
            last = following;
            steps += 1;
            if last == id || steps > order.len() {
                return Err((id, Trap::invalid("the tiles of a group form a loop".into())));
            }
        }
        if last == id {
            return Err((id, Trap::invalid("a tile names itself as its lead".into())));
        }
        next.insert(last, id);
    }
    Ok(next)
}

/// 0x41f320: reading an interaction (a person's running one, its last one
/// and each queued one: 0x45d012, 0x45d01f, 0x45d08b) raises the action
/// serial to its number when that is larger, compared signed. Nothing reads
/// the serial between the reads, so the largest number counts. The serial
/// is the game's (0x6e4904), not the lot's: a lot reached by a trip raises
/// the serial the lot before left (`crate::travel::GameThread`). The
/// people in `stripped` are skipped: a load strips a character deleted
/// since the save before it reads.
pub(crate) fn raise_action_serial(world: &mut World, stripped: &[u16]) {
    let largest = world
        .objects
        .iter()
        .filter(|(id, _)| !stripped.contains(id))
        .filter_map(|(_, o)| o.person.as_ref())
        .flat_map(|p| [&p.active, &p.last].into_iter().chain(&p.queue))
        .map(|action| action.uid)
        .max();
    if let Some(uid) = largest
        && uid > world.action_serial
    {
        world.action_serial = uid;
    }
}
