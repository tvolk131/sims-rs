//! Wave 5D-3 of the behavioral live checker (`docs/decisions/
//! 20261207-antics-v3-1-wave5d3-me-is-person.md`): once a path has seen the running
//! object be a person, reading its person data words `0..80` (scope 18) is pure until
//! the next event. The first read is one `RequirePerson` event, whatever the word, except
//! word 37, which `sims-vm` may mark unknown (`routing.unknown_words`) and so stays a
//! read event that names it.
//!
//! Each rewrite the checker proves is also run in `sims-vm`, on a person with many
//! values of the words read and on an object that is not a person; each rewrite it
//! must reject is shown to differ in `sims-vm` where the VM can.

use crate::equiv_helpers::{
    assert_equivalent, assert_not_equivalent, behavioral, expr, live_with, prim, tree,
};
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{EquivResult, LiveOptions};
use sims_formats::behavior::Instruction;

const T: u8 = 0xFE;
const F: u8 = 0xFF;

// Expression scopes.
const LIT: u8 = 7;
const TEMP: u8 = 8;
const PARAM: u8 = 9;
const LOCAL: u8 = 25;
const PERSON: u8 = 18;
const STACK_PERSON: u8 = 19;
const MOTIVE: u8 = 14;

// Expression operators.
const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;

/// Person data word 37, the routing side (`sim.route_side`), which Go To Routing Slot
/// may leave unknown.
const ROUTE_SIDE: i16 = 37;

/// The values of a person word the `sims-vm` runs try.
const WORD_VALUES: [i16; 10] = [0, 1, 2, 4, 8, 16, 32, 64, 128, -1];

/// Strict (non-behavioral) live options.
fn strict() -> LiveOptions {
    LiveOptions::default()
}

fn is_counterexample(result: &EquivResult) -> bool {
    matches!(result, EquivResult::Counterexample { .. })
}

fn is_equivalent(result: &EquivResult) -> bool {
    matches!(result, EquivResult::Equivalent { .. })
}

/// Asserts the behavioral relation proves `a` and `b` equivalent and the strict one,
/// which keeps every person read an event, does not.
#[track_caller]
fn assert_behavioral_only(name: &str, a: &BhavChunk, b: &BhavChunk) {
    let result = live_with(a, b, &behavioral());
    assert!(
        is_equivalent(&result),
        "{name} (behavioral): expected Equivalent, got {result:?}"
    );
    let result = live_with(a, b, &strict());
    assert!(
        !is_equivalent(&result),
        "{name} (strict): expected not Equivalent, got {result:?}"
    );
}

/// Asserts the behavioral relation does not prove `a` and `b` equivalent.
#[track_caller]
fn assert_rejected(name: &str, a: &BhavChunk, b: &BhavChunk) {
    let result = live_with(a, b, &behavioral());
    assert!(
        !is_equivalent(&result),
        "{name}: expected not Equivalent, got {result:?}"
    );
}

/// `slot := match sim.word { 1 => 0, 4 => 2, 16 => 4, 64 => 6, _ => 0 }` into `dst`,
/// as the lifter lowers it (a chain of `==` tests), with or without the `1 => 0` arm.
fn route_side_match(word: i16, dst: (u8, i16), with_first_arm: bool) -> BhavChunk {
    let arms: &[(i16, i16)] = if with_first_arm {
        &[(1, 0), (4, 2), (16, 4), (64, 6)]
    } else {
        &[(4, 2), (16, 4), (64, 6)]
    };
    let n = arms.len();
    let mut nodes = Vec::new();
    for (i, &(value, _)) in arms.iter().enumerate() {
        // Test i jumps to its assignment at n + i, or on to the next test (the last
        // one to the default at 2n).
        let next = if i + 1 == n { 2 * n } else { i + 1 };
        nodes.push(expr(
            (PERSON, word),
            EQ,
            (LIT, value),
            (n + i) as u8,
            next as u8,
        ));
    }
    for &(_, slot) in arms {
        nodes.push(expr(dst, SET, (LIT, slot), T, F));
    }
    nodes.push(expr(dst, SET, (LIT, 0), T, F));
    tree(4097, 0, 1, nodes)
}

// ---------------------------------------------------------------------------------
// The DiningChairs route-side match
// ---------------------------------------------------------------------------------

