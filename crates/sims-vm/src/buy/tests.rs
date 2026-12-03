//! Unit tests for sell refunds.

use super::SellRefund;

/// `0x487e88..0x487eac` and `0x50cd60..0x50cd6f`: `ftol(value * factor +
/// 0.5f)`, truncating toward zero, with the single-precision 0.8.
#[test]
fn sell_refunds_scale_and_round_like_the_original() {
    assert_eq!(SellRefund::Full.refund(125), 125);
    assert_eq!(SellRefund::Scaled.refund(125), 100);
    assert_eq!(SellRefund::Scaled.refund(1), 1);
    assert_eq!(SellRefund::Scaled.refund(3), 2);
    assert_eq!(SellRefund::Scaled.refund(-5), -3);
    assert_eq!(SellRefund::Nothing.refund(900), 0);
    // The prompt rounds every mode, a fully refunded negative value too.
    assert_eq!(SellRefund::Full.shown(125), 125);
    assert_eq!(SellRefund::Full.shown(-5), -4);
    assert_eq!(SellRefund::Scaled.shown(125), 100);
    assert_eq!(SellRefund::Nothing.shown(900), 0);
}

mod permissions {
    //! `0x4352e8` (`CanPickUp`) and `0x435440` (`CanDelete`) on a synthetic
    //! lot built in memory: no game data.
    use crate::buy::BuyRefusal;
    use crate::{DEFINITION_WORDS, Interpreter, Library, LibraryData, Program, Stream};
    use sims_content::Catalog;
    use sims_formats::lot::Array;
    use sims_formats::saved_objects::Slot;
    use sims_sim::{Object, World};
    use std::collections::BTreeMap;

    const GUID: u32 = 0x500;
    /// Data word 43 with both the pickup (`0x02`) and delete (`0x08`) bits.
    const MOVABLE: i16 = 0x0a;

    fn program() -> Program {
        let mut words = [0; DEFINITION_WORDS];
        words[9] = 4;
        Program {
            global: 0,
            semi_globals: BTreeMap::from([(0, None)]),
            libraries: BTreeMap::from([(
                0,
                Library::from(LibraryData {
                    definitions: BTreeMap::from([(128, words)]),
                    definition_order: vec![128],
                    ..LibraryData::default()
                }),
            )]),
            careers: None,
            career_texts_end: false,
            labels_hold_no_token: false,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        }
    }

