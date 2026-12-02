//! Lifting inside an install: the catalog, globals, overrides, symlinks and FIFOs.

use super::*;

#[test]
fn lift_inside_install_uses_catalog_global_and_semi_global_arities() {
    let install = SyntheticInstall::new();
    let far = install.far();
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
        OsStr::new("--verify-equiv"),
    ]);
    assert!(ok, "stderr: {stderr}\nstdout: {stdout}");
    let header = stdout.lines().next().unwrap_or_default();
    assert!(
        header.starts_with("// arity sources: ")
            && header
                .contains("global 256..=4095: 2 from GameData/Global/Global.iff (install catalog)")
            && header.contains("private 4096..=8191: 3 from this file")
            && header.contains(
                "semi-global 8192+: 1 from GameData/Global/TestGlobals.iff (install catalog)"
            ),
        "{stdout}"
    );
    assert!(
        !header.contains(&*install.root.to_string_lossy()),
        "catalog locations are install-relative: {header}"
    );
    assert!(stdout.contains("// .air (Antics IR) tree 4096"), "{stdout}");
    assert!(!stdout.contains("structured lift fallback"), "{stdout}");
    assert!(stdout.contains("// verify-equiv: Equivalent"), "{stdout}");

    // Known 6-arg global and a callee missing from Global.iff fall back, naming the cause.
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--verify-equiv"),
    ]);
    assert!(ok, "stderr: {stderr}\nstdout: {stdout}");
    assert!(
        stdout.contains(
            "tree 4097 \"Caller4097\": structured lift fallback (unsupported header or target: node 0 calls global tree 301 with inline operands and 6 args"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("node 0 calls global tree 302 with inline operands but its arity is unknown; no usable arity for tree 302 in GameData/Global/Global.iff (absent, or duplicate chunks disagree))"),
        "{stdout}"
    );
    assert_eq!(
        stdout.matches("// verify-equiv: Equivalent").count(),
        3,
        "{stdout}"
    );

    // `--list` uses the same arities and a compact reason.
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--list"),
    ]);
    assert!(ok, "stderr: {stderr}");
    let row = |id: &str| {
        stdout
            .lines()
            .find(|l| l.starts_with(id))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(stdout.starts_with("// arity sources: "), "{stdout}");
    assert!(row("4096").contains(" structured "), "{stdout}");
    assert!(
        row("4097").contains("labeled-cfg (calls global 301 with 6 args)"),
        "{stdout}"
    );
    assert!(
        row("4098").contains("labeled-cfg (calls global 302, arity unknown)"),
        "{stdout}"
    );

    // A loose object file without a GLOB link has no semi-global library in the VM, so
    // semi-global arities stay unknown (its own stray 8192+ chunks are not trusted).
    let loose = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Loose.iff");
    let (ok, stdout, stderr) =
        run_lift(&[loose.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("semi-global 8192+: none (no resolved GLOB link)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("node 1 calls semi-global tree 8192 with inline operands but its arity is unknown; semi-global arities not loaded (no resolved GLOB link); pass --semiglobal <semiglobal.iff>"),
        "{stdout}"
    );
}

#[test]
fn lift_no_catalog_and_explicit_arity_overrides() {
    let install = SyntheticInstall::new();
    let far = install.far();
    let base: [&OsStr; 5] = [
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
    ];

    // `--no-catalog` keeps the private-only behaviour and explains the fallback.
    let mut args = base.to_vec();
    args.extend([OsStr::new("--no-catalog"), OsStr::new("--verify-equiv")]);
    let (ok, stdout, stderr) = run_lift(&args);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("global 256..=4095: none (--no-catalog)")
            && stdout.contains("semi-global 8192+: none (--no-catalog)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("structured lift fallback (unsupported header or target: node 0 calls global tree 300 with inline operands but its arity is unknown; global arities not loaded (--no-catalog); pass --globals <Global.iff>)"),
        "{stdout}"
    );
    assert!(stdout.contains("// verify-equiv: Equivalent"), "{stdout}");

    // `--globals` alone moves the cause to the semi-global callee.
    let globals = install.global_dir().join("Global.iff");
    let mut args = base.to_vec();
    args.extend([
        OsStr::new("--no-catalog"),
        OsStr::new("--globals"),
        globals.as_os_str(),
    ]);
    let (ok, stdout, stderr) = run_lift(&args);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("global 256..=4095: 2 from ") && stdout.contains("Global.iff (explicit)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("node 1 calls semi-global tree 8192 with inline operands but its arity is unknown; semi-global arities not loaded (--no-catalog); pass --semiglobal <semiglobal.iff>"),
        "{stdout}"
    );

    // `--globals` plus `--semiglobal` (as a FAR member) lifts structurally.
    let tmp = CleanupDir::new("semi-far");
    let semi_bytes =
        std::fs::read(install.global_dir().join("TestGlobals.iff")).expect("read semi");
    let semi_far = tmp.path().join("Semi.far");
    std::fs::write(
        &semi_far,
        package_far(&[("TestGlobals.iff", &semi_bytes)]).expect("package"),
    )
    .expect("write Semi.far");
    let semi_spec = format!("{}!TestGlobals.iff", semi_far.display());
    let mut args = base.to_vec();
    args.extend([
        OsStr::new("--no-catalog"),
        OsStr::new("--globals"),
        globals.as_os_str(),
        OsStr::new("--semiglobal"),
        OsStr::new(&semi_spec),
        OsStr::new("--verify-equiv"),
    ]);
    let (ok, stdout, stderr) = run_lift(&args);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("semi-global 8192+: 1 from ")
            && stdout.contains("Semi.far!TestGlobals.iff (explicit)"),
        "{stdout}"
    );
    assert!(!stdout.contains("structured lift fallback"), "{stdout}");
    assert!(stdout.contains("// verify-equiv: Equivalent"), "{stdout}");

    // A FAR `--semiglobal` must name its member; `--raw` rejects arity flags.
    let mut args = base.to_vec();
    args.extend([OsStr::new("--semiglobal"), semi_far.as_os_str()]);
    let (ok, _, stderr) = run_lift(&args);
    assert!(!ok && stderr.contains("name a member"), "stderr: {stderr}");
    let mut args = base.to_vec();
    args.extend([OsStr::new("--raw"), OsStr::new("--no-catalog")]);
    let (ok, _, stderr) = run_lift(&args);
    assert!(
        !ok && stderr.contains("cannot be combined with --raw"),
        "stderr: {stderr}"
    );
}

/// `SIMS_INSTALL`-gated: the CLI path on `Objects.far!Fridges.iff` uses the catalog
/// arities the corpus run uses, lifting all 51 trees structurally and proving each one
/// `Equivalent` (strict and relaxed padding). Prints metadata only.
#[test]
fn install_fridges_cli_lift_is_fully_structured_and_equivalent() {
    let Ok(root) = std::env::var("SIMS_INSTALL") else {
        eprintln!("install_fridges_cli_lift: skipped (SIMS_INSTALL unset)");
        return;
    };
    if root.trim().is_empty() {
        eprintln!("install_fridges_cli_lift: skipped (SIMS_INSTALL empty)");
        return;
    }
    let _install_sweep = crate::common::install_sweep_lock();
    let install = sims_content::Install::detect(Path::new(&root))
        .expect("SIMS_INSTALL did not resolve to a valid Sims installation");
    let objects = install
        .file("GameData/Objects/Objects.far")
        .expect("Objects.far in SIMS_INSTALL");
    for extra in [None, Some("--relax-padding")] {
        let mut args: Vec<&OsStr> = vec![
            objects.as_os_str(),
            OsStr::new("--entry"),
            OsStr::new("Fridges.iff"),
            OsStr::new("--verify-equiv"),
        ];
        if let Some(flag) = extra {
            args.push(OsStr::new(flag));
        }
        let (ok, stdout, _) = run_lift(&args);
        assert!(ok, "lift Fridges.iff ({extra:?}) failed");
        let structured = stdout.matches("// .air (Antics IR) tree ").count();
        let fallbacks = stdout.matches("structured lift fallback").count();
        let equivalent = stdout.matches("// verify-equiv: Equivalent").count();
        let header = stdout.lines().next().unwrap_or_default();
        assert!(
            header.contains("Global.iff (install catalog)"),
            "global arities must come from the install catalog"
        );
        eprintln!(
            "install_fridges_cli_lift ({extra:?}): {structured} structured, {fallbacks} labeled-CFG, {equivalent} Equivalent"
        );
        assert_eq!((structured, fallbacks, equivalent), (51, 0, 51));
    }
}

#[test]
fn lift_owner_dependent_ranges_stay_unknown_for_global_and_semi_global_files() {
    let install = SyntheticInstall::new();
    // Global.iff runs under whichever object called it: private and semi-global callees
    // depend on that owner, so only its own global range is known.
    let global = install.global_dir().join("Global.iff");
    let (ok, stdout, stderr) = run_lift(&[global.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("global 256..=4095: 2 from GameData/Global/Global.iff (install catalog)")
            && stdout.contains(
                "private 4096..=8191: none (owner-dependent: Global.iff runs under the calling object)"
            )
            && stdout.contains(
                "semi-global 8192+: none (owner-dependent: Global.iff runs under the calling object)"
            ),
        "{stdout}"
    );
    // A semi-global file knows its own semi-global range (every owner reaching it links
    // to it) but not the calling object's private trees.
    let semi = install.global_dir().join("TestGlobals.iff");
    let (ok, stdout, stderr) = run_lift(&[semi.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "private 4096..=8191: none (owner-dependent: semi-global file runs under the calling object)"
        ) && stdout.contains("semi-global 8192+: 1 from this file (linked as a semi-global)"),
        "{stdout}"
    );
}

#[test]
fn lift_arity_override_specs_are_strict_and_validated() {
    let install = SyntheticInstall::new();
    let far = install.far();
    let tmp = CleanupDir::new("override-specs");
    let globals_bytes = std::fs::read(install.global_dir().join("Global.iff")).expect("read");

    // `--globals Lib.far` defaults to `Global.iff` and never suffix-matches `NotGlobal.iff`.
    let lib = tmp.path().join("Lib.far");
    std::fs::write(
        &lib,
        package_far(&[("NotGlobal.iff", &globals_bytes)]).expect("package"),
    )
    .expect("write Lib.far");
    let (ok, _, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--globals"),
        lib.as_os_str(),
    ]);
    assert!(
        !ok && stderr.contains("--globals: FAR member 'Global.iff' not found"),
        "stderr: {stderr}"
    );

    // A member name containing `!` is addressable: the spec splits at the first `.far!`.
    let bang = tmp.path().join("Bang.far");
    std::fs::write(
        &bang,
        package_far(&[("Food!Prep.iff", &globals_bytes)]).expect("package"),
    )
    .expect("write Bang.far");
    let spec = format!("{}!Food!Prep.iff", bang.display());
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
        OsStr::new("--no-catalog"),
        OsStr::new("--globals"),
        OsStr::new(&spec),
    ]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("Bang.far!Food!Prep.iff (explicit)"),
        "{stdout}"
    );

    // Arity flags with an archive-only listing are rejected rather than ignored.
    let (ok, _, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--list"),
        OsStr::new("--globals"),
        OsStr::new("missing.iff"),
    ]);
    assert!(!ok && stderr.contains("need --entry"), "stderr: {stderr}");

    // A missing tree is reported before a bad override is read.
    let (ok, _, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4999"),
        OsStr::new("--globals"),
        OsStr::new("missing.iff"),
    ]);
    assert!(!ok && stderr.contains("BHAV #4999"), "stderr: {stderr}");
}

