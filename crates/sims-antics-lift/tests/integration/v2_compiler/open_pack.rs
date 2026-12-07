//! The on-disk `open-pack/` as pure v2, and const-argument helper inlining.

use super::*;

/// The fixture's lot has no routes, so an open-pack entry's walk over gives up. This picks
/// `label` on `target` through the real pie menu, with the entry's action swapped for its
/// routed body (`body`, the `*_here` tree it runs once the Sim stands there), and steps the
/// Sim until the body returns.
fn run_routed_body(vm: &mut V2VmFixture, target: u16, label: &str, body: u16) {
    let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
    let names = vm
        .ttas_by_guid
        .get(&vm.world.objects[&target].guid)
        .cloned();
    let mut chosen = interp
        .pie_menu(&mut vm.world, vm.sim_id, target)
        .expect("pie_menu")
        .into_iter()
        .find(|e| {
            e.name.clone().or_else(|| {
                names
                    .as_ref()
                    .and_then(|v| v.get(e.action.table_index as usize).cloned())
            }) == Some(label.to_owned())
        })
        .unwrap_or_else(|| panic!("{label} is not offered on object {target}"));
    chosen.action.action = body;
    interp
        .pick(&mut vm.world, vm.sim_id, chosen.action)
        .expect("pick")
        .expect("queue accepted");
    let mut started = false;
    for _ in 0..80 {
        vm.world.objects.get_mut(&vm.sim_id).unwrap().data[25] = 1;
        interp
            .turn(&mut vm.world, vm.sim_id, 4_000)
            .expect("VM trap in the body");
        let depth = vm.world.objects[&vm.sim_id].stack.len();
        if depth > 1 {
            started = true;
        } else if started
            || vm.world.objects[&vm.sim_id]
                .person
                .as_ref()
                .unwrap()
                .active
                .uid
                == 0
        {
            break;
        }
    }
    let person = vm
        .world
        .objects
        .get_mut(&vm.sim_id)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    person.active.uid = 0;
    person.active.flags = 0;
    person.data[33] = 0;
    person.object_uses.clear();
}

// ===========================================================================
// 6. On-Disk `open-pack/` v2 Migration, Zero-`object.toml`, & 27/27 Expand Gate
// ===========================================================================

