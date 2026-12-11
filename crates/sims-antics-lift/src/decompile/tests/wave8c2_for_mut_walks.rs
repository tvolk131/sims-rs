//! v3.3 Wave 8C-2: a `SetToNext` step loop after its handle's reset, written as the resuming
//! walk `for mut o in SetToNext::X(..)` ([`sites`]), and an Animate whose events go past the
//! frame as `.event_local(N)`. Each written form must build the bytes of the loop it replaces;
//! these pin what the pass proposes and what it leaves. All sources are synthetic.

use super::super::for_mut_walks::{sites, sites_except, unread_locals};
use super::super::mut_cursors::new_findings;
use super::*;

/// An object whose tree 4300 runs `body` (at the tree body's indent, 8 spaces).
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8C02;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self, sim: &mut Sim, lot: &Lot) {{\n{body}    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self, sim: &mut Sim, lot: &Lot) {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `text` with each site's first try (or, `second`, the second try where it has one).
fn rewritten(text: &str, second: bool) -> String {
    let edits: Vec<Rewrite> = sites(text)
        .into_iter()
        .flat_map(|s| match (second, s.second) {
            (true, Some(b)) => b,
            _ => s.first,
        })
        .collect();
    let applied = apply_rewrites(text, &edits);
    sims_antics::v2::fmt::format_v2_source(&applied).unwrap_or(applied)
}

/// Asserts `object(body)` is written `object(want)` (its first tries, or its second ones) and
/// both build the same bytes.
#[track_caller]
fn writes(body: &str, second: bool, want: &str) {
    let text = sims_antics::v2::fmt::format_v2_source(&object(body)).expect("fmt");
    let after = rewritten(&text, second);
    assert_eq!(body_of(&after), want, "\n{after}");
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

/// Asserts the pass proposes nothing for `object(body)`.
#[track_caller]
fn stays(body: &str) {
    let text = object(body);
    sims_antics::v2::parse_v2_file(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    assert!(
        sites(&text).is_empty(),
        "proposed:\n{}",
        rewritten(&text, false)
    );
}

#[test]
fn a_reset_handle_and_its_step_loop_are_a_for_mut_walk() {
    writes(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while SetToNext::all().step(&mut o) {
            let s = o;
            o = self.n;
            o.attr[2] = 2;
            o = s;
        }
",
        false,
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        #[stack_obj] for mut o in SetToNext::all() {
            let s = o;
            o = self.n;
            o.attr[2] = 2;
            o = s;
        }
",
    );
    // A label stays on the walk.
    writes(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        'w: while SetToNext::guid(0x7E00_8C03).step(&mut o) {
            let s = o;
            o = self.n;
            if o.attr[1] == 0 {
                o = s;
                continue 'w;
            }
            o = s;
        }
",
        false,
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        #[stack_obj] 'w: for mut o in SetToNext::guid(0x7E00_8C03) {
            let s = o;
            o = self.n;
            if o.attr[1] == 0 {
                o = s;
                continue 'w;
            }
            o = s;
        }
",
    );
}

#[test]
fn a_body_that_never_writes_its_handle_tries_for_first() {
    let body = "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while SetToNext::person().step(&mut o) {
            o.attr[2] = 2;
        }
";
    writes(
        body,
        false,
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        #[stack_obj] for o in SetToNext::person() {
            o.attr[2] = 2;
        }
",
    );
    writes(
        body,
        true,
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        #[stack_obj] for mut o in SetToNext::person() {
            o.attr[2] = 2;
        }
",
    );
}

#[test]
fn the_cursor_form_names_its_handle() {
    // The whole `unsafe` block is the walk: its body's `stack_obj` words name `obj`.
    writes(
        "        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                stack_obj.attr[1] = 1;
                stack_obj = s;
            }
        }
",
        false,
        "        #[stack_obj] for mut obj in SetToNext::all() {
            let s = obj;
            obj = self.n;
            obj.attr[1] = 1;
            obj = s;
        }
",
    );
    // A body that still names a register keeps it in an `unsafe` block of its own.
    writes(
        "        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                temp[1] = stack_obj.attr[7];
                stack_obj = s;
            }
        }
