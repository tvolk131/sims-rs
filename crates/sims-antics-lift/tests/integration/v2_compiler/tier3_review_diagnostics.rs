//! Tier 3 review diagnostics and round 2 regressions.

use super::*;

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
            r#"use crate::objects::widget::Widget;
#[derive(Default)]
struct T1 {}

impl Object for T1 {
    const NAME: &str = "T1";
    const GUID: u32 = 0x7F52_0050;
}

impl T1 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim, lot: &mut Lot) {
        let Some(w) = CreateObject::typed::<Widget>().flags(0x04).spawn() else {
            return false;
        };
        w.x = 1;
    }
}
"#,
            "FROM_RECORD",
        ),
        (
            "untyped_run_functional_nominal_rejected",
            r#"use crate::objects::widget::Widget;

struct T2 {
    raw_id: ObjectId,
}

impl Default for T2 {
    fn default() -> Self {
        Self {
            raw_id: 0,
        }
    }
}

impl Object for T2 {
    const NAME: &str = "T2";
    const GUID: u32 = 0x7F52_0051;
}

impl T2 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let Some(w) = self.raw_id.run_functional::<Widget>(prep) else {
            return false;
        };
        w.x = 1;
    }
}
"#,
            "cannot safely manufacture nominal type",
        ),
        (
            "match_dialog_raw_inform_flag_rejected",
            r#"#[derive(Default)]
struct T3 {}

impl Object for T3 {
    const NAME: &str = "T3";
    const GUID: u32 = 0x7F52_0052;
}

impl T3 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        match Dialog::yes_no("T", "M").flags(1).show() {
            Yes => {}
            No => {}
        }
    }
}
"#,
            "inform bit",
        ),
        (
            "dialog_buttons_arity_mismatch_rejected",
            r#"#[derive(Default)]
struct T4 {}

impl Object for T4 {
    const NAME: &str = "T4";
    const GUID: u32 = 0x7F52_0053;
}

impl T4 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        Dialog::yes_no("T", "M").buttons(("A", "B", "C")).show();
    }
}
"#,
            "requires exactly 2",
        ),
        (
            "match_dialog_arm_after_wildcard_rejected",
            r#"#[derive(Default)]
struct T5 {}

impl Object for T5 {
    const NAME: &str = "T5";
    const GUID: u32 = 0x7F52_0054;
}

impl T5 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        match Dialog::yes_no("T", "M").show() {
            _ => {}
            Yes => {}
        }
    }
}
"#,
            "unreachable arm after '_'",
        ),
        (
            "enum_state_missing_init_without_zero_rejected",
            r#"enum NonZero {
    A = -1,
    B = 1
}

#[derive(Default)]
struct T6 {
    e: NonZero,
}

impl Object for T6 {
    const NAME: &str = "T6";
    const GUID: u32 = 0x7F52_0055;
}
"#,
            "requires an explicit initializer",
        ),
        (
            "enum_match_non_exhaustive_rejected",
            r#"enum NonZero {
    A = -1,
    B = 1
}

struct T7 {
    e: NonZero,
}

impl Default for T7 {
    fn default() -> Self {
        Self {
            e: NonZero::A,
        }
    }
}

impl Object for T7 {
    const NAME: &str = "T7";
    const GUID: u32 = 0x7F52_0056;
}

impl T7 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        match self.e {
            NonZero::A => {}
        }
    }
}
"#,
            "non-exhaustive match on enum",
        ),
        (
            "duplicate_enum_discriminant_rejected",
            r#"enum Dup {
    A = 1,
    B = 1
}

#[derive(Default)]
struct T8 {}

impl Object for T8 {
    const NAME: &str = "T8";
    const GUID: u32 = 0x7F52_0057;
}
"#,
            "duplicate discriminant value 1",
        ),
        (
            "duplicate_bitflag_bit_rejected",
            r#"#[bitflags]
enum Dup {
    A = 16,
    B = 16
}

#[derive(Default)]
struct T9 {}

impl Object for T9 {
    const NAME: &str = "T9";
    const GUID: u32 = 0x7F52_0058;
}
"#,
            "duplicate bit index 16",
        ),
        (
            "reserved_builtin_height_rejected",
            r#"#[bitflags]
enum Height {
    Custom = 1
}

#[derive(Default)]
struct T10 {}

impl Object for T10 {
    const NAME: &str = "T10";
    const GUID: u32 = 0x7F52_0059;
}
"#,
            "reserved built-in type name",
        ),
        (
            "enum_autoincrement_overflow_rejected",
            r#"enum Over {
    Max = 32767,
    Boom
}

#[derive(Default)]
struct T11 {}