#[test]
fn on_disk_open_pack_is_pure_v2_expands_all_27_objects_and_passes_safety() {
    let pack_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("open-pack");

    // 1. Verify ZERO `object.toml` files remain anywhere under `open-pack/`.
    #[allow(clippy::disallowed_methods)]
    fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("read_dir")
            .map(|e| e.expect("entry").path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk_files(&p, out);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    let mut all_files = Vec::new();
    walk_files(&pack_dir, &mut all_files);
    for file in &all_files {
        assert_ne!(
            file.file_name().and_then(|s| s.to_str()),
            Some("object.toml"),
            "retired object.toml found in open-pack: {}",
            file.display()
        );
        if file.extension().and_then(|s| s.to_str()) == Some("antics") {
            let src = std::fs::read_to_string(file).expect("read .antics file");
            assert!(
                !src.contains("raw {"),
                "migrated open-pack v2 file must not use raw {{ ... }} escape hatch: {}",
                file.display()
            );
            assert!(
                !src.contains("#[id(") && !src.contains("#[guard_id("),
                "migrated open-pack v2 file should not pin raw #[id]/#[guard_id]: {}",
                file.display()
            );
            assert!(
                !src.contains("attr[") && !src.contains("data[") && !src.contains("temp["),
                "migrated open-pack v2 file must not use raw attr[]/data[]/temp[] indexing: {}",
                file.display()
            );
        }
    }

    // 2. Both `compile_v2_pack_dir` and `compile_pack_dir` produce bit-identical output
    //    and pass `verify_pack_safety` with 0 violations across all 27 objects.
    let v2_pack = compile_v2_pack_dir(&pack_dir).expect("compile_v2_pack_dir(open-pack)");
    let std_pack = sims_antics::compile_pack_dir(&pack_dir).expect("compile_pack_dir(open-pack)");
    assert_eq!(v2_pack.objects.len(), 27);
    assert_eq!(v2_pack.far_bytes, std_pack.far_bytes);
    assert_eq!(v2_pack.sounds_wav, std_pack.sounds_wav);

    let safety = verify_pack_safety(&v2_pack).expect("verify_pack_safety");
    assert!(
        safety.is_ok(),
        "open-pack v2 safety violations: {:?}",
        safety.objects
    );

    // 3. Every one of the 27 objects expands cleanly via both `expand_v2_to_air` and
    //    `sims-antics expand <file> --pack open-pack` into valid `.air` that passes `compile_air`.
    for entry in &v2_pack.objects {
        let obj_path = pack_dir
            .join("objects")
            .join(format!("{}.antics", entry.slug));
        assert!(
            obj_path.is_file(),
            "expected flat v2 object file {}",
            obj_path.display()
        );
        let expanded = expand_v2_to_air(&obj_path, Some(&pack_dir))
            .unwrap_or_else(|e| panic!("expand_v2_to_air failed for {}: {e}", entry.slug));
        let air_mod = compile_air(&expanded)
            .unwrap_or_else(|e| panic!("compile_air failed for {}: {e}", entry.slug));
        assert_eq!(
            air_mod.behaviors.len(),
            entry.object.behaviors.len(),
            "expanded .air BHAV count mismatch for {}",
            entry.slug
        );

        let cli_out = Command::new(cli_bin())
            .args(["expand"])
            .arg(&obj_path)
            .args(["--pack"])
            .arg(&pack_dir)
            .output()
            .expect("run sims-antics expand");
        assert!(
            cli_out.status.success(),
            "sims-antics expand failed for {}: {}",
            entry.slug,
            String::from_utf8_lossy(&cli_out.stderr)
        );
        assert_eq!(
            String::from_utf8(cli_out.stdout).expect("utf8 expand stdout"),
            expanded,
            "CLI expand output must match expand_v2_to_air for {}",
            entry.slug
        );
    }

    // 4. Verify explicit legacy metadata expectations (GUID, CTSS name, SLOT kinds, FWAV names)
    //    across all 27 objects, plus open-floor-lamp default graphic 0 = lit / graphic 1 = off.
    type ExpectedMeta = (
        &'static str,
        u32,
        &'static str,
        &'static [u16],
        &'static [&'static str],
    );
    let expected_meta: &[ExpectedMeta] = &[
        (
            "open-bench",
            0x7F00_0001,
            "Open Pine Bench",
            &[3],
            &["open_bench_creak"],
        ),
        (
            "open-cot",
            0x7F00_0002,
            "Open Camp Cot",
            &[3],
            &["open_cot_fold", "open_cot_settle"],
        ),
        (
            "open-basin",
            0x7F00_0003,
            "Open Ceramic Basin",
            &[3],
            &["open_basin_flush"],
        ),
        (
            "open-double-bed",
            0x7F00_0012,
            "Open Double Bed",
            &[3, 3],
            &[
                "open_double_bed_settle",
                "open_double_bed_tidy",
                "open_double_bed_wake",
            ],
        ),
        (
            "open-fridge",
            0x7F00_0020,
            "Open Frost Fridge",
            &[3],
            &["open_fridge_door"],
        ),
        (
            "open-counter",
            0x7F00_0021,
            "Open Oak Counter",
            &[0, 3],
            &[
                "open_counter_chop",
                "open_counter_plate",
                "open_counter_wipe",
            ],
        ),
        (
            "open-stove",
            0x7F00_0022,
            "Open Hearth Stove",
            &[3],
            &["open_stove_scrub", "open_stove_sizzle", "open_stove_smoke"],
        ),
        (
            "open-meal-plate",
            0x7F00_0023,
            "Open Meal Plate",
            &[3],
            &["open_plate_eat", "open_plate_dispose"],
        ),
        (
            "open-wall-phone",
            0x7F00_0030,
            "Open Wall Phone",
            &[3],
            &["open_phone_ring", "open_phone_dial", "open_phone_confirm"],
        ),
        (
            "open-shower",
            0x7F00_0040,
            "Open Privacy Shower",
            &[3],
            &[
                "open_shower_spray",
                "open_shower_wrench",
                "open_shower_fixed",
            ],
        ),
        (
            "open-toilet",
            0x7F00_0050,
            "Open Porcelain Toilet",
            &[3],
            &["open_toilet_flush", "open_toilet_plunge"],
        ),
        (
            "open-sofa",
            0x7F00_0051,
            "Open Plush Sofa",
            &[3],
            &["open_sofa_creak", "open_sofa_chime"],
        ),
        (
            "open-tv",
            0x7F00_0052,
            "Open Retro Television",
            &[3],
            &[
                "open_tv_click",
                "open_tv_fizzle",
                "open_tv_jingle",
                "open_tv_wrench",
            ],
        ),
        (
            "open-bookshelf",
            0x7F00_0053,
            "Open Timber Bookshelf",
            &[3],
            &["open_book_turn", "open_skill_chime"],
        ),
        (
            "open-dining-table",
            0x7F00_0060,
            "Open Dining Table",
            &[0, 3],
            &["open_table_tap"],
        ),
        (
            "open-dining-chair",
            0x7F00_0061,
            "Open Dining Chair",
            &[3],
            &["open_chair_creak"],
        ),
        (
            "open-floor-lamp",
            0x7F00_0070,
            "Open Floor Lamp",
            &[3],
            &["open_lamp_switch"],
        ),
        (
            "open-trash-can",
            0x7F00_0071,
            "Open Pedal Trash Can",
            &[3],
            &["open_trash_lid"],
        ),
        (
            "open-front-door",
            0x7F00_0080,
            "Open Oak Front Door",
            &[3],
            &["open_door_knock", "open_door_bell"],
        ),
        (
            "open-mailbox",
            0x7F00_0090,
            "Open Street Mailbox",
            &[3],
            &["open_mailbox_latch", "open_bills_paid"],
        ),
        (
            "open-easel",
            0x7F00_00A0,
            "Open Studio Easel",
            &[3],
            &["open_easel_brush", "open_easel_finished", "open_easel_sale"],
        ),
        (
            "open-chess-table",
            0x7F00_00A1,
            "Open Chess Table",
            &[3],
            &["open_chess_move", "open_chess_mate"],
        ),
        (
            "open-mirror",
            0x7F00_00A2,
            "Open Hall Mirror",
            &[3],
            &["open_mirror_recite", "open_mirror_bow", "open_mirror_prim"],
        ),
        (
            "open-stereo",
            0x7F00_00A3,
            "Open Cabinet Stereo",
            &[3],
            &[
                "open_stereo_switch",
                "open_stereo_beat",
                "open_stereo_finale",
                "open_stereo_music",
            ],
        ),
        ("open-archway", 0x7F00_00B0, "Open Archway", &[3, 3, 3], &[]),
        ("open-window", 0x7F00_00C0, "Open Casement Window", &[], &[]),
        (
            "open-houseplant",
            0x7F00_00C2,
            "Open Potted Fern",
            &[3],
            &["open_fern_water"],
        ),
    ];
    assert_eq!(expected_meta.len(), v2_pack.objects.len());
    for &(slug, guid, name, slot_kinds, wav_names) in expected_meta {
        let entry = v2_pack
            .objects
            .iter()
            .find(|o| o.slug == slug)
            .unwrap_or_else(|| panic!("missing compiled object '{slug}'"));
        assert_eq!(entry.object.guid, guid, "GUID mismatch for {slug}");
        assert_eq!(entry.object.name, name, "name mismatch for {slug}");
        let iff = Iff::parse(entry.object.iff_bytes.clone()).expect("parse iff");
        let slots = sims_formats::execution::Slots::parse(
            iff.data(iff.get(b"SLOT", 128).expect("SLOT #128")),
        )
        .expect("parse SLOT");
        let actual_kinds: Vec<u16> = slots.entries.iter().map(|s| s.kind).collect();
        assert_eq!(actual_kinds, slot_kinds, "SLOT kinds mismatch for {slug}");
        let mut actual_fwavs: Vec<String> = iff
            .all(b"FWAV")
            .map(|c| {
                let d = iff.data(c);
                let end = d.iter().position(|&b| b == 0).unwrap_or(d.len());
                d[..end].iter().map(|&b| char::from(b)).collect()
            })
            .collect();
        actual_fwavs.sort();
        let mut expected_fwavs: Vec<String> = wav_names.iter().map(|s| (*s).to_owned()).collect();
        expected_fwavs.sort();
        assert_eq!(
            actual_fwavs, expected_fwavs,
            "FWAV names mismatch for {slug}"
        );
    }

    // 4b. The mirror, window and fern draw their own procedural shapes (the window's pane, the
    //     tile on the lot, as well as its catalog master; each of the fern's three states in its
    //     own colors), and the stereo's music is the `stereo_music` bar.
    use sims_antics::art::FurnitureShape;
    use sims_formats::sprite::{DrawGroup, render};
    let manifest_of = |slug: &str| -> sims_antics::manifest::ObjectManifest {
        let file = pack_dir.join("objects").join(format!("{slug}.antics"));
        let resolved = sims_antics::v2::resolve_v2_file(&file, Some(&pack_dir))
            .unwrap_or_else(|e| panic!("{slug}: {e}"));
        let mut objects = sims_antics::v2::lower_resolved_module(&resolved)
            .unwrap_or_else(|e| panic!("{slug}: {e}"));
        assert_eq!(objects.len(), 1, "{slug}");
        objects.remove(0).manifest
    };
    let compiled_iff = |slug: &str| {
        Iff::parse(
            v2_pack
                .objects
                .iter()
                .find(|o| o.slug == slug)
                .unwrap_or_else(|| panic!("{slug}"))
                .object
                .iff_bytes
                .clone(),
        )
        .expect("parse iff")
    };
    // Every view of DGRP `id` in `iff`, drawn (pixels and palette colors), as RGBA.
    let drawn = |iff: &Iff, id: u16| -> Vec<Vec<u8>> {
        let dgrp = DrawGroup::parse(iff.data(iff.get(b"DGRP", id).expect("DGRP"))).expect("DGRP");
        dgrp.views
            .iter()
            .map(|view| render(iff, view).expect("render").rgba)
            .collect()
    };
    let mirror = manifest_of("open-mirror");
    assert_eq!(mirror.sprite.shape, FurnitureShape::Mirror);
    assert!(mirror.extra_graphics.is_empty());
    let window = manifest_of("open-window");
    assert_eq!(window.sprite.shape, FurnitureShape::Window);
    assert_eq!(window.tiles.len(), 1);
    assert_eq!(window.tiles[0].guid, 0x7F00_00C1);
    assert_eq!(
        window.tiles[0].shape,
        Some(FurnitureShape::Window),
        "the pane"
    );
    // The pane's graphic (DGRP 101, which its OBJD 129 names) draws what the master's does.
    let window_iff = compiled_iff("open-window");
    let pane_objd = sims_formats::behavior::ObjectDefinition::parse(
        window_iff.data(window_iff.get(b"OBJD", 129).expect("the pane's OBJD")),
    )
    .expect("parse the pane's OBJD");
    let pane_dgrp = window.tiles[0].dgrp_id.expect("the pane's DGRP");
    assert_eq!(
        pane_objd.graphic, pane_dgrp,
        "the pane's OBJD names its DGRP"
    );
    assert_eq!(drawn(&window_iff, pane_dgrp), drawn(&window_iff, 100));
    let fern = manifest_of("open-houseplant");
    let states: Vec<_> = std::iter::once(&fern.sprite)
        .chain(&fern.extra_graphics)
        .collect();
    assert_eq!(states.len(), 3, "healthy, thirsty, wilted");
    for state in &states {
        assert_eq!(state.shape, FurnitureShape::Houseplant);
        assert_eq!(state.primary_rgb, states[0].primary_rgb, "one pot");
        assert_eq!(state.trim_rgb, states[0].trim_rgb, "one rim");
    }
    // Each state draws apart from the others in every view, palette colors and all.
    let fern_iff = compiled_iff("open-houseplant");
    let fern_views: Vec<_> = (100..103).map(|id| drawn(&fern_iff, id)).collect();
    for (i, a) in fern_views.iter().enumerate() {
        for (j, b) in fern_views[..i].iter().enumerate() {
            assert_eq!(a.len(), b.len());
            for (v, (a, b)) in a.iter().zip(b).enumerate() {
                assert_ne!(a, b, "fern states {j} and {i} draw view {v} alike");
            }
        }
    }
    assert_eq!(
        v2_pack.sounds_wav.get("open_stereo_music"),
        Some(&sims_antics::audio::synthesize_preset(
            sims_antics::audio::SoundPreset::StereoMusic
        )),
        "the stereo's music is a bar of stereo_music"
    );

    // 5. Verify Floor Lamp boots with graphic 0 (lit, data[0] == 0 for v0.3.0 save hash parity)
    //    and switches to graphic 1 when turned off, back to 0 when turned on.
    let lamp = &v2_pack
        .objects
        .iter()
        .find(|o| o.slug == "open-floor-lamp")
        .unwrap()
        .object;
    let cot = &v2_pack
        .objects
        .iter()
        .find(|o| o.slug == "open-cot")
        .unwrap()
        .object;
    let mut vm = V2VmFixture::from_objects(&[lamp, cot], 500);
    let lamp_id = vm.spawn(0x7F00_0070, 4, 4);
    assert_eq!(vm.obj_attr(lamp_id, 1), 1, "lamp starts powered on");
    assert_eq!(
        vm.obj_data(lamp_id, 0),
        0,
        "lamp must boot with graphic 0 (lit) to preserve v0.3.0 initial world state"
    );
    // A lit lamp raises Room through its room impact (data word 7), which the room score adds.
    assert_eq!(vm.obj_data(lamp_id, 7), 5, "a lit lamp has a room impact");
    // With no route to the lamp, the switch gives up and leaves the light alone.
    vm.run_interaction(lamp_id, "Turn Off Light", None);
    assert_eq!(vm.obj_attr(lamp_id, 1), 1, "no route, no switch");
    // At the lamp, the switch (tree 4221) turns it off.
    run_routed_body(&mut vm, lamp_id, "Turn Off Light", 4221);
    assert_eq!(vm.obj_attr(lamp_id, 1), 0);
    assert_eq!(
        vm.obj_data(lamp_id, 0),
        1,
        "Turn Off Light switches to off graphic 1"
    );
    assert_eq!(vm.obj_data(lamp_id, 7), 0, "a dark lamp has no room impact");
    run_routed_body(&mut vm, lamp_id, "Turn On Light", 4220);
    assert_eq!(vm.obj_attr(lamp_id, 1), 1);
    assert_eq!(
        vm.obj_data(lamp_id, 0),
        0,
        "Turn On Light switches back to lit graphic 0"
    );
    assert_eq!(
        vm.obj_data(lamp_id, 7),
        5,
        "Turn On Light hook must restore the lamp's room impact"
    );

    // 6. Two Sims and one `open-cot`: the cot's lock is held from the pick until the entry
    //    ends, and its guard hides Take a Nap from anyone else meanwhile.
    let cot_id = vm.spawn(0x7F00_0002, 6, 4);
    let sim2_id = 10u16;
    vm.world.order.push(sim2_id);
    vm.world.people.push(sim2_id);
    vm.world.objects.insert(sim2_id, make_sim_object(sim2_id));
    let sim1_id = vm.sim_id;
    let naps = |vm: &V2VmFixture| {
        Interpreter::new(&vm.program, &vm.catalog, Stream::Lot)
            .pie_menu(&mut vm.world.clone(), sim2_id, cot_id)
            .unwrap()
            .len()
    };
    assert_eq!(naps(&vm), 1, "Sim 2 sees Take a Nap when the cot is vacant");

    // With no route to the cot, Sim 1's nap gives up cleanly: the lock is let go, no nap is
    // counted, and the blanket stays folded.
    vm.run_interaction(cot_id, "Take a Nap", None);
    assert_eq!(vm.obj_attr(cot_id, 0), 0, "the lock is let go");
    assert_eq!(vm.obj_attr(cot_id, 1), 0, "the blanket stays folded");
    assert_eq!(vm.obj_attr(cot_id, 2), 0, "no nap is counted");
    assert_eq!(naps(&vm), 1, "the cot is free again");

    // While a Sim holds the cot, Sim 2 is not offered it; once it is let go, it is.
    vm.world.objects.get_mut(&cot_id).unwrap().attributes[0] = 1;
    assert_eq!(
        naps(&vm),
        0,
        "Sim 2 must not be offered Take a Nap on a held cot"
    );
    vm.world.objects.get_mut(&cot_id).unwrap().attributes[0] = 0;
    assert_eq!(
        naps(&vm),
        1,
        "Sim 2 sees Take a Nap again once the cot is let go"
    );

    // At the cot, Sim 1 settles in (tree 4200); woken part way, it leaves the blanket heaped.
    let interp = Interpreter::new(&vm.program, &vm.catalog, Stream::Lot);
    let mut chosen = interp
        .pie_menu(&mut vm.world, sim1_id, cot_id)
        .unwrap()
        .into_iter()
        .next()
        .expect("Take a Nap");
    chosen.action.action = 4200;
    let uid = interp
        .pick(&mut vm.world, sim1_id, chosen.action)
        .unwrap()
        .unwrap();
    vm.world.objects.get_mut(&sim1_id).unwrap().data[25] = 1;
    let st = interp.turn(&mut vm.world, sim1_id, 4_000).unwrap();
    assert!(matches!(st, Status::Yielded), "the nap runs on");
    assert!(interp.cancel(&mut vm.world, sim1_id, uid).unwrap());
    for _ in 0..16 {
        vm.world.objects.get_mut(&sim1_id).unwrap().data[25] = 1;
        let _ = interp.turn(&mut vm.world, sim1_id, 4_000).unwrap();
        if vm.world.objects[&sim1_id].stack.len() == 1 {
            break;
        }
    }
    assert_eq!(vm.world.objects[&sim1_id].stack.len(), 1, "the nap ends");
    assert_eq!(
        vm.obj_attr(cot_id, 1),
        1,
        "a cut-short nap leaves the blanket heaped"
    );
}

