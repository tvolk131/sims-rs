//! Wave 5D-2 of the behavioral live checker (`docs/decisions/
//! 20261207-antics-v3-1-wave5d2-algebra-and-pure-reads.md`): 16-bit integer and flag
//! algebra, pure reads of globals `0..32` other than Global 3, and generic primitive
//! operands compared by value.
//!
//! Every algebraic rewrite is checked two ways: the checker proves a tree that spells it
//! out equivalent to the rewritten one, and a tree that loops over every 16-bit `x` in
//! `sims-vm` computes both sides and returns false on the first `x` where they differ.
//! The negative tests pin rewrites that would be wrong (overflow, a different flag, a
//! global that may fault or run co-op code) and show the difference in `sims-vm` where
//! the VM can.

use crate::equiv_helpers::{
    assert_equivalent, assert_not_equivalent, behavioral, expr, live_with, prim, tree,
};
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{EquivResult, LiveOptions};
use sims_formats::behavior::Instruction;

const T: u8 = 0xFE;
const F: u8 = 0xFF;

// Expression scopes.
const GLOBAL: u8 = 6;
const LIT: u8 = 7;
const TEMP: u8 = 8;
const PARAM: u8 = 9;
const MY_ATTR: u8 = 0;
const LOCAL: u8 = 25;

// Expression operators.
const GT: u8 = 0;
const LT: u8 = 1;
const EQ: u8 = 2;
const ADD: u8 = 3;
const SUB: u8 = 4;
const SET: u8 = 5;
const MUL: u8 = 6;
const DIV: u8 = 7;
const FLAG: u8 = 8;
const SETF: u8 = 9;
const CLRF: u8 = 10;
const MOD: u8 = 12;
const AND: u8 = 13;
const OR: u8 = 18;
const XOR: u8 = 19;

/// Strict (non-behavioral) live options.
fn strict() -> LiveOptions {
    LiveOptions::default()
}

fn is_counterexample(result: &EquivResult) -> bool {
    matches!(result, EquivResult::Counterexample { .. })
}

/// Asserts the checker proves `a` and `b` equivalent under both relations.
#[track_caller]
fn assert_proved(name: &str, a: &BhavChunk, b: &BhavChunk) {
    for (relation, opts) in [("behavioral", behavioral()), ("strict", strict())] {
        let result = live_with(a, b, &opts);
        assert!(
            matches!(result, EquivResult::Equivalent { .. }),
            "{name} ({relation}): expected Equivalent, got {result:?}"
        );
    }
}

/// An `Expression` node's operands: `(lhs, operator, rhs)`, each side `(scope, index)`.
type Node = ((u8, i16), u8, (u8, i16));

/// A straight run of `Expression` nodes from temps, the last returning true.
fn straight(nodes: &[Node]) -> BhavChunk {
    let last = nodes.len() - 1;
    let instructions = nodes
        .iter()
        .enumerate()
        .map(|(i, &(lhs, op, rhs))| {
            let next = if i == last { T } else { (i + 1) as u8 };
            expr(lhs, op, rhs, next, F)
        })
        .collect();
    tree(4097, 0, 0, instructions)
}

/// The edge values and a spread of others: constants for the two-operand rules.
const SAMPLE: [i16; 24] = [
    0,
    1,
    -1,
    2,
    -2,
    3,
    7,
    8,
    15,
    16,
    255,
    256,
    0x00FF,
    0x5555,
    -0x5556,
    0x1234,
    -0x1235,
    1000,
    -1000,
    0x4000,
    0x7FFE,
    0x7FFF,
    -0x7FFF,
    i16::MIN,
];

// ---------------------------------------------------------------------------------
// 16-bit integer algebra
// ---------------------------------------------------------------------------------

/// `x op c` against what the checker rewrites it to, for one-operand rules: `Ok(())` for
/// `x`, `Err(v)` for the constant `v`.
const IDENTITIES: [(u8, i16, Result<(), i16>); 15] = [
    (ADD, 0, Ok(())),
    (SUB, 0, Ok(())),
    (MUL, 1, Ok(())),
    (DIV, 1, Ok(())),
    (OR, 0, Ok(())),
    (XOR, 0, Ok(())),
    (AND, -1, Ok(())),
    (SETF, 0, Ok(())),
    (CLRF, 0, Ok(())),
    (MUL, 0, Err(0)),
    (AND, 0, Err(0)),
    (MOD, 1, Err(0)),
    (MOD, -1, Err(0)),
    (OR, -1, Err(-1)),
    // `x - c` is `x + (-c)`: here with `c = 0` the identity; the general case below.
    (SUB, 0, Ok(())),
];

#[test]
fn identities_and_annihilators_hold_for_every_x() {
    for (op, c, to) in IDENTITIES {
        let name = format!("x op{op} {c}");
        let a = straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), op, (LIT, c))]);
        let rhs = match to {
            Ok(()) => (TEMP, 0),
            Err(v) => (LIT, v),
        };
        let b = straight(&[((TEMP, 1), SET, rhs)]);
        assert_proved(&name, &a, &b);
        vm::forall_x(
            &name,
            &[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), op, (LIT, c)),
                ((TEMP, 2), SET, rhs),
            ],
            [0; 8],
        );
    }
    // The same operand on both sides.
    for (op, to) in [(SUB, Err(0)), (XOR, Err(0)), (AND, Ok(())), (OR, Ok(()))] {
        let name = format!("x op{op} x");
        let a = straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), op, (TEMP, 0))]);
        let rhs = match to {
            Ok(()) => (TEMP, 0),
            Err(v) => (LIT, v),
        };
        let b = straight(&[((TEMP, 1), SET, rhs)]);
        assert_proved(&name, &a, &b);
        vm::forall_x(
            &name,
            &[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), op, (TEMP, 0)),
                ((TEMP, 2), SET, rhs),
            ],
            [0; 8],
        );
    }
}

