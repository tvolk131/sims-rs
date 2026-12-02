//! End-to-end on-disk `open-pack/` compilation and authentic `sims-vm` behavioral stress suite.
//!
//! Compiles the entire `open-pack/` source tree from disk into `open-pack.far`,
//! verifies every member `.iff` and procedural asset via `sims_formats`, and
//! exercises all 4 complex life-sim patterns through REAL `sims-vm` entry points
//! (`vm.pie_menu`, `vm.pick`, Sim `IdleForInput` execution with `me = Sim` and
//! `stack_obj = Furniture`, real `vm.cancel`, and real on-lot placement/removal):
//!   A. Multi-Tile Double Bed (`open-double-bed`: master `0x7F00_0012`, lead `0x7F00_0010`, slave `0x7F00_0011`)
//!   B. Multi-Object Cooking Chain (`open-fridge` -> `open-counter` -> `open-stove` -> on-lot `open-meal-plate`)
//!   C. Interactive Wall Phone (`open-wall-phone`: 2-way & 3-way `dialog` branching + FWAV SFX)
//!   D. Repairable Privacy Shower (`open-shower`: guard trees, wear->broken, Mechanic-scaled repair, `vm.cancel`)

use sims_antics::{CompiledPack, compile_antics, compile_object_from_sources, compile_pack_dir};
use sims_content::Catalog;
use sims_core::GameRng;
use sims_formats::behavior::{Behavior, InteractionTable, ObjectDefinition};
use sims_formats::execution::{ObjectFunction, ObjectFunctions, Slots, constants};
use sims_formats::far;
use sims_formats::iff::Iff;
use sims_formats::lot::Array as LotArray;
use sims_formats::saved_objects::{
    Frame, Interaction as SavedInteraction, Person, Slot as SavedSlot,
};
use sims_formats::sprite::{DrawGroup, Palette, SpriteSet, render};
use sims_formats::strings::StringTable;
use sims_sim::rooms::Room;
use sims_sim::{Object, World};
use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, SoundEvent, Status, Stream};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

mod compile;
mod dsl;
mod lot;
mod patterns;

// Dialog answer status codes from `sims-vm/src/primitives/dialog.rs`.
const DIALOG_FIRST: u8 = 2;
const DIALOG_SECOND: u8 = 3;
const DIALOG_THIRD: u8 = 4;
const DIALOG_DONE: u8 = 5;

const BENCH_GUID: u32 = 0x7F00_0001;
const COT_GUID: u32 = 0x7F00_0002;
const BASIN_GUID: u32 = 0x7F00_0003;
const BED_LEAD_GUID: u32 = 0x7F00_0010;
const BED_SLAVE_GUID: u32 = 0x7F00_0011;
const BED_MASTER_GUID: u32 = 0x7F00_0012;
const FRIDGE_GUID: u32 = 0x7F00_0020;
const COUNTER_GUID: u32 = 0x7F00_0021;
const STOVE_GUID: u32 = 0x7F00_0022;
const PLATE_GUID: u32 = 0x7F00_0023;
const PHONE_GUID: u32 = 0x7F00_0030;
const SHOWER_GUID: u32 = 0x7F00_0040;
const SIM_GUID: u32 = 0x7F00_00FF;

const MOTIVE_ENERGY: usize = 5;
const MOTIVE_COMFORT: usize = 6;
const MOTIVE_HUNGER: usize = 7;
const MOTIVE_HYGIENE: usize = 8;
const MOTIVE_BLADDER: usize = 9;
const MOTIVE_SOCIAL: usize = 14;
const MOTIVE_FUN: usize = 15;

const SKILL_COOKING: usize = 10;
const SKILL_MECHANICAL: usize = 12;

fn open_pack_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("open-pack")
}