    fn catalog() -> Catalog {
        Catalog {
            global: 0,
            objects: vec![sims_content::Object {
                guid: GUID,
                resource: 0,
                chunk: 128,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(GUID, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        }
    }

    /// An object on tile (`x`, 2) with data word 43 `buy_flags` and the
    /// given slot occupants (slot 0 first).
    fn object(id: u16, x: i32, buy_flags: i16, slots: &[i16]) -> Object {
        let mut data = vec![0; 72];
        data[43] = buy_flags;
        Object {
            id,
            guid: GUID,
            footprint: [0; 4],
            position: [x * 16 + 8, 2 * 16 + 8, 1],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data,
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: slots
                .iter()
                .map(|&object| Slot { unknown: 0, object })
                .collect(),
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

    /// Object 1, a surface on tile (1, 2), holds objects 2 (slot 1) and 3
    /// (slot 2); slot 0 holds object 4. Every object can be picked up and
    /// deleted, and object 1's tile has no ground-level flags.
    fn world() -> World {
        let mut world = World::empty();
        world.size = 8;
        world.arrays.insert(
            8,
            Array {
                width: 64,
                height: 64,
                stride: 1,
                encoding: 0,
                data: vec![0; 64 * 64],
            },
        );
        world.objects.insert(1, object(1, 1, MOVABLE, &[4, 2, 3]));
        for (id, x) in [(2, 3), (3, 4), (4, 5)] {
            world.objects.insert(id, object(id, x, MOVABLE, &[]));
        }
        world.order = vec![1, 2, 3, 4];
        world
    }

    fn set(world: &mut World, id: u16, index: usize, value: i16) {
        world.objects.get_mut(&id).unwrap().data[index] = value;
    }

    fn check(world: &World, bypass: bool) -> (Result<(), BuyRefusal>, Result<(), BuyRefusal>) {
        let (program, catalog) = (program(), catalog());
        let interpreter = Interpreter {
            move_objects: bypass,
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        (
            interpreter.pick_up_check(world, 1).unwrap(),
            interpreter.delete_check(world, 1).unwrap(),
        )
    }

    /// The three codes `0x4352e8` leaves in `0x6e4acc`, and `0x435440`'s
    /// uncoded refusals.
    #[test]
    fn pickup_refusals_carry_one_point_nine_one_codes() {
        let codes = [
            BuyRefusal::NotMovable,
            BuyRefusal::InUse,
            BuyRefusal::LockedTile,
            BuyRefusal::Uncoded,
        ]
        .map(BuyRefusal::code);
        assert_eq!(codes, [0x25, 0x26, 0x27, 0]);

        let mut world = world();
        world.objects.get_mut(&1).unwrap().slots.truncate(1);
        assert_eq!(check(&world, false), (Ok(()), Ok(())));

        let mut flags = world.clone();
        set(&mut flags, 1, 43, 0x08);
        assert_eq!(check(&flags, false).0, Err(BuyRefusal::NotMovable));

        for (index, value) in [(62, 1), (8, 0x20)] {
            let mut used = world.clone();
            set(&mut used, 1, index, value);
            assert_eq!(check(&used, false).0, Err(BuyRefusal::InUse));
        }
        // A negative use count is not in use.
        let mut negative = world.clone();
        set(&mut negative, 1, 62, -1);
        assert_eq!(check(&negative, false).0, Ok(()));

        // Bit 0x20 of the ground-level flags of tile (1, 2).
        let mut locked = world.clone();
        locked.arrays.get_mut(&8).unwrap().data[64 + 2] = 0x20;
        assert_eq!(check(&locked, false).0, Err(BuyRefusal::LockedTile));

        // Pickable but not deletable: no code.
        let mut keep = world.clone();
        set(&mut keep, 1, 43, 0x02);
        assert_eq!(check(&keep, false), (Ok(()), Err(BuyRefusal::Uncoded)));
    }

    /// Slots are asked from the last down to slot 1, and the first refusal
    /// is the one reported; slot 0 is never asked.
    #[test]
    fn children_are_asked_last_slot_first_and_slot_zero_never() {
        let mut world = world();
        // Slot 1 is in use, slot 2 cannot move: slot 2 answers first.
        set(&mut world, 2, 62, 1);
        set(&mut world, 3, 43, 0);
        assert_eq!(
            check(&world, false),
            (Err(BuyRefusal::NotMovable), Err(BuyRefusal::NotMovable))
        );
        // With slot 2 cleared, slot 1's refusal shows.
        set(&mut world, 3, 43, MOVABLE);
        assert_eq!(check(&world, false).0, Err(BuyRefusal::InUse));

        // Slot 0's occupant refusing changes nothing, and a surface
        // carrying only slot 0 can be deleted.
        let mut world = self::world();
        set(&mut world, 4, 43, 0);
        assert_eq!(check(&world, false).0, Ok(()));
        world.objects.get_mut(&1).unwrap().slots.truncate(1);
        assert_eq!(check(&world, false), (Ok(()), Ok(())));

        // A child's refusal ends the check before the parent's tile.
        let mut world = self::world();
        set(&mut world, 3, 43, 0);
        world.arrays.get_mut(&8).unwrap().data[64 + 2] = 0x20;
        assert_eq!(check(&world, false).0, Err(BuyRefusal::NotMovable));

        // Delete refuses an occupied surface whose children all pass.
        assert_eq!(
            check(&self::world(), false),
            (Ok(()), Err(BuyRefusal::Uncoded))
        );
    }

    /// The bypass flag at `0x6e4ad4` defaults to off; set, it passes every
    /// pickup check at once (`0x435306`: children and tile unasked) and the
    /// delete flag, but the port's delete still refuses occupied slots.
    #[test]
    fn bypass_flag_is_off_by_default_and_passes_pickup_at_once() {
        let (program, catalog) = (program(), catalog());
        assert!(!Interpreter::new(&program, &catalog, Stream::Global).move_objects);

        let mut world = world();
        set(&mut world, 1, 43, 0);
        set(&mut world, 1, 62, 3);
        // Slot 2's occupant is one the port's guard refuses even with the
        // bypass set: asked, it would refuse the surface too.
        world.indicators[0] = 3;
        world.arrays.get_mut(&8).unwrap().data[64 + 2] = 0x20;
        assert_eq!(check(&world, false).0, Err(BuyRefusal::NotMovable));
        assert_eq!(check(&world, true), (Ok(()), Err(BuyRefusal::Uncoded)));
        let interpreter = Interpreter {
            move_objects: true,
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        assert_eq!(
            interpreter.pick_up_check(&world, 3).unwrap(),
            Err(BuyRefusal::Uncoded)
        );

        world.objects.get_mut(&1).unwrap().slots.truncate(1);
        assert_eq!(check(&world, true), (Ok(()), Ok(())));
        assert_eq!(
            check(&world, false),
            (Err(BuyRefusal::NotMovable), Err(BuyRefusal::NotMovable))
        );
    }
}