#[test]
fn constants_gather_for_every_x() {
    // `x - c` is `x + (-c)`, wrapping (`-(-32768)` is `-32768`).
    for c in SAMPLE {
        let name = format!("x - {c}");
        let a = straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), SUB, (LIT, c))]);
        let b = straight(&[
            ((TEMP, 1), SET, (TEMP, 0)),
            ((TEMP, 1), ADD, (LIT, c.wrapping_neg())),
        ]);
        assert_proved(&name, &a, &b);
        vm::forall_x(
            &name,
            &[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), SUB, (LIT, c)),
                ((TEMP, 2), SET, (TEMP, 0)),
                ((TEMP, 2), ADD, (LIT, c.wrapping_neg())),
            ],
            [0; 8],
        );
    }
    // `(x op c1) op c2` is `x op (c1 op c2)`, the constants folded as the VM folds them.
    let fold = |op: u8, a: i16, b: i16| match op {
        ADD => a.wrapping_add(b),
        MUL => a.wrapping_mul(b),
        AND => a & b,
        OR => a | b,
        XOR => a ^ b,
        _ => unreachable!(),
    };
    let pairs: Vec<(i16, i16)> = SAMPLE
        .iter()
        .zip(SAMPLE.iter().rev())
        .map(|(&a, &b)| (a, b))
        .chain([
            (1, 1),
            (-1, -1),
            (i16::MIN, i16::MIN),
            (0x7FFF, 1),
            (3, 0x5555),
        ])
        .collect();
    for op in [ADD, MUL, AND, OR, XOR] {
        for &(c1, c2) in &pairs {
            let name = format!("(x op{op} {c1}) op{op} {c2}");
            let a = straight(&[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), op, (LIT, c1)),
                ((TEMP, 1), op, (LIT, c2)),
            ]);
            let b = straight(&[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), op, (LIT, fold(op, c1, c2))),
            ]);
            assert_proved(&name, &a, &b);
            vm::forall_x(
                &name,
                &[
                    ((TEMP, 1), SET, (TEMP, 0)),
                    ((TEMP, 1), op, (LIT, c1)),
                    ((TEMP, 1), op, (LIT, c2)),
                    ((TEMP, 2), SET, (TEMP, 0)),
                    ((TEMP, 2), op, (LIT, fold(op, c1, c2))),
                ],
                [0; 8],
            );
        }
    }
}

#[test]
fn symmetric_operators_commute_for_every_x() {
    for op in [ADD, MUL, AND, OR, XOR] {
        let name = format!("x op{op} y");
        let a = straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), op, (TEMP, 3))]);
        let b = straight(&[((TEMP, 1), SET, (TEMP, 3)), ((TEMP, 1), op, (TEMP, 0))]);
        assert_proved(&name, &a, &b);
        for y in SAMPLE {
            let mut temps = [0; 8];
            temps[3] = y;
            vm::forall_x(
                &format!("{name}, y = {y}"),
                &[
                    ((TEMP, 1), SET, (TEMP, 0)),
                    ((TEMP, 1), op, (TEMP, 3)),
                    ((TEMP, 2), SET, (TEMP, 3)),
                    ((TEMP, 2), op, (TEMP, 0)),
                ],
                temps,
            );
        }
    }
}

#[test]
fn set_and_clear_of_one_flag_overwrite_each_other_for_every_x() {
    for f in 1..=16i16 {
        for (first, second) in [(SETF, SETF), (CLRF, SETF), (SETF, CLRF), (CLRF, CLRF)] {
            let name = format!("op{first} {f} then op{second} {f}");
            let a = straight(&[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), first, (LIT, f)),
                ((TEMP, 1), second, (LIT, f)),
            ]);
            let b = straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), second, (LIT, f))]);
            assert_proved(&name, &a, &b);
            vm::forall_x(
                &name,
                &[
                    ((TEMP, 1), SET, (TEMP, 0)),
                    ((TEMP, 1), first, (LIT, f)),
                    ((TEMP, 1), second, (LIT, f)),
                    ((TEMP, 2), SET, (TEMP, 0)),
                    ((TEMP, 2), second, (LIT, f)),
                ],
                [0; 8],
            );
        }
    }
}

/// The checker folds two constants to the word `sims-vm` stores, for every arithmetic and
/// bit operator over pairs of the sample constants (and flag indices `0..=16`). Pairs
/// the VM refuses (division by zero, a flag index out of range) are left alone. A square
/// root of a negative number stores 0 (`expression.rs:240`).
#[test]
fn constant_folding_matches_sims_vm() {
    const SQRT: u8 = 20;
    let rhs: Vec<i16> = SAMPLE.iter().copied().chain(4..=16).collect();
    for op in [ADD, SUB, MUL, DIV, SETF, CLRF, MOD, AND, OR, XOR, SQRT] {
        for &c1 in &SAMPLE {
            for &c2 in &rhs {
                let a = straight(&[((TEMP, 1), SET, (LIT, c1)), ((TEMP, 1), op, (LIT, c2))]);
                let run = vm::run_temps(&a, [0; 8]);
                if run.faulted() {
                    continue;
                }
                let folded = run.temp(1);
                let b = straight(&[((TEMP, 1), SET, (LIT, folded))]);
                assert_proved(&format!("{c1} op{op} {c2} = {folded}"), &a, &b);
            }
        }
    }
}

/// A square root of a negative number stores 0 and continues (`expression.rs:240`): it
/// is not a trap, so trees that differ after one stay apart (Sol review, Wave 5D-2),
/// and it folds to 0.
#[test]
fn negative_square_roots_store_zero() {
    const SQRT: u8 = 20;
    // Each tree takes the square root of a negative number, then returns `ret`: one with
    // a known `-1` (`x | -1`), one behind a test that `x` is negative.
    let known = |ret: u8| {
        tree(
            4097,
            0,
            0,
            vec![
                expr((TEMP, 0), OR, (LIT, -1), 1, F),
                expr((TEMP, 1), SQRT, (TEMP, 0), ret, F),
            ],
        )
    };
    let behind = |ret: u8| {
        tree(
            4097,
            0,
            0,
            vec![
                expr((TEMP, 0), LT, (LIT, 0), 1, T),
                expr((TEMP, 1), SQRT, (TEMP, 0), ret, F),
            ],
        )
    };
    for (name, a, b) in [
        ("known -1", known(T), known(F)),
        ("x < 0", behind(T), behind(F)),
    ] {
        for opts in [behavioral(), strict()] {
            assert_not_equivalent(&live_with(&a, &b, &opts));
        }
        let temps = [-4, 0, 0, 0, 0, 0, 0, 0];
        let (ra, rb) = (vm::run_temps(&a, temps), vm::run_temps(&b, temps));
        assert!(!ra.faulted(), "{name}: {ra:?}");
        assert_ne!(ra, rb, "{name}");
    }
    // `sqrt(x | -1)` is 0 for every x.
    let a = straight(&[
        ((TEMP, 1), SET, (TEMP, 0)),
        ((TEMP, 1), OR, (LIT, -1)),
        ((TEMP, 2), SQRT, (TEMP, 1)),
    ]);
    let a_tail = straight(&[
        ((TEMP, 1), SET, (TEMP, 0)),
        ((TEMP, 1), OR, (LIT, -1)),
        ((TEMP, 2), SET, (LIT, 0)),
    ]);
    assert_proved("sqrt(x | -1)", &a, &a_tail);
    vm::forall_x(
        "sqrt(x | -1) is 0",
        &[
            ((TEMP, 3), SET, (TEMP, 0)),
            ((TEMP, 3), OR, (LIT, -1)),
            ((TEMP, 1), SQRT, (TEMP, 3)),
            ((TEMP, 2), SET, (LIT, 0)),
        ],
        [0; 8],
    );
}

