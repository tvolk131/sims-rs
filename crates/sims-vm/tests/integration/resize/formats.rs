//! The byte encodings of save formats 7 to 10 and 12, and of the motions,
//! layers, animators and routing that later formats reuse.

use super::*;

/// A lot's encoding as snapshot format 7 wrote it. Format 8 added fields
/// in three places: each object's selected mark; each room's object
/// counts, light, score and pool mark; and the rooms' waiting levels and
/// outdoor sum and score. This writes every other field, in the order
/// format 7 had them, and leaves those out. So a state pinned under
/// format 7 can be shown to be the same state but for the new fields.
pub(super) fn format_7_bytes(world: &World) -> Vec<u8> {
    use serde::Serialize;
    use sims_formats::saved_objects as saved;
    use std::collections::{BTreeMap, BTreeSet};
    #[derive(Serialize)]
    struct Object7<'a> {
        id: u16,
        guid: u32,
        footprint: [i32; 4],
        position: [i32; 3],
        unknown_short: i16,
        attributes: &'a Vec<i16>,
        temps: &'a sims_formats::inline_words::InlineWords,
        data: &'a Vec<i16>,
        obsolete_word: i16,
        stack_capacity_bytes: i32,
        stack: &'a Vec<saved::Frame>,
        relationship_flag: i32,
        relationships: &'a Vec<saved::Relationship>,
        slots: &'a Vec<saved::Slot>,
        dynamic_sprites: &'a Vec<i16>,
        multipart: &'a Option<Box<saved::Multipart>>,
        portal: &'a Option<Vec<f32>>,
        person: &'a Option<Box<saved::Person>>,
        registry_word: Option<i32>,
        last_result: bool,
        removal_skips_resets: bool,
    }
    #[derive(Serialize)]
    struct Room7<'a> {
        tiles: &'a Vec<[u8; 3]>,
        outdoors: bool,
        dirty: bool,
        half_tiles: i32,
        covered_half_tiles: i32,
        walls: i32,
        covered_walls: i32,
    }
    #[derive(Serialize)]
    struct Rooms7<'a> {
        map: &'a [Vec<i16>; 2],
        halves: &'a BTreeMap<[u8; 3], [sims_sim::rooms::Half; 2]>,
        rooms: BTreeMap<i16, Room7<'a>>,
    }
    #[derive(Serialize)]
    struct World7<'a> {
        ticks: u32,
        globals: &'a Vec<i16>,
        scheduler_cursor: i16,
        lot_rng: &'a sims_core::GameRng,
        global_rng: &'a sims_core::GameRng,
        crt_rng: &'a sims_core::CrtRng,
        size: i16,
        budget: &'a sims_sim::Budget,
        order: &'a Vec<u16>,
        types: &'a BTreeMap<u16, u32>,
        objects: BTreeMap<u16, Object7<'a>>,
        arrays: &'a sims_sim::CowMap<u16, sims_formats::lot::Array>,
        removals: &'a Vec<u16>,
        type_attributes: &'a Vec<sims_sim::TypeAttributes>,
        instances: &'a BTreeMap<u32, Vec<u16>>,
        event_owner: u16,
        magic_history: &'a Option<sims_sim::MagicHistory>,
        indicators: [u16; 2],
        changed_types: &'a BTreeSet<u32>,
        next_parts: &'a BTreeMap<u16, u16>,
        skeleton_files: &'a BTreeSet<String>,
        rooms: Rooms7<'a>,
        fires: &'a Vec<u16>,
        frame_storage: &'a sims_sim::CowMap<u16, sims_sim::FrameStorage>,
    }
    let objects = world
        .objects
        .iter()
        .map(|(&id, o)| {
            let object = Object7 {
                id: o.id,
                guid: o.guid,
                footprint: o.footprint,
                position: o.position,
                unknown_short: o.unknown_short,
                attributes: &o.attributes,
                temps: &o.temps,
                data: &o.data,
                obsolete_word: o.obsolete_word,
                stack_capacity_bytes: o.stack_capacity_bytes,
                stack: &o.stack,
                relationship_flag: o.relationship_flag,
                relationships: &o.relationships,
                slots: &o.slots,
                dynamic_sprites: &o.dynamic_sprites,
                multipart: &o.multipart,
                portal: &o.portal,
                person: &o.person,
                registry_word: o.registry_word,
                last_result: o.last_result,
                removal_skips_resets: o.removal_skips_resets,
            };
            (id, object)
        })
        .collect();
    let rooms = world
        .rooms
        .rooms
        .iter()
        .map(|(&id, r)| {
            let room = Room7 {
                tiles: &r.tiles,
                outdoors: r.outdoors,
                dirty: r.dirty,
                half_tiles: r.half_tiles,
                covered_half_tiles: r.covered_half_tiles,
                walls: r.walls,
                covered_walls: r.covered_walls,
            };
            (id, room)
        })
        .collect();
    let old = World7 {
        ticks: world.ticks,
        globals: &world.globals,
        scheduler_cursor: world.scheduler_cursor,
        lot_rng: &world.lot_rng,
        global_rng: &world.global_rng,
        crt_rng: &world.crt_rng,
        size: world.size,
        budget: &world.budget,
        order: &world.order,
        types: &world.types,
        objects,
        arrays: &world.arrays,
        removals: &world.removals,
        type_attributes: &world.type_attributes,
        instances: &world.instances,
        event_owner: world.event_owner,
        magic_history: &world.magic_history,
        indicators: world.indicators,
        changed_types: &world.changed_types,
        next_parts: &world.next_parts,
        skeleton_files: &world.skeleton_files,
        rooms: Rooms7 {
            map: &world.rooms.map,
            halves: &world.rooms.halves,
            rooms,
        },
        fires: &world.fires,
        frame_storage: &world.frame_storage,
    };
    postcard::to_allocvec(&old).unwrap()
}

