//! Text passes: size allows, restores, raw builtins, matches, imports, renames, cells, frames and negations.

use super::*;

#[test]
fn a_tree_built_past_the_node_limit_gets_its_own_size_allow() {
    // Both trees build past lint's 200-node warning; neither has an allow yet.
    let body = "            self.attr[0] = 1;\n".repeat(crate::v2::lint::FRAME_NODE_WARN + 1);
    let text = format!(
        "object \"Size Allow\" {{\n    guid: 0x7E00_0340;\n    impl Object {{\n        #[id(4096)]\n        fn init(&mut self) {{\n    {body}    }}\n    }}\n    #[bhav(id = 4300, locals = 0)]\n    fn t(&mut self) {{\n{body}    }}\n}}\n"
    );
    let allowed = loop_allows(text);
    let lines: Vec<&str> = allowed.lines().map(str::trim).collect();
    for item in ["fn init(&mut self) {", "fn t(&mut self) {"] {
        let at = lines.iter().position(|l| *l == item).expect(item);
        assert_eq!(lines[at - 1], LIFTED_SIZE_ALLOW, "{allowed}");
    }
}

#[test]
fn a_restored_part_splits_in_halves() {
    assert_eq!(halves(&[4]), vec![vec![4]]);
    assert_eq!(halves(&[1, 5, 9]), vec![vec![1], vec![5, 9]]);
    assert_eq!(halves(&[1, 5, 9, 12]), vec![vec![1, 5], vec![9, 12]]);
}

#[test]
fn a_single_statement_tries_fewer_drops_before_the_trees() {
    let all = DROP_WAVE3 | DROP_WAVE2 | DROP_EXTRAS | DROP_TEMPS;
    let mut tried = 0;
    let mut seen = Vec::new();
    while let Some(next) = fewer_drops(all, tried) {
        seen.push(next);
        tried = next;
    }
    assert_eq!(
        seen,
        [
            DROP_WAVE3,
            DROP_WAVE3 | DROP_TEMPS,
            DROP_WAVE3 | DROP_WAVE2 | DROP_TEMPS
        ]
    );
    // Each step stays within the tree's own drops and short of them.
    assert_eq!(fewer_drops(DROP_TEMPS, 0), None);
    assert_eq!(fewer_drops(DROP_WAVE3 | DROP_TEMPS, 0), Some(DROP_WAVE3));
    assert_eq!(fewer_drops(DROP_WAVE3 | DROP_TEMPS, DROP_WAVE3), None);
    assert_eq!(fewer_drops(DROP_EXTRAS, 0), None);
    assert_eq!(fewer_drops(DROP_WAVE2 | DROP_EXTRAS, 0), Some(DROP_WAVE2));
}

#[test]
fn raw_builtin_blocks_are_spelled_as_builtins() {
    let text = "fn t() {\n    raw {\n        scope(27, 1) := temp[0];\n        temp[2] := scope(27, 1);\n    }\n    raw { remove_object(0, flags: 3) }\n    raw { remove_object(stack_obj, no_yield: true) }\n    raw { remove_object(1, flags: 4) }\n    raw { clear_motive_changes() pad(2: 0x05) }\n}\n";
    let raws = raw_builtin_spellings(text, &BTreeMap::new());
    assert_eq!(raws.iter().map(|(_, n)| n).sum::<usize>(), 6);
    let rewrites: Vec<Rewrite> = raws.into_iter().map(|(w, _)| w).collect();
    let rewritten = apply_rewrites(text, &rewrites);
    assert_eq!(
        rewritten,
        "fn t() {\n    stack_obj.sprite_flags[temp[1]] = temp[0];\n    temp[2] = stack_obj.sprite_flags[temp[1]];\n    me.remove(3);\n    stack_obj.remove(1);\n    stack_obj.remove(4);\n    clear_motive_changes([0, 0, 0x05, 0x01, 0, 0, 0, 0]);\n}\n"
    );
}

#[test]
fn raw_blocks_with_other_statements_stay_raw() {
    for body in [
        "scope(27, 1) := 1; local[0] := my.attr[0]",
        "scope(27, 9) := 1",
        "scope(26, 1) := 1",
        "remove_object(2)",
        "remove_object(me, flags: x)",
        "if x { remove_object(me) }",
        "@n0: remove_object(me) -> true: @n1",
    ] {
        assert_eq!(raw_builtin_body(body, &BTreeMap::new()), None, "{body}");
    }
}

