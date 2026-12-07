//! Unit tests of the MIR layer: the emitter, text <-> MIR round trips, the typed instruction
//! view, and the backend pipeline's frame facts.

use super::*;

#[test]
fn emitter_writes_events_and_rewinds_to_marks() {
    let mut em = Emitter::new();
    em.inst("let __a_1 = 0;");
    em.open_if("__a_1 == 0");
    let mark = em.mark();
    em.inst("return true;");
    assert_eq!(events_text(em.since(mark)), "return true;");
    em.truncate(mark);
    em.inst("return false;");
    em.close();
    assert_eq!(
        Finished::from_events(em.events()).text(),
        "    let __a_1 = 0;\n    if __a_1 == 0 {\n        return false;\n    }\n"
    );
    let tail_at = em.mark();
    em.inst("return true;");
    assert_eq!(events_text(&em.split_off(tail_at)), "return true;");
    // Trial lowering: take the events out, write elsewhere, put them back and append.
    let before = em.take();
    assert!(em.events().is_empty());
    em.inst("break;");
    let arm = em.take();
    em.set(before);
    em.append(arm);
    assert!(events_text(em.events()).ends_with("}\nbreak;"));
    // A `while true` header is the condition-free loop; blank instructions write nothing and
    // several lines write one instruction each.
    let mut em = Emitter::new();
    em.open_while(Some("l"), "true");
    em.inst("  \n");
    em.inst("x := 1;\ny := 2;");
    em.close();
    assert_eq!(
        Finished::from_events(em.events()).text(),
        "    'l: while true {\n        x := 1;\n        y := 2;\n    }\n"
    );
}

/// A raw block's lines become MIR events when each is a MIR line and they nest alone, and one raw
/// region otherwise: a one-line `if`, a dangling closer, or whitespace `.air` refuses, which the
/// region keeps for `.air` to read.
#[test]
fn raw_lines_are_events_or_one_region() {
    let mut em = Emitter::new();
    em.raw_lines(["  if x == 1 {", "", "y := 2;", "}  "], true);
    assert!(matches!(
        em.events(),
        [Event::If(_), Event::Inst(_), Event::End]
    ));
    // A node-graph line is one statement: an instruction outside the modelled subset.
    let mut em = Emitter::new();
    em.raw_lines(["@n0: x := 1 -> true: 1, false: 2;"], true);
    assert!(matches!(em.events(), [Event::Inst(_)]));
    assert!(!Finished::from_events(em.events()).modelled());
    for lines in [
        &["if x == 1 { return false; }"][..],
        &["}", "x := 1;"],
        &["'outer:\u{a0}{", "break 'outer;", "}"],
    ] {
        let mut em = Emitter::new();
        em.raw_lines(lines.iter().copied(), true);
        let [Event::Raw(region)] = em.events() else {
            panic!("one region: {lines:?}");
        };
        assert_eq!(region.line_count(), lines.len(), "{lines:?}");
        assert!(!Finished::from_events(em.events()).modelled(), "{lines:?}");
    }
}

/// A raw block left open into the next (an operand, a label, a comment, an unclosed brace) is
/// one region that does not read alone, and the body holding it is read whole; a block of
/// comments alone, or one ending a statement, reads alone.
#[test]
fn raw_blocks_left_open_read_with_the_whole_body() {
    for (lines, alone) in [
        (&["temp[0] := global"][..], false),
        (&["__slot5_x_0"], false),
        (&["/* comment;"], false),
        (&["if x == 1 {"], false),
        (&["}", "x := 1;"], false),
        (&["/* spacer */"], true),
        (&["[34];"], true),
        (&["if x == 1 { return false; }"], true),
        (&["else: temp[1] := 2;"], true),
    ] {
        let mut em = Emitter::new();
        em.inst("my.attr[0] := 1;");
        let reads_alone = RawRegion::new(lines.iter().copied()).reads_alone();
        assert_eq!(reads_alone, alone, "{lines:?}");
        em.raw_lines(lines.iter().copied(), reads_alone);
        em.inst("my.attr[1] := 2;");
        let body = Finished::from_events(em.events());
        let whole = matches!(body.stmts(), [Stmt::Raw(r)] if r.line_count() == lines.len() + 2);
        assert_eq!(whole, !alone, "{lines:?}");
    }
}

