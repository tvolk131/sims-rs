//! Synthetic coverage for the v2 frame cells and inherited-context private calls.

use crate::v2_helpers::expand;
use sims_antics::{PackResolverConfig, compile_v2_source, v2};
use sims_formats::{behavior::Behavior, iff::Iff};

fn obj(members: &str) -> String {
    format!(
        "struct FramePrism {{\n    charge: i16,\n}}\n\nimpl Default for FramePrism {{\n    fn default() -> Self {{\n        Self {{\n            charge: 0,\n        }}\n    }}\n}}\n\nimpl Object for FramePrism {{\n    const NAME: &str = \"Frame Prism\";\n    const GUID: u32 = 0x7F40_0271;\n}}\n\nimpl FramePrism {{\n{members}\n}}\n"
    )
}

fn tree<'a>(air: &'a str, name: &str) -> &'a str {
    air.lines()
        .find(|l| l.starts_with("tree ") && l.contains(&format!("\"{name}\" ")))
        .and_then(|header| air[air.find(header)? + header.len()..].split_once("\n}\n"))
        .map(|(body, _)| body.trim_start_matches('\n'))
        .unwrap_or_else(|| panic!("tree {name} in:\n{air}"))
}

fn expect_err(members: &str, expected: &str) {
    let err = compile_v2_source(
        "refused.antics",
        &obj(members),
        &PackResolverConfig::default(),
    )
    .expect_err("expected a compile error");
    assert!(err.message.contains(expected), "{err}");
}