/// A lot's encoding as snapshot format 8 wrote it. Format 9 added two
/// fields at the end of the encoding: the dialog records with the
/// registry's word 0x100, and each person's tick state (the tick of the
/// last decay and the room last seen in). Before the first tick there is
/// no record, the word is -1 (0x43f72d, zigzag-encoded as 1) and no person
/// has been ticked: an empty list, 1, and an empty map. This checks that
/// the encoding ends in those three bytes and drops them, so a state pinned
/// under format 8 can be shown to be the same state.
pub(super) fn format_8_bytes(world: &World) -> Vec<u8> {
    let mut encoded = format_9_bytes(world);
    assert_eq!(encoded.split_off(encoded.len() - 3), [0, 1, 0]);
    encoded
}

/// A lot's encoding as snapshot format 9 wrote it. Format 10 added the
/// neighborhood's records at the end of the encoding. This empties them,
/// checks that the encoding then ends in their three zero bytes (empty
/// lists of slots and inventories and a clear registry byte), and drops those, so a state
/// pinned under format 9 can be shown to be the same state but for the
/// records. The records are compared with the original apart from this.
pub(super) fn format_9_bytes(world: &World) -> Vec<u8> {
    let mut old = world.clone();
    *old.neighbors = sims_sim::neighbors::Neighbors::default();
    let mut encoded = format_10_bytes(&old);
    assert_eq!(encoded.split_off(encoded.len() - 3), [0; 3]);
    encoded
}

/// A lot's encoding as snapshot format 10 wrote it. Format 11 added the
/// persons' animators at the end of the encoding. This takes the format
/// 11 encoding without the animators, checks that it then ends in the
/// zero byte of an empty map, and drops it, so a state pinned under
/// format 10 can be shown to be the same state but for the animators.
pub(super) fn format_10_bytes(world: &World) -> Vec<u8> {
    let mut old = world.clone();
    old.animators.clear();
    let mut encoded = without_usage(&old);
    assert_eq!(encoded.split_off(encoded.len() - 1), [0]);
    encoded
}

/// A lot's encoding as snapshot format 12 wrote it. Format 13 added two
/// things: the lot's routing at the end of the encoding, and at the end
/// of each animator where it is along a route ([`sims_sim::animator::Motion`]).
/// Before the first route there is neither: the routing encodes to three
/// zero bytes (two empty maps and an empty set) and each animator's
/// motion ([`sims_sim::animator::Motion::NONE`]) to ten bytes, the
/// segment's -1 (1 as postcard writes it) and nine zeros. This checks
/// both and drops them, so a state pinned under format 12 can be shown
/// to be the same state.
pub(super) fn format_12_bytes(world: &World) -> Vec<u8> {
    assert_eq!(world.routing, sims_sim::route::Routing::default().into());
    let mut old = world.clone();
    old.animators.clear();
    let mut encoded = format_14_bytes(&old);
    assert_eq!(encoded.split_off(encoded.len() - 3), [0; 3]);
    let usage = postcard::to_allocvec(&world.usage).unwrap();
    assert_eq!(encoded.split_off(encoded.len() - usage.len()), usage);
    assert_eq!(encoded.pop(), Some(0));
    let count = world.animators.len() as u64;
    encoded.extend(postcard::to_allocvec(&count).unwrap());
    for (id, animator) in &world.animators {
        encoded.extend(postcard::to_allocvec(id).unwrap());
        encoded.extend(animator_12_bytes(animator));
    }
    encoded.extend(usage);
    encoded
}

