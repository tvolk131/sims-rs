//! `.antics` v3.2 Wave 6E-1: inline `#[test] fn`s, the test build
//! (`compile_v2_source_with_tests`), and `assert_eq!` / `assert_ne!`. All sources are
//! synthetic.

use crate::v2_helpers::{SOURCE_NAME, air, compile_bytes, expect_err, tree_lines, try_compile};
use sims_antics::v2::fmt::format_v2_source;
use sims_antics::v2::{
    CompiledTest, PackResolverConfig, TestExit, compile_v2_source, compile_v2_source_with_tests,
};
use sims_formats::iff::Iff;

/// An object `Counter` with a `Mutex<()>` field, the state `n`, the trees `bump` (4400) and
/// `twice` (4401), the inline helper `reset_n`, an unpinned tree `spare`, then `members` in
/// its `impl` and `top` at the top level.
fn obj(members: &str, top: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Counter {{
    occupied: Mutex<()>,
    n: i16,
}}

impl Object for Counter {{
    const NAME: &str = "Counter";
    const GUID: u32 = 0x7E00_6E10;
}}

impl Counter {{
    #[bhav(id = 4400)]
    fn bump(&mut self, sim: &mut Sim) -> bool {{
        let Some(_g) = self.occupied.try_lock() else {{
            return false;
        }};
        self.n += 1;
        true
    }}

    #[bhav(id = 4401)]
    #[ret(temp = 0)]
    fn twice(&mut self, by: i16) -> i16 {{
        by * 2
    }}

    fn reset_n(&mut self) {{
        self.n = 0;
    }}

    #[bhav]
    fn spare(&mut self) {{
        self.n = 3;
    }}
{members}
}}
{top}"#
    )
}

/// Tests of every form: `self`, `sim`, `-> bool`, `#[should_panic]`, `on_drop`, private
/// helpers, std helpers and `Mutex::try_lock`.
const TESTS: &str = r#"
    #[test]
    fn bump_counts_once(&mut self, sim: &mut Sim) {
        self.reset_n();
        assert!(self.bump(sim));
        assert_eq!(self.n, 1);
        assert!(!self.occupied.is_locked());
    }

    #[test]
    fn bump_on_a_held_mutex_fails(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        !self.bump(sim)
    }

    #[test]
    #[should_panic]
    fn wrong_double_panics(&mut self) {
        assert_eq!(self.twice(2), 5);
    }

    #[test]
    fn on_drop_runs(&mut self) {
        self.reset_n();
        let c = on_drop(|| {
            self.n = 7;
        });
        assert_ne!(self.n, 7);
        drop(c);
        assert_eq!(self.n, 7);
    }
"#;

const TOP_TESTS: &str = r#"
#[test]
fn arithmetic_holds() {
    assert_eq!(2 + 2, 4);
}
"#;

fn with_tests() -> String {
    obj(TESTS, TOP_TESTS)
}

fn without_tests() -> String {
    obj("", "")
}

#[track_caller]
fn test_build(src: &str) -> sims_antics::v2::CompiledTestObject {
    match compile_v2_source_with_tests(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(t) => t,
        Err(e) => panic!("test build must compile: {e}\n{src}"),
    }
}

#[track_caller]
fn test_build_err(src: &str, needle: &str) {
    let err = compile_v2_source_with_tests(SOURCE_NAME, src, &PackResolverConfig::default())
        .expect_err(&format!("test build must fail:\n{src}"));
    assert!(
        err.message.contains(needle),
        "expected '{needle}' in: {err}"
    );
}

/// `(tag, id, flags, label, data)` of one chunk.
type Chunk = ([u8; 4], u16, u16, String, Vec<u8>);

/// Every chunk but `rsmp`.
fn chunks(bytes: &[u8]) -> Vec<Chunk> {
    let iff = Iff::parse(bytes.to_vec()).expect("parse IFF");
    iff.chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| (c.tag, c.id, c.flags, c.label.clone(), iff.data(c).to_vec()))
        .collect()
}

