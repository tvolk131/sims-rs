//! Nested continue/break, indirect `param0`, and validation in the DSL.

use super::*;

#[test]
fn dsl_nested_continue_break_indirect_param0_and_validation_regressions() {
    // 1. Positive VM regression for nested while + inner continue + inner break + trailing statements,
    //    AND scope(22, 0) indirect param[0] preservation across idle(), AND trailing uninitialized `local`
    //    inside a labeled tree (Sol Round 1 P2 #7, P2 #8, P3 #2).
    let script = r#"
tree 4096 "NestedLoops" {
    let outer = 0;
    let acc = 0;
    while outer < 3 {
        let inner = 0;
        while inner < 5 {
            inner += 1;
            if inner == 2 {
                continue;
            }
            if inner == 4 {
                break;
            }
            acc += inner;
        }
        outer += 1;
    }
    my.attr[0] := acc;
    my.attr[1] := outer;
    return true;
}

tree 4097 "IndirectParam0AcrossIdle" (args: 1) {
    idle(2);
    my.attr[2] := scope(22, 0);
    return true;
}

tree 4098 "LabeledTrailingUninitializedLocal" {
    @start:
    play_sound(1);
    local scratch;
}
"#;
    let compiled = compile_antics(script).expect("regression script failed to compile");
    assert_eq!(compiled.behaviors[&4098].instructions.len(), 1);
    assert_eq!(compiled.behaviors[&4098].instructions[0].on_true, 0xFE);
    // Indirect scope(22, 0) + idle(2) must emit save/set/sleep/restore (4 instructions) + assign = 5.
    assert_eq!(compiled.behaviors[&4097].instructions.len(), 5);
    assert!(compiled.behaviors[&4097].locals >= 1);

    // Execute NestedLoops live in sims-vm: each of 3 outer iterations sums inner = 1 + 3 = 4 -> acc = 12, outer = 3!
    const TEST_GUID: u32 = 0x7F00_00EE;
    let mut lib = Library::default();
    for (&id, bhav) in &compiled.behaviors {
        let raw = sims_antics::encode::encode_bhav(bhav).unwrap();
        lib.behaviors.insert(id, Behavior::parse(&raw).unwrap());
    }
    let mut words = [0i16; DEFINITION_WORDS];
    words[9] = 4;
    words[14] = TEST_GUID as u16 as i16;
    words[15] = (TEST_GUID >> 16) as u16 as i16;
    lib.definitions.insert(128, words);
    lib.definition_order.push(128);

    let program = Program {
        global: 0,
        libraries: BTreeMap::from([(0, Library::default()), (1, lib)]),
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
    };
    let catalog = Catalog {
        global: 0,
        objects: vec![sims_content::Object {
            guid: TEST_GUID,
            resource: 1,
            chunk: 128,
            kind: 4,
            master: 0,
        }],
        by_guid: BTreeMap::from([(TEST_GUID, 0)]),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    let mut world = World::empty();
    world.types.insert(1, TEST_GUID);
    world.order.push(1);
    let mut obj = make_sim_object(1);
    obj.guid = TEST_GUID;
    obj.person = None;
    obj.attributes = vec![0, 0, 0, 77, 0, 0, 0, 0];
    world.objects.insert(1, obj);

    let vm = Interpreter::new(&program, &catalog, Stream::Lot);
    assert!(vm.run_tree(&mut world, 1, 4096, 1, &[], 500).unwrap());
    assert_eq!(world.objects[&1].attributes[0], 12);
    assert_eq!(world.objects[&1].attributes[1], 3);

    // Step IndirectParam0AcrossIdle with param[0] = 3 -> must preserve 3 across idle(2) and read stack.attr[3] == 77!
    world.frame_storage.remove(&1);
    world.objects.get_mut(&1).unwrap().stack = vec![Frame {
        stack_object: 1,
        tree: 4097,
        node: 0,
        parameters: [3].into(),
        locals: [0].into(),
        primitive_state: 0,
        code_owner_type: 1,
    }];
    world.objects.get_mut(&1).unwrap().data[25] = 1;
    let mut returned = None;
    for _ in 0..8 {
        if let Status::Returned(v) = vm.turn(&mut world, 1, 500).unwrap() {
            returned = Some(v);
            break;
        }
    }
    assert_eq!(returned, Some(true));
    assert_eq!(world.objects[&1].attributes[2], 77);

    // 2. Negative validation regressions (Sol Round 1 P1 #2, P2 #3-#6).
    assert!(compile_antics(r#"tree 4096 "BadBreak" { break; }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "BadCont" { continue; }"#).is_err());
    assert!(
        compile_antics(r#"tree 4096 "DupLet" { let x = 1; let x = 2; return true; }"#).is_err()
    );
    assert!(compile_antics(r#"tree 4096 "Undeclared" { x := 1; return true; }"#).is_err());
    assert!(
        compile_antics(
            r#"tree 4096 "MissingStr" { dialog(kind: ok, message: str.nope); return true; }"#
        )
        .is_err()
    );
    // Reject Windows drive-prefixed filenames (`C:evil.antics`), duplicate callbacks, reserved callback 0/1,
    // unemitted tile dgrp_id/ttab_id, and non-private BCON IDs in private objects.
    assert!(
        sims_antics::manifest::ObjectManifest::parse(
            r#"
[object]
name = "BadDrive"
guid = 0x7F00_0091
scripts = ["C:evil.antics"]
"#
        )
        .is_err()
    );
    assert!(
        sims_antics::manifest::ObjectManifest::parse(
            r#"
[object]
name = "BadCb"
guid = 0x7F00_0092
[[callback]]
index = 0
action = "Init"
"#
        )
        .is_err()
    );
    assert!(
        compile_object_from_sources(
            r#"
[object]
name = "BadGlobalBcon"
guid = 0x7F00_0093
"#,
            &[(
                "bad.antics",
                r#"
bcon 256 "GlobalLeak" { v = 1 }
tree 4096 "Init" { my.attr[0] := bcon.v; return true; }
"#
            )]
        )
        .is_err()
    );
    // Unreachable private BCON IDs outside 4096..=4159 (e.g. 5000) are rejected in both scripts and manifest.
    assert!(
        compile_object_from_sources(
            r#"
[object]
name = "BadHighBcon"
guid = 0x7F00_0096
[[constant]]
id = 5000
label = "OutOfRange"
values = [1]
"#,
            &[]
        )
        .is_err()
    );
    assert!(
        compile_object_from_sources(
            r#"
[object]
name = "BadHighScriptBcon"
guid = 0x7F00_0097
"#,
            &[(
                "bad_high.antics",
                r#"
bcon 5000 "OutOfRange" { v = 1 }
tree 4096 "Init" { return true; }
"#
            )]
        )
        .is_err()
    );
    // Order-independent tile DGRP sharing: tile 0 may reference dgrp_id 102 defined by tile 1.
    let forward_tile = compile_object_from_sources(
        r#"
[object]
name = "ForwardSharedTile"
guid = 0x7F00_0098
master_id = 2
[[tile]]
guid = 0x7F00_009A
lead = true
sub_index = [0, 0]
dgrp_id = 102
[[tile]]
guid = 0x7F00_009B
sub_index = [1, 0]
dgrp_id = 102
shape = "double_bed_right"
"#,
        &[],
    )
    .expect("forward-ordered tile DGRP reference should succeed");
    let forward_iff = Iff::parse(forward_tile.iff_bytes).unwrap();
    assert!(forward_iff.get(b"DGRP", 102).is_some());
    assert!(
        compile_object_from_sources(
            r#"
[object]
name = "BadTileRef"
guid = 0x7F00_0094
master_id = 1
[[tile]]
guid = 0x7F00_0095
lead = true
sub_index = [0, 0]
dgrp_id = 999
"#,
            &[]
        )
        .is_err()
    );
    assert!(
        sims_antics::manifest::ObjectManifest::parse(
            r#"
[object]
name = "Bad"
guid = 0x7F00_0099
[[interaction]]
name = "Conflict"
action = "A"
test = "T"
guard = "G"
"#
        )
        .is_err()
    );
}
