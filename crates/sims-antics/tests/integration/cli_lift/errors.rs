//! Error cases, broken pipes, FIFOs, odd paths and names, frame sizes, and bulk failures.

use super::*;

#[test]
fn lift_error_cases_return_nonzero_without_panicking() {
    let compiled = compile_pack_dir(&open_pack_dir()).expect("compile open-pack");
    let tmp = CleanupDir::new("errors");
    let far_path = tmp.path().join("open-pack.far");
    std::fs::write(&far_path, &compiled.far_bytes).expect("write far");
    let tv = compiled
        .objects
        .iter()
        .find(|o| o.iff_name == "open_tv.iff")
        .expect("open_tv.iff");
    let tv_path = tmp.path().join("open_tv.iff");
    std::fs::write(&tv_path, &tv.object.iff_bytes).expect("write iff");
    let corrupt_iff = tmp.path().join("corrupt.iff");
    std::fs::write(&corrupt_iff, b"not an iff").expect("write corrupt iff");
    let corrupt_far = tmp.path().join("corrupt.far");
    std::fs::write(&corrupt_far, b"not a far").expect("write corrupt far");

    // 1. Missing `--entry` and `--list` on `.far`.
    let no_entry = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .output()
        .expect("run lift on far without entry/list");
    assert!(!no_entry.status.success());
    let stderr = String::from_utf8_lossy(&no_entry.stderr);
    assert!(
        stderr.contains("--list") && stderr.contains("--entry"),
        "{stderr}"
    );

    // 2. Unknown `--tree`.
    let bad_tree = Command::new(cli_bin())
        .args(["lift"])
        .arg(&tv_path)
        .args(["--tree", "9999"])
        .output()
        .expect("run lift unknown tree");
    assert!(!bad_tree.status.success());
    assert!(
        String::from_utf8_lossy(&bad_tree.stderr).contains("9999"),
        "{}",
        String::from_utf8_lossy(&bad_tree.stderr)
    );

    // 3. Nonexistent file.
    let missing = Command::new(cli_bin())
        .args(["lift"])
        .arg(tmp.path().join("does_not_exist.iff"))
        .output()
        .expect("run lift missing file");
    assert!(!missing.status.success());
    assert!(
        !String::from_utf8_lossy(&missing.stderr).contains("panicked"),
        "{}",
        String::from_utf8_lossy(&missing.stderr)
    );

    // 4. Directory passed as input.
    let dir_input = Command::new(cli_bin())
        .args(["lift"])
        .arg(tmp.path())
        .output()
        .expect("run lift on dir");
    assert!(!dir_input.status.success());
    assert!(String::from_utf8_lossy(&dir_input.stderr).contains("not a regular file"));

    // 5. `--entry` on non-FAR file.
    let entry_on_iff = Command::new(cli_bin())
        .args(["lift"])
        .arg(&tv_path)
        .args(["--entry", "open_tv.iff"])
        .output()
        .expect("run lift --entry on iff");
    assert!(!entry_on_iff.status.success());
    assert!(String::from_utf8_lossy(&entry_on_iff.stderr).contains("--entry"));

    // 6. Malformed `.iff` and `.far`.
    for path in [&corrupt_iff, &corrupt_far] {
        let out = Command::new(cli_bin())
            .args(["lift"])
            .arg(path)
            .arg("--list")
            .output()
            .expect("run lift on corrupt file");
        assert!(!out.status.success());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("panicked"));
    }

    // 7. Conflicting flag combinations.
    for extra in [
        vec!["--list", "--tree", "4096"],
        vec!["--raw", "--verify-equiv"],
        vec!["--tree", "4096", "--filter", "Init"],
    ] {
        let out = Command::new(cli_bin())
            .args(["lift"])
            .arg(&tv_path)
            .args(extra)
            .output()
            .expect("run conflicting flags");
        assert!(!out.status.success());
    }
}

