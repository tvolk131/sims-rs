//! Strict and relaxed padding, and inline call arguments.

use super::*;

#[test]
fn strict_padding_vs_relax_padding_preserves_dirty_edith_bytes_or_cleans_them() {
    use sims_antics::encode::encode_bhav;
    use sims_antics::lift::format_bhav_labeled_air;

    // Grab (opcode 4) with dirty Edith padding bytes, followed by Refresh (opcode 7)
    // with dirty upper padding bytes, plus an Expression (opcode 2) with dirty byte 4.
    let orig = BhavChunk {
        id: 4096,
        label: "DirtyEdithPadding".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                opcode: 4, // Grab: ignores all 8 bytes in VM, dirty byte 7 = 0x99
                on_true: 1,
                on_false: 0xFF,
                operands: [0, 0, 0, 0, 0, 0, 0, 0x99],
            },
            Instruction {
                opcode: 7, // Refresh(target: 0, mode: 1) with dirty byte 5 = 0x55
                on_true: 2,
                on_false: 0xFD,
                operands: [0, 0, 1, 0, 0, 0x55, 0, 0],
            },
            Instruction {
                opcode: 2, // my.attr[0] := 3 with dirty byte 4 = 0x77
                on_true: 0xFE,
                on_false: 0xFD,
                operands: [0, 0, 3, 0, 0x77, 5, 0, 7],
            },
        ],
        trailing: Vec::new(),
    };

    // Strict padding: preserves dirty bytes with `pad` clauses while keeping structured `if`.
    let strict_src = match lift_bhav_structured_with_options(
        &orig,
        LiftOptions {
            strict_padding: true,
            annotate_comments: false,
        },
    ) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        strict_src.contains("if grab() pad(7: 0x99)")
            || strict_src.contains("if !grab() pad(7: 0x99)"),
        "{strict_src}"
    );
    assert!(
        strict_src.contains("refresh(target: 0, mode: 1) pad(5: 0x55);"),
        "{strict_src}"
    );
    assert!(
        strict_src.contains("expr(my.attr[0] := 3) pad 0x77;"),
        "{strict_src}"
    );
    assert!(!strict_src.contains("op 0x"), "{strict_src}");
    let re_strict = &compile_antics(&strict_src).unwrap().behaviors[&4096];
    let equiv = check_bhav_equivalent(&orig, re_strict, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "{equiv:?}\n{strict_src}"
    );

    // Labeled CFG under strict padding must round-trip 100% byte-for-byte!
    let strict_labeled = format_bhav_labeled_air(
        &orig,
        LiftOptions {
            strict_padding: true,
            annotate_comments: false,
        },
    );
    let re_strict_labeled = &compile_antics(&strict_labeled).unwrap().behaviors[&4096];
    assert_eq!(
        encode_bhav(re_strict_labeled).unwrap(),
        encode_bhav(&orig).unwrap()
    );

    // Relaxed padding: strips verified-ignored padding bytes, lifts to clean named primitives,
    // AND still verifies 100% trace-equivalent!
    let relaxed_src = match lift_bhav_structured_with_options(
        &orig,
        LiftOptions {
            strict_padding: false,
            annotate_comments: false,
        },
    ) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        !relaxed_src.contains("op 0x"),
        "relaxed padding should lift all 3 dirty instructions cleanly:\n{relaxed_src}"
    );
    assert!(
        relaxed_src.contains("if grab()") || relaxed_src.contains("if !grab()"),
        "{relaxed_src}"
    );
    assert!(
        relaxed_src.contains("refresh(target: 0, mode: 1);"),
        "{relaxed_src}"
    );
    assert!(relaxed_src.contains("my.attr[0] := 3;"), "{relaxed_src}");
    let re_relaxed = &compile_antics(&relaxed_src).unwrap().behaviors[&4096];
    let equiv = check_bhav_equivalent(&orig, re_relaxed, &EquivOptions::default());
    assert!(
        matches!(equiv, EquivResult::Equivalent { .. }),
        "expected Equivalent under --relax-padding, got {equiv:?}\nRelaxed:\n{relaxed_src}"
    );
}

