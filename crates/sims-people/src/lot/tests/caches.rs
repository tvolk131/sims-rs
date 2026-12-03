//! The body and pose cache keys.

use super::*;

/// The bits of the unscaled body's drawn scale, 1.0.
const ONE: u32 = 0x3f80_0000;

/// Person data whose body-scale word (85) is `word`.
fn body_scale_data(word: i16) -> Vec<i16> {
    let mut data = vec![0; 256];
    data[crate::person::BODY_SCALE] = word;
    data
}

#[test]
fn body_cache_key_invalidates_on_authoritative_outfit_changes_and_fallback_transitions() {
    let slot = |suit: &str, texture: &str, has_head: Option<bool>| sims_sim::BoundSlot {
        suit: suit.into(),
        texture: texture.into(),
        has_head,
        order: 0,
        catalog: None,
    };
    let mut person = crate::person::tests::blank_person();
    person.data = vec![0; 80];
    let written = BTreeMap::new();
    let po = sims_sim::PersonOutfit {
        head: Some(slot("head_a", "HEAD-HEAD=h1", Some(true))),
        body: Some(slot("body_a", "BODY=b1", Some(false))),
        body_alt: None,
        extra_left: Some(slot("hand_l", "HAND=hl1", Some(false))),
        extra_right: Some(slot("hand_r", "HAND=hr1", Some(false))),
        accessories: Vec::new(),
        last_dressed: [0, 0, 0, 0],
        workwear_cache: None,
        initialized: true,
        next_attachment_order: 1,
    };
    let key = Key::of(100, written.clone(), &person, Some(&po));
    assert!(key.matches(100, &written, &person, Some(&po)));

    // Non-visual metadata changes on `PersonOutfit` (`last_dressed`,
    // `workwear_cache`, `has_head`) do not spuriously invalidate the body.
    let mut meta_only = po.clone();
    meta_only.last_dressed = [41, 2, 1, 0];
    meta_only.body.as_mut().unwrap().has_head = None;
    meta_only.workwear_cache = Some(sims_sim::WorkwearCache {
        job_type: 1,
        job_level: 2,
        body_suit: "work".into(),
        body_tex: "BODY=work".into(),
        body_alt_suit: String::new(),
    });
    assert!(key.matches(100, &written, &person, Some(&meta_only)));

    // Each rendered slot change invalidates immediately.
    let mut body_changed = po.clone();
    body_changed.body = Some(slot("body_costume", "BODY=b1", Some(false)));
    assert!(!key.matches(100, &written, &person, Some(&body_changed)));

    let mut tex_changed = po.clone();
    tex_changed.body.as_mut().unwrap().texture = "BODY=b2".into();
    assert!(!key.matches(100, &written, &person, Some(&tex_changed)));

    let mut cat_changed = po.clone();
    cat_changed.body.as_mut().unwrap().catalog = Some("GameData/Skins/alt.cmx".into());
    assert!(!key.matches(100, &written, &person, Some(&cat_changed)));

    let mut alt_added = po.clone();
    alt_added.body_alt = Some(slot("hat_alt", "", Some(false)));
    assert!(!key.matches(100, &written, &person, Some(&alt_added)));

    let mut hand_changed = po.clone();
    hand_changed.extra_left = Some(slot("hand_l_point", "HAND=hl2", Some(false)));
    assert!(!key.matches(100, &written, &person, Some(&hand_changed)));

    let mut head_changed = po.clone();
    head_changed.head = Some(slot("head_costume", "HEAD-HEAD=h2", Some(true)));
    assert!(!key.matches(100, &written, &person, Some(&head_changed)));

    let mut acc_added = po.clone();
    acc_added
        .accessories
        .push(slot("prop_item", "", Some(false)));
    assert!(!key.matches(100, &written, &person, Some(&acc_added)));

    // Reordering live attachments (e.g., rebinding head after attaching
    // headwear) invalidates the cache key.
    let mut reordered = acc_added.clone();
    reordered.head.as_mut().unwrap().order = 10;
    reordered.accessories[0].order = 5;
    let acc_key = Key::of(100, written.clone(), &person, Some(&acc_added));
    assert!(!acc_key.matches(100, &written, &person, Some(&reordered)));

    // Accessory-only live outfit is authoritative and invalidates on live
    // accessory changes even when `person.accessories` is unchanged.
    let mut acc_only = sims_sim::PersonOutfit::new();
    acc_only.accessories.push(slot("prop_a", "", Some(false)));
    assert!(person_outfit_is_authoritative(&acc_only));
    let acc_only_key = Key::of(100, written.clone(), &person, Some(&acc_only));
    assert!(acc_only_key.matches(100, &written, &person, Some(&acc_only)));
    acc_only.accessories[0].suit = "prop_b".into();
    assert!(!acc_only_key.matches(100, &written, &person, Some(&acc_only)));

    // Transitioning between authoritative and fallback invalidates.
    assert!(!key.matches(100, &written, &person, None));
    let fb_key = Key::of(100, written.clone(), &person, None);
    assert!(fb_key.matches(100, &written, &person, None));
    assert!(!fb_key.matches(100, &written, &person, Some(&po)));

    // Fallback invalidates on accessory add even when `appearance[0]` is empty.
    person
        .accessories
        .push(sims_formats::saved_objects::Accessory {
            name: "prop_item".into(),
            binding: String::new(),
        });
    assert!(!fb_key.matches(100, &written, &person, None));
}