// ---- production builds leave tests out -------------------------------------------------

#[test]
fn production_build_is_byte_identical_without_tests() {
    assert_eq!(
        compile_bytes(&with_tests()),
        compile_bytes(&without_tests())
    );
    // Only top-level tests, only impl tests, a test before every member.
    assert_eq!(
        compile_bytes(&obj("", TOP_TESTS)),
        compile_bytes(&without_tests())
    );
    assert_eq!(
        compile_bytes(&obj(TESTS, "")),
        compile_bytes(&without_tests())
    );
}

#[test]
fn a_test_first_in_the_impl_moves_no_tree() {
    let first = without_tests().replace(
        "impl Counter {\n",
        "impl Counter {\n    #[test]\n    fn first(&mut self) {\n        self.spare();\n    }\n",
    );
    assert_ne!(first, without_tests());
    assert_eq!(compile_bytes(&first), compile_bytes(&without_tests()));
}

#[test]
fn production_build_does_not_check_test_bodies() {
    // A name no scope has: the production build only parses a test (as `#[cfg(test)]`).
    let src = obj(
        "    #[test]\n    fn t(&mut self) {\n        assert_eq!(self.nope, 1);\n    }\n",
        "",
    );
    assert_eq!(compile_bytes(&src), compile_bytes(&without_tests()));
    let err = compile_v2_source_with_tests(SOURCE_NAME, &src, &PackResolverConfig::default())
        .expect_err("the test build checks the body");
    assert!(err.message.contains("nope"), "{err}");
}

#[test]
fn production_build_still_parses_test_bodies() {
    let src = obj(
        "    #[test]\n    fn t(&mut self) {\n        let = 1;\n    }\n",
        "",
    );
    assert!(try_compile(&src).is_err());
}

#[test]
fn helper_called_only_from_tests_stays_in_production() {
    // `spare` (an unpinned tree) and `reset_n` (inlined) are called only by tests.
    let production = compile_v2_source(SOURCE_NAME, &with_tests(), &PackResolverConfig::default())
        .expect("compile");
    let ids: Vec<u16> = production.behaviors.keys().copied().collect();
    let plain = compile_v2_source(
        SOURCE_NAME,
        &without_tests(),
        &PackResolverConfig::default(),
    )
    .expect("compile");
    assert_eq!(ids, plain.behaviors.keys().copied().collect::<Vec<_>>());
}

// ---- the test build -----------------------------------------------------------------------

#[test]
fn test_build_adds_trees_above_every_real_tree() {
    let production = compile_v2_source(SOURCE_NAME, &with_tests(), &PackResolverConfig::default())
        .expect("compile");
    let max = production
        .behaviors
        .keys()
        .copied()
        .filter(|id| (4096..=8191).contains(id))
        .max()
        .expect("private trees");
    let built = test_build(&with_tests());
    let want = [
        ("bump_counts_once", false, false, true),
        ("bump_on_a_held_mutex_fails", false, true, true),
        ("wrong_double_panics", true, false, false),
        ("on_drop_runs", false, false, false),
        ("arithmetic_holds", false, false, false),
    ];
    assert_eq!(built.tests.len(), want.len());
    for (k, (t, (name, should_panic, returns_bool, needs_sim))) in
        built.tests.iter().zip(want).enumerate()
    {
        assert_eq!(
            t,
            &CompiledTest {
                name: name.to_owned(),
                bhav_id: max + 1 + u16::try_from(k).expect("small"),
                should_panic,
                returns_bool,
                needs_sim,
            }
        );
        let tree = &built.object.behaviors[&t.bhav_id];
        assert_eq!(tree.id, t.bhav_id);
    }
    // Every production chunk, byte for byte; only the test trees added.
    let prod = chunks(&production.iff_bytes);
    let test = chunks(&built.object.iff_bytes);
    for c in &prod {
        assert!(test.contains(c), "chunk {:?} #{} changed", c.0, c.1);
    }
    let added: Vec<u16> = test
        .iter()
        .filter(|c| !prod.contains(c))
        .map(|c| {
            assert_eq!(&c.0, b"BHAV");
            c.1
        })
        .collect();
    let ids: Vec<u16> = built.tests.iter().map(|t| t.bhav_id).collect();
    assert_eq!(added, ids);
}