",
        true,
        "        #[stack_obj] for mut obj in SetToNext::all() {
            unsafe {
                let s = obj;
                obj = self.n;
                temp[1] = obj.attr[7];
                obj = s;
            }
        }
",
    );
    // A function spelling `obj` takes the first `obj_N` it does not.
    writes(
        "        let obj: Object = self.n;
        obj.attr[3] = 3;
        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                stack_obj.attr[1] = 1;
                stack_obj = s;
            }
        }
",
        false,
        "        let obj: Object = self.n;
        obj.attr[3] = 3;
        #[stack_obj] for mut obj_1 in SetToNext::all() {
            let s = obj_1;
            obj_1 = self.n;
            obj_1.attr[1] = 1;
            obj_1 = s;
        }
",
    );
}

#[test]
fn a_reset_sharing_its_block_splits_off_its_start_or_end() {
    writes(
        "        unsafe {
            temp[0] = 1;
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                stack_obj.attr[1] = 1;
                stack_obj = s;
            }
        }
",
        false,
        "        unsafe {
            temp[0] = 1;
        }
        #[stack_obj] for mut obj in SetToNext::all() {
            let s = obj;
            obj = self.n;
            obj.attr[1] = 1;
            obj = s;
        }
",
    );
    writes(
        "        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                stack_obj.attr[1] = 1;
                stack_obj = s;
            }
            temp[0] = 1;
        }
",
        false,
        "        #[stack_obj] for mut obj in SetToNext::all() {
            let s = obj;
            obj = self.n;
            obj.attr[1] = 1;
            obj = s;
        }
        unsafe {
            temp[0] = 1;
        }
",
    );
}

#[test]
fn an_unflagged_walk_binds_its_first_cursor_read() {
    writes(
        "        unsafe {
            stack_obj = 0;
        }
        while SetToNext::person().step() {
            let o: Object = unsafe { stack_obj };
            o.attr[1] = 1;
        }
",
        false,
        "        for o in SetToNext::person() {
            o.attr[1] = 1;
        }
",
    );
}

#[test]
fn other_loops_stay() {
    // A test that is not the step alone.
    stays(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while self.m > 0 && SetToNext::all().step(&mut o) {
            o.attr[2] = 2;
        }
",
    );
    // A reset of another handle than the step's.
    stays(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        let mut p: Object = self.m;
        p.attr[1] = 1;
        o = 0;
        while SetToNext::all().step(&mut p) {
            p.attr[2] = 2;
        }
",
    );
    // A statement between the reset and the loop.
    stays(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        self.m = 1;
        while SetToNext::all().step(&mut o) {
            o.attr[2] = 2;
        }
",
    );
    // A reset in the middle of its `unsafe` block.
    stays(
        "        unsafe {
            temp[0] = 1;
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                stack_obj.attr[1] = 1;
            }
            temp[0] = 2;
        }
",
    );
    // A negated step: a search, not a walk.
    stays(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while !SetToNext::all().step(&mut o) {
            self.m = 1;
        }
",
    );
}

#[test]
fn the_lift_writes_a_resuming_walk() {
    // A walk that goes on from its own object after moving the cursor lifts as `for mut`.
    for mode in [
        DecompileV2Options::default(),
        DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    ] {
        let lifted = lift_source_with(
            &object(
                "        #[stack_obj] for mut o in SetToNext::all() {
            let s = o;
            o = self.n;
            o.attr[1] = 1;
            o = s;
        }
",
            ),
            &mode,
        );
        assert!(lifted.contains("for mut "), "{lifted}");
        assert!(!lifted.contains("while SetToNext"), "{lifted}");
    }
}

#[test]
fn events_past_the_frame_are_an_event_local() {
    for mode in [
        DecompileV2Options::default(),
        DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    ] {
        let lifted = lift_source_with(
            &object("        Anim::new(3).event_local(0).play();\n        self.n = 1;\n")
                .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, locals = 0)]"),
            &mode,
        );
        assert!(lifted.contains(".event_local(0).play()"), "{lifted}");
        assert!(!lifted.contains("raw {"), "{lifted}");
        // Past a local the frame keeps.
        let lifted = lift_source_with(
            &object(
                "        let mut a = self.m;\n        a += 2;\n        self.n = a;\n        Anim::new(3).table(AnimTable::Global).event_local(4).play();\n",
            )
            .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, locals = 1)]"),
            &mode,
        );
        assert!(lifted.contains(".event_local(4).play()"), "{lifted}");
        assert!(!lifted.contains("raw {"), "{lifted}");
    }
}

