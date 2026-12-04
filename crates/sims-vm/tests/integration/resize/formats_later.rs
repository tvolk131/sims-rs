//! The byte encodings of save formats 5, 6, 11 and 13 to 31, the world
//! copies they compare, and the digests the pins hold.

use super::*;

/// The encoding of `world` as snapshot format 31 wrote it: without the
/// portrait dirty and saved sets ([`sims_sim::World::dirty_portraits`],
/// [`sims_sim::World::saved_portraits`]) that format 32 added at the end.
/// The older formats' encodings start from this one.
pub(crate) fn format_31_bytes(world: &World) -> Vec<u8> {
    let mut bytes = world.encode();
    let saved = postcard::to_allocvec(&world.saved_portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - saved.len()), saved);
    let dirty = postcard::to_allocvec(&world.dirty_portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - dirty.len()), dirty);
    bytes
}

/// The encoding of `world` as snapshot format 30 wrote it: without the
/// person types whose portrait the interface has built
/// ([`sims_sim::World::portraits`]) that format 31 added at the end. The
/// older formats' encodings start from this one.
pub(crate) fn format_30_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_31_bytes(world);
    let built = postcard::to_allocvec(&world.portraits).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - built.len()), built);
    bytes
}

/// The encoding of `world` as snapshot format 29 wrote it: without the
/// person types made while the game runs ([`sims_sim::World::characters`])
/// that format 30 added at the end. The older formats' encodings start
/// from this one.
pub(crate) fn format_29_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_30_bytes(world);
    let made = postcard::to_allocvec(&world.characters).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - made.len()), made);
    bytes
}

/// A lot's encoding as snapshot format 28 wrote it: without the people
/// whose animator was asked to stop its route ([`World::stops_asked`])
/// that format 29 added at the end either. It starts from
/// [`format_29_bytes`], and the older formats' encodings from this one.
pub(crate) fn format_28_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_29_bytes(world);
    let asked = postcard::to_allocvec(&world.stops_asked).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - asked.len()), asked);
    bytes
}

/// The encoding of `world` as snapshot format 27 wrote it: without the
/// poses the load left in the skins ([`World::held_poses`]) that format 28
/// added at the end either. It starts from [`format_28_bytes`].
pub(crate) fn format_27_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_28_bytes(world);
    let held = postcard::to_allocvec(&world.held_poses).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - held.len()), held);
    bytes
}

/// A lot's encoding as snapshot format 26 wrote it: without the
/// neighborhood's data words ([`World::neighborhood_data`]) that format 27
/// added at the end either. It starts from [`format_27_bytes`].
pub(crate) fn format_26_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_27_bytes(world);
    let data = postcard::to_allocvec(&world.neighborhood_data).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - data.len()), data);
    bytes
}

/// A lot's encoding as snapshot format 25 wrote it: without the record of
/// the bones the skins moved ([`World::translated_bones`]) that format 26
/// added at the end either. It starts from [`format_26_bytes`].
pub(crate) fn format_25_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_26_bytes(world);
    let moved = postcard::to_allocvec(&world.translated_bones).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - moved.len()), moved);
    bytes
}

/// A lot's encoding as snapshot format 24 wrote it: without the base
/// slots' layers ([`World::base_layers`]) that format 25 added at the end,
/// so a state pinned under format 24 can be shown to be the same state
/// but for those layers. It starts from [`format_25_bytes`], and the older
/// formats' encodings from this one.
pub(crate) fn format_24_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_25_bytes(world);
    let layers = postcard::to_allocvec(&world.base_layers).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - layers.len()), layers);
    bytes
}

/// A lot's encoding as snapshot format 23 wrote it: without the headlines
/// ([`World::headlines`]) that format 24 added at the end, so a state
/// pinned under format 23 can be shown to be the same state but for the
/// headlines. It starts from [`format_24_bytes`], and the older formats'
/// encodings from this one.
fn format_23_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_24_bytes(world);
    let headlines = postcard::to_allocvec(&world.headlines).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - headlines.len()), headlines);
    bytes
}

/// A lot's encoding as snapshot format 22 wrote it: without the families
/// ([`World::families`]) that format 23 added at the end, so a state
/// pinned under format 22 can be shown to be the same state but for the
/// families. It starts from [`format_23_bytes`], and the older formats'
/// encodings from this one.
fn format_22_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_23_bytes(world);
    let families = postcard::to_allocvec(&world.families).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - families.len()), families);
    bytes
}

