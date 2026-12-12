//! `.antics` v3.4 Wave 11A-2:
//! - In an object's own tree `me` names its runner's person words (`me.visitor_kind`,
//!   `me.gender_kind`, `me.effect_flags`, ..): the bytes of `me.person[N]`, and refused alike
//!   in a tree a lifecycle hook calls. A hook's own `me` has no person names.
//! - The ID word (`data[11]`) stays read-only: the port's VM refuses a store that changes it.
//! - `#[bhav(packed)]` moves no local live across a yield into `local[0]` in a frame with no
//!   parameters, which Create New Object Instance may write when the tree is an object's `Main`.
//!
//! All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, try_compile};

/// An object with states `n` and `m`, lifecycle `hooks`, and `members`.
fn obj(hooks: &str, members: &str) -> String {
    format!(
        r#"use std::flags::*;

#[derive(Default)]
struct Abacus {{
    n: i16,
    m: i16,
}}

impl Object for Abacus {{
    const NAME: &str = "Abacus";
    const GUID: u32 = 0x7F40_1A02;

    {hooks}
}}

impl Abacus {{
    {members}
}}
"#
    )
}

/// An object tree `t` (4700) with no Sim binding, running `body`.
fn own_tree(body: &str) -> String {
    obj(
        "",
        &format!(
            "#[bhav(id = 4700)]
    fn t(&mut self, #[stack_obj] obj: Object) {{
        {body}
    }}"
        ),
    )
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    assert!(
        compile_named("a.antics", a).iff_bytes == compile_named("b.antics", b).iff_bytes,
        "{case}: the two spellings differ\n--- a ---\n{}\n--- b ---\n{}",
        air(a),
        air(b)
    );
}

// ---- `me`'s person words in an object's own tree ---------------------------------------------

#[test]
fn me_s_person_words_build_the_numbered_cells() {
    for (named, numbered) in [
        ("self.n = me.visitor_kind;", "self.n = me.person[32];"),
        (
            "if me.pets_outside > 0 { self.m = 1; }",
            "if me.person[34] > 0 { self.m = 1; }",
        ),
        ("me.effect_flags = 2;", "unsafe { me.person[74] = 2; }"),
        (
            "if me.gender_kind == PersonKind::Female { self.n = 1; }",
            "if me.person[65] == 1 { self.n = 1; }",
        ),
        ("me.job_type += self.m;", "me.person[56] += self.m;"),
    ] {
        same(named, &own_tree(named), &own_tree(numbered));
    }
}

#[test]
fn a_comparison_against_me_s_word_reads_it_in_place() {
    // A person word of `me` is a cell the comparison reads where it is, as `me.person[N]` is:
    // the handle's side is not first copied into a local.
    let named = "if obj.person[56] == me.job_type { self.n = 1; }";
    same(
        named,
        &own_tree(named),
        &own_tree("if obj.person[56] == me.person[56] { self.n = 1; }"),
    );
    let air = air(&own_tree(named));
    assert!(!air.contains("local["), "{air}");
}

#[test]
fn a_strict_word_keeps_its_type() {
    // `gender_kind` is a `PersonKind`: bit edits stay refused on it, as on any receiver.
    expect_err(
        &own_tree("me.gender_kind.set_bit(1);"),
        "compound assignment is not allowed on 'PersonKind' target",
    );
}

#[test]
fn a_hook_s_own_me_has_no_person_names() {
    // A lifecycle hook runs on the object itself, which is no person.
    expect_err(
        &obj("fn init(&mut self) { self.n = me.visitor_kind; }", ""),
        "unknown field 'me.visitor_kind'",
    );
}

#[test]
fn a_hook_reaching_me_s_named_person_word_is_refused() {
    let needle = "runs on the object, which is no person";
    for cell in [
        "self.n = me.visitor_kind;",
        "unsafe { self.n = me.person[32]; }",
    ] {
        expect_err(
            &obj(
                "fn init(&mut self) { self.t(); }",
                &format!(
                    "#[bhav(id = 4701)]
    fn t(&mut self) {{ {cell} }}"
                ),
            ),
            needle,
        );
    }
}

// ---- the ID word stays read-only -----------------------------------------------------------

#[test]
fn the_id_word_stays_read_only() {
    // `self.id` reads object data word 11; a store into it is refused (the port's VM refuses a
    // store that changes the word, as for `container`), and `unsafe { self.data[11] = .. }`
    // stays the spelling of the original's raw store.
    assert!(try_compile(&own_tree("self.n = self.id;")).is_ok());
    for store in ["self.id = 3;", "self.id += 1;", "self.id = obj.data[11];"] {
        assert!(
            try_compile(&own_tree(store)).is_err(),
            "{store} must stay refused"
        );
    }
    assert!(try_compile(&own_tree("unsafe { self.data[11] = obj.data[11]; }")).is_ok());
}

// ---- `#[bhav(packed)]` keeps `local[0]` with no parameters --------------------------------

/// A packed tree 4702 whose first local's live range ends before a second local is set, then
/// held across `step` (a call to a tree that sleeps, so it may yield), with `params` as its
/// parameters.
fn packed(params: &str, step: &str) -> String {
    obj(
        "",
        &format!(
            "#[bhav(id = 4702, packed)]
    fn p(&mut self{params}) -> bool {{
        let first = self.n + 1;
        self.m = first;
        let held = self.n + 2;
        {step}
        self.m = held;
        true
    }}

    #[bhav(id = 4703)]
    fn wait(&mut self) {{
        sleep(1);
    }}"
        ),
    )
}

/// Tree 4702 of `src`.
fn tree_4702(src: &str) -> sims_antics::ir::BhavChunk {
    compile_named("p.antics", src).behaviors[&4702].clone()
}

/// The local the last store (`self.m = held`) reads: an Expression whose right side is scope 25.
fn held_word(tree: &sims_antics::ir::BhavChunk) -> u8 {
    let store = tree
        .instructions
        .iter()
        .rev()
        .find(|i| i.opcode == 2 && i.operands[7] == 25)
        .unwrap_or_else(|| panic!("no store from a local: {tree:?}"));
    store.operands[2]
}

#[test]
fn a_packed_tree_with_no_parameters_keeps_local_0_free_across_a_yield() {
    // With no parameters the tree may be an object's `Main`, whose `local[0]` Create New
    // Object Instance writes while it waits at a yield: `held` does not move into it.
    let tree = tree_4702(&packed("", "self.wait();"));
    assert_eq!((tree.locals, held_word(&tree)), (2, 1), "{tree:?}");
    // With a parameter, Create writes `param[0]` instead, and the two locals share a word.
    let tree = tree_4702(&packed(", n: i16", "self.wait();"));
    assert_eq!((tree.locals, held_word(&tree)), (1, 0), "{tree:?}");
    // With no yield between, they share it too.
    let tree = tree_4702(&packed("", "self.n = 3;"));
    assert_eq!((tree.locals, held_word(&tree)), (1, 0), "{tree:?}");
}

#[test]
fn a_packed_tree_that_may_yield_keeps_a_frame_word() {
    // A local no node names: packing would drop the frame to no word at all, and Create's seed
    // faults in a `Main` with neither a parameter nor a local.
    let src = obj(
        "",
        "#[bhav(id = 4702, packed)]
    fn p(&mut self) -> bool {
        raw { let reserve; }
        self.wait();
        self.n = 1;
        true
    }

    #[bhav(id = 4703)]
    fn wait(&mut self) {
        sleep(1);
    }",
    );
    let tree = tree_4702(&src);
    assert_eq!(tree.locals, 1, "{tree:?}");
}
