//! `.antics` v2.7 lint prep (the #515 / #517 follow-ups): `manual_raw_has_builtin` names a
//! GUID constant in the `set_to_next(.., dest: local[N])` it spells, spells `my.attr[N]`,
//! `my.data[N]`, `global[N]` and `stack.<field>[N]` cells in a byte-checked `local[N]` block,
//! and builds such blocks in joint rounds (one block per object), so a file of many objects
//! with more than eight of them still gets them all.
//!
//! Every fixture here is synthetic (GUIDs in the clean-room 0x7E00_xxxx range). See
//! `docs/decisions/20261129-antics-v2-7-lint-prep.md`.

use sims_antics::v2::PackResolverConfig;
use sims_antics::v2::lint::{LintDiagnostic, lint_v2_source};

const RULE: &str = "manual_raw_has_builtin";
const LOCAL_HELP: &str = "v2 reads and writes `local[N]` natively";

/// A synthetic object holding `members`.
fn obj(members: &str) -> String {
    format!(
        "object \"Synth Probe\" {{\n    guid: 0x7E00_0870;\n    price: 1;\n    state n: i16;\n    state m: i16;\n{members}\n}}\n"
    )
}

/// `#[bhav] fn probe` running `body`, in an object that also holds `extra`.
fn tree_with(extra: &str, body: &str) -> String {
    obj(&format!(
        "{extra}    #[bhav] fn probe(&mut self) {{\n{body}\n    }}"
    ))
}

fn tree(body: &str) -> String {
    tree_with("", body)
}

/// An interaction whose run body (`sim` is the Sim) is `body`.
fn interaction(body: &str) -> String {
    obj(&format!(
        "    interaction \"Poke\" {{\n        run(&mut self, sim) {{\n{body}\n        }}\n    }}"
    ))
}

fn all(source: &str) -> Vec<LintDiagnostic> {
    lint_v2_source(source, "probe.antics").unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
}

fn of(source: &str, rule: &str) -> Vec<LintDiagnostic> {
    all(source).into_iter().filter(|d| d.rule == rule).collect()
}

fn none(source: &str, rule: &str) {
    let found = of(source, rule);
    assert!(
        found.is_empty(),
        "unexpected {rule} in\n{source}\n{found:#?}"
    );
}

/// The bytes of every object `source` declares, in order.
fn iff(source: &str) -> Vec<Vec<u8>> {
    sims_antics::v2::expand_v2_source_to_objects(
        "probe.antics",
        source,
        &PackResolverConfig::default(),
    )
    .and_then(|objects| {
        objects
            .into_iter()
            .map(|o| sims_antics::v2::compile_expanded_v2_object(o).map(|c| c.iff_bytes))
            .collect()
    })
    .unwrap_or_else(|e| panic!("must compile: {e}\n{source}"))
}

/// The 1-based line and column of the first occurrence of `needle` in `source`.
fn position(source: &str, needle: &str) -> (usize, usize) {
    source
        .lines()
        .enumerate()
        .find_map(|(i, l)| l.find(needle).map(|c| (i + 1, c + 1)))
        .unwrap_or_else(|| panic!("{needle:?} not in source"))
}

/// The statements a `local[N]` finding's help writes the block as.
fn written(d: &LintDiagnostic) -> String {
    let help = d.help.as_deref().unwrap_or_default();
    assert!(help.contains(LOCAL_HELP), "{help}");
    help.strip_prefix("write the block as `")
        .and_then(|h| h.split_once("`; "))
        .map(|(stmts, _)| stmts.to_owned())
        .unwrap_or_else(|| panic!("{help}"))
}

/// Asserts `source` has one finding, at `raw`, whose help writes the block as `native`
/// with no pin, and that the rewrite builds the same bytes and lints clean of the rule.
fn stands(source: &str, raw: &str, native: &str) -> String {
    let found = of(source, RULE);
    assert_eq!(found.len(), 1, "{source}\n{found:#?}");
    let d = &found[0];
    assert_eq!((d.line, d.column), position(source, raw), "{d:#?}");
    assert_eq!(written(d), native, "{source}");
    assert!(
        !d.help
            .as_deref()
            .unwrap_or_default()
            .contains("keep_layout")
    );
    assert_eq!(source.matches(raw).count(), 1, "{raw:?}");
    let rewritten = source.replacen(raw, native, 1);
    assert_eq!(iff(&rewritten), iff(source), "{rewritten}");
    none(&rewritten, RULE);
    rewritten
}