#[test]
fn bodies_round_trip_through_mir() {
    let body = "    let __x_1 = my.attr[0];\n    if __x_1 == 1 {\n        my.attr[1] := 2;\n    } else if __x_1 == 2 {\n        while __x_1 < 5 {\n            __x_1 += 1;\n        }\n    } else {\n        call \"a { b } -> c;\"(temps);\n    }\n    while true {\n        break;\n    }\n    return true;\n";
    let nodes = parse_body(body).expect("in the modelled subset");
    assert_eq!(nodes.len(), 4);
    assert!(matches!(&nodes[1], Stmt::If { arms, else_body: Some(_) } if arms.len() == 2));
    assert!(matches!(&nodes[2], Stmt::While { cond: None, .. }));
    let mut out = String::new();
    print_nodes(&nodes, 1, &mut out);
    assert_eq!(out, body);
}

#[test]
fn unmodelled_bodies_do_not_parse() {
    for body in [
        "    a: nop -> true;\n",
        "    x := 1; y := 2;\n",
        "    // comment\n    return true;\n",
        "    my.attr[0] := scope(25, 2);\n",
        "    if c {\n        return true;\n",
    ] {
        assert!(parse_body(body).is_none(), "{body:?}");
    }
}

#[test]
fn instructions_have_a_typed_view() {
    assert_eq!(
        classify("let __a_1 = my.attr[0];"),
        InstKind::Let {
            name: "__a_1",
            init: Some("my.attr[0]")
        }
    );
    assert_eq!(
        classify("let __b_2;"),
        InstKind::Let {
            name: "__b_2",
            init: None
        }
    );
    assert_eq!(
        classify("stack_obj := __self_obj;"),
        InstKind::Assign {
            lhs: "stack_obj",
            op: ":=",
            rhs: "__self_obj"
        }
    );
    assert_eq!(classify("return false;"), InstKind::Return);
    assert_eq!(classify("break;"), InstKind::Break(None));
    assert_eq!(classify("break 'outer;"), InstKind::Break(Some("outer")));
    assert_eq!(classify("continue;"), InstKind::Continue(None));
    assert_eq!(
        classify("continue 'outer;"),
        InstKind::Continue(Some("outer"))
    );
    assert_eq!(classify("dialog(\"x := 1\");"), InstKind::Other);
    assert_eq!(
        stack_obj_store("stack_obj := __saved_stack_obj;"),
        Some("__saved_stack_obj")
    );
}

