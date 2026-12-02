//! Tier 3 review diagnostics and round 2 regressions.

use super::*;

#[test]
fn tier3_sol_r1_diagnostics_p0_p1_p2() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::objects::widget".to_owned(),
        r#"
object "Widget" {
    guid: 0x7F52_0040;
    state x: i16 = 0;
    functional prep -> i16 { run(&mut self, sim) { return 1; } }
}
"#
        .to_owned(),
    );
    cfg.virtual_modules.insert(
        "crate::objects::cyc_a".to_owned(),
        r#"
use crate::objects::cyc_b::CycB;
object "CycA" { guid: 0x7F52_0041; state b: CycB = 0; }
"#
        .to_owned(),
    );
    cfg.virtual_modules.insert(
        "crate::objects::cyc_b".to_owned(),
        r#"
use crate::objects::cyc_a::CycA;
object "CycB" { guid: 0x7F52_0042; state a: CycA = 0; }
"#
        .to_owned(),
    );

    let cases: &[(&str, &str, &str)] = &[
        (
            "create_object_typed_from_record_rejected",
            r#"
use crate::objects::widget::Widget;
object "T1" {
    guid: 0x7F52_0050;
    interaction "Go" {
        run(&mut self, sim) {
            let Some(w) = CreateObject::typed::<Widget>().flags(0x04).spawn() else { return false; };
            w.x = 1;
        }
    }
}
"#,
            "FROM_RECORD",
        ),
        (
            "untyped_run_functional_nominal_rejected",
            r#"
use crate::objects::widget::Widget;
object "T2" {
    guid: 0x7F52_0051;
    state raw_id: ObjectId = 0;
    interaction "Go" {
        run(&mut self, sim) {
            let Some(w) = self.raw_id.run_functional::<Widget>(prep) else { return false; };
            w.x = 1;
        }
    }
}
"#,
            "cannot safely manufacture nominal type",
        ),
        (
            "match_dialog_raw_inform_flag_rejected",
            r#"
object "T3" {
    guid: 0x7F52_0052;
    interaction "Go" {
        run(&mut self, sim) {
            match Dialog::yes_no("T", "M").flags(1).show() {
                Yes => {}
                No => {}
            }
        }
    }
}
"#,
            "inform bit",
        ),
        (
            "dialog_buttons_arity_mismatch_rejected",
            r#"
object "T4" {
    guid: 0x7F52_0053;
    interaction "Go" {
        run(&mut self, sim) {
            Dialog::yes_no("T", "M").buttons(("A", "B", "C")).show();
        }
    }
}
"#,
            "requires exactly 2",
        ),
        (
            "match_dialog_arm_after_wildcard_rejected",
            r#"
object "T5" {
    guid: 0x7F52_0054;
    interaction "Go" {
        run(&mut self, sim) {
            match Dialog::yes_no("T", "M").show() {
                _ => {}
                Yes => {}
            }
        }
    }
}
"#,
            "unreachable arm after '_'",
        ),
        (
            "enum_state_missing_init_without_zero_rejected",
            r#"
object "T6" {
    guid: 0x7F52_0055;
    enum NonZero { A = -1, B = 1 }
    state e: NonZero;
}
"#,
            "requires an explicit initializer",
        ),
        (
            "enum_match_non_exhaustive_rejected",
            r#"
object "T7" {
    guid: 0x7F52_0056;
    enum NonZero { A = -1, B = 1 }
    state e: NonZero = NonZero::A;
    interaction "Go" {
        run(&mut self, sim) {
            match self.e {
                NonZero::A => {}
            }
        }
    }
}
"#,
            "non-exhaustive match on enum",
        ),
        (
            "duplicate_enum_discriminant_rejected",
            r#"
object "T8" {
    guid: 0x7F52_0057;
    enum Dup { A = 1, B = 1 }
}
"#,
            "duplicate discriminant value 1",
        ),
        (
            "duplicate_bitflag_bit_rejected",
            r#"
object "T9" {
    guid: 0x7F52_0058;
    bitflags Dup { A = 16, B = 16 }
}
"#,
            "duplicate bit index 16",
        ),
        (
            "reserved_builtin_height_rejected",
            r#"
object "T10" {
    guid: 0x7F52_0059;
    bitflags Height { Custom = 1 }
}
"#,
            "reserved built-in type name",
        ),
        (
            "enum_autoincrement_overflow_rejected",
            r#"
object "T11" {
    guid: 0x7F52_005A;
    enum Over { Max = 32767, Boom }
}
"#,
            "overflows i16",
        ),
        (
            "mutual_object_import_cycle_rejected",
            r#"
use crate::objects::cyc_a::CycA;
object "T12" {
    guid: 0x7F52_005B;
    state a: CycA = 0;
}
"#,
            "cyclic",
        ),
    ];

    for (name, src, expected_substr) in cases {
        let err = compile_v2_source(&format!("{name}.antics"), src, &cfg)
            .expect_err(&format!("expected compile error for {name}"));
        assert!(
            err.message
                .to_lowercase()
                .contains(&expected_substr.to_lowercase()),
            "case '{name}': expected error containing {expected_substr:?}, got: {}",
            err.message
        );
    }
}