/// Rewrites that do not hold for every 16-bit value: the checker must not prove them,
/// and `sims-vm` shows the `x` that breaks each.
#[test]
fn overflowing_and_mismatched_rewrites_are_rejected() {
    // Each: the spelled-out tree, the wrong rewrite, and an `x` where they differ.
    let cases: Vec<(&str, BhavChunk, BhavChunk, i16)> = vec![
        (
            "x + 1 > x (wraps at 32767)",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), SET, (TEMP, 0), 1, F),
                    expr((TEMP, 1), ADD, (LIT, 1), 2, F),
                    expr((TEMP, 0), LT, (TEMP, 1), T, F),
                ],
            ),
            straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), ADD, (LIT, 1))]),
            i16::MAX,
        ),
        (
            "(x * 2) / 2 is x (wraps past 16383)",
            straight(&[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), MUL, (LIT, 2)),
                ((TEMP, 1), DIV, (LIT, 2)),
            ]),
            straight(&[((TEMP, 1), SET, (TEMP, 0))]),
            20_000,
        ),
        (
            "x / -1 is -x... and x (-32768 stays)",
            straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), DIV, (LIT, -1))]),
            straight(&[((TEMP, 1), SET, (TEMP, 0))]),
            5,
        ),
        (
            "x | 1 is x",
            straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), OR, (LIT, 1))]),
            straight(&[((TEMP, 1), SET, (TEMP, 0))]),
            2,
        ),
        (
            "set flag 3 then clear flag 4 is clear flag 4",
            straight(&[
                ((TEMP, 1), SET, (TEMP, 0)),
                ((TEMP, 1), SETF, (LIT, 3)),
                ((TEMP, 1), CLRF, (LIT, 4)),
            ]),
            straight(&[((TEMP, 1), SET, (TEMP, 0)), ((TEMP, 1), CLRF, (LIT, 4))]),
            0,
        ),
    ];
    for (name, a, b, x) in cases {
        for opts in [behavioral(), strict()] {
            assert_not_equivalent(&live_with(&a, &b, &opts));
        }
        let mut temps = [0; 8];
        temps[0] = x;
        let (ra, rb) = (vm::run_temps(&a, temps), vm::run_temps(&b, temps));
        assert_ne!(ra, rb, "{name}: sims-vm runs agree at x = {x}");
    }
}

// ---------------------------------------------------------------------------------
// Flag tests
// ---------------------------------------------------------------------------------

/// The 16-bit bit flag `t` tests (`expression.rs:185`).
fn test_bit(t: i16) -> u32 {
    if t == 0 { 15 } else { (t - 1) as u32 }
}

/// `if flag(x op c, t)` against what the checker reads it as: a decided outcome, or a
/// flag test of `x` (negated for `^`).
#[test]
fn flag_tests_of_flag_and_bit_operators_are_decided() {
    // (operator, constant) pairs: Set and Clear Flag of each flag, and `&`, `|`, `^` of
    // constants with one bit, no bit and every bit.
    let mut cases: Vec<(u8, i16)> = Vec::new();
    for s in 0..=16 {
        cases.push((SETF, s));
        cases.push((CLRF, s));
    }
    for c in [0, -1, 1, 4, 0x0100, i16::MIN, 0x5555, -0x5556] {
        cases.extend([(AND, c), (OR, c), (XOR, c)]);
    }
    for (op, c) in cases {
        for t in 0..=16i16 {
            let name = format!("flag(x op{op} {c}, {t})");
            let bit = test_bit(t);
            let has = (c as u16) >> bit & 1 != 0;
            let set_bit = (c != 0).then(|| c.wrapping_sub(1) as u32);
            // Some(v): decided; None: a test of x, negated when `flip`.
            let (decided, flip) = match op {
                SETF if set_bit == Some(bit) => (Some(true), false),
                CLRF if set_bit == Some(bit) => (Some(false), false),
                AND if !has => (Some(false), false),
                OR if has => (Some(true), false),
                XOR => (None, has),
                _ => (None, false),
            };
            // Both trees record the test's outcome in temp 2 (each assignment leaves the
            // same last branch result) and return true.
            let record = [
                expr((TEMP, 2), SET, (LIT, 1), T, F),
                expr((TEMP, 2), SET, (LIT, 0), T, F),
            ];
            let mut nodes = vec![
                expr((TEMP, 1), SET, (TEMP, 0), 1, F),
                expr((TEMP, 1), op, (LIT, c), 2, F),
                expr((TEMP, 1), FLAG, (LIT, t), 3, 4),
            ];
            nodes.extend(record.clone());
            let a = tree(4097, 0, 0, nodes);
            let mut nodes = vec![
                expr((TEMP, 1), SET, (TEMP, 0), 1, F),
                expr((TEMP, 1), op, (LIT, c), 2, F),
            ];
            match decided {
                Some(v) => nodes.push(expr((TEMP, 2), SET, (LIT, i16::from(v)), T, F)),
                None => {
                    let (yes, no) = if flip { (4, 3) } else { (3, 4) };
                    nodes.push(expr((TEMP, 0), FLAG, (LIT, t), yes, no));
                    nodes.extend(record);
                }
            }
            let b = tree(4097, 0, 0, nodes);
            assert_proved(&name, &a, &b);
        }
    }
}