#[test]
fn pose_cache_key_and_terrain_height_follow_animator_offset() {
    let mut world = World::empty();
    world.size = 64;
    // Raise tile (12, 13) to altitude 32 while keeping tile (10, 15) flat at 0.
    let mut altitude = vec![0u8; 64 * 64 * 4];
    let at_shifted = (12 * 64 + 13) * 4;
    altitude[at_shifted..at_shifted + 4].fill(32);
    world.arrays.insert(
        0,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 4,
            encoding: 0,
            data: altitude,
        },
    );

    let mut animator = Animator::new(0);
    // Base position at fine (160, 240) -> tile (10, 15), flat terrain.
    animator.position = [160.0, 240.0, 0.0].map(F32::from_f32);
    let placed_zero = animator.placed_position().unwrap();
    let ground_zero = sims_sim::head::ground_height(&world, [placed_zero[0], placed_zero[1]])
        .unwrap()
        .to_f32();
    assert_eq!(ground_zero, 0.0);

    let key =
        PoseCacheKey::from_state(&animator, placed_zero, ground_zero.to_bits(), ONE, None, "");
    assert!(key.matches(&animator, placed_zero, ground_zero.to_bits(), ONE, None, ""));
    // A body scale (person data word 85) the parts are skinned at is part
    // of the key: a new one skins them again.
    let half = crate::person::drawn_body_scale(&body_scale_data(50)).to_bits();
    assert!(!key.matches(
        &animator,
        placed_zero,
        ground_zero.to_bits(),
        half,
        None,
        ""
    ));

    // Applying curved-track offset (40, -32, 0) moves placed fine position
    // to (200, 208) -> tile (12, 13), which invalidates the pose cache even
    // though `animator.position` did not change, and samples the raised
    // terrain height at tile (12, 13).
    animator.offset = [40.0, -32.0, 0.0].map(F32::from_f32);
    let placed_shifted = animator.placed_position().unwrap();
    assert_eq!(placed_shifted.map(F32::to_f32), [200.0, 208.0, 0.0]);
    let ground_shifted =
        sims_sim::head::ground_height(&world, [placed_shifted[0], placed_shifted[1]])
            .unwrap()
            .to_f32();
    assert!(
        ground_shifted > 0.0,
        "expected raised ground at shifted tile"
    );
    assert!(!key.matches(
        &animator,
        placed_shifted,
        ground_zero.to_bits(),
        ONE,
        None,
        ""
    ));
    assert!(!key.matches(
        &animator,
        placed_shifted,
        ground_shifted.to_bits(),
        ONE,
        None,
        ""
    ));

    // Native negative-edge body visibility (`0x590b9f`, `0x590bb6`):
    // fine (24, 24) on tile (1, 1) with offset (-32, 0) or (0, -32) crosses
    // below 0 and hides the body draw.
    assert!(placed_in_lot_bounds([0.0, 0.0, 0.0].map(F32::from_f32)));
    assert!(placed_in_lot_bounds([-0.0, 24.0, 0.0].map(F32::from_f32)));
    assert!(placed_in_lot_bounds([24.0, 24.0, 0.0].map(F32::from_f32)));
    assert!(!placed_in_lot_bounds([-8.0, 24.0, 0.0].map(F32::from_f32)));
    assert!(!placed_in_lot_bounds([24.0, -8.0, 0.0].map(F32::from_f32)));
    assert!(!placed_in_lot_bounds(
        [f32::NAN, 24.0, 0.0].map(F32::from_f32)
    ));
}

#[test]
fn pose_cache_key_invalidates_when_layer_interpolate_flips_at_unchanged_phase() {
    let mut fg = Layer::start("walk", F32::from_f32(100.0), 2, true, 0, false, 6);
    fg.mode = 1;
    fg.set_speed(F32::from_f32(2.0));
    fg.update(0).unwrap();
    fg.update(50).unwrap();
    fg.phase = F32::from_f32(0.25);
    assert!(!fg.interpolate());

    let mut animator = Animator::new(50);
    animator.position = [160.0, 240.0, 0.0].map(F32::from_f32);
    animator.foreground = Some(fg.clone());
    let placed = animator.placed_position().unwrap();
    let key = PoseCacheKey::from_state(&animator, placed, 0.0f32.to_bits(), ONE, None, "");
    assert!(key.matches(&animator, placed, 0.0f32.to_bits(), ONE, None, ""));

    // Zero-delta refresh leaves `phase` identical while setting `previous == current`,
    // flipping `Layer::interpolate()` from `false` to `true`: cache must miss.
    fg.update(50).unwrap();
    fg.phase = F32::from_f32(0.25);
    assert!(fg.interpolate());
    animator.foreground = Some(fg);
    assert!(!key.matches(&animator, placed, 0.0f32.to_bits(), ONE, None, ""));
}