/// A lot's encoding as snapshot format 21 wrote it: without the
/// advertisement record ([`World::advertisement_record`]) that format 22
/// added at the end, so a state pinned under format 21 can be shown to be
/// the same state but for the record. It starts from [`format_22_bytes`],
/// and the older formats' encodings from this one.
pub(super) fn format_21_bytes(world: &World) -> Vec<u8> {
    let mut bytes = format_22_bytes(world);
    let record = postcard::to_allocvec(&world.advertisement_record).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - record.len()), record);
    bytes
}

/// An animator's encoding under snapshot format 20: without the carry
/// layer ([`sims_sim::animator::Animator::carry`]) and its place in the
/// skin's list ([`sims_sim::animator::Animator::carry_first`]) that
/// format 21 added at its end.
pub(super) fn animator_20_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    let mut bytes = postcard::to_allocvec(animator).unwrap();
    let added = postcard::to_allocvec(&(&animator.carry, animator.carry_first)).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - added.len()), added);
    bytes
}

/// A lot's encoding as snapshot format 20 wrote it: each animator as
/// [`animator_20_bytes`] writes it, so a state pinned under format 20 can
/// be shown to be the same state but for the carry layer. It starts from
/// [`format_21_bytes`], and the older formats' encodings from this one.
pub(super) fn format_20_bytes(world: &World) -> Vec<u8> {
    let blank = World {
        animators: Default::default(),
        ..world.clone()
    };
    splice(
        &format_21_bytes(world),
        &format_21_bytes(&blank),
        &postcard::to_allocvec(&world.animators).unwrap(),
        &[0],
        &map_bytes(&world.animators, animator_20_bytes),
    )
}

/// A lot's encoding as snapshot format 19 wrote it. Format 20 added,
/// after the registration order, the person vector
/// ([`World::people`]). This writes the lot again without it, so a state
/// pinned under format 19 can be shown to be the same state but for that
/// field. It starts from [`format_20_bytes`], and the older formats'
/// encodings from this one.
pub(super) fn format_19_bytes(world: &World) -> Vec<u8> {
    // A marker vector stands where the person vector does in the same
    // lot's encoding, so the field is found in one place.
    let marker = vec![0xbeef, 0xbeef, 0xbeef];
    let blank = World {
        people: marker.clone(),
        ..world.clone()
    };
    splice(
        &format_20_bytes(world),
        &format_20_bytes(&blank),
        &postcard::to_allocvec(&world.people).unwrap(),
        &postcard::to_allocvec(&marker).unwrap(),
        &[],
    )
}

/// A lot's encoding as snapshot format 18 wrote it. Format 19 added at
/// the end of each route context the number of the action that asks a
/// person to move out of the way, and at the end of the routing the slot
/// records objects hold in place of their type's. This writes the
/// routing again without them, so a state pinned under format 18 can be
/// shown to be the same state but for those fields. The older formats'
/// encodings start from this one.
pub(super) fn format_18_bytes(world: &World) -> Vec<u8> {
    // The routing is found where a marker routing stands in the same
    // lot's encoding: an empty routing's bytes can stand in many places.
    let marker = sims_sim::route::Routing {
        unknown_words: [(0xbeef, 0xdead_beef)].into(),
        ..Default::default()
    };
    let blank = World {
        routing: marker.clone().into(),
        ..world.clone()
    };
    splice(
        &format_19_bytes(world),
        &format_19_bytes(&blank),
        &postcard::to_allocvec(&world.routing).unwrap(),
        &postcard::to_allocvec(&marker).unwrap(),
        &routing_18_bytes(&world.routing),
    )
}

/// A lot's encoding as snapshot format 17 wrote it. Format 18 added at
/// the end of each animator the head's angles, turn and target
/// ([`sims_sim::animator::Animator::head`]). This writes the animators
/// again without them, so a state pinned under format 17 can be shown to
/// be the same state but for those fields.
pub(super) fn format_17_bytes(world: &World) -> Vec<u8> {
    let blank = World {
        animators: Default::default(),
        ..world.clone()
    };
    splice(
        &format_18_bytes(world),
        &format_18_bytes(&blank),
        &map_bytes(&world.animators, animator_20_bytes),
        &[0],
        &map_bytes(&world.animators, animator_17_bytes),
    )
}