#[test]
fn raw_neighbor_reads_and_padded_sounds_are_spelled_as_builtins() {
    for (body, spelled) in [
        (
            "temp[0] := scope(24, 9);",
            "temp[0] = stack_obj.neighbor.family_friend_count;",
        ),
        (
            "temp[1] := scope(24, 3);",
            "temp[1] = stack_obj.neighbor.field[3];",
        ),
        (
            "temp[2] := scope(32, 61);",
            "temp[2] = stack_obj.neighbor.family;",
        ),
        (
            "temp[2] := scope(32, 200);",
            "temp[2] = stack_obj.neighbor.person[200];",
        ),
        (
            "play_sound(20, stack_obj) pad(3: 0x01);",
            "PlaySound::new(20).on(stack_obj).pad(3, 0x01).play();",
        ),
        (
            "play_sound(10) pad(3: 0x01, 5: 2);",
            "PlaySound::new(10).on(false).pad(3, 0x01).pad(5, 2).play();",
        ),
        (
            "play_sound(7, true) pad(2: 0x10);",
            "PlaySound::new(7).on(stack_obj).pad(2, 0x10).play();",
        ),
    ] {
        assert_eq!(
            raw_builtin_body(body, &BTreeMap::new()),
            Some(vec![spelled.to_owned()]),
            "{body}"
        );
    }
    for body in [
        // Neighborhood cells are read-only, and field 10 has no v2 spelling.
        "scope(24, 1) := 0;",
        "temp[0] := scope(24, 10);",
        "temp[0] := scope(32, 256);",
        // An unpadded sound, a pad of a byte the call spells, a target the call does not take.
        "play_sound(5);",
        "play_sound(5) pad(4: 0x01);",
        "play_sound(5, 2) pad(3: 0x01);",
        "play_sound(x) pad(3: 0x01);",
    ] {
        assert_eq!(raw_builtin_body(body, &BTreeMap::new()), None, "{body}");
    }
}

#[test]
fn literal_if_chains_on_one_operand_are_spelled_as_match() {
    let text = "fn t() {\n    if temp[0] == 0 {\n        a();\n    } else if temp[0] == Kind::B {\n        raw {\n            if x == 1 {\n            } else if x == 2 {\n            } else if x == 3 {\n            }\n        }\n    } else if temp[0] == -2 {\n        if temp[1] == 1 {\n            c();\n        } else if temp[1] == 2 {\n        } else if temp[1] == 3 {\n        }\n    } else {\n        d();\n    }\n    if temp[0] == 0 {\n    } else if temp[0] == 1 {\n    }\n}\n";
    let none = BTreeSet::new();
    let chains = match_spellings(text, &none);
    // The outer chain only: the inner one is the next pass's, the raw one is `.air`, the
    // two-arm one no chain.
    assert_eq!(chains.len(), 1);
    let once = apply_rewrites(text, &chains);
    assert_eq!(
        once,
        "fn t() {\n    match temp[0] {\n        0 => {\n            a();\n        }\n        Kind::B => {\n            raw {\n                if x == 1 {\n                } else if x == 2 {\n                } else if x == 3 {\n                }\n            }\n        }\n        -2 => {\n            if temp[1] == 1 {\n                c();\n            } else if temp[1] == 2 {\n            } else if temp[1] == 3 {\n            }\n        }\n        _ => {\n            d();\n        }\n    }\n    if temp[0] == 0 {\n    } else if temp[0] == 1 {\n    }\n}\n"
    );
    let twice = apply_rewrites(&once, &match_spellings(&once, &none));
    assert!(!twice.contains("match x"), "{twice}");
    assert!(twice.contains("            match temp[1] {\n                1 => {\n                    c();\n                }\n                2 => {\n                }\n                3 => {\n                }\n            }\n"));
    for chain in [
        // A repeated value, another operand, a test that is not `==`, a call as a value.
        "if x == 1 {\n} else if x == 2 {\n} else if x == 1 {\n}\n",
        "if x == 1 {\n} else if y == 2 {\n} else if x == 3 {\n}\n",
        "if x == 1 {\n} else if x != 2 {\n} else if x == 3 {\n}\n",
        "if x == 1 {\n} else if x == f() {\n} else if x == 3 {\n}\n",
    ] {
        assert!(match_spellings(chain, &none).is_empty(), "{chain}");
    }
    // A refused outer chain: the chain in its arm is proposed instead.
    let refused: BTreeSet<String> = [text[chains[0].range.clone()].to_owned()].into();
    let inner = match_spellings(text, &refused);
    assert_eq!(inner.len(), 1);
    assert!(
        text[inner[0].range.clone()]
            .trim_start()
            .starts_with("if temp[1] == 1 {")
    );
}