/// Dropping the redundant `1 => 0` arm turns one read of `sim.route_side` into up to
/// four when it is 1. The behavioral relation proves the two equivalent, for word 37
/// (a read event that names it, then pure re-reads) and for other words (one
/// `RequirePerson`), into a temp or a local.
#[test]
fn dropping_a_redundant_match_arm_is_proved() {
    for word in [ROUTE_SIDE, 12, 0, 79] {
        for dst in [(TEMP, 1), (LOCAL, 0)] {
            let a = route_side_match(word, dst, true);
            let b = route_side_match(word, dst, false);
            assert_behavioral_only(&format!("word {word} into {dst:?}"), &a, &b);
        }
    }
}

/// The two matches run the same in `sims-vm`: on a person, for every route side tried,
/// and on an object that is not a person, where both fault at the first read.
#[test]
fn dropping_a_redundant_match_arm_agrees_in_sims_vm() {
    for word in [ROUTE_SIDE, 12] {
        let a = route_side_match(word, (TEMP, 1), true);
        let b = route_side_match(word, (TEMP, 1), false);
        for value in WORD_VALUES {
            let me = vm::Me::person_with(word, value);
            let (ra, rb) = (vm::run(&a, &[], &me), vm::run(&b, &[], &me));
            assert_eq!(ra, rb, "word {word} = {value}");
            assert!(!ra.faulted(), "word {word} = {value}: {ra:?}");
        }
        let expected = |v: i16| match v {
            4 => 2,
            16 => 4,
            64 => 6,
            _ => 0,
        };
        for value in WORD_VALUES {
            let me = vm::Me::person_with(word, value);
            assert_eq!(vm::run(&b, &[], &me).temp(1), expected(value));
        }
        let (ra, rb) = (
            vm::run(&a, &[], &vm::Me::NotPerson),
            vm::run(&b, &[], &vm::Me::NotPerson),
        );
        assert!(ra.faulted(), "{ra:?}");
        assert_eq!(ra, rb);
    }
    // With word 37 unknown, both fail at the first read too.
    let a = route_side_match(ROUTE_SIDE, (TEMP, 1), true);
    let b = route_side_match(ROUTE_SIDE, (TEMP, 1), false);
    let me = vm::Me::Person {
        words: 256,
        set: vec![(ROUTE_SIDE, 1)],
        unknown: vec![ROUTE_SIDE],
    };
    let (ra, rb) = (vm::run(&a, &[], &me), vm::run(&b, &[], &me));
    assert!(ra.faulted(), "{ra:?}");
    assert_eq!(ra, rb);
}

// ---------------------------------------------------------------------------------
// Pure re-reads
// ---------------------------------------------------------------------------------

/// Pairs the behavioral relation proves: repeated person reads merge within an event
/// window, across branches, in any order of words other than 37.
fn pure_person_pairs() -> Vec<(&'static str, BhavChunk, BhavChunk)> {
    vec![
        (
            "a word read on both branches",
            tree(
                4097,
                1,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 12), 1, F),
                    expr((PARAM, 0), EQ, (LIT, 0), 2, 3),
                    expr((TEMP, 1), SET, (PERSON, 12), 4, F),
                    expr((TEMP, 1), SET, (PERSON, 12), 4, F),
                    expr((TEMP, 2), SET, (PERSON, 13), T, F),
                ],
            ),
            tree(
                4097,
                1,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 12), 1, F),
                    expr((PARAM, 0), EQ, (LIT, 0), 2, 2),
                    expr((TEMP, 1), SET, (TEMP, 0), 3, F),
                    expr((TEMP, 2), SET, (PERSON, 13), T, F),
                ],
            ),
        ),
        (
            "two words read in either order",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 38), 1, F),
                    expr((TEMP, 1), SET, (PERSON, 12), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), SET, (PERSON, 12), 1, F),
                    expr((TEMP, 0), SET, (PERSON, 38), T, F),
                ],
            ),
        ),
        (
            "a dummy comparison after a read",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 5), 1, F),
                    expr((PERSON, 6), EQ, (PERSON, 5), 2, 2),
                    expr((TEMP, 1), SET, (LIT, 1), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 5), 1, F),
                    expr((TEMP, 1), SET, (LIT, 1), T, F),
                ],
            ),
        ),
        (
            "word 37 re-read after a pure read of another word",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, ROUTE_SIDE), 1, F),
                    expr((TEMP, 1), SET, (PERSON, 12), 2, F),
                    expr((TEMP, 2), SET, (PERSON, ROUTE_SIDE), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, ROUTE_SIDE), 1, F),
                    expr((TEMP, 1), SET, (PERSON, 12), 2, F),
                    expr((TEMP, 2), SET, (TEMP, 0), T, F),
                ],
            ),
        ),
        (
            "a word re-read after a temp write and arithmetic",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 40), 1, F),
                    expr((TEMP, 3), ADD, (LIT, 2), 2, F),
                    expr((TEMP, 1), SET, (PERSON, 40), 3, F),
                    expr((TEMP, 1), ADD, (PERSON, 41), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, 40), 1, F),
                    expr((TEMP, 3), ADD, (LIT, 2), 2, F),
                    expr((TEMP, 1), SET, (TEMP, 0), 3, F),
                    expr((TEMP, 1), ADD, (PERSON, 41), T, F),
                ],
            ),
        ),
    ]
}