#[test]
fn pipeline_applies_frame_facts() {
    let no_slots = BTreeMap::new();
    let no_origins = BTreeMap::new();
    let no_consts = BTreeMap::new();
    let no_names = BTreeSet::new();
    let mut consts = BTreeMap::new();
    consts.insert("K".to_owned(), "3".to_owned());
    consts.insert("D".to_owned(), "4".to_owned());
    let mut declared = BTreeSet::new();
    declared.insert("D".to_owned());
    let facts = FrameFacts {
        main_rules: false,
        fixed_frame: false,
        text_reads: TableLocals::Known(BTreeSet::new()),
        text_reads_besides_me: TableLocals::Known(BTreeSet::new()),
        keeps_exit_stack_obj: false,
        keep_layout: true,
        has_self_obj_local: true,
        pinned: false,
        raw_consts: &consts,
        raw_declared: &declared,
        has_slots: false,
        packed: false,
        pinned_locals: &no_slots,
        local_origins: &no_origins,
        min_locals: 0,
        option_aliases: &BTreeSet::new(),
        aliased: &std::cell::Cell::new(false),
    };
    // Layout kept: only the unread entry save goes; undeclared raw constants are prepended.
    let body = "    let __self_obj = stack_obj;\n    my.attr[0] := K;\n    return true;\n";
    assert_eq!(
        finish_body(Finished::from_text(body), &facts).text(),
        "    const K = 3;\n    my.attr[0] := K;\n    return true;\n"
    );
    // Text that may read any frame word only through a `$Me` name: with no named local to move,
    // the save still goes (its own word holds no source local).
    let facts = FrameFacts {
        text_reads: TableLocals::Unknown,
        raw_consts: &no_consts,
        raw_declared: &no_names,
        ..facts
    };
    assert_eq!(
        finish_body(Finished::from_text(body), &facts).text(),
        "    my.attr[0] := K;\n    return true;\n"
    );
    // A named local after the save would move down a word that text may read: the save stays.
    let moving =
        "    let __self_obj = stack_obj;\n    let x = 1;\n    my.attr[0] := x;\n    return true;\n";
    assert_eq!(
        finish_body(Finished::from_text(moving), &facts).text(),
        moving
    );
    // Text that may read the save's own word by number (`$Local:0`) keeps the save.
    let mut word_0 = BTreeSet::new();
    word_0.insert(0);
    let facts = FrameFacts {
        text_reads: TableLocals::Known(word_0.clone()),
        text_reads_besides_me: TableLocals::Known(word_0),
        ..facts
    };
    assert_eq!(finish_body(Finished::from_text(body), &facts).text(), body);
    // Text unbounded besides any `$Me` (or a frame whose layout is observable) keeps it too.
    let facts = FrameFacts {
        text_reads: TableLocals::Unknown,
        text_reads_besides_me: TableLocals::Unknown,
        ..facts
    };
    assert_eq!(finish_body(Finished::from_text(body), &facts).text(), body);
}

/// Renaming a variable leaves a label of the same spelling alone, as `idents` skips it.
#[test]
fn rename_skips_labels() {
    let mut map = BTreeMap::new();
    map.insert("__l_o_2".to_owned(), "x".to_owned());
    assert_eq!(
        rename_idents("__l_o_2 := 1; break '__l_o_2;", &map),
        "x := 1; break '__l_o_2;"
    );
    assert_eq!(idents("break '__l_o_2;"), ["break"]);
}

/// A padded comparison reads no last result, as its plain spelling does; anything that may
/// run a primitive still may.
#[test]
fn a_padded_comparison_reads_no_last_result() {
    let cond = |c: &str| {
        next_ignores_last_result(&[Stmt::If {
            arms: vec![(Cond::new(c), Vec::new())],
            else_body: None,
        }])
    };
    let while_ = |c: &str| {
        next_ignores_last_result(&[Stmt::While {
            cond: Some(Cond::new(c)),
            body: Vec::new(),
            label: None,
        }])
    };
    for c in [
        "my.attr[0] > 2",
        "expr(my.attr[0] > 2) pad(4: 0xff)",
        "!expr(temp[1] flag_test 3) pad 0x11",
    ] {
        assert!(cond(c), "{c}");
        assert!(while_(c), "{c}");
    }
    for c in [
        "expr(scope(33, 3) > 1) pad(4: 0xff)",
        "expr(my.attr[0] > 2) pad(4: 0xff) && test_object_type(guid: 1)",
        "expr(my.attr[0] > 2)",
        "expr(my.attr[0] > 2) pad(",
        "test_object_type(guid: 1)",
    ] {
        assert!(!cond(c), "{c}");
    }
}

/// `.air`'s `expr(..)` and `pad(..)` spell an Expression, not a call; what they wrap is read.
#[test]
fn expression_syntax_is_not_a_callee() {
    fn names(t: &str) -> Vec<&str> {
        callees(t).collect()
    }
    assert!(names("expr(my.attr[0] > 2) pad(4: 0xff)").is_empty());
    assert_eq!(names("!expr(scope(33, 3) > 1) pad 0x11"), ["scope"]);
    assert_eq!(
        names("test_object_type(guid: 1) pad(4: 1)"),
        ["test_object_type"]
    );
    assert!(!may_read_stack_obj("expr(my.attr[0] > 2) pad(4: 0xff)"));
    assert!(may_read_stack_obj("expr(stack.attr[0] > 2) pad(4: 0xff)"));
    assert!(!may_write_stack_obj("expr(my.attr[0] > 2) pad(4: 0xff)"));
    assert!(may_write_stack_obj("expr(stack_obj := 3)"));
    assert!(!may_write_temp("expr(temp[1] > 2) pad(4: 0xff)", 1));
    assert!(may_write_temp("expr(temp[1] := 2)", 1));
}

