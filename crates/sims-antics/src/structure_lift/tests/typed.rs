//! Typed lifts: the statements [`TypedLift::body`] builds are the ones
//! [`crate::parser::parse_module`] reads from [`TypedLift::text`], spans included.

use super::*;
use crate::ast::Item;
use crate::parser::parse_module;

const TRUE: u8 = TARGET_TRUE;
const FALSE: u8 = TARGET_FALSE;

/// The tree body `parse_module` reads from `text`, as the lifter read it before typed
/// lifts: `None` when the text does not parse or holds labeled-CFG `@nN:` nodes.
fn parsed_body(text: &str) -> Option<Vec<Stmt>> {
    parse_module(text)
        .ok()?
        .items
        .into_iter()
        .find_map(|item| match item {
            Item::Tree(t) => Some(t.body),
            _ => None,
        })
        .filter(|b| !b.iter().any(|s| matches!(s, Stmt::Label { .. })))
}

/// Callees `0x1000..=0x1003` take four arguments.
fn arities() -> BTreeMap<u16, usize> {
    (0x1000..=0x1003).map(|id| (id, 4)).collect()
}

/// Every option set and spelling the typed entry points take.
fn all_opts() -> impl Iterator<Item = LiftOptions> {
    [(true, false), (false, false), (true, true), (false, true)]
        .into_iter()
        .map(|(strict_padding, annotate_comments)| LiftOptions {
            strict_padding,
            annotate_comments,
        })
}

fn spellings() -> impl Iterator<Item = StructuredSpelling> {
    [(false, true), (true, true), (false, false), (true, false)]
        .into_iter()
        .map(|(node_order, joins)| StructuredSpelling { node_order, joins })
}

/// The untyped text for `spelling`, for comparison with the typed lift's.
fn untyped_text(
    chunk: &BhavChunk,
    opts: LiftOptions,
    spelling: StructuredSpelling,
) -> StructuredLiftOutcome {
    let arities = arities();
    let arities = Some(&arities);
    if spelling.joins {
        if spelling.node_order {
            lift_bhav_structured_in_node_order(chunk, opts, arities)
        } else {
            lift_bhav_structured_with_arities(chunk, opts, arities)
        }
    } else {
        lift_bhav_structured_copying_tails(chunk, opts, arities, spelling.node_order)
    }
}

/// Lifts `chunk` every typed way, checks each typed body against the parsed text and the
/// text against the untyped entry point's, and returns the typed lifts made.
fn check(chunk: &BhavChunk) -> Vec<TypedLift> {
    let arities = arities();
    let arities = Some(&arities);
    let mut made = Vec::new();
    for opts in all_opts() {
        for spelling in spellings() {
            let typed = lift_bhav_structured_typed(chunk, opts, arities, spelling);
            match (&typed, untyped_text(chunk, opts, spelling)) {
                (Some(t), StructuredLiftOutcome::Lifted(text)) => assert_eq!(t.text, text),
                (None, StructuredLiftOutcome::Lifted(text)) => {
                    panic!("untyped lift with no typed lift:\n{text}")
                }
                (Some(t), other) => panic!("typed lift {t:?} where untyped gave {other:?}"),
                (None, _) => {}
            }
            if let Some(t) = typed {
                assert_eq!(t.body, parsed_body(&t.text), "{spelling:?}:\n{}", t.text);
                made.push(t);
            }
        }
        let labelled = lift_bhav_structured_labelled_typed(chunk, opts, arities);
        match (
            &labelled,
            lift_bhav_structured_labelled(chunk, opts, arities),
        ) {
            (Some(t), StructuredLiftOutcome::Lifted(text)) => assert_eq!(t.text, text),
            (None, StructuredLiftOutcome::Lifted(text)) => {
                panic!("untyped labelled lift with no typed lift:\n{text}")
            }
            (Some(t), other) => panic!("typed labelled lift {t:?} where untyped gave {other:?}"),
            (None, _) => {}
        }
        if let Some(t) = labelled {
            assert_eq!(t.body, parsed_body(&t.text), "labelled:\n{}", t.text);
            made.push(t);
        }
    }
    made
}

