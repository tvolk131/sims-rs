//! Listing, filtering and resolving entries, and structured flow around inline raw ops.

use super::*;

#[test]
fn lift_far_list_filter_entry_structured_verify_and_raw() {
    let compiled = compiled_open_pack();
    let tmp = CleanupDir::new("open-pack");
    let far_path = tmp.path().join("open-pack.far");
    std::fs::write(&far_path, &compiled.far_bytes).expect("write open-pack.far");

    let fridge = compiled
        .objects
        .iter()
        .find(|o| o.iff_name == "open_fridge.iff")
        .expect("open_fridge.iff in open-pack");
    let fridge_path = tmp.path().join("open_fridge.iff");
    std::fs::write(&fridge_path, &fridge.object.iff_bytes).expect("write open_fridge.iff");

    let cwd = tmp.path().join("cwd");
    std::fs::create_dir_all(&cwd).expect("create empty cwd");
    let before_files = list_dir_entries(tmp.path());
    let before_cwd = list_dir_entries(&cwd);
    let before_far_bytes = std::fs::read(&far_path).expect("read far before");
    let before_fridge_bytes = std::fs::read(&fridge_path).expect("read fridge before");

    // 1. `lift <open-pack.far> --list` lists all 27 `.iff` entries in sorted order.
    let list_far = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .arg("--list")
        .output()
        .expect("run lift --list on far");
    assert!(
        list_far.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_far.stderr)
    );
    let far_lines: Vec<String> = String::from_utf8_lossy(&list_far.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        far_lines.len(),
        27,
        "expected 27 IFF entries: {far_lines:?}"
    );
    let mut sorted_lines = far_lines.clone();
    sorted_lines.sort();
    assert_eq!(far_lines, sorted_lines, "FAR listing must be sorted");
    assert!(far_lines.iter().any(|l| l == "open_tv.iff"));
    assert!(far_lines.iter().any(|l| l == "open_fridge.iff"));

    // 2. `lift <open-pack.far> --list --filter TV` filters case-insensitively.
    let filter_far = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--list", "--filter", "TV"])
        .output()
        .expect("run lift --list --filter on far");
    assert!(
        filter_far.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&filter_far.stderr)
    );
    let filtered_lines: Vec<String> = String::from_utf8_lossy(&filter_far.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(filtered_lines, vec!["open_tv.iff".to_owned()]);

    // 3. `lift <open-pack.far> --entry open_tv.iff --list` prints sorted BHAV table.
    let list_tv = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "open_tv.iff", "--list"])
        .output()
        .expect("run lift --entry open_tv.iff --list");
    assert!(
        list_tv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_tv.stderr)
    );
    let tv_table = String::from_utf8_lossy(&list_tv.stdout);
    assert!(
        tv_table.contains("4096") && tv_table.contains("0x1000"),
        "{tv_table}"
    );
    assert!(
        tv_table.contains("4103")
            && tv_table.contains("0x1007")
            && tv_table.contains("WatchTV")
            && tv_table.contains("structured"),
        "{tv_table}"
    );
    // Row IDs in table order (skipping the `// arity sources` header and column titles).
    let row_ids: Vec<u16> = tv_table
        .lines()
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect();
    let pos_4096 = row_ids.iter().position(|&id| id == 4096).expect("4096 row");
    let pos_4103 = row_ids.iter().position(|&id| id == 4103).expect("4103 row");
    assert!(pos_4096 < pos_4103, "BHAV table must be sorted by ID");
    assert!(
        row_ids.windows(2).all(|w| w[0] < w[1]),
        "BHAV table must be sorted by ID: {row_ids:?}"
    );

    // 3b. `--list --filter` on BHAVs matches both name and hex ID.
    let filter_tv = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "open_tv.iff", "--list", "--filter", "0x1007"])
        .output()
        .expect("run lift --list --filter on BHAVs");
    assert!(filter_tv.status.success());
    let filter_tv_out = String::from_utf8_lossy(&filter_tv.stdout);
    assert!(filter_tv_out.contains("WatchTV"), "{filter_tv_out}");
    assert!(!filter_tv_out.contains("Init"), "{filter_tv_out}");

    // 4. `lift <open-pack.far> --entry open_tv.iff --tree 4210 --verify-equiv`: the watch
    //    loop the Watch TV entry runs once the Sim stands at the set.
    let watch_tv = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "open_tv.iff", "--tree", "4210", "--verify-equiv"])
        .output()
        .expect("run lift --tree 4210 --verify-equiv");
    assert!(
        watch_tv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&watch_tv.stderr)
    );
    let watch_stdout = String::from_utf8_lossy(&watch_tv.stdout);
    assert!(watch_stdout.contains("tree 4210"), "{watch_stdout}");
    assert!(watch_stdout.contains("while "), "{watch_stdout}");
    assert!(
        !watch_stdout.contains("op 0x"),
        "structured output must contain zero raw op instructions:\n{watch_stdout}"
    );
    assert!(
        watch_stdout.contains("// verify-equiv: Equivalent"),
        "expected Equivalent comment:\n{watch_stdout}"
    );

    // 4b. Hex `--tree 0x1072` produces identical output.
    let watch_hex = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args([
            "--entry",
            "open_tv.iff",
            "--tree",
            "0x1072",
            "--verify-equiv",
        ])
        .output()
        .expect("run lift --tree 0x1072 --verify-equiv");
    assert!(watch_hex.status.success());
    assert_eq!(watch_hex.stdout, watch_tv.stdout);

    // 5. `lift <open_fridge.iff> --raw --tree 4099` emits low-level byte-exact `.antics`.
    let fridge_raw = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&fridge_path)
        .args(["--raw", "--tree", "4099"])
        .output()
        .expect("run lift --raw --tree 4099");
    assert!(
        fridge_raw.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&fridge_raw.stderr)
    );
    let raw_stdout = String::from_utf8(fridge_raw.stdout).expect("utf8 stdout");
    assert!(
        raw_stdout.contains("tree 4099 \"CookMeal\""),
        "{raw_stdout}"
    );
    assert!(raw_stdout.contains("@n0:"), "{raw_stdout}");
    assert!(raw_stdout.contains("op 0x"), "{raw_stdout}");
    let raw_recompiled = compile_antics(&raw_stdout).expect("raw fridge tree compiles");
    let orig_fridge_4099 = encode_bhav(&fridge.object.behaviors[&4099]).expect("encode orig 4099");
    let rt_fridge_4099 =
        encode_bhav(&raw_recompiled.behaviors[&4099]).expect("encode roundtripped 4099");
    assert_eq!(
        rt_fridge_4099, orig_fridge_4099,
        "raw lift of open_fridge.iff #4099 must round-trip byte-for-byte"
    );

    // 5b. Lifting all BHAVs of `open_tv.iff` with `--verify-equiv` succeeds with 0 raw ops.
    let all_tv = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "open_tv.iff", "--verify-equiv"])
        .output()
        .expect("run lift all trees with --verify-equiv");
    assert!(
        all_tv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&all_tv.stderr)
    );
    let all_tv_out = String::from_utf8_lossy(&all_tv.stdout);
    assert!(all_tv_out.contains("tree 4096"), "{all_tv_out}");
    assert!(all_tv_out.contains("tree 4103"), "{all_tv_out}");
    assert!(!all_tv_out.contains("op 0x"), "{all_tv_out}");
    assert!(
        all_tv_out.matches("// verify-equiv: Equivalent").count() >= 17,
        "expected all 17 TV BHAVs verified Equivalent:\n{all_tv_out}"
    );

    // 5c. Lifting with `--filter` (without `--list`) lifts only matching trees.
    let filtered_lift = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "open_tv.iff", "--filter", "WatchTv"])
        .output()
        .expect("run lift --filter WatchTv");
    assert!(filtered_lift.status.success());
    let filtered_lift_out = String::from_utf8_lossy(&filtered_lift.stdout);
    assert!(
        filtered_lift_out.contains("tree 4103"),
        "{filtered_lift_out}"
    );
    assert!(
        !filtered_lift_out.contains("tree 4096"),
        "{filtered_lift_out}"
    );

    // 6. Verify stdout-only guarantee: zero files created in temp dir or cwd, and inputs unchanged.
    let after_files = list_dir_entries(tmp.path());
    let after_cwd = list_dir_entries(&cwd);
    assert_eq!(
        before_files, after_files,
        "lift must never write files to fixture dir"
    );
    assert_eq!(
        before_cwd, after_cwd,
        "lift must never write files to working directory"
    );
    assert!(after_cwd.is_empty(), "cwd must remain empty");
    assert_eq!(
        before_far_bytes,
        std::fs::read(&far_path).expect("read far after"),
        "lift must never modify input .far"
    );
    assert_eq!(
        before_fridge_bytes,
        std::fs::read(&fridge_path).expect("read fridge after"),
        "lift must never modify input .iff"
    );
}

