//! Raw round trips, duplicate labels, stray arities, file names, and CLI flags.

use super::*;

#[test]
fn lift_raw_roundtrips_252_instruction_bhav_byte_for_byte() {
    // 252 instructions: node 0 returns true immediately, nodes 1..=251 are trailing raw records.
    let mut instructions = Vec::with_capacity(252);
    instructions.push(Instruction {
        opcode: 2,
        on_true: 0xFE,
        on_false: 0xFE,
        operands: [0, 0, 1, 0, 0, 5, 0, 7],
    });
    for idx in 1..252u16 {
        instructions.push(Instruction {
            opcode: 2,
            on_true: if idx == 251 { 0xfb } else { 0xFE },
            on_false: 0xFF,
            operands: [0, 0, (idx & 0xFF) as u8, 0, 0, 5, 0, 7],
        });
    }
    let orig = BhavChunk {
        id: 4096,
        label: "Long252Tree".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions,
        trailing: vec![0xCA, 0xFE],
    };
    let orig_payload = encode_bhav(&orig).expect("encode 252-ins BHAV");

    let tmp = CleanupDir::new("raw-252");
    let iff_path = tmp.path().join("long252.iff");
    std::fs::write(&iff_path, synthetic_bhav_iff(std::slice::from_ref(&orig))).expect("write iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--raw", "--tree", "4096"])
        .output()
        .expect("run lift --raw on 252-ins BHAV");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    assert!(stdout.contains("raw(0xfb)"), "{stdout}");
    let compiled = compile_antics(&stdout).expect("252-instruction raw lift must recompile");
    let rt_payload = encode_bhav(&compiled.behaviors[&4096]).expect("encode roundtripped");
    assert_eq!(rt_payload, orig_payload);

    // Decoded labeled-CFG counterpart (without `--raw`): must also decode instructions,
    // preserve all 252 records + trailing bytes + `raw(0xfb)`, and round-trip byte-for-byte!
    let dec_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--verify-equiv"])
        .output()
        .expect("run decoded lift on 252-ins BHAV");
    assert!(
        dec_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&dec_out.stderr)
    );
    let dec_stdout = String::from_utf8(dec_out.stdout).expect("utf8 dec stdout");
    assert!(dec_stdout.contains("expr(my.attr[0] := 1)"), "{dec_stdout}");
    assert!(dec_stdout.contains("raw(0xfb)"), "{dec_stdout}");
    assert!(
        dec_stdout.contains("trailing: [0xca, 0xfe]"),
        "{dec_stdout}"
    );
    assert!(
        dec_stdout.contains("// verify-equiv: Equivalent"),
        "expected --verify-equiv on labeled-CFG fallback output:\n{dec_stdout}"
    );
    let dec_compiled =
        compile_antics(&dec_stdout).expect("252-instruction decoded labeled lift must recompile");
    let dec_rt_payload =
        encode_bhav(&dec_compiled.behaviors[&4096]).expect("encode decoded roundtripped");
    assert_eq!(dec_rt_payload, orig_payload);
}