/// The first typed lift of `chunk` (true branch first, joins), which must have a body.
fn lift(chunk: &BhavChunk) -> TypedLift {
    check(chunk);
    let spelling = StructuredSpelling {
        node_order: false,
        joins: true,
    };
    let arities = arities();
    let t = lift_bhav_structured_typed(chunk, LiftOptions::default(), Some(&arities), spelling)
        .expect("structured lift");
    assert!(t.body.is_some(), "no typed body:\n{}", t.text);
    t
}

fn ins(opcode: u16, on_true: u8, on_false: u8, operands: [u8; 8]) -> Instruction {
    Instruction {
        opcode,
        on_true,
        on_false,
        operands,
    }
}

/// `temp[lhs] <op> rhs` (Expression, opcode 2), with a literal right-hand side.
fn expr(lhs: u8, op: u8, rhs: u8, on_true: u8, on_false: u8) -> Instruction {
    ins(2, on_true, on_false, [lhs, 0, rhs, 0, 0, op, 8, 7])
}

/// `temp[lhs] = rhs`.
fn set(lhs: u8, rhs: u8, next: u8) -> Instruction {
    expr(lhs, 5, rhs, next, next)
}

/// `temp[lhs] == rhs`.
fn eq(lhs: u8, rhs: u8, on_true: u8, on_false: u8) -> Instruction {
    expr(lhs, 2, rhs, on_true, on_false)
}

fn chunk(instructions: Vec<Instruction>) -> BhavChunk {
    let mut chunk = BhavChunk::new(4096, "Typed", instructions);
    chunk.args = 4;
    chunk.locals = 4;
    chunk
}

fn body(t: &TypedLift) -> &[Stmt] {
    t.body.as_deref().unwrap_or_default()
}

#[test]
fn if_else_and_early_return() {
    let t = lift(&chunk(vec![
        eq(0, 1, 1, 2),
        set(1, 2, TRUE),
        set(1, 3, 3),
        eq(2, 0, FALSE, TRUE),
    ]));
    assert!(
        t.text.contains("} else {") || t.text.contains("return"),
        "{}",
        t.text
    );
    assert!(
        body(&t).iter().any(|s| matches!(s, Stmt::If { .. })),
        "{}",
        t.text
    );
    assert!(t.text.contains("return false;"), "{}", t.text);
}

#[test]
fn while_loop() {
    let t = lift(&chunk(vec![eq(0, 1, 1, 2), set(1, 2, 0), set(2, 3, TRUE)]));
    assert!(
        body(&t).iter().any(|s| matches!(s, Stmt::While { .. })),
        "{}",
        t.text
    );
}

#[test]
fn loop_break_and_continue() {
    let t = lift(&chunk(vec![
        set(0, 1, 1),
        eq(1, 2, 2, 4),
        eq(2, 3, 0, 3),
        set(3, 4, 0),
        set(0, 0, TRUE),
    ]));
    let found = format!("{:?}", body(&t));
    assert!(
        found.contains("Loop") || found.contains("While"),
        "{}",
        t.text
    );
    for t in check(&chunk(vec![
        set(0, 1, 1),
        eq(1, 2, 2, 5),
        eq(2, 3, 3, 0),
        eq(3, 4, 4, 5),
        set(0, 2, 0),
        set(1, 1, TRUE),
    ])) {
        assert_eq!(t.body, parsed_body(&t.text));
    }
}

#[test]
fn primitive_call_and_raw_op() {
    // Sleep, a call with arguments, and an opcode with no named spelling.
    let t = lift(&chunk(vec![
        ins(0, 1, 1, [0; 8]),
        ins(0x1001, 2, 2, [1, 0, 2, 0, 3, 0, 4, 0]),
        ins(0x00FE, 3, 3, [1, 2, 3, 4, 5, 6, 7, 8]),
        eq(0, 0, TRUE, FALSE),
    ]));
    let found = format!("{:?}", body(&t));
    assert!(found.contains("Primitive"), "{}", t.text);
    assert!(found.contains("Call"), "{}", t.text);
    assert!(found.contains("InlineRawOp"), "{}", t.text);
}