#[test]
fn const_arg_helper_inlining_folds_immutable_constants_and_spills_mutated_params() {
    let src = r#"fn set_flag(flag: &mut bool, enabled: bool) {
    *flag = enabled;
}

fn mutate_copy(val: i16, out: &mut i16) {
    val += 5;
    *out = val;
}

struct ConstFoldProbe {
    power: bool,
    total: i16,
}

impl Default for ConstFoldProbe {
    fn default() -> Self {
        Self {
            power: false,
            total: 0,
        }
    }
}

impl Object for ConstFoldProbe {
    const NAME: &str = "Const Fold Probe";
    const GUID: u32 = 0x7F34_0001;
}

impl ConstFoldProbe {
    #[interaction("Power On", guard = Self::can_power_on)]
    fn power_on(&mut self, sim: &mut Sim) {
        set_flag(&mut self.power, true);
        mutate_copy(10, &mut self.total);
        return true;
    }

    fn can_power_on(&self, sim: &Sim) -> bool {
        !self.power
    }

    #[interaction("Power Off", guard = Self::can_power_off)]
    fn power_off(&mut self, sim: &mut Sim) {
        set_flag(&mut self.power, false);
        return true;
    }

    fn can_power_off(&self, sim: &Sim) -> bool {
        self.power
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects(
        "probe.antics",
        src,
        &PackResolverConfig::default(),
    )
    .expect("expand probe");
    let air = &expanded[0].air_source();
    // Immutable `enabled: bool` literal folds directly to `stack.attr[0] := 1;` / `:= 0;`
    // (no `__arg_enabled` local spilled), so persistent toggle passes verify_object_safety!
    assert!(
        air.contains("stack.attr[0] := 1;") && air.contains("stack.attr[0] := 0;"),
        "expected constant-folded bool writes:\n{air}"
    );
    assert!(
        !air.contains("__arg_enabled"),
        "immutable bool literal arg must not spill a dummy local:\n{air}"
    );
    // Mutated `val: i16` parameter MUST still spill to a fresh local before `+= 5`!
    assert!(
        air.contains("__arg_val"),
        "mutated i16 param must spill to a local:\n{air}"
    );

    let compiled = compile_v2_source("probe.antics", src, &PackResolverConfig::default())
        .expect("compile probe");
    let report = verify_object_safety(&compiled).expect("verify probe");
    assert!(
        report.is_ok(),
        "persistent toggle via const-folded helper must pass safety: {:?}",
        report.violations
    );

    let mut vm = V2VmFixture::from_objects(&[&compiled], 100);
    let obj_id = vm.spawn(0x7F34_0001, 4, 4);
    vm.run_interaction(obj_id, "Power On", None);
    assert_eq!(vm.obj_attr(obj_id, 0), 1);
    assert_eq!(vm.obj_attr(obj_id, 1), 15);
    vm.run_interaction(obj_id, "Power Off", None);
    assert_eq!(vm.obj_attr(obj_id, 0), 0);

    // Sol R1 P2-1a: `param self: i16 = 7` must NOT shadow `self` ObjectId when calling a helper.
    // Since v2.4 the parser refuses a parameter named `self`, so it can never shadow.
    let self_shadow_src = r#"
fn store_id(v: i16, out: &mut i16) {
    *out = v;
}

#[derive(Default)]
struct SelfShadowProbe {
    captured: i16,
}

impl Object for SelfShadowProbe {
    const NAME: &str = "Self Shadow Probe";
    const GUID: u32 = 0x7F34_0002;
}

impl SelfShadowProbe {
    const self: i16 = 7;

    #[interaction("Capture")]
    fn capture(&mut self, sim: &mut Sim) {
        store_id(self, &mut self.captured);
        return true;
    }
}
"#;
    let self_shadow = sims_antics::v2::expand_v2_source_to_objects(
        "self_shadow.antics",
        self_shadow_src,
        &PackResolverConfig::default(),
    )
    .expect_err("v2.4: `param self` is refused");
    assert!(
        self_shadow
            .to_string()
            .contains("'self' always names the running object"),
        "{self_shadow}"
    );

    // Sol R1 P2-1b: `param index: i16 = 0` shadowed by helper param `index: i16` in `self.attr[index]`!
    // Constant arg `1` must write `attr[1]`, NOT `attr[0]`, and a runtime local must be rejected!
    let idx_shadow_ok = r#"struct IndexShadowOk {
    a0: i16,
    a1: i16,
}

impl Default for IndexShadowOk {
    fn default() -> Self {
        Self {
            a0: 0,
            a1: 0,
        }
    }
}

impl Object for IndexShadowOk {
    const NAME: &str = "Index Shadow Ok";
    const GUID: u32 = 0x7F34_0003;
}

impl IndexShadowOk {
    const index: i16 = 0;