#[test]
fn me_cells_lower_to_my_cells_in_both_contexts() {
    let air = expand(
        "frame_cells.antics",
        &obj(r#"
    #[bhav]
    fn object_probe(&mut self) {
        me.person[9] = me.data[8];
        me.motive[3] = me.person[9];
        me.attr[2] = me.motive[3];
        self.charge = 5;
    }

    #[bhav]
    fn sim_probe(&mut self, actor: &mut Sim) {
        me.person[9] = actor.data[8];
        me.motive[3] = me.person[9];
        me.attr[2] = me.motive[3];
        self.charge = 5;
    }
"#),
    );
    let cells = "    my.person[9] := my.data[8];\n    my.motive[3] := my.person[9];\n    my.attr[2] := my.motive[3];\n";
    assert_eq!(
        tree(&air, "object_probe"),
        format!("{cells}    my.attr[0] := 5;\n    return true;")
    );
    assert_eq!(
        tree(&air, "sim_probe"),
        format!("{cells}    stack.attr[0] := 5;\n    return true;")
    );
}

#[test]
fn me_preserves_existing_handle_bindings() {
    // `actor_probe` binds `me` to a by-value `Sim`, a retired spelling (v3.0 keeps the name
    // `me` for the Actor context).
    let _legacy = sims_antics::v2::lift_syntax_scope();
    let air = expand(
        "bound_me.antics",
        &obj(r#"
    #[bhav]
    fn bound_probe(&mut self, me: ObjectId) {
        me.attr[2] = 8;
    }

    #[bhav]
    fn actor_probe(&mut self, me: Sim) {
        me.attr[2] = 8;
    }
"#),
    );
    assert!(tree(&air, "bound_probe").contains("stack_obj := param[0];"));
    assert!(tree(&air, "bound_probe").contains("stack.attr[2] := 8;"));
    assert_eq!(
        tree(&air, "actor_probe"),
        "    my.attr[2] := 8;\n    return true;"
    );
}

#[test]
fn both_callers_inherit_their_live_stack_object_with_no_wrapper() {
    let src = obj(r#"
    #[bhav(id = 4200)]
    fn object_probe(&mut self) {
        stack_obj = self.id;
        shared_probe(me)?;
    }

    #[bhav(id = 4201)]
    fn sim_probe(&mut self, actor: &mut Sim) {
        shared_probe(actor)?;
    }

    #[bhav(id = 4202)]
    fn shared_probe(me: &mut Actor) -> bool {
        stack_obj.attr[3] = me.data[4];
        stack_obj = me.slot[0];
        if stack_obj == 0 {
            return false;
        }
        return true;
    }
"#);
    let air = expand("inherited.antics", &src);
    let call = "    if !call 4202(temps) {\n        return error;\n    }\n    return true;";
    assert_eq!(
        tree(&air, "object_probe"),
        format!("    stack_obj := my.id;\n{call}")
    );
    assert_eq!(tree(&air, "sim_probe"), call);
    assert_eq!(
        tree(&air, "shared_probe"),
        "    stack.attr[3] := my.data[4];\n    stack_obj := my.slot[0];\n    if stack_obj == 0 {\n        return false;\n    }\n    return true;"
    );

    let compiled = compile_v2_source("inherited.antics", &src, &PackResolverConfig::default())
        .expect("compile");
    let iff = Iff::parse(compiled.iff_bytes).expect("IFF");
    let bhav = |id| {
        let chunk = iff.get(b"BHAV", id).expect("BHAV chunk");
        Behavior::parse(iff.data(chunk)).expect("BHAV")
    };
    for (id, call_index) in [(4200, 1), (4201, 0)] {
        let caller = bhav(id);
        assert_eq!(caller.locals, 0);
        assert_eq!(caller.instructions.len(), call_index + 1);
        let ins = &caller.instructions[call_index];
        assert_eq!((ins.opcode, ins.on_true, ins.on_false), (4202, 0xFE, 0xFD));
        assert_eq!(ins.operands, [0xFF; 8]);
    }
    let callee = bhav(4202);
    assert_eq!((callee.locals, callee.args), (0, 0));
    assert_eq!(callee.instructions[0].opcode, 2);
    assert_eq!(callee.instructions[0].operands, [3, 0, 4, 0, 0, 5, 1, 3]);
}

#[test]
fn inherited_tree_preserves_raw_layout_and_ordinary_abi() {
    let src = obj(r#"
    #[bhav(id = 4200)]
    fn cursor_step(me: &mut Actor, n: i16) -> bool {
        temp[0] = n;
        raw {
            local[0] := stack_obj;
            stack_obj := my.data[7];
            if local[0] == stack_obj { return false; }
        }
        return true;
    }
    #[bhav(id = 4201)]
    fn delegate_step(me: &mut Actor) {
        cursor_step(me, 3)?;
    }
"#);
    let air = expand("inherited_raw.antics", &src);
    assert_eq!(
        tree(&air, "cursor_step"),
        "    temp[0] := param[0];\n    local[0] := stack_obj;\n    stack_obj := my.data[7];\n    if local[0] == stack_obj { return false; }\n    return true;"
    );
    assert!(tree(&air, "delegate_step").contains("if !call 4200(3)"));
    let formatted = v2::format_v2_source(&src).expect("format inherited tree");
    assert_eq!(expand("inherited_raw.antics", &formatted), air);
    sims_antics_lint::lint_v2_source(&formatted, "inherited_raw.antics")
        .expect("lint inherited tree");
}

#[test]
fn rejects_unproven_frame_assumptions() {
    expect_err(
        "    #[bhav] fn a(&mut self, actor: &mut Sim) {\n        self.b();\n    }\n\n    #[bhav] fn b(&mut self) {}",
        "tree 'b' runs in the object's own context",
    );
    expect_err(
        "    #[bhav] fn a(&mut self) {\n        stack_obj = self.id;\n        self.b(stack_obj);\n    }\n\n    #[bhav] fn b(&mut self, actor: &mut Sim) {}",
        "tree 'b' runs in the Sim-on-object context",
    );
    expect_err(
        "    #[bhav] fn a(&mut self, actor: &mut Sim) {\n        self.b(stack_obj);\n    }\n\n    #[bhav] fn b(&mut self, actor: &mut Sim) {}",
        "tree 'b' expects the Sim handle as its first argument",
    );
    expect_err(
        "#[bhav()] fn a(me: &mut Actor) { self.charge = 1; }",
        "fn 'a', which takes 'me', depends on the caller's context",
    );
    expect_err(
        "#[bhav()] fn a(me: &mut Actor) { b(); } #[bhav] fn b(&mut self) {}",
        "fn 'a', which takes 'me', depends on the caller's context",
    );
    expect_err(
        "#[bhav()] fn a(me: &mut Actor, lot: &mut Lot) { destroy_self(); }",
        "fn 'a', which takes 'me', depends on the caller's context",
    );
    {
        // The retired `context = inherit` / `#[context(inherit)]` forms name these diagnostics.
        let _legacy = sims_antics::v2::lift_syntax_scope();
        expect_err(
            "#[bhav(context = inherit)] fn a(actor: Sim) {}",
            "'context = inherit' cannot declare a Sim parameter",
        );
        let src = obj("").replace(
            "0x7F40_0271;\n}",
            "0x7F40_0271;\n    #[context(inherit)] fn run(&mut self) {}\n}",
        );
        let err = compile_v2_source("refused.antics", &src, &PackResolverConfig::default())
            .expect_err("expected a compile error");
        assert!(
            err.message
                .contains("'#[context]' is not allowed on 'fn run'"),
            "{err}"
        );
    }
    expect_err(
        "#[bhav] fn a(&mut self) { me.person[256] = 0; }",
        "me.person index",
    );
    expect_err(
        "#[bhav] fn a(&mut self) { me.motive[16] = 0; }",
        "motive index 16 out of 0..16 range",
    );
}