/// An object reached through a symlink in install A that points into install B is not
/// positively an entry of A (it resolves outside A's root), so neither install's
/// arities apply: no inferred role, and the header suggests the flags.
#[cfg(unix)]
#[test]
fn lift_through_symlink_into_another_install_has_no_inferred_role() {
    let a = SyntheticInstall::new();
    let b = SyntheticInstall::new();
    // In B, global #300 takes 6 args, so B's arities would force a labeled-CFG fallback.
    std::fs::write(
        b.global_dir().join("Global.iff"),
        synthetic_bhav_iff(&[one_node_bhav(300, 6), one_node_bhav(301, 6)]),
    )
    .expect("rewrite B Global.iff");
    let alias = a.root.join("GameData").join("Objects").join("Alias.far");
    std::os::unix::fs::symlink(b.far(), &alias).expect("symlink");

    let (ok, stdout, stderr) = run_lift(&[
        alias.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
        OsStr::new("--verify-equiv"),
    ]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "global 256..=4095: none (no inferred role: file resolves outside the install root)"
        ) && stdout.contains("pass --no-catalog to use this file's own private trees"),
        "{stdout}"
    );
    assert!(
        stdout.contains("calls global tree 300 with inline operands but its arity is unknown")
            && stdout.contains("pass --globals <Global.iff>"),
        "neither A's nor B's #300 may be assumed:\n{stdout}"
    );
    assert!(stdout.contains("// verify-equiv: Equivalent"), "{stdout}");
}

