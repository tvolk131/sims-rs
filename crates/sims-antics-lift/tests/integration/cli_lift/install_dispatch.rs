//! Install dispatch: callee arities, watchdogs, unidentifiable entries, kept chunks.

use super::*;

/// A count is supplied only where the VM reads one when it executes the call: not for
/// an empty BHAV (no frame dimensions), nor for a flagged call opcode (0xA000), which
/// the VM refuses before dispatch.
#[test]
fn lift_callee_the_vm_would_not_dispatch_has_unknown_arity() {
    let install = SyntheticInstall::new();
    let empty = BhavChunk {
        instructions: Vec::new(),
        ..one_node_bhav(303, 1)
    };
    std::fs::write(
        install.global_dir().join("Global.iff"),
        synthetic_bhav_iff(&[one_node_bhav(300, 4), one_node_bhav(301, 6), empty]),
    )
    .expect("rewrite Global.iff");
    std::fs::write(
        install.global_dir().join("TestGlobals.iff"),
        synthetic_bhav_iff(&[one_node_bhav(8192, 1), one_node_bhav(0xA000, 1)]),
    )
    .expect("rewrite TestGlobals.iff");
    let caller = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Caller.iff");
    std::fs::write(
        &caller,
        object_iff(
            &[
                two_call_bhav(4096, 303, 300),
                two_call_bhav(4097, 0xA000, 300),
            ],
            true,
            Some(b"TestGlobals"),
        ),
    )
    .expect("write Caller.iff");

    let (ok, stdout, stderr) = run_lift(&[caller.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    let row = |id: &str| {
        stdout
            .lines()
            .find(|l| l.starts_with(id))
            .unwrap_or_default()
            .to_owned()
    };
    assert!(
        row("4096").contains("labeled-cfg (calls global 303, arity unknown)"),
        "{stdout}"
    );
    assert!(row("4097").contains("labeled-cfg"), "{stdout}");
    assert!(
        stdout.contains("global 256..=4095: 2 from GameData/Global/Global.iff")
            && stdout.contains("semi-global 8192+: 1 from GameData/Global/TestGlobals.iff"),
        "{stdout}"
    );
}

/// `Dual.iff` is an object with no `GLOB` link that another object links to as its
/// semi-global. Its private tree 4096 runs under Dual itself, which has no semi-global
/// library (the VM traps on 8192), so the call stays unknown; only Dual's own 8192+
/// trees, run as the library, take semi-global arities from Dual.
#[test]
fn lift_semi_global_arities_follow_the_calling_tree_not_the_file() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let dual = objects.join("Dual.iff");
    std::fs::write(
        &dual,
        object_iff(
            &[two_call_bhav(4096, 300, 8192), one_node_bhav(8192, 1)],
            true,
            None,
        ),
    )
    .expect("write Dual.iff");
    std::fs::write(
        objects.join("Linker.iff"),
        synthetic_object_iff(Some(b"Dual")),
    )
    .expect("write Linker.iff");

    let (ok, stdout, stderr) =
        run_lift(&[dual.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    let header = stdout.lines().next().unwrap_or_default();
    assert!(
        header.contains("private 4096..=8191: 1 from this file")
            && header.contains("semi-global 8192+: none (no resolved GLOB link)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("node 1 calls semi-global tree 8192 with inline operands but its arity is unknown; semi-global arities not loaded (no resolved GLOB link)"),
        "{stdout}"
    );

    let (ok, stdout, stderr) =
        run_lift(&[dual.as_os_str(), OsStr::new("--tree"), OsStr::new("8192")]);
    assert!(ok, "stderr: {stderr}");
    let header = stdout.lines().next().unwrap_or_default();
    assert!(
        header.contains(
            "private 4096..=8191: none (owner-dependent: semi-global file runs under the calling object)"
        ) && header.contains("semi-global 8192+: 1 from this file (linked as a semi-global)"),
        "{stdout}"
    );

    // Listing both shows each calling scope separately.
    let (ok, stdout, stderr) = run_lift(&[dual.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    let header = stdout.lines().next().unwrap_or_default();
    assert!(
        header.contains("for trees 4096..=8191: global 256..=4095: ")
            && header.contains(" | for trees 8192+: global 256..=4095: "),
        "{stdout}"
    );
    let row = stdout
        .lines()
        .find(|l| l.starts_with("4096"))
        .unwrap_or_default();
    assert!(row.contains("labeled-cfg"), "{stdout}");
}

/// Runs `lift` with `args`, failing the test if it does not exit within 20 s.
#[allow(clippy::disallowed_methods)]
fn run_lift_with_watchdog(args: &[&OsStr], what: &str) -> (bool, String) {
    use std::time::{Duration, Instant};
    let mut child = Command::new(cli_bin())
        .arg("lift")
        .args(args)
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
    let st = exited.unwrap_or_else(|| panic!("lift blocked on {what}"));
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read stdout");
    (st.success(), stdout)
}

/// A FIFO the catalog selects as `Global.iff`, or as an object's `GLOB` target, is
/// refused before any open on the arity path, so `lift` does not block on it.
#[cfg(unix)]
#[test]
fn lift_does_not_block_on_a_fifo_the_catalog_selects() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let owner = objects.join("Owner.iff");
    std::fs::write(&owner, synthetic_object_iff(Some(b"Pipe"))).expect("write Owner.iff");
    let status = Command::new("mkfifo")
        .arg(install.global_dir().join("Pipe.iff"))
        .status()
        .expect("mkfifo should be available on Unix");
    assert!(status.success(), "mkfifo failed");

    let (ok, stdout) = run_lift_with_watchdog(
        &[owner.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")],
        "a FIFO GLOB target",
    );
    assert!(ok, "{stdout}");
    assert!(
        stdout.contains(
            "semi-global 8192+: none (failed to read GameData/Global/Pipe.iff: not a regular file)"
        ),
        "{stdout}"
    );

    let global = install.global_dir().join("Global.iff");
    std::fs::remove_file(&global).expect("remove Global.iff");
    let status = Command::new("mkfifo")
        .arg(&global)
        .status()
        .expect("mkfifo should be available on Unix");
    assert!(status.success(), "mkfifo failed");
    let loose = objects.join("Loose.iff");
    let (ok, stdout) = run_lift_with_watchdog(
        &[loose.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")],
        "a FIFO Global.iff",
    );
    assert!(ok, "{stdout}");
    let why = "none (the VM cannot link this install: failed to read GameData/Global/Global.iff: not a regular file)";
    assert!(
        stdout.contains(&format!("global 256..=4095: {why}"))
            && stdout.contains(&format!("private 4096..=8191: {why}"))
            && stdout.contains(&format!("semi-global 8192+: {why}")),
        "{stdout}"
    );
}

/// An unidentifiable loose entry in install A must not lend A's arities to a file of
/// install B reached through a symlink in A, nor affect a FAR-member input of A.
#[cfg(unix)]
#[test]
fn lift_unidentifiable_entry_is_scoped_to_its_install_and_kind() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    let a = SyntheticInstall::new();
    let b = SyntheticInstall::new();
    let a_objects = a.root.join("GameData").join("Objects");
    let locked = a_objects.join("locked");
    std::fs::create_dir_all(&locked).expect("mkdir locked");
    std::fs::write(locked.join("Hidden.iff"), synthetic_object_iff(None)).expect("write");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    let _restore = RestoreMode(locked.clone());
    if std::fs::metadata(locked.join("Hidden.iff")).is_ok() {
        eprintln!("skipping: permissions are not enforced for this user");
        return;
    }

    // B's loose object, reached through a symlink in A.
    let link = a_objects.join("FromB.iff");
    std::os::unix::fs::symlink(
        b.root.join("GameData").join("Objects").join("Loose.iff"),
        &link,
    )
    .expect("symlink");
    let (ok, stdout, stderr) = run_lift(&[link.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "global 256..=4095: none (no inferred role: file resolves outside the install root)"
        ),
        "A's globals must not apply to B's file:\n{stdout}"
    );

    // A FAR member of A is identified; a loose unidentifiable entry cannot be it.
    let far = a.far();
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--list"),
    ]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("global 256..=4095: 2 from GameData/Global/Global.iff (install catalog)")
            && stdout.contains(
                "semi-global 8192+: 1 from GameData/Global/TestGlobals.iff (install catalog)"
            ),
        "{stdout}"
    );
}

/// An index path that cannot be `stat`ed (here: in a directory without search
/// permission) might be the lifted file under another role, so owner-dependent ranges
/// are unknown and the header names it.
#[cfg(unix)]
#[test]
fn lift_with_an_unidentifiable_index_path_keeps_owner_ranges_unknown() {
    use std::os::unix::fs::PermissionsExt;

    struct RestoreMode(PathBuf);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let locked = objects.join("locked");
    std::fs::create_dir_all(&locked).expect("mkdir locked");
    std::fs::write(locked.join("Hidden.iff"), synthetic_object_iff(None)).expect("write");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    let _restore = RestoreMode(locked.clone());
    if std::fs::metadata(locked.join("Hidden.iff")).is_ok() {
        eprintln!("skipping: permissions are not enforced for this user");
        return;
    }

    let loose = objects.join("Loose.iff");
    let (ok, stdout, stderr) = run_lift(&[loose.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    let why = "no inferred role: 1 install index path(s) that could be this file could not be identified: GameData/Objects/locked/Hidden.iff (";
    assert!(
        stdout.contains(&format!("global 256..=4095: none ({why}"))
            && stdout.contains(&format!("private 4096..=8191: none ({why}"))
            && stdout.contains(&format!("semi-global 8192+: none ({why}")),
        "{stdout}"
    );
}

/// Two BHAV chunks share an ID: the VM's loader keeps the last one in file order (deleted
/// ones included, whatever the flags' high byte), so that is the tree `lift` lists,
/// lifts, and describes with the file's arity context, and the duplicate is flagged.
/// The kept 4096 has a nonzero high flag byte, so a lookup keyed on flags (`Iff::get`)
/// would pick the first copy instead.
#[test]
fn lift_shows_the_duplicate_bhav_chunk_the_vm_keeps() {
    let install = SyntheticInstall::new();
    let named = |bhav: BhavChunk, label: &str, flags: u16| ChunkData {
        flags,
        label: label.to_owned(),
        ..bhav_chunk(&bhav)
    };
    let path = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Dup.iff");
    let chunks = vec![
        named(two_call_bhav(4096, 300, 8192), "FirstCopy", 0),
        named(two_call_bhav(4097, 300, 4096), "LiveCopy", 0),
        named(two_call_bhav(4096, 301, 300), "KeptCopy", 0x0100),
        named(two_call_bhav(4097, 301, 4096), "DeletedKept", 4),
        objd_chunk(),
        glob_chunk(b"TestGlobals"),
    ];
    std::fs::write(&path, write_iff(&chunks).expect("write_iff")).expect("write Dup.iff");
    let note = "// duplicate BHAV IDs: 4096 (2 chunks), 4097 (2 chunks); each shows the last chunk in file order, the one the VM keeps";

    let (ok, stdout, stderr) = run_lift(&[path.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains(note), "{stdout}");
    assert!(
        stdout.contains("KeptCopy")
            && stdout.contains("DeletedKept")
            && !stdout.contains("FirstCopy")
            && !stdout.contains("LiveCopy"),
        "{stdout}"
    );

    // KeptCopy calls global 301 (6 arguments) inline at its first node: the kept caller,
    // under this file's arity context, reads them from the next record and falls back.
    let row_4096 = stdout
        .lines()
        .find(|l| l.starts_with("4096"))
        .unwrap_or_default();
    assert!(
        row_4096.contains("labeled-cfg (calls global 301 with 6 args)")
            && row_4096.contains("KeptCopy"),
        "{stdout}"
    );

    let (ok, stdout, stderr) =
        run_lift(&[path.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("KeptCopy") && !stdout.contains("FirstCopy"),
        "{stdout}"
    );
    assert!(
        stdout.contains("node 0 calls global tree 301 with inline operands and 6 args (>4 reads following records)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("// duplicate BHAV IDs: 4096 (2 chunks);"),
        "{stdout}"
    );

    let (ok, stdout, stderr) = run_lift(&[path.as_os_str(), OsStr::new("--verify-equiv")]);
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains(note), "{stdout}");
    assert!(
        stdout.contains("KeptCopy")
            && stdout.contains("DeletedKept")
            && !stdout.contains("FirstCopy")
            && !stdout.contains("LiveCopy"),
        "{stdout}"
    );
}

/// A BHAV whose only chunk is deleted is still loaded by the VM, which can run it (here
/// live 4096 calls it), so `lift` lists, lifts and verifies it like any other tree.
#[test]
fn lift_includes_a_bhav_whose_only_chunk_is_deleted() {
    let install = SyntheticInstall::new();
    let path = install
        .root
        .join("GameData")
        .join("Objects")
        .join("DeletedOnly.iff");
    let mut deleted = bhav_chunk(&two_call_bhav(4097, 300, 300));
    deleted.flags = 4;
    deleted.label = "OnlyDeleted".to_owned();
    let chunks = vec![
        bhav_chunk(&two_call_bhav(4096, 300, 4097)),
        deleted,
        objd_chunk(),
        glob_chunk(b"TestGlobals"),
    ];
    std::fs::write(&path, write_iff(&chunks).expect("write_iff")).expect("write iff");

    let (ok, stdout, stderr) =
        run_lift(&[path.as_os_str(), OsStr::new("--tree"), OsStr::new("4097")]);
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains("OnlyDeleted"), "{stdout}");
    assert!(
        stdout.contains("private 4096..=8191: 2 from this file"),
        "{stdout}"
    );

    let (ok, stdout, stderr) = run_lift(&[path.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    let row = stdout
        .lines()
        .find(|l| l.starts_with("4097"))
        .unwrap_or_default();
    assert!(
        row.contains("structured") && row.contains("OnlyDeleted"),
        "{stdout}"
    );

    let (ok, stdout, stderr) = run_lift(&[path.as_os_str(), OsStr::new("--verify-equiv")]);
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains("OnlyDeleted"), "{stdout}");
    assert!(stdout.contains("Caller4096"), "{stdout}");
}

/// A private call runs the code owner's tree. A semi-global caller's owner is not this
/// file, so its call comments must not name this file's (here deleted-only) 4096; a
/// private caller in the same file still names its own private callee.
#[test]
fn lift_names_private_callees_only_for_private_callers() {
    let install = SyntheticInstall::new();
    let path = install.global_dir().join("TestGlobals.iff");
    let mut not_the_owners = bhav_chunk(&one_node_bhav(4096, 0));
    not_the_owners.flags = 4;
    not_the_owners.label = "NotTheOwners".to_owned();
    std::fs::write(
        &path,
        write_iff(&[
            bhav_chunk(&two_call_bhav(8192, 300, 4096)),
            not_the_owners,
            bhav_chunk(&two_call_bhav(4097, 300, 4096)),
        ])
        .expect("write_iff"),
    )
    .expect("write TestGlobals.iff");

    for extra in [None, Some("--no-catalog")] {
        let mut args = vec![path.as_os_str(), OsStr::new("--tree"), OsStr::new("8192")];
        args.extend(extra.map(OsStr::new));
        let (ok, stdout, stderr) = run_lift(&args);
        assert!(ok, "stderr: {stderr}");
        assert!(stdout.contains("call 4096"), "{stdout}");
        assert!(!stdout.contains("NotTheOwners"), "{extra:?}: {stdout}");
    }
    let (ok, stdout, stderr) = run_lift(&[
        path.as_os_str(),
        OsStr::new("--tree"),
        OsStr::new("4097"),
        OsStr::new("--no-catalog"),
    ]);
    assert!(ok, "stderr: {stderr}");
    assert!(stdout.contains("\"NotTheOwners\""), "{stdout}");
}