/// An animator's encoding with the head left out ([`animator_17_bytes`]),
/// its motion written by `motion` and its foreground layer by
/// [`layer_16_bytes`].
fn animator_old_bytes(
    animator: &sims_sim::animator::Animator,
    motion: fn(&sims_sim::animator::Motion) -> Vec<u8>,
) -> Vec<u8> {
    use sims_sim::animator::{Animator, Motion};
    let with_motion = |a: &Animator| {
        let blank = Animator {
            motion: Motion::NONE,
            ..a.clone()
        };
        splice(
            &animator_17_bytes(a),
            &animator_17_bytes(&blank),
            &postcard::to_allocvec(&a.motion).unwrap(),
            &postcard::to_allocvec(&Motion::NONE).unwrap(),
            &motion(&a.motion),
        )
    };
    let blank = Animator {
        foreground: None,
        ..animator.clone()
    };
    splice(
        &with_motion(animator),
        &with_motion(&blank),
        &postcard::to_allocvec(&animator.foreground).unwrap(),
        &[0],
        &layer_16_bytes(&animator.foreground),
    )
}

/// An animator's encoding under snapshot format 16 ([`motion_16_bytes`],
/// [`layer_16_bytes`]).
fn animator_16_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    animator_old_bytes(animator, motion_16_bytes)
}

/// An animator's encoding under snapshot format 15, with its motion as
/// [`motion_15_bytes`] writes it.
fn animator_15_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    animator_old_bytes(animator, motion_15_bytes)
}

/// A lot's encoding as snapshot format 16 wrote it. Format 17 added two
/// things: at the end of each animator's motion the timer of a walk that
/// slows to a stop ([`sims_sim::animator::Motion::timer`], animator
/// +0x1c0), and at the end of each foreground layer its fade
/// ([`sims_sim::animator::Layer::fade`], layer +0x48 to +0x54). This
/// writes the animators again without those bytes, so a state pinned
/// under format 16 can be shown to be the same state but for those
/// fields.
pub(super) fn format_16_bytes(world: &World) -> Vec<u8> {
    let blank = World {
        animators: Default::default(),
        ..world.clone()
    };
    splice(
        &format_18_bytes(world),
        &format_18_bytes(&blank),
        &map_bytes(&world.animators, animator_20_bytes),
        &[0],
        &map_bytes(&world.animators, animator_16_bytes),
    )
}

/// A lot's encoding with each animator as format 15 wrote it.
fn without_motion_steps(world: &World) -> Vec<u8> {
    let blank = World {
        animators: Default::default(),
        ..world.clone()
    };
    splice(
        &format_18_bytes(world),
        &format_18_bytes(&blank),
        &map_bytes(&world.animators, animator_20_bytes),
        &[0],
        &map_bytes(&world.animators, animator_15_bytes),
    )
}

/// A lot's encoding as snapshot format 15 wrote it. Format 16 added two
/// things: at the end of each room whether it knows a person is in it
/// ([`sims_sim::rooms::Room::occupied`]; the people's visits in the load
/// now set it), and at the end of each animator's motion its last step
/// and two end-of-path flags ([`sims_sim::animator::Motion`]). This
/// writes the rooms and the animators again without those bytes, so a
/// state pinned under format 15 can be shown to be the same state but for
/// those fields.
fn format_15_bytes(world: &World) -> Vec<u8> {
    use sims_sim::rooms::Rooms;
    let rooms = &world.rooms;
    let blank_rooms = Rooms {
        rooms: Default::default(),
        ..Rooms::clone(rooms)
    };
    let old_rooms = splice(
        &postcard::to_allocvec(rooms).unwrap(),
        &postcard::to_allocvec(&blank_rooms).unwrap(),
        &postcard::to_allocvec(&rooms.rooms).unwrap(),
        &[0],
        &map_bytes(&rooms.rooms, |room| {
            let mut bytes = postcard::to_allocvec(room).unwrap();
            assert_eq!(bytes.pop(), Some(u8::from(room.occupied)));
            bytes
        }),
    );
    let blank = World {
        rooms: Rooms::default().into(),
        ..world.clone()
    };
    splice(
        &without_motion_steps(world),
        &without_motion_steps(&blank),
        &postcard::to_allocvec(rooms).unwrap(),
        &postcard::to_allocvec(&Rooms::default()).unwrap(),
        &old_rooms,
    )
}