#[test]
fn library_constant_names() {
    assert_eq!(library_bcon_name((129 << 7) | 3).as_deref(), Some("g257_3"));
    assert_eq!(library_bcon_name((64 << 7) | 1).as_deref(), Some("s8192_1"));
    assert_eq!(library_bcon_name(5), None);
    assert_eq!(library_bcon_name(192 << 7), None);
}

#[test]
fn motive_names_are_the_lowerings() {
    for i in 0..16 {
        let name = motive_index(i);
        let expected = name
            .strip_prefix("Motive::")
            .and_then(|n| crate::parser::motive_by_name(&n.to_ascii_lowercase()));
        match expected {
            Some(m) => assert_eq!(i16::from(m), i),
            None => assert_eq!(name, i.to_string()),
        }
    }
}

#[test]
fn an_else_joins_its_if_only_when_the_if_chain_is_all_it_holds() {
    let collapse = |src: &str| {
        let diags: Vec<_> = crate::v2::lint::lint_v2_ast_only(src, "test.antics")
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.rule == crate::v2::lint::COLLAPSIBLE_ELSE_IF)
            .collect();
        apply_lint_fixes(src, &diags)
    };
    let text = "fn f() {\n    if a {\n        x = 1;\n    } else {\n        if b {\n            x = 2;\n        } else {\n            if c {\n                x = 3;\n            }\n        }\n    }\n}\n";
    assert_eq!(
        collapse(text).as_deref(),
        Some(
            "fn f() {\n    if a {\n        x = 1;\n    } else if b {\n            x = 2;\n        } else if c {\n                x = 3;\n            }\n}\n"
        )
    );
    // A statement after the chain, a comment, or a `for` loop's `else` stays.
    for kept in [
        "fn f() {\n    if a {\n    } else {\n        if b {\n        }\n        x = 1;\n    }\n}\n",
        "fn f() {\n    if a {\n    } else {\n        // why\n        if b {\n        }\n    }\n}\n",
        "fn f() {\n    for p in lot.sims() {\n    } else {\n        if b {\n        }\n    }\n}\n",
        "fn f() {\n    raw {\n        if a {\n        } else {\n            if b {\n            }\n        }\n    }\n}\n",
    ] {
        assert_eq!(collapse(kept), None, "{kept}");
    }
}

#[test]
fn single_name_imports_from_one_module_are_braced() {
    let text = "// header\n\nuse std::flags::ObjectFlags;\nuse std::engine::RefreshMode;\nuse std::flags::Expansions;\nuse std::globals::*;\n\nobject \"A\" {}\n";
    assert_eq!(
        group_imports(text),
        "// header\n\nuse std::engine::RefreshMode;\nuse std::flags::{Expansions, ObjectFlags};\nuse std::globals::*;\n\nobject \"A\" {}\n"
    );
    let single = "use std::flags::ObjectFlags;\nuse std::globals::*;\n\nobject \"A\" {}\n";
    assert_eq!(group_imports(single), single);
}

#[test]
fn renames_touch_code_and_comments_but_not_strings() {
    let renames = [("open_4100".to_owned(), "open".to_owned())];
    assert_eq!(
        apply_renames(
            "// action open_4100\nfn open_4100() { reopen_4100(); show(\"open_4100\"); }\n",
            &renames
        ),
        "// action open\nfn open() { reopen_4100(); show(\"open_4100\"); }\n"
    );
}