#[test]
fn person_reads_merge_within_an_event_window() {
    for (name, a, b) in pure_person_pairs() {
        assert_behavioral_only(name, &a, &b);
    }
}

/// The merged pairs run the same in `sims-vm` on people with varied words, and fault
/// the same way on an object that is not a person.
#[test]
fn person_reads_merge_in_sims_vm() {
    for (name, a, b) in pure_person_pairs() {
        for (i, &value) in WORD_VALUES.iter().enumerate() {
            let set: Vec<(i16, i16)> = [5, 6, 12, 13, ROUTE_SIDE, 38, 40, 41]
                .iter()
                .enumerate()
                .map(|(k, &w)| (w, value.wrapping_add(k as i16 * (i as i16 - 3))))
                .collect();
            let me = vm::Me::Person {
                words: 256,
                set,
                unknown: Vec::new(),
            };
            for arg in [0, 1] {
                let (ra, rb) = (vm::run(&a, &[arg], &me), vm::run(&b, &[arg], &me));
                assert!(!ra.faulted(), "{name}: {ra:?}");
                assert_eq!(ra, rb, "{name}: value {value}, arg {arg}");
            }
        }
        let (ra, rb) = (
            vm::run(&a, &[0], &vm::Me::NotPerson),
            vm::run(&b, &[0], &vm::Me::NotPerson),
        );
        assert!(ra.faulted(), "{name}: {ra:?}");
        assert_eq!(ra, rb, "{name}: not a person");
    }
}

// ---------------------------------------------------------------------------------
// Where person reads must stay apart
// ---------------------------------------------------------------------------------

/// Dropping every read of a word: on an object that is not a person, the first tree
/// faults and the second does not.
#[test]
fn dropping_every_person_read_is_rejected() {
    for word in [ROUTE_SIDE, 12, 0] {
        let a = tree(
            4097,
            0,
            0,
            vec![
                expr((PERSON, word), EQ, (PERSON, word), 1, 1),
                expr((TEMP, 1), SET, (LIT, 5), T, F),
            ],
        );
        let b = tree(4097, 0, 0, vec![expr((TEMP, 1), SET, (LIT, 5), T, F)]);
        assert_rejected(&format!("dummy compare of word {word}"), &a, &b);
        assert_not_equivalent(&live_with(&a, &b, &strict()));
        let (ra, rb) = (
            vm::run(&a, &[], &vm::Me::NotPerson),
            vm::run(&b, &[], &vm::Me::NotPerson),
        );
        assert!(ra.faulted() && !rb.faulted(), "{ra:?} vs {rb:?}");
        // Dropping the read of the match: the default arm alone.
        let a = route_side_match(word, (TEMP, 1), false);
        let b = tree(4097, 0, 1, vec![expr((TEMP, 1), SET, (LIT, 0), T, F)]);
        assert_rejected(&format!("match on word {word} dropped"), &a, &b);
    }
}