#[test]
fn lift_handles_broken_pipe_cleanly_without_panicking() {
    // Generate a large IFF (>200 KiB of `.antics` text) so stdout exceeds the OS pipe buffer
    // and reliably hits `BrokenPipe` once the reader closes its end early.
    let mut trees = Vec::new();
    for idx in 0..300u16 {
        let mut instructions = Vec::new();
        for step in 0..20u8 {
            instructions.push(Instruction {
                opcode: 2,
                on_true: if step + 1 < 20 { step + 1 } else { 0xFE },
                on_false: 0xFF,
                operands: [0, 0, i16::from(step).to_le_bytes()[0], 0, 0, 5, 0, 7],
            });
        }
        trees.push(BhavChunk {
            id: 4096 + idx,
            label: format!("Tree_{idx}"),
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions,
            trailing: Vec::new(),
        });
    }
    let iff_bytes = synthetic_bhav_iff(&trees);
    let tmp = CleanupDir::new("broken-pipe");
    let iff_path = tmp.path().join("many_trees.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write many_trees.iff");

    let mut child = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sims-antics lift");

    // Read just a few bytes and drop stdout immediately (simulating `| head -n 1`).
    if let Some(mut stdout) = child.stdout.take() {
        let mut buf = [0u8; 32];
        let _ = stdout.read(&mut buf);
        drop(stdout);
    }

    let output = child.wait_with_output().expect("wait child");
    assert!(
        output.status.success(),
        "broken pipe should exit cleanly; status={:?}, stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on broken pipe, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn lift_raw_preserves_trailing_bytes_out_of_range_targets_and_escapes_control_labels() {
    let orig = BhavChunk {
        id: 4096,
        label: "Raw\x1b[31mTest\x07\x7f0m".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 2,
        locals: 3,
        revision: 0x1234_5678,
        instructions: vec![Instruction {
            opcode: 0x0042,
            // Out-of-range node target (5 >= 1) and reserved byte 251 (0xfb).
            on_true: 0x05,
            on_false: 0xfb,
            operands: [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88],
        }],
        trailing: vec![0xDE, 0xAD, 0xBE, 0xEF],
    };
    let orig_payload = encode_bhav(&orig).expect("encode orig BHAV");
    let iff_bytes = synthetic_bhav_iff(std::slice::from_ref(&orig));

    let tmp = CleanupDir::new("raw-roundtrip");
    let iff_path = tmp.path().join("raw_exact.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--raw", "--tree", "4096"])
        .output()
        .expect("run lift --raw");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
    // Must not emit raw ASCII ESC/BEL/DEL control bytes to stdout.
    assert!(
        !stdout.contains('\x1b'),
        "raw ESC leaked to stdout: {stdout}"
    );
    assert!(
        !stdout.contains('\x07'),
        "raw BEL leaked to stdout: {stdout}"
    );
    assert!(
        !stdout.contains('\x7f'),
        "raw DEL leaked to stdout: {stdout}"
    );
    assert!(stdout.contains("\\x1b"), "{stdout}");
    assert!(stdout.contains("raw(0x05)"), "{stdout}");
    assert!(stdout.contains("raw(0xfb)"), "{stdout}");
    assert!(
        stdout.contains("trailing: [0xde, 0xad, 0xbe, 0xef]"),
        "{stdout}"
    );

    // Recompile stdout in memory and compare encoded BHAV payload byte-for-byte.
    let compiled = compile_antics(&stdout).expect("raw lift output must compile cleanly");
    let roundtripped = compiled.behaviors.get(&4096).expect("compiled tree 4096");
    assert_eq!(
        roundtripped.label, orig.label,
        "label must round-trip losslessly"
    );
    let roundtripped_payload = encode_bhav(roundtripped).expect("encode roundtripped BHAV");
    assert_eq!(
        roundtripped_payload, orig_payload,
        "raw lifted output must re-encode byte-for-byte identically"
    );

    // Also verify Unicode C1 CSI (`U+009B`) is escaped in `format_bhav_antics` and round-trips.
    let c1_tree = BhavChunk {
        label: "C1\u{009b}31m".to_owned(),
        ..orig
    };
    let c1_src = sims_antics::lift::format_bhav_antics(&c1_tree);
    assert!(!c1_src.contains('\u{009b}'), "{c1_src}");
    let c1_rt = compile_antics(&c1_src).expect("C1 escaped source compiles");
    assert_eq!(c1_rt.behaviors[&4096].label, c1_tree.label);
}