/// The flag rules in `sims-vm`, for every `x`, every flag index and every Set or Clear
/// Flag index (and the bit operators' constants above): the VM computes the test of
/// `x op c` into temp 1 and the checker's reading of it into temp 2.
#[test]
fn flag_rules_hold_in_sims_vm_for_every_x() {
    // temp 1 := flag(temp 3, t) as 0/1, by branching.
    let flag_into = |dst: i16, src: i16, t: i16, at: u8, flip: bool| -> Vec<Instruction> {
        let (yes, no) = if flip { (0, 1) } else { (1, 0) };
        vec![
            expr((TEMP, dst), SET, (LIT, no), at + 1, F),
            expr((TEMP, src), FLAG, (LIT, t), at + 2, at + 3),
            expr((TEMP, dst), SET, (LIT, yes), at + 3, F),
        ]
    };
    for t in 0..=16i16 {
        let bit = test_bit(t);
        let mut cases: Vec<(u8, i16)> = (0..=16).flat_map(|s| [(SETF, s), (CLRF, s)]).collect();
        for c in [0, -1, 1, 4, 0x0100, i16::MIN, 0x5555, -0x5556] {
            cases.extend([(AND, c), (OR, c), (XOR, c)]);
        }
        for (op, c) in cases {
            let has = (c as u16) >> bit & 1 != 0;
            let set_bit = (c != 0).then(|| c.wrapping_sub(1) as u32);
            let decided = match op {
                SETF if set_bit == Some(bit) => Some(true),
                CLRF if set_bit == Some(bit) => Some(false),
                AND if !has => Some(false),
                OR if has => Some(true),
                _ => None,
            };
            let mut body = vec![
                expr((TEMP, 3), SET, (TEMP, 0), 2, F),
                expr((TEMP, 3), op, (LIT, c), 3, F),
            ];
            body.extend(flag_into(1, 3, t, 3, false));
            match decided {
                Some(v) => body.push(expr((TEMP, 2), SET, (LIT, i16::from(v)), 7, F)),
                None => body.extend(flag_into(2, 0, t, 6, op == XOR && has)),
            }
            vm::forall_x_nodes(&format!("flag(x op{op} {c}, {t})"), body, [0; 8]);
        }
        // Flags 0 and 16 test the sign.
        if bit == 15 {
            let mut body = flag_into(1, 0, t, 1, false);
            body.extend([
                expr((TEMP, 2), SET, (LIT, 0), 5, F),
                expr((TEMP, 0), LT, (LIT, 0), 6, 7),
                expr((TEMP, 2), SET, (LIT, 1), 7, F),
            ]);
            vm::forall_x_nodes(&format!("flag(x, {t}) is x < 0"), body, [0; 8]);
        }
    }
}

#[test]
fn flags_zero_and_sixteen_are_sign_tests() {
    for t in [0, 16] {
        let a = tree(4097, 0, 0, vec![expr((TEMP, 0), FLAG, (LIT, t), T, F)]);
        let b = tree(4097, 0, 0, vec![expr((TEMP, 0), LT, (LIT, 0), T, F)]);
        assert_proved(&format!("flag(x, {t})"), &a, &b);
    }
    // Flag 15 is not the sign.
    let a = tree(4097, 0, 0, vec![expr((TEMP, 0), FLAG, (LIT, 15), T, F)]);
    let b = tree(4097, 0, 0, vec![expr((TEMP, 0), FLAG, (LIT, 16), T, F)]);
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    let mut temps = [0; 8];
    temps[0] = 0x4000;
    assert_ne!(vm::run_temps(&a, temps), vm::run_temps(&b, temps));
}

// ---------------------------------------------------------------------------------
// Equal and pinned symbols in path conditions
// ---------------------------------------------------------------------------------

/// Each: a tree whose last test the path condition decides, and the tree without it.
/// The dead branch writes `temp[2]`, so a checker that cannot decide the test sees a
/// difference.
fn decided_by_the_condition() -> Vec<(&'static str, BhavChunk, BhavChunk)> {
    let dead = || expr((TEMP, 2), SET, (LIT, 99), T, F);
    vec![
        (
            "x == y and y == 5 decide x == 5",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (TEMP, 1), 1, F),
                    expr((TEMP, 1), EQ, (LIT, 5), 2, F),
                    expr((TEMP, 0), EQ, (LIT, 5), T, 3),
                    dead(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (TEMP, 1), 1, F),
                    expr((TEMP, 1), EQ, (LIT, 5), T, F),
                ],
            ),
        ),
        (
            "y == 3 pins y, so x < y is x < 3",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), EQ, (LIT, 3), 1, F),
                    expr((TEMP, 0), LT, (TEMP, 1), 2, F),
                    expr((TEMP, 0), LT, (LIT, 3), T, 3),
                    dead(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), EQ, (LIT, 3), 1, F),
                    expr((TEMP, 0), LT, (TEMP, 1), T, F),
                ],
            ),
        ),
        (
            "x == 4 pins x + 1 to 5",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), SET, (TEMP, 0), 1, F),
                    expr((TEMP, 1), ADD, (LIT, 1), 2, F),
                    expr((TEMP, 0), EQ, (LIT, 4), 3, F),
                    expr((TEMP, 1), EQ, (LIT, 5), T, 4),
                    dead(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), SET, (TEMP, 0), 1, F),
                    expr((TEMP, 1), ADD, (LIT, 1), 2, F),
                    expr((TEMP, 0), EQ, (LIT, 4), T, F),
                ],
            ),
        ),
        (
            "x == y and x > y cannot both hold",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (TEMP, 1), 1, F),
                    expr((TEMP, 0), GT, (TEMP, 1), 2, T),
                    dead(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (TEMP, 1), 1, F),
                    expr((LIT, 0), EQ, (LIT, 1), F, T),
                ],
            ),
        ),
        (
            "x == 6 decides flag(x, 2)",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (LIT, 6), 1, F),
                    expr((TEMP, 0), FLAG, (LIT, 2), T, 2),
                    dead(),
                ],
            ),
            tree(4097, 0, 0, vec![expr((TEMP, 0), EQ, (LIT, 6), T, F)]),
        ),
    ]
}