#[test]
fn lift_bulk_raw_compiles_with_duplicate_empty_labels_and_high_flag_variant() {
    let t1 = BhavChunk {
        id: 4096,
        label: String::new(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 1, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    };
    let t2 = BhavChunk {
        id: 4097,
        label: String::new(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 2, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    };
    let t1_variant = BhavChunk {
        id: 4096,
        label: "HighFlagVariant".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFF,
            on_false: 0xFF,
            operands: [0, 0, 9, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    };

    let iff_bytes = write_iff(&[
        ChunkData {
            tag: *b"BHAV",
            id: 4096,
            flags: 0x0100, // high-flag variant sharing ID 4096
            label: t1_variant.label.clone(),
            data: encode_bhav(&t1_variant).expect("encode variant"),
        },
        ChunkData {
            tag: *b"BHAV",
            id: 4096,
            flags: 0, // canonical flags high byte 0
            label: t1.label.clone(),
            data: encode_bhav(&t1).expect("encode t1"),
        },
        ChunkData {
            tag: *b"BHAV",
            id: 4097,
            flags: 0,
            label: t2.label.clone(),
            data: encode_bhav(&t2).expect("encode t2"),
        },
    ])
    .expect("write iff");

    let tmp = CleanupDir::new("dup-labels");
    let iff_path = tmp.path().join("dup_labels.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .arg("--raw")
        .output()
        .expect("run bulk lift --raw");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    let compiled =
        compile_antics(&stdout).expect("bulk raw lift with duplicate labels must compile");
    assert_eq!(compiled.behaviors.len(), 2);
    assert_eq!(
        encode_bhav(&compiled.behaviors[&4096]).unwrap(),
        encode_bhav(&t1).unwrap(),
        "must pick canonical high-flag-byte 0 resource for ID 4096"
    );
    assert_eq!(
        encode_bhav(&compiled.behaviors[&4097]).unwrap(),
        encode_bhav(&t2).unwrap()
    );
}

#[test]
fn lift_verify_equiv_ignores_stray_global_id_arity_in_object_iff() {
    // An object IFF contains a stray BHAV #300 (in the global range 256..=4095) claiming
    // `args: 0`, plus local BHAV #4096 that makes an inline call to global #300 followed by
    // a dead instruction. If `--verify-equiv` trusted stray #300's arity (0 args), it would
    // skip trailing-suffix checks on the inline call and report `Equivalent` even though the
    // real global #300 could read >4 inline args from the dropped dead instruction!
    let stray_global = BhavChunk {
        id: 300,
        label: "StrayGlobal300".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 0, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    };
    let caller = BhavChunk {
        id: 4096,
        label: "CallsGlobal300".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                // Inline call to global #300 (non-0xFF operands) jumping to node 2 then node 1,
                // so structured lifting reorders reachable nodes 1 and 2 after the call!
                opcode: 300,
                on_true: 2,
                on_false: 0xFF,
                operands: [1, 0, 2, 0, 3, 0, 4, 0],
            },
            Instruction {
                opcode: 2,
                on_true: 0xFE,
                on_false: 0xFE,
                operands: [0, 0, 1, 0, 0, 5, 0, 7],
            },
            Instruction {
                opcode: 2,
                on_true: 1,
                on_false: 1,
                operands: [0, 0, 2, 0, 0, 5, 0, 7],
            },
        ],
        trailing: Vec::new(),
    };

    let tmp = CleanupDir::new("stray-global-arity");
    let iff_path = tmp.path().join("stray_global.iff");
    std::fs::write(&iff_path, synthetic_bhav_iff(&[stray_global, caller])).expect("write iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--relax-padding", "--verify-equiv"])
        .output()
        .expect("run lift --verify-equiv");
    assert!(
        out.status.success(),
        "unknown-arity global #300 must fall back to protected labeled-CFG and verify Equivalent;\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("structured lift fallback"),
        "must NOT trust stray global #300 arity=0 to structurally reorder nodes after call #300:\n{stdout}"
    );
    assert!(
        stdout.contains("// verify-equiv: Equivalent"),
        "protected labeled-CFG fallback must prove Equivalent:\n{stdout}"
    );

    // Conversely, a local BHAV #4097 (in 4096..=8191) declaring `args: 7` IS resolved
    // from this IFF, so structured lifting refuses to drop/reorder the following extended-arg
    // record (even under `--relax-padding`!), falls back to decoded labeled-CFG preserving the
    // extended argument bytes, and `--verify-equiv` verifies it `Equivalent`!
    let local_7arg = BhavChunk {
        id: 4097,
        label: "LocalSevenArgs".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 7,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 0, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    };
    let caller_local = BhavChunk {
        id: 4098,
        label: "CallsLocal7Arg".to_owned(),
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
                // Unreachable NotifyIdle carrying extended arg 7 in operand byte 0 (`0x99`)!
                opcode: 49,
                on_true: 0xFE,
                on_false: 0xFF,
                operands: [0x99, 0, 0, 0, 0, 0, 0, 0],
            },
        ],
        trailing: Vec::new(),
    };
    let local_iff_path = tmp.path().join("local_7arg.iff");
    std::fs::write(
        &local_iff_path,
        synthetic_bhav_iff(&[local_7arg, caller_local]),
    )
    .expect("write local_7arg.iff");

    let ext_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&local_iff_path)
        .args(["--tree", "4098", "--relax-padding", "--verify-equiv"])
        .output()
        .expect("run lift --relax-padding --verify-equiv on 7-arg local call");
    assert!(
        ext_out.status.success(),
        "7-arg local call fallback must preserve extended args and prove Equivalent;\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&ext_out.stdout),
        String::from_utf8_lossy(&ext_out.stderr)
    );
    let ext_stdout = String::from_utf8_lossy(&ext_out.stdout);
    assert!(
        ext_stdout.contains("structured lift fallback")
            && ext_stdout.contains("notify_idle() pad(0: 0x99)"),
        "expected labeled-CFG fallback preserving arg-7 byte 0x99:\n{ext_stdout}"
    );
    assert!(
        ext_stdout.contains("// verify-equiv: Equivalent"),
        "expected Equivalent on protected labeled-CFG fallback:\n{ext_stdout}"
    );
}

