//! Integration tests for v2.26: the saved-`self` fact cleared through a numbered alias, the SLOT
//! versions 0 to 3 in the chunk lifter and encoder, and the lift and lint cleanups.
//!
//! Every object, identifier and GUID (`0x7E26_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, try_compile};
use sims_antics::v2::lint::lint_v2_source;

/// An object with `members` in it.
fn object(members: &str) -> String {
    format!(
        "struct SynthAliases {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for SynthAliases {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthAliases {{\n    const NAME: &str = \"Synth Aliases\";\n    const GUID: u32 = 0x7E26_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthAliases {{\n{members}\n}}\n"
    )
}

// ---- the saved-`self` fact ----

/// A Sim tree that saves `self` in `decl`, runs `write`, then moves `stack_obj` back to the
/// saved word and calls a tree on `self`.
fn restore_after(decl: &str, write: &str) -> String {
    // A write stepping through the lot's objects declares the lot it reads.
    let lot = if write.contains("SetToNext") {
        ", lot: &Lot"
    } else {
        ""
    };
    object(&format!(
        "    #[bhav(id = 4301)]\n    fn callee(&mut self, actor: &mut Sim) {{\n        self.m = 1;\n    }}\n\n    fn bump(x: &mut i16) {{\n        *x = 3;\n    }}\n\n    #[bhav(id = 4300)]\n    fn work(&mut self, actor: &mut Sim{lot}) {{\n{decl}        let mut saved: i16 = self;\n        {write}\n        stack_obj = saved;\n        self.callee(actor);\n    }}"
    ))
}

/// Every write of the saved word drops the fact that it holds `self`, so the call after the
/// restore is refused as after a plain `saved = 7;`. A `#[slot(0)]` local and `local[0]` are one
/// frame word: a write through either spelling counts. A compound assignment and a write
/// through a helper's `&mut` parameter count too.
#[test]
fn every_write_of_the_saved_word_clears_the_saved_self() {
    const MOVED: &str = "after 'stack_obj' moved";
    let slot = "        #[slot(0)]\n";
    for (decl, write) in [
        ("", "saved = 7;"),
        ("", "saved += 1;"),
        ("", "bump(&mut saved);"),
        (slot, "local[0] = 7;"),
        (slot, "local[0] += 1;"),
        (slot, "random(&mut local[0], 2)?;"),
        (slot, "inc_lt(&mut local[0], 9);"),
        (slot, "dec_gt(&mut local[0], 0);"),
        (slot, "bump(&mut local[0]);"),
        // The builders that store into a `&mut` place.
        ("", "let _ = SetToNext::all().step(&mut saved);"),
        (slot, "let _ = SetToNext::all().step(&mut local[0]);"),
        ("", "distance_to(&mut saved, stack_obj);"),
        (slot, "distance_to(&mut local[0], stack_obj);"),
        ("", "Rel::from_me().get(&mut saved);"),
        (slot, "Rel::from_me().get(&mut local[0]);"),
        ("", "Anim::new(2).play(&mut saved);"),
        // A raw block writing the word, in any spelling, or an encoded Expression storing
        // into a local (scope 25).
        (slot, "raw { local[0] := 7; }"),
        (slot, "raw { local [0] := 7; }"),
        (slot, "raw { scope(25, 0) := 7; }"),
        (slot, "raw { scope(0x19, 0) := 7; }"),
        (slot, "raw { op 0x0002 (0, 0, 7, 0, 0, 5, 25, 7); }"),
        // One arm writes the word, the other saves `self` again: past the `if`, `saved`
        // may hold 7.
        (
            slot,
            "if self.n != 0 { local[0] = 7; } else { saved = self; }",
        ),
        ("", "if self.n != 0 { saved = 7; } else { saved = self; }"),
    ] {
        let err = try_compile(&restore_after(decl, write)).expect_err(write);
        assert!(err.contains(MOVED), "{write}: {err}");
    }
    // Nothing written, or another word written: the restore still holds `self`.
    for write in [
        "",
        "local[1] = 7;",
        "raw { local[1] := 7; }",
        // A raw block that only reads the word, or names it in a comment.
        "raw { temp[7] := local[0]; }",
        "raw { temp[7] := 0; /* local[0] */ }",
        // A nested body that saves `self` again keeps the fact it already had.
        "if self.n != 0 { saved = self; }",
    ] {
        compile_bytes(&restore_after(slot, write));
    }
}

// ---- BCON entries a semi-global library may read ----

/// The BCON entries `unused_decl` reports in `source`.
fn unread_entries(source: &str) -> Vec<String> {
    lint_v2_source(source, "v2_26.antics")
        .unwrap_or_else(|e| panic!("lint failed: {e}\n{source}"))
        .into_iter()
        .filter(|d| d.rule == "unused_decl" && d.message.starts_with("BCON entry"))
        .map(|d| d.message)
        .collect()
}

