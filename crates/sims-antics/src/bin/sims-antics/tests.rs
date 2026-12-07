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
            #[cfg(feature = "install-catalog")]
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
            #[cfg(feature = "install-catalog")]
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
