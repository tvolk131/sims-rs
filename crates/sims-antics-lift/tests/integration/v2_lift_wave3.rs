//! `lift --v2` wave 3 spellings: the lint's typed `std` constants (with their `use` lines),
//! method forms and remaining `?`, applied only where the object builds to the same bytes; and
//! PR I-4's cells and options: `sprite_flags[temp[k]]`, `sim.person[temp[k]]`,
//! `stack_obj.person[temp[k]]`, `stack_obj.neighbor.*`, `advert.delta[m]`, `fame`, `padN:`
//! bytes on `play_sound` and `clear_motive_changes`, and the parameter slots of `reach`,
//! `make_new_character` and `drop_onto`. Each is lifted in strict and in behavioral mode. Every
//! object is synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::lift_source;
use crate::v2_helpers::{has, lacks};

/// Both modes, which must agree on every spelling checked here.
fn lift_both(source: &str) -> [String; 2] {
    [lift_source(source, false), lift_source(source, true)]
}

#[test]
fn typed_constants_need_no_imports_and_method_forms_replace_target_arguments() {
    let source = r#"#[derive(Default)]
struct FableWave3Lamp {}

impl Object for FableWave3Lamp {
    const NAME: &str = "Fable Wave3 Lamp";
    const GUID: u32 = 0x7E00_0160;
}

impl FableWave3Lamp {
    const CHIME: Sound = Sound::fwav(0, "fable_chime");

    #[bhav(id = 4300)]
    fn lit(&mut self) {
        raw {
            my.data[8] flag_set 6;
        }
        play_sound(CHIME, stack_obj);
        refresh(1, 2);
        debit_funds(5, 3);
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "self.flags.set(ObjectFlags::InUse);",
                "stack_obj.play_sound(FABLE_CHIME);",
                "stack_obj.refresh(RefreshMode::RecountRoom);",
            ],
        );
        lacks(
            &lifted,
            &[
                // Prelude types: no `use` lines.
                "use std::engine",
                "use std::flags",
                "flag_set 6;",
                "play_sound(FABLE_CHIME, stack_obj)",
                "refresh(target:",
                "raw {",
            ],
        );
        // Prelude types need no imports: the header comments lead straight into the object.
        assert!(!lifted.contains("use std::"), "{lifted}");
        assert!(lifted.starts_with("// Decompiled by"), "{lifted}");
    }
}

#[test]
fn temp_indexed_cells_lift_to_their_names() {
    let source = r#"#[derive(Default)]
struct FableWave3Board {}

impl Object for FableWave3Board {
    const NAME: &str = "Fable Wave3 Board";
    const GUID: u32 = 0x7E00_0161;
}

impl FableWave3Board {
    #[bhav(id = 4300, args = 1)]
    fn t(&mut self, sim: &mut Sim) {
        temp[1] = self.sprite_flags[temp[3]];
        self.sprite_flags[temp[2]] = 1;
        temp[4] = sim.person[temp[5]];
        sim.person[temp[6]] = 2;
        temp[7] = stack_obj.person[temp[1]];
    }

    #[bhav(id = 4301)]
    fn o(&mut self) {
        temp[1] = stack_obj.sprite_flags[temp[0]];
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "let value_1 = unsafe { self.sprite_flags[temp[3]] };",
                "self.sprite_flags[temp[2]] = 1;",
                "temp[4] = sim.person[temp[5]];",
                "sim.person[temp[6]] = 2;",
                "temp[7] = stack_obj.person[value_1];",
                "temp[1] = stack_obj.sprite_flags[temp[0]];",
            ],
        );
        lacks(&lifted, &["scope(", "raw {"]);
    }
}

#[test]
fn neighbor_advertisement_and_fame_cells_lift_to_their_names() {
    let source = r#"#[derive(Default)]
struct FableWave3Desk {}

impl Object for FableWave3Desk {
    const NAME: &str = "Fable Wave3 Desk";
    const GUID: u32 = 0x7E00_0162;
}

impl FableWave3Desk {
    #[bhav(id = 4300, args = 1)]
    fn t(&mut self, sim: &mut Sim, advert: &mut Advert) {
        temp[0] = stack_obj.neighbor.field[2];
        temp[1] = stack_obj.neighbor.field[3];
        temp[2] = stack_obj.neighbor.person[10];
        temp[6] = stack_obj.neighbor.fame;
        temp[3] = sim.fame;
        sim.fame = temp[3] + 1;
        advert.delta[2] = 5;
        temp[4] = advert.personality[1];
        temp[5] = advert.minimum[15];
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                // In a Sim tree the object is `self`.
                "temp[0] = self.neighbor.age;",
                "temp[1] = self.neighbor.field[3];",
                "temp[2] = self.neighbor.person[10];",
                // Read by the next store, the register is named (v3.1 Wave 4B).
                "#[temp(3)]\n        let value_3 = sim.fame;",
                "sim.fame = slot_0;",
                "advert.delta[2] = 5;",
                "temp[4] = advert.personality[1];",
                "temp[5] = advert.minimum[15];",
                "temp[6] = self.neighbor.fame;",
            ],
        );
        lacks(&lifted, &["scope(", "person[81]", "raw {"]);
    }
}