#[cfg(unix)]
#[test]
fn lift_sanitizes_newlines_and_escapes_in_input_filenames() {
    let empty_iff = write_iff(&[]).expect("write empty iff");
    let tmp = CleanupDir::new("sanitize-filename");
    let weird_path = tmp.path().join("evil\n\x1b[31m_file.iff");
    std::fs::write(&weird_path, &empty_iff).expect("write weird filename iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&weird_path)
        .output()
        .expect("run lift on weird filename");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    assert!(
        !stdout.contains('\x1b'),
        "raw ESC leaked in stdout: {stdout}"
    );
    assert_eq!(
        stdout.lines().count(),
        1,
        "newline in filename must not break out of comment line:\n{stdout}"
    );
    assert!(
        stdout.starts_with("// no BHAV chunks found in "),
        "{stdout}"
    );
    assert!(stdout.contains("\\n\\x1b[31m_file.iff"), "{stdout}");
}

#[test]
fn lift_relax_padding_cli_flag_and_raw_conflict() {
    let dirty = BhavChunk {
        id: 4096,
        label: "DirtyNotify".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            // NotifyIdle (opcode 49) with dirty Edith padding byte 3 = 0x42.
            opcode: 49,
            on_true: 0xFE,
            on_false: 0xFD,
            operands: [0, 0, 0, 0x42, 0, 0, 0, 0],
        }],
        trailing: Vec::new(),
    };
    let tmp = CleanupDir::new("relax-padding");
    let iff_path = tmp.path().join("dirty.iff");
    std::fs::write(&iff_path, synthetic_bhav_iff(&[dirty])).expect("write iff");

    // Default (strict_padding: true): preserves dirty padding with a `pad` clause.
    let strict_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--verify-equiv"])
        .output()
        .expect("run strict lift");
    assert!(strict_out.status.success());
    let strict_stdout = String::from_utf8_lossy(&strict_out.stdout);
    assert!(
        strict_stdout.contains("notify_idle() pad(3: 0x42);"),
        "{strict_stdout}"
    );
    assert!(
        strict_stdout.contains("// verify-equiv: Equivalent"),
        "{strict_stdout}"
    );

    // `--relax-padding`: strips verified-ignored padding, emits `notify_idle();`, still Equivalent!
    let relaxed_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--relax-padding", "--verify-equiv"])
        .output()
        .expect("run relaxed lift");
    assert!(relaxed_out.status.success());
    let relaxed_stdout = String::from_utf8_lossy(&relaxed_out.stdout);
    assert!(
        relaxed_stdout.contains("notify_idle();"),
        "{relaxed_stdout}"
    );
    assert!(!relaxed_stdout.contains("op 0x"), "{relaxed_stdout}");
    assert!(
        relaxed_stdout.contains("// verify-equiv: Equivalent"),
        "{relaxed_stdout}"
    );

    // `--raw --relax-padding` is rejected cleanly.
    let conflict = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--raw", "--relax-padding"])
        .output()
        .expect("run conflicting --raw --relax-padding");
    assert!(!conflict.status.success());
    assert!(
        String::from_utf8_lossy(&conflict.stderr).contains("--relax-padding"),
        "stderr: {}",
        String::from_utf8_lossy(&conflict.stderr)
    );
}