#[test]
fn test_build_without_tests_is_the_production_build() {
    let built = test_build(&without_tests());
    assert!(built.tests.is_empty());
    assert_eq!(built.object.iff_bytes, compile_bytes(&without_tests()));
}

#[test]
fn test_ids_start_at_4096_without_private_trees() {
    let src = r#"#[derive(Default)]
struct Bare {}

impl Object for Bare {
    const NAME: &str = "Bare";
    const GUID: u32 = 0x7E00_6E11;
}

impl Bare {
    #[test]
    fn t(&self) {
        assert!(true);
    }
}
"#;
    let built = test_build(src);
    let production =
        compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default()).expect("compile");
    let next = production
        .behaviors
        .keys()
        .copied()
        .filter(|id| (4096..=8191).contains(id))
        .max()
        .map_or(4096, |id| id + 1);
    assert_eq!(built.tests[0].bhav_id, next);
}

#[test]
fn test_ids_run_out_at_8191() {
    let src = obj("", "").replace("#[bhav(id = 4401)]", "#[bhav(id = 8191)]");
    test_build_err(
        &obj(
            "    #[test]\n    fn t(&self) {\n        assert!(true);\n    }\n",
            "",
        )
        .replace("#[bhav(id = 4401)]", "#[bhav(id = 8191)]"),
        "no private BHAV ID is left for test 't'",
    );
    // The production build is unaffected.
    assert!(try_compile(&src).is_ok());
    let last = obj(
        "    #[test]\n    fn t(&self) {\n        assert!(true);\n    }\n",
        "",
    )
    .replace("#[bhav(id = 4401)]", "#[bhav(id = 8190)]");
    assert_eq!(test_build(&last).tests[0].bhav_id, 8191);
}

#[test]
fn passes_reads_the_exit() {
    let t = |should_panic, returns_bool| CompiledTest {
        name: "t".to_owned(),
        bhav_id: 4096,
        should_panic,
        returns_bool,
        needs_sim: false,
    };
    assert!(t(false, false).passes(TestExit::True));
    assert!(!t(false, false).passes(TestExit::False));
    assert!(!t(false, false).passes(TestExit::Error));
    assert!(t(false, true).passes(TestExit::True));
    assert!(!t(false, true).passes(TestExit::False));
    assert!(t(true, false).passes(TestExit::Error));
    assert!(!t(true, false).passes(TestExit::True));
    assert!(!t(true, false).passes(TestExit::False));
}

#[test]
fn a_test_sees_every_kind_of_member() {
    // A `#[bhav]` interaction tree, a private method, `!`.
    let src = r#"#[derive(Default)]
struct Lamp {
    on: bool,
}

impl Object for Lamp {
    const NAME: &str = "Lamp";
    const GUID: u32 = 0x7E00_6E12;
}

impl Lamp {
    #[bhav]
    #[interaction("Switch")]
    fn switch(&mut self, sim: &mut Sim) {
        self.on = !self.on;
    }

    fn lit(&self) -> bool {
        self.on
    }

    #[test]
    fn switching_twice_restores(&mut self, sim: &mut Sim) {
        let was = self.lit();
        self.switch(sim);
        assert_ne!(self.lit(), was);
        self.switch(sim);
        assert_eq!(self.lit(), was);
    }
}
"#;
    let built = test_build(src);
    assert_eq!(built.tests.len(), 1);
    assert!(built.tests[0].needs_sim);
}

// ---- diagnostics --------------------------------------------------------------------------

#[track_caller]
fn member_err(member: &str, needle: &str) {
    expect_err(&obj(member, ""), needle);
}

