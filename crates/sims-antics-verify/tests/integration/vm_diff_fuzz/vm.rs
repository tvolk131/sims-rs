//! Running one generated tree in `sims-vm` from a seeded world, and what of the run each
//! checker's relation observes.

use super::pairs::{BOUNDARY, Rng, TREE};
use sims_antics::ir::BhavChunk;
use sims_content::Catalog;
use sims_formats::behavior::Behavior;
use sims_formats::saved_objects::{Frame, Slot};
use sims_sim::{FrameStorage, Object, World};
use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Status, Stream, TrapKind};
use std::collections::BTreeMap;

/// The running object, and a second object of the same type the stack object may name.
pub const ME: u16 = 1;
pub const OTHER: u16 = 2;
const TYPE: u16 = 1;
const GUID: u32 = 0x7E57_F022;
const DEFINITION: u16 = 128;
/// Instructions one run (or one turn of a threaded run) may execute.
const BUDGET: usize = 4_000;
/// Turns a threaded run may take.
const TURNS: usize = 6;
/// The frame-storage word a synchronous run's parameters start at: `run_tree`'s call
/// marker and the frame header, eight words each (`interpreter.rs:1171`).
const FRAME_START: usize = 16;

/// What each checker's relation observes of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// Everything the world holds: frames left by a fault (node numbers included), frame
    /// storage (residue), last branch results, scratch pointers, random streams.
    Strict,
    /// The behavioral relation: as [`Self::Strict`] without node numbers, frames, frame
    /// storage or last branch results.
    Behavioral,
}

/// A randomized start.
#[derive(Debug, Clone)]
pub struct State {
    pub params: Vec<i16>,
    /// Frame-storage words after the header (`args + local`), `None` for half a pointer.
    pub frame_words: Vec<Option<i16>>,
    pub temps: [[i16; 8]; 2],
    pub attrs: [[i16; 8]; 2],
    pub data: [[i16; 72]; 2],
    pub globals: [i16; 64],
    pub stack_object: i16,
    /// Words the rest of the lot writes between turns: `(turn, global, value)` and
    /// `(turn, attribute of the other object, value)`.
    pub noise: Vec<(usize, bool, usize, i16)>,
}

impl State {
    /// A start for trees `a` and `b`, with words drawn from boundary values, the trees'
    /// own literals and their neighbors, and any word.
    pub fn new(seed: u64, a: &BhavChunk, b: &BhavChunk) -> Self {
        let mut rng = Rng::new(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0xA11CE);
        let mut pool: Vec<i16> = BOUNDARY.to_vec();
        for bhav in [a, b] {
            for ins in &bhav.instructions {
                for w in 0..4 {
                    let v = i16::from_le_bytes([ins.operands[2 * w], ins.operands[2 * w + 1]]);
                    pool.extend([v, v.wrapping_add(1), v.wrapping_sub(1)]);
                }
            }
        }
        pool.extend([ME as i16, OTHER as i16]);
        let word = |rng: &mut Rng| match rng.below(10) {
            0..=6 => rng.pick(&pool),
            7..=8 => rng.below(5) as i16 - 1,
            _ => rng.next() as i16,
        };
        let frame_len = usize::from(a.args.max(b.args)) + usize::from(a.locals.max(b.locals));
        Self {
            params: (0..usize::from(a.args.max(b.args)))
                .map(|_| word(&mut rng))
                .collect(),
            frame_words: (0..frame_len)
                .map(|_| (!rng.chance(1, 10)).then(|| word(&mut rng)))
                .collect(),
            temps: std::array::from_fn(|_| std::array::from_fn(|_| word(&mut rng))),
            attrs: std::array::from_fn(|_| std::array::from_fn(|_| word(&mut rng))),
            data: std::array::from_fn(|_| {
                let mut d = [0i16; 72];
                for i in [0, 1, 4, 71] {
                    d[i] = word(&mut rng);
                }
                d
            }),
            globals: std::array::from_fn(|i| if i == 34 { 0 } else { word(&mut rng) }),
            stack_object: match rng.below(8) {
                0..=3 => ME as i16,
                4..=6 => OTHER as i16,
                _ => rng.pick(&[0, 9, -1]),
            },
            noise: (0..rng.below(6))
                .map(|_| {
                    (
                        rng.below(TURNS),
                        rng.chance(1, 2),
                        rng.below(8),
                        word(&mut rng),
                    )
                })
                .collect(),
        }
    }
}

fn program(bhav: &BhavChunk) -> Program {
    let mut libraries = BTreeMap::from([(0, Library::default()), (1, Library::default())]);
    let lib = libraries.get_mut(&1).expect("own library");
    lib.behaviors.insert(
        bhav.id,
        Behavior {
            format: bhav.format,
            kind: bhav.kind,
            args: bhav.args,
            locals: bhav.locals,
            revision: bhav.revision,
            instructions: bhav.instructions.clone(),
        },
    );
    lib.names.insert(bhav.id, bhav.label.clone());
    let mut words = [0i16; DEFINITION_WORDS];
    words[9] = 4;
    words[14] = GUID as u16 as i16;
    words[15] = (GUID >> 16) as u16 as i16;
    lib.definitions.insert(DEFINITION, words);
    lib.definition_order.push(DEFINITION);
    Program {
        global: 0,
        libraries,
        semi_globals: BTreeMap::from([(1, None)]),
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
    }
}