// --- set_to_next names a GUID constant -----------------------------------------------------

#[test]
fn set_to_next_into_a_local_names_the_guid_constant_in_scope() {
    let raw = "raw { set_to_next(guid, guid: 0x7E000801, dest: local[0]); }";
    for (extra, name) in [
        // An object constant: its `GUID_XXXXXXXX` name.
        ("    const GUID_7E000801 = 0x7E00_0801;\n", "GUID_7E000801"),
        // Any name, written in any radix.
        ("    const PARTNER = 2113931265;\n", "PARTNER"),
        // `GUID_XXXXXXXX` before an earlier name of the same value.
        (
            "    const ALPHA = 0x7E00_0801;\n    const GUID_7E000801 = 0x7E00_0801;\n",
            "GUID_7E000801",
        ),
    ] {
        let source = tree_with(extra, &format!("        {raw}"));
        let native = format!("set_to_next(guid, guid: {name}, dest: local[0]);");
        let rewritten = stands(&source, raw, &native);
        none(&rewritten, "magic_guid_literal");
    }
    // A file constant, outside the object.
    let source = format!(
        "const GUID_7E000801 = 0x7E00_0801;\n\n{}",
        tree(&format!("        {raw}"))
    );
    let rewritten = stands(
        &source,
        raw,
        "set_to_next(guid, guid: GUID_7E000801, dest: local[0]);",
    );
    none(&rewritten, "magic_guid_literal");
}

#[test]
fn set_to_next_keeps_the_literal_with_no_constant_of_its_value() {
    let raw = "raw { set_to_next(guid, guid: 0x7E000801, dest: local[0]); }";
    for extra in [
        "",
        // Another value.
        "    const GUID_7E000802 = 0x7E00_0802;\n",
    ] {
        let source = tree_with(extra, &format!("        {raw}"));
        stands(
            &source,
            raw,
            "set_to_next(guid, guid: 0x7E000801, dest: local[0]);",
        );
    }
    // A GUID in 0..=0xFFFF is no `magic_guid_literal`: it keeps its literal.
    let raw = "raw { set_to_next(guid, guid: 0x00000000, dest: local[0]); }";
    let source = tree_with("    const NOTHING = 0;\n", &format!("        {raw}"));
    stands(
        &source,
        raw,
        "set_to_next(guid, guid: 0x00000000, dest: local[0]);",
    );
}

#[test]
fn set_to_next_skips_a_constant_name_another_scope_hides() {
    let raw = "raw { set_to_next(guid, guid: 0x7E000801, dest: local[0]); }";
    // A block `const` of the file may shadow `GUID_7E000801`: the next name of the value.
    let source = tree_with(
        "    const GUID_7E000801 = 0x7E00_0801;\n    const OTHER = 0x7E00_0801;\n    #[bhav] fn chooser(&mut self) {\n        const GUID_7E000801 = if temp[1] > 0 { 0x7E00_0802 } else { 0x7E00_0803 };\n        self.n = 1;\n    }\n",
        &format!("        {raw}"),
    );
    stands(
        &source,
        raw,
        "set_to_next(guid, guid: OTHER, dest: local[0]);",
    );
    // The object's template hides the file's `OTHER` with another value: the literal.
    let source = format!(
        "const OTHER = 0x7E00_0801;\n\ntemplate Base {{\n    const OTHER = 0x7E00_0802;\n}}\n\nobject \"Synth Probe\" from Base {{\n    guid: 0x7E00_0870;\n    price: 1;\n    state n: i16;\n    #[bhav] fn probe(&mut self) {{\n        {raw}\n        self.n = 1;\n    }}\n}}\n"
    );
    stands(
        &source,
        raw,
        "set_to_next(guid, guid: 0x7E000801, dest: local[0]);",
    );
    // ...and its template's constant of the value is named.
    let source = format!(
        "template Base {{\n    const BASE_PARTNER = 0x7E00_0801;\n}}\n\nobject \"Synth Probe\" from Base {{\n    guid: 0x7E00_0870;\n    price: 1;\n    state n: i16;\n    #[bhav] fn probe(&mut self) {{\n        {raw}\n        self.n = 1;\n    }}\n}}\n"
    );
    stands(
        &source,
        raw,
        "set_to_next(guid, guid: BASE_PARTNER, dest: local[0]);",
    );
}