/// A lot's encoding as snapshot format 14 wrote it. Format 15 added the
/// last number given to a running action ([`World::action_serial`]) at
/// the end. Before tick 233 no action has been given one, so it is 0 and
/// encodes to one zero byte; this checks that and drops it, so a state
/// pinned under format 14 can be shown to be the same state.
pub(super) fn format_14_bytes(world: &World) -> Vec<u8> {
    assert_eq!(world.action_serial, 0);
    let mut encoded = format_15_bytes(world);
    assert_eq!(encoded.pop(), Some(0));
    encoded
}

/// A lot's encoding as snapshot format 13 wrote it. Format 14 added three
/// fields: at the end of each animator whether the house view has drawn
/// its person yet ([`sims_sim::animator::Animator::undrawn`]) and whether
/// it walks ([`sims_sim::animator::Animator::walking`]), and at the end of
/// each layer where its clip's timed events stand
/// ([`sims_sim::animator::Layer::cursors`]; one zero byte when there are
/// none). The animators come last but for the usage counts and the
/// routing. This writes them again without those bytes
/// ([`animator_13_bytes`]), so a state pinned under format 13 can be shown
/// to be the same state but for those fields.
pub(super) fn format_13_bytes(world: &World) -> Vec<u8> {
    let mut old = world.clone();
    old.animators.clear();
    let mut encoded = format_14_bytes(&old);
    let mut tail = postcard::to_allocvec(&world.usage).unwrap();
    tail.extend(routing_18_bytes(&world.routing));
    assert_eq!(encoded.split_off(encoded.len() - tail.len()), tail);
    assert_eq!(encoded.pop(), Some(0));
    let count = world.animators.len() as u64;
    encoded.extend(postcard::to_allocvec(&count).unwrap());
    for (id, animator) in &world.animators {
        encoded.extend(postcard::to_allocvec(id).unwrap());
        encoded.extend(animator_13_bytes(animator));
    }
    encoded.extend(tail);
    encoded
}

/// An animator's encoding under snapshot format 13 ([`format_13_bytes`]):
/// without its last two bytes, `undrawn` and `walking`, and without its
/// foreground layer's cursors, the layer's last field. The layer is
/// followed by the skin's clock and flag, the appearance flag and the
/// motion.
fn animator_13_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    let mut bytes = animator_15_bytes(animator);
    assert_eq!(bytes.pop(), Some(u8::from(animator.walking)));
    assert_eq!(bytes.pop(), Some(u8::from(animator.undrawn)));
    let mut after = postcard::to_allocvec(&(
        animator.skin_clock,
        animator.skin_dirty,
        animator.profile_stale,
    ))
    .unwrap();
    after.extend(motion_15_bytes(&animator.motion));
    assert_eq!(bytes.split_off(bytes.len() - after.len()), after);
    if let Some(layer) = &animator.foreground {
        let cursors = postcard::to_allocvec(&layer.cursors).unwrap();
        assert_eq!(bytes.split_off(bytes.len() - cursors.len()), cursors);
    }
    bytes.extend(after);
    bytes
}

/// The state as it was before the load kept each person's saved head
/// target (animator +0x21c, 0x5918ba): every target still the one the
/// load restored in `loaded` is cleared, as no measurement has written it,
/// and an animator then equal to [`sims_sim::animator::LOADED`] is dropped,
/// as the load did not keep one. A state pinned before that change can be
/// shown to be the same state but for those targets.
pub(crate) fn without_saved_targets(world: &World, loaded: &World) -> World {
    let mut old = world.clone();
    for (id, animator) in old.animators.iter_mut() {
        let saved = loaded.animators.get(id).and_then(|a| a.head.target);
        if saved.is_some() && animator.head.target == saved {
            animator.head.target = None;
        }
    }
    old.animators
        .retain(|_, animator| *animator != sims_sim::animator::LOADED);
    old
}