#[test]
fn lift_unicode_windows1252_case_folding_and_ambiguity() {
    let make_iff = |label: &str, val: u8| {
        synthetic_bhav_iff(&[BhavChunk {
            id: 4096,
            label: label.to_owned(),
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![Instruction {
                opcode: 2,
                on_true: 0xFE,
                on_false: 0xFE,
                operands: [0, 0, val, 0, 0, 5, 0, 7],
            }],
            trailing: Vec::new(),
        }])
    };

    let sink_iff = make_iff("EvierInit", 11);
    let cafe_a = make_iff("CafeA", 21);
    let cafe_b = make_iff("CafeB", 22);

    let far_bytes = package_far(&[
        ("Objets\\Évier.iff", &sink_iff),
        ("Objets\\Alpha\\Café.iff", &cafe_a),
        ("Objets\\Beta\\café.iff", &cafe_b),
    ])
    .expect("package_far with Windows-1252 names");

    let tmp = CleanupDir::new("win1252-case");
    let far_path = tmp.path().join("french.far");
    std::fs::write(&far_path, &far_bytes).expect("write french.far");

    // Case-insensitive exact match across `É` / `é` and `\` / `/`.
    let exact_ci = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "objets/évier.iff", "--tree", "4096"])
        .output()
        .expect("case-folded accented exact match");
    assert!(
        exact_ci.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&exact_ci.stderr)
    );
    assert!(String::from_utf8_lossy(&exact_ci.stdout).contains("my.attr[0] := 11"));

    // Unique basename match across `É` / `é`.
    let basename_ci = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "évier.iff", "--tree", "4096"])
        .output()
        .expect("case-folded accented basename match");
    assert!(
        basename_ci.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&basename_ci.stderr)
    );
    assert!(String::from_utf8_lossy(&basename_ci.stdout).contains("my.attr[0] := 11"));

    // Ambiguous accented match (`Café.iff` vs `café.iff` queried as `CAFÉ.IFF`).
    let ambig = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "CAFÉ.IFF", "--tree", "4096"])
        .output()
        .expect("ambiguous accented match");
    assert!(!ambig.status.success());
    let stderr = String::from_utf8_lossy(&ambig.stderr);
    assert!(stderr.contains("ambiguous"), "{stderr}");
    assert!(stderr.contains("Objets\\Alpha\\Café.iff"), "{stderr}");
    assert!(stderr.contains("Objets\\Beta\\café.iff"), "{stderr}");
}

#[test]
fn lift_0x8002_high_byte_locals_matches_vm_frame_dimensions() {
    // Format 0x8002 with locals = 0x0100: `sims-vm` truncates locals to u8 (0 locals),
    // so assigning `local[0] := 1` traps at runtime. Structured lifting must NOT promote
    // this to `locals: 255`, and the equivalence checker must detect divergence against
    // a 1-local tree.
    let orig = BhavChunk {
        id: 4096,
        label: "HighByteLocals".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0x0100,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFF,
            // local[0] := 1 (scope 25 = local, op 5 = Set, scope 7 = literal 1)
            operands: [0, 0, 1, 0, 0, 5, 25, 7],
        }],
        trailing: Vec::new(),
    };
    let one_local = BhavChunk {
        locals: 1,
        ..orig.clone()
    };

    // Equivalence checker must report Counterexample (0 effective locals vs 1 local).
    let eq = check_bhav_equivalent(&orig, &one_local, &EquivOptions::default());
    assert!(
        matches!(eq, EquivResult::Counterexample { .. }),
        "expected Counterexample when original has 0x0100 (0 effective) locals vs 1 local, got {eq:?}"
    );

    // CLI `lift --verify-equiv` keeps effective `locals: 0` (never promoting to 255!) and
    // preserves the trapping instruction via inline `op 0x0002 (...)` so it stays Equivalent.
    let tmp = CleanupDir::new("high-byte-locals");
    let iff_path = tmp.path().join("high_locals.iff");
    std::fs::write(&iff_path, synthetic_bhav_iff(&[orig])).expect("write iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--verify-equiv"])
        .output()
        .expect("run lift on 0x0100 locals");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("locals: 0"),
        "must preserve effective 0 locals (not promote to 255):\n{stdout}"
    );
    assert!(
        stdout.contains("op 0x0002"),
        "out-of-bounds local[0] with locals: 0 must stay as inline raw op:\n{stdout}"
    );
    assert!(
        stdout.contains("// verify-equiv: Equivalent"),
        "inline raw op with locals: 0 is genuinely trace-equivalent to 0x0100 locals:\n{stdout}"
    );
}