impl Object for T11 {
    const NAME: &str = "T11";
    const GUID: u32 = 0x7F52_005A;
}
"#,
            "overflows i16",
        ),
        (
            "mutual_object_import_cycle_rejected",
            r#"use crate::objects::cyc_a::CycA;

struct T12 {
    a: CycA,
}

impl Default for T12 {
    fn default() -> Self {
        Self {
            a: 0,
        }
    }
}

impl Object for T12 {
    const NAME: &str = "T12";
    const GUID: u32 = 0x7F52_005B;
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
    let pinger_src = r#"use crate::objects::reversed_multi::ReversedMulti;

#[derive(Default)]
struct OriginPinger {}

impl Object for OriginPinger {
    const NAME: &str = "Origin Pinger";
    const GUID: u32 = 0x7F53_0013;
}

impl OriginPinger {
    #[interaction("Ping")]
    fn ping(&mut self, sim: &mut Sim, lot: &mut Lot) {
        for m in objects_of::<ReversedMulti>() {
            m.pinged += 1;
        }
    }
}
"#;
    let pinger_exp =
        sims_antics::v2::expand_v2_source_to_objects("pinger.antics", pinger_src, &cfg).unwrap();
    assert!(
        pinger_exp[0].air_source().contains("0x7f530012"),
        "objects_of::<ReversedMulti>() must enumerate origin tile 0x7f530012, not first-listed slave:\n{}",
        pinger_exp[0].air_source()
    );

    // 3. P1-3: Side-effecting object data (`self.data[1]` facing) stages through scratch local!
    let facing_src = r#"#[derive(Default)]
struct SafeDataWrite {}

impl Object for SafeDataWrite {
    const NAME: &str = "Safe Data Write";
    const GUID: u32 = 0x7F53_0020;
}

impl SafeDataWrite {
    #[interaction("Set Facing")]
    fn set_facing(&mut self, sim: &mut Sim) {
        self.data[1] = 2 + 2 - 3;
    }
}
"#;
    let facing_exp =
        sims_antics::v2::expand_v2_source_to_objects("facing.antics", facing_src, &cfg).unwrap();
    assert!(
        !facing_exp[0].air_source().contains("stack.data[1] := 2;"),
        "self.data[1] compound arithmetic must stage in scratch local before writing facing:\n{}",
        facing_exp[0].air_source()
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
    let shadow_caller_src = r#"use crate::shared::counter_util::count_all;

enum GuardedCounter {
    LocalOnly = 1
}

struct ShadowCaller {
    total: i16,
}

impl Default for ShadowCaller {
    fn default() -> Self {
        Self {
            total: 0,
        }
    }
}

impl Object for ShadowCaller {
    const NAME: &str = "Shadow Caller";
    const GUID: u32 = 0x7F53_0021;
}

impl ShadowCaller {
    #[interaction("Count")]
    fn count(&mut self, sim: &mut Sim, lot: &Lot) {
        self.total = count_all();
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
            r#"use crate::objects::guarded_counter::GuardedCounter;
#[derive(Default)]
struct D1 {}

impl Object for D1 {
    const NAME: &str = "D1";
    const GUID: u32 = 0x7F53_0030;
}

impl D1 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim, lot: &Lot) {
        let Some(c) = find_best_object::<GuardedCounter>(prep) else {
            return false;
        };
        let Some(x: i16) = c.run_functional::<bool>(prep) else {
            return false;
        };
        let y = x;
    }
}
"#,
            "run_functional::<bool> does not match",
        ),
        (
            "import_alias_reserved_builtin_rejected",
            r#"use crate::shared::some_enum::SomeMode as Height;
#[derive(Default)]
struct D2 {}

impl Object for D2 {
    const NAME: &str = "D2";
    const GUID: u32 = 0x7F53_0031;
}
"#,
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
            r#"enum Object {
    A = 0
}

#[derive(Default)]
struct D3 {}

impl Object for D3 {
    const NAME: &str = "D3";
    const GUID: u32 = 0x7F53_0033;
}
"#,
            "reserved built-in type name",
        ),
        (
            "dialog_text_entry_two_buttons_rejected",
            r#"#[derive(Default)]
struct D4 {}

impl Object for D4 {
    const NAME: &str = "D4";
    const GUID: u32 = 0x7F53_0034;
}

impl D4 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        Dialog::text_entry("T", "M").buttons(("Save", "Cancel")).show();
    }
}
"#,
            "'text_entry' dialog requires exactly 1",
        ),
        (
            "dialog_icon_two_buttons_rejected",
            r#"#[derive(Default)]
struct D5 {}

impl Object for D5 {
    const NAME: &str = "D5";
    const GUID: u32 = 0x7F53_0035;
}

impl D5 {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        Dialog::icon("T", "M").buttons(("A", "B")).show();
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