#[test]
fn set_to_next_skips_a_constant_name_v2_reads_otherwise() {
    // `true` is the boolean in an argument: the next name of the value.
    let raw = "raw { set_to_next(guid, guid: 0x7E000801, dest: local[0]); }";
    let source = format!(
        "const true = 0x7E00_0801;\nconst usable = 0x7E00_0801;\n{}",
        tree(&format!("        {raw}"))
    );
    stands(
        &source,
        raw,
        "set_to_next(guid, guid: usable, dest: local[0]);",
    );
}

// --- more cells in a local[N] block ---------------------------------------------------------

/// Each raw line naming `local[N]` and a cell v2.7 spells, in an object's own tree, and its
/// v2 statement.
const OBJECT_CELLS: &[(&str, &str)] = &[
    ("local[0] := my.attr[1]", "local[0] = self.attr[1];"),
    ("my.attr[1] := local[0]", "self.attr[1] = local[0];"),
    ("local[0] += my.data[3]", "local[0] += self.data[3];"),
    // A typed name where `untyped_engine_field` asks for one.
    ("local[0] := my.data[0]", "local[0] = self.graphic;"),
    ("my.data[15] := local[0]", "self.broken = local[0];"),
    // `self.id` is an `ObjectId` (and read-only): the cell keeps its number.
    ("local[0] := my.data[11]", "local[0] = self.data[11];"),
    ("local[0] := global[0]", "local[0] = world.hour;"),
    ("local[0] := global[2]", "local[0] = global[2];"),
    ("global[2] := local[0]", "global[2] = local[0];"),
    ("local[0] := stack.attr[2]", "local[0] = stack_obj.attr[2];"),
    ("stack.data[3] := local[1]", "stack_obj.data[3] = local[1];"),
    (
        "local[0] flag_set stack.data[5]",
        "local[0].set_bit(stack_obj.data[5]);",
    ),
];

#[test]
fn local_lines_with_object_cells_stand_on_a_build() {
    for (line, native) in OBJECT_CELLS {
        let raw = format!("raw {{ {line}; }}");
        let source = tree(&format!("        {raw}\n        self.n = local[0];"));
        stands(&source, &raw, native);
    }
}

#[test]
fn a_sim_s_cells_take_the_sim_s_name() {
    for (line, native) in [
        ("local[0] := my.attr[1]", "local[0] = sim.attr[1];"),
        ("local[0] := my.data[3]", "local[0] = sim.data[3];"),
        (
            "local[0] := stack.person[2]",
            "local[0] = stack_obj.person[2];",
        ),
    ] {
        let raw = format!("raw {{ {line}; }}");
        let source = interaction(&format!("            self.n = 1;\n            {raw}"));
        stands(&source, &raw, native);
    }
}

#[test]
fn a_cell_line_without_a_local_stands_only_in_a_local_block() {
    // Beside a `local[N]` line, the block is rewritten whole and byte-checked.
    let raw = "raw { local[0] := 1; my.attr[2] := 3; }";
    let source = tree(&format!("        {raw}"));
    stands(&source, raw, "local[0] = 1; self.attr[2] = 3;");
    // Alone, as before v2.7: no finding.
    for raw in [
        "raw { my.attr[2] := 3; }",
        "raw { global[2] := 1; }",
        "raw { stack.attr[1] := temp[0]; }",
    ] {
        let source = tree(&format!("        {raw}"));
        iff(&source);
        none(&source, RULE);
    }
}