/// `whole` with `part` replaced by `old`. `part` is found where `blank`
/// stands in `whole_blank`, the same encoding with that one field (and
/// nothing else) at its default value: the bytes before and after it are
/// the same in both, and it must be found in exactly one place.
pub(super) fn splice(
    whole: &[u8],
    whole_blank: &[u8],
    part: &[u8],
    blank: &[u8],
    old: &[u8],
) -> Vec<u8> {
    if part == old {
        return whole.to_vec();
    }
    let common = |a: &mut dyn Iterator<Item = (&u8, &u8)>| a.take_while(|(x, y)| x == y).count();
    let before = common(&mut whole.iter().zip(whole_blank));
    let after = common(&mut whole.iter().rev().zip(whole_blank.iter().rev()));
    let at: Vec<usize> = (0..=before.min(whole_blank.len() - blank.len()))
        .filter(|&p| {
            whole.get(p..p + part.len()) == Some(part)
                && whole_blank[p..p + blank.len()] == *blank
                && whole.len() - p - part.len() <= after
                && whole_blank.len() - p - blank.len() <= after
        })
        .collect();
    assert_eq!(at.len(), 1, "the field is not found in one place");
    let p = at[0];
    let mut bytes = whole[..p].to_vec();
    bytes.extend(old);
    bytes.extend(&whole[p + part.len()..]);
    bytes
}

/// A map's encoding with each value written by `value`.
pub(super) fn map_bytes<'a, K: serde::Serialize + 'a, V: 'a>(
    map: impl IntoIterator<Item = (&'a K, &'a V)>,
    value: impl Fn(&V) -> Vec<u8>,
) -> Vec<u8> {
    let map: Vec<_> = map.into_iter().collect();
    let mut bytes = postcard::to_allocvec(&(map.len() as u64)).unwrap();
    for (key, item) in map {
        bytes.extend(postcard::to_allocvec(key).unwrap());
        bytes.extend(value(item));
    }
    bytes
}

/// A motion's encoding under snapshot format 16: without the timer
/// ([`sims_sim::animator::Motion::timer`]) that format 17 added at its end.
pub(super) fn motion_16_bytes(motion: &sims_sim::animator::Motion) -> Vec<u8> {
    let mut bytes = postcard::to_allocvec(motion).unwrap();
    let added = postcard::to_allocvec(&motion.timer).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    bytes
}

/// A motion's encoding under snapshot format 15: also without the last
/// step and the two end-of-path flags that format 16 added at its end.
pub(super) fn motion_15_bytes(motion: &sims_sim::animator::Motion) -> Vec<u8> {
    let mut bytes = motion_16_bytes(motion);
    let added = postcard::to_allocvec(&(motion.step, motion.near_end, motion.finishing)).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    bytes
}

/// A foreground layer's encoding under snapshot format 16: without the
/// fade ([`sims_sim::animator::Layer::fade`]) that format 17 added at its
/// end.
pub(super) fn layer_16_bytes(layer: &Option<sims_sim::animator::Layer>) -> Vec<u8> {
    let mut bytes = postcard::to_allocvec(layer).unwrap();
    if let Some(layer) = layer {
        let added = postcard::to_allocvec(&layer.fade).unwrap();
        assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    }
    bytes
}

/// An animator's encoding under snapshot format 17: without the head
/// fields ([`sims_sim::animator::Animator::head`], animator +0x210 to
/// +0x224) that format 18 added at its end.
pub(super) fn animator_17_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    let mut bytes = animator_20_bytes(animator);
    let added = postcard::to_allocvec(&animator.head).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    bytes
}

/// A route context's encoding under snapshot format 18: without the
/// number of the action asking a person to move
/// ([`sims_sim::route::Context::action`], context +0x90) that format 19
/// added at its end.
fn context_18_bytes(context: &sims_sim::route::Context) -> Vec<u8> {
    let mut bytes = postcard::to_allocvec(context).unwrap();
    let added = postcard::to_allocvec(&context.action).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    bytes
}

/// The routing's encoding under snapshot format 18: each context as
/// [`context_18_bytes`] writes it, and without the slot records
/// ([`sims_sim::route::Routing::slots`]) that format 19 added at the end.
pub(super) fn routing_18_bytes(routing: &sims_sim::route::Routing) -> Vec<u8> {
    let mut bytes = map_bytes(&routing.routes, |route| {
        let mut bytes = postcard::to_allocvec(&(route.contexts.len() as u64)).unwrap();
        for context in &route.contexts {
            bytes.extend(context_18_bytes(context));
        }
        bytes.extend(postcard::to_allocvec(&route.path).unwrap());
        bytes
    });
    bytes.extend(postcard::to_allocvec(&routing.slot_flags).unwrap());
    bytes.extend(postcard::to_allocvec(&routing.unknown_words).unwrap());
    bytes
}