#[test]
fn test_refuses_tree_kind_attributes() {
    for attr in [
        "#[bhav]",
        "#[bhav(id = 4500)]",
        "#[interaction(\"Go\")]",
        "#[functional(prep)]",
        "#[callback(0)]",
    ] {
        member_err(
            &format!("    #[test]\n    {attr}\n    fn t(&mut self) {{}}\n"),
            "is not allowed on a '#[test] fn'",
        );
    }
}

#[test]
fn should_panic_needs_test() {
    member_err(
        "    #[should_panic]\n    fn t(&mut self) {}\n",
        "'#[should_panic]' marks a test",
    );
    expect_err(
        &obj("", "#[should_panic]\nfn t() {}\n"),
        "'#[should_panic]' marks a test",
    );
    member_err(
        "    #[test]\n    #[should_panic(expected = \"x\")]\n    fn t(&mut self) {}\n",
        "takes no arguments",
    );
}

#[test]
fn test_signature_errors() {
    member_err(
        "    #[test]\n    fn t(&mut self, n: i16) {}\n",
        "takes no value parameters",
    );
    member_err(
        "    #[test]\n    fn t(n: i16) {}\n",
        "takes no value parameters",
    );
    member_err(
        "    #[test]\n    fn t(me: &mut Actor) {}\n",
        "cannot take 'me: &",
    );
    expect_err(
        &obj("", "#[test]\nfn t(sim: &mut Sim) {}\n"),
        "takes '&self' or '&mut self' first",
    );
    member_err(
        "    #[test]\n    fn t(&mut self) -> i16 {\n        1\n    }\n",
        "returns nothing or 'bool'",
    );
    member_err(
        "    #[test]\n    #[should_panic]\n    fn t(&mut self) -> bool {\n        true\n    }\n",
        "drop '-> bool'",
    );
    member_err("    #[test]\n    pub fn t(&mut self) {}\n", "is not 'pub'");
    member_err(
        "    #[test]\n    fn t {}\n",
        "expected '(' after '#[test] fn t'",
    );
}

#[test]
fn test_placement_errors() {
    let in_object_impl = without_tests().replace(
        "    const NAME: &str = \"Counter\";\n",
        "    const NAME: &str = \"Counter\";\n    #[test]\n    fn t(&self) {}\n",
    );
    expect_err(&in_object_impl, "inherent 'impl Name' block");
    let in_trait = format!(
        "{}\ntrait Poke: Object {{\n    #[test]\n    fn t(&self) {{}}\n}}\n",
        without_tests()
    );
    expect_err(&in_trait, "inherent 'impl Name' block");
}

#[test]
fn test_name_errors() {
    member_err(
        "    #[test]\n    fn t(&self) {}\n\n    #[test]\n    fn t(&mut self) {}\n",
        "duplicate test 't'",
    );
    expect_err(
        &obj("    #[test]\n    fn t(&self) {}\n", "#[test]\nfn t() {}\n"),
        "duplicate test 't'",
    );
    // Tests live in their own namespace: a test may share a method's name.
    for name in ["bump", "reset_n", "spare"] {
        let src = obj(&format!("    #[test]\n    fn {name}(&self) {{}}\n"), "");
        let built = test_build(&src);
        assert_eq!(built.tests.len(), 1, "{name}");
        let tree = &built.object.behaviors[&built.tests[0].bhav_id];
        assert_eq!(tree.label, format!("#[test] {name}"));
        assert_eq!(built.tests[0].name, name);
        let production = chunks(&compile_bytes(&src));
        let test = chunks(&built.object.iff_bytes);
        assert!(production.iter().all(|c| test.contains(c)), "{name}");
    }
}

#[test]
fn top_level_test_needs_one_object() {
    let two = format!(
        "{}\n#[derive(Default)]\nstruct Other {{}}\n\nimpl Object for Other {{\n    const NAME: &str = \"Other\";\n    const GUID: u32 = 0x7E00_6E13;\n}}\n\n#[test]\nfn t() {{}}\n",
        without_tests()
    );
    // A test build is of one object; a production build of the file still works.
    test_build_err(&two, "expects exactly 1");
    assert_eq!(
        crate::v2_helpers::compile_each(&two),
        crate::v2_helpers::compile_each(&two.replace("#[test]\nfn t() {}\n", ""))
    );
}