/// The frame reads over MIR nodes (each instruction and condition on its own typed tokens) give
/// what the same reads over the body read as one raw region (its text's tokens) give.
#[test]
fn typed_frame_reads_are_the_region_reads() {
    let bodies = [
        "    let __self_obj = stack_obj;\n    let __a_1 = 0;\n    __a_1 := my.attr[0];\n    \
         my.attr[1] := __a_1;\n    let __b_2 = my.attr[2];\n    my.attr[3] := __b_2;\n    \
         stack_obj := __self_obj;\n    return true;\n",
        "    let __self_obj = stack_obj;\n    let __v_x_0;\n    temp[0] := __v_x_0;\n    \
         call 300(temps);\n    return true;\n",
        "    let __self_obj = stack_obj;\n    my.attr[0] := stack.attr[1];\n    \
         stack_obj := __self_obj;\n    my.attr[2] := 1;\n    return true;\n",
        "    const G = 34;\n    const H = 7;\n    let x = global[H];\n    if x == 1 {\n        \
         my.attr[0] := global[G];\n    } else if x != 2 {\n        x := scope(6, 2);\n    } \
         else {\n        x := scope(5, H);\n    }\n    'l: while x != 9 {\n        x += 1;\n        \
         'b: {\n            break 'b;\n        }\n    }\n    return true;\n",
        "    let x = 1;\n    let y = x;\n    while true {\n        y := global[3];\n        \
         break;\n    }\n    my.attr[0] := \"text\";\n    return true;\n",
        "    let x = global[K];\n    let K = 2;\n    return true;\n",
        // A raw op whose operand list the line cuts short may read anything.
        "    if my.op 2 (0, 0, 0, 0, 0, 0, 0, 0 {\n    }\n",
        "    let o = stack_obj;\n    \
         push_interaction(menu: 0, object: 0, priority: 2, flags: 3, icon: o);\n    return true;\n",
        "",
    ];
    let mut consts = BTreeMap::new();
    consts.insert("K".to_owned(), "34".to_owned());
    for body in bodies {
        let nodes = parse_body(body).unwrap_or_else(|| panic!("a MIR body: {body}"));
        assert_eq!(print_body(&nodes), body, "the bodies are canonical");
        if body.is_empty() {
            continue;
        }
        // The same body read as one raw region: the region arms give the nodes' reads.
        let region = vec![Stmt::Raw(RawRegion::new(
            body.lines().map(str::trim).filter(|l| !l.is_empty()),
        ))];
        let (n, r) = (&nodes[..], &region[..]);
        assert_eq!(count_frame_locals(n), count_frame_locals(r), "{body}");
        for min in [0, 1, 9] {
            assert_eq!(frame_words(n, min), frame_words(r, min), "{body}");
        }
        for consts in [&BTreeMap::new(), &consts] {
            assert_eq!(
                may_read_global_34(n, consts),
                may_read_global_34(r, consts),
                "{body}"
            );
        }
        let mut slots = BTreeMap::new();
        for (i, name) in ["__a_1", "__b_2", "__v_x_0", "o", "x", "y", "K"]
            .iter()
            .enumerate()
        {
            slots.insert((*name).to_owned(), i + 1);
        }
        let placed = place_locals_nodes(&nodes, &slots).map(|n| print_body(&n));
        let placed_region = place_locals_nodes(&region, &slots).map(|n| {
            let [Stmt::Raw(region)] = n.as_slice() else {
                panic!("one region: {body}");
            };
            region.text().to_owned()
        });
        assert_eq!(
            placed.map(|t| t
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n")),
            placed_region,
            "{body}"
        );
    }
}