#[test]
fn lift_bulk_returns_nonzero_when_any_bhav_is_malformed() {
    let valid = BhavChunk {
        id: 4096,
        label: "ValidTree".to_owned(),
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
    let iff_bytes = write_iff(&[
        ChunkData {
            tag: *b"BHAV",
            id: valid.id,
            flags: 0,
            label: valid.label.clone(),
            data: encode_bhav(&valid).expect("encode valid"),
        },
        ChunkData {
            tag: *b"BHAV",
            id: 4097,
            flags: 0,
            label: "TruncatedTree".to_owned(),
            data: vec![0x02, 0x80, 0x01],
        },
    ])
    .expect("write mixed iff");

    let tmp = CleanupDir::new("bulk-malformed");
    let iff_path = tmp.path().join("mixed.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write mixed.iff");

    let out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .output()
        .expect("run bulk lift on mixed iff");
    assert!(
        !out.status.success(),
        "bulk lift must fail when a BHAV fails to parse"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("ValidTree"),
        "valid BHAV should still be emitted:\n{stdout}"
    );
    assert!(
        stdout.contains("failed to parse BHAV"),
        "malformed BHAV comment should be emitted:\n{stdout}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("failed to parse 1 BHAV"),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// Subprocess hang-watchdog timeout in a CLI integration test (not simulation logic).
#[cfg(unix)]
#[test]
#[allow(clippy::disallowed_methods)]
fn lift_rejects_unix_fifo_without_blocking() {
    use std::time::{Duration, Instant};

    let tmp = CleanupDir::new("fifo");
    let fifo_path = tmp.path().join("pipe.iff");
    let status = Command::new("mkfifo")
        .arg(&fifo_path)
        .status()
        .expect("mkfifo should be available on Unix");
    assert!(status.success(), "mkfifo failed");

    let mut child = Command::new(cli_bin())
        .args(["lift"])
        .arg(&fifo_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn sims-antics lift on fifo");

    let deadline = Instant::now() + Duration::from_secs(5);
    let exited = loop {
        if let Some(st) = child.try_wait().expect("try_wait") {
            break Some(st);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    let st = exited.expect("sims-antics lift blocked on FIFO instead of rejecting it");
    assert!(!st.success(), "FIFO input must exit non-zero");
    let mut stderr = String::new();
    if let Some(mut err_pipe) = child.stderr.take() {
        let _ = err_pipe.read_to_string(&mut stderr);
    }
    assert!(stderr.contains("not a regular file"), "stderr: {stderr}");
}

#[cfg(unix)]
#[test]
fn lift_handles_non_utf8_unix_path_without_panicking() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let tmp = CleanupDir::new("non-utf8");
    let mut raw_path = tmp.path().as_os_str().as_encoded_bytes().to_vec();
    raw_path.push(b'/');
    raw_path.extend_from_slice(b"bad_\xff_name.iff");
    let os_path = OsString::from_vec(raw_path);

    // On filesystems that allow non-UTF-8 filenames (e.g. Linux ext4), write a real IFF and
    // verify `lift` succeeds; on filesystems that reject invalid UTF-8 (e.g. macOS APFS),
    // verify `lift` returns a clean error and does NOT panic.
    let valid_iff = synthetic_bhav_iff(&[BhavChunk {
        id: 4096,
        label: "NonUtf8PathTree".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 7, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    }]);
    let created = std::fs::write(&os_path, &valid_iff).is_ok();

    let out = Command::new(cli_bin())
        .arg("lift")
        .arg(&os_path)
        .arg("--tree")
        .arg("4096")
        .output()
        .expect("run lift with non-UTF-8 path");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("panicked"),
        "CLI panicked on non-UTF-8 path: {stderr}"
    );
    if created {
        assert!(out.status.success(), "stderr: {stderr}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("my.attr[0] := 7"));
    } else {
        assert!(!out.status.success());
    }
}