/// The lot without the rooms its people's visits noted. Each person's
/// visit now notes the room it stands in, as the original's does
/// (0x45e43d, called at 0x459c22): its tick state
/// ([`sims_sim::PersonTick`]) gets the room, and the room is marked as
/// knowing someone is in it. Before, a person's first tick did that. This
/// checks that each person's tick state is the constructed one with the
/// room its data word 29 names, and removes them, so a state pinned
/// before that change can be shown to be the same state but for those
/// fields (the rooms' marks are dropped by [`format_15_bytes`]).
pub(super) fn without_room_notes(world: &World) -> World {
    use sims_sim::PersonTick;
    let mut old = world.clone();
    for (id, tick) in std::mem::take(&mut old.person_ticks) {
        let room = world.objects[&id].data[29];
        let expected = PersonTick {
            room,
            ..PersonTick::CONSTRUCTED
        };
        assert_eq!(tick, expected, "person {id}");
    }
    old
}

/// The lot with registry byte 0x12
/// ([`sims_sim::neighbors::Neighbors::relationships_changed`]) clear. The
/// end of the object read now sets it ([`World::finish_object_read`]), as
/// a hardware watchpoint on the original showed. Before, it stayed clear
/// until a script wrote a relationship, which on the Goth house is in
/// tick 2. The states pinned before that, at the load's end and after
/// tick 1, were pinned with it clear; this checks it is set and clears
/// it, so they can be shown to be the same state but for that byte.
pub(super) fn with_read_flag_clear(world: &World) -> World {
    assert!(world.neighbors.relationships_changed);
    let mut old = world.clone();
    old.neighbors.relationships_changed = false;
    old
}

/// The world with `dialogs.declined` restored to 0 (its value before
/// `0x43f72d` initialized registry word 0x100 to -1), after asserting it is
/// currently -1. Used to check historical Goth entry and tick-1 pins
/// (`BASELINE_9`..`BASELINE_16`, `TICK_1_9`..`TICK_1`).
pub(super) fn with_declined_zero(world: &World) -> World {
    assert_eq!(world.dialogs.declined, -1);
    let mut old = world.clone();
    old.dialogs.declined = 0;
    old
}