#[test]
fn tier3_sol_r2_regressions() {
    let mut cfg = PackResolverConfig::default();

    // 1. P1-1: Guard-rejected (`occupied = true`) and zero-score `TypedCounter` MUST NOT be bound
    //    by `find_best_object::<TypedCounter>(prep)` fallback when a foreign higher-scoring counter wins!
    let guarded_counter_src = r#"
object "Guarded Counter" {
    guid: 0x7F53_0001;
    state occupied: bool = false;
    state hits: i16 = 0;

    functional prep -> i16 {
        score: 40,
        guard(&self, sim) => !self.occupied,
        run(&mut self, sim) {
            self.hits += 1;
            return 55;
        }
    }
}
"#;
    let foreign_src = r#"
object "Foreign Counter R2" {
    guid: 0x7F53_0002;
    functional prep -> i16 {
        score: 200,
        run(&mut self, sim) { return 999; }
    }
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::guarded_counter".to_owned(),
        guarded_counter_src.to_owned(),
    );
    let caller_src = r#"
use crate::objects::guarded_counter::GuardedCounter;

object "Guarded Caller" {
    guid: 0x7F53_0003;
    state bonus: i16 = 0;
    state missed: i16 = 0;

    interaction "Find Guarded" {
        run(&mut self, sim) {
            let Some(c) = find_best_object::<GuardedCounter>(prep) else {
                self.missed += 1;
                return false;
            };
            let Some(b) = c.run_functional(prep) else { return false; };
            self.bonus = b;
        }
    }
}
"#;
    let gc = compile_v2_source("guarded_counter.antics", guarded_counter_src, &cfg).unwrap();
    let fc = compile_v2_source("foreign_r2.antics", foreign_src, &cfg).unwrap();
    let caller = compile_v2_source("guarded_caller.antics", caller_src, &cfg).unwrap();

    let mut vm = V2VmFixture::from_objects(&[&gc, &fc, &caller], 100);
    let _foreign_id = vm.spawn(0x7F53_0002, 4, 4);
    let gc_id = vm.spawn(0x7F53_0001, 5, 4);
    let caller_id = vm.spawn(0x7F53_0003, 6, 4);

    // Mark GuardedCounter occupied: fallback MUST skip it and take `else`!
    vm.world.objects.get_mut(&gc_id).unwrap().attributes[0] = 1;
    vm.run_interaction(caller_id, "Find Guarded", None);
    assert_eq!(
        vm.obj_attr(caller_id, 1),
        1,
        "occupied GuardedCounter must be rejected by fallback"
    );
    assert_eq!(vm.obj_attr(gc_id, 1), 0);

    // Unoccupy it but set prep_score == 0: fallback MUST also skip zero-score candidates!
    vm.world.objects.get_mut(&gc_id).unwrap().attributes[0] = 0;
    vm.world.objects.get_mut(&gc_id).unwrap().data[31] = 0;
    vm.run_interaction(caller_id, "Find Guarded", None);
    assert_eq!(
        vm.obj_attr(caller_id, 1),
        2,
        "zero-score GuardedCounter must be rejected by fallback"
    );

    // Restore positive score -> now fallback cleanly binds GuardedCounter!
    vm.world.objects.get_mut(&gc_id).unwrap().data[31] = 40;
    vm.run_interaction(caller_id, "Find Guarded", None);
    assert_eq!(vm.obj_attr(caller_id, 0), 55);
    assert_eq!(vm.obj_attr(gc_id, 1), 1);

    // 2. P1-2: Multi-tile implicit lead selection picks (0, 0) origin tile even when listed second!
    let rev_multi_src = r#"
object "Reversed Multi" {
    guid: 0x7F53_0010;
    master_id: 1;
    tiles: [
        tile { name: "Slave First", guid: 0x7F53_0011, objd_id: 129, offset: [1, 0] },
        tile { name: "Origin Second", guid: 0x7F53_0012, objd_id: 130, offset: [0, 0] },
    ];
    state pinged: i16 = 0;
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::reversed_multi".to_owned(),
        rev_multi_src.to_owned(),
    );
    let pinger_src = r#"
use crate::objects::reversed_multi::ReversedMulti;

object "Origin Pinger" {
    guid: 0x7F53_0013;
    interaction "Ping" {
        run(&mut self, sim) {
            for m in objects_of::<ReversedMulti>() {
                m.pinged += 1;
            }
        }
    }
}
"#;
    let pinger_exp =
        sims_antics::v2::expand_v2_source_to_objects("pinger.antics", pinger_src, &cfg).unwrap();
    assert!(
        pinger_exp[0].air_source.contains("0x7f530012"),
        "objects_of::<ReversedMulti>() must enumerate origin tile 0x7f530012, not first-listed slave:\n{}",
        pinger_exp[0].air_source
    );

    // 3. P1-3: Side-effecting object data (`self.data[1]` facing) stages through scratch local!
    let facing_src = r#"
object "Safe Data Write" {
    guid: 0x7F53_0020;
    interaction "Set Facing" {
        run(&mut self, sim) {
            self.data[1] = 2 + 2 - 3;
        }
    }
}
"#;
    let facing_exp =
        sims_antics::v2::expand_v2_source_to_objects("facing.antics", facing_src, &cfg).unwrap();
    assert!(
        !facing_exp[0].air_source.contains("stack.data[1] := 2;"),
        "self.data[1] compound arithmetic must stage in scratch local before writing facing:\n{}",
        facing_exp[0].air_source
    );

    // 4. P2-2: Module helper using `objects_of::<GuardedCounter>()` ignores caller-local `enum GuardedCounter`!
    cfg.virtual_modules.insert(
        "crate::shared::counter_util".to_owned(),
        r#"
use crate::objects::guarded_counter::GuardedCounter;

pub fn count_all() -> i16 {
    let mut n: i16 = 0;
    for c in objects_of::<GuardedCounter>() {
        n += 1;
    }
    return n;
}
"#
        .to_owned(),
    );
    let shadow_caller_src = r#"
use crate::shared::counter_util::count_all;

object "Shadow Caller" {
    guid: 0x7F53_0021;
    enum GuardedCounter { LocalOnly = 1 }
    state total: i16 = 0;
    interaction "Count" {
        run(&mut self, sim) {
            self.total = count_all();
        }
    }
}
"#;
    compile_v2_source("shadow_caller.antics", shadow_caller_src, &cfg)
        .expect("module helper objects_of::<T> must ignore caller-local enum with same name");

    // 5. P2-1, P2-3, P2-4 diagnostics:
    cfg.virtual_modules.insert(
        "crate::shared::some_enum".to_owned(),
        "pub enum SomeMode { A = 0 }\n".to_owned(),
    );
    let diag_cases: &[(&str, &str, &str)] = &[
        (
            "run_functional_generic_checked_before_annotation",
            r#"
use crate::objects::guarded_counter::GuardedCounter;
object "D1" {
    guid: 0x7F53_0030;
    interaction "Go" {
        run(&mut self, sim) {
            let Some(c) = find_best_object::<GuardedCounter>(prep) else { return false; };
            let Some(x: i16) = c.run_functional::<bool>(prep) else { return false; };
            let y = x;
        }
    }
}
"#,
            "run_functional::<bool> does not match",
        ),
        (
            "import_alias_reserved_builtin_rejected",
            r#"
use crate::shared::some_enum::SomeMode as Height;
object "D2" { guid: 0x7F53_0031; }
"#,
            "reserved built-in type name",
        ),
        (
            "object_named_self_rejected",
            r#"
object "Self" { guid: 0x7F53_0032; }
"#,
            "reserved built-in type name",
        ),
        (
            "enum_named_object_rejected",
            r#"
object "D3" {
    guid: 0x7F53_0033;
    enum Object { A = 0 }
}
"#,
            "reserved built-in type name",
        ),
        (
            "dialog_text_entry_two_buttons_rejected",
            r#"
object "D4" {
    guid: 0x7F53_0034;
    interaction "Go" {
        run(&mut self, sim) {
            Dialog::text_entry("T", "M").buttons(("Save", "Cancel")).show();
        }
    }
}
"#,
            "'text_entry' dialog requires exactly 1",
        ),
        (
            "dialog_icon_two_buttons_rejected",
            r#"
object "D5" {
    guid: 0x7F53_0035;
    interaction "Go" {
        run(&mut self, sim) {
            Dialog::icon("T", "M").buttons(("A", "B")).show();
        }
    }
}
"#,
            "'icon' dialog requires exactly 1",
        ),
    ];
    for (name, src, expected) in diag_cases {
        let err = compile_v2_source(&format!("{name}.antics"), src, &cfg)
            .expect_err(&format!("expected compile error for {name}"));
        assert!(
            err.message.contains(expected),
            "case '{name}': expected {expected:?}, got: {}",
            err.message
        );
    }
}
