//! The scene tests and their shared fixtures.

use super::floors::{
    draw_grass_tile, floor_for_rotation, pool_inner_corners, rotate_cardinal_mask, shadow_origin,
};
use super::headline::{
    PERSON_HEADLINE_DEPTH_BIAS, PERSON_HEADLINE_Z_OFFSET, blit_headline_picture,
    blit_headline_sprite,
};
use super::held::held_by_in;
use super::objects::held;
use super::order::{wall_corner, wall_draw_key};
use super::placement::{part_screen, sprite_rise};
use super::walls::{
    edge_on_strip_lift, flat_trim_offset, shown_side, split_half, trim_anchor, trim_lift,
    trim_lights, within,
};
use super::*;

mod floors;
mod held;
mod moving_pass;
mod order;
mod placement;
mod scroll;
mod sprites;
mod walls;

fn camera(rotation: u8) -> Camera {
    Camera {
        zoom: Zoom::Near,
        rotation,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: crate::Focus::default(),
    }
}

fn no_attach(_: u16, _: usize) -> Option<SlotPoint> {
    None
}

fn no_list(_: u16) -> Option<(u16, usize)> {
    None
}

/// [`held`] for an object that is drawn.
fn held_drawn(
    objects: &CowMap<u16, Object>,
    slot: impl FnMut(u32, usize) -> Option<[f32; 3]>,
    attach: impl Fn(u16, usize) -> Option<SlotPoint>,
    id: u16,
    base: [f32; 3],
) -> (bool, [f32; 3]) {
    held(objects, slot, attach, no_list, id, base).expect("drawn")
}

fn person_object(id: u16, position: [i32; 3]) -> Object {
    use sims_formats::saved_objects::{Interaction, Person};
    let idle = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    let mut o = object(id, 77, position, &[]);
    o.person = Some(Box::new(Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; 128],
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }));
    o
}

/// Object `id` of `guid` at fine `position` with 64 object-data words,
/// `words` set and the rest 0, and nothing else set.
pub(crate) fn object(id: u16, guid: u32, position: [i32; 3], words: &[(usize, i16)]) -> Object {
    let mut data = vec![0; 64];
    for &(i, v) in words {
        data[i] = v;
    }
    Object {
        id,
        guid,
        footprint: [0; 4],
        position,
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

fn flat_lot(height: u8) -> Lot {
    let full = lot::FULL * lot::FULL;
    let empty = || lot::Level {
        floors: vec![0; full],
        walls: vec![WallCell::default(); full],
        rooms: None,
    };
    Lot {
        size: 52,
        heights: vec![[height; 4]; full],
        grass: vec![0; full],
        pool: vec![0xff; full],
        water: vec![0xff; full],
        levels: [empty(), empty()],
        outdoor_rooms: BTreeSet::new(),
        room_lights: BTreeMap::new(),
        room_fractions: BTreeMap::new(),
        outdoor_light: None,
        time_of_day: 0,
        house: 0,
        halves: BTreeMap::new(),
        lamps: [
            vec![Default::default(); full],
            vec![Default::default(); full],
        ],
        floor_rotation: 0,
    }
}

fn walled(lot: &mut Lot, walls: &[(i32, i32, u8)]) {
    for &(x, y, bit) in walls {
        lot.levels[0].walls[Lot::cell(x as usize, y as usize)].segments |= bit;
    }
}

fn order(lot: &Lot, rotation: u8) -> Vec<(i32, i32, u8)> {
    wall_order(&camera(rotation), lot, 0)
        .into_iter()
        .map(|(x, y, s)| (x, y, s.bit))
        .collect()
}