/// An object holding the table `Tuning` (entries `low`, `high` and `_spare`) and the
/// `impl Object` line `meta`, whose one tree reads `Tuning::low`; `before` is put before it.
/// With a `template`, the object implements it and its members are in that `impl`.
fn tuning(before: &str, template: Option<&str>, meta: &str) -> String {
    let members = match template {
        Some(t) => format!("{t} for SynthTuning"),
        None => "SynthTuning".to_owned(),
    };
    format!(
        "{before}struct SynthTuning {{\n    level: i16,\n}}\n\nimpl Default for SynthTuning {{\n    fn default() -> Self {{\n        Self {{\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthTuning {{\n    const NAME: &str = \"Synth Tuning\";\n    const GUID: u32 = 0x7E26_0003;\n    const PRICE: u16 = 1;\n{meta}}}\n\nimpl {members} {{\n    #[bcon(id = 4097, label = \"Tuning\")] mod Tuning {{ const low: i16 = 1; const high: i16 = 9; const _spare: i16 = 4; }}\n    #[bhav(id = 4300)]\n    fn probe(&mut self) {{\n        self.level = Tuning::low;\n    }}\n}}\n"
    )
}

/// A semi-global library runs as the object it serves and reads that object's private BCON
/// tables by number (the table in the operand's high bits, the object's own from 4096), which
/// no file of the object shows: an object linking one, itself or through a template of its
/// file, or built from another module's template, has no BCON entry reported unread. Without the link the entry is reported as before,
/// and a `_` name keeps it quiet either way.
#[test]
fn an_object_linking_a_semi_global_has_no_unread_bcon_entry() {
    let plain = tuning("", None, "");
    compile_bytes(&plain);
    assert_eq!(
        unread_entries(&plain),
        ["BCON entry `high` of table 4097 is never read"]
    );
    // An `extern` block of the library's trees already turns the check off (any extern tree
    // may read the tables); the link does without one.
    let linked = tuning(
        "",
        None,
        "    const SEMI_GLOBAL: &str = \"SynthGlobals\";\n",
    );
    compile_bytes(&linked);
    assert_eq!(unread_entries(&linked), Vec::<String>::new());
    // Through a template of the same file.
    let derived = tuning(
        "trait SynthBase: Object {\n    const SEMI_GLOBAL: &str = \"SynthGlobals\";\n}\n",
        Some("SynthBase"),
        "",
    );
    compile_bytes(&derived);
    assert_eq!(unread_entries(&derived), Vec::<String>::new());
    // Through a template another module declares (the lint sees one file: the template's
    // link is unknown, so assumed).
    let imported = tuning("use crate::base::SynthBase;\n", Some("SynthBase"), "");
    assert_eq!(unread_entries(&imported), Vec::<String>::new());
    // A template without the link changes nothing.
    let unlinked = tuning(
        "trait SynthBase: Object {\n    const PRICE: u16 = 2;\n}\n",
        Some("SynthBase"),
        "",
    );
    compile_bytes(&unlinked);
    assert_eq!(
        unread_entries(&unlinked),
        ["BCON entry `high` of table 4097 is never read"]
    );
    // The lift's spelling of an entry nothing reads, `_eN`, builds the same bytes as `eN`.
    let named = tuning("", None, "").replace("const high", "const e1");
    let quiet = named.replace("const e1", "const _e1");
    assert_eq!(
        unread_entries(&named),
        ["BCON entry `e1` of table 4097 is never read"]
    );
    assert_eq!(unread_entries(&quiet), Vec::<String>::new());
    assert_eq!(compile_bytes(&quiet), compile_bytes(&named));
}

// ---- SLOT versions 0 to 3 ----

/// A synthetic SLOT chunk: the header, then `entries` already laid out for `version`, then
/// `trailing`.
fn slot_bytes(version: u32, entries: &[Vec<u8>], trailing: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(b"TOLS");
    out.extend_from_slice(&u32::try_from(entries.len()).unwrap().to_le_bytes());
    for e in entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(trailing);
    out
}

/// A version 0 to 2 entry: x and y, z (a word in version 0), the kind, and in version 2 the
/// word 1.91 drops.
fn old_entry(version: u32, offset: [f32; 3], kind: u16, dropped: u16) -> Vec<u8> {
    let mut e = Vec::new();
    e.extend_from_slice(&offset[0].to_le_bytes());
    e.extend_from_slice(&offset[1].to_le_bytes());
    if version == 0 {
        e.extend_from_slice(&(offset[2] as i16).to_le_bytes());
    } else {
        e.extend_from_slice(&offset[2].to_le_bytes());
    }
    e.extend_from_slice(&kind.to_le_bytes());
    if version == 2 {
        e.extend_from_slice(&dropped.to_le_bytes());
    }
    e
}