#[test]
fn equal_and_pinned_symbols_decide_later_tests() {
    for (name, a, b) in decided_by_the_condition() {
        assert_proved(name, &a, &b);
        vm::differential_temps(name, &a, &b);
    }
}

/// Conditions that do not decide the test: equal symbols without a pin, a range that
/// leaves two values, and a sign test after a wrapping add.
#[test]
fn undecided_tests_stay_undecided() {
    let dead = expr((TEMP, 2), SET, (LIT, 99), T, F);
    let cases: Vec<(&str, BhavChunk, BhavChunk, [i16; 8])> = vec![
        (
            "x == y does not decide x == 5",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), EQ, (TEMP, 1), 1, F),
                    expr((TEMP, 0), EQ, (LIT, 5), T, 2),
                    dead.clone(),
                ],
            ),
            tree(4097, 0, 0, vec![expr((TEMP, 0), EQ, (TEMP, 1), T, F)]),
            [0; 8],
        ),
        (
            "3 < x < 6 does not decide x == 4",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), GT, (LIT, 3), 1, F),
                    expr((TEMP, 0), LT, (LIT, 6), 2, F),
                    expr((TEMP, 0), EQ, (LIT, 4), T, 3),
                    dead.clone(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), GT, (LIT, 3), 1, F),
                    expr((TEMP, 0), LT, (LIT, 6), T, F),
                ],
            ),
            [5, 0, 0, 0, 0, 0, 0, 0],
        ),
        (
            "x > 0 does not decide x + 1 > 0",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), GT, (LIT, 0), 1, F),
                    expr((TEMP, 1), SET, (TEMP, 0), 2, F),
                    expr((TEMP, 1), ADD, (LIT, 1), 3, F),
                    expr((TEMP, 1), GT, (LIT, 0), T, 4),
                    dead.clone(),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), GT, (LIT, 0), 1, F),
                    expr((TEMP, 1), SET, (TEMP, 0), 2, F),
                    expr((TEMP, 1), ADD, (LIT, 1), T, F),
                ],
            ),
            [i16::MAX, 0, 0, 0, 0, 0, 0, 0],
        ),
    ];
    for (name, a, b, temps) in cases {
        for opts in [behavioral(), strict()] {
            assert_not_equivalent(&live_with(&a, &b, &opts));
        }
        assert_ne!(
            vm::run_temps(&a, temps),
            vm::run_temps(&b, temps),
            "{name}: sims-vm runs agree"
        );
    }
}

// ---------------------------------------------------------------------------------
// Pure reads of globals 0..32 (behavioral)
// ---------------------------------------------------------------------------------

/// Pairs the behavioral relation proves now that reading a global `0..32` other than
/// Global 3 is not an event.
fn pure_global_pairs() -> Vec<(&'static str, BhavChunk, BhavChunk)> {
    let mut pairs = Vec::new();
    for g in [0, 5, 31] {
        pairs.push((
            "dead global read",
            tree(
                4097,
                1,
                0,
                vec![
                    expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                    expr((TEMP, 0), SET, (PARAM, 0), T, F),
                ],
            ),
            tree(4097, 1, 0, vec![expr((TEMP, 0), SET, (PARAM, 0), T, F)]),
        ));
        pairs.push((
            "global read twice",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                    expr((TEMP, 1), SET, (GLOBAL, g), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                    expr((TEMP, 1), SET, (TEMP, 0), T, F),
                ],
            ),
        ));
        pairs.push((
            "global read moved past a temp write",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 1), SET, (LIT, 7), 1, F),
                    expr((TEMP, 0), SET, (GLOBAL, g), T, F),
                ],
            ),
            tree(
                4097,
                0,
                0,
                vec![
                    expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                    expr((TEMP, 1), SET, (LIT, 7), T, F),
                ],
            ),
        ));
        pairs.push((
            "dummy global comparison",
            tree(
                4097,
                0,
                0,
                vec![
                    expr((GLOBAL, g), GT, (GLOBAL, g), 1, 1),
                    expr((TEMP, 0), SET, (LIT, 1), T, F),
                ],
            ),
            tree(4097, 0, 0, vec![expr((TEMP, 0), SET, (LIT, 1), T, F)]),
        ));
    }
    pairs
}

#[test]
fn pure_global_reads_are_not_events_under_the_behavioral_relation() {
    for (name, a, b) in pure_global_pairs() {
        assert_equivalent(&live_with(&a, &b, &behavioral()));
        // The strict relation keeps each read an event.
        assert_not_equivalent(&live_with(&a, &b, &strict()));
        vm::differential_globals(name, &a, &b);
    }
}