#[test]
fn a_local_block_with_cells_v2_7_does_not_spell_stays_raw() {
    for raw in [
        "raw { local[0] := my.person[0]; }",
        "raw { local[0] := my.motive[1]; }",
        "raw { local[0] := stack.attr[300]; }",
        "raw { local[0] := global[256]; }",
        // A literal past `i16`.
        "raw { my.attr[0] := 70000; local[0] := 1; }",
    ] {
        let source = tree(&format!("        {raw}"));
        if sims_antics::compile_v2_source("probe.antics", &source, &PackResolverConfig::default())
            .is_err()
        {
            continue;
        }
        none(&source, RULE);
    }
}

#[test]
fn a_typed_name_a_state_hides_keeps_the_cell_number() {
    // `state broken` makes `self.broken` the state: the cell keeps its number.
    let raw = "raw { local[0] := my.data[15]; }";
    let source = obj(&format!(
        "    state broken: i16;\n    #[bhav] fn probe(&mut self) {{\n        {raw}\n        self.n = local[0];\n    }}"
    ));
    stands(&source, raw, "local[0] = self.data[15];");
}

#[test]
fn slot_writes_and_motives_past_15_are_not_spelled() {
    for raw in [
        "raw { stack.slot[1] := local[0]; }",
        "raw { local[0] := stack.motive[16]; }",
    ] {
        let source = tree(&format!("        {raw}"));
        if sims_antics::compile_v2_source("probe.antics", &source, &PackResolverConfig::default())
            .is_ok()
        {
            none(&source, RULE);
        }
    }
    // A slot read is.
    let raw = "raw { local[0] := stack.slot[1]; }";
    let source = tree(&format!("        {raw}\n        self.n = local[0];"));
    stands(&source, raw, "local[0] = stack_obj.slot[1];");
}

#[test]
fn names_lowering_does_not_resolve_do_not_block_a_spelling() {
    // A `let global` does not change `world.hour`, which the parser reads as `global[0]`.
    let raw = "raw { local[0] := global[0]; }";
    let source = tree(&format!(
        "        let global = temp[1];\n        self.n = global;\n        {raw}\n        self.m = local[0];"
    ));
    stands(&source, raw, "local[0] = world.hour;");
    // ...nor does a `const world`, under the same `let global`.
    let source = tree_with(
        "    const world = 1;\n",
        &format!(
            "        let global = temp[1];\n        self.n = global + world;\n        {raw}\n        self.m = local[0];"
        ),
    );
    stands(&source, raw, "local[0] = world.hour;");
    // A BCON table `me` leaves `self.` the object in its own tree.
    let raw = "raw { local[0] := my.attr[1]; }";
    let source = format!(
        "#[bcon]\nextern mod me {{ #[addr(16521)] const unused: i16; }}\n{}",
        tree(&format!("        {raw}\n        self.n = local[0];"))
    );
    stands(&source, raw, "local[0] = self.attr[1];");
}

// --- joint rounds ---------------------------------------------------------------------------

/// Object `k` (its own name and GUID) holding `members`.
fn object(k: usize, members: &str) -> String {
    format!(
        "object \"Synth Probe {k}\" {{\n    guid: 0x7E00_{:04X};\n    price: 1;\n    state n: i16;\n{members}\n}}\n",
        0x0900 + k
    )
}