    fn write_at(&mut self, index: i16, val: i16) {
        self.attr[index] = val;
    }

    #[interaction("Write One")]
    fn write_one(&mut self, sim: &mut Sim) {
        self.write_at(1, 42);
        return true;
    }
}
"#;
    let idx_ok_obj = compile_v2_source(
        "idx_shadow_ok.antics",
        idx_shadow_ok,
        &PackResolverConfig::default(),
    )
    .expect("compile idx_shadow_ok");
    let mut vm2 = V2VmFixture::from_objects(&[&idx_ok_obj], 100);
    let idx_id = vm2.spawn(0x7F34_0003, 4, 4);
    vm2.run_interaction(idx_id, "Write One", None);
    assert_eq!(vm2.obj_attr(idx_id, 0), 0, "attr[0] must remain untouched");
    assert_eq!(
        vm2.obj_attr(idx_id, 1),
        42,
        "helper param `index = 1` must shadow `param index = 0` and write attr[1]"
    );

    let idx_shadow_runtime_err = r#"struct IndexShadowRuntime {
    a0: i16,
}

impl Default for IndexShadowRuntime {
    fn default() -> Self {
        Self {
            a0: 0,
        }
    }
}

impl Object for IndexShadowRuntime {
    const NAME: &str = "Index Shadow Runtime";
    const GUID: u32 = 0x7F34_0004;
}