fn catalog() -> Catalog {
    Catalog {
        global: 0,
        objects: vec![sims_content::Object {
            guid: GUID,
            resource: 1,
            chunk: DEFINITION,
            kind: 4,
            master: 0,
        }],
        by_guid: BTreeMap::from([(GUID, 0)]),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    }
}

fn object(id: u16, attributes: &[i16], temps: &[i16], data: &[i16]) -> Object {
    Object {
        id,
        guid: GUID,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: attributes.to_vec(),
        temps: temps.to_vec().into(),
        data: data.to_vec(),
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: vec![Slot {
            unknown: 0,
            object: 0,
        }],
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

fn world(s: &State) -> World {
    World {
        globals: s.globals.to_vec(),
        order: vec![ME, OTHER],
        types: BTreeMap::from([(TYPE, GUID)]).into(),
        objects: BTreeMap::from([
            (ME, object(ME, &s.attrs[0], &s.temps[0], &s.data[0])),
            (OTHER, object(OTHER, &s.attrs[1], &s.temps[1], &s.data[1])),
        ])
        .into(),
        ..World::empty()
    }
}

/// How a run went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Returned(bool),
    Fault(String),
    /// Still running after [`TURNS`] turns.
    Running,
}

/// A run: how it ended, and the world after each yield and at its end, as the relation
/// observes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub outcome: Outcome,
    pub snapshots: Vec<String>,
}

/// A trap that says the run left what the model covers (an instruction budget, or
/// something `sims-vm` does not port), so the start shows nothing.
fn out_of_model(kind: &TrapKind) -> bool {
    matches!(
        kind,
        TrapKind::BudgetExhausted { .. }
            | TrapKind::Unsupported(_)
            | TrapKind::UnsupportedScope { .. }
            | TrapKind::Unimplemented { .. }
    )
}

/// The world as `relation` observes it.
fn snapshot(world: &World, relation: Relation) -> String {
    let mut w = world.clone();
    if relation == Relation::Behavioral {
        w.frame_storage = Default::default();
        for id in [ME, OTHER] {
            if let Some(o) = w.objects.get_mut(&id) {
                o.stack.clear();
                o.last_result = false;
            }
        }
    }
    format!("{w:?}")
}

/// Runs `bhav` as `run_tree`'s synchronous tree from `s`, its frame seeded from the
/// frame-storage words. `None` when the run leaves the model.
pub fn run_sync(bhav: &BhavChunk, s: &State, relation: Relation) -> Option<Run> {
    let program = program(bhav);
    let catalog = catalog();
    let mut world = world(s);
    let mut words = vec![Some(0); FRAME_START];
    words.extend(s.frame_words.iter().copied());
    let storage = FrameStorage {
        words,
        ..FrameStorage::default()
    };
    world.frame_storage = BTreeMap::from([(ME, storage)]).into();
    let vm = Interpreter::new(&program, &catalog, Stream::Lot);
    let outcome = match vm.run_tree(&mut world, ME, TREE, s.stack_object, &s.params, BUDGET) {
        Ok(b) => Outcome::Returned(b),
        Err(fault) if out_of_model(fault.trap.kind()) => return None,
        Err(fault) => Outcome::Fault(format!("{:?}", fault.trap.kind())),
    };
    Some(Run {
        outcome,
        snapshots: vec![snapshot(&world, relation)],
    })
}

/// Runs `bhav` as the only frame of my thread, turn by turn, applying the state's noise
/// between turns. `None` when the run leaves the model.
pub fn run_thread(bhav: &BhavChunk, s: &State, relation: Relation) -> Option<Run> {
    let program = program(bhav);
    let catalog = catalog();
    let mut world = world(s);
    let mut params = s.params.clone();
    params.resize(usize::from(bhav.args), 0);
    let locals: Vec<i16> = (0..usize::from(bhav.locals))
        .map(|k| {
            s.frame_words
                .get(usize::from(bhav.args) + k)
                .copied()
                .flatten()
                .unwrap_or(0)
        })
        .collect();
    world.objects.get_mut(&ME).expect("me").stack = vec![Frame {
        stack_object: s.stack_object,
        tree: TREE,
        node: 0,
        parameters: params.into(),
        locals: locals.into(),
        primitive_state: 0,
        code_owner_type: TYPE as i16,
    }];
    let vm = Interpreter::new(&program, &catalog, Stream::Lot);
    let mut snapshots = Vec::new();
    for turn in 0..TURNS {
        match vm.turn(&mut world, ME, BUDGET) {
            Ok(Status::Returned(b)) => {
                snapshots.push(snapshot(&world, relation));
                return Some(Run {
                    outcome: Outcome::Returned(b),
                    snapshots,
                });
            }
            Ok(_) => {
                snapshots.push(snapshot(&world, relation));
                for &(at, global, index, value) in &s.noise {
                    if at != turn {
                        continue;
                    }
                    if global {
                        // Globals other code writes (never 34, the scratch redirection).
                        world.globals[index] = value;
                    } else if let Some(o) = world.objects.get_mut(&OTHER) {
                        o.attributes[index] = value;
                    }
                }
            }
            Err(fault) if out_of_model(fault.trap.kind()) => return None,
            Err(fault) => {
                snapshots.push(snapshot(&world, relation));
                return Some(Run {
                    outcome: Outcome::Fault(format!("{:?}", fault.trap.kind())),
                    snapshots,
                });
            }
        }
    }
    Some(Run {
        outcome: Outcome::Running,
        snapshots,
    })
}