/// Where a global's value may change or its read may not be pure, the reads stay apart.
#[test]
fn global_reads_stay_events_where_they_must() {
    let reread = |between: Vec<Instruction>, g: i16| {
        let mut a = vec![expr((TEMP, 0), SET, (GLOBAL, g), 1, F)];
        let mut b = a.clone();
        for (i, ins) in between.iter().enumerate() {
            let mut ins = ins.clone();
            ins.on_true = (i + 2) as u8;
            ins.on_false = (i + 2) as u8;
            a.push(ins.clone());
            b.push(ins);
        }
        a.push(expr((TEMP, 1), SET, (GLOBAL, g), T, F));
        b.push(expr((TEMP, 1), SET, (TEMP, 0), T, F));
        (tree(4097, 1, 0, a), tree(4097, 1, 0, b))
    };
    // An expression writing a global, a primitive, and a behavioral Random draw each
    // end the read's event. (`sims-vm` refuses an expression that writes globals
    // other than 3, 34 and 36, `memory.rs:722`; only the engine and native primitives
    // change the others, and the checker does not rely on that.)
    let random = {
        let mut ops = [0u8; 8];
        ops[0..2].copy_from_slice(&4i16.to_le_bytes());
        ops[2..4].copy_from_slice(&u16::from(TEMP).to_le_bytes());
        ops[4..6].copy_from_slice(&10i16.to_le_bytes());
        ops[6..8].copy_from_slice(&u16::from(LIT).to_le_bytes());
        prim(8, ops, 0, 0)
    };
    let cases = vec![
        (
            "a write to it",
            vec![expr((GLOBAL, 5), SET, (PARAM, 0), 0, 0)],
            5,
        ),
        (
            "a write to another global",
            vec![expr((GLOBAL, 6), SET, (PARAM, 0), 0, 0)],
            5,
        ),
        (
            "a primitive",
            vec![prim(23, [1, 0, 0, 0, 0, 0, 0, 0], 0, 0)],
            5,
        ),
        ("a Random draw", vec![random], 5),
    ];
    for (name, between, g) in cases {
        let (a, b) = reread(between, g);
        let result = live_with(&a, &b, &behavioral());
        assert!(
            !matches!(result, EquivResult::Equivalent { .. }),
            "{name}: a global re-read after it must stay apart, got {result:?}"
        );
    }
    // Global 3 (co-op: resolved through the stack object and the session,
    // `memory.rs:758`), globals 32..64 (missing from a pre-0x41 save's 32) and a
    // negative index (native error 0x3f) stay events.
    for g in [3, 32, 33, 63, -1] {
        let a = tree(
            4097,
            1,
            0,
            vec![
                expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                expr((TEMP, 0), SET, (PARAM, 0), T, F),
            ],
        );
        let b = tree(4097, 1, 0, vec![expr((TEMP, 0), SET, (PARAM, 0), T, F)]);
        assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    }
    // In sims-vm, with a save's 32 globals, reading global 32 faults and global 31 does
    // not.
    let read = |g: i16| {
        tree(
            4097,
            1,
            0,
            vec![
                expr((TEMP, 0), SET, (GLOBAL, g), 1, F),
                expr((TEMP, 0), SET, (PARAM, 0), T, F),
            ],
        )
    };
    let skip = tree(4097, 1, 0, vec![expr((TEMP, 0), SET, (PARAM, 0), T, F)]);
    let short = vm::globals(32, 3);
    assert_eq!(
        vm::run(&read(31), &[4], [0; 8], short.clone()),
        vm::run(&skip, &[4], [0; 8], short.clone())
    );
    assert!(vm::run(&read(32), &[4], [0; 8], short.clone()).faulted());
    assert!(!vm::run(&skip, &[4], [0; 8], short).faulted());
}

/// Pure global reads never make a counterexample on their own: a difference behind a
/// test of a global needs a world with that global's value, which the checker cannot
/// pick, and a route slot named by a parameter copied from a global is unknown. A read
/// that cannot fail does not rule out a decisive route difference either.
#[test]
fn pure_global_reads_make_no_spurious_counterexample() {
    let route = |source: u16, number: i16| {
        let mut ops = [0u8; 8];
        ops[0..2].copy_from_slice(&number.to_le_bytes());
        ops[2..4].copy_from_slice(&source.to_le_bytes());
        prim(45, ops, T, F)
    };
    // Behind a test of global 5.
    let behind = |source: u16| {
        tree(
            4097,
            0,
            0,
            vec![expr((GLOBAL, 5), EQ, (LIT, 7), 1, T), route(source, 8)],
        )
    };
    let result = live_with(&behind(2), &behind(1), &behavioral());
    assert!(!is_counterexample(&result), "{result:?}");
    // Source 0 names the slot by a parameter that holds global 5.
    let by_param = |source: u16| {
        tree(
            4097,
            1,
            0,
            vec![expr((PARAM, 0), SET, (GLOBAL, 5), 1, F), route(source, 0)],
        )
    };
    let result = live_with(&by_param(0), &by_param(2), &behavioral());
    assert!(!is_counterexample(&result), "{result:?}");
    // A store or exit difference behind a test of a global is not replayed either.
    let store = |v: i16| {
        tree(
            4097,
            0,
            0,
            vec![
                expr((GLOBAL, 5), EQ, (LIT, 7), 1, T),
                expr((TEMP, 0), SET, (LIT, v), T, F),
            ],
        )
    };
    let result = live_with(&store(1), &store(2), &behavioral());
    assert!(!is_counterexample(&result), "{result:?}");
    // A difference that does not depend on the global is still found: the read cannot
    // fail, so both trees reach the route in every world.
    let plain = |source: u16| {
        tree(
            4097,
            0,
            0,
            vec![expr((TEMP, 0), SET, (GLOBAL, 5), 1, F), route(source, 8)],
        )
    };
    assert!(is_counterexample(&live_with(
        &plain(2),
        &plain(1),
        &behavioral()
    )));
}

// ---------------------------------------------------------------------------------
// Generic primitive operands by value (behavioral)
// ---------------------------------------------------------------------------------

/// Breakpoint (15) of `(scope, idx)`.
fn breakpoint(scope: u8, idx: i16, on_true: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&idx.to_le_bytes());
    ops[2..4].copy_from_slice(&u16::from(scope).to_le_bytes());
    prim(15, ops, on_true, F)
}

/// Test Object Type (32) of the object `(scope, idx)` names, against `guid`.
fn test_object_type(guid: u32, scope: u8, idx: i16, on_true: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..4].copy_from_slice(&guid.to_le_bytes());
    ops[4..6].copy_from_slice(&idx.to_le_bytes());
    ops[6] = scope;
    prim(32, ops, on_true, F)
}

/// Alter Budget (25) of `(scope, idx)`, testing only, in category 1.
fn alter_budget(scope: u8, idx: i16, on_true: u8) -> Instruction {
    let mut ops = [0u8; 8];
    (ops[0], ops[1]) = match scope {
        LIT => (0, 0),
        PARAM => (1, 0),
        LOCAL => (2, 0),
        other => (3, other),
    };
    ops[2..4].copy_from_slice(&idx.to_le_bytes());
    ops[4] = 1;
    ops[6] = 1;
    prim(25, ops, on_true, F)
}

/// Set Motive Change (29) of motive 5 by `amount` until `stop`.
fn set_motive_change(amount: (u8, i16), stop: (u8, i16), on_true: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0] = amount.0;
    ops[1] = stop.0;
    ops[2] = 5;
    ops[4..6].copy_from_slice(&amount.1.to_le_bytes());
    ops[6..8].copy_from_slice(&stop.1.to_le_bytes());
    prim(29, ops, on_true, F)
}

/// Sim Interacting With (37) of the person `(scope, idx)` names.
fn sim_interacting_with(scope: u8, idx: i16, on_true: u8) -> Instruction {
    let mut ops = [1u8, scope, 0, 0, 0, 0, 0, 0];
    ops[2..4].copy_from_slice(&idx.to_le_bytes());
    prim(37, ops, on_true, F)
}

