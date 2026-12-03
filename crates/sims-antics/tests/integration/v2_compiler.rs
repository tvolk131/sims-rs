//! Comprehensive CI-safe tests for the `.antics` v2 high-level compiler,
//! `.air` (Antics IR) split, `sims-antics expand` CLI, formal safety verifier,
//! and live `sims-vm` execution of v2 prototypes (Camp Cot, Retro TV, Floor Lamp,
//! Frost Fridge + Counter + Stove + Meal Plate).
//!
//! Zero commercial assets required.

use sims_antics::{
    CompiledObject, PackResolverConfig, compile_air, compile_v2_object_file, compile_v2_pack_dir,
    compile_v2_source, expand_v2_to_air, verify_object_safety, verify_pack_safety,
};
use sims_content::Catalog;
use sims_core::GameRng;
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::execution::{ObjectFunction, ObjectFunctions, Slots, constants};
use sims_formats::iff::Iff;
use sims_formats::lot::Array as LotArray;
use sims_formats::saved_objects::{
    Frame, Interaction as SavedInteraction, Person, Slot as SavedSlot,
};
use sims_formats::strings::StringTable;
use sims_sim::rooms::Room;
use sims_sim::{Object, World};
use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, SoundEvent, Status, Stream};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

mod cli_pack;
mod for_inversion;
mod interop;
mod open_pack;
mod pr_e;
mod pr_e_review;
mod pr_f;
mod prototypes;
mod range_edges;
mod readability;
mod sol_r1;
mod sol_r2;
mod spans_and_semantics;
mod tier3;
mod tier3_review;
mod tier3_review_diagnostics;
mod tiers_1_2;
mod tiers_1_2_review;

use pr_e::bhav_locals;
use prototypes::{CAMP_COT_V2, COMMON_HELPERS_V2, FLOOR_LAMP_V2, REST_TEMPLATE_V2, RETRO_TV_V2};

const DIALOG_DONE: u8 = 5;
const SIM_GUID: u32 = 0x7F00_00FF;
const MOTIVE_ENERGY: usize = 5;
const MOTIVE_COMFORT: usize = 6;
const MOTIVE_HUNGER: usize = 7;
const MOTIVE_ROOM: usize = 13;
const MOTIVE_FUN: usize = 15;
const SKILL_COOKING: usize = 10;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct CleanupDir(PathBuf);

