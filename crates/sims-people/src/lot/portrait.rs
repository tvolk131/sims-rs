//! A person type's relationship faces (`BMP_` 2003) built at run time, as
//! 1.91 builds them when the type's character file has none.
//!
//! **What asks for them.** `0x4e94a4(index, image)` gives the strip of
//! five 40×40 faces for the person type at `index` in the interface's
//! table of person types (`0x6f2698`, 0x44 bytes an entry). The dialog's
//! relationship icon (`0x4367ae`) and the relationship panel's card
//! (`0x5283c0`) call it. The icon shows the third face (`0x4367dd..
//! 0x4367fb`: a fifth of the width, offset by two fifths); the card picks
//! a face by the relationship's score (`0x5283fa..0x528424`). It tries, in
//! order:
//!
//! 1. Slot 2 of the entry (`+0x1c`, an image and a dirty byte at `+0x20`).
//!    When the dirty byte is set, it first builds the faces again without
//!    writing them (`0x4e8c5d(index, 8, 0)`, `0x4e94d0`).
//! 2. `BMP_` 2003 of the type's character file (`0x4e9260(entry, 0x7d3)`),
//!    kept in slot 2 (`0x4e899e(2)`).
//! 3. Otherwise it builds them and writes them into the file
//!    (`0x4e8c5d(index, 8, 1)`, `0x4e952c`; `0x4e8dc8` → `0x4e9000` saves
//!    `BMP_` 2003 under the name at `0x6c9e0c`).
//!
//! **Whose face is built** (`0x4e8c5d` with flags 8). The first person of
//! the type on the lot, in the lot's person registry order (`0x4e9608`).
//! With no one of the type on the lot, and when the type's definition
//! passes its own test (virtual `+0x20` at `0x4e8cc6`: the type's file is
//! writable), 1.91 makes a person of the type (`0x4e9652`, through the
//! object factory at `0x4e9692`, which can fail) and removes it after
//! (`0x4e8fc0` → `0x44123f`). Either way the person is dressed before each
//! frame (`0x4e7801`).
//!
//! **How it is drawn.** Flag 8 is `0x4e7448`: five 40×40 frames of the
//! head at pitch −5° and yaw +18°, on red through green
//! ([`caf_preview::PortraitKind::Relationship2003`]).
//!
//! [`People::render_relationship_strip`] draws a body as `0x4e7448` does:
//! the body `People` has loaded for the person on the lot, as it is, or
//! else the type's default outfit. It does not dress either one again, and
//! it does not make 1.91's temporary person, so it runs no creation,
//! eligibility test or dressing.
//! Which of the three steps applies (the slot, the file, the build), and
//! the build's side effects (the temporary person and the file write), are
//! the caller's: see decision
//! `20261203-sims-people-rel-portrait-fpu-and-render-zoom`.

use super::*;
use crate::caf_preview::{self, PortraitKind};
use crate::raster::Canvas;

/// The face of the relationship strip that the dialog's relationship icon
/// (`0x4367ae`) shows, counting from 0 (`0x4367f3`: two fifths of the
/// width in).
pub const REL_ICON_FACE: u32 = 2;

/// The first person of the type `guid` on the lot, in the person
/// registry's order (`0x4e9608` walks `[registry + 0x84]`, which
/// [`World::people`] keeps), or None when no one of the type is on the
/// lot.
pub fn relationship_sitter(world: &World, guid: u32) -> Option<u16> {
    world.people.iter().copied().find(|id| {
        world
            .objects
            .get(id)
            .is_some_and(|o| o.guid == guid && o.person.is_some())
    })
}

/// A person record that names no body, so [`Cast::residents_in`] dresses
/// it in the type's default outfit: the type's body strings, under any
/// rows the simulation wrote.
pub(crate) fn blank_record() -> Person {
    let idle = sims_formats::saved_objects::Interaction {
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
    Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: Vec::new(),
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }
}

