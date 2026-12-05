//! Integration tests for v2.27: in one lint invocation, the BCON entries `unused_decl` reports
//! are checked against every file it is given, so global code any of them declares, or a
//! read by number in any of them, keeps the rule quiet for all of them.
//!
//! Every object, identifier and GUID (`0x7E27_xxxx`) here is synthetic.

use sims_antics::v2::lint::{LintInput, lint_v2_sources};

/// An object holding the table `Tuning` (entries `low` and `high`), whose one tree reads
/// `Tuning::low`.
const OBJECT: &str = "struct SynthPackTuning {\n    level: i16,\n}\n\nimpl Default for SynthPackTuning {\n    fn default() -> Self {\n        Self {\n            level: 0,\n        }\n    }\n}\n\nimpl Object for SynthPackTuning {\n    const NAME: &str = \"Synth Pack Tuning\";\n    const GUID: u32 = 0x7E27_0002;\n    const PRICE: u16 = 1;\n}\n\nimpl SynthPackTuning {\n    #[bcon(id = 4097, label = \"Tuning\")] mod Tuning {\n        const LOW: i16 = 1;\n        const HIGH: i16 = 9;\n    }\n\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {\n        self.level = Tuning::LOW;\n    }\n}\n";

/// The BCON entries `unused_decl` reports across `files` (name, source).
fn unread_entries(files: &[(&str, &str)]) -> Vec<String> {
    let inputs: Vec<LintInput> = files
        .iter()
        .map(|(name, source)| LintInput {
            name: (*name).to_owned(),
            source: (*source).to_owned(),
            ..LintInput::default()
        })
        .collect();
    lint_v2_sources(&inputs)
        .unwrap_or_else(|e| panic!("lint failed: {e}"))
        .into_iter()
        .filter(|d| d.rule == "unused_decl" && d.message.starts_with("BCON entry"))
        .map(|d| d.message)
        .collect()
}

/// A pack's own global trees are declared in `extern mod` blocks: a global tree runs as the
/// object that calls it and may read that object's private tables by number. A block in any
/// file of the set, or a `raw` read of `bcon[N]` in another object, keeps every object's
/// entries quiet; a set without either reports the entry nothing reads.
#[test]
fn global_code_anywhere_in_a_pack_keeps_its_bcon_entries_quiet() {
    let alone = [("objects/tuning.antics", OBJECT)];
    assert_eq!(
        unread_entries(&alone),
        ["BCON entry `high` of table 4097 is never read"]
    );
    // Another object of the set that neither declares global trees nor reads by number.
    let other = "struct SynthPackOther {\n    level: i16,\n}\n\nimpl Default for SynthPackOther {\n    fn default() -> Self {\n        Self {\n            level: 0,\n        }\n    }\n}\n\nimpl Object for SynthPackOther {\n    const NAME: &str = \"Synth Pack Other\";\n    const GUID: u32 = 0x7E27_0003;\n    const PRICE: u16 = 1;\n}\n\nimpl SynthPackOther {\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {\n        self.level = 2;\n    }\n}\n";
    assert_eq!(
        unread_entries(&[alone[0], ("objects/other.antics", other)]),
        ["BCON entry `high` of table 4097 is never read"]
    );
    // A shared module declaring the pack's global trees.
    let globals = "extern mod pack_globals {\n    #[id(300)] fn tune() -> bool;\n}\n";
    assert_eq!(
        unread_entries(&[alone[0], ("common/globals.antics", globals)]),
        Vec::<String>::new()
    );
    // Another object reading a private entry by number (`bcon[129]`: entry 1 of its own
    // table 4097, the table less 4096 in the high bits). The lint cannot tell which
    // object's table a number names, so any such read quiets the whole set.
    let by_number = other.replace("self.level = 2;", "raw { temp[0] := bcon[129]; }");
    assert_eq!(
        unread_entries(&[alone[0], ("objects/other.antics", &by_number)]),
        Vec::<String>::new()
    );
}
