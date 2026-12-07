//! `lift --v2` (v2.7 Step 3): control flow the clean structurer gives up on is written with
//! labelled loops and blocks, irreducible flow after node splitting. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::v2_helpers::{compile_iff, lift_report};
use sims_antics_lift::{TreeCheck, TreeStyle};

/// Lifts tree 4300 of `source` in both modes, asserting it is proven and idiomatic, and
/// returns the behavioral text.
fn lift_proven(source: &str) -> String {
    let iff = compile_iff(source);
    let mut text = String::new();
    for behavioral in [true, false] {
        let report = lift_report(&iff, behavioral);
        let t = report
            .trees
            .iter()
            .find(|t| t.id == 4300)
            .unwrap_or_else(|| panic!("no tree 4300: {:?}", report.trees));
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "behavioral {behavioral}: {:?}\n{}",
            t.check,
            report.source
        );
        assert_eq!(t.style, TreeStyle::Idiomatic, "{}", report.source);
        if behavioral {
            text = report.source;
        }
    }
    text
}

#[test]
fn an_irreducible_loop_is_split_and_written_with_a_loop() {
    // Both n1 and n2 enter the loop between them.
    let text = lift_proven(
        r#"#[derive(Default)]
struct V27Step3Irreducible {}

impl Object for V27Step3Irreducible {
    const NAME: &str = "V2.7 Step3 Irreducible";
    const GUID: u32 = 0x7E00_0301;
}

impl V27Step3Irreducible {
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] > 1) -> true: @n1, false: @n2;
            @n1:
            expr(my.attr[1] += 1) -> true: @n2, false: error;
            @n2:
            expr(my.attr[2] < 9) -> true: @n3, false: true;
            @n3:
            expr(my.attr[2] += 1) -> true: @n1, false: error;
        }
    }
}
"#,
    );
    assert!(!text.contains("raw {"), "{text}");
}

#[test]
fn a_loop_left_for_two_places_gets_a_labelled_block() {
    let text = lift_proven(
        r#"#[derive(Default)]
struct V27Step3TwoExits {}

impl Object for V27Step3TwoExits {
    const NAME: &str = "V2.7 Step3 Two Exits";
    const GUID: u32 = 0x7E00_0302;
}

impl V27Step3TwoExits {
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] += 1) -> true: @n1, false: error;
            @n1:
            expr(my.attr[0] > 5) -> true: @n4, false: @n2;
            @n2:
            expr(my.attr[1] > 3) -> true: @n5, false: @n3;
            @n3:
            expr(my.attr[2] += 1) -> true: @n0, false: error;
            @n4:
            expr(my.attr[3] := 1) -> true: @n5, false: error;
            @n5:
            expr(my.attr[4] := 2) -> true: @n6, false: error;
            @n6:
            expr(my.attr[1] > 7) -> true: @n0, false: false;
        }
    }
}
"#,
    );
    assert!(!text.contains("raw {"), "{text}");
}

#[test]
fn nested_loops_left_from_inside_get_labels() {
    // The inner loop (n1..n4) continues the outer one (n0) and leaves both for n6.
    let text = lift_proven(
        r#"#[derive(Default)]
struct V27Step3NestedExits {}

impl Object for V27Step3NestedExits {
    const NAME: &str = "V2.7 Step3 Nested Exits";
    const GUID: u32 = 0x7E00_0303;
}

impl V27Step3NestedExits {
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self) {
        raw {
            @n0:
            expr(my.attr[0] += 1) -> true: @n1, false: error;
            @n1:
            expr(my.attr[1] > 3) -> true: @n5, false: @n2;
            @n2:
            expr(my.attr[2] += 1) -> true: @n3, false: error;
            @n3:
            expr(my.attr[2] > 9) -> true: @n6, false: @n4;
            @n4:
            expr(my.attr[3] > 2) -> true: @n0, false: @n1;
            @n5:
            expr(my.attr[4] := 1) -> true: @n0, false: error;
            @n6:
            expr(my.attr[5] := 2) -> true: true, false: error;
        }
    }
}
"#,
    );
    assert!(!text.contains("raw {"), "{text}");
}

#[test]
fn a_tree_nested_past_64_levels_is_written_whole() {
    // `if c1 { if c2 { .. } x2 } x1`, 70 levels deep: past the clean structurer's depth.
    let depth = 70;
    let mut nodes = String::new();
    for i in 0..depth {
        let (yes, no) = (format!("@n{}", i + 1), format!("@x{i}"));
        nodes.push_str(&format!(
            "            @n{i}:\n            expr(my.attr[0] > {i}) -> true: {yes}, false: {no};\n"
        ));
    }
    nodes.push_str(&format!(
        "            @n{depth}:\n            expr(my.attr[1] := 1) -> true: @x{}, false: error;\n",
        depth - 1
    ));
    for i in (0..depth).rev() {
        let next = if i == 0 {
            "true".to_owned()
        } else {
            format!("@x{}", i - 1)
        };
        nodes.push_str(&format!(
            "            @x{i}:\n            expr(my.attr[2] += {}) -> true: {next}, false: error;\n",
            i + 1
        ));
    }
    let text = lift_proven(&format!(
        r#"#[derive(Default)]
struct V27Step3Deep {{}}

impl Object for V27Step3Deep {{
    const NAME: &str = "V2.7 Step3 Deep";
    const GUID: u32 = 0x7E00_0304;
}}

impl V27Step3Deep {{
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {{
        raw {{
{nodes}
        }}
    }}
}}
"#
    ));
    assert!(!text.contains("raw {"), "{text}");
    let deepest = text
        .lines()
        .map(|l| (l.len() - l.trim_start().len()) / 4)
        .max()
        .unwrap_or(0);
    assert!(deepest > 64, "{deepest}\n{text}");
    let formatted = sims_antics::v2::format_v2_source(&text).expect("fmt");
    assert_eq!(formatted, text);
}

