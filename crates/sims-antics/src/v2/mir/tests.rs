//! Unit tests of the MIR layer: the emitter, text <-> MIR round trips, the typed instruction
//! view, and the backend pipeline's frame facts.

use super::*;

/// The lines `events` print as, joined by `\n`.
fn events_text(events: &[Event]) -> String {
    events
        .iter()
        .map(Event::line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn emitter_writes_events_and_rewinds_to_marks() {
    let mut em = Emitter::new();
    em.inst("let __a_1 = 0;");
    em.open_if("__a_1 == 0".into());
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
    em.open_while(Some("l"), Some("true".into()));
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

/// Each typed atom prints its spelling and reads (tokens, statements, condition, modelled) as
/// `.air` reads that spelling; a spelling given as text stays a `Text` atom, read as written.
#[test]
fn typed_atoms_read_as_their_spelling() {
    let insts = [
        (Inst::decl("x"), "let x;"),
        (Inst::let_("x", -7), "let x = -7;"),
        (Inst::let_("x", Opnd::stack_obj()), "let x = stack_obj;"),
        (
            Inst::let_("x", "stack.motive.fun"),
            "let x = stack.motive.fun;",
        ),
        (Inst::store("local[3]", "+=", 1), "local[3] += 1;"),
        (Inst::store("temp[1]", "flag_set", 4), "temp[1] flag_set 4;"),
        (
            Inst::store("global[4]", "-=", "bcon.Seats"),
            "global[4] -= bcon.Seats;",
        ),
        (
            Inst::set(Opnd::scope(25, 4), Opnd::int(4_000)),
            "scope(25, 4) := 4000;",
        ),
        (Inst::ret(Ret::Error), "return error;"),
        (Inst::jump("continue", Some("outer")), "continue 'outer;"),
        (Inst::prim("idle", vec![Opnd::int(30)]), "idle(30);"),
        (
            Inst::call(
                Call::new("animate")
                    .key("clip", 2)
                    .key("flags", Opnd::hex(0x20u8, 2)),
            ),
            "animate(clip: 2, flags: 0x20);",
        ),
        (
            Inst::call(Call::op(0x002c, [1, 2, 3, 0, 0, 0, 0, 0].map(Opnd::from))),
            "op 0x002c (1, 2, 3, 0, 0, 0, 0, 0);",
        ),
        (
            Inst::call(
                Call::new("expr")
                    .arg(Opnd::Raw("temp[0] += 1".into()))
                    .pad(Pad::Fill(2)),
            ),
            "expr(temp[0] += 1) pad 0x02;",
        ),
    ];
    for (inst, text) in insts {
        assert_eq!(inst.text(), text);
        assert!(inst.stmts().is_some(), "{text}");
        // A frame word by number, or a raw op, is outside the modelled subset.
        let slot = text.starts_with("scope(25") || text.starts_with("op ");
        assert_eq!(inst.modelled(), !slot, "{text}");
    }
    let conds = [
        (Cond::cmp("x", "==", 0), "x == 0"),
        (
            Cond::negate(Cond::cmp("temp[0]", ">=", "my.attr[3]")),
            "!temp[0] >= my.attr[3]",
        ),
        (
            Cond::cmp("stack_obj", "flag_test", "bcon.Flags"),
            "stack_obj flag_test bcon.Flags",
        ),
        (
            Cond::negate(Call::new("random").arg("x").arg(5)),
            "!random(x, 5)",
        ),
    ];
    for (cond, text) in conds {
        assert_eq!(cond.text(), text);
        assert!(cond.cond().is_some() && cond.modelled(), "{text}");
        assert_eq!(cond.swap_exits().swap_exits(), cond);
    }
    for text in ["x := 1;", "x  := 1;", "random(x,5);", "1 := 2;"] {
        let inst = Inst::new(text);
        assert!(matches!(inst.form(), InstForm::Text(_)), "{text}");
        assert_eq!(inst.text(), text);
    }
    assert!(Cond::new("f(x) == g(y)").as_call().is_none());
}

/// A typed rename and operand map spell what renaming the spelling spells, and keep the atom
/// typed; a call whose name or key the map names, and a `Text` atom, rename their spelling.
#[test]
fn typed_renames_match_the_spelling() {
    let map = BTreeMap::from([
        ("x".to_owned(), "__s1".to_owned()),
        ("flags".to_owned(), "f2".to_owned()),
    ]);
    let insts = [
        (Inst::let_("x", "y"), true),
        (Inst::let_("y", "x"), true),
        (Inst::store("x", "+=", Opnd::Raw("x + 1".into())), true),
        (Inst::store("my.attr[2]", ":=", "x"), true),
        (
            Inst::prim("random", vec![Opnd::of("x"), Opnd::int(5)]),
            true,
        ),
        (
            Inst::call(Call::new("relationship").key("flags", 4).key("value", "x")),
            false,
        ),
        (Inst::jump("break", Some("x")), true),
        (Inst::new("let x = f(x);"), false),
    ];
    for (inst, typed) in insts {
        let renamed = inst.rename(&map);
        assert_eq!(renamed.text(), rename_idents(inst.text(), &map), "{inst:?}");
        assert_eq!(
            typed,
            !matches!(renamed.form(), InstForm::Text(_)),
            "{inst:?}"
        );
    }
    let cond = Cond::negate(Cond::cmp("x", "<", "temp[x]"));
    assert_eq!(cond.rename(&map).text(), "!__s1 < temp[__s1]");
    // The pinned-slot placeholder reads as word 0 through the operand map.
    let pin = |o: &Opnd| (o == &Opnd::Raw("@pin@".into())).then(|| Opnd::int(0));
    let call = Inst::prim("push_interaction", vec![Opnd::Raw("@pin@".into())]);
    let unpinned = call.map_operands(&pin).expect("typed");
    assert_eq!(unpinned.text(), "push_interaction(0);");
    assert!(matches!(unpinned.form(), InstForm::Call(_)));
    assert!(Inst::new("f(@pin@);").map_operands(&pin).is_none());
    // A map naming a cell's root word or a keyword renames what `rename_idents` renames.
    for map in [
        BTreeMap::from([("temp".to_owned(), "local".to_owned())]),
        BTreeMap::from([("return".to_owned(), "r".to_owned())]),
    ] {
        for inst in [
            Inst::store("temp[0]", ":=", 1),
            Inst::ret(Ret::True),
            Inst::let_("x", "temp[2]"),
        ] {
            let renamed = inst.rename(&map);
            assert_eq!(renamed.text(), rename_idents(inst.text(), &map), "{inst:?}");
        }
        let cond = Cond::cmp("temp[0]", "<", 1);
        assert_eq!(cond.rename(&map).text(), rename_idents(cond.text(), &map));
    }
}

/// A primitive's out-operand is found from its typed operands: the written cell, the call
/// without it, and the exits that store.
#[test]
fn out_operands_read_typed_calls() {
    let call = |text: &str| Inst::new(text).as_call().cloned().expect("a call");
    let (rest, exit) = out_operand_write(&call("random(x, 5);"), "x").expect("writes x");
    assert_eq!(
        (rest.text().as_str(), exit),
        ("random(, 5)", WriteExit::Both)
    );
    // A range that may name a word pointer redirects the draw.
    assert!(out_operand_write(&call("random(x, global[3]);"), "x").is_none());
    assert!(
        out_operand_write_with(&call("random(x, temp[1]);"), "x", DrawRanges::Literal).is_none()
    );
    let (rest, exit) =
        out_operand_write(&call("animate(clip: 2, flags: 0x20, local: x);"), "x").expect("x");
    assert_eq!(
        (rest.text().as_str(), exit),
        ("animate(clip: 2, flags: 0x20)", WriteExit::False)
    );
    let rel = "relationship(stack_obj, 1, value: value, flags: 0x1);";
    let (rest, exit) = out_operand_write(&call(rel), "value").expect("writes value");
    assert_eq!(rest.text(), "relationship(stack_obj, 1, flags: 0x1)");
    assert_eq!(exit, WriteExit::True);
    assert!(out_operand_write(&call("relationship(a, value: x, flags: 4);"), "x").is_none());
    let cond = Cond::new("!random(x, 5)");
    assert_eq!(
        cond.as_call().map(|(not, c)| (not, c.name.to_string())),
        Some((true, "random".to_owned()))
    );
}

/// A line parsed alone keeps its own spans: line 1 at its first token, the condition's
/// column past no `if `.
#[test]
fn lines_parse_alone_with_their_own_spans() {
    let stmts = super::stmts_alone("x := 1;\n  temp[0] := 2;").expect("parses");
    let spans: Vec<_> = stmts
        .iter()
        .map(|s| match s {
            crate::ast::Stmt::Assign { span, .. } => *span,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        spans,
        [crate::error::Span::new(1, 1), crate::error::Span::new(2, 3)]
    );
    match super::cond_alone("temp[0] == 1") {
        Some(crate::ast::Condition::Compare { span, .. }) => {
            assert_eq!(span, crate::error::Span::new(1, 1));
        }
        other => panic!("{other:?}"),
    }
    assert!(super::cond_alone("x == 1 { }").is_none());
    assert!(super::stmts_alone("x := ;").is_none());
}

/// Review regressions: a spelling the typed forms do not read as `.air` does stays a `Text`
/// atom, whose call the passes still read however it is spaced.
#[test]
fn atoms_read_as_air_reads_them() {
    // `.air` refuses a statement that starts with a literal, though `1 := 2;` prints back.
    let lit = Inst::new("1 := 2;");
    assert!(matches!(lit.form(), InstForm::Text(_)));
    assert_eq!(lit.stmts(), None);
    // `flags:4` is a keyed argument, not a positional one: flag 4 reads `x`, so no write.
    let rel = Inst::new("relationship(flags:4, value: x);");
    assert!(matches!(rel.form(), InstForm::Text(_)));
    let call = rel.as_call().expect("a call");
    assert_eq!(call.keyed_arg("flags").and_then(Opnd::literal), Some(4));
    assert!(out_operand_write(call, "x").is_none());
    let rel = Inst::new("relationship(stack_obj, 1, value:x, flags:0x1);");
    let (_, exit) = out_operand_write(rel.as_call().expect("a call"), "x").expect("writes x");
    assert_eq!(exit, WriteExit::True);
    // Unspaced arguments are still a definite write.
    let random = Inst::new("random(x,5);");
    assert!(matches!(random.form(), InstForm::Text(_)));
    let (_, exit) = out_operand_write(random.as_call().expect("a call"), "x").expect("writes x");
    assert_eq!(exit, WriteExit::Both);
    let cond = Cond::new("! random(x,5)");
    assert_eq!(
        cond.as_call().map(|(not, c)| (not, c.args.len())),
        Some((true, 2))
    );
    assert!(
        Inst::new("random(x, 5) -> true: 3, false: 3;")
            .as_call()
            .is_none()
    );
    // A field after `.` names no range word: only `global[N]` and `scope(..)` take the draw.
    for (range, takes) in [
        ("bcon.scope", false),
        ("bcon.global", false),
        ("global[3]", true),
        ("scope(6, 2)", true),
        ("temp[1]", false),
    ] {
        assert_eq!(range_may_take_draw(&Opnd::of(range)), takes, "{range}");
    }
}

/// A raw call compiles the same however `.air` spaces it: `random( __v_a_0, 2)` defines
/// `__v_a_0` as `random(__v_a_0, 2)` does, so neither keeps an entry save for it. (Before 5C-2
/// the spaced spelling read as a typed call with a ` __v_a_0` operand and kept the save.)
#[test]
fn raw_call_spacing_compiles_the_same() {
    use crate::v2::{compile_expanded_v2_object, expand_v2_source_to_objects};
    let compile = |call: &str| {
        let source = format!(
            r#"#[derive(Default)]
struct Spaced {{}}

impl Object for Spaced {{
    const NAME: &str = "Spaced";
    const GUID: u32 = 0x0010_0002;
}}

impl Spaced {{
    #[bhav(id = 4300)]
    fn a(&mut self, sim: &mut Sim, world: &mut World) {{
        let a: i16;
        stack_obj = sim.container;
        raw {{
            {call}
            temp[1] := __v_a_0;
        }}
    }}
}}
"#
        );
        let mut objs =
            expand_v2_source_to_objects("spaced", &source, &Default::default()).expect("expands");
        let obj = compile_expanded_v2_object(objs.remove(0)).expect("compiles");
        let bhav = &obj.behaviors[&4300];
        (obj.iff_bytes, bhav.instructions.len())
    };
    let (spaced, spaced_len) = compile("random( __v_a_0, 2);");
    let (plain, plain_len) = compile("random(__v_a_0, 2);");
    assert_eq!(spaced, plain);
    assert_eq!((spaced_len, plain_len), (3, 3));
}

#[test]
fn statement_lines_split_join_and_keep_strings() {
    let code = "let __a_1 =\n    2;  if __a_1 == 2 { x = 1; } // note\n} else {\nprint(\"a; b { // }\");\n}";
    assert_eq!(
        statement_lines(code, false),
        [
            "let __a_1 = 2;",
            "if __a_1 == 2 {",
            "x = 1;",
            "}",
            "} else {",
            "print(\"a; b { // }\");",
            "}",
        ]
    );
    assert_eq!(
        statement_lines("}\nelse { y = 2; }", false),
        ["} else {", "y = 2;", "}"]
    );
}

/// The entry-save analysis reads a body line by line (`per_line`): a comment or label line is
/// not joined onto the next statement, an unspaced `{` gets its space, and a statement split
/// over lines stays split, as the analysis always read it.
#[test]
fn statement_lines_per_line_keeps_line_ends() {
    let code = "# note\nlocal x;\n@mark:\nlet y;\nif temp[0] == 0{ a(); } else{\nlet z =\n1;\n}";
    assert_eq!(
        statement_lines(code, true),
        [
            "# note",
            "local x;",
            "@mark:",
            "let y;",
            "if temp[0] == 0 {",
            "a();",
            "} else {",
            "let z =",
            "1;",
            "}",
        ]
    );
    assert_eq!(
        statement_lines(code, false)[..2],
        ["# note local x;", "@mark: let y;"]
    );
}
