//! Unit tests for the command-line binary.

use super::*;
use sims_formats::iff::{ChunkData, write as write_iff};

struct FailWithBrokenPipe {
    fail_after_bytes: usize,
    written: usize,
}

impl Write for FailWithBrokenPipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written >= self.fail_after_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "simulated broken pipe",
            ));
        }
        let allow = (self.fail_after_bytes - self.written).min(buf.len());
        self.written += allow;
        Ok(allow)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if self.written >= self.fail_after_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "simulated broken pipe on flush",
            ));
        }
        Ok(())
    }
}

#[test]
fn broken_pipe_does_not_erase_already_recorded_failures() {
    let counterexample = LiftSummary {
        counterexamples: 1,
        ..Default::default()
    };
    assert!(matches!(
        counterexample.into_result(true),
        Err(CliError::Message(msg)) if msg.contains("1 counterexample")
    ));

    let compile_err = LiftSummary {
        compile_errors: 1,
        ..Default::default()
    };
    assert!(matches!(
        compile_err.into_result(true),
        Err(CliError::Message(msg)) if msg.contains("1 compile error")
    ));

    let parse_err = LiftSummary {
        parse_errors: 1,
        ..Default::default()
    };
    assert!(matches!(
        parse_err.into_result(true),
        Err(CliError::Message(msg)) if msg.contains("failed to parse 1 BHAV")
    ));

    let clean = LiftSummary::default();
    assert!(matches!(clean.into_result(true), Err(CliError::BrokenPipe)));
}

#[test]
fn bulk_parse_error_still_fails_even_when_stdout_hits_broken_pipe() {
    let iff_bytes = write_iff(&[ChunkData {
        tag: *b"BHAV",
        id: 4096,
        flags: 0,
        label: "Truncated".to_owned(),
        data: vec![0x02, 0x80], // truncated header
    }])
    .expect("write_iff");
    let iff = Iff::parse(iff_bytes).expect("Iff::parse");
    let chunks: Vec<_> = iff.all(b"BHAV").collect();
    let mut out = OutWriter::from_writer(FailWithBrokenPipe {
        fail_after_bytes: 0,
        written: 0,
    });
    let resolved = FileArities::private_only(&iff, "test");
    let res = emit_lifted_bhavs(
        &iff,
        &chunks,
        "test.iff",
        None,
        false,
        Some(&resolved),
        &std::collections::BTreeMap::new(),
        LiftOptions::default(),
        false,
        &mut out,
    );
    assert!(matches!(
        res,
        Err(CliError::Message(msg)) if msg.contains("failed to parse 1 BHAV")
    ));
}

#[test]
fn parse_batch_manifest_handles_two_and_three_columns_comments_and_errors() {
    let text = "\n# comment line\r\n/tmp/a.iff\tout/a.antics\r\n/tmp/b.far\tmember.iff\tout/b.antics\n/tmp/c.iff\t\tout/c.antics\n";
    let specs = parse_batch_manifest(text).expect("valid manifest");
    assert_eq!(specs.len(), 3);
    assert_eq!(specs[0].src, PathBuf::from("/tmp/a.iff"));
    assert_eq!(specs[0].entry, None);
    assert_eq!(specs[0].out_raw, PathBuf::from("out/a.antics"));
    assert_eq!(specs[1].src, PathBuf::from("/tmp/b.far"));
    assert_eq!(specs[1].entry.as_deref(), Some("member.iff"));
    assert_eq!(specs[2].entry, None);

    assert!(parse_batch_manifest("only_one_col\n").is_err());
    assert!(parse_batch_manifest("a\tb\tc\td\n").is_err());
    assert!(parse_batch_manifest("\tout.antics\n").is_err());
    assert!(parse_batch_manifest("in.iff\t\n").is_err());
}