#[test]
fn a_tree_keeps_its_typed_animates_only_where_its_floors_hold() {
    use super::super::raw_animates::{RawAnimates, file_floors, worse_trees};
    let head = "impl A {\n";
    let tree = |id: u16, body: &str| {
        format!("    #[bhav(id = {id})]\n    fn t{id}(&mut self) {{\n{body}    }}\n")
    };
    let base = format!(
        "{head}{}{}}}\n",
        tree(
            4300,
            "        raw {\n            temp[0] := 1;\n        }\n"
        ),
        tree(
            4301,
            "        raw {\n            temp[0] := 1;\n        }\n"
        ),
    );
    // Tree 4300's raw block goes, leaving an `unsafe` store and a `loop`: worse. Tree 4301's
    // goes whole: better.
    let cand = format!(
        "{head}{}{}}}\n",
        tree(
            4300,
            "        unsafe {\n            temp[0] = 1;\n        }\n        loop {\n            break;\n        }\n"
        ),
        tree(4301, "        self.n = 1;\n"),
    );
    assert_eq!(worse_trees(&cand, &base), Some([Some(4300)].into()));
    assert!(
        file_floors(&cand)
            .unwrap()
            .worse_than(&file_floors(&base).unwrap())
    );
    assert!(
        !file_floors(&base)
            .unwrap()
            .worse_than(&file_floors(&base).unwrap())
    );
    // A form that makes source more Rust-like lost counts against it too.
    let on = format!(
        "{head}{}}}\n",
        tree(4300, "        Anim::new(3).on(o).play();\n")
    );
    let off = format!("{head}{}}}\n", tree(4300, "        Anim::new(3).play();\n"));
    assert_eq!(worse_trees(&off, &on), Some([Some(4300)].into()));
    assert_eq!(worse_trees(&on, &off), Some(BTreeSet::new()));
    // Each switch names the trees it reads typed.
    assert!(RawAnimates::All.allows(4300));
    assert!(!RawAnimates::None.allows(4300));
    let except = RawAnimates::Except([4300].into());
    assert!(!except.allows(4300) && except.allows(4301));
}

#[test]
fn a_walk_around_a_refused_one_is_tried_next() {
    // The inner walk resumes from another object (the back-edge rule refuses it); the outer
    // one puts its object back on every path that goes round.
    let text = sims_antics::v2::fmt::format_v2_source(&object(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while SetToNext::all().step(&mut o) {
            let s = o;
            o = 0;
            while SetToNext::person().step(&mut o) {
                o.attr[2] = 2;
                o = self.n;
            }
            o = s;
        }
",
    ))
    .expect("fmt");
    let inner = sites(&text);
    assert_eq!(inner.len(), 1);
    let refused: BTreeSet<String> = [inner[0].key.clone()].into();
    let outer = sites_except(&text, &refused);
    assert_eq!(outer.len(), 1);
    let applied = apply_rewrites(&text, &outer[0].first);
    let after = sims_antics::v2::fmt::format_v2_source(&applied).unwrap_or(applied);
    assert_eq!(
        body_of(&after),
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        #[stack_obj] for mut o in SetToNext::all() {
            let s = o;
            o = 0;
            while SetToNext::person().step(&mut o) {
                o.attr[2] = 2;
                o = self.n;
            }
            o = s;
        }
"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
}

#[test]
fn a_cursor_walk_reading_an_argument_word_keeps_its_unsafe() {
    // The trial builds take `param[0]` bare; the final build only in `unsafe`.
    let text = sims_antics::v2::fmt::format_v2_source(
        &object(
            "        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                temp[1] = param[0];
                stack_obj = s;
            }
        }
",
        )
        .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, args = 1)]"),
    )
    .expect("fmt");
    let found = sites(&text);
    assert_eq!(found.len(), 1);
    assert!(found[0].second.is_none());
    let after = rewritten(&text, false);
    assert_eq!(
        body_of(&after),
        "        #[stack_obj] for mut obj in SetToNext::all() {
            unsafe {
                let s = obj;
                obj = self.n;
                temp[1] = param[0];
                obj = s;
            }
        }
