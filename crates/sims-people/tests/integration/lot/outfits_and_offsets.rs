//! Costume suits and accessories, and negative animator offsets at the
//! lot edge.

use super::*;

/// Verifies end-to-end that `sims-vm`'s `dress_person` (`world.person_outfits`)
/// drives `sims-people` for costume suits (`6..=60`, including head swaps and
/// variants), that a missing optional slot warns without hiding the person, and
/// that an accessory attached to a Sim with empty `person.appearance[0]` renders
/// in both the authoritative `person_outfits` path and the fallback path.
#[test]
fn costume_suits_and_empty_appearance_accessories_render_through_world_person_outfits() {
    let Some(root) = install() else {
        return;
    };
    let house = fixture_house(&root);
    let frames = Frames::parse("0+1").unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], frames).expect("load house");
    lot.wait_for_answers();
    for _ in 0..3 {
        lot.step().expect("initial ticks");
    }
    // Pick the first placed adult human resident without hardcoding names or IDs.
    let sim_id = lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            let p = obj.person.as_ref()?;
            let age = p.data.get(58).copied().unwrap_or(0);
            let kind = p.data.get(65).copied().unwrap_or(0);
            (age >= 18 && (kind & 6) == 0 && lot.world().animators.contains_key(&id)).then_some(id)
        })
        .expect("placed adult resident");

    // Derive the selected resident's skeleton name from the house cast rather
    // than hardcoding a skeleton name.
    let cast = Cast::of_house(&root, &house).expect("cast");
    let sim_obj = &lot.world().objects[&sim_id];
    let sim_skeleton = cast
        .residents_in(
            lot.world(),
            [(sim_id, sim_obj.guid, sim_obj.person.as_deref().unwrap())],
        )
        .expect("resident skeleton")
        .into_iter()
        .next()
        .expect("resident entry")
        .skeleton;

    let mut people = People::open(&root, &house).expect("open People");
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Default::default(),
    };
    // Render ONLY `sim_id` (removing other animators from a cloned world) so
    // every drawn pixel on `canvas` is owned strictly by `sim_id`.
    let render_sim = |people: &mut People, world: &World, cam: &mut LotCamera| {
        let mut isolated = world.clone();
        isolated.animators.retain(|&id, _| id == sim_id);
        let pos = isolated.objects[&sim_id].position;
        cam.center_on([pos[0], pos[1]], [256, 256]);
        let mut canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn = people.draw_on_lot(&isolated, cam, &mut canvas);
        assert_eq!(drawn.people, 1, "isolated render must draw target resident");
        let (posed, problems) = people.posed(&isolated, 2);
        assert!(problems.is_empty(), "{problems:?}");
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("target resident posed")
            .body;
        let appearances: Vec<String> = body.parts.iter().map(|p| p.appearance.clone()).collect();
        let head_meshes: Vec<String> = body
            .parts
            .iter()
            .filter(|p| {
                body.skeleton.bones[p.bone]
                    .name
                    .eq_ignore_ascii_case("HEAD")
            })
            .map(|p| p.mesh.name.clone())
            .collect();
        (canvas, appearances, head_meshes)
    };

    let apply_suit = |lot: &mut Lot, suit: i16, variant: i16| {
        let saved = lot.save().expect("save lot");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world precedes tail");
        let mut world = saved.world().clone();
        let person = world
            .objects
            .get_mut(&sim_id)
            .and_then(|o| o.person.as_mut())
            .expect("resident");
        person.data[8] = suit;
        person.data[21] = variant;
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        lot.restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
        lot.step().expect("step with frame dress");
    };

    // Baseline everyday suit (0).
    apply_suit(&mut lot, 0, 0);
    assert!(people.update(lot.world()).is_empty());
    let base_body = lot
        .world()
        .person_outfits
        .get(&sim_id)
        .and_then(|po| po.body.as_ref())
        .expect("everyday suit binds body slot")
        .suit
        .clone();
    let (base_canvas, base_apps, base_heads) = render_sim(&mut people, lot.world(), &mut camera);
    assert!(
        base_apps.iter().any(|a| a == &base_body),
        "everyday suit must render bound body {base_body:?}, got {base_apps:?}"
    );
    assert!(!base_heads.is_empty());
    let base_pie = people
        .pie_head(sim_id, [128, 128], sims_people::pie_head::Look::neutral())
        .expect("everyday pie head");
    let base_pie_vp = people
        .pie_head_in_viewport(
            sim_id,
            [256, 256],
            [128, 128],
            Zoom::Near,
            sims_people::pie_head::Look::neutral(),
        )
        .expect("everyday pie head in viewport");

    // Costume suits (6, 41, 42, 55 variants 0 and 3) must dress into distinct
    // bound body appearances and target-owned pixels, and head-swapping suits
    // must update both lot head geometry and pie-menu 3D head entry points.
    let mut costume_bodies = Vec::new();
    for (suit, variant, expect_head_swap) in [
        (6, 0, true),
        (41, 0, false),
        (42, 0, false),
        (55, 0, true),
        (55, 3, true),
    ] {
        apply_suit(&mut lot, suit, variant);
        let po = lot
            .world()
            .person_outfits
            .get(&sim_id)
            .expect("dressed person_outfits entry");
        assert_eq!(po.last_dressed[0], i32::from(suit));
        assert_eq!(po.last_dressed[1], i32::from(variant));
        let bound_body = po
            .body
            .as_ref()
            .unwrap_or_else(|| panic!("suit {suit} v{variant} must bind body slot"))
            .suit
            .clone();
        let problems = people.update(lot.world());
        let (canvas, apps, heads) = render_sim(&mut people, lot.world(), &mut camera);
        assert!(
            apps.iter().any(|a| a == &bound_body),
            "suit {suit} v{variant} must render bound body {bound_body:?}, got {apps:?} (problems: {problems:?})"
        );
        assert_ne!(
            bound_body, base_body,
            "suit {suit} v{variant} must not fall back to everyday body {base_body:?}"
        );
        assert!(
            changed(&base_canvas, &canvas, None) > 0,
            "suit {suit} v{variant} must render visibly distinct target-owned pixels"
        );
        if expect_head_swap {
            assert_ne!(
                heads, base_heads,
                "suit {suit} v{variant} must swap the rendered head mesh"
            );
            let pie = people
                .pie_head(sim_id, [128, 128], sims_people::pie_head::Look::neutral())
                .expect("costume pie head");
            assert_ne!(
                pie.rgba, base_pie.rgba,
                "suit {suit} v{variant} must update People::pie_head pixels"
            );
            let pie_vp = people
                .pie_head_in_viewport(
                    sim_id,
                    [256, 256],
                    [128, 128],
                    Zoom::Near,
                    sims_people::pie_head::Look::neutral(),
                )
                .expect("costume pie head in viewport");
            assert_ne!(
                pie_vp.canvas.rgba, base_pie_vp.canvas.rgba,
                "suit {suit} v{variant} must update People::pie_head_in_viewport pixels"
            );
        }
        costume_bodies.push((suit, variant, bound_body));
    }
    // Variants 0 and 3 of suit 55 resolve distinct body meshes.
    assert_ne!(
        costume_bodies[3].2, costume_bodies[4].2,
        "suit 55 variants 0 and 3 should resolve distinct body appearances"
    );

    // Restore everyday suit 0 (whose body mesh contains `BODY`) for the
    // resilience and empty-appearance accessory checks below.
    apply_suit(&mut lot, 0, 0);
    let assets = Assets::scan(&root).expect("scan assets");

    // Resilience: an unresolvable optional accessory in `person_outfits` emits
    // a warning without hiding the rest of the Sim.
    {
        let mut world = lot.world().clone();
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .accessories
            .push(sims_sim::BoundSlot {
                suit: "nonexistent_optional_slot_xyz".into(),
                texture: String::new(),
                has_head: Some(false),
                order: 999,
                catalog: None,
            });
        let warnings = people.update(&world);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("nonexistent_optional_slot_xyz")),
            "expected warning for missing optional slot, got {warnings:?}"
        );
        let (posed, _) = people.posed(&world, 2);
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("Sim still renders despite missing optional slot")
            .body;
        assert!(!body.parts.is_empty());

        // Missing matched override texture warns and follows `0x5d1486`
        // ("Flesh" if present, else untextured — never mesh default) without
        // hiding the Sim.
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .accessories
            .pop();
        let body_suit = world.person_outfits[&sim_id]
            .body
            .as_ref()
            .unwrap()
            .suit
            .clone();
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .body
            .as_mut()
            .unwrap()
            .texture = "BODY=nonexistent_override_tex_xyz".into();
        let tex_warnings = people.update(&world);
        assert!(
            tex_warnings
                .iter()
                .any(|w| w.contains("nonexistent_override_tex_xyz")),
            "expected warning for missing override texture, got {tex_warnings:?}"
        );
        let (posed, _) = people.posed(&world, 2);
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("Sim still renders despite missing override texture")
            .body;
        let body_part = body
            .parts
            .iter()
            .find(|p| p.appearance == body_suit)
            .expect("body part still attached despite missing override texture");
        let expected_flesh = sims_people::appearance::builtin_material_rgba("Flesh").unwrap();
        assert_eq!(
            body_part.texture_name.as_deref(),
            Some("Flesh"),
            "missing matched override must fall back to built-in 0x5d1486/0x5d41db Flesh material"
        );
        assert_eq!(
            body_part.texture.rgba, expected_flesh,
            "missing matched override must use built-in Flesh diffuse color, not mesh default"
        );
    }

    // Bug #2 & P1 regression: dynamically discover two real renderable
    // accessory appearances from the install catalog (no hardcoded asset names)
    // and test authoritative, accessory-only live, and fallback paths on a Sim
    // whose `person.appearance[0]` is empty.
    let skel =
        sims_people::appearance::load_skeleton(&assets, &sim_skeleton).expect("resident skel");
    let mut acc_names = sims_people::appearance::appearance_names(&assets).filter_map(|name| {
        if !name.starts_with("suit-") {
            return None;
        }
        let app = sims_people::appearance::load_appearance(&assets, name).ok()?;
        if app.bindings.is_empty() {
            return None;
        }
        let outfit = sims_people::Outfit {
            parts: vec![(name.to_owned(), String::new())],
        };
        Body::load(&assets, &skel.name, &outfit)
            .ok()
            .map(|_| name.to_owned())
    });
    let acc_name = acc_names
        .next()
        .expect("install has at least one renderable suit-* accessory");
    let acc_name_2 = acc_names
        .next()
        .expect("install has at least two renderable suit-* accessories");

    let mut world = lot.world().clone();
    {
        let person = world
            .objects
            .get_mut(&sim_id)
            .and_then(|o| o.person.as_mut())
            .unwrap();
        person.appearance = Default::default();
        person.accessories.clear();
    }
    // 1. Authoritative `person_outfits` path with empty `person.appearance[0]`.
    world
        .person_outfits
        .get_mut(&sim_id)
        .unwrap()
        .accessories
        .clear();
    assert!(people.update(&world).is_empty());
    let (auth_without, _, _) = render_sim(&mut people, &world, &mut camera);
    world
        .person_outfits
        .get_mut(&sim_id)
        .unwrap()
        .accessories
        .push(sims_sim::BoundSlot {
            suit: acc_name.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: 999,
            catalog: None,
        });
    assert!(people.update(&world).is_empty());
    let (auth_with, auth_apps, _) = render_sim(&mut people, &world, &mut camera);
    assert!(
        auth_apps.iter().any(|a| a.eq_ignore_ascii_case(&acc_name)),
        "authoritative path must include accessory {acc_name:?}: {auth_apps:?}"
    );
    assert!(
        changed(&auth_without, &auth_with, None) > 0,
        "authoritative path accessory {acc_name:?} must change rendered pixels"
    );

    // 2. Accessory-only live `person_outfits` (no base slots, saved
    //    `person.accessories` unchanged) renders the live accessory and
    //    invalidates cleanly when the live accessory changes.
    {
        let mut acc_only = sims_sim::PersonOutfit::new();
        let o1 = acc_only.next_order();
        acc_only.accessories.push(sims_sim::BoundSlot {
            suit: acc_name.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: o1,
            catalog: None,
        });
        world.person_outfits.insert(sim_id, acc_only);
        assert!(people.update(&world).is_empty());
        let (_, acc_only_apps_1, _) = render_sim(&mut people, &world, &mut camera);
        assert_eq!(acc_only_apps_1, std::slice::from_ref(&acc_name));

        let po = world.person_outfits.get_mut(&sim_id).unwrap();
        let o2 = po.next_order();
        po.accessories = vec![sims_sim::BoundSlot {
            suit: acc_name_2.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: o2,
            catalog: None,
        }];
        assert!(people.update(&world).is_empty());
        let (_, acc_only_apps_2, _) = render_sim(&mut people, &world, &mut camera);
        assert_eq!(acc_only_apps_2, std::slice::from_ref(&acc_name_2));
    }

    // 3. Fallback path (`world.person_outfits` absent) with empty `person.appearance[0]`.
    world.person_outfits.remove(&sim_id);
    assert!(people.update(&world).is_empty());
    let (fb_without, _, _) = render_sim(&mut people, &world, &mut camera);
    world
        .objects
        .get_mut(&sim_id)
        .and_then(|o| o.person.as_mut())
        .unwrap()
        .accessories
        .push(sims_formats::saved_objects::Accessory {
            name: acc_name.clone(),
            binding: String::new(),
        });
    assert!(people.update(&world).is_empty());
    let (fb_with, fb_apps, _) = render_sim(&mut people, &world, &mut camera);
    assert!(
        fb_apps.iter().any(|a| a.eq_ignore_ascii_case(&acc_name)),
        "fallback path with empty appearance[0] must include accessory {acc_name:?}: {fb_apps:?}"
    );
    assert!(
        changed(&fb_without, &fb_with, None) > 0,
        "fallback path accessory {acc_name:?} must change rendered pixels"
    );
}