/// An animator's encoding under snapshot format 12: without its motion,
/// which must be that of no route ([`format_12_bytes`]).
pub(super) fn animator_12_bytes(animator: &sims_sim::animator::Animator) -> Vec<u8> {
    use sims_sim::animator::Motion;
    assert_eq!(animator.motion, Motion::NONE);
    let motion = motion_15_bytes(&Motion::NONE);
    assert_eq!(motion, [1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut bytes = animator_13_bytes(animator);
    assert_eq!(bytes.split_off(bytes.len() - motion.len()), motion);
    bytes
}

/// A lot's encoding without the house's usage counts, which snapshot
/// format 12 added at its end: twelve numbers, one zero byte each once
/// they are cleared. This clears them, checks the twelve zero bytes and
/// drops them, from the format 12 encoding ([`format_12_bytes`]).
pub(super) fn without_usage(world: &World) -> Vec<u8> {
    let mut old = world.clone();
    old.usage = sims_sim::HouseUsage::default();
    let mut encoded = format_12_bytes(&old);
    assert_eq!(encoded.split_off(encoded.len() - 12), [0; 12]);
    encoded
}

/// A lot's encoding as snapshot format 11 wrote it. Format 12 added two
/// things: the house's usage counts at the end of the encoding
/// ([`without_usage`]), and at the end of each animator its flag that the
/// person's appearance is to be read again. This writes the animators
/// again, each without its last byte, which is that flag. So a state
/// pinned under format 11 can be shown to be the same state but for those
/// fields.
pub(super) fn format_11_bytes(world: &World) -> Vec<u8> {
    let mut old = world.clone();
    old.animators.clear();
    let mut encoded = without_usage(&old);
    assert_eq!(encoded.split_off(encoded.len() - 1), [0]);
    let count = world.animators.len() as u64;
    encoded.extend(postcard::to_allocvec(&count).unwrap());
    for (id, animator) in &world.animators {
        encoded.extend(postcard::to_allocvec(id).unwrap());
        let mut bytes = animator_12_bytes(animator);
        assert_eq!(bytes.pop(), Some(u8::from(animator.profile_stale)));
        encoded.extend(bytes);
    }
    encoded
}

/// Checks a state against the digest pinned for it under snapshot format
/// 8 ([`format_8_bytes`]) and under format 7 ([`format_7_bytes`]). Its
/// format 9 encoding is the format 8 one and three zero bytes.
///
/// Every pin in this file that holds a script's frames changed once with
/// format 10, for one reason: the original writes a return's target (0xfe
/// or 0xff) into the frame's node word before it pops the frame (0x474cea,
/// 0x474d1b), so the frame storage keeps that, not the node the frame
/// last ran. Before the pins were changed, each pinned state was dumped
/// under the old and the new interpreter and compared outside the
/// repository: everything but the frame storage was equal, the frame
/// storage's frame starts and unknown words were equal, and every word
/// that differed sits at a frame's node word (one past a multiple of
/// four) and now holds 0xfe or 0xff where it held a node of at most 250.
/// A later frame's local can land on such a word and start with it; the
/// capture of the Goth house's second tick shows one doing so.
pub(super) fn pinned(world: &World, format_8: &str, format_7: &str) {
    assert_eq!(digest(&format_8_bytes(world)), format_8);
    assert_eq!(digest(&format_7_bytes(world)), format_7);
}

/// A lot's encoding as snapshot format 6 wrote it, for a state reached
/// before load step 13. Two things changed since:
///
/// - Format 7 added two fields at the end of the encoding: the list of
///   fires, and each object's frame storage. This empties both, checks
///   that the encoding then ends in their two zero bytes, and drops them.
///   The frame storage is not empty in these states: it holds what the
///   trees that ran left behind. Format 6 did not record that.
/// - The factory now draws 32 numbers from the C runtime's random stream
///   for an object with graphics of its own. The two indicators the lot
///   starts with are such objects, so the stream is 64 draws further on
///   before the house's people are constructed. Their constructors draw
///   until a drawn value fits, so from another state they draw another
///   number of times: 7,084 where they drew 7,074. Nothing they draw is
///   kept. This puts the stream back in the state it had under format 6:
///   its initial state 1 advanced by `draws` numbers.
///
/// So a state pinned under format 6 can be shown to be the same state but
/// for the frame storage and the stream.
pub(super) fn format_6_bytes(world: &World, draws: u32) -> Vec<u8> {
    let mut old = world.clone();
    old.fires.clear();
    old.frame_storage.clear();
    old.crt_rng = sims_core::CrtRng::from_state(1);
    for _ in 0..draws {
        old.crt_rng.next_u15();
    }
    let mut encoded = format_7_bytes(&old);
    assert_eq!(encoded.split_off(encoded.len() - 2), [0; 2]);
    encoded
}

/// The digest of [`format_6_bytes`].
pub(super) fn format_6(world: &World, draws: u32) -> String {
    digest(&format_6_bytes(world, draws))
}

/// How many numbers the C runtime's random stream had drawn, under
/// format 6, once the Goth house's people were constructed.
pub(super) const DRAWS_6: u32 = 7074;

/// The digest of a lot's encoding as snapshot format 5 wrote it. Format 6
/// added the lot's rooms at the end of the encoding, and a lot whose rooms
/// have not been worked out encodes them as four zero bytes. This checks
/// that the format 6 encoding ends in those and digests the rest, so a
/// state pinned under format 5 can be shown to be the same state.
pub(super) fn format_5(world: &World, draws: u32) -> String {
    let encoded = format_6_bytes(world, draws);
    let (old, new) = encoded.split_at(encoded.len() - 4);
    assert_eq!(new, [0; 4]);
    digest(old)
}

/// The lot with the ground level's wall cells outside the lot's 52 tiles
/// zeroed. That is what those cells held here when the digests of format
/// 5 were pinned. They now hold a bare lot's bytes
/// ([`sims_sim::load::BARE_GROUND_WALL`]), as the original's do. Used to
/// show that a state pinned earlier differs from today's in those cells
/// only.
pub(super) fn with_zeroed_outer_walls(world: &World) -> World {
    let mut world = world.clone();
    let walls = &mut world.arrays.get_mut(&2).unwrap().data;
    for (cell, bytes) in walls.chunks_mut(14).enumerate() {
        if cell / 64 >= 52 || cell % 64 >= 52 {
            assert_eq!(bytes, sims_sim::load::BARE_GROUND_WALL);
            bytes.fill(0);
        }
    }
    world
}

/// The SHA-256 of `bytes`, as lowercase hex.
pub(crate) fn digest(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