"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    // Sharing its block with other statements, it is not split off.
    let shared = object(
        "        unsafe {
            temp[0] = 1;
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                temp[1] = param[0];
                stack_obj = s;
            }
        }
",
    );
    assert!(sites(&shared).is_empty());
}

#[test]
fn a_hook_whose_header_grows_costs_no_floor() {
    // Typing the Animate gives `init` a full header; the hook after it is unchanged and
    // stays its own item, so both trees keep their typed reading.
    for mode in [
        DecompileV2Options::default(),
        DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    ] {
        let lifted = lift_source_with(
            "#[derive(Default)]\nstruct A {\n    n: i16,\n    m: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8C02;\n\n    #[bhav(id = 4096, locals = 0)]\n    fn init(&mut self) {\n        Anim::new(4).event_local(0).play();\n        self.m = 2;\n    }\n}\n\nimpl A {\n    #[bhav(id = 4300, locals = 0)]\n    fn f(&mut self, sim: &mut Sim) {\n        Anim::new(5).event_local(0).play();\n        self.n = 1;\n    }\n}\n",
            &mode,
        );
        assert_eq!(
            lifted.matches(".event_local(0).play()").count(),
            2,
            "{lifted}"
        );
        assert!(!lifted.contains("raw {"), "{lifted}");
    }
}

#[test]
fn a_walk_leaves_no_register_outside_unsafe() {
    // The build takes `temp[1] = ..` outside `unsafe`; the lint's purity rules do not, so the
    // walk keeps the body's `unsafe` (or stays a loop).
    for mode in [
        DecompileV2Options::default(),
        DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    ] {
        let lifted = lift_source_with(
            &object(
                "        unsafe {
            stack_obj = 0;
            while SetToNext::all().step(&mut stack_obj) {
                let s = stack_obj;
                stack_obj = self.n;
                temp[1] = stack_obj.attr[7];
                stack_obj.attr[6] = temp[1];
                stack_obj = s;
            }
        }
",
            ),
            &mode,
        );
        let purity: Vec<_> = sims_antics_lint::lint_v2_ast_only(&lifted, "lifted.antics")
            .expect("lint")
            .into_iter()
            .filter(|d| sims_antics_lint::is_purity_rule(d.rule))
            .collect();
        assert!(purity.is_empty(), "{purity:?}\n{lifted}");
    }
}

#[test]
fn a_walk_leaving_its_entry_handle_unread_is_refused() {
    // The entry handle is read only by the loop that resets and steps it (the body and the
    // rest of the tree go through `stack_obj`). As a walk, that loop binds its own `o` and
    // the entry `let` is read by nothing: the pass's check sees a new never-read local and
    // keeps the loop (it builds the same bytes, so only this check refuses it).
    let text = sims_antics::v2::fmt::format_v2_source(&object(
        "        let mut o: Object = unsafe { stack_obj };
        o = 0;
        while SetToNext::all().step(&mut o) {
            unsafe {
                if stack_obj.attr[0] == 1 {
                    o = self.n;
                    stack_obj.attr[23] = 1;
                    break;
                }
            }
        }
        o = self.n;
        unsafe {
            stack_obj.attr[23] = 0;
        }
",
    ))
    .expect("fmt");
    let after = rewritten(&text, false);
    assert!(after.contains("for mut o in SetToNext::all()"), "{after}");
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    let before = unread_locals(&text).expect("lint");
    let found = new_findings(&before, &unread_locals(&after).expect("lint"));
    assert!(!found.is_empty(), "{after}");
    // A walk whose entry handle the tree reads again after it adds none.
    let text = sims_antics::v2::fmt::format_v2_source(&object(
        "        let mut o: Object = self.n;
        o.attr[1] = 1;
        o = 0;
        while SetToNext::all().step(&mut o) {
            o.attr[2] = 2;
        }
",
    ))
    .expect("fmt");
    let after = rewritten(&text, true);
    let before = unread_locals(&text).expect("lint");
    assert_eq!(
        new_findings(&before, &unread_locals(&after).expect("lint")),
        Vec::<String>::new(),
        "{after}"
    );
}