#[test]
fn literal_left_hand_side_has_no_body() {
    // `1 = temp[0]` is written but does not parse: the typed lift has no body either.
    let lit = ins(2, TRUE, TRUE, [1, 0, 0, 0, 0, 5, 7, 8]);
    for t in check(&chunk(vec![lit])) {
        assert_eq!(t.body, None, "{}", t.text);
    }
}

#[test]
fn empty_tree_has_an_empty_body() {
    for t in check(&chunk(Vec::new())) {
        assert_eq!(t.body, Some(Vec::new()), "{}", t.text);
    }
}

/// A small deterministic generator, so a failure reproduces.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// How many `PrimitiveCall` variants and pad forms the random trees reach, at least.
const PRIMS_REACHED: usize = 40;

#[test]
fn random_trees_build_the_parsed_statements() {
    let mut rng = XorShift(0x5eed_c0de_1234_5678);
    let (mut trees, mut typed, mut labelled) = (0usize, 0usize, 0usize);
    let kinds = [
        "If {",
        "While {",
        "Loop {",
        "Block {",
        "Break {",
        "Continue {",
        "Return {",
        "Primitive {",
        "Call {",
        "InlineRawOp {",
        "Assign {",
        "Not(",
        "label: Some(",
    ];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    // The `PrimitiveCall` variants and pad forms the bodies hold.
    let mut prims: BTreeSet<String> = BTreeSet::new();
    for _ in 0..4000 {
        let n = 1 + rng.below(10) as usize;
        let target = |rng: &mut XorShift| match rng.below(n as u64 + 3) {
            x if x < n as u64 => x as u8,
            x if x == n as u64 => TRUE,
            x if x == n as u64 + 1 => FALSE,
            _ => TARGET_ERROR,
        };
        let instructions = (0..n)
            .map(|_| {
                let opcode = match rng.below(8) {
                    0..=2 => 2,
                    3 => 0x100 + rng.below(0x40) as u16,
                    4 => 0x1000 + rng.below(4) as u16,
                    _ => rng.below(70) as u16,
                };
                let mut operands = [0u8; 8];
                for b in &mut operands {
                    *b = match rng.below(4) {
                        0 => 0xFF,
                        1 => rng.below(4) as u8,
                        _ => rng.below(256) as u8,
                    };
                }
                if opcode == 2 {
                    operands[5] = rng.below(22) as u8;
                    operands[6] = rng.below(12) as u8;
                    operands[7] = rng.below(12) as u8;
                    operands[1] = 0;
                    operands[3] = 0;
                }
                let on_true = target(&mut rng);
                let on_false = if rng.below(3) == 0 {
                    on_true
                } else {
                    target(&mut rng)
                };
                ins(opcode, on_true, on_false, operands)
            })
            .collect();
        let mut chunk = chunk(instructions);
        chunk.args = rng.below(5) as u8;
        chunk.locals = rng.below(5) as u16;
        let made = check(&chunk);
        trees += 1;
        for body in made.iter().filter_map(|t| t.body.as_ref()) {
            typed += 1;
            let found = format!("{body:?}");
            seen.extend(kinds.iter().copied().filter(|k| found.contains(k)));
            for tag in ["prim: ", "call: ", "pad: "] {
                for (at, _) in found.match_indices(tag) {
                    let rest = &found[at + tag.len()..];
                    let end = rest
                        .find(|c: char| !c.is_ascii_alphanumeric())
                        .unwrap_or(rest.len());
                    prims.insert(rest[..end].to_owned());
                }
            }
        }
        labelled += usize::from(
            lift_bhav_structured_labelled_typed(&chunk, LiftOptions::default(), Some(&arities()))
                .is_some_and(|t| t.body.is_some()),
        );
    }
    assert_eq!(trees, 4000);
    // The comparison is not vacuous: many lifts have bodies, labelled ones included.
    assert!(typed > 4000, "{typed} typed bodies");
    assert!(labelled > 100, "{labelled} labelled bodies");
    let missed: Vec<_> = kinds.iter().filter(|k| !seen.contains(*k)).collect();
    assert!(missed.is_empty(), "no typed body holds {missed:?}");
    // Most named primitives are built, padded both ways.
    assert!(
        prims.len() >= PRIMS_REACHED && prims.contains("Fill") && prims.contains("Bytes"),
        "{} primitive forms: {prims:?}",
        prims.len()
    );
}