#[test]
fn local_blocks_of_many_objects_all_stand_past_eight() {
    // One round: one block of each object.
    let raw = |k: usize| format!("raw {{ local[0] := {k}; }}");
    let source: String = (0..12)
        .map(|k| {
            object(
                k,
                &format!(
                    "    #[bhav] fn probe(&mut self) {{\n        {}\n    }}",
                    raw(k)
                ),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let original = iff(&source);
    let found = of(&source, RULE);
    assert_eq!(found.len(), 12, "{found:#?}");
    for k in 0..12 {
        let d = found
            .iter()
            .find(|d| (d.line, d.column) == position(&source, &raw(k)))
            .unwrap_or_else(|| panic!("{k}: {found:#?}"));
        // Each finding stands alone, not only with the others of its round.
        let alone = source.replacen(&raw(k), &written(d), 1);
        assert_eq!(iff(&alone), original, "{alone}");
    }
}

#[test]
fn local_blocks_of_one_object_stand_one_round_each_then_on_the_budget() {
    // Trees of one object share lowering facts, so each round takes one block of it: eight
    // rounds, then eight single trials. Sixteen of eighteen stand; the last two are left
    // untried (their `allow` is not stale).
    let blocks: Vec<String> = (0..18)
        .map(|k| {
            let allow = if k >= 16 {
                "        // antics-lint: allow(manual_raw_has_builtin)\n"
            } else {
                ""
            };
            format!(
                "    #[bhav] fn probe{k}(&mut self) {{\n{allow}        raw {{ local[0] := {k}; }}\n    }}"
            )
        })
        .collect();
    let source = obj(&blocks.join("\n"));
    let original = iff(&source);
    let found = all(&source);
    let reported: Vec<_> = found.iter().filter(|d| d.rule == RULE).collect();
    assert_eq!(reported.len(), 16, "{found:#?}");
    for d in &reported {
        let line = source.lines().nth(d.line - 1).unwrap();
        let raw = line.trim();
        let alone = source.replacen(raw, &written(d), 1);
        assert_ne!(alone, source, "{raw}");
        assert_eq!(iff(&alone), original, "{alone}");
    }
    none(&source, "stale_lint_allow");
}

#[test]
fn a_block_lowering_meets_once_per_copy_takes_one_trial() {
    // A `const` selector of 17 arms lowers the body once per arm: the raw block between it
    // and its use is met 17 times, but is one source edit, so one trial, and the other
    // tree's block is still tried.
    let arms: Vec<String> = (0..16).map(|k| format!("{k} => {k}")).collect();
    let first = "raw { local[0] := global[2]; }";
    let second = "raw { local[0] := 42; }";
    let source = obj(&format!(
        "    #[bhav(keep_layout)] fn copies(&mut self) {{\n        const PICK = match temp[0] {{ {}, _ => 16 }};\n        {first}\n        self.n = PICK;\n    }}\n    #[bhav] fn other(&mut self) {{\n        {second}\n    }}",
        arms.join(", ")
    ));
    let original = iff(&source);
    let found = of(&source, RULE);
    assert_eq!(found.len(), 2, "{source}\n{found:#?}");
    for (raw, native) in [(first, "local[0] = global[2];"), (second, "local[0] = 42;")] {
        let d = found
            .iter()
            .find(|d| (d.line, d.column) == position(&source, raw))
            .unwrap_or_else(|| panic!("{raw}: {found:#?}"));
        assert_eq!(written(d), native);
        assert_eq!(iff(&source.replacen(raw, native, 1)), original);
    }
}

#[test]
fn local_candidates_never_take_the_pin_advice_s_budget() {
    // Nine `local[N]` blocks, then an anchor whose native form builds the same bytes only
    // with `keep_layout`: its help still names the pin.
    let body =
        "        let a = self.n;\n        let b = a + 1;\n        self.m = b;\n        self.n = 0;";
    let anchor = "raw { remove_object(0, flags: 3); }";
    let mut members: Vec<String> = (0..9)
        .map(|k| {
            format!(
                "    #[bhav] fn trial{k}(&mut self) {{\n        raw {{ local[0] := {k}; }}\n    }}"
            )
        })
        .collect();
    members.push(format!(
        "    #[bhav(label = \"P\")] fn probe(&mut self) {{\n{body}\n        {anchor}\n    }}"
    ));
    let source = obj(&members.join("\n"));
    iff(&source);
    let found = of(&source, RULE);
    assert_eq!(found.len(), 10, "{found:#?}");
    let d = found
        .iter()
        .find(|d| (d.line, d.column) == position(&source, anchor))
        .expect("the anchor");
    assert!(
        d.help
            .as_deref()
            .unwrap_or_default()
            .contains("keep_layout"),
        "{d:#?}"
    );
}
