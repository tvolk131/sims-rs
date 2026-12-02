//! The co-op tests and their shared fixtures.

use super::buy_build::verify_committed_buy_placement;
use super::*;
use crate::Program;
use sims_content::Catalog;
use sims_formats::behavior::{Behavior, Instruction};
use sims_formats::saved_objects::{Frame, Interaction, Person};
use sims_net::SessionConfig;
use sims_sim::Object;

mod buy_build;
mod dialogs;
mod fire;
mod panels;
mod session;
mod snapshots;

mod wire_golden;

fn test_person(id: u16, guid: u32, pos: [i32; 3]) -> Object {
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
    let person = Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; sims_sim::neighbors::PERSON_WORDS],
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    };
    let mut data = vec![0; 128];
    data[11] = id as i16;
    Object {
        id,
        guid,
        footprint: [0; 4],
        position: pos,
        unknown_short: 0,
        attributes: vec![0; 8],
        temps: [0; 8].into(),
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
        person: Some(Box::new(person)),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

fn test_object(id: u16, guid: u32, pos: [i32; 3]) -> Object {
    let mut data = vec![0; 128];
    data[11] = id as i16;
    Object {
        id,
        guid,
        footprint: [0; 4],
        position: pos,
        unknown_short: 0,
        attributes: vec![0; 8],
        temps: [0; 8].into(),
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

fn two_player_session(host_sim: Option<u16>, peer_sim: Option<u16>) -> SessionState {
    let mut session = SessionState::new("Host", None, SessionConfig::default());
    session.players.get_mut(&PlayerId(1)).unwrap().selected_sim = host_sim;
    session
        .players
        .get_mut(&PlayerId(1))
        .unwrap()
        .camera_rotation = CameraRotation::NORTH;
    session.players.insert(
        PlayerId(2),
        sims_net::PerPlayerState {
            player_id: PlayerId(2),
            name: "Peer".to_string(),
            role: PlayerRole::Peer,
            mode: PlayerMode::Live,
            selected_sim: peer_sim,
            camera_rotation: CameraRotation::SOUTH,
            endpoint_hint: None,
            transport_addr: None,
        },
    );
    session
}

fn run_expr_world() -> (Program, Catalog, World) {
    let make_tree = |args: u8, instructions: Vec<Instruction>| Behavior {
        format: 0x8002,
        kind: 0,
        args,
        locals: 0,
        revision: 0,
        instructions,
    };
    let mut behaviors = BTreeMap::new();
    // Tree 4096: Expression `Temp[0] := Global[3]`
    behaviors.insert(
        4096,
        make_tree(
            0,
            vec![Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [0, 0, 3, 0, 0, 5, 8, 6],
            }],
        ),
    );
    // Tree 4097: Expression `MyData[11] == Global[3]`
    behaviors.insert(
        4097,
        make_tree(
            0,
            vec![Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [11, 0, 3, 0, 0, 2, 3, 6],
            }],
        ),
    );
    // Tree 4098: Expression `Global[3] := Parameter[0]`
    behaviors.insert(
        4098,
        make_tree(
            1,
            vec![Instruction {
                opcode: 2,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [3, 0, 0, 0, 0, 5, 6, 9],
            }],
        ),
    );
    // Tree 4099: Generic Sims Call 12 (tile_depth -> Temp[0])
    behaviors.insert(
        4099,
        make_tree(
            0,
            vec![Instruction {
                opcode: 1,
                on_true: 0xfe,
                on_false: 0xff,
                operands: [12, 0, 0, 0, 0, 0, 0, 0],
            }],
        ),
    );

    let mut libraries = BTreeMap::new();
    libraries.insert(
        0,
        crate::Library::from(crate::LibraryData {
            behaviors,
            ..crate::LibraryData::default()
        }),
    );
    let program = Program {
        global: 0,
        libraries,
        semi_globals: BTreeMap::new(),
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
    };
    let objects_catalog = vec![
        sims_content::Object {
            guid: 0x1001,
            resource: 0,
            chunk: 1,
            kind: 2,
            master: 0,
        },
        sims_content::Object {
            guid: 0x1002,
            resource: 0,
            chunk: 2,
            kind: 2,
            master: 0,
        },
        sims_content::Object {
            guid: 0x1003,
            resource: 0,
            chunk: 3,
            kind: 2,
            master: 0,
        },
        sims_content::Object {
            guid: 0x2001,
            resource: 0,
            chunk: 4,
            kind: 4,
            master: 0,
        },
    ];
    let by_guid = objects_catalog
        .iter()
        .enumerate()
        .map(|(i, o)| (o.guid, i))
        .collect();
    let catalog = Catalog {
        global: 0,
        objects: objects_catalog,
        by_guid,
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let mut world = World::empty();
    world.size = 64;
    world.globals = vec![0; 64];
    world.globals[GLOBAL_SELECTED] = 10;
    world.types.insert(1, 0x1001);
    world.types.insert(2, 0x1002);
    world.types.insert(3, 0x1003);
    world.types.insert(4, 0x2001);
    world
        .objects
        .insert(10, test_person(10, 0x1001, [160, 320, 1]));
    world
        .objects
        .insert(20, test_person(20, 0x1002, [160, 320, 1]));
    world
        .objects
        .insert(30, test_person(30, 0x1003, [160, 320, 1]));
    world
        .objects
        .insert(40, test_object(40, 0x2001, [160, 320, 1]));
    world.order = vec![10, 20, 30, 40];
    world.people = vec![10, 20, 30];
    world.objects.get_mut(&10).unwrap().selected = true;
    let _ = std::mem::size_of::<Frame>();
    (program, catalog, world)
}

fn synthetic_coop_lot(
    program: Program,
    catalog: impl Into<std::sync::Arc<Catalog>>,
    world: World,
    frames: Frames,
) -> Lot {
    use crate::boot::{Finished, LoadReport};
    use crate::play::Play;
    use sims_sim::motives::{Curve, Rates, Tuning};
    let rates = || Rates::from_lookup(0, |_| None);
    let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
    let tuning = Tuning {
        rates: [rates(), rates(), rates()],
        adult_mood: vec![curve(7)],
        child_mood: vec![curve(7)],
    };
    let catalog: std::sync::Arc<Catalog> = catalog.into();
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog,
        surfaces: sims_content::Surfaces::default(),
        architecture_prices: crate::lifecycle::LotPrices::default(),
        world,
        tuning: Some(tuning),
        player: Answers::default(),
        frames,
        ticks: 0,
        start: 0,
        load: LoadReport {
            finished: Some(Finished {
                indicators_made: false,
                sim: Some(10),
                counted: 0,
            }),
            ..LoadReport::default()
        },
        halted: false,
        play: Play::default(),
        asks: false,
        answered: false,
        answered_emergency: false,
        asking: None,
        asking_special_panel: None,
        special_panels: crate::SpecialPanels::default(),
        special_panel_responses: std::collections::VecDeque::new(),
        view_rotation: 0,
        floor_rotation: 0,
        view_centre: None,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        default_character_name: String::new(),
        lot_name: String::new(),
        lot_description: String::new(),
        loaded: [0; 32],
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: None,
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners: None,
    }
}
