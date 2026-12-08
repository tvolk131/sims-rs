//! Tier 3 review diagnostics and round 2 regressions.

use super::*;
use crate::common::{wrap_probe_with, wrap_tree, wrap_tree_with};

#[test]
fn tier3_sol_r1_diagnostics_p0_p1_p2() {
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "crate::objects::widget".to_owned(),
        r#"struct Widget {
    x: i16,
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            x: 0,
        }
    }
}

impl Object for Widget {
    const NAME: &str = "Widget";
    const GUID: u32 = 0x7F52_0040;
}

impl Widget {
    #[functional(prep)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        return 1;
    }
}
"#
        .to_owned(),
    );
    cfg.virtual_modules.insert(
        "crate::objects::cyc_a".to_owned(),
        r#"use crate::objects::cyc_b::CycB;

struct CycA {
    b: CycB,
}

impl Default for CycA {
    fn default() -> Self {
        Self {
            b: 0,
        }
    }
}

impl Object for CycA {
    const NAME: &str = "CycA";
    const GUID: u32 = 0x7F52_0041;
}
"#
        .to_owned(),
    );
    cfg.virtual_modules.insert(
        "crate::objects::cyc_b".to_owned(),
        r#"use crate::objects::cyc_a::CycA;

struct CycB {
    a: CycA,
}

impl Default for CycB {
    fn default() -> Self {
        Self {
            a: 0,
        }
    }
}

impl Object for CycB {
    const NAME: &str = "CycB";
    const GUID: u32 = 0x7F52_0042;
}
"#
        .to_owned(),
    );

    let cases: &[(&str, &str, &str)] = &[
        (
            "create_object_typed_from_record_rejected",
            wrap_tree_with(
                r#"use crate::objects::widget::Widget;
"#,
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim, lot: &mut Lot)"#,
                r#"
        let Some(w) = CreateObject::typed::<Widget>().flags(0x04).spawn() else {
            return false;
        };
        w.x = 1;
"#,
            ),
            "FROM_RECORD",
        ),
        (
            "untyped_run_functional_nominal_rejected",
            wrap_probe_with(
                r#"use crate::objects::widget::Widget;

"#,
                &["raw_id: ObjectId = 0"],
                "",
                r#"
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let Some(w) = self.raw_id.run_functional::<Widget>(prep) else {
            return false;
        };
        w.x = 1;
    }
"#,
            ),
            "cannot safely manufacture nominal type",
        ),
        (
            "match_dialog_raw_inform_flag_rejected",
            wrap_tree(
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim)"#,
                r#"
        match Dialog::yes_no("T", "M").flags(1).show() {
            Yes => {}
            No => {}
        }
"#,
            ),
            "inform bit",
        ),
        (
            "dialog_buttons_arity_mismatch_rejected",
            wrap_tree(
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim)"#,
                r#"Dialog::yes_no("T", "M").buttons(("A", "B", "C")).show();"#,
            ),
            "requires exactly 2",
        ),
        (
            "match_dialog_arm_after_wildcard_rejected",
            wrap_tree(
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim)"#,
                r#"
        match Dialog::yes_no("T", "M").show() {
            _ => {}
            Yes => {}
        }
"#,
            ),
            "unreachable arm after '_'",
        ),
        (
            "enum_match_non_exhaustive_rejected",
            wrap_probe_with(
                r#"enum NonZero {
    A = -1,
    B = 1
}

"#,
                &["e: NonZero = NonZero::A"],
                "",
                r#"
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        match self.e {
            NonZero::A => {}
        }
    }
"#,
            ),
            "non-exhaustive match on enum",
        ),
        (
            "duplicate_enum_discriminant_rejected",
            wrap_probe_with(
                r#"enum Dup {
    A = 1,
    B = 1
}

"#,
                &[],
                "",
                "",
            ),
            "duplicate discriminant value 1",
        ),
        (
            "duplicate_bitflag_bit_rejected",
            wrap_probe_with(
                r#"#[bitflags]
enum Dup {
    A = 16,
    B = 16
}

"#,
                &[],
                "",
                "",
            ),
            "duplicate bit index 16",
        ),
        (
            "reserved_builtin_height_rejected",
            wrap_probe_with(
                r#"#[bitflags]
enum Height {
    Custom = 1
}

"#,
                &[],
                "",
                "",
            ),
            "reserved built-in type name",
        ),
        (
            "enum_autoincrement_overflow_rejected",
            wrap_probe_with(
                r#"enum Over {
    Max = 32767,
    Boom
}

"#,
                &[],
                "",
                "",
            ),
            "overflows i16",
        ),
        (
            "mutual_object_import_cycle_rejected",
            wrap_probe_with(
                r#"use crate::objects::cyc_a::CycA;

"#,
                &["a: CycA = 0"],
                "",
                "",
            ),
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
    let guarded_counter_src = r#"struct GuardedCounter {
    occupied: bool,
    hits: i16,
}

impl Default for GuardedCounter {
    fn default() -> Self {
        Self {
            occupied: false,
            hits: 0,
        }
    }
}

impl Object for GuardedCounter {
    const NAME: &str = "Guarded Counter";
    const GUID: u32 = 0x7F53_0001;
}

impl GuardedCounter {
    #[functional(prep, score = 40, guard = Self::can_prep)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        self.hits += 1;
        return 55;
    }

    fn can_prep(&self, sim: &Sim) -> bool {
        !self.occupied
    }
}
"#;
    let foreign_src = r#"#[derive(Default)]
struct ForeignCounterR2 {}