/// Words 80 and up stay events: an older save holds 80 person words
/// (`memory.rs:424`), and `sims-vm` fails reading word 80 of such a person.
#[test]
fn person_words_from_80_stay_events() {
    let twice = |word: i16| {
        (
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, word), 1, F),
                    expr((TEMP, 1), SET, (PERSON, word), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, word), 1, F),
                    expr((TEMP, 1), SET, (TEMP, 0), T, F),
                ],
            ),
        )
    };
    for word in [80, 100, 255, 256, -1] {
        let (a, b) = twice(word);
        assert_rejected(&format!("word {word} read twice"), &a, &b);
    }
    let (a, b) = twice(79);
    assert_equivalent(&live_with(&a, &b, &behavioral()));
    // Another person's words (scope 19) and motives (scope 14, whose read fails on a
    // value an x87 conversion cannot take, `memory.rs:790`) stay events too.
    for scope in [STACK_PERSON, MOTIVE] {
        let a = tree(
            4097,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (scope, 3), 1, F),
                expr((TEMP, 1), SET, (scope, 3), T, F),
            ],
        );
        let b = tree(
            4097,
            0,
            0,
            vec![
                expr((TEMP, 0), SET, (scope, 3), 1, F),
                expr((TEMP, 1), SET, (TEMP, 0), T, F),
            ],
        );
        assert_rejected(&format!("scope {scope} read twice"), &a, &b);
    }
    // In sims-vm, a person with 80 words reads word 79 and fails on word 80.
    let me = vm::Me::Person {
        words: 80,
        set: vec![(79, 9)],
        unknown: Vec::new(),
    };
    let (a79, _) = twice(79);
    let run = vm::run(&a79, &[], &me);
    assert!(!run.faulted() && run.temp(1) == 9, "{run:?}");
    let (a80, _) = twice(80);
    assert!(vm::run(&a80, &[], &me).faulted());
}

/// Word 37 is the one word `sims-vm` may leave unknown, so its first read names it:
/// reading it before or after another word is not the same, and when it is unknown,
/// `sims-vm` fails at it with the other word read or not.
#[test]
fn word_37_keeps_its_own_read_event() {
    let a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (PERSON, ROUTE_SIDE), 1, F),
            expr((TEMP, 1), SET, (PERSON, 38), T, F),
        ],
    );
    let b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (PERSON, 38), 1, F),
            expr((TEMP, 0), SET, (PERSON, ROUTE_SIDE), T, F),
        ],
    );
    assert_rejected("word 37 and 38 swapped", &a, &b);
    let me = vm::Me::Person {
        words: 256,
        set: vec![(ROUTE_SIDE, 3), (38, 7)],
        unknown: vec![ROUTE_SIDE],
    };
    let (ra, rb) = (vm::run(&a, &[], &me), vm::run(&b, &[], &me));
    assert!(ra.faulted() && rb.faulted(), "{ra:?} vs {rb:?}");
    assert_ne!(ra, rb, "the second tree wrote temp 1 before failing");
    // Known, the two agree.
    let me = vm::Me::person_with(ROUTE_SIDE, 3);
    assert_eq!(vm::run(&a, &[], &me), vm::run(&b, &[], &me));
    // Word 37 read after a check by another word still reads it as an event: dropping
    // that read is rejected.
    let a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (PERSON, 38), 1, F),
            expr((PERSON, ROUTE_SIDE), EQ, (PERSON, ROUTE_SIDE), 2, 2),
            expr((TEMP, 2), SET, (LIT, 1), T, F),
        ],
    );
    let b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 1), SET, (PERSON, 38), 1, F),
            expr((TEMP, 2), SET, (LIT, 1), T, F),
        ],
    );
    assert_rejected("word 37 read dropped after word 38", &a, &b);
    let (ra, rb) = (
        vm::run(&a, &[], &me_unknown()),
        vm::run(&b, &[], &me_unknown()),
    );
    assert!(ra.faulted() && !rb.faulted(), "{ra:?} vs {rb:?}");
}

fn me_unknown() -> vm::Me {
    vm::Me::Person {
        words: 256,
        set: Vec::new(),
        unknown: vec![ROUTE_SIDE],
    }
}