#[test]
fn lift_v2_batch_matches_single_file_for_loose_iff_and_far_member() {
    let dir = std::env::temp_dir().join(format!(
        "sims-antics-batch-test-{}-{}",
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(dir.clone());

    let compile_v2 = |name: &str, src: &str| {
        let mut objs = sims_antics::v2::expand_v2_source_to_objects(
            name,
            src,
            &sims_antics::v2::PackResolverConfig::default(),
        )
        .expect("expand");
        sims_antics::v2::compile_expanded_v2_object(objs.remove(0)).expect("compile")
    };
    let obj_a = compile_v2(
        "a.antics",
        r#"#[derive(Default)]
struct BatchLampA {
    lit: i16,
}

impl Object for BatchLampA {
    const NAME: &str = "BatchLampA";
    const GUID: u32 = 0x0010_0101;
}

impl BatchLampA {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn toggle(&mut self) {
        self.lit = 1;
        return;
    }
}
"#,
    );
    let obj_b = compile_v2(
        "b.antics",
        r#"#[derive(Default)]
struct BatchLampB {
    lit: i16,
}

impl Object for BatchLampB {
    const NAME: &str = "BatchLampB";
    const GUID: u32 = 0x0010_0102;
}

impl BatchLampB {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn toggle(&mut self) {
        self.lit = 2;
        return;
    }
}
"#,
    );

    let loose_path = dir.join("a.iff");
    std::fs::write(&loose_path, &obj_a.iff_bytes).expect("write a.iff");

    let far_path = dir.join("bundle.far");
    let far_bytes = sims_antics::package_far(&[("nested/b.iff", obj_b.iff_bytes.as_slice())])
        .expect("write far");
    std::fs::write(&far_path, &far_bytes).expect("write bundle.far");

    // Compute reference single-file outputs.
    let mut expected_a = Vec::new();
    let iff_a = Iff::parse(obj_a.iff_bytes.clone()).expect("parse a");
    let ar_a = FileArities::private_only(&iff_a, "--no-catalog");
    let opts = ArityOptions {
        no_catalog: true,
        ..Default::default()
    };
    {
        let mut out = OutWriter::from_writer(&mut expected_a);
        lift_v2(
            &iff_a,
            Some(&ar_a),
            &opts,
            None,
            LiftV2Mode::default(),
            "a.iff",
            &mut out,
        )
        .expect("single lift a");
    }
    let mut expected_b = Vec::new();
    let iff_b = Iff::parse(obj_b.iff_bytes.clone()).expect("parse b");
    let ar_b = FileArities::private_only(&iff_b, "--no-catalog");
    {
        let mut out = OutWriter::from_writer(&mut expected_b);
        lift_v2(
            &iff_b,
            Some(&ar_b),
            &opts,
            None,
            LiftV2Mode::default(),
            "bundle.far!nested/b.iff",
            &mut out,
        )
        .expect("single lift b");
    }

    let manifest_path = dir.join("manifest.tsv");
    let manifest_text = format!(
        "# synthetic batch\n{}\tsub/a.antics\n{}\tnested/b.iff\tsub/b.antics\n",
        loose_path.display(),
        far_path.display()
    );
    std::fs::write(&manifest_path, &manifest_text).expect("write manifest");

    for jobs in [1usize, 2usize] {
        let out_dir = dir.join(format!("out-j{jobs}"));
        let args: Vec<OsString> = vec![
            "lift".into(),
            "--v2".into(),
            "--no-catalog".into(),
            "--batch".into(),
            manifest_path.clone().into_os_string(),
            "--out-dir".into(),
            out_dir.clone().into_os_string(),
            "--jobs".into(),
            jobs.to_string().into(),
        ];
        cmd_lift(&args).expect("batch lift succeeds");
        assert_eq!(
            std::fs::read(out_dir.join("sub/a.antics")).expect("read a"),
            expected_a
        );
        assert_eq!(
            std::fs::read(out_dir.join("sub/b.antics")).expect("read b"),
            expected_b
        );
    }

    // Reject path traversal outside --out-dir and duplicate outputs.
    let bad_escape = dir.join("bad_escape.tsv");
    std::fs::write(
        &bad_escape,
        format!("{}\t../escape.antics\n", loose_path.display()),
    )
    .expect("write bad_escape");
    let escape_args: Vec<OsString> = vec![
        "lift".into(),
        "--v2".into(),
        "--no-catalog".into(),
        "--batch".into(),
        bad_escape.into_os_string(),
        "--out-dir".into(),
        dir.join("out-bad").into_os_string(),
    ];
    assert!(cmd_lift(&escape_args).is_err());

    let bad_dup = dir.join("bad_dup.tsv");
    std::fs::write(
        &bad_dup,
        format!(
            "{}\tsame.antics\n{}\tnested/b.iff\tsame.antics\n",
            loose_path.display(),
            far_path.display()
        ),
    )
    .expect("write bad_dup");
    let dup_args: Vec<OsString> = vec![
        "lift".into(),
        "--v2".into(),
        "--no-catalog".into(),
        "--batch".into(),
        bad_dup.into_os_string(),
        "--out-dir".into(),
        dir.join("out-dup").into_os_string(),
    ];
    assert!(cmd_lift(&dup_args).is_err());

    // Reject --batch without --v2 and --jobs 0.
    assert!(
        cmd_lift(&[
            "lift".into(),
            "--batch".into(),
            manifest_path.clone().into_os_string(),
        ])
        .is_err()
    );
    assert!(
        cmd_lift(&[
            "lift".into(),
            "--v2".into(),
            "--batch".into(),
            manifest_path.into_os_string(),
            "--jobs".into(),
            "0".into(),
        ])
        .is_err()
    );
}

struct TestTempDir(PathBuf);
impl TestTempDir {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-{label}-{}-{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
    fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}
impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_compile_v2(name: &str, src: &str) -> sims_antics::CompiledObject {
    let mut objs = sims_antics::v2::expand_v2_source_to_objects(
        name,
        src,
        &sims_antics::v2::PackResolverConfig::default(),
    )
    .expect("expand");
    sims_antics::v2::compile_expanded_v2_object(objs.remove(0)).expect("compile")
}

#[test]
fn lift_v2_batch_rejects_output_overwriting_input_and_case_alias_duplicates() {
    let dir = TestTempDir::new("lift-v2-batch-collisions");
    let obj_a = test_compile_v2(
        "a.antics",
        r#"#[derive(Default)]
struct BatchCollideA {}

impl Object for BatchCollideA {
    const NAME: &str = "BatchCollideA";
    const GUID: u32 = 0x0012_4001;
}

impl BatchCollideA {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        return;
    }
}
"#,
    );
    let obj_b = test_compile_v2(
        "b.antics",
        r#"#[derive(Default)]
struct BatchCollideB {}

impl Object for BatchCollideB {
    const NAME: &str = "BatchCollideB";
    const GUID: u32 = 0x0012_4002;
}

impl BatchCollideB {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn act(&mut self) {
        return;
    }
}
"#,
    );

    let a_path = dir.join("a.iff");
    let b_path = dir.join("b.iff");
    std::fs::write(&a_path, &obj_a.iff_bytes).expect("write a.iff");
    std::fs::write(&b_path, &obj_b.iff_bytes).expect("write b.iff");

    // 1. Output overwriting another row's input (`a.iff -> b.iff`, `b.iff -> result.antics`)
    //    must be rejected in preflight without modifying `b.iff`.
    let overwrite_manifest = dir.join("overwrite.tsv");
    let result_path = dir.join("result.antics");
    std::fs::write(
        &overwrite_manifest,
        format!(
            "{}\t{}\n{}\t{}\n",
            a_path.display(),
            b_path.display(),
            b_path.display(),
            result_path.display()
        ),
    )
    .expect("write overwrite.tsv");
    let err = cmd_lift(&[
        "lift".into(),
        "--v2".into(),
        "--no-catalog".into(),
        "--batch".into(),
        overwrite_manifest.into_os_string(),
        "--jobs".into(),
        "1".into(),
    ])
    .expect_err("must reject output overwriting input");
    assert!(matches!(err, CliError::Message(_)));
    assert_eq!(
        std::fs::read(&b_path).expect("read b.iff"),
        obj_b.iff_bytes,
        "b.iff must remain intact when preflight rejects collision"
    );

    // 2. Case-alias duplicate outputs (`Result.antics` and `result.antics`) must be rejected
    //    in preflight even across distinct inputs.
    let alias_manifest = dir.join("alias.tsv");
    std::fs::write(
        &alias_manifest,
        format!(
            "{}\tResult.antics\n{}\tresult.antics\n",
            a_path.display(),
            b_path.display()
        ),
    )
    .expect("write alias.tsv");
    let alias_out = dir.join("alias-out");
    assert!(
        cmd_lift(&[
            "lift".into(),
            "--v2".into(),
            "--no-catalog".into(),
            "--batch".into(),
            alias_manifest.into_os_string(),
            "--out-dir".into(),
            alias_out.into_os_string(),
            "--jobs".into(),
            "2".into(),
        ])
        .is_err()
    );

    // 3. Unicode normalization aliases (NFC `Caf\u{00e9}.antics` vs NFD `Cafe\u{0301}.antics`)
    //    must be rejected whenever the destination filesystem treats them as one entry (e.g.
    //    macOS APFS/HFS+), and must never leave placeholder files behind on rejection.
    let nfc_name = "Caf\u{00e9}.antics";
    let nfd_name = "Cafe\u{0301}.antics";
    let norm_out = dir.join("norm-out");
    let norm_probe = dir.join("norm-probe");
    std::fs::create_dir_all(&norm_probe).expect("mkdir norm-probe");
    let fs_normalizes = {
        std::fs::write(norm_probe.join(nfc_name), b"x").expect("write probe");
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(norm_probe.join(nfd_name))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
    };
    if fs_normalizes {
        let norm_manifest = dir.join("norm.tsv");
        std::fs::write(
            &norm_manifest,
            format!(
                "{}\t{nfc_name}\n{}\t{nfd_name}\n",
                a_path.display(),
                b_path.display()
            ),
        )
        .expect("write norm.tsv");
        assert!(
            cmd_lift(&[
                "lift".into(),
                "--v2".into(),
                "--no-catalog".into(),
                "--batch".into(),
                norm_manifest.into_os_string(),
                "--out-dir".into(),
                norm_out.clone().into_os_string(),
                "--jobs".into(),
                "2".into(),
            ])
            .is_err(),
            "must reject NFC/NFD filesystem alias in preflight"
        );
        assert!(
            !norm_out.join(nfc_name).exists() && !norm_out.join(nfd_name).exists(),
            "failed preflight must remove all temporary placeholders"
        );
    }
}

#[test]
fn far_directory_cache_invalidates_on_in_place_rewrite() {
    let dir = TestTempDir::new("far-cache-inplace");
    let far_path = dir.join("archive.far");

    let far_v1 = sims_antics::package_far(&[
        ("first.iff", b"AAAA1111".as_slice()),
        ("second.iff", b"BBBB2222".as_slice()),
    ])
    .expect("encode far v1");
    std::fs::write(&far_path, &far_v1).expect("write far v1");

    let opts = ArityOptions {
        no_catalog: true,
        install: None,
        globals: None,
        semi_global: None,
    };
    let runtime = BatchLiftRuntime::new(&opts, false, None).expect("runtime");

    // Warm cache on v1.
    let (mut f1, len1, hdr1) = read_regular_file_prefix(&far_path).expect("open v1");
    let id1 = FileIdentity::of_open(&f1, &far_path).map_err(|e| e.to_string());
    let cached1 = runtime
        .far_directory(&far_path, &mut f1, len1, &hdr1, &id1)
        .expect("dir v1");
    assert_eq!(cached1.entries[0].name, "first.iff");
    drop(f1);

    // Rewrite in place (same inode, same length) with swapped member payloads.
    let far_v2 = sims_antics::package_far(&[
        ("second.iff", b"CCCC3333".as_slice()),
        ("first.iff", b"DDDD4444".as_slice()),
    ])
    .expect("encode far v2");
    assert_eq!(far_v1.len(), far_v2.len());
    {
        let mut rw = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&far_path)
            .expect("open in-place");
        rw.write_all(&far_v2).expect("write far v2");
    }

    let (mut f2, len2, hdr2) = read_regular_file_prefix(&far_path).expect("open v2");
    let id2 = FileIdentity::of_open(&f2, &far_path).map_err(|e| e.to_string());
    assert_eq!(id1, id2, "in-place rewrite must preserve FileIdentity");
    let cached2 = runtime
        .far_directory(&far_path, &mut f2, len2, &hdr2, &id2)
        .expect("dir v2");
    let entry = resolve_far_entry(&cached2.entries, "first.iff", &far_path).expect("first");
    let payload = read_far_member(&mut f2, entry, cached2.manifest_off, &far_path).expect("read");
    assert_eq!(payload, b"DDDD4444");
}

#[cfg(unix)]
#[test]
fn write_contained_file_verified_rejects_replaced_parent_symlink() {
    let dir = TestTempDir::new("contained-parent-swap");
    let root = dir.join("out-root");
    let outside = dir.join("outside");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).expect("mkdir sub");
    std::fs::create_dir_all(&outside).expect("mkdir outside");

    let root_canon = ensure_real_dir(&root, None).expect("root canon");
    let root_id = FileIdentity::of_path(&root_canon).expect("root id");
    let sub_canon = ensure_real_dir(&sub, Some(&root_canon)).expect("sub canon");
    let sub_id = FileIdentity::of_path(&sub_canon).expect("sub id");

    // Replace `sub` with a symlink pointing outside `out-root`.
    std::fs::remove_dir(&sub_canon).expect("remove empty sub");
    std::os::unix::fs::symlink(&outside, &sub_canon).expect("symlink sub -> outside");

    let err = write_contained_file_verified(
        &sub_canon,
        Some((&root_canon, &root_id)),
        Some(&sub_id),
        "escaped.antics",
        b"should-not-write",
    )
    .expect_err("must reject symlinked ancestor");
    assert!(!err.is_empty());
    assert!(!outside.join("escaped.antics").exists());
}