impl Object for ForeignCounterR2 {
    const NAME: &str = "Foreign Counter R2";
    const GUID: u32 = 0x7F53_0002;
}

impl ForeignCounterR2 {
    #[functional(prep, score = 200)]
    fn prep(&mut self, sim: &mut Sim) -> i16 {
        return 999;
    }
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::guarded_counter".to_owned(),
        guarded_counter_src.to_owned(),
    );
    let caller_src = r#"use crate::objects::guarded_counter::GuardedCounter;

struct GuardedCaller {
    bonus: i16,
    missed: i16,
}

impl Default for GuardedCaller {
    fn default() -> Self {
        Self {
            bonus: 0,
            missed: 0,
        }
    }
}

impl Object for GuardedCaller {
    const NAME: &str = "Guarded Caller";
    const GUID: u32 = 0x7F53_0003;
}

impl GuardedCaller {
    #[interaction("Find Guarded")]
    fn find_guarded(&mut self, sim: &mut Sim, lot: &Lot) {
        let Some(c) = find_best_object::<GuardedCounter>(prep) else {
            self.missed += 1;
            return false;
        };
        let Some(b) = c.run_functional(prep) else {
            return false;
        };
        self.bonus = b;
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
    let rev_multi_src = r#"struct ReversedMulti {
    pinged: i16,
}

impl Default for ReversedMulti {
    fn default() -> Self {
        Self {
            pinged: 0,
        }
    }
}

impl Object for ReversedMulti {
    const NAME: &str = "Reversed Multi";
    const GUID: u32 = 0x7F53_0010;
    const MASTER_ID: u16 = 1;
    const TILES: &[Tile] = &[
        Tile {
            name: "Slave First",
            guid: 0x7F53_0011,
            objd_id: 129,
            offset: [1, 0]
        },
        Tile {
            name: "Origin Second",
            guid: 0x7F53_0012,
            objd_id: 130,
            offset: [0, 0]
        },
    ];
}
"#;
    cfg.virtual_modules.insert(
        "crate::objects::reversed_multi".to_owned(),
        rev_multi_src.to_owned(),
    );
    let pinger_src = wrap_tree_with(
        r#"use crate::objects::reversed_multi::ReversedMulti;

"#,
        r#"#[interaction("Ping")] fn ping(&mut self, sim: &mut Sim, lot: &mut Lot)"#,
        r#"
        for m in objects_of::<ReversedMulti>() {
            m.pinged += 1;
        }
"#,
    );
    // `objects_of::<ReversedMulti>()` walks the origin tile's GUID, not the first-listed slave's.
    let pinger = bhav_in(&cfg, pinger_src, 4098);
    let walk = pinger.instructions.iter().find(|n| n.opcode == 31);
    assert_eq!(
        walk.expect("set to next").operands[..4],
        0x7F53_0012u32.to_le_bytes()
    );

    // 3. P1-3: Side-effecting object data (`self.data[1]` facing) stages through scratch local!
    let facing_src = wrap_tree(
        r#"#[interaction("Set Facing")] fn set_facing(&mut self, sim: &mut Sim)"#,
        "self.data[1] = 2 + 2 - 3;",
    );
    assert_same_tree_in(
        &cfg,
        facing_src,
        &facing_src.replace(
            "self.data[1] = 2 + 2 - 3;",
            "let mut t: i16 = 2; t += 2; t -= 3; self.data[1] = t;",
        ),
        4098,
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
    let shadow_caller_src = wrap_probe_with(
        r#"use crate::shared::counter_util::count_all;

enum GuardedCounter {
    LocalOnly = 1
}

"#,
        &["total: i16 = 0"],
        "",
        r#"
    #[interaction("Count")]
    fn count(&mut self, sim: &mut Sim, lot: &Lot) {
        self.total = count_all();
    }
"#,
    );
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
            wrap_tree_with(
                r#"use crate::objects::guarded_counter::GuardedCounter;
"#,
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim, lot: &Lot)"#,
                r#"
        let Some(c) = find_best_object::<GuardedCounter>(prep) else {
            return false;
        };
        let Some(x: i16) = c.run_functional::<bool>(prep) else {
            return false;
        };
        let y = x;
"#,
            ),
            "run_functional::<bool> does not match",
        ),
        (
            "import_alias_reserved_builtin_rejected",
            wrap_probe_with(
                r#"use crate::shared::some_enum::SomeMode as Height;
"#,
                &[],
                "",
                "",
            ),
            "reserved built-in type name",
        ),
        (
            "object_named_self_rejected",
            r#"#[derive(Default)]
struct Self {}

impl Object for Self {
    const NAME: &str = "Self";
    const GUID: u32 = 0x7F53_0032;
}
"#,
            "reserved built-in type name",
        ),
        (
            "enum_named_object_rejected",
            wrap_probe_with(
                r#"enum Object {
    A = 0
}

"#,
                &[],
                "",
                "",
            ),
            "reserved built-in type name",
        ),
        (
            "dialog_text_entry_two_buttons_rejected",
            wrap_tree(
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim)"#,
                r#"Dialog::text_entry("T", "M").buttons(("Save", "Cancel")).show();"#,
            ),
            "'text_entry' dialog requires exactly 1",
        ),
        (
            "dialog_icon_two_buttons_rejected",
            wrap_tree(
                r#"#[interaction("Go")] fn go(&mut self, sim: &mut Sim)"#,
                r#"Dialog::icon("T", "M").buttons(("A", "B")).show();"#,
            ),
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