/// Index matching is by file identity: a `..` path finds its entry; a file indexed twice
/// (as `Objects/Loose.iff` and a `Global/Shadow.iff` alias) is not one entry, and an
/// unindexed copy under the install root is none, so both have no inferred role.
#[cfg(unix)]
#[test]
fn lift_index_matching_uses_file_identity() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let loose = objects.join("Loose.iff");
    std::fs::create_dir_all(objects.join("sub")).expect("mkdir sub");

    let dotted = objects.join("sub").join("..").join("Loose.iff");
    let (ok, stdout, stderr) = run_lift(&[dotted.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("private 4096..=8191: 3 from this file")
            && stdout.contains("semi-global 8192+: none (no resolved GLOB link)"),
        "a `..` path must match Objects/Loose.iff itself:\n{stdout}"
    );

    // Reached through a symlink outside any install: found through its canonical path,
    // inside the install, and identified as Objects/Loose.iff.
    let outside = CleanupDir::new("outside-link");
    let via = outside.path().join("via.iff");
    std::os::unix::fs::symlink(&loose, &via).expect("symlink via.iff");
    let (ok, stdout, stderr) = run_lift(&[via.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("private 4096..=8191: 3 from this file"),
        "{stdout}"
    );

    // Once the same file is also indexed as Global/Shadow.iff, it is not one entry.
    std::os::unix::fs::symlink(&loose, install.global_dir().join("Shadow.iff"))
        .expect("symlink Shadow.iff");
    let (ok, stdout, stderr) = run_lift(&[via.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "private 4096..=8191: none (no inferred role: the same file is indexed as GameData/Global/Shadow.iff and GameData/Objects/Loose.iff)"
        ),
        "{stdout}"
    );

    let scratch = install.root.join("scratch");
    std::fs::create_dir_all(&scratch).expect("mkdir scratch");
    let copy = scratch.join("Copy.iff");
    std::fs::copy(&loose, &copy).expect("copy");
    let (ok, stdout, stderr) = run_lift(&[copy.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("global 256..=4095: none (no inferred role: file not in install index)")
            && stdout.contains(
                "private 4096..=8191: none (no inferred role: file not in install index)"
            ),
        "{stdout}"
    );
}

/// A FIFO elsewhere in the install must not block catalog discovery.
// Subprocess hang-watchdog timeout in a CLI integration test (not simulation logic).
#[cfg(unix)]
#[test]
#[allow(clippy::disallowed_methods)]
fn lift_install_discovery_skips_fifos_in_mounts() {
    use std::time::{Duration, Instant};
    let install = SyntheticInstall::new();
    let downloads = install.root.join("Downloads");
    std::fs::create_dir_all(&downloads).expect("mkdir Downloads");
    let status = Command::new("mkfifo")
        .arg(downloads.join("pipe.iff"))
        .arg(downloads.join("pipe.far"))
        .status()
        .expect("mkfifo should be available on Unix");
    assert!(status.success(), "mkfifo failed");

    let mut child = Command::new(cli_bin())
        .arg("lift")
        .arg(install.far())
        .args(["--entry", "Thing.iff", "--tree", "4096"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lift");
    let deadline = Instant::now() + Duration::from_secs(20);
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
    let st = exited.expect("lift blocked on a FIFO in the install's Downloads mount");
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read stdout");
    assert!(st.success(), "{stdout}");
    assert!(
        stdout.contains("GameData/Global/Global.iff (install catalog)"),
        "{stdout}"
    );
}