/// `sims-antics test` (and `check --tests`), on synthetic objects and on `open-pack/`.
mod test_command {
    use super::super::dispatch::{cmd_check, take_tests_flag};
    use super::super::test_command::{json_str, run_test_command};
    use super::*;

    /// A synthetic object whose test names say what the runner must make of them.
    const PROBE: &str = r#"
#[derive(Default)]
struct Probe {
    n: i16,
}

impl Object for Probe {
    const NAME: &str = "Cli Probe";
    const GUID: u32 = 0x7E00_6E2B;
}

impl Probe {
    #[bhav(id = 4096)]
    #[ret(temp = 0)]
    fn twice(&mut self, by: i16) -> i16 {
        by * 2
    }

    #[test]
    fn pass_unit(&mut self) {
        assert_eq!(self.twice(4), 8);
    }

    #[test]
    #[should_panic]
    fn pass_should_panic(&mut self) {
        assert_eq!(self.twice(2), 5);
    }

    #[test]
    fn pass_bool(&self) -> bool {
        self.n == 0
    }
}
"#;

    /// [`PROBE`] with one more test, which fails.
    fn probe_with_failure() -> String {
        PROBE.replace(
            "    #[test]\n    fn pass_bool",
            "    #[test]\n    fn fail_assert(&mut self) {\n        assert_eq!(self.twice(3), 7);\n    }\n\n    #[test]\n    fn pass_bool",
        )
    }