/// Builds a `sims_vm::Library` and catalog entries from a compiled IFF file,
/// preserving exact OBJD words, OBJf callbacks, BCONs, STR# tables, FWAVs,
/// TTABs, and SLOTs.
fn load_iff_into_vm(iff: &Iff, resource_id: usize, catalog: &mut Catalog) -> Library {
    let mut lib = Library::default();
    for chunk in &iff.chunks {
        let data = iff.data(chunk);
        match &chunk.tag {
            b"BHAV" => {
                lib.behaviors
                    .insert(chunk.id, Behavior::parse(data).unwrap());
                lib.names.insert(chunk.id, chunk.label.clone());
            }
            b"BCON" => {
                lib.constants.insert(chunk.id, constants(data).unwrap());
            }
            b"OBJf" => {
                lib.callbacks
                    .insert(chunk.id, ObjectFunctions::parse(data).unwrap().entries);
            }
            b"OBJD" => {
                let mut words = [0i16; DEFINITION_WORDS];
                for (i, pair) in data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .take(DEFINITION_WORDS)
                    .enumerate()
                {
                    words[i] = i16::from_le_bytes(*pair);
                }
                let guid = u32::from(words[14] as u16) | (u32::from(words[15] as u16) << 16);
                let kind = words[9] as u16;
                let master = words[10] as u16;
                lib.definitions.insert(chunk.id, words);
                lib.definition_order.push(chunk.id);
                let idx = catalog.objects.len();
                catalog.objects.push(sims_content::Object {
                    guid,
                    resource: resource_id,
                    chunk: chunk.id,
                    kind,
                    master,
                });
                catalog.by_guid.insert(guid, idx);
            }
            b"STR#" => {
                let table = StringTable::parse(data).unwrap();
                let entries: Vec<String> = table.entries.into_iter().map(|e| e.text).collect();
                lib.strings.insert(chunk.id, entries);
            }
            b"CTSS" => {
                let table = StringTable::parse(data).unwrap();
                let entries: Vec<(u8, String)> = table
                    .entries
                    .into_iter()
                    .map(|e| (e.language, e.text))
                    .collect();
                lib.catalog_strings.insert(chunk.id, entries);
            }
            b"FWAV" => {
                let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                let name: String = data[..end].iter().map(|&b| char::from(b)).collect();
                lib.sounds.insert(chunk.id, name);
            }
            b"TTAB" => {
                lib.interactions
                    .insert(chunk.id, InteractionTable::parse(data).ok());
            }
            b"SLOT" => {
                let slots = Slots::parse(data).unwrap().entries;
                let containers = slots.iter().filter(|s| s.kind == 0).count();
                lib.containers.insert(chunk.id, containers);
                lib.slots.insert(chunk.id, slots);
            }
            _ => {}
        }
    }
    lib
}

fn make_lot_array(stride: usize, fill: u8) -> LotArray {
    LotArray {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    }
}