// ---- assert_eq! / assert_ne! -------------------------------------------------------------

/// The `.air` lines of tree `t` (4500) of `Counter` running `body`.
fn t_lines(body: &str) -> Vec<String> {
    let src = obj(
        &format!("    #[bhav(id = 4500)]\n    fn t(&mut self) {{\n{body}\n    }}\n"),
        "",
    );
    tree_lines(&air(&src), "t")
}

#[test]
fn assert_eq_is_assert_of_eq() {
    assert_eq!(
        t_lines("assert_eq!(self.n, 1);"),
        t_lines("assert!(self.n == 1);")
    );
    assert_eq!(
        t_lines("assert_ne!(self.n, 1);"),
        t_lines("assert!(self.n != 1);")
    );
    // A trailing comma.
    assert_eq!(
        t_lines("assert_eq!(self.n, 1,);"),
        t_lines("assert!(self.n == 1);")
    );
}

#[test]
fn assert_eq_calls_each_side_once() {
    let lines = t_lines("assert_eq!(self.twice(self.n), self.twice(2));");
    assert_eq!(
        lines,
        t_lines("assert!(self.twice(self.n) == self.twice(2));")
    );
    let calls = lines.iter().filter(|l| l.contains("4401")).count();
    assert_eq!(calls, 2, "{}", lines.join("\n"));
}

#[test]
fn assert_cmp_errors() {
    for (body, needle) in [
        ("assert_eq!(self.n);", "assert_eq!(left, right)"),
        ("assert_ne!();", "assert_ne!(left, right)"),
        ("assert_eq!(self.n, 1, \"msg\");", "takes no message"),
        ("let x = assert_eq!(self.n, 1);", "is not a value"),
    ] {
        let src = obj(
            &format!(
                "    #[bhav(id = 4500)]\n    fn t(&mut self, sim: &mut Sim) {{\n{body}\n    }}\n"
            ),
            "",
        );
        expect_err(&src, needle);
    }
}

// ---- fmt ----------------------------------------------------------------------------------

#[test]
fn fmt_is_canonical_and_idempotent() {
    let src = with_tests();
    let once = format_v2_source(&src).expect("fmt");
    assert_eq!(format_v2_source(&once).expect("fmt"), once);
    let messy = src
        .replace("assert_eq!(self.n, 1);", "assert_eq!( self.n ,1 ) ;")
        .replace(
            "fn wrong_double_panics(&mut self)",
            "fn  wrong_double_panics( &mut self )",
        );
    assert_ne!(messy, src);
    assert_eq!(format_v2_source(&messy).expect("fmt"), once);
    assert!(once.contains("        assert_eq!(self.n, 1);\n"), "{once}");
    assert!(
        once.contains("    #[test]\n    #[should_panic]\n    fn wrong_double_panics"),
        "{once}"
    );
}

// ---- review regressions -------------------------------------------------------------------

/// A bare object `Bare` with `members` in its `impl`.
fn bare(members: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Bare {{
    n: i16,
}}

impl Object for Bare {{
    const NAME: &str = "Bare";
    const GUID: u32 = 0x7E00_6E14;
}}

impl Bare {{
{members}
}}
"#
    )
}