#[test]
fn only_a_lone_empty_if_on_a_call_becomes_a_discard() {
    let text = "fn f() {\n    if make() {}\n    if !a::b(1, (2)).c(x) {}\n    if temp[0] == 1 {}\n    if make() {} else {\n        temp[0] = 1;\n    }\n    if make() {\n        // kept\n    }\n    if make() {\n    } else if make() {}\n    raw {\n        if call 4301(temps) {}\n    }\n    if after_raw() {}\n    if make()? {}\n    if make {}\n}\n";
    let found: Vec<String> = empty_if_calls(text)
        .into_iter()
        .map(|d| format!("{} => {}", &text[d.range], d.text))
        .collect();
    assert_eq!(
        found,
        [
            "if make() {} => let _ = make();",
            "if !a::b(1, (2)).c(x) {} => let _ = a::b(1, (2)).c(x);",
            "if after_raw() {} => let _ = after_raw();"
        ]
    );
}

/// [`OPTION_CALLS`] are the `std::globals` trees that return `Option<T>` in `temp[0]`.
#[test]
fn option_calls_are_the_std_option_trees() {
    let std = include_str!("../../std/globals.antics");
    let options: Vec<&str> = std
        .lines()
        .filter(|l| !l.trim_start().starts_with("//") && l.contains("-> Option<"))
        .collect();
    assert!(options.iter().all(|l| l.contains("#[ret(temp = 0)]")));
    let declared: Vec<&str> = options
        .iter()
        .filter_map(|l| l.split("fn ").nth(1)?.split('(').next())
        .collect();
    let listed: Vec<&str> = OPTION_CALLS.iter().map(|(f, _)| *f).collect();
    assert_eq!(declared, listed);
}

/// Every `std::motives` function that sleeps is in [`SLEEPING_CALLS`].
#[test]
fn sleeping_calls_cover_the_std_motive_loops() {
    let std = include_str!("../../std/motives.antics");
    for part in std.split("pub fn ").skip(1) {
        let name = part.split('(').next().expect("a name").trim();
        let body = part.split("\npub fn ").next().expect("a body");
        assert_eq!(
            body.contains("sleep(") || body.contains("idle("),
            SLEEPING_CALLS.contains(&name),
            "{name}"
        );
    }
}

#[test]
fn skill_words_are_the_lowerings() {
    for (word, name) in SKILL_WORDS {
        assert_eq!(
            crate::parser::skill_by_name(name).map(i64::from),
            Some(word)
        );
    }
}

#[test]
fn cells_and_typed_flags_are_written_by_name() {
    let text = "fn f() {\n    temp[0] = sim.motive[Motive::Hunger];\n    temp[1] = p.person[10] + sim.person[13] + x.neighbor.person[10];\n    temp[2] = sim.motive[1] + sim.motive[temp[0]];\n    self.flags.set_bit(ObjectFlags::InUse);\n    self.flags.clear_bit(3);\n    self.data[8].set_bit(ObjectFlags::InUse);\n    self.flags.set_bit(Tuning::e1);\n    if !(stack_obj.flags.has_bit(ObjectFlags::InUse)) && w.has_bit(Expansions::Pets) {\n    }\n    if !w.has_bit(Expansions::Pets) {\n    }\n    raw {\n        my.data[8] flag_set 3;\n    }\n    sim.wall_placement.clear_bit(WallPlacement::NoWallLeft);\n}\n";
    let tables = BTreeSet::from(["Tuning"]);
    let found: Vec<String> = cell_spellings(text, &tables)
        .into_iter()
        .map(|(place, r)| format!("{place:?}: {} => {}", &text[r.range], r.text))
        .collect();
    assert_eq!(
        found,
        [
            "None: [Motive::Hunger] => .hunger",
            "None: person[10] => skill.cooking",
            "Some(\"self.flags\"): self.flags.set_bit(ObjectFlags::InUse); => self.flags.set(ObjectFlags::InUse);",
            "Some(\"stack_obj.flags\"): !(stack_obj.flags.has_bit(ObjectFlags::InUse)) => !stack_obj.flags.contains(ObjectFlags::InUse)",
            "Some(\"w\"): w.has_bit(Expansions::Pets) => w.contains(Expansions::Pets)",
            "Some(\"w\"): w.has_bit(Expansions::Pets) => w.contains(Expansions::Pets)",
            "Some(\"sim.wall_placement\"): sim.wall_placement.clear_bit(WallPlacement::NoWallLeft); => sim.wall_placement.clear(WallPlacement::NoWallLeft);",
        ]
    );
}