impl CleanupDir {
    fn new(label: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-v2-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for CleanupDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_sims-antics")
}

// Collected immediately into a sorted `BTreeSet` for deterministic comparison.
#[allow(clippy::disallowed_methods)]
fn list_dir(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("read_dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect()
}

// ---------------------------------------------------------------------------
// Minimal authentic `sims-vm` harness for live execution of v2 CompiledObjects
// ---------------------------------------------------------------------------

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
                lib.strings.insert(
                    chunk.id,
                    table.entries.into_iter().map(|e| e.text).collect(),
                );
            }
            b"CTSS" => {
                let table = StringTable::parse(data).unwrap();
                lib.catalog_strings.insert(
                    chunk.id,
                    table
                        .entries
                        .into_iter()
                        .map(|e| (e.language, e.text))
                        .collect(),
                );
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
    motives[MOTIVE_ROOM] = -10.0;
    motives[MOTIVE_FUN] = -25.0;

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
    data[29] = 1;
    data[67] = 5;

    let mut person_data = vec![0i16; 256];
    person_data[58] = 25;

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

struct V2VmFixture {
    program: Program,
    catalog: Catalog,
    world: World,
    sim_id: u16,
    ttas_by_guid: BTreeMap<u32, Vec<String>>,
}

impl V2VmFixture {
    fn from_objects(objects: &[&CompiledObject], starting_funds: i32) -> Self {
        Self::from_objects_with_libs(objects, starting_funds, None, None)
    }

    /// Like [`Self::from_objects`], but also compiles synthetic `.air` into the global library
    /// (BHAV 256..=4095, BCON 256..) and an optional semi-global library (BHAV/BCON 8192..)
    /// shared by every object.
    fn from_objects_with_libs(
        objects: &[&CompiledObject],
        starting_funds: i32,
        global_air: Option<&str>,
        semi_global_air: Option<&str>,
    ) -> Self {
        const GLOBAL_RES: usize = 0;
        fn air_library(src: &str) -> Library {
            let module = compile_air(src).expect("compile synthetic library .air");
            let mut lib = Library::default();
            for (&id, bhav) in &module.behaviors {
                let raw = sims_antics::encode::encode_bhav(bhav).expect("encode_bhav");
                lib.behaviors.insert(id, Behavior::parse(&raw).unwrap());
                lib.names.insert(id, bhav.label.clone());
            }
            for (&id, bcon) in &module.constants {
                lib.constants.insert(id, bcon.values.clone());
            }
            lib
        }

        let mut catalog = Catalog {
            global: GLOBAL_RES,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let global_lib = global_air.map_or_else(Library::default, air_library);
        let mut libraries = BTreeMap::from([(GLOBAL_RES, global_lib)]);
        let semi_res = objects.len() + 2;
        let semi_link = semi_global_air.map(|src| {
            libraries.insert(semi_res, air_library(src));
            semi_res
        });
        let mut semi_globals = BTreeMap::new();
        let mut ttas_by_guid = BTreeMap::new();

        for (idx, obj) in objects.iter().enumerate() {
            let res_id = idx + 1;
            let iff = Iff::parse(obj.iff_bytes.clone()).expect("IFF parse");
            assert!(iff.map_error().is_none(), "IFF rsmp error in {}", obj.name);
            if let Some(ttas) = iff.get(b"TTAs", 128) {
                let tbl = StringTable::parse(iff.data(ttas)).expect("TTAs parse");
                let names: Vec<String> = tbl.entries.into_iter().map(|e| e.text).collect();
                ttas_by_guid.insert(obj.guid, names);
            }
            let lib = load_iff_into_vm(&iff, res_id, &mut catalog);
            libraries.insert(res_id, lib);
            semi_globals.insert(res_id, semi_link);
        }

        let sim_res = objects.len() + 1;
        let sim_module = compile_air(
            r#"
tree 4097 "SimMain" (args: 1) {
    while 0 == 0 {
        param[0] := 1;
        idle_for_input(param[0], 1);
    }
    return true;
}
"#,
        )
        .expect("compile SimMain");
        let mut sim_lib = Library::default();
        for (&id, bhav) in &sim_module.behaviors {
            let raw = sims_antics::encode::encode_bhav(bhav).expect("encode_bhav");
            sim_lib.behaviors.insert(id, Behavior::parse(&raw).unwrap());
        }
        let mut sim_words = [0i16; DEFINITION_WORDS];
        sim_words[9] = 2; // person
        sim_words[14] = SIM_GUID as u16 as i16;
        sim_words[15] = (SIM_GUID >> 16) as i16;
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
        let sim_idx = catalog.objects.len();
        catalog.objects.push(sims_content::Object {
            guid: SIM_GUID,
            resource: sim_res,
            chunk: 128,
            kind: 2,
            master: 0,
        });
        catalog.by_guid.insert(SIM_GUID, sim_idx);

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
        world.globals[1] = 1;
        world.globals[7] = 1;
        world.globals[8] = 2000;
        world.globals[10] = 1;
        world.globals[14] = (starting_funds / 10000) as i16;
        world.globals[13] = (starting_funds % 10000) as i16;
        world.budget.funds = starting_funds;
        world.budget.days = vec![Some([0; 8])];
        world.lot_rng = GameRng::from_state(11);
        world.global_rng = GameRng::from_state(22);

        world.arrays.insert(0, make_lot_array(4, 0));
        for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
            world.arrays.insert(floors, make_lot_array(2, 0));
            world.arrays.insert(walls, make_lot_array(14, 0));
            world.arrays.insert(flags, make_lot_array(1, 0));
        }
        world.arrays.insert(3, make_lot_array(2, 0));
        world.arrays.insert(103, make_lot_array(2, 0));
        world.arrays.insert(9, make_lot_array(1, 0xff));
        world.arrays.insert(10, make_lot_array(1, 0xff));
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
            ttas_by_guid,
        }
    }

    fn spawn(&mut self, guid: u32, tx: i32, ty: i32) -> u16 {
        let vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
        let id = vm
            .create(&mut self.world, guid)
            .expect("vm.create should succeed");
        let px = tx * 16 + 8;
        let py = ty * 16 + 8;
        let obj = self.world.objects.get_mut(&id).unwrap();
        obj.position = [px, py, 1];
        obj.footprint = [px - 8, py - 8, px + 8, py + 8];
        obj.data[1] = 0;
        obj.data[29] = 1;
        let idx = (tx as usize * 64 + ty as usize) * 2;
        let grid = &mut self.world.arrays.get_mut(&3).unwrap().data;
        grid[idx..idx + 2].copy_from_slice(&(id as i16).to_le_bytes());
        id
    }

    fn pie_menu_labels(&mut self, target_id: u16) -> Vec<String> {
        let vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
        let entries = vm
            .pie_menu(&mut self.world, self.sim_id, target_id)
            .expect("pie_menu should not trap");
        let guid = self.world.objects[&target_id].guid;
        let names = self.ttas_by_guid.get(&guid);
        entries
            .into_iter()
            .map(|e| {
                e.name.unwrap_or_else(|| {
                    names
                        .and_then(|v| v.get(e.action.table_index as usize))
                        .cloned()
                        .unwrap_or_else(|| format!("entry_{}", e.action.table_index))
                })
            })
            .collect()
    }

    fn run_interaction(
        &mut self,
        target_id: u16,
        label: &str,
        cancel_on_yield: Option<usize>,
    ) -> Vec<SoundEvent> {
        let sounds = RefCell::new(Vec::new());
        {
            let mut vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
            vm.sounds = Some(&sounds);
            let entries = vm
                .pie_menu(&mut self.world, self.sim_id, target_id)
                .expect("pie_menu");
            let guid = self.world.objects[&target_id].guid;
            let names = self.ttas_by_guid.get(&guid);
            let chosen = entries
                .into_iter()
                .find(|e| {
                    let ename = e.name.clone().unwrap_or_else(|| {
                        names
                            .and_then(|v| v.get(e.action.table_index as usize))
                            .cloned()
                            .unwrap_or_default()
                    });
                    ename == label
                })
                .unwrap_or_else(|| {
                    panic!("interaction '{label}' not offered on object {target_id}")
                });
            let uid = vm
                .pick(&mut self.world, self.sim_id, chosen.action)
                .expect("pick")
                .expect("queue accepted");
            assert!(uid > 0);

            let mut active_yields = 0usize;
            let mut saw_started = false;
            let mut cancelled = false;
            for _ in 0..80 {
                self.world.objects.get_mut(&self.sim_id).unwrap().data[25] = 1;
                let status = vm
                    .turn(&mut self.world, self.sim_id, 4_000)
                    .expect("VM trap during interaction turn");
                let depth = self.world.objects[&self.sim_id].stack.len();
                if depth > 1 {
                    saw_started = true;
                    if matches!(status, Status::Yielded) {
                        active_yields += 1;
                        if cancel_on_yield == Some(active_yields) && !cancelled {
                            assert!(
                                vm.cancel(&mut self.world, self.sim_id, uid)
                                    .expect("vm.cancel"),
                                "cancel should return true"
                            );
                            cancelled = true;
                        }
                    }
                } else if saw_started {
                    break;
                } else if matches!(status, Status::Yielded) {
                    let person = self.world.objects[&self.sim_id].person.as_ref().unwrap();
                    if person.queue.is_empty()
                        && (person.active.uid == uid || person.last.uid == uid)
                    {
                        break;
                    }
                }
            }
            if let Some(person) = self
                .world
                .objects
                .get_mut(&self.sim_id)
                .unwrap()
                .person
                .as_mut()
            {
                person.active.uid = 0;
                person.active.flags = 0;
                person.data[33] = 0;
                person.object_uses.clear();
            }
            self.world
                .dialogs
                .records
                .retain(|r| r.status != DIALOG_DONE);
        }
        sounds.into_inner()
    }

    fn run_interaction_with_dialog(&mut self, target_id: u16, label: &str, answer_status: u8) {
        let vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
        let entries = vm
            .pie_menu(&mut self.world, self.sim_id, target_id)
            .expect("pie_menu");
        let guid = self.world.objects[&target_id].guid;
        let names = self.ttas_by_guid.get(&guid);
        let chosen = entries
            .into_iter()
            .find(|e| {
                let ename = e.name.clone().unwrap_or_else(|| {
                    names
                        .and_then(|v| v.get(e.action.table_index as usize))
                        .cloned()
                        .unwrap_or_default()
                });
                ename == label
            })
            .unwrap_or_else(|| panic!("interaction '{label}' not offered on object {target_id}"));
        let uid = vm
            .pick(&mut self.world, self.sim_id, chosen.action)
            .expect("pick")
            .expect("queue accepted");
        assert!(uid > 0);
        let mut saw_started = false;
        for _ in 0..80 {
            self.world.objects.get_mut(&self.sim_id).unwrap().data[25] = 1;
            let status = vm
                .turn(&mut self.world, self.sim_id, 4_000)
                .expect("VM trap during dialog interaction");
            if let Some(rec) = self
                .world
                .dialogs
                .records
                .iter_mut()
                .rev()
                .find(|r| r.caller == self.sim_id && r.status != DIALOG_DONE)
            {
                rec.status = answer_status;
            }
            let depth = self.world.objects[&self.sim_id].stack.len();
            if depth > 1 {
                saw_started = true;
            } else if saw_started {
                break;
            } else if matches!(status, Status::Yielded) {
                let person = self.world.objects[&self.sim_id].person.as_ref().unwrap();
                if person.queue.is_empty() && (person.active.uid == uid || person.last.uid == uid) {
                    break;
                }
            }
        }
        if let Some(person) = self
            .world
            .objects
            .get_mut(&self.sim_id)
            .unwrap()
            .person
            .as_mut()
        {
            person.active.uid = 0;
            person.active.flags = 0;
            person.data[33] = 0;
            person.object_uses.clear();
        }
        self.world
            .dialogs
            .records
            .retain(|r| r.status != DIALOG_DONE);
    }

    fn eval_guard_tree(&mut self, target_id: u16, tree: u16, param0: i16) -> bool {
        let sim_id = self.sim_id;
        let target_guid = self.world.objects[&target_id].guid;
        let code_owner_type = self
            .world
            .types
            .iter()
            .find_map(|(&ty_id, &guid)| (guid == target_guid).then_some(ty_id as i16))
            .expect("target object type registered");
        let saved_stack = self.world.objects[&sim_id].stack.clone();
        let saved_storage = self.world.frame_storage.remove(&sim_id);
        self.world.objects.get_mut(&sim_id).unwrap().stack = vec![Frame {
            stack_object: target_id as i16,
            tree,
            node: 0,
            parameters: [param0, 0, 0, 0].into(),
            locals: [0; 16].into(),
            primitive_state: 0,
            code_owner_type,
        }];
        let vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
        let status = vm
            .turn(&mut self.world, sim_id, 4_000)
            .expect("guard tree must not trap");
        assert!(
            matches!(status, Status::Returned(_)),
            "guard tree must return synchronously, got {status:?}"
        );
        let res = matches!(status, Status::Returned(true));
        self.world.objects.get_mut(&sim_id).unwrap().stack = saved_stack;
        self.world.frame_storage.remove(&sim_id);
        if let Some(storage) = saved_storage {
            self.world.frame_storage.insert(sim_id, storage);
        }
        res
    }

    /// Runs `tree` on the Sim with `target_id` as the stack object and `param0`, returning the
    /// tree's true/false exit or the VM fault (e.g. `Trap::ErrorBranch` from `panic!()`).
    fn try_run_tree(
        &mut self,
        target_id: u16,
        tree: u16,
        param0: i16,
    ) -> Result<bool, sims_vm::Fault> {
        let sim_id = self.sim_id;
        let target_guid = self.world.objects[&target_id].guid;
        let code_owner_type = self
            .world
            .types
            .iter()
            .find_map(|(&ty_id, &guid)| (guid == target_guid).then_some(ty_id as i16))
            .expect("target object type registered");
        let saved_stack = self.world.objects[&sim_id].stack.clone();
        let saved_storage = self.world.frame_storage.remove(&sim_id);
        self.world.objects.get_mut(&sim_id).unwrap().stack = vec![Frame {
            stack_object: target_id as i16,
            tree,
            node: 0,
            parameters: [param0, 0, 0, 0].into(),
            locals: [0; 16].into(),
            primitive_state: 0,
            code_owner_type,
        }];
        let vm = Interpreter::new(&self.program, &self.catalog, Stream::Lot);
        let status = vm.turn(&mut self.world, sim_id, 4_000);
        self.world.objects.get_mut(&sim_id).unwrap().stack = saved_stack;
        self.world.frame_storage.remove(&sim_id);
        if let Some(storage) = saved_storage {
            self.world.frame_storage.insert(sim_id, storage);
        }
        let status = status?;
        assert!(
            matches!(status, Status::Returned(_)),
            "tree must return synchronously, got {status:?}"
        );
        Ok(matches!(status, Status::Returned(true)))
    }

    fn sim_motive(&self, m: usize) -> f32 {
        self.world.objects[&self.sim_id]
            .person
            .as_ref()
            .unwrap()
            .motives[m]
    }

    fn sim_skill(&self, s: usize) -> i16 {
        self.world.objects[&self.sim_id]
            .person
            .as_ref()
            .unwrap()
            .data[s]
    }

    fn obj_attr(&self, id: u16, idx: usize) -> i16 {
        self.world.objects[&id].attributes[idx]
    }

    fn obj_data(&self, id: u16, idx: usize) -> i16 {
        self.world.objects[&id].data[idx]
    }
}