/// A primitive of operands `(scope, idx)` for each generic-operand primitive.
type Spell = fn((u8, i16), u8) -> Instruction;

fn spellings() -> Vec<(&'static str, Spell)> {
    vec![
        ("Breakpoint", |(s, i), t| breakpoint(s, i, t)),
        ("Test Object Type", |(s, i), t| {
            test_object_type(vm::GUID, s, i, t)
        }),
        ("Alter Budget", |(s, i), t| alter_budget(s, i, t)),
        ("Set Motive Change", |(s, i), t| {
            set_motive_change((s, i), (s, i), t)
        }),
        ("Sim Interacting With", |(s, i), t| {
            sim_interacting_with(s, i, t)
        }),
    ]
}

/// `let x = <src>; prim(x)` against `prim(<src>)`, for a source spelled `(scope, idx)`
/// in the second tree. `copy` is where the first tree keeps it.
fn inlined(spell: Spell, copy: (u8, i16), src: (u8, i16)) -> (BhavChunk, BhavChunk) {
    let a = tree(4097, 1, 2, vec![expr(copy, SET, src, 1, F), spell(copy, T)]);
    // The copy stays in the second tree: temps are shared state, and the assignment
    // sets the last branch result a fault leaves.
    let b = tree(4097, 1, 2, vec![expr(copy, SET, src, 1, F), spell(src, T)]);
    (a, b)
}

#[test]
fn generic_operands_compare_by_value_under_the_behavioral_relation() {
    for (name, spell) in spellings() {
        for copy in [(LOCAL, 1), (TEMP, 4)] {
            for src in [(PARAM, 0), (LIT, 1), (LIT, -3)] {
                let (a, b) = inlined(spell, copy, src);
                let result = live_with(&a, &b, &behavioral());
                assert!(
                    matches!(result, EquivResult::Equivalent { .. }),
                    "{name}, {copy:?} := {src:?}: expected Equivalent, got {result:?}"
                );
                // The strict relation keeps the operand bytes.
                assert_not_equivalent(&live_with(&a, &b, &strict()));
            }
        }
    }
    // Set Motive Change with one operand from each scope.
    let a = tree(
        4097,
        1,
        2,
        vec![
            expr((LOCAL, 0), SET, (PARAM, 0), 1, F),
            expr((TEMP, 5), SET, (LIT, 40), 2, F),
            set_motive_change((LOCAL, 0), (TEMP, 5), T),
        ],
    );
    let b = tree(
        4097,
        1,
        2,
        vec![
            expr((TEMP, 5), SET, (LIT, 40), 1, F),
            set_motive_change((PARAM, 0), (LIT, 40), T),
        ],
    );
    assert_equivalent(&live_with(&a, &b, &behavioral()));
}

/// Where the value or the read may differ, the operands stay apart.
#[test]
fn generic_operands_stay_apart_where_the_read_differs() {
    for (name, spell) in spellings() {
        // A different value.
        let a = tree(
            4097,
            1,
            2,
            vec![expr((LOCAL, 0), SET, (LIT, 6), 1, F), spell((LOCAL, 0), T)],
        );
        let b = tree(4097, 1, 2, vec![spell((LIT, 5), T)]);
        assert_not_equivalent(&live_with(&a, &b, &behavioral()));
        // A local the tree has not written: the read may fail (`memory.rs:778`).
        let a = tree(4097, 1, 2, vec![spell((LOCAL, 0), T)]);
        let b = tree(4097, 1, 2, vec![spell((PARAM, 0), T)]);
        let result = live_with(&a, &b, &behavioral());
        assert!(
            !matches!(result, EquivResult::Equivalent { .. }),
            "{name}: unwritten local, got {result:?}"
        );
        // A read that may fail or depends on memory the checker does not track: my
        // attribute 0 (tracked, but kept out of the by-value scopes) and a parameter
        // outside the frame.
        for (x, y) in [((MY_ATTR, 0), (LIT, 0)), ((PARAM, 3), (LIT, 0))] {
            let a = tree(4097, 1, 2, vec![spell(x, T)]);
            let b = tree(4097, 1, 2, vec![spell(y, T)]);
            assert_not_equivalent(&live_with(&a, &b, &behavioral()));
        }
        // A temp the primitive reads after a write the other tree does not make.
        let a = tree(
            4097,
            1,
            2,
            vec![expr((TEMP, 4), SET, (LIT, 2), 1, F), spell((TEMP, 4), T)],
        );
        let b = tree(4097, 1, 2, vec![spell((TEMP, 4), T)]);
        assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    }
}

/// The by-value pairs run the same in `sims-vm`: Breakpoint faults on a nonzero value,
/// Test Object Type faults on a missing object and tests my GUID, and the person-only
/// primitives fault on me, who am not a person, the same way on both sides.
#[test]
fn generic_operands_by_value_agree_in_sims_vm() {
    for (name, spell) in spellings() {
        for copy in [(LOCAL, 1), (TEMP, 4)] {
            for src in [(PARAM, 0), (LIT, 1), (LIT, 0), (LIT, -3)] {
                let (a, b) = inlined(spell, copy, src);
                for arg in [0i16, 1, 2, 7, -1] {
                    let globals = vm::globals(64, u64::from(arg.unsigned_abs()) + 11);
                    let (ra, rb) = (
                        vm::run(&a, &[arg], [3; 8], globals.clone()),
                        vm::run(&b, &[arg], [3; 8], globals),
                    );
                    assert_eq!(ra, rb, "{name}, {copy:?} := {src:?}, param {arg}");
                }
            }
        }
    }
    // Breakpoint and Test Object Type return on some of those runs and fault on others.
    let (a, _) = inlined(spellings()[0].1, (LOCAL, 1), (PARAM, 0));
    assert!(!vm::run(&a, &[0], [0; 8], vm::globals(64, 1)).faulted());
    assert!(vm::run(&a, &[1], [0; 8], vm::globals(64, 1)).faulted());
    let (a, _) = inlined(spellings()[1].1, (LOCAL, 1), (PARAM, 0));
    assert!(!vm::run(&a, &[1], [0; 8], vm::globals(64, 1)).faulted());
    assert!(vm::run(&a, &[7], [0; 8], vm::globals(64, 1)).faulted());
}