#[test]
fn extended_inline_call_args_protected_in_relaxed_labeled_and_structured_lift() {
    use sims_antics::encode::encode_bhav;
    use sims_antics::lift::format_bhav_labeled_air_with_arities;
    use sims_antics_verify::check_bhav_equivalent_with_arities;

    // Node 0 calls private BHAV #4097 (7 args => needs 14 bytes: 8 from node 0 + 6 from node 1,
    // meaning bytes 0..2 of node 1's `notify_idle` operands carry argument 7!).
    // Node 1 is an unreachable `notify_idle` record with dirty byte 0 = 0x77 (arg 7 low byte).
    let orig = BhavChunk {
        id: 4096,
        label: "ExtendedArgs7".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                opcode: 4097,
                on_true: 0xFE,
                on_false: 0xFF,
                operands: [1, 0, 2, 0, 3, 0, 4, 0],
            },
            Instruction {
                opcode: 49, // NotifyIdle, unreachable as code, carries args 5..7 bytes!
                on_true: 0xFE,
                on_false: 0xFF,
                operands: [0x77, 0x00, 0, 0, 0, 0, 0, 0],
            },
        ],
        trailing: Vec::new(),
    };
    let arities_7 = BTreeMap::from([(4097u16, 7usize)]);
    let arities_4 = BTreeMap::from([(4097u16, 4usize)]);
    let relaxed = LiftOptions {
        strict_padding: false,
        annotate_comments: false,
    };

    // 1. Structured lifter rejects reordering when callee takes >4 args OR when callee
    //    arity is unknown and an unreachable record immediately follows the call.
    assert_eq!(
        lift_bhav_structured_with_arities(&orig, relaxed, Some(&arities_7)),
        StructuredLiftOutcome::UnsupportedHeaderOrTarget
    );
    assert_eq!(
        lift_bhav_structured_with_arities(&orig, relaxed, None),
        StructuredLiftOutcome::UnsupportedHeaderOrTarget
    );

    // 1b. Even when node 1 IS reachable (node 0 branches directly to node 1!), unknown-arity
    //     structured lifting must still fall back so neither branch targets nor operands of
    //     node 1 (which supply args 5-7!) can be rewritten.
    let reachable_ext = BhavChunk {
        instructions: vec![
            Instruction {
                opcode: 4097,
                on_true: 1,
                on_false: 0xFF,
                operands: [1, 0, 2, 0, 3, 0, 4, 0],
            },
            Instruction {
                opcode: 49, // NotifyIdle, REACHABLE as code AND carries args 5..7 bytes!
                on_true: 0xFE,
                on_false: 0xFD,
                operands: [0x77, 0x00, 0, 0, 0, 0, 0, 0],
            },
        ],
        ..orig.clone()
    };
    assert_eq!(
        lift_bhav_structured_with_arities(&reachable_ext, LiftOptions::default(), None),
        StructuredLiftOutcome::UnsupportedHeaderOrTarget
    );
    assert_eq!(
        lift_bhav_structured_with_arities(&reachable_ext, relaxed, None),
        StructuredLiftOutcome::UnsupportedHeaderOrTarget
    );

    // 2. Relaxed labeled-CFG preserves node 1's byte 0 (`0x77`) BOTH when arity is 7
    //    AND when arity is unknown (`None`), so arg 7 is NEVER zeroed!
    for maybe_arities in [Some(&arities_7), None] {
        let labeled = format_bhav_labeled_air_with_arities(&orig, relaxed, maybe_arities);
        let re = &compile_antics(&labeled).unwrap().behaviors[&4096];
        assert_eq!(
            encode_bhav(re).unwrap(),
            encode_bhav(&orig).unwrap(),
            "extended call argument record must stay byte-exact under --relax-padding:\n{labeled}"
        );
        let equiv = check_bhav_equivalent_with_arities(
            &orig,
            re,
            &EquivOptions::default(),
            Some(&arities_7),
        );
        assert!(
            matches!(equiv, EquivResult::Equivalent { .. }),
            "expected Equivalent for extended-arg labeled CFG, got {equiv:?}"
        );
    }

    // 3. When callee is known to take <=4 args, relaxed labeled-CFG is free to clean node 1!
    let cleaned = format_bhav_labeled_air_with_arities(&orig, relaxed, Some(&arities_4));
    assert!(
        cleaned.contains("notify_idle()"),
        "4-arg callee should allow relaxing unreachable notify_idle:\n{cleaned}"
    );

    // 4. CreateObject mode 8 with local byte 128 (`-128` signed) must NOT decode to `local: 128`
    //    and lowerer must reject `create_object(..., mode: 8, local: 128)`.
    let co_signed = BhavChunk {
        id: 4096,
        label: "CreateObjSignedLocal".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 200,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 42,
            on_true: 0xFE,
            on_false: 0xFF,
            operands: [0x11, 0x22, 0x33, 0x44, 8, 0, 128, 0],
        }],
        trailing: Vec::new(),
    };
    let co_lifted = match lift_bhav_structured_with_options(&co_signed, relaxed) {
        StructuredLiftOutcome::Lifted(s) => s,
        other => panic!("expected Lifted, got {other:?}"),
    };
    assert!(
        co_lifted.contains("op 0x002a"),
        "CreateObject mode 8 local byte 128 (signed -128) must stay raw op:\n{co_lifted}"
    );
    assert!(
            compile_antics(
                r#"tree 4096 "BadCo" (format: 0x8002, locals: 200) { create_object(0x11223344, mode: 8, flags: 0, local: 128); return true; }"#
            )
            .is_err(),
            "lowerer must reject create_object mode 8 with local >= 128"
        );
}