#[test]
fn frame_groups_skip_raw_frame_reads_written_arguments_and_called_trees() {
    let text = "object \"O\" {\n#[bhav(id = 4300, args = 2, locals = 1)]\nfn a(&mut self, sim: Sim) {\n    #[slot(0)] let slot_0: i16;\n    slot_0 = param[1];\n    temp[0] = slot_0;\n}\n#[bhav(id = 4301, args = 1, locals = 1)]\nfn b(&mut self) {\n    #[slot(0)] let slot_0: i16;\n    raw {\n        local[0] := param[0];\n    }\n}\n#[bhav(id = 4302, args = 1)]\nfn c(&mut self) {\n    param[0] += 1;\n}\n#[bhav(id = 4303, args = 1)]\nfn d(&mut self) {\n    temp[0] = param[0];\n}\n#[bhav(id = 4304, args = 1)]\nfn e(&mut self) {\n    self.d();\n    temp[0] = param[0];\n}\n#[bhav(id = 4305, args = 1, locals = 1)]\nfn f(&mut self) {\n    #[slot(0)] let slot_0: i16;\n    temp[0] = slot_0;\n}\n}\n";
    let show = |groups: Vec<FrameGroup>| -> Vec<String> {
        groups
            .into_iter()
            .map(|g| {
                let mut rewrites = g.rewrites;
                rewrites.sort_by_key(|r| r.range.start);
                let parts: Vec<String> = rewrites
                    .iter()
                    .map(|r| format!("{:?}=>{:?}", &text[r.range.clone()], r.text))
                    .collect();
                format!("{} {:?}: {}", g.tree, g.lines, parts.join(" "))
            })
            .collect()
    };
    assert_eq!(
        show(unpinned_locals(text)),
        ["4300 3..=7: \"#[slot(0)] \"=>\"\""]
    );
    assert_eq!(
        show(named_params(text)),
        [
            "4300 3..=7: \"\"=>\", _p0: i16, p1: i16\" \"param[1]\"=>\"p1\"",
            "4304 24..=27: \"\"=>\", p0: i16\" \"param[0]\"=>\"p0\"",
        ]
    );
}

#[test]
fn negations_flip_only_as_a_whole_test() {
    let text = "object \"O\" {\n#[bhav(id = 4300)]\nfn f(&mut self) {\n    if !(temp[0] > -1) {\n    }\n    while !(a.b[2] == X::y) {\n    }\n    if !(a > b && c) {\n    }\n    if !(inc_lt(&mut a, 2)) {\n    }\n    raw {\n        if !(a > b) {\n        }\n    }\n}\n}\n";
    let flips: Vec<String> = negated_comparisons(text)
        .into_iter()
        .map(|f| format!("{} => {}", &text[f.range], f.text))
        .collect();
    assert_eq!(
        flips,
        [
            "!(temp[0] > -1) => temp[0] <= -1",
            "!(a.b[2] == X::y) => a.b[2] != X::y"
        ]
    );
}

#[test]
fn a_flip_belongs_to_the_tree_whose_attribute_comes_before_it_in_code() {
    // A quoted label that spells another tree's attribute does not count.
    let text = "object \"O\" {\n#[id(4300)]\nfn a() {\n}\n#[bhav(id = 4301, label = \"Other #[id(4300)]\")]\nfn b(&mut self) {\n    if !(temp[0] > 1) {\n    }\n}\n}\n";
    let trees: Vec<u16> = negated_comparisons(text).iter().map(|f| f.tree).collect();
    assert_eq!(trees, [4301]);
    // `id` after other fields and in hex; an unpinned helper after a tree is in no tree;
    // a lifecycle block's `#[id(N)]` counts.
    let text = "#[bhav(id = 4300)]\nfn a(&mut self) {\n    if !(temp[0] > 1) {\n    }\n}\n#[bhav(locals = 1, id = 0x10CD)]\nfn b(&mut self) {\n    if !(temp[0] > 2) {\n    }\n}\nfn helper() {\n    if !(temp[0] > 3) {\n    }\n}\nimpl Object {\n    #[id(4096)]\n    fn init(&mut self) {\n        if !(temp[0] > 4) {\n        }\n    }\n}\n";
    let wrapped = format!("object \"O\" {{\n{text}}}\n");
    let trees: Vec<u16> = negated_comparisons(&wrapped)
        .iter()
        .map(|f| f.tree)
        .collect();
    assert_eq!(trees, [4300, 0x10CD, 4096]);
    // A parameter's attribute is no member; a bare `#[bhav]` keeps the ID before it; an
    // `extern mod`'s attributes pin nothing after it.
    let text = "object \"O\" {\n#[bhav(id = 4300)]\nfn a(&mut self, #[temp(0)] x: i16) {\n    if !(x > 1) {\n    }\n}\n#[id(4301)]\n#[bhav]\nfn b(&mut self) {\n    if !(temp[0] > 2) {\n    }\n}\nextern mod m {\n    #[id(300)]\n    fn probe() -> bool;\n}\npub fn helper() {\n    if !(temp[0] > 3) {\n    }\n}\n}\n";
    let trees: Vec<u16> = negated_comparisons(text).iter().map(|f| f.tree).collect();
    assert_eq!(trees, [4300, 4301]);
    // A line with a multibyte character gets no offsets, so nothing on it is flipped.
    let text = "object \"O\" {\n#[bhav(id = 4300, label = \"é\")] fn a(&mut self) { if !(temp[0] > 1) {\n    }\n}\n}\n";
    assert!(negated_comparisons(text).is_empty());
    // Before any tree attribute, a test has no tree and is never flipped.
    assert!(
        negated_comparisons("object \"O\" {\nfn f() {\n    if !(a > b) {\n    }\n}\n}\n")
            .is_empty()
    );
}