    /// [`PROBE`] with a test whose body names a field the object lacks: a production build
    /// only parses it.
    fn probe_with_broken_test() -> String {
        PROBE.replace(
            "    #[test]\n    fn pass_bool",
            "    #[test]\n    fn broken(&mut self) {\n        self.no_such_field = 3;\n    }\n\n    #[test]\n    fn pass_bool",
        )
    }

    struct Run {
        result: Result<(), CliError>,
        stdout: String,
        stderr: String,
    }

    impl Run {
        fn exit_code(&self) -> u8 {
            match &self.result {
                Ok(()) => 0,
                Err(CliError::Exit(c)) => *c,
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }
    }

    fn run_test(args: &[&OsStr]) -> Run {
        let mut argv: Vec<OsString> = vec![OsString::from("test")];
        argv.extend(args.iter().map(|a| a.to_os_string()));
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let result = {
            let mut out = OutWriter::from_writer(&mut stdout);
            let r = run_test_command(&argv, &mut out, &mut stderr);
            out.flush().expect("flush");
            r
        };
        Run {
            result,
            stdout: String::from_utf8(stdout).expect("utf-8 stdout"),
            stderr: String::from_utf8(stderr).expect("utf-8 stderr"),
        }
    }

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    fn open_pack() -> PathBuf {
        // No `..`: the `.antics` loader refuses a path that climbs.
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("workspace root")
            .join("open-pack")
    }