#[test]
fn pad_bytes_lift_as_pad_options() {
    let source = r#"#[derive(Default)]
struct FableWave3Bell {}

impl Object for FableWave3Bell {
    const NAME: &str = "Fable Wave3 Bell";
    const GUID: u32 = 0x7E00_0163;
}

impl FableWave3Bell {
    #[bhav(id = 4300)]
    fn t(&mut self) {
        PlaySound::new(3).pad(3, 0x01).play();
        PlaySound::new(4).flags(4).pad(6, 0xff).pad(7, 0xfe).play();
        clear_motive_changes([0x07, 0x07, 0x05, 0x01, 0x14, 0, 0x64, 0]);
        clear_motive_changes();
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "PlaySound::new(3).pad(3, 0x01).play();",
                "PlaySound::new(4).flags(4).pad(6, 0xff).pad(7, 0xfe).play();",
                "clear_motive_changes([0x07, 0x07, 0x05, 0x01, 0x14, 0, 0x64, 0]);",
                "clear_motive_changes();",
            ],
        );
        lacks(&lifted, &[" pad(", "raw {"]);
    }
}

#[test]
fn parameter_slots_of_reach_make_new_character_and_drop_onto_lift() {
    let source = r#"#[derive(Default)]
struct FableWave3Crib {}

impl Object for FableWave3Crib {
    const NAME: &str = "Fable Wave3 Crib";
    const GUID: u32 = 0x7E00_0164;
}

impl FableWave3Crib {
    #[bhav(id = 4300, args = 2)]
    fn t(&mut self, sim: &mut Sim, lot: &mut Lot, a: i16, b: i16) {
        drop_onto(0, b);
        drop_onto(a, 3);
        Reach::new(1).moves().slot(b).run();
        Reach::new(0).run();
        let skin: i16 = 4;
        let age: i16 = 3;
        let sex: i16 = a;
        make_new_character(skin, age, sex, 1);
    }
}
"#;
    for (lifted, p) in lift_both(source)
        .iter()
        .zip([["param_0", "param_1"], ["p0", "p1"]])
    {
        // Behavioral mode names the arguments the tree only reads.
        has(
            lifted,
            &[
                &format!("drop_onto(0, {});", p[1]),
                &format!("drop_onto({}, 3);", p[0]),
                &format!("Reach::new(1).moves().slot({}).run();", p[1]),
                "Reach::new(0).run();",
                "make_new_character(slot_",
                ", 1)",
            ],
        );
        lacks(lifted, &["raw {"]);
    }
}

#[test]
fn a_comparison_looping_on_itself_keeps_its_allow() {
    let source = r#"#[derive(Default)]
struct FableWave3Trap {}

impl Object for FableWave3Trap {
    const NAME: &str = "Fable Wave3 Trap";
    const GUID: u32 = 0x7E00_0165;
}

impl FableWave3Trap {
    #[bhav(id = 4300)]
    fn t(&mut self) {
        temp[0] = 2;
        raw {
            @top:
            expr(temp[0] dec_gt 0) -> true: @top, false: @top;
        }
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "// antics-lint: allow(unbounded_loop_without_yield): the original's node loops on itself\n",
            ],
        );
    }
}

#[test]
fn a_result_tree_whose_failure_is_only_passed_on_lifts_with_question_mark() {
    let source = r#"use std::globals::*;

#[derive(Default)]
struct FableWave3Bench {}

impl Object for FableWave3Bench {
    const NAME: &str = "Fable Wave3 Bench";
    const GUID: u32 = 0x7E00_0166;
}

impl FableWave3Bench {
    #[bhav(id = 4300)]
    fn t(&mut self) {
        globals::set_up_object()?;
        self.weight = 1000;
    }
}
"#;
    for lifted in lift_both(source) {
        has(&lifted, &["globals::set_up_object()?;"]);
        lacks(&lifted, &["if !globals::set_up_object()", "raw {"]);
    }
}