#[test]
fn tree_idents_are_unique_and_valid() {
    let mut used = BTreeSet::new();
    assert_eq!(
        unique_ident("Helper Tree", 4200, &mut used),
        "helper_tree_4200"
    );
    assert_eq!(unique_ident("", 4201, &mut used), "tree_4201");
    assert_eq!(unique_ident("42 things", 4202, &mut used), "tree_4202");
}

#[test]
fn unreachable_tail_needs_an_unread_node() {
    let ctx = arities(&[(4201, 4), (4202, 5)]);
    let plain = tree(&[(2, 0xfe, 0xfd, [0; 8])]);
    assert!(same_but_unreachable_tail(&plain, &with_tail(&plain), &ctx));
    // An edge to the appended node, or past the original's end, rules it out.
    let to_tail = tree(&[(2, 1, 0xfd, [0; 8])]);
    assert!(!same_but_unreachable_tail(
        &to_tail,
        &with_tail(&to_tail),
        &ctx
    ));
    let out_of_range = tree(&[(2, 0xfe, 9, [0; 8])]);
    assert!(!same_but_unreachable_tail(
        &out_of_range,
        &with_tail(&out_of_range),
        &ctx
    ));
    // A last-node call whose inline arguments run past its operands reads the tail.
    let spill = tree(&[(4202, 0xfe, 0xfd, [0; 8])]);
    assert!(!same_but_unreachable_tail(&spill, &with_tail(&spill), &ctx));
    let unknown = tree(&[(4203, 0xfe, 0xfd, [0; 8])]);
    assert!(!same_but_unreachable_tail(
        &unknown,
        &with_tail(&unknown),
        &ctx
    ));
    let fits = tree(&[(4201, 0xfe, 0xfd, [0; 8])]);
    assert!(same_but_unreachable_tail(&fits, &with_tail(&fits), &ctx));
    let temps = tree(&[(4202, 0xfe, 0xfd, [0xff; 8])]);
    assert!(same_but_unreachable_tail(&temps, &with_tail(&temps), &ctx));
    // An earlier call's arguments can run across later nodes into the tail too:
    // 8 operand bytes plus one 12-byte node hold 10 arguments, not 11.
    let ctx = arities(&[(4210, 10), (4211, 11)]);
    let reaches = |callee| tree(&[(callee, 1, 0xfd, [0; 8]), (2, 0xfe, 0xfd, [0; 8])]);
    let near = reaches(4210);
    assert!(same_but_unreachable_tail(&near, &with_tail(&near), &ctx));
    let far = reaches(4211);
    assert!(!same_but_unreachable_tail(&far, &with_tail(&far), &ctx));
}

#[test]
fn dedent_counts_characters() {
    assert_eq!(
        dedent(&["  a", "\u{a0}  b"]),
        vec!["a".to_owned(), " b".to_owned()]
    );
}