/// A person word re-read after a write to scope 18, a primitive, or a Random draw does
/// not take the value read before it.
#[test]
fn person_reads_stay_apart_across_events() {
    let random = {
        let mut ops = [0u8; 8];
        ops[0..2].copy_from_slice(&4i16.to_le_bytes());
        ops[2..4].copy_from_slice(&u16::from(TEMP).to_le_bytes());
        ops[4..6].copy_from_slice(&10i16.to_le_bytes());
        ops[6..8].copy_from_slice(&u16::from(LIT).to_le_bytes());
        prim(8, ops, 0, 0)
    };
    let reread = |between: Instruction, word: i16| {
        let mut a = vec![expr((TEMP, 0), SET, (PERSON, word), 1, F)];
        let mut b = a.clone();
        let mut ins = between;
        ins.on_true = 2;
        ins.on_false = 2;
        a.push(ins.clone());
        b.push(ins);
        a.push(expr((TEMP, 1), SET, (PERSON, word), T, F));
        b.push(expr((TEMP, 1), SET, (TEMP, 0), T, F));
        (tree(4097, 1, 0, a), tree(4097, 1, 0, b))
    };
    for word in [12, ROUTE_SIDE] {
        let cases = vec![
            (
                "a write to the word",
                expr((PERSON, word), SET, (PARAM, 0), 0, 0),
            ),
            (
                "a write to another word",
                expr((PERSON, 13), SET, (PARAM, 0), 0, 0),
            ),
            (
                "a write to another person's word",
                expr((STACK_PERSON, word), SET, (PARAM, 0), 0, 0),
            ),
            ("a primitive", prim(23, [1, 0, 0, 0, 0, 0, 0, 0], 0, 0)),
            ("a Random draw", random.clone()),
        ];
        for (name, between) in cases {
            let (a, b) = reread(between, word);
            assert_rejected(&format!("word {word}, {name}"), &a, &b);
        }
        // In sims-vm, the write changes what the re-read sees.
        let (a, b) = reread(expr((PERSON, word), SET, (PARAM, 0), 0, 0), word);
        let me = vm::Me::person_with(word, 5);
        let (ra, rb) = (vm::run(&a, &[9], &me), vm::run(&b, &[9], &me));
        assert_eq!((ra.temp(1), rb.temp(1)), (9, 5));
    }
}

/// A primitive operand that names a person word is not a pure read, even once the path
/// has seen a person: Relationship (26) resolves its value operand with write intent
/// (`relationship.rs:179`), and with that intent words 68, 74, 77, 81 and 84 queue
/// indicator refreshes or release portraits (`memory.rs:146`, `memory.rs:158`). So
/// taking the value from the person word or from a temp holding it stay apart, and in
/// `sims-vm`, with a stack object that is not a person, only the first queues my date
/// indicator.
#[test]
fn primitive_operands_naming_person_words_stay_opaque() {
    let relationship = |scope: u8, idx: i16| {
        let mut ops = [0u8, 0, 4, 0, scope, 0, 0, 0];
        ops[6..8].copy_from_slice(&idx.to_le_bytes());
        prim(26, ops, T, F)
    };
    for word in [77, 81, 68, 12] {
        let read_then = |src: (u8, i16)| {
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (PERSON, word), 1, F),
                    relationship(src.0, src.1),
                ],
            )
        };
        let (a, b) = (read_then((PERSON, word)), read_then((TEMP, 0)));
        assert_rejected(&format!("Relationship value from word {word}"), &a, &b);
    }
    let a = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (PERSON, 77), 1, F),
            relationship(PERSON, 77),
        ],
    );
    let b = tree(
        4097,
        0,
        0,
        vec![
            expr((TEMP, 0), SET, (PERSON, 77), 1, F),
            relationship(TEMP, 0),
        ],
    );
    let me = vm::Me::person_with(77, 5);
    let (ra, rb) = (
        vm::run_with(&a, &[], &me, true),
        vm::run_with(&b, &[], &me, true),
    );
    assert!(!ra.faulted() && !rb.faulted(), "{ra:?} vs {rb:?}");
    assert_eq!((ra.dates(), rb.dates()), (&[1u16][..], &[][..]));
}