#[test]
fn make_new_character_names_locals_only_it_reads() {
    let source = r#"#[derive(Default)]
struct FableWave3Cradle {}

impl Object for FableWave3Cradle {
    const NAME: &str = "Fable Wave3 Cradle";
    const GUID: u32 = 0x7E00_0167;
}

impl FableWave3Cradle {
    #[bhav(id = 4300, args = 1, locals = 3)]
    fn t(&mut self, sim: &mut Sim, lot: &mut Lot) {
        raw {
            make_new_character(skin: local[0], age: local[1], sex: local[2], species: 0);
        }
    }
}
"#;
    for lifted in lift_both(source) {
        has(&lifted, &["make_new_character(slot_0, slot_1, slot_2);"]);
        lacks(&lifted, &["raw {"]);
    }
}

#[test]
fn slot_parameter_0_lifts_inside_an_animation_handler() {
    let source = r#"#[derive(Default)]
struct FableWave3Shelf {}

impl Object for FableWave3Shelf {
    const NAME: &str = "Fable Wave3 Shelf";
    const GUID: u32 = 0x7E00_0168;
}

impl FableWave3Shelf {
    #[bhav(id = 4300, args = 1)]
    fn t(&mut self, sim: &mut Sim, a: i16) {
        for event in Anim::new(3).table(1).events(2).event_param() {
            Reach::new(1).moves().slot(a).run();
            drop_onto(a, 3);
        }
    }
}
"#;
    for lifted in lift_both(source) {
        // Behavioral mode keeps the number too: the animation's events land in argument 0.
        has(
            &lifted,
            &[
                "Reach::new(1).moves().slot(param_0).run();",
                "drop_onto(param_0, 3);",
            ],
        );
        lacks(&lifted, &["raw {", "p0: i16"]);
    }
}

#[test]
fn an_inherit_tree_names_its_runners_temp_indexed_and_fame_words() {
    let source = r#"#[derive(Default)]
struct FableWave3Gong {}

impl Object for FableWave3Gong {
    const NAME: &str = "Fable Wave3 Gong";
    const GUID: u32 = 0x7E00_0169;
}

impl FableWave3Gong {
    #[bhav(id = 4300, label = "Strike", locals = 0)]
    fn strike(&mut self, sim: &mut Sim) {
        raw {
            my.motive[1] := 2;
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }

    #[bhav(id = 4301, label = "Hum", locals = 0)]
    fn hum(&mut self) {
        raw {
            my.data[5] := 1;
            my.data[6] := 1;
            my.data[7] := 1;
            temp[1] := scope(30, 3);
            temp[2] := my.person[81];
            temp[4] := stack.person[81];
        }
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "(me: &",
                "temp[1] = me.person[temp[3]];",
                "temp[2] = me.fame;",
                "temp[4] = stack_obj.fame;",
            ],
        );
        lacks(&lifted, &["raw {", "person[81]"]);
    }
}

#[test]
fn a_stack_object_cursor_loop_names_its_binding_s_cells() {
    let source = r#"#[derive(Default)]
struct FableWave3Census {}

impl Object for FableWave3Census {
    const NAME: &str = "Fable Wave3 Census";
    const GUID: u32 = 0x7E00_016A;
}

impl FableWave3Census {
    #[bhav(id = 4300)]
    fn t(&mut self, sim: &mut Sim, lot: &Lot) {
        for p in lot.sims() {
            temp[0] += p.person[temp[3]];
            temp[1] += p.neighbor.age;
            temp[2] += p.fame;
        }
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &[
                "for p in lot.sims() {",
                "p.person[temp[3]]",
                "p.neighbor.age",
                "p.fame",
            ],
        );
        lacks(&lifted, &["raw {", "set_to_next"]);
    }
}

#[test]
fn an_inherit_tree_tests_its_runner_s_type_through_me_id() {
    let source = r#"#[derive(Default)]
struct FableWave3Kiosk {}

impl Object for FableWave3Kiosk {
    const NAME: &str = "Fable Wave3 Kiosk";
    const GUID: u32 = 0x7E00_016C;
}

impl FableWave3Kiosk {
    #[bhav(id = 4300, label = "Ask", locals = 0)]
    fn ask(&mut self) {
        raw {
            if call 4301(temps) {
                temp[0] := 1;
            }
        }
    }

    #[bhav(id = 4301, label = "Kind", locals = 0)]
    fn kind(&mut self) -> bool {
        raw {
            temp[1] := scope(30, 3);
            if test_object_type(0x7E00016C, my.data[11]) {
                return true;
            }
        }
        return false;
    }
}
"#;
    for lifted in lift_both(source) {
        has(
            &lifted,
            &["(me: &", "temp[1] = me.person[temp[3]];", "me.id.is_type("],
        );
        lacks(&lifted, &["raw {", "data[11].is_type"]);
    }
}