/// v2.26: a raw block naming `local[N]` that the lift's own spelling does not cover (a store
/// to `stack.attr[N]`) gets the lint's spelling with the fix its build proved, which the lift
/// writes; a block naming no `local[N]` is not this pass's.
#[test]
fn a_raw_local_block_with_an_object_cell_gets_the_lints_proven_spelling() {
    let source = |raw: &str| {
        format!(
            "object \"Raw Local\" {{\n    guid: 0x7E26_0002;\n    price: 1;\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {{\n        local[4] = 2;\n        {raw}\n    }}\n}}\n"
        )
    };
    let text = source("raw { stack.attr[5] := local[4]; }");
    assert_eq!(super::polish::raw_blocks_naming_local(&text), 1);
    let found = crate::v2::lint::lint_v2_raw_local_blocks(&text, "probe.antics").unwrap();
    let [finding] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(finding.rule, crate::v2::lint::MANUAL_RAW_HAS_BUILTIN);
    let fix = finding.fix.as_ref().expect("a proven fix");
    assert_eq!(
        fix.applicability,
        crate::v2::lint::Applicability::MachineApplicable
    );
    let edits: Vec<&str> = fix.edits.iter().map(|e| e.replacement.as_str()).collect();
    assert_eq!(edits, ["stack_obj.attr[5] = local[4];"]);
    let spelled = crate::v2::lint::apply_fix_plan_raw(&text, &[fix])
        .unwrap()
        .source;
    let bytes = |t: &str| {
        crate::v2::compile_v2_source("probe.antics", t, &crate::v2::PackResolverConfig::default())
            .unwrap()
            .iff_bytes
    };
    assert_eq!(bytes(&spelled), bytes(&text));
    // No `local[N]`: neither the gate nor the mode takes it.
    let text = source("raw { stack.attr[5] := temp[0]; }");
    assert_eq!(super::polish::raw_blocks_naming_local(&text), 0);
    assert!(
        crate::v2::lint::lint_v2_raw_local_blocks(&text, "probe.antics")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_late_gated_lint_proposes_its_two_rules_only() {
    // A guard chain and a hand-written range loop, both byte-checked proposals: the late
    // sweep tries the chain and leaves the loop to its own pass.
    let source = "object \"Late Probe\" {\n    guid: 0x7E27_0001;\n    state m: i16 = 0;\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {\n        if temp[0] == 1 {\n            return false;\n        }\n        if temp[1] == 2 {\n            return false;\n        }\n        let mut i: i16;\n        i = 0;\n        loop {\n            self.m += i;\n            if !inc_lt(&mut i, 4) {\n                break;\n            }\n        }\n        return true;\n    }\n}\n";
    let rules = |diags: Vec<crate::v2::lint::LintDiagnostic>| -> BTreeSet<&'static str> {
        diags.into_iter().map(|d| d.rule).collect()
    };
    let full = rules(crate::v2::lint::lint_v2_source(source, "late.antics").unwrap());
    assert!(
        full.contains(crate::v2::lint::COLLAPSIBLE_GUARD_CHAIN),
        "{full:?}"
    );
    assert!(
        full.contains(crate::v2::lint::MANUAL_RANGE_LOOP),
        "{full:?}"
    );
    let late = rules(crate::v2::lint::lint_v2_late_gated(source, "late.antics").unwrap());
    assert!(
        late.contains(crate::v2::lint::COLLAPSIBLE_GUARD_CHAIN),
        "{late:?}"
    );
    assert!(
        !late.contains(crate::v2::lint::MANUAL_RANGE_LOOP),
        "{late:?}"
    );
}

#[test]
fn a_joined_else_if_chain_is_a_match_once_formatted() {
    // `else { if .. }` joined as `else if` keeps the arms' old indentation, which the match
    // scanner does not read; the lift's last sweep formats the text first.
    let joined = "fn f() {\n    if temp[0] == 1 {\n        a();\n    } else if temp[0] == 2 {\n            b();\n        } else if temp[0] == 3 {\n                c();\n            }\n}\n";
    let none = BTreeSet::new();
    assert!(match_spellings(joined, &none).is_empty());
    let formatted = crate::v2::fmt::format_v2_source(joined).unwrap();
    let chains = match_spellings(&formatted, &none);
    assert_eq!(chains.len(), 1, "{formatted}");
    assert!(apply_rewrites(&formatted, &chains).contains("match temp[0] {"));
}