/// Pure person reads never make a counterexample on their own: a difference behind a
/// test of a person word needs a person with that word's value, which the checker
/// cannot pick, and the check event before them rules out a decisive route difference
/// (on an object that is not a person, both trees fail before routing).
#[test]
fn person_reads_make_no_spurious_counterexample() {
    let route = |source: u16, number: i16| {
        let mut ops = [0u8; 8];
        ops[0..2].copy_from_slice(&number.to_le_bytes());
        ops[2..4].copy_from_slice(&source.to_le_bytes());
        prim(45, ops, T, F)
    };
    for word in [12, ROUTE_SIDE] {
        let behind = |source: u16| {
            tree(
                4097,
                0,
                0,
                vec![expr((PERSON, word), EQ, (LIT, 7), 1, T), route(source, 8)],
            )
        };
        let result = live_with(&behind(2), &behind(1), &behavioral());
        assert!(!is_counterexample(&result), "{result:?}");
        let by_param = |source: u16| {
            tree(
                4097,
                1,
                0,
                vec![
                    expr((PARAM, 0), SET, (PERSON, word), 1, F),
                    route(source, 0),
                ],
            )
        };
        let result = live_with(&by_param(0), &by_param(2), &behavioral());
        assert!(!is_counterexample(&result), "{result:?}");
        let after = |source: u16| {
            tree(
                4097,
                0,
                0,
                vec![expr((TEMP, 0), SET, (PERSON, word), 1, F), route(source, 8)],
            )
        };
        let result = live_with(&after(2), &after(1), &behavioral());
        assert!(!is_counterexample(&result), "{result:?}");
        let store = |v: i16| {
            tree(
                4097,
                0,
                0,
                vec![
                    expr((PERSON, word), EQ, (LIT, 7), 1, T),
                    expr((PERSON, word), EQ, (LIT, 7), 2, T),
                    expr((TEMP, 0), SET, (LIT, v), T, F),
                ],
            )
        };
        let result = live_with(&store(1), &store(2), &behavioral());
        assert!(
            !is_counterexample(&result) && !is_equivalent(&result),
            "{result:?}"
        );
    }
}

/// A loop that reads a person word every pass, against the same loop with a dummy
/// comparison of the word in its body: the cut-point bisimulation carries whether each
/// side has seen a person across the loop head, and the loop closes.
#[test]
fn person_reads_in_a_loop() {
    // temp 0 counts down from param 0; each pass adds person word `word` into temp 1.
    let looped = |word: i16, dummy: bool| {
        let mut nodes = vec![
            expr((TEMP, 0), SET, (PARAM, 0), 1, F),
            expr((TEMP, 0), EQ, (LIT, 0), T, 2),
            expr((TEMP, 1), ADD, (PERSON, word), 3, F),
        ];
        if dummy {
            nodes.push(expr((PERSON, word), EQ, (PERSON, word), 4, 4));
        }
        nodes.push(expr((TEMP, 0), ADD, (LIT, -1), 1, F));
        tree(4097, 1, 0, nodes)
    };
    for word in [12, ROUTE_SIDE] {
        let (a, b) = (looped(word, false), looped(word, true));
        assert_behavioral_only(&format!("loop over word {word}"), &a, &b);
        for arg in [0, 1, 3] {
            let me = vm::Me::person_with(word, 4);
            assert_eq!(vm::run(&a, &[arg], &me), vm::run(&b, &[arg], &me));
            assert_eq!(
                vm::run(&a, &[arg], &vm::Me::NotPerson),
                vm::run(&b, &[arg], &vm::Me::NotPerson)
            );
        }
    }
}

// ---------------------------------------------------------------------------------
// sims-vm
// ---------------------------------------------------------------------------------