/// Lifts a tree whose body is the raw `.air` `body`, asserting it is proven and idiomatic
/// with no raw code left, and that it reads `want`.
fn spelled(n: u16, attrs: &str, body: &str, want: &str) {
    // A raw block naming the neighborhood's scope counts as changing it.
    let ctx = if body.contains("scope(34,") {
        ", neighborhood: &mut Neighborhood"
    } else {
        ""
    };
    let text = lift_proven(&format!(
        r#"#[derive(Default)]
struct V27Step3Spelling{n} {{}}

impl Object for V27Step3Spelling{n} {{
    const NAME: &str = "V2.7 Step3 Spelling {n}";
    const GUID: u32 = 0x7E00_{n:04X};
}}

impl V27Step3Spelling{n} {{
    #[bhav(id = 4300{attrs})]
    fn t(&mut self{ctx}) {{
        raw {{
            {body}
        }}
    }}
}}"#
    ));
    assert!(!text.contains("raw {"), "{text}");
    assert!(crate::common::spells(&text, want), "want {want}\n{text}");
}

#[test]
fn scope_cells_get_their_names() {
    for (n, attrs, body, want) in [
        (
            0x0310,
            ", locals = 0",
            "temp[1] := scope(21, 65);",
            // v2.36: definition word 65 is named.
            "temp[1] = stack_obj.dynamic_sprite_count;",
        ),
        (
            0x0311,
            ", args = 2, locals = 0",
            "scope(22, 1) := temp[2];",
            "stack_obj.attr[p1] = temp[2];",
        ),
        (
            0x0312,
            ", locals = 0",
            "temp[3] := scope(34, 1);",
            "temp[3] = neighborhood.data[1];",
        ),
        (
            0x0313,
            ", locals = 0",
            "scope(36, 15) += 1;",
            "me.type_attr[15] += 1;",
        ),
        (
            0x0315,
            ", locals = 0",
            "temp[2] := bcon[5];",
            "temp[2] = bcon[5];",
        ),
    ] {
        spelled(n, attrs, body, want);
    }
}

#[test]
fn push_interaction_and_breakpoint_operands_get_their_spellings() {
    for (n, attrs, body, want) in [
        (
            0x0320,
            ", locals = 4",
            "push_interaction(menu: 7, object: 3, priority: 2, flags: 2, icon: 0);",
            "PushInteraction::new(7, local[3]).priority(PushPriority::Low).run()",
        ),
        (
            0x0321,
            ", locals = 1",
            "push_interaction(menu: 7, object: 0, priority: 2, flags: 3, icon: 0);",
            "PushInteraction::new(7, local[0]).priority(PushPriority::Low).icon(local[0]).run()",
        ),
        (
            0x0322,
            ", args = 2, locals = 0",
            "push_interaction(menu: 7, object: 1, priority: 2, flags: 0, icon: 2);",
            "PushInteraction::new(7, 1).priority(PushPriority::Low).pad(4, 2).run()",
        ),
        (
            0x0323,
            ", locals = 0",
            "temp[0] := 1; breakpoint(invalid_scope: 0xffff, index: -1) pad 0xff;",
            "Breakpoint::invalid_scope(0xffff, -1).pad(4, 0xff).pad(5, 0xff).pad(6, 0xff).pad(7, 0xff).run();",
        ),
        (
            0x0324,
            ", locals = 0",
            "temp[0] := 1; breakpoint() pad(4: 0x02);",
            "Breakpoint::new().pad(4, 0x02).run();",
        ),
    ] {
        spelled(n, attrs, body, want);
    }
}

#[test]
fn the_objects_own_person_words_and_motives_get_their_names() {
    // An object's own lifecycle block runs in its own context: a Sim tree names these
    // cells through its Sim argument instead.
    for (n, body, want) in [
        (0x0330, "scope(18, 3) := 1;", "me.person[3] = 1;"),
        (0x0331, "scope(14, 2) += 5;", "me.motive["),
    ] {
        let text = lift_proven(&format!(
            r#"#[derive(Default)]
struct V27Step3OwnCells{n} {{}}

impl Object for V27Step3OwnCells{n} {{
    const NAME: &str = "V2.7 Step3 Own Cells {n}";
    const GUID: u32 = 0x7E00_{n:04X};

    #[id(4300)]
    fn init(&mut self) {{
        raw {{
            {body}
        }}
    }}
}}"#
        ));
        assert!(!text.contains("raw {"), "{text}");
        assert!(crate::common::spells(&text, want), "want {want}\n{text}");
    }
}

#[test]
fn an_animation_handler_with_no_cleanup_writes_panic() {
    let source = r#"#[derive(Default)]
struct V27Step3HandlerPanic {}

impl Object for V27Step3HandlerPanic {
    const NAME: &str = "V2.7 Step3 Handler Panic";
    const GUID: u32 = 0x7E00_0332;
}

impl V27Step3HandlerPanic {
    #[bhav(id = 4300, locals = 0)]
    fn t(&mut self) -> bool {
        for event in Anim::new(1).events(1).event_param() {
            if event == 101 {
                self.attr[0] += 1;
            } else if self.attr[1] == 2 {
                panic!();
            }
        }
        return true;
    }
}
"#;
    let text = lift_proven(source);
    assert!(!text.contains("raw {"), "{text}");
    assert!(text.contains("panic!();"), "{text}");
}