/// A version-3 entry: the kind, the offset, standing, sitting, ground and the flags.
fn v3_entry(kind: u16, offset: [f32; 3], words: [i32; 3], flags: u32) -> Vec<u8> {
    let mut e = kind.to_le_bytes().to_vec();
    for v in offset {
        e.extend_from_slice(&v.to_le_bytes());
    }
    for w in words {
        e.extend_from_slice(&w.to_le_bytes());
    }
    e.extend_from_slice(&flags.to_le_bytes());
    e
}

/// Versions 0 to 3 lift as `Slots::parse` reads them, and encode back to their bytes: a
/// version-0 z word (negative here), a version-2 dropped word, trailing bytes.
#[test]
fn slot_versions_0_to_3_lift_and_encode_byte_for_byte() {
    use sims_antics::encode::encode_slot;
    use sims_antics::lift::lift_slot;
    use sims_formats::execution::Slots;

    // (version, entries, trailing bytes, entry size)
    type Case = (u32, Vec<Vec<u8>>, &'static [u8], usize);
    let cases: Vec<Case> = vec![
        (
            0,
            vec![
                old_entry(0, [0.5, -0.75, -3.0], 3, 0),
                old_entry(0, [1.0, 2.0, 7.0], 0, 0),
            ],
            &[],
            12,
        ),
        (1, vec![old_entry(1, [0.25, 1.5, 0.125], 3, 0)], &[0xAB], 14),
        (
            2,
            vec![
                old_entry(2, [0.0, -0.5, 0.0], 3, 0x1234),
                old_entry(2, [2.0, 0.0, 1.0], 1, 0),
            ],
            &[],
            16,
        ),
        (2, vec![old_entry(2, [0.0, 1.0, 0.0], 3, 0)], &[], 16),
        (
            3,
            vec![v3_entry(3, [0.0, -0.75, 0.0], [1, 2, 3], 0x0200)],
            &[1, 2, 3, 4],
            30,
        ),
    ];
    for (version, entries, trailing, stride) in cases {
        let bytes = slot_bytes(version, &entries, trailing);
        assert_eq!(bytes.len(), 16 + entries.len() * stride + trailing.len());
        let parsed = Slots::parse(&bytes).unwrap();
        let lifted = lift_slot(128, "Slots", &bytes).unwrap();
        assert_eq!(lifted.version, version);
        assert_eq!(lifted.entries, parsed.entries, "v{version}");
        assert_eq!(lifted.trailing, trailing, "v{version}");
        // Fields the version does not store take the reader's defaults.
        for slot in &lifted.entries {
            assert_eq!(slot.snap_target, -1, "v{version}");
            assert_eq!(slot.max_size, 100, "v{version}");
            if version < 3 {
                assert_eq!(
                    (slot.standing, slot.sitting, slot.ground, slot.flags),
                    (0, 0, 0, 0)
                );
            }
        }
        if version == 2 {
            let any = entries.iter().any(|e| e[14..16] != [0, 0]);
            assert_eq!(lifted.dropped.is_empty(), !any, "{:?}", lifted.dropped);
        } else {
            assert!(lifted.dropped.is_empty());
        }
        assert_eq!(encode_slot(&lifted).unwrap(), bytes, "v{version}");
    }
    // Version 0 keeps z as read: -3 (a sign-extended word) and 7.
    let v0 = lift_slot(
        128,
        "Slots",
        &slot_bytes(0, &[old_entry(0, [0.0, 0.0, -3.0], 3, 0)], &[]),
    )
    .unwrap();
    assert_eq!(v0.entries[0].offset, [0.0, 0.0, -3.0]);
}

/// The encoder refuses what a version cannot store: a version-0 z that is not a whole 16-bit
/// number, and dropped words on a chunk that is not version 2 or that do not match its entries.
#[test]
fn slot_encoding_refuses_what_the_version_cannot_store() {
    use sims_antics::encode::encode_slot;
    use sims_antics::lift::lift_slot;

    let mut v0 = lift_slot(
        128,
        "Slots",
        &slot_bytes(0, &[old_entry(0, [0.0, 0.0, 1.0], 3, 0)], &[]),
    )
    .unwrap();
    for z in [0.5, 40000.0, -0.0] {
        v0.entries[0].offset[2] = z;
        let err = encode_slot(&v0).unwrap_err().to_string();
        assert!(err.contains("16-bit word"), "{z}: {err}");
    }
    let mut v2 = lift_slot(
        128,
        "Slots",
        &slot_bytes(2, &[old_entry(2, [0.0, 0.0, 1.0], 3, 9)], &[]),
    )
    .unwrap();
    assert_eq!(v2.dropped, [9]);
    v2.dropped.push(1);
    assert!(encode_slot(&v2).is_err());
    v2.dropped.truncate(1);
    v2.version = 3;
    assert!(encode_slot(&v2).is_err());
    // Version 3 leaves the snap target out; the reader gives back -1.
    v2.dropped.clear();
    v2.entries[0].snap_target = 5;
    let bytes = encode_slot(&v2).unwrap();
    assert_eq!(bytes.len(), 16 + 30);
}