#[test]
fn negative_lot_edge_animator_offset_hides_body_draw() {
    use sims_core::F32;

    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 120 {
        lot.step().unwrap();
    }
    let sim_id = lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            let p = obj.person.as_ref()?;
            let age = p.data.get(58).copied().unwrap_or(0);
            let kind = p.data.get(65).copied().unwrap_or(0);
            (age >= 18
                && (kind & 6) == 0
                && obj.position[0] >= 0
                && lot.world().animators.contains_key(&id))
            .then_some(id)
        })
        .expect("placed adult resident");

    let mut people = People::open(&root, &house).expect("open People");
    let mut world = lot.world().clone();
    world.animators.retain(|&id, _| id == sim_id);
    // Flatten terrain so tile (1, 1) sits at zero elevation in view.
    if let Some(alt) = world.arrays.get_mut(&0) {
        alt.data.fill(0);
    }
    // Place the owning object on in-bounds tile (1, 1) at fine (24, 24),
    // with the camera framed over the lot edge.
    let obj = world.objects.get_mut(&sim_id).unwrap();
    obj.position = [24, 24, 1];
    if let Some(hidden_word) = obj.data.get_mut(34) {
        *hidden_word = 0;
    }
    let anim = world.animators.get_mut(&sim_id).unwrap();
    anim.position = [24.0, 24.0, 0.0].map(F32::from_f32);
    anim.offset = [F32::ZERO; 3];
    assert!(people.update(&world).is_empty());

    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    camera.center_on([24, 24], [128, 200]);
    let blank = sims_render::Canvas::new(256, 256, [0, 0, 0]);

    // In bounds: body draws pixels.
    let mut visible_canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let drawn_visible = people.draw_on_lot(&world, &camera, &mut visible_canvas);
    assert_eq!(drawn_visible.people, 1);
    let visible_px = changed(&blank, &visible_canvas, None);
    assert!(
        visible_px > 0,
        "sim {sim_id} expected visible pixels at (24, 24), got 0 (drawn={drawn_visible:?})"
    );

    // Offset moves adjusted X or Y below 0 while the owning object stays on
    // tile (1, 1): native `0x590b9f` / `0x590bb6` / `0x590dc0` skips the body.
    for offset in [[-32.0, 0.0, 0.0], [0.0, -32.0, 0.0]] {
        world.animators.get_mut(&sim_id).unwrap().offset = offset.map(F32::from_f32);
        let mut hidden_canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn_hidden = people.draw_on_lot(&world, &camera, &mut hidden_canvas);
        assert_eq!(drawn_hidden.people, 0, "offset {offset:?}");
        assert_eq!(
            changed(&blank, &hidden_canvas, None),
            0,
            "offset {offset:?} must skip body pixels"
        );
    }

    // Native `0x590dc7 -> 0x5912e1` skips lighting fade updates while the body
    // is culled. Settle the person at dark room light (0.5 at night) while
    // visible, then change lighting target to 1.0 (pointed) while culled across
    // more than LEVEL_FADE (250 ms), and verify the fade begins fresh upon
    // re-entry instead of completing while culled.
    if let Some(hour) = world.globals.get_mut(4) {
        *hour = 22; // night -> brightest = 0.8 (or dark room -> 0.5)
    }
    world.animators.get_mut(&sim_id).unwrap().offset = [F32::ZERO; 3];
    people.set_pointed(None);
    people.set_clock(0);
    let mut c = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let _ = people.draw_on_lot(&world, &camera, &mut c);
    assert!(!people.level_fading());

    // Cull the body across the negative edge, then switch lighting target to
    // full light (1.0) and advance well past the 250 ms fade duration.
    world.animators.get_mut(&sim_id).unwrap().offset = [-32.0, 0.0, 0.0].map(F32::from_f32);
    people.set_pointed(Some(sim_id));
    for clock in [1000, 1100, 2000] {
        people.set_clock(clock);
        let mut c = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn = people.draw_on_lot(&world, &camera, &mut c);
        assert_eq!(drawn.people, 0);
        assert!(
            !people.level_fading(),
            "culled body must not fade at {clock}"
        );
    }

    // Re-enter at clock 2000: fade must start fresh now (still fading at 2000
    // and 2100, settled by 2250).
    world.animators.get_mut(&sim_id).unwrap().offset = [F32::ZERO; 3];
    people.set_clock(2000);
    let mut reentry = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let drawn = people.draw_on_lot(&world, &camera, &mut reentry);
    assert_eq!(drawn.people, 1);
    assert!(
        people.level_fading(),
        "fade must begin on re-entry rather than completing while culled"
    );
    people.set_clock(2250);
    let mut settled = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let _ = people.draw_on_lot(&world, &camera, &mut settled);
    assert!(!people.level_fading());
}