#[test]
fn lift_emits_symbol_comments_by_default_and_no_comments_disables_them() {
    use sims_antics::encode::{encode_bcon, encode_string_table};
    use sims_antics::ir::{BconChunk, StringEntry, StringFormat, StringTableChunk};

    let src = r#"
        tree 4096 "EatSnack" (args: 0, locals: 0) {
            my.motive[7] += bcon[0];
            if my.person[58] >= 18 {
                action_string(table: 300, index: 1);
                call 4097(0, 0, 0, 0);
            }
            return true;
        }
        tree 4097 "open" (args: 0, locals: 0) {
            return true;
        }
    "#;
    let compiled = compile_antics(src).expect("compile");
    let bcon = BconChunk {
        id: 4096,
        label: "FridgeTuning".to_owned(),
        flags: 0,
        values: vec![35],
        trailing: Vec::new(),
    };
    let str300 = StringTableChunk::new(
        *b"STR#",
        300,
        "Actions",
        StringFormat::Localized,
        vec![StringEntry::english("Have a Snack\n\x1b[31mNow")],
    );
    let iff_bytes = write_iff(&[
        ChunkData {
            tag: *b"BHAV",
            id: 4096,
            flags: 0,
            label: "EatSnack".to_owned(),
            data: encode_bhav(&compiled.behaviors[&4096]).unwrap(),
        },
        ChunkData {
            tag: *b"BHAV",
            id: 4097,
            flags: 0,
            label: "open".to_owned(),
            data: encode_bhav(&compiled.behaviors[&4097]).unwrap(),
        },
        ChunkData {
            tag: *b"BCON",
            id: 4096,
            flags: 0,
            label: bcon.label.clone(),
            data: encode_bcon(&bcon).unwrap(),
        },
        ChunkData {
            tag: *b"STR#",
            id: 300,
            flags: 0,
            label: str300.label.clone(),
            data: encode_string_table(&str300).unwrap(),
        },
    ])
    .expect("write iff");

    let tmp = CleanupDir::new("symbol-comments");
    let iff_path = tmp.path().join("annotated.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write iff");

    // Default CLI `lift --verify-equiv`: comments enabled, control chars sanitized, compiles & proves Equivalent!
    let with_comments = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--verify-equiv"])
        .output()
        .expect("run lift with default comments");
    assert!(
        with_comments.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&with_comments.stderr)
    );
    let stdout = String::from_utf8(with_comments.stdout).expect("utf8 stdout");
    assert!(
        !stdout.contains('\x1b'),
        "control char leaked into comment:\n{stdout}"
    );
    assert!(
        stdout.contains("// Hunger, bcon[0:0] = 35 (\"FridgeTuning\")"),
        "{stdout}"
    );
    assert!(stdout.contains("// Age"), "{stdout}");
    assert!(stdout.contains("// \"Have a Snack [31mNow\""), "{stdout}");
    assert!(stdout.contains("// \"open\""), "{stdout}");
    assert!(stdout.contains("// verify-equiv: Equivalent"), "{stdout}");

    // `--no-comments`: suppresses inline symbol comments while preserving tree header & verify-equiv.
    let without_comments = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--no-comments", "--verify-equiv"])
        .output()
        .expect("run lift --no-comments");
    assert!(without_comments.status.success());
    let plain_stdout = String::from_utf8(without_comments.stdout).expect("utf8 stdout");
    assert!(!plain_stdout.contains("// Hunger"), "{plain_stdout}");
    assert!(!plain_stdout.contains("// Age"), "{plain_stdout}");
    assert!(!plain_stdout.contains("// \"open\""), "{plain_stdout}");
    assert!(
        plain_stdout.contains("// verify-equiv: Equivalent"),
        "{plain_stdout}"
    );
}