fn make_sim_object(id: u16) -> Object {
    let mut motives = [0.0f32; 16];
    motives[MOTIVE_ENERGY] = -40.0;
    motives[MOTIVE_COMFORT] = -20.0;
    motives[MOTIVE_HUNGER] = -50.0;
    motives[MOTIVE_HYGIENE] = -30.0;
    motives[MOTIVE_BLADDER] = -60.0;
    motives[MOTIVE_SOCIAL] = -10.0;
    motives[MOTIVE_FUN] = 0.0;

    let idle = SavedInteraction {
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

    let mut data = vec![0i16; 72];
    data[11] = id as i16;
    data[14] = -1;
    data[29] = 1; // room 1
    data[67] = 5;

    let mut person_data = vec![0i16; 256];
    person_data[58] = 25; // adult age

    Object {
        id,
        guid: SIM_GUID,
        footprint: [0; 4],
        position: [32, 32, 1],
        unknown_short: 0,
        attributes: vec![0; 8],
        temps: [0; 8].into(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 512,
        // Sim runs `SimMain` (tree 4097): a real IdleForInput(param[0], 1) dispatch loop!
        stack: vec![Frame {
            stack_object: 0,
            tree: 4097,
            node: 0,
            parameters: [0].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 1,
        }],
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![
            SavedSlot {
                unknown: 0,
                object: 0,
            };
            6
        ],
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: Some(Box::new(Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives,
            data: person_data,
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        })),
        registry_word: Some(0xffff),
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

struct PackVmFixture {
    program: Program,
    catalog: Catalog,
    world: World,
    sim_id: u16,
}

impl PackVmFixture {
    fn from_pack(pack: &CompiledPack, starting_funds: i32) -> Self {
        const GLOBAL_RES: usize = 0;

        let mut catalog = Catalog {
            global: GLOBAL_RES,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };

        let mut libraries = BTreeMap::from([(GLOBAL_RES, Library::default())]);
        let mut semi_globals = BTreeMap::new();

        // Parse every member directly back out of the packaged FAR archive!
        let manifest_off =
            far::manifest_offset(&pack.far_bytes[..16], pack.far_bytes.len() as u64).unwrap();
        let dir_len = far::directory_len(manifest_off, pack.far_bytes.len() as u64).unwrap();
        let dir = far::directory(
            &pack.far_bytes[manifest_off as usize..manifest_off as usize + dir_len],
            pack.far_bytes.len() as u64,
        )
        .unwrap();
        assert_eq!(dir.len(), pack.objects.len());

        for (idx, entry) in dir.iter().enumerate() {
            let res_id = idx + 1;
            assert!(entry.within_payload(manifest_off));
            let slice =
                &pack.far_bytes[entry.offset as usize..(entry.offset + entry.stored_size) as usize];
            let iff = Iff::parse(slice.to_vec()).expect("FAR member IFF failed to parse");
            assert!(
                iff.map_error().is_none(),
                "IFF rsmp error in {}",
                entry.name
            );
            let lib = load_iff_into_vm(&iff, res_id, &mut catalog);
            libraries.insert(res_id, lib);
            semi_globals.insert(res_id, None);
        }

        // Register synthetic test Sim person with a real `IdleForInput` Main loop.
        let sim_res = dir.len() + 1;
        let sim_module = compile_antics(
            r#"
tree 4097 "SimMain" (args: 1) {
    while 0 == 0 {
        param[0] := 1;
        idle_for_input(param[0], 1);
    }
}
"#,
        )
        .unwrap();
        let mut sim_lib = Library::default();
        for (&id, bhav) in &sim_module.behaviors {
            let raw = sims_antics::encode::encode_bhav(bhav).unwrap();
            sim_lib.behaviors.insert(id, Behavior::parse(&raw).unwrap());
        }
        let mut sim_words = [0i16; DEFINITION_WORDS];
        sim_words[9] = 2; // person
        sim_words[14] = SIM_GUID as u16 as i16;
        sim_words[15] = (SIM_GUID >> 16) as u16 as i16;
        sim_lib.definitions.insert(128, sim_words);
        sim_lib.definition_order.push(128);
        sim_lib.callbacks.insert(
            128,
            vec![
                ObjectFunction {
                    condition: 0,
                    action: 0,
                },
                ObjectFunction {
                    condition: 0,
                    action: 4097,
                },
            ],
        );
        libraries.insert(sim_res, sim_lib);
        semi_globals.insert(sim_res, None);
        let sim_cat_idx = catalog.objects.len();
        catalog.objects.push(sims_content::Object {
            guid: SIM_GUID,
            resource: sim_res,
            chunk: 128,
            kind: 2,
            master: 0,
        });
        catalog.by_guid.insert(SIM_GUID, sim_cat_idx);

        let program = Program {
            global: GLOBAL_RES,
            libraries,
            semi_globals,
            careers: None,
            career_texts_end: true,
            labels_hold_no_token: true,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };

        let sim_id = 1u16;
        let mut world = World::empty();
        world.size = 16;
        world.globals = vec![0; 64];
        world.globals[1] = 1; // day
        world.globals[7] = 1; // month
        world.globals[8] = 2000; // year
        world.globals[10] = 1; // lot number
        world.globals[14] = (starting_funds / 10000) as i16;
        world.globals[13] = (starting_funds % 10000) as i16;
        world.budget.funds = starting_funds;
        world.budget.days = vec![Some([0; 8])];
        world.lot_rng = GameRng::from_state(11);
        world.global_rng = GameRng::from_state(22);

        // Minimal flat 16x16 lot with indoor room 1 so on-lot placement (create_object
        // mode stack_ahead) and remove_object run real placement & take-off code!
        world.arrays.insert(0, make_lot_array(4, 0)); // heights
        for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
            world.arrays.insert(floors, make_lot_array(2, 0));
            world.arrays.insert(walls, make_lot_array(14, 0));
            world.arrays.insert(flags, make_lot_array(1, 0));
        }
        world.arrays.insert(3, make_lot_array(2, 0)); // level 1 object grid
        world.arrays.insert(103, make_lot_array(2, 0)); // level 2 object grid
        world.arrays.insert(9, make_lot_array(1, 0xff)); // pool (dry)
        world.arrays.insert(10, make_lot_array(1, 0xff)); // water (dry)
        world.rooms.map = [vec![1; 64 * 64], vec![1024; 64 * 64]];
        world.rooms.rooms.insert(
            1,
            Room {
                outdoors: false,
                ..Room::default()
            },
        );

        world.order.push(sim_id);
        world.people.push(sim_id);
        world.types.insert(1, SIM_GUID);
        world.objects.insert(sim_id, make_sim_object(sim_id));
        world.indicators = [u16::MAX, u16::MAX];

        Self {
            program,
            catalog,
            world,
            sim_id,
        }
    }

    /// Places a created object onto a tile `(tx, ty)` on level 1 (updating its room,
    /// position, footprint, and the level-1 object grid so `create_object` and
    /// `remove_object` see a valid on-lot object).
    fn place_on_tile(world: &mut World, obj_id: u16, tx: i32, ty: i32, facing: i16) {
        let px = tx * 16 + 8;
        let py = ty * 16 + 8;
        let obj = world.objects.get_mut(&obj_id).unwrap();
        obj.position = [px, py, 1];
        obj.footprint = [px - 8, py - 8, px + 8, py + 8];
        obj.data[1] = facing;
        obj.data[29] = 1; // room 1
        let idx = (tx as usize * 64 + ty as usize) * 2;
        let grid = &mut world.arrays.get_mut(&3).unwrap().data;
        grid[idx..idx + 2].copy_from_slice(&(obj_id as i16).to_le_bytes());
    }

    /// Lists pie-menu entries offered on `target` for `sim_id`, returning `(menu_index, name)` pairs.
    fn pie_menu_names(
        vm: &mut Interpreter<'_>,
        world: &mut World,
        sim_id: u16,
        target: u16,
    ) -> Vec<(u32, String)> {
        let entries = vm
            .pie_menu(world, sim_id, target)
            .expect("pie_menu failed with VM trap");
        entries
            .into_iter()
            .map(|e| {
                let target_guid = world.objects[&(e.action.target as u16)].guid;
                let def = vm.catalog.object(target_guid).unwrap();
                let ttab = vm.program.libraries[&def.resource].interactions[&128]
                    .as_ref()
                    .unwrap();
                let name = e.name.unwrap_or_else(|| {
                    ttab.interactions
                        .iter()
                        .position(|i| i.string_index == e.action.table_index as u32)
                        .map(|idx| format!("entry_{idx}"))
                        .unwrap_or_default()
                });
                (e.action.table_index as u32, name)
            })
            .collect()
    }

    /// Picks a pie-menu interaction by `table_index` on `target` via real `vm.pie_menu`
    /// and `vm.pick`, then steps the Sim's `IdleForInput` thread until the interaction finishes.
    ///
    /// Invokes `on_yield(world, yields_while_active)` on each yield while the interaction is running.
    fn run_pie_interaction(
        vm: &mut Interpreter<'_>,
        world: &mut World,
        sim_id: u16,
        target: u16,
        table_index: u32,
        max_turns: usize,
        mut on_yield: impl FnMut(&mut World, usize),
    ) -> usize {
        let entries = vm.pie_menu(world, sim_id, target).expect("pie_menu failed");
        let chosen = entries
            .into_iter()
            .find(|e| e.action.table_index as u32 == table_index)
            .unwrap_or_else(|| {
                panic!("pie_menu on object {target} did not offer interaction index {table_index}")
            });
        let uid = vm
            .pick(world, sim_id, chosen.action)
            .expect("pick failed")
            .expect("action queue rejected picked interaction");
        assert!(uid > 0);

        let mut active_yields = 0usize;
        let mut saw_started = false;
        for _ in 0..max_turns {
            // Simulate normal scheduler lockout decay so Sleep/idle counts down each turn.
            world.objects.get_mut(&sim_id).unwrap().data[25] = 1;
            let status = vm
                .turn(world, sim_id, 4_000)
                .expect("VM trap during Sim interaction turn");
            let stack_depth = world.objects[&sim_id].stack.len();
            if stack_depth > 1 {
                saw_started = true;
                if matches!(status, Status::Yielded) {
                    active_yields += 1;
                    on_yield(world, active_yields);
                }
            } else if saw_started {
                // Interaction frame returned cleanly to SimMain's IdleForInput!
                // Clear Sim's active action & DONE dialogs as end-of-tick does.
                if let Some(person) = world.objects.get_mut(&sim_id).unwrap().person.as_mut() {
                    person.active.uid = 0;
                    person.active.flags = 0;
                    person.data[33] = 0;
                    person.object_uses.clear();
                }
                world.dialogs.records.retain(|r| r.status != DIALOG_DONE);
                return active_yields;
            } else if matches!(status, Status::Yielded) {
                // Non-yielding interactions start and finish within the very same turn,
                // moving the completed action into `person.last` and clearing `person.active`.
                let person = world.objects[&sim_id].person.as_ref().unwrap();
                if person.queue.is_empty() && (person.active.uid == uid || person.last.uid == uid) {
                    if let Some(person) = world.objects.get_mut(&sim_id).unwrap().person.as_mut() {
                        person.active.uid = 0;
                        person.active.flags = 0;
                        person.data[33] = 0;
                        person.object_uses.clear();
                    }
                    world.dialogs.records.retain(|r| r.status != DIALOG_DONE);
                    return active_yields;
                }
            }
        }
        panic!(
            "picked interaction {table_index} on object {target} did not complete within {max_turns} turns"
        );
    }
}

fn played_sounds(sounds: &RefCell<Vec<SoundEvent>>) -> Vec<String> {
    sounds
        .borrow()
        .iter()
        .filter_map(|e| match e {
            SoundEvent::Play { name, .. } => Some(name.clone()),
            SoundEvent::Stop { .. } => None,
        })
        .collect()
}