// ---------------------------------------------------------------------------------
// sims-vm
// ---------------------------------------------------------------------------------

mod vm {
    use super::{BhavChunk, EQ, F, Instruction, LIT, Node, T, TEMP, expr, tree};
    use sims_content::Catalog;
    use sims_formats::behavior::Behavior;
    use sims_formats::saved_objects::Slot;
    use sims_sim::{FrameStorage, Object, World};
    use sims_vm::{DEFINITION_WORDS, Interpreter, Library, Program, Stream};
    use std::collections::BTreeMap;

    const ME: u16 = 1;
    const TYPE: u16 = 1;
    pub(super) const GUID: u32 = 0x5D2A_0001;
    const DEFINITION: u16 = 128;
    const ATTRIBUTES: usize = 8;
    /// Enough for a loop over every 16-bit value with a dozen nodes in its body.
    const BUDGET: usize = 2_000_000;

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

    fn object(temps: [i16; 8]) -> Object {
        Object {
            id: ME,
            guid: GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: vec![0; ATTRIBUTES],
            temps: temps.to_vec().into(),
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
            person: None,
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }

    /// `count` globals from a seed (a save keeps 32 or 64).
    pub(super) fn globals(count: usize, seed: u64) -> Vec<i16> {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..count)
            .map(|_| {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                (rng % 41) as i16 - 20
            })
            .collect()
    }

    /// What a run leaves that the behavioral relation compares here: the return value
    /// or the fault, my temps and attributes, the globals and my last branch result.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Outcome {
        result: Result<bool, String>,
        temps: Vec<i16>,
        attrs: Vec<i16>,
        globals: Vec<i16>,
        last_result: bool,
    }

    impl Outcome {
        pub(super) fn faulted(&self) -> bool {
            self.result.is_err()
        }

        pub(super) fn temp(&self, i: usize) -> i16 {
            self.temps[i]
        }
    }

    /// Runs `bhav` on me (also the stack object) with `args`, `temps` and `globals`.
    pub(super) fn run(
        bhav: &BhavChunk,
        args: &[i16],
        temps: [i16; 8],
        globals: Vec<i16>,
    ) -> Outcome {
        let program = program(bhav);
        let catalog = catalog();
        let mut world = World {
            globals,
            order: vec![ME],
            types: BTreeMap::from([(TYPE, GUID)]).into(),
            objects: BTreeMap::from([(ME, object(temps))]).into(),
            frame_storage: BTreeMap::from([(ME, FrameStorage::default())]).into(),
            ..World::empty()
        };
        let vm = Interpreter::new(&program, &catalog, Stream::Lot);
        let result = vm
            .run_tree(&mut world, ME, bhav.id, ME as i16, args, BUDGET)
            .map_err(|fault| format!("{:?}", fault.trap.kind()));
        let me = &world.objects[&ME];
        Outcome {
            result,
            temps: me.temps.to_vec(),
            attrs: me.attributes.clone(),
            globals: world.globals.clone(),
            last_result: me.last_result,
        }
    }

    /// Runs `bhav` from `temps`, no arguments and 64 zero globals.
    pub(super) fn run_temps(bhav: &BhavChunk, temps: [i16; 8]) -> Outcome {
        run(bhav, &[0; 4], temps, vec![0; 64])
    }

    /// Runs `bhav` over every 16-bit value of `temp[0]`: node 0 starts it at -32768, then
    /// `body` (nodes from 1, each continuing to the next, the last one to the check)
    /// computes one side of an identity into `temp[1]` and the other into `temp[2]`.
    /// The tree returns false at the first value where they differ.
    pub(super) fn forall_x(name: &str, body: &[Node], temps: [i16; 8]) {
        let nodes = body
            .iter()
            .enumerate()
            .map(|(i, &(lhs, op, rhs))| expr(lhs, op, rhs, (i + 2) as u8, F))
            .collect();
        forall_x_nodes(name, nodes, temps);
    }

    /// [`forall_x`] with a body of any nodes: they start at node 1 and branch to node
    /// `1 + body.len()` when done.
    pub(super) fn forall_x_nodes(name: &str, body: Vec<Instruction>, temps: [i16; 8]) {
        let check = (body.len() + 1) as u8;
        let mut nodes = vec![expr((TEMP, 0), super::SET, (LIT, i16::MIN), 1, F)];
        nodes.extend(body);
        nodes.extend([
            expr((TEMP, 1), EQ, (TEMP, 2), check + 1, F),
            expr((TEMP, 0), EQ, (LIT, i16::MAX), T, check + 2),
            expr((TEMP, 0), super::ADD, (LIT, 1), 1, F),
        ]);
        let bhav = tree(4097, 0, 0, nodes);
        let outcome = run(&bhav, &[], temps, vec![0; 64]);
        assert_eq!(
            outcome.result,
            Ok(true),
            "{name}: sims-vm finds a 16-bit x where the two sides differ (x = {}, {} vs {})",
            outcome.temps[0],
            outcome.temps[1],
            outcome.temps[2],
        );
    }

    /// Runs `a` and `b` from many temps (small numbers, edges, equal pairs) and asserts
    /// every run ends the same.
    pub(super) fn differential_temps(name: &str, a: &BhavChunk, b: &BhavChunk) {
        const VALUES: [i16; 9] = [0, 1, 3, 4, 5, 6, -1, i16::MIN, i16::MAX];
        for &x in &VALUES {
            for &y in &VALUES {
                let temps = [x, y, 0, 0, 0, 0, 0, 0];
                assert_eq!(
                    run_temps(a, temps),
                    run_temps(b, temps),
                    "{name}: temps {temps:?}"
                );
            }
        }
    }

    /// Runs `a` and `b` from randomized globals (64, and a save's 32) and arguments, and
    /// asserts every run ends the same.
    pub(super) fn differential_globals(name: &str, a: &BhavChunk, b: &BhavChunk) {
        for seed in 1..=50u64 {
            for count in [64, 32] {
                let g = globals(count, seed);
                let args = [g[1]];
                assert_eq!(
                    run(a, &args, [seed as i16; 8], g.clone()),
                    run(b, &args, [seed as i16; 8], g),
                    "{name}: seed {seed}, {count} globals"
                );
            }
        }
    }
}