    #[test]
    fn a_passing_file_reports_each_test_and_exits_zero() {
        let dir = TestTempDir::new("cli-test-pass");
        let file = dir.join("probe.antics");
        std::fs::write(&file, PROBE).expect("write");
        let run = run_test(&[file.as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        let shown = sanitize_path_display(&file);
        assert!(
            run.stdout.starts_with("running 3 tests\n"),
            "{}",
            run.stdout
        );
        for name in ["pass_unit", "pass_should_panic", "pass_bool"] {
            assert!(
                run.stdout
                    .contains(&format!("test {shown}::{name} ... ok\n")),
                "{name}: {}",
                run.stdout
            );
        }
        assert!(
            run.stdout
                .ends_with("\ntest result: ok. 3 passed; 0 failed; 0 filtered out\n"),
            "{}",
            run.stdout
        );
        assert!(!run.stdout.contains("failures:"));
    }

    #[test]
    fn a_failing_test_fails_the_run_and_is_listed_under_failures() {
        let dir = TestTempDir::new("cli-test-fail");
        let file = dir.join("probe.antics");
        std::fs::write(&file, probe_with_failure()).expect("write");
        let run = run_test(&[file.as_os_str()]);
        assert_eq!(run.exit_code(), 1, "{}", run.stdout);
        let id = format!("{}::fail_assert", sanitize_path_display(&file));
        assert!(
            run.stdout.contains(&format!("test {id} ... FAILED\n")),
            "{}",
            run.stdout
        );
        // Each failure's block with its reason, then the names, as `cargo test` lists them.
        let failures = run.stdout.split("\nfailures:\n").collect::<Vec<_>>();
        assert_eq!(failures.len(), 3, "{}", run.stdout);
        assert!(
            failures[1].starts_with(&format!("\n---- {id} ----\n    ")),
            "{}",
            run.stdout
        );
        assert!(
            failures[2].starts_with(&format!("    {id}\n")),
            "{}",
            run.stdout
        );
        assert!(
            run.stdout
                .ends_with("\ntest result: FAILED. 3 passed; 1 failed; 0 filtered out\n"),
            "{}",
            run.stdout
        );
    }

    #[test]
    fn should_panic_passes_only_through_the_error_exit() {
        let dir = TestTempDir::new("cli-test-panic");
        let file = dir.join("probe.antics");
        // A `#[should_panic]` test that returns normally fails.
        let src = PROBE.replace(
            "assert_eq!(self.twice(2), 5);",
            "assert_eq!(self.twice(2), 4);",
        );
        std::fs::write(&file, src).expect("write");
        let run = run_test(&[os("--json"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 1, "{}", run.stdout);
        assert!(
            run.stdout
                .contains("\"name\":\"pass_should_panic\",\"id\":")
                && run
                    .stdout
                    .contains("\"should_panic\":true,\"passed\":false,\"reason\":\"did not panic"),
            "{}",
            run.stdout
        );
    }

    #[test]
    fn filter_runs_only_matching_tests_and_counts_the_rest() {
        let dir = TestTempDir::new("cli-test-filter");
        let file = dir.join("probe.antics");
        std::fs::write(&file, probe_with_failure()).expect("write");
        // The failing test is filtered out, so the run passes.
        let run = run_test(&[os("--filter"), os("pass_"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        assert!(
            run.stdout.starts_with("running 3 tests\n"),
            "{}",
            run.stdout
        );
        assert!(!run.stdout.contains("fail_assert"), "{}", run.stdout);
        assert!(
            run.stdout
                .ends_with("test result: ok. 3 passed; 0 failed; 1 filtered out\n"),
            "{}",
            run.stdout
        );
        // The filter matches `file::name`, so a file name selects all of its tests.
        let run = run_test(&[os("--filter"), os("probe.antics::pass_b"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 0);
        assert!(run.stdout.contains("::pass_bool ... ok"), "{}", run.stdout);
        assert!(run.stdout.contains("1 passed; 0 failed; 3 filtered out"));
        // No match: nothing runs, the run passes as `cargo test` does, and says so.
        let run = run_test(&[os("--filter"), os("no_such_test"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 0);
        assert!(
            run.stdout.starts_with("running 0 tests\n"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("0 passed; 0 failed; 4 filtered out"));
        assert!(
            run.stderr
                .contains("warning: no test matched --filter 'no_such_test'"),
            "{}",
            run.stderr
        );
    }

    #[test]
    fn list_names_tests_without_running_them() {
        let dir = TestTempDir::new("cli-test-list");
        let file = dir.join("probe.antics");
        // A broken test body: `--list` only parses, so it still lists.
        std::fs::write(&file, probe_with_broken_test()).expect("write");
        let shown = sanitize_path_display(&file);
        let run = run_test(&[os("--list"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        assert_eq!(
            run.stdout,
            format!(
                "{shown}::pass_unit: test\n{shown}::pass_should_panic: test\n{shown}::broken: test\n{shown}::pass_bool: test\n\n4 tests\n"
            )
        );
        let run = run_test(&[
            os("--list"),
            os("--json"),
            os("--filter"),
            os("panic"),
            file.as_os_str(),
        ]);
        assert_eq!(run.exit_code(), 0);
        assert_eq!(
            run.stdout,
            format!(
                "{{\"version\":1,\"mode\":\"list\",\"tests\":[{{\"file\":{f},\"name\":\"pass_should_panic\",\"id\":{id},\"kind\":\"inline\",\"should_panic\":true}}],\"errors\":[],\"summary\":{{\"listed\":1,\"filtered_out\":3,\"errors\":0,\"ok\":true}}}}\n",
                f = json_str(&shown),
                id = json_str(&format!("{shown}::pass_should_panic")),
            )
        );
    }

    #[test]
    fn json_reports_every_field_and_the_totals() {
        let dir = TestTempDir::new("cli-test-json");
        let file = dir.join("probe.antics");
        std::fs::write(&file, probe_with_failure()).expect("write");
        let run = run_test(&[os("--json"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 1);
        assert_eq!(
            run.stdout.lines().count(),
            1,
            "one JSON document: {}",
            run.stdout
        );
        assert!(
            run.stdout
                .starts_with("{\"version\":1,\"mode\":\"run\",\"tests\":[{\"file\":")
        );
        assert!(
            run.stdout.contains(&format!(
                "{{\"file\":{},\"name\":\"pass_unit\",\"id\":{},\"kind\":\"inline\",\"should_panic\":false,\"passed\":true,\"reason\":null,\"failures\":[],\"steps\":",
                json_str(&sanitize_path_display(&file)),
                json_str(&format!("{}::pass_unit", sanitize_path_display(&file)))
            )),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("\"name\":\"fail_assert\""));
        assert!(run.stdout.contains("\"passed\":false,\"reason\":\""));
        assert!(
            run.stdout
                .contains("\"reason\":null,\"failures\":[],\"steps\":"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.ends_with(
            "\"errors\":[],\"summary\":{\"total\":4,\"passed\":3,\"failed\":1,\"filtered_out\":0,\"errors\":0,\"ok\":false}}\n"
        ), "{}", run.stdout);
        // No human lines and no notes around the document.
        assert!(!run.stdout.contains("running "));
        assert!(run.stderr.is_empty(), "{}", run.stderr);
    }

    #[test]
    fn json_strings_escape_quotes_backslashes_and_controls() {
        assert_eq!(json_str("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(json_str("l1\nl2\r\t"), "\"l1\\nl2\\r\\t\"");
        assert_eq!(json_str("\u{1}\u{1f}\u{7f}é"), "\"\\u0001\\u001f\\u007fé\"");
        // C1 controls too.
        assert_eq!(json_str("\u{85}\u{9f}"), "\"\\u0085\\u009f\"");
    }

    #[test]
    fn a_test_that_does_not_build_fails_the_run_and_only_check_tests_catches_it() {
        let dir = TestTempDir::new("cli-test-broken");
        let file = dir.join("probe.antics");
        std::fs::write(&file, probe_with_broken_test()).expect("write");
        let arg = |a: &str| OsString::from(a);
        // Plain `check` builds the production object, which leaves test bodies unchecked.
        cmd_check(&[arg("check"), file.clone().into_os_string()]).expect("plain check passes");
        // `check --tests` builds them, before or after the path.
        for argv in [
            vec![arg("check"), arg("--tests"), file.clone().into_os_string()],
            vec![arg("check"), file.clone().into_os_string(), arg("--tests")],
        ] {
            match cmd_check(&argv) {
                Err(CliError::Message(m)) => assert!(
                    m.contains("could not build its tests") && m.contains("no_such_field"),
                    "{m}"
                ),
                other => panic!("check --tests: {other:?}"),
            }
        }
        // `test` reports the file as one that could not run, and fails, even when the
        // filter selects none of its tests: every file with a test is built.
        for filter in [None, Some("no_such_test")] {
            let mut args = vec![];
            if let Some(f) = filter {
                args.extend([os("--filter"), os(f)]);
            }
            args.push(file.as_os_str());
            let run = run_test(&args);
            assert_eq!(run.exit_code(), 1, "{}", run.stdout);
            assert!(
                run.stdout.contains("could not build its tests")
                    && run.stdout.contains("no_such_field"),
                "{}",
                run.stdout
            );
            assert!(
                run.stdout.ends_with("; 1 file could not run\n"),
                "{}",
                run.stdout
            );
        }
        // A sound file still passes `check --tests` and says how many tests it built.
        let good = dir.join("good.antics");
        std::fs::write(&good, PROBE).expect("write");
        cmd_check(&[arg("check"), arg("--tests"), good.into_os_string()]).expect("check --tests");
        // `--tests` after `--` is a path, not the flag.
        match cmd_check(&[arg("check"), arg("--"), arg("--tests")]) {
            Err(CliError::Message(m)) => assert!(m.contains("failed to access --tests"), "{m}"),
            other => panic!("check -- --tests: {other:?}"),
        }
        // Nor is it the value of `--pack`.
        let (rest, tests) =
            take_tests_flag(&[arg("check"), arg("x.antics"), arg("--pack"), arg("--tests")]);
        assert!(!tests);
        assert_eq!(rest.len(), 4);
        let (rest, tests) = take_tests_flag(&[
            arg("check"),
            arg("-p"),
            arg("p"),
            arg("--tests"),
            arg("x.antics"),
        ]);
        assert!(tests);
        assert_eq!(rest, [arg("check"), arg("-p"), arg("p"), arg("x.antics")]);
    }

    #[test]
    fn arguments_are_checked() {
        let dir = TestTempDir::new("cli-test-args");
        let file = dir.join("probe.antics");
        std::fs::write(&file, PROBE).expect("write");
        let msg = |run: Run| match run.result {
            Err(CliError::Message(m)) => m,
            other => panic!("expected an error, got {other:?}"),
        };
        assert!(msg(run_test(&[])).contains("test requires at least one"));
        assert!(msg(run_test(&[os("--filter")])).contains("missing substring after --filter"));
        assert!(
            msg(run_test(&[
                os("--filter"),
                os("a"),
                os("--filter"),
                os("b"),
                file.as_os_str()
            ]))
            .contains("duplicate --filter")
        );
        assert!(
            msg(run_test(&[os("--bogus"), file.as_os_str()])).contains("unknown flag '--bogus'")
        );
        let other = dir.join("notes.txt");
        std::fs::write(&other, "x").expect("write");
        assert!(
            msg(run_test(&[other.as_os_str()])).contains("is not a .antics or *.test.toml file")
        );
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).expect("mkdir");
        assert!(
            msg(run_test(&[empty.as_os_str()])).contains("no .antics or *.test.toml files under")
        );
        assert!(
            msg(run_test(&[dir.join("missing.antics").as_os_str()])).contains("failed to access")
        );
    }

    #[test]
    fn a_directory_skips_modules_but_a_named_module_is_an_error() {
        let dir = TestTempDir::new("cli-test-dir");
        std::fs::create_dir_all(dir.join("objects")).expect("mkdir");
        std::fs::create_dir_all(dir.join("common")).expect("mkdir");
        std::fs::write(dir.join("objects/probe.antics"), PROBE).expect("write");
        let module = dir.join("common/helpers.antics");
        std::fs::write(&module, "pub fn helper(a: i16) -> i16 {\n    a + 1\n}\n").expect("write");
        let run = run_test(&[dir.0.as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        assert!(run.stdout.contains("3 passed; 0 failed"), "{}", run.stdout);
        assert!(!run.stdout.contains("helpers"), "{}", run.stdout);
        let run = run_test(&[module.as_os_str()]);
        assert_eq!(run.exit_code(), 1);
        assert!(run.stdout.contains("declares no object"), "{}", run.stdout);
    }

    #[test]
    fn open_pack_objects_inline_tests_all_pass() {
        let objects = open_pack().join("objects");
        let run = run_test(&[objects.as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        let ran = run
            .stdout
            .lines()
            .filter(|l| l.ends_with(" ... ok"))
            .count();
        assert!(ran >= 89, "{ran} tests: {}", run.stdout);
        assert!(run.stdout.contains(&format!(
            "test result: ok. {ran} passed; 0 failed; 0 filtered out"
        )));
        // Every object of the pack has tests.
        let files: BTreeSet<&str> = run
            .stdout
            .lines()
            .filter(|l| l.ends_with(" ... ok"))
            .filter_map(|l| l.strip_prefix("test ")?.split("::").next())
            .collect();
        assert_eq!(files.len(), 27, "{files:?}");
    }

    #[test]
    fn open_pack_runs_inline_and_toml_tests_skipping_templates_and_common() {
        let run = run_test(&[open_pack().as_os_str()]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        assert!(run.stdout.contains(".antics::"), "{}", run.stdout);
        assert!(run.stdout.contains(".test.toml::"), "{}", run.stdout);
        assert!(!run.stdout.contains("/templates/") && !run.stdout.contains("/common/"));
        assert!(!run.stdout.contains("error:"), "{}", run.stdout);
        assert!(run.stderr.is_empty(), "{}", run.stderr);
        // `check --tests` on the pack builds every object's tests.
        cmd_check(&[
            OsString::from("check"),
            OsString::from("--tests"),
            open_pack().into_os_string(),
        ])
        .expect("check --tests open-pack");
    }

    /// A `*.test.toml` file whose subject is missing.
    fn missing_subject_toml(case_name: &str) -> String {
        format!(
            "[subject]\nantics = \"missing.antics\"\n\n[[test]]\nname = \"{case_name}\"\nguard = \"Go\"\nexpect = {{ result = true }}\n"
        )
    }

    #[test]
    fn a_filter_that_skips_every_case_still_fails_a_broken_toml_file() {
        let dir = TestTempDir::new("cli-test-toml-broken");
        let file = dir.join("broken.test.toml");
        std::fs::write(&file, missing_subject_toml("a case")).expect("write");
        for args in [
            vec![file.as_os_str()],
            vec![os("--filter"), os("zzz"), file.as_os_str()],
        ] {
            let run = run_test(&args);
            assert_eq!(run.exit_code(), 1, "{}", run.stdout);
            assert!(run.stdout.contains("missing.antics"), "{}", run.stdout);
            // The runner's message names the file once.
            let shown = sanitize_path_display(&file);
            assert!(
                !run.stdout.contains(&format!("{shown}: {shown}")),
                "{}",
                run.stdout
            );
        }
    }

    #[test]
    fn filter_matches_the_raw_name_and_text_output_sanitizes_it() {
        let dir = TestTempDir::new("cli-test-raw-name");
        let file = dir.join("names.test.toml");
        std::fs::write(&file, missing_subject_toml("two\\nlines")).expect("write");
        // `--list` only reads the file, so the missing subject does not matter.
        let run = run_test(&[
            os("--list"),
            os("--filter"),
            os("two\nlines"),
            file.as_os_str(),
        ]);
        assert_eq!(run.exit_code(), 0, "{}", run.stdout);
        assert!(
            run.stdout.contains("::two\\nlines: test\n"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.ends_with("\n1 test\n"), "{}", run.stdout);
        let run = run_test(&[os("--list"), os("--json"), file.as_os_str()]);
        assert!(
            run.stdout.contains("\"name\":\"two\\nlines\""),
            "{}",
            run.stdout
        );
    }

    #[test]
    fn a_file_that_is_neither_v2_nor_air_is_broken_not_skipped() {
        let dir = TestTempDir::new("cli-test-unfinished");
        std::fs::write(dir.join("probe.antics"), PROBE).expect("write");
        std::fs::write(dir.join("unfinished.antics"), "/* unfinished").expect("write");
        let run = run_test(&[dir.0.as_os_str()]);
        assert_eq!(run.exit_code(), 1, "{}", run.stdout);
        assert!(
            run.stdout
                .contains("unfinished.antics: neither .antics v2 nor a valid .air module"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("3 passed; 0 failed"), "{}", run.stdout);
    }

    #[test]
    fn json_reports_an_input_that_cannot_be_found_as_a_document() {
        let dir = TestTempDir::new("cli-test-json-missing");
        let missing = dir.join("missing.antics");
        for (list, mode, summary) in [
            (
                false,
                "run",
                "\"summary\":{\"total\":0,\"passed\":0,\"failed\":0,\"filtered_out\":0,\"errors\":1,\"ok\":false}",
            ),
            (
                true,
                "list",
                "\"summary\":{\"listed\":0,\"filtered_out\":0,\"errors\":1,\"ok\":false}",
            ),
        ] {
            let mut args = vec![os("--json")];
            if list {
                args.push(os("--list"));
            }
            args.push(missing.as_os_str());
            let run = run_test(&args);
            assert_eq!(run.exit_code(), 1);
            assert_eq!(run.stdout.lines().count(), 1, "{}", run.stdout);
            assert!(run.stdout.starts_with(&format!("{{\"version\":1,\"mode\":\"{mode}\",\"tests\":[],\"errors\":[{{\"file\":null,\"kind\":null,\"message\":\"failed to access ")), "{}", run.stdout);
            assert!(
                run.stdout.ends_with(&format!("{summary}}}\n")),
                "{}",
                run.stdout
            );
        }
        // A zero-match filter warns in every mode.
        std::fs::write(dir.join("probe.antics"), PROBE).expect("write");
        for extra in [
            vec![os("--json")],
            vec![os("--list")],
            vec![os("--list"), os("--json")],
        ] {
            let mut args = extra.clone();
            args.extend([os("--filter"), os("nothing"), dir.0.as_os_str()]);
            let run = run_test(&args);
            assert_eq!(run.exit_code(), 0);
            assert!(
                run.stderr
                    .contains("warning: no test matched --filter 'nothing'"),
                "{extra:?}: {}",
                run.stderr
            );
        }
    }

    #[test]
    fn a_file_runs_once_however_named_and_a_named_module_stays_an_error() {
        let dir = TestTempDir::new("cli-test-dedup");
        std::fs::create_dir_all(dir.join("tree")).expect("mkdir");
        let module = dir.join("tree/helper.antics");
        std::fs::write(&module, "pub fn helper(a: i16) -> i16 {\n    a + 1\n}\n").expect("write");
        let probe = dir.join("tree/probe.antics");
        std::fs::write(&probe, PROBE).expect("write");
        // The directory first, then the module by name: still an error.
        let run = run_test(&[dir.join("tree").as_os_str(), module.as_os_str()]);
        assert_eq!(run.exit_code(), 1, "{}", run.stdout);
        assert!(run.stdout.contains("declares no object"), "{}", run.stdout);
        // Two spellings of one file list its tests once.
        let dotted = dir.join("tree/./probe.antics");
        let run = run_test(&[os("--list"), probe.as_os_str(), dotted.as_os_str()]);
        assert_eq!(run.exit_code(), 0);
        assert!(run.stdout.ends_with("\n3 tests\n"), "{}", run.stdout);
    }

    #[test]
    fn filter_needs_a_value_and_takes_a_dashed_one_after_equals() {
        let dir = TestTempDir::new("cli-test-filter-value");
        let file = dir.join("probe.antics");
        std::fs::write(&file, PROBE).expect("write");
        match run_test(&[os("--filter"), os("--json"), file.as_os_str()]).result {
            Err(CliError::Message(m)) => {
                assert!(m.contains("missing substring after --filter"), "{m}")
            }
            other => panic!("{other:?}"),
        }
        let run = run_test(&[os("--list"), os("--filter=_should"), file.as_os_str()]);
        assert!(run.stdout.ends_with("\n1 test\n"), "{}", run.stdout);
        let run = run_test(&[os("--list"), os("--filter=-x"), file.as_os_str()]);
        assert_eq!(run.exit_code(), 0);
        assert!(run.stdout.ends_with("\n0 tests\n"), "{}", run.stdout);
    }

    #[cfg(unix)]
    #[test]
    fn a_typed_path_through_a_symlink_is_refused() {
        let dir = TestTempDir::new("cli-test-symlink");
        std::fs::create_dir_all(dir.join("real")).expect("mkdir");
        std::fs::write(dir.join("real/probe.antics"), PROBE).expect("write");
        std::os::unix::fs::symlink("real", dir.join("alias")).expect("symlink");
        let cwd = std::env::current_dir().expect("cwd");
        // A relative path: the components as typed are checked from the current directory.
        let rel = |p: &str| {
            dir.join(p)
                .strip_prefix(&cwd)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| dir.join(p))
        };
        let base = rel("alias");
        if base.is_absolute() {
            // The temporary directory is not under the current one: only the link itself is
            // checked, which the trailing forms still name.
            for p in ["alias", "alias/", "alias/."] {
                let path = dir.0.join(p);
                let run = run_test(&[os("--list"), path.as_os_str()]);
                assert!(
                    matches!(run.result, Err(CliError::Message(ref m)) if m.contains("symlink")),
                    "{p}"
                );
            }
            return;
        }
        for p in ["alias", "alias/", "alias/.", "alias/probe.antics"] {
            let path = rel(p);
            let run = run_test(&[os("--list"), path.as_os_str()]);
            assert!(
                matches!(run.result, Err(CliError::Message(ref m)) if m.contains("symlink")),
                "{p}"
            );
        }
    }
}