mod vm {
    use super::BhavChunk;
    use sims_content::Catalog;
    use sims_formats::behavior::Behavior;
    use sims_formats::saved_objects::{Interaction, Person, Slot};
    use sims_sim::{FrameStorage, Object, World};
    use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Stream};
    use std::collections::BTreeMap;

    const ME: u16 = 1;
    const OTHER: u16 = 2;
    const TYPE: u16 = 1;
    const GUID: u32 = 0x5D3A_0001;
    const DEFINITION: u16 = 128;
    const BUDGET: usize = 100_000;

    /// The running object.
    pub(super) enum Me {
        /// Not a person.
        NotPerson,
        /// A person with `words` data words, the `(word, value)` pairs in `set` and the
        /// words in `unknown` marked unknown (`routing.unknown_words`).
        Person {
            words: usize,
            set: Vec<(i16, i16)>,
            unknown: Vec<i16>,
        },
    }

    impl Me {
        /// A person with 256 words, `word` holding `value`.
        pub(super) fn person_with(word: i16, value: i16) -> Self {
            Self::Person {
                words: 256,
                set: vec![(word, value)],
                unknown: Vec::new(),
            }
        }
    }

    fn program(bhav: &BhavChunk) -> Program {
        let mut libraries = BTreeMap::from([(0, Library::default()), (1, Library::default())]);
        let lib = libraries.get_mut(&1).expect("own library");
        lib.behaviors.insert(
            bhav.id,
            Behavior {
                format: bhav.format,
                kind: bhav.kind,
                args: bhav.args,
                locals: bhav.locals,
                revision: bhav.revision,
                instructions: bhav.instructions.clone(),
            },
        );
        lib.names.insert(bhav.id, bhav.label.clone());
        let mut words = [0i16; DEFINITION_WORDS];
        words[9] = 4;
        words[14] = GUID as u16 as i16;
        words[15] = (GUID >> 16) as u16 as i16;
        lib.definitions.insert(DEFINITION, words);
        lib.definition_order.push(DEFINITION);
        Program {
            global: 0,
            libraries,
            semi_globals: BTreeMap::from([(1, None)]),
            careers: None,
            career_texts_end: true,
            labels_hold_no_token: true,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        }
    }

    fn catalog() -> Catalog {
        Catalog {
            global: 0,
            objects: vec![sims_content::Object {
                guid: GUID,
                resource: 1,
                chunk: DEFINITION,
                kind: 4,
                master: 0,
            }],
            by_guid: BTreeMap::from([(GUID, 0)]),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        }
    }

    fn interaction() -> Interaction {
        Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: 0,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        }
    }

    fn person(data: Vec<i16>) -> Person {
        Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data,
            routing_frames: 0,
            active: interaction(),
            last: interaction(),
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        }
    }

    fn object(me: &Me) -> Object {
        let person = match me {
            Me::NotPerson => None,
            Me::Person { words, set, .. } => {
                let mut data = vec![0i16; *words];
                for &(word, value) in set {
                    if let Some(slot) = data.get_mut(word as usize) {
                        *slot = value;
                    }
                }
                Some(Box::new(person(data)))
            }
        };
        Object {
            id: ME,
            guid: GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: vec![0; 8],
            temps: vec![0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    /// What a run leaves that these tests compare: the return value or the fault, my
    /// temps, my person words and my last branch result.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Outcome {
        result: Result<bool, String>,
        temps: Vec<i16>,
        person: Option<Vec<i16>>,
        last_result: bool,
        /// People queued for a date indicator refresh (`IndicatorQueues::dates`).
        dates: Vec<u16>,
    }

    impl Outcome {
        pub(super) fn faulted(&self) -> bool {
            self.result.is_err()
        }

        pub(super) fn temp(&self, i: usize) -> i16 {
            self.temps[i]
        }

        pub(super) fn dates(&self) -> &[u16] {
            &self.dates
        }
    }

    /// Runs `bhav` on `me` (also the stack object) with `args`.
    pub(super) fn run(bhav: &BhavChunk, args: &[i16], me: &Me) -> Outcome {
        run_with(bhav, args, me, false)
    }

    /// Runs `bhav` on `me` with `args`; with `other`, the stack object is a second
    /// object that is not a person.
    pub(super) fn run_with(bhav: &BhavChunk, args: &[i16], me: &Me, other: bool) -> Outcome {
        let program = program(bhav);
        let catalog = catalog();
        let mut objects = BTreeMap::from([(ME, object(me))]);
        let mut order = vec![ME];
        if other {
            let mut thing = object(&Me::NotPerson);
            thing.id = OTHER;
            objects.insert(OTHER, thing);
            order.push(OTHER);
        }
        let mut world = World {
            globals: vec![0; 64],
            order,
            types: BTreeMap::from([(TYPE, GUID)]).into(),
            objects: objects.into(),
            frame_storage: BTreeMap::from([(ME, FrameStorage::default())]).into(),
            ..World::empty()
        };
        let stack_object = if other { OTHER } else { ME };
        if let Me::Person { unknown, .. } = me {
            for &word in unknown {
                world.routing.unknown_words.insert((ME, word as usize));
            }
        }
        let vm = Interpreter::new(&program, &catalog, Stream::Lot);
        let result = vm
            .run_tree(&mut world, ME, bhav.id, stack_object as i16, args, BUDGET)
            .map_err(|fault| format!("{:?}", fault.trap.kind()));
        let me = &world.objects[&ME];
        Outcome {
            result,
            temps: me.temps.to_vec(),
            person: me.person.as_ref().map(|p| p.data.clone()),
            last_result: me.last_result,
            dates: world.indicator_queues.dates.clone(),
        }
    }
}