#[test]
fn lift_far_entry_resolution_exact_case_slash_suffix_and_ambiguous() {
    let iff_a = synthetic_bhav_iff(&[BhavChunk {
        id: 4096,
        label: "AlphaInit".to_owned(),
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
    }]);
    let iff_b = synthetic_bhav_iff(&[BhavChunk {
        id: 4096,
        label: "BetaInit".to_owned(),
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
    }]);
    let iff_c = synthetic_bhav_iff(&[BhavChunk {
        id: 4096,
        label: "UniqueInit".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 3, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    }]);

    let far_bytes = package_far(&[
        ("Objects\\Alpha\\shared.iff", &iff_a),
        ("Objects\\Beta\\shared.iff", &iff_b),
        ("Objects\\Single\\unique_item.iff", &iff_c),
        // 5-byte UTF-8 non-IFF entry where `len() - 4` falls mid-character (`é` = 2 UTF-8 bytes)
        ("\u{00e9}abc", b"not-an-iff"),
    ])
    .expect("package_far");

    let tmp = CleanupDir::new("resolve");
    // Extensionless file with FAR magic to verify content-based FAR detection too.
    let far_path = tmp.path().join("archive_without_ext.bin");
    std::fs::write(&far_path, &far_bytes).expect("write archive");

    // Listing `.iff` entries skips non-IFF entries (including multi-byte UTF-8 names) without panicking.
    let list_res = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .arg("--list")
        .output()
        .expect("list archive with utf8 non-iff entry");
    assert!(
        list_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_res.stderr)
    );
    let listed: Vec<&str> = std::str::from_utf8(&list_res.stdout)
        .expect("utf8 stdout")
        .lines()
        .collect();
    assert_eq!(
        listed,
        vec![
            "Objects\\Alpha\\shared.iff",
            "Objects\\Beta\\shared.iff",
            "Objects\\Single\\unique_item.iff",
        ]
    );

    // Exact match.
    let exact = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "Objects\\Alpha\\shared.iff", "--tree", "4096"])
        .output()
        .expect("exact match");
    assert!(
        exact.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&exact.stderr)
    );
    let exact_out = String::from_utf8_lossy(&exact.stdout);
    assert!(exact_out.contains("AlphaInit"), "{exact_out}");
    assert!(exact_out.contains("my.attr[0] := 1"), "{exact_out}");

    // Case-insensitive + forward-slash normalized match.
    let ci_slash = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "objects/beta/SHARED.IFF", "--tree", "4096"])
        .output()
        .expect("ci slash match");
    assert!(
        ci_slash.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ci_slash.stderr)
    );
    let ci_out = String::from_utf8_lossy(&ci_slash.stdout);
    assert!(ci_out.contains("BetaInit"), "{ci_out}");
    assert!(ci_out.contains("my.attr[0] := 2"), "{ci_out}");

    // Unique basename match.
    let unique = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "unique_item.iff", "--tree", "4096"])
        .output()
        .expect("unique basename match");
    assert!(
        unique.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&unique.stderr)
    );
    let unique_out = String::from_utf8_lossy(&unique.stdout);
    assert!(unique_out.contains("UniqueInit"), "{unique_out}");
    assert!(unique_out.contains("my.attr[0] := 3"), "{unique_out}");

    // Ambiguous basename match lists both candidates.
    let ambig = Command::new(cli_bin())
        .args(["lift"])
        .arg(&far_path)
        .args(["--entry", "shared.iff", "--tree", "4096"])
        .output()
        .expect("ambiguous match");
    assert!(!ambig.status.success());
    let stderr = String::from_utf8_lossy(&ambig.stderr);
    assert!(stderr.contains("ambiguous"), "{stderr}");
    assert!(stderr.contains("Objects\\Alpha\\shared.iff"), "{stderr}");
    assert!(stderr.contains("Objects\\Beta\\shared.iff"), "{stderr}");
}