impl IndexShadowRuntime {
    const index: i16 = 0;

    #[interaction("Bad Dynamic Index")]
    fn bad_dynamic_index(&mut self, sim: &mut Sim) {
        let index = self.a0;
        self.attr[index] = 9;
        return true;
    }
}
"#;
    let err = compile_v2_source(
        "idx_shadow_err.antics",
        idx_shadow_runtime_err,
        &PackResolverConfig::default(),
    )
    .expect_err(
        "runtime local `index` shadowing `param index` must be rejected in `self.attr[index]`",
    );
    assert!(err.message.contains("non-constant variable"), "{err}");

    // Sol R1 P2-2: Calling a helper with literal `false` must NOT suppress diagnostics in the untaken `if` branch!
    let dead_branch_err_src = r#"fn maybe_call(enabled: bool) {
    if enabled {
        missing_helper();
    }
}

#[derive(Default)]
struct DeadBranchDiagnostic {}

impl Object for DeadBranchDiagnostic {
    const NAME: &str = "Dead Branch Diagnostic";
    const GUID: u32 = 0x7F34_0005;
}

impl DeadBranchDiagnostic {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        maybe_call(false);
        return true;
    }
}
"#;
    let err = compile_v2_source(
        "dead_branch.antics",
        dead_branch_err_src,
        &PackResolverConfig::default(),
    )
    .expect_err("invalid helper body called with literal false must still report unknown function");
    assert!(
        err.message.contains("unknown function 'missing_helper'"),
        "{err}"
    );

    // Sol R2 P2-1: Helpers can forward constant bool args into built-in compile-time options (`inform:`, `change_icon:`).
    let fwd_opt_src = r#"fn show_notice(is_inform: bool) {
    Dialog::ok(PROBE_STR[0], PROBE_STR[1]).inform(is_inform).show();
}

