//! Unit tests for the v2 decompiler and their shared helpers.

use super::builtins::split_bit_call;
use super::emit::explicit_false_exit;
use super::frames::SLEEPING_CALLS;
use super::if_let::OPTION_CALLS;
use super::inherit::is_report_improvement;
use super::restore::{fewer_drops, halves};
use super::rewrites::raw_builtin_body;
use super::spelling::LIFTED_SIZE_ALLOW;
use super::*;
use sims_formats::behavior::Instruction;

mod branches;
mod emission;
mod ladder;
mod passes;

fn tree(instructions: &[(u16, u8, u8, [u8; 8])]) -> BhavChunk {
    let mut t = BhavChunk::new(
        4200,
        "T",
        instructions
            .iter()
            .map(|&(opcode, on_true, on_false, operands)| Instruction {
                opcode,
                on_true,
                on_false,
                operands,
            })
            .collect(),
    );
    t.format = 0x8002;
    t
}

fn with_tail(a: &BhavChunk) -> BhavChunk {
    let mut b = a.clone();
    b.instructions.push(Instruction {
        opcode: 2,
        on_true: 0xfe,
        on_false: 0xfe,
        operands: [0; 8],
    });
    b
}

fn arities(pairs: &[(u16, usize)]) -> LiveContext {
    LiveContext {
        callee_arities: Some(pairs.iter().copied().collect()),
        ..LiveContext::default()
    }
}

/// Lifts the object `source` compiles to: every tree proven, the text compiles again
/// and lints clean.
fn lift_source(source: &str) -> String {
    lift_source_with(source, &DecompileV2Options::default())
}

fn compile_source(text: &str) -> Iff {
    let object =
        sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{text}"));
    Iff::parse(object.iff_bytes).expect("parse IFF")
}

/// Lifts `source`'s object with `options`, asserting every tree is proven and the
/// result compiles and lints clean.
fn lift_source_with(source: &str, options: &DecompileV2Options) -> String {
    let compile = compile_source;
    let report = decompile_iff_to_v2_report(&compile(source), options).expect("lift");
    assert!(report.compiled);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    compile(&report.source);
    // The purity rules report what the lift keeps naming (`temp[N]`, `stack_obj`), and the
    // advisory rules what it cannot prove it may rewrite; they are tracked, not gated.
    let lints: Vec<_> = sims_antics_lint::lint_v2_source(&report.source, "lifted.antics")
        .expect("lint")
        .into_iter()
        .filter(|d| !sims_antics_lint::is_advisory_rule(d.rule))
        .collect();
    assert!(lints.is_empty(), "{lints:?}\n{}", report.source);
    report.source
}

fn has(lifted: &str, spellings: &[&str]) {
    for s in spellings {
        assert!(lifted.contains(s), "missing {s:?} in:\n{lifted}");
    }
}

/// Tree 4200's lines in `generated`.
fn tree_text(generated: &Generated) -> String {
    let (_, first, last) = generated
        .tree_ranges
        .iter()
        .find(|r| r.0 == 4200)
        .copied()
        .expect("tree 4200");
    generated.text.lines().collect::<Vec<_>>()[first..=last].join("\n")
}

/// An OBJD's bytes with GUID `guid` and object type `kind` (VM words 14–15 and 9).
fn objd_bytes(guid: u32, kind: u16) -> Vec<u8> {
    let mut d = vec![0u8; 216];
    d[..4].copy_from_slice(&138u32.to_le_bytes());
    d[18..20].copy_from_slice(&kind.to_le_bytes());
    d[28..32].copy_from_slice(&guid.to_le_bytes());
    d
}

#[test]
fn the_object_type_is_compared_by_guid_for_the_objects_the_rebuilt_file_defines() {
    use super::gaps::definition_word_differs;
    let def = |id: u16, guid: u32, kind: u16| (id, 0, objd_bytes(guid, kind));
    let original = [def(16807, 0x7E00_0001, 8), def(16808, 0x7E00_0002, 4)];
    // Another chunk ID, and a variant the decompiler drops: the type still matches.
    assert!(!definition_word_differs(
        Some(&original),
        Some(&[def(128, 0x7E00_0001, 8)]),
        9
    ));
    // The rebuilt primary's type differs, or a GUID the original does not define.
    assert!(definition_word_differs(
        Some(&original),
        Some(&[def(128, 0x7E00_0001, 4)]),
        9
    ));
    assert!(definition_word_differs(
        Some(&original),
        Some(&[def(128, 0x7E00_0003, 8)]),
        9
    ));
    // Unparsed definitions may differ anywhere.
    assert!(definition_word_differs(
        None,
        Some(&[def(128, 0x7E00_0001, 8)]),
        9
    ));
}

#[test]
fn definition_reads_name_the_words_they_may_read() {
    use super::gaps::{DefinitionRead, definition_read};
    let op = |opcode: u16, operands: [u8; 8]| Instruction {
        opcode,
        on_true: 0xFE,
        on_false: 0xFF,
        operands,
    };
    // Expression: scope 21 reads any word; a person write the type; a person read none.
    assert_eq!(
        definition_read(&op(2, [0, 0, 2, 0, 0, 5, 8, 21])),
        DefinitionRead::Any
    );
    assert_eq!(
        definition_read(&op(2, [68, 0, 1, 0, 0, 5, 18, 7])),
        DefinitionRead::ObjectType
    );
    assert_eq!(
        definition_read(&op(2, [0, 0, 68, 0, 0, 5, 8, 18])),
        DefinitionRead::None
    );
    // Get Distance To reads the type of the object it measures to.
    assert_eq!(definition_read(&op(11, [0; 8])), DefinitionRead::ObjectType);
}