#[test]
fn lift_keeps_structured_flow_with_inline_raw_op_and_decodes_irreducible_cfg() {
    // Tree 4096: reducible CFG containing one unmodeled opcode (0x0042) inside an `if`.
    // Must lift structurally with inline `op 0x0042 (...)` instead of falling back to raw!
    let inline_raw_tree = BhavChunk {
        id: 4096,
        label: "InlineRawTree".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                // my.attr[0] == 1 ? node 1 : return false
                opcode: 2,
                on_true: 1,
                on_false: 0xFF,
                operands: [0, 0, 1, 0, 0, 2, 0, 7],
            },
            Instruction {
                // Unmodeled opcode 0x0042 branching true -> node 2, false -> return false
                opcode: 0x0042,
                on_true: 2,
                on_false: 0xFF,
                operands: [1, 2, 3, 4, 5, 6, 7, 8],
            },
            Instruction {
                // my.attr[1] := 7 -> return true
                opcode: 2,
                on_true: 0xFE,
                on_false: 0xFE,
                operands: [1, 0, 7, 0, 0, 5, 0, 7],
            },
        ],
        trailing: Vec::new(),
    };

    // Tree 4097: genuinely irreducible 2-entry loop (0 -> {1, 2}, 1 <-> 2).
    // Must fall back to decoded labeled-CFG `.air` (keeping @n0: labels + readable expressions!).
    let irreducible_tree = BhavChunk {
        id: 4097,
        label: "IrreducibleTree".to_owned(),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                // my.attr[0] == 0 ? @n1 : @n2
                opcode: 2,
                on_true: 1,
                on_false: 2,
                operands: [0, 0, 0, 0, 0, 2, 0, 7],
            },
            Instruction {
                // my.attr[1] == 0 ? @n2 : true
                opcode: 2,
                on_true: 2,
                on_false: 0xFE,
                operands: [1, 0, 0, 0, 0, 2, 0, 7],
            },
            Instruction {
                // my.attr[2] == 0 ? @n1 : false
                opcode: 2,
                on_true: 1,
                on_false: 0xFF,
                operands: [2, 0, 0, 0, 0, 2, 0, 7],
            },
        ],
        trailing: Vec::new(),
    };

    let iff_bytes = synthetic_bhav_iff(&[inline_raw_tree, irreducible_tree.clone()]);
    let tmp = CleanupDir::new("fallback");
    let iff_path = tmp.path().join("unsupported.iff");
    std::fs::write(&iff_path, &iff_bytes).expect("write iff");

    let list_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .arg("--list")
        .output()
        .expect("list unsupported");
    assert!(list_out.status.success());
    let list_stdout = String::from_utf8_lossy(&list_out.stdout);
    assert!(
        list_stdout.contains("structured (1 inline raw op)"),
        "{list_stdout}"
    );
    assert!(
        list_stdout.contains("labeled-cfg (unstructured CFG)"),
        "{list_stdout}"
    );

    // Tree 4096 lifts structurally with inline `op 0x0042` and verifies Equivalent!
    let lift_4096 = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4096", "--verify-equiv"])
        .output()
        .expect("lift inline raw op tree");
    assert!(
        lift_4096.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lift_4096.stderr)
    );
    let stdout_4096 = String::from_utf8_lossy(&lift_4096.stdout);
    assert!(
        stdout_4096.contains("if my.attr[0] == 1") || stdout_4096.contains("if !my.attr[0] == 1"),
        "{stdout_4096}"
    );
    assert!(
        stdout_4096.contains("if op 0x0042") || stdout_4096.contains("if !op 0x0042"),
        "{stdout_4096}"
    );
    assert!(stdout_4096.contains("my.attr[1] := 7;"), "{stdout_4096}");
    assert!(
        stdout_4096.contains("// verify-equiv: Equivalent"),
        "{stdout_4096}"
    );

    // Tree 4097 falls back to decoded labeled-CFG `.air` (readable `expr(...)`, zero `op 0x`)
    // and round-trips byte-for-byte identically!
    let lift_4097 = Command::new(cli_bin())
        .args(["lift"])
        .arg(&iff_path)
        .args(["--tree", "4097"])
        .output()
        .expect("lift irreducible tree");
    assert!(
        lift_4097.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&lift_4097.stderr)
    );
    let stdout_4097 = String::from_utf8_lossy(&lift_4097.stdout);
    assert!(
        stdout_4097.contains("structured lift fallback (unstructured CFG)"),
        "{stdout_4097}"
    );
    assert!(stdout_4097.contains("@n0:"), "{stdout_4097}");
    assert!(
        stdout_4097.contains("expr(my.attr[0] == 0) -> true: @n1, false: @n2;"),
        "{stdout_4097}"
    );
    assert!(
        !stdout_4097.contains("op 0x"),
        "all modeled instructions in decoded labeled-CFG should be decoded:\n{stdout_4097}"
    );
    let compiled_4097 = compile_antics(&stdout_4097).expect("decoded labeled CFG compiles");
    assert_eq!(
        encode_bhav(&compiled_4097.behaviors[&4097]).unwrap(),
        encode_bhav(&irreducible_tree).unwrap()
    );
}