#[derive(Default)]
struct ForwardOptionProbe {}

impl Object for ForwardOptionProbe {
    const NAME: &str = "Forward Option Probe";
    const GUID: u32 = 0x7F34_0006;
}

impl ForwardOptionProbe {
    #[strings(id = 301, label = "ProbeStr")]
    const PROBE_STR: &[&str] = &[
        "Notice",
        "Hello",
    ];

    #[interaction("Notify")]
    fn notify(&mut self, sim: &mut Sim) {
        show_notice(true);
        return true;
    }
}
"#;
    let fwd_expanded = sims_antics::v2::expand_v2_source_to_objects(
        "fwd_opt.antics",
        fwd_opt_src,
        &PackResolverConfig::default(),
    )
    .expect("helper must forward const bool arg to dialog inform: option");
    assert!(
        fwd_expanded[0].air_source().contains("inform: true"),
        "{}",
        fwd_expanded[0].air_source()
    );

    // Sol R2 P2-2: Renamed Sim binding (`run(actor)`) allows `param sim: i16 = 0` in `self.attr[sim]`.
    let renamed_sim_src = r#"struct RenamedSimParam {
    a0: i16,
    a1: i16,
}

impl Default for RenamedSimParam {
    fn default() -> Self {
        Self {
            a0: 0,
            a1: 0,
        }
    }
}

impl Object for RenamedSimParam {
    const NAME: &str = "Renamed Sim Param";
    const GUID: u32 = 0x7F34_0007;
}

impl RenamedSimParam {
    const SIM: i16 = 1;

    #[interaction("Write")]
    fn write(&mut self, actor: &mut Sim) {
        self.attr[SIM] = 77;
        return true;
    }
}
"#;
    let renamed_obj = compile_v2_source(
        "renamed_sim.antics",
        renamed_sim_src,
        &PackResolverConfig::default(),
    )
    .expect("`param sim: i16 = 1` must resolve in `self.attr[sim]` when Sim is bound as `actor`");
    let mut vm3 = V2VmFixture::from_objects(&[&renamed_obj], 100);
    let rid = vm3.spawn(0x7F34_0007, 4, 4);
    vm3.run_interaction(rid, "Write", None);
    assert_eq!(vm3.obj_attr(rid, 0), 0);
    assert_eq!(vm3.obj_attr(rid, 1), 77);
}