impl People {
    /// Draws the relationship strip (`BMP_` 2003, 200×40) of the person
    /// type `guid` as `0x4e7448` draws it: from the body `People` has
    /// loaded for the first person of the type on the lot
    /// ([`relationship_sitter`], `0x4e9608`), or, with no one of the type
    /// on the lot, from the type's default outfit. Call [`People::update`]
    /// first, so the people on the lot are loaded.
    ///
    /// 1.91 dresses the person again before each frame (`0x4e7801` →
    /// `0x58a178`), on the lot too. This draws the loaded body as it is.
    ///
    /// Off the lot this stands in for 1.91's temporary person
    /// (`0x4e9652`) without making one: it neither checks the type's
    /// eligibility (`0x4e8cc6`) nor runs the person's creation and
    /// dressing, so the outfit is the port's default, not one 1.91's
    /// scripts chose.
    ///
    /// An error when the person on the lot has no body loaded, or when the
    /// type is not a person type or its body cannot be loaded.
    pub fn render_relationship_strip(&self, world: &World, guid: u32) -> Result<Canvas, String> {
        let kind = PortraitKind::Relationship2003;
        if let Some(id) = relationship_sitter(world, guid) {
            let loaded = self
                .people
                .get(&id)
                .ok_or_else(|| format!("person {id} is not loaded (call People::update first)"))?;
            let (body, _) = loaded.body.as_ref().map_err(Clone::clone)?;
            return caf_preview::render_portrait(body, kind);
        }
        let record = blank_record();
        let resident = self
            .cast
            .residents_in(world, [(0, guid, &record)])?
            .into_iter()
            .next()
            .ok_or_else(|| format!("type {guid:#010x} is not a person type"))?;
        let (body, _) = Body::load_lenient(&self.assets, &resident.skeleton, &resident.outfit)?;
        caf_preview::render_portrait(&body, kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: u16, guid: u32, record: bool) -> sims_sim::Object {
        sims_sim::Object {
            id,
            guid,
            footprint: [0; 4],
            position: [0, 0, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: Default::default(),
            data: Vec::new(),
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: 0,
            relationships: Vec::new(),
            slots: Vec::new(),
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: record.then(|| Box::new(blank_record())),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    /// `0x4e9608` takes the registry's order, not the object IDs': the
    /// later-registered person with the lower ID is not the one drawn.
    /// An object of the type that is not a person, and a person who is
    /// not in the registry, are passed over.
    #[test]
    fn the_sitter_is_the_first_of_the_type_in_registry_order() {
        const TYPE: u32 = 0x1234_5678;
        let mut world = World::empty();
        for object in [
            person(9, TYPE, true),
            person(4, TYPE, true),
            person(2, TYPE, false),
            person(1, TYPE, true),
            person(7, 0x0bad_0bad, true),
        ] {
            world.objects.insert(object.id, object);
        }
        world.people = vec![7, 2, 9, 4];
        assert_eq!(relationship_sitter(&world, TYPE), Some(9));
        world.people = vec![4, 9];
        assert_eq!(relationship_sitter(&world, TYPE), Some(4));
        world.people = vec![7];
        assert_eq!(relationship_sitter(&world, TYPE), None);
        assert_eq!(relationship_sitter(&world, 0x0bad_0bad), Some(7));
    }

    /// The face the dialog's relationship icon cuts out
    /// (`0x4367dd..0x4367fb`) is the middle one of the five, on the
    /// strip's middle colour.
    #[test]
    fn the_relationship_icon_shows_the_middle_face() {
        let [w, h] = caf_preview::REL_2003_STRIP_SIZE;
        assert_eq!(caf_preview::REL_2003_FRAME_SIZE, [w / 5, h]);
        assert_eq!(REL_ICON_FACE * (w / 5), 80);
        assert_eq!(
            caf_preview::REL_2003_BG_565[REL_ICON_FACE as usize],
            caf_preview::pack_rgb565([0x40, 0x5d, 0x5f])
        );
    }

    /// The off-lot record names no body, which is what makes
    /// [`Cast::residents_in`] dress it from the type's body strings.
    #[test]
    fn the_off_lot_record_names_no_body() {
        let record = blank_record();
        assert!(record.appearance.iter().all(String::is_empty));
        assert!(record.accessories.is_empty());
        assert!(record.data.is_empty());
    }
}