#[test]
fn test_ids_skip_ids_production_calls() {
    // 4401 is no tree of production, but a raw call names it: a test there would catch
    // the call.
    let src = bare(
        "    #[bhav(id = 4400)]
    fn act(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {
        raw {
            call 4401;
        }
    }

    #[test]
    fn t(&self) {}
",
    );
    let built = test_build(&src);
    assert_eq!(built.tests[0].bhav_id, 4402);
}

#[test]
fn test_ids_skip_claimed_ids() {
    // `guard_id = 4099` claims 4099 even when no guard tree is emitted.
    let src = bare(
        "    #[interaction(\"Act\", guard_id = 4099)]
    fn act(&mut self, sim: &mut Sim) {}

    #[test]
    fn t(&self) {}
",
    );
    let built = test_build(&src);
    assert!(built.tests[0].bhav_id > 4099, "{:?}", built.tests);
    assert!(
        !compile_v2_source(SOURCE_NAME, &src, &PackResolverConfig::default())
            .expect("compile")
            .behaviors
            .contains_key(&built.tests[0].bhav_id)
    );
}

#[test]
fn incremental_trials_of_test_edits_fall_back() {
    use sims_antics::v2::lower::{IncrementalOutcome, IncrementalV2Base};
    let text = format!(
        "#[test]\nfn before() {{}}\n\n{}",
        bare("    #[test]\n    fn inside(&self) {}\n")
    );
    let built = IncrementalV2Base::build_with_compile(SOURCE_NAME, &text).expect("base");
    let base = built.base.expect("an incremental base");
    // Renaming `before` to `inside` makes a duplicate test, which only a full build sees.
    let trial = text.replace("fn before()", "fn inside()");
    for bytes_only in [true, false] {
        assert!(
            matches!(
                base.try_compile(&trial, bytes_only),
                IncrementalOutcome::Fallback
            ),
            "a trial holding a test must fall back"
        );
    }
    test_build_err(&trial, "duplicate test 'inside'");
}

#[test]
fn a_receiverless_test_runs_as_the_object() {
    let helper = "    #[bhav]\n    fn update_n(&mut self) {\n        self.n = 1;\n    }\n\n    fn double(n: i16) -> i16 {\n        n * 2\n    }\n\n";
    let built = test_build(&bare(&format!(
        "{helper}    #[test]\n    fn t() {{\n        assert_eq!(double(2), 4);\n    }}\n"
    )));
    assert!(!built.tests[0].needs_sim);
    // A method is called through `self`; the refusal says so, and never claims the test
    // takes a `me`.
    let call = format!("{helper}    #[test]\n    fn t() {{\n        update_n();\n    }}\n");
    test_build_err(&bare(&call), "call it as 'self.update_n(...)'");
}

#[test]
fn a_sim_parameter_takes_no_stack_obj() {
    member_err(
        "    #[test]\n    fn t(&mut self, #[stack_obj] sim: &mut Sim) {}\n",
        "takes no '#[stack_obj]'",
    );
    member_err(
        "    #[bhav]\n    fn t(&mut self, #[stack_obj] sim: &mut Sim) {}\n",
        "takes no '#[stack_obj]'",
    );
}

#[test]
fn tests_share_names_with_every_kind_of_member() {
    let cases = [
        bare(
            "    #[functional(prep)]
    fn prepare(&mut self, sim: &mut Sim) {
        self.n = 1;
    }

    #[test]
    fn prepare(&self) {}
",
        ),
        bare(
            "    fn can_act(&self, sim: &Sim) -> bool {
        true
    }

    #[interaction(\"Act\", guard = Self::can_act)]
    fn act(&mut self, sim: &mut Sim) {
        self.n = 1;
    }

    #[test]
    fn can_act(&self) {}
",
        ),
        format!(
            "{}\ntrait T: Object {{\n    #[bhav(id = 4400)]\n    fn inherited(&mut self) {{\n        self.n = 1;\n    }}\n}}\n\nimpl T for Bare {{}}\n",
            bare("    #[test]\n    fn inherited(&self) {}\n")
        ),
        format!(
            "fn helper() {{}}\n\n{}",
            bare("    #[test]\n    fn helper(&self) {}\n")
        ),
    ];
    for src in cases {
        let built = test_build(&src);
        assert_eq!(built.tests.len(), 1, "{src}");
    }
}

#[test]
fn a_test_cannot_add_resources() {
    test_build_err(
        &bare(
            "    #[test]\n    fn t(&mut self, sim: &mut Sim) {\n        Dialog::new().message(\"hello\").show();\n    }\n",
        ),
        "tests may add only trees",
    );
}
