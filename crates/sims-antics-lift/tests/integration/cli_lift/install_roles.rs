//! Install file roles: ambiguity, identity, test hooks, and files the VM rejects.

use super::*;

#[test]
fn lift_override_ambiguity_and_bang_directories() {
    let install = SyntheticInstall::new();
    let far = install.far();
    let tmp = CleanupDir::new("override-ambiguity");
    let globals_bytes = std::fs::read(install.global_dir().join("Global.iff")).expect("read");

    let lib = tmp.path().join("Lib.far");
    std::fs::write(
        &lib,
        package_far(&[
            ("a/Global.iff", &globals_bytes),
            ("b/Global.iff", &globals_bytes),
        ])
        .expect("package"),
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
        !ok && stderr.contains("--globals: ambiguous FAR member 'Global.iff' matched 2"),
        "stderr: {stderr}"
    );

    // A loose IFF under a directory whose name contains `.far!` is used as-is.
    let staging = tmp.path().join("Patch.far! staging");
    std::fs::create_dir_all(&staging).expect("mkdir staging");
    let staged = staging.join("Global.iff");
    std::fs::write(&staged, &globals_bytes).expect("write staged");
    let (ok, stdout, stderr) = run_lift(&[
        far.as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
        OsStr::new("--no-catalog"),
        OsStr::new("--globals"),
        staged.as_os_str(),
    ]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("Patch.far! staging/Global.iff (explicit)"),
        "{stdout}"
    );
}

/// `Objects/link/../Target.iff` opens the `Target.iff` beside the link's target, not
/// `Objects/Target.iff`: the catalog entry must be the file actually opened, or none.
#[cfg(unix)]
#[test]
fn lift_symlink_then_dotdot_uses_the_opened_file_not_the_lexical_entry() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");

    // Target inside the install: the opened file is registered and has its own GLOB
    // link, while the lexical entry (Objects/Target.iff) is an unregistered IFF with
    // none. The object cache keys files by base name (0x43e44b), and a file with no
    // OBJD holds no key (0x43ba46), so both files can sit in one install. A registered
    // lexical file would take the key and keep `actual/Target.iff` out of the catalog.
    std::fs::write(
        objects.join("Target.iff"),
        object_iff(&[two_call_bhav(4096, 300, 8192)], false, None),
    )
    .expect("write Target.iff");
    std::fs::create_dir_all(objects.join("actual").join("sub")).expect("mkdir actual/sub");
    std::fs::write(
        objects.join("actual").join("Target.iff"),
        synthetic_object_iff(Some(b"TestGlobals")),
    )
    .expect("write actual/Target.iff");
    std::os::unix::fs::symlink(objects.join("actual").join("sub"), objects.join("link"))
        .expect("symlink link");
    let via = objects.join("link").join("..").join("Target.iff");
    let (ok, stdout, stderr) = run_lift(&[via.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "semi-global 8192+: 1 from GameData/Global/TestGlobals.iff (install catalog)"
        ),
        "must resolve through the opened actual/Target.iff:\n{stdout}"
    );
    // The lexical entry alone resolves no semi-global.
    let (ok, stdout, stderr) =
        run_lift(&[objects.join("Target.iff").as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(!stdout.contains("TestGlobals"), "{stdout}");

    // Target outside the install: no inferred role, and the header says why.
    let outside = CleanupDir::new("dotdot-outside");
    std::fs::create_dir_all(outside.path().join("sub")).expect("mkdir outside/sub");
    std::fs::write(
        outside.path().join("Loose.iff"),
        synthetic_object_iff(Some(b"TestGlobals")),
    )
    .expect("write outside/Loose.iff");
    std::os::unix::fs::symlink(outside.path().join("sub"), objects.join("away"))
        .expect("symlink away");
    let via = objects.join("away").join("..").join("Loose.iff");
    let (ok, stdout, stderr) = run_lift(&[via.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains(
            "private 4096..=8191: none (no inferred role: file resolves outside the install root)"
        ),
        "{stdout}"
    );
}

/// `Objects/Global.iff` is a hard link to `Global/Global.iff`, and `Objects/link` points
/// at `Global/sub`. Whether the file is opened directly or as `Objects/link/../Global.iff`
/// (which names the object alias lexically), it is one file with two roles, so its
/// role is inferred and the header names both entries.
#[cfg(unix)]
#[test]
fn lift_file_indexed_under_two_roles_is_ambiguous() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let global = install.global_dir().join("Global.iff");
    std::fs::hard_link(&global, objects.join("Global.iff")).expect("hard link Global.iff");
    std::fs::create_dir_all(install.global_dir().join("sub")).expect("mkdir Global/sub");
    std::os::unix::fs::symlink(install.global_dir().join("sub"), objects.join("link"))
        .expect("symlink link");

    let why = "no inferred role: the same file is indexed as GameData/Global/Global.iff and GameData/Objects/Global.iff";
    for input in [
        global.clone(),
        objects.join("link").join("..").join("Global.iff"),
    ] {
        let (ok, stdout, stderr) = run_lift(&[input.as_os_str(), OsStr::new("--list")]);
        assert!(ok, "stderr: {stderr}");
        assert!(
            stdout.contains(&format!("global 256..=4095: none ({why})"))
                && stdout.contains(&format!("private 4096..=8191: none ({why})"))
                && stdout.contains(&format!("semi-global 8192+: none ({why})")),
            "{}:\n{stdout}",
            input.display()
        );
    }
}

/// The shipped binary has no test hook: the former
/// `SIMS_ANTICS_TEST_REPLACE_INPUT_AFTER_READ` variable must not make `lift` touch its
/// input.
#[test]
fn lift_has_no_input_replacing_test_hook() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let loose = objects.join("Loose.iff");
    let before = std::fs::read(&loose).expect("read Loose.iff");
    let staged = objects.join("Loose.iff.saving");
    std::fs::write(&staged, synthetic_object_iff(Some(b"TestGlobals"))).expect("stage");

    let out = Command::new(cli_bin())
        .arg("lift")
        .arg(&loose)
        .arg("--list")
        .env("SIMS_ANTICS_TEST_REPLACE_INPUT_AFTER_READ", &staged)
        .output()
        .expect("run lift");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(staged.exists(), "the staged file must be left alone");
    assert_eq!(
        std::fs::read(&loose).expect("reread"),
        before,
        "the input must not change"
    );
}

/// An atomic save replaces the file at a path with a new inode. The lookup uses the
/// identity of the handle the bytes were read through (as `lift` does, keeping that
/// handle open until the lookup is done), so the replaced file never matches the new
/// index entry.
#[cfg(unix)]
#[test]
fn catalog_lookup_never_matches_a_file_replaced_after_reading() {
    use sims_antics::arity_catalog::{FileIdentity, ResourceMatch};
    use sims_antics_lift::InstallArityCatalog;

    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let loose = objects.join("Loose.iff");
    let mut read_handle = std::fs::File::open(&loose).expect("open Loose.iff");
    let mut bytes = Vec::new();
    read_handle.read_to_end(&mut bytes).expect("read");
    let read_identity = FileIdentity::of_open(&read_handle, &loose).expect("fstat");

    let staged = objects.join("Loose.iff.saving");
    std::fs::write(&staged, synthetic_object_iff(Some(b"TestGlobals"))).expect("stage");
    std::fs::rename(&staged, &loose).expect("atomic replace");

    let catalog = InstallArityCatalog::load(&install.root).expect("load catalog");
    assert_eq!(
        catalog.resource_for(&loose, &read_identity, None),
        ResourceMatch::Unindexed,
        "the file that was read is no longer indexed"
    );
    let now = FileIdentity::of_path(&loose).expect("stat");
    assert!(matches!(
        catalog.resource_for(&loose, &now, None),
        ResourceMatch::Unique(_)
    ));
    drop(read_handle);
}

/// The catalog is built from the whole index, as the VM builds it: a dangling
/// `Global/Shared.iff` comes before `Objects/Shared.iff` in name resolution, so the
/// owner's `GLOB "Shared"` resolves to the dangling file and its semi-global arities are
/// unknown, rather than borrowing the second file's.
#[cfg(unix)]
#[test]
fn lift_semi_global_link_resolves_to_the_first_file_even_when_it_is_dangling() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    std::os::unix::fs::symlink(
        install.global_dir().join("missing-target.iff"),
        install.global_dir().join("Shared.iff"),
    )
    .expect("dangling symlink");
    std::fs::write(
        objects.join("Shared.iff"),
        synthetic_bhav_iff(&[one_node_bhav(8192, 6)]),
    )
    .expect("write Objects/Shared.iff");
    let owner = objects.join("Owner.iff");
    std::fs::write(&owner, synthetic_object_iff(Some(b"Shared"))).expect("write Owner.iff");

    let (ok, stdout, stderr) = run_lift(&[owner.as_os_str(), OsStr::new("--list")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("private 4096..=8191: 3 from this file")
            && stdout
                .contains("semi-global 8192+: none (failed to read GameData/Global/Shared.iff")
            && !stdout.contains("GameData/Objects/Shared.iff"),
        "{stdout}"
    );
}

/// A `Global.iff` the VM's library loader rejects (BHAV 301 truncated, while 300 still
/// parses) supplies no arities, though its container parses and a per-chunk extractor
/// would skip 301 and keep 300. Without it the VM does not link at all, so every range
/// is unknown, and the header says why.
#[test]
fn lift_with_a_global_iff_the_vm_rejects_has_no_arities() {
    let install = SyntheticInstall::new();
    let valid = one_node_bhav(300, 4);
    let mut truncated = encode_bhav(&one_node_bhav(301, 6)).expect("encode_bhav");
    truncated.truncate(4);
    std::fs::write(
        install.global_dir().join("Global.iff"),
        write_iff(&[
            ChunkData {
                tag: *b"BHAV",
                id: 300,
                flags: 0,
                label: valid.label.clone(),
                data: encode_bhav(&valid).expect("encode_bhav"),
            },
            ChunkData {
                tag: *b"BHAV",
                id: 301,
                flags: 0,
                label: "Truncated".to_owned(),
                data: truncated,
            },
        ])
        .expect("write_iff"),
    )
    .expect("rewrite Global.iff");

    let (ok, stdout, stderr) = run_lift(&[
        install.far().as_os_str(),
        OsStr::new("--entry"),
        OsStr::new("Thing.iff"),
        OsStr::new("--tree"),
        OsStr::new("4096"),
    ]);
    assert!(ok, "stderr: {stderr}\nstdout: {stdout}");
    let header = stdout.lines().next().unwrap_or_default();
    let why =
        "none (the VM cannot link this install: the VM would not load GameData/Global/Global.iff: ";
    assert!(
        header.contains(&format!("global 256..=4095: {why}"))
            && header.contains(&format!("private 4096..=8191: {why}"))
            && header.contains(&format!("semi-global 8192+: {why}")),
        "{stdout}"
    );
}

/// An indexed `Global.iff` that cannot be read (for any user: here a dangling symlink,
/// which the index keeps) leaves the VM unable to link, so no call runs and every range
/// is unknown.
#[cfg(unix)]
#[test]
fn lift_with_an_unreadable_global_iff_has_no_arities() {
    let install = SyntheticInstall::new();
    let global = install.global_dir().join("Global.iff");
    std::fs::remove_file(&global).expect("remove Global.iff");
    std::os::unix::fs::symlink(install.root.join("missing.iff"), &global)
        .expect("symlink Global.iff");
    assert!(
        std::fs::File::open(&global).is_err(),
        "Global.iff must be unreadable"
    );
    let loose = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Loose.iff");
    let (ok, stdout, stderr) =
        run_lift(&[loose.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    let header = stdout.lines().next().unwrap_or_default();
    let why = "none (the VM cannot link this install: failed to read GameData/Global/Global.iff";
    assert!(
        header.contains(&format!("global 256..=4095: {why}"))
            && header.contains(&format!("private 4096..=8191: {why}"))
            && header.contains(&format!("semi-global 8192+: {why}")),
        "{stdout}"
    );
}

/// The owner's own file must also pass the VM's library loader: with a truncated BHAV
/// the VM rejects it. That object's link then fails, so none of its calls run, and no
/// count can misdescribe one; its private counts are reported unknown, with the reason,
/// rather than taken from a library the VM never loads.
#[test]
fn lift_owner_file_the_vm_rejects_has_no_private_arities() {
    let install = SyntheticInstall::new();
    let mut truncated = encode_bhav(&one_node_bhav(4099, 1)).expect("encode_bhav");
    truncated.truncate(4);
    let broken = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Broken.iff");
    let mut chunks = vec![
        bhav_chunk(&two_call_bhav(4096, 300, 4097)),
        bhav_chunk(&one_node_bhav(4097, 1)),
        objd_chunk(),
        glob_chunk(b"TestGlobals"),
    ];
    chunks.push(ChunkData {
        tag: *b"BHAV",
        id: 4099,
        flags: 0,
        label: "Truncated".to_owned(),
        data: truncated,
    });
    std::fs::write(&broken, write_iff(&chunks).expect("write_iff")).expect("write Broken.iff");
    let (ok, stdout, stderr) =
        run_lift(&[broken.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    let header = stdout.lines().next().unwrap_or_default();
    assert!(
        header.contains(
            "private 4096..=8191: none (the VM would not load GameData/Objects/Broken.iff: "
        ) && header.contains("global 256..=4095: 2 from GameData/Global/Global.iff"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "node 1 calls private tree 4097 with inline operands but its arity is unknown"
        ),
        "{stdout}"
    );
}

/// Owner contexts come only from registered objects: an IFF with no `OBJD` (or whose
/// `OBJD` loses its GUID to a later registration) never runs its private trees, and a
/// `GLOB` in such a file makes no semi-global.
#[test]
fn lift_owner_roles_come_from_registered_objects_only() {
    let install = SyntheticInstall::new();
    let objects = install.root.join("GameData").join("Objects");
    let orphan = objects.join("Orphan.iff");
    std::fs::write(
        &orphan,
        object_iff(&[two_call_bhav(4096, 300, 8192)], false, Some(b"Lib")),
    )
    .expect("write Orphan.iff");
    let lib = objects.join("Lib.iff");
    std::fs::write(
        &lib,
        object_iff(
            &[two_call_bhav(8192, 300, 8193), one_node_bhav(8193, 1)],
            false,
            None,
        ),
    )
    .expect("write Lib.iff");

    let (ok, stdout, stderr) =
        run_lift(&[orphan.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("private 4096..=8191: none (never runs: no registered object definition (OBJD) in this file)"),
        "{stdout}"
    );
    let (ok, stdout, stderr) =
        run_lift(&[lib.as_os_str(), OsStr::new("--tree"), OsStr::new("8192")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("semi-global 8192+: none (never runs: no registered object links to this file as its semi-global)"),
        "{stdout}"
    );

    // Two files register the same GUID and the later registration wins. Within a
    // directory the index follows the original's file-table hash order (`Index::build`),
    // which registers Shadow2.iff before Shadow1.iff, so Shadow1.iff is the owner and
    // Shadow2.iff's OBJD registers nothing.
    let guid = 0x0BAD_F00D;
    let header_of = |name: &str| {
        let path = objects.join(name);
        let (ok, stdout, stderr) =
            run_lift(&[path.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
        assert!(ok, "stderr: {stderr}");
        stdout.lines().next().unwrap_or_default().to_owned()
    };
    for name in ["Shadow1.iff", "Shadow2.iff"] {
        let chunks = [
            bhav_chunk(&two_call_bhav(4096, 300, 4097)),
            bhav_chunk(&one_node_bhav(4097, 1)),
            objd_chunk_with_guid(guid),
        ];
        std::fs::write(objects.join(name), write_iff(&chunks).expect("write_iff"))
            .expect("write shadow");
    }
    let winner = header_of("Shadow1.iff");
    assert!(
        winner.contains("private 4096..=8191: 2 from this file"),
        "{winner}"
    );
    let loser = header_of("Shadow2.iff");
    assert!(
        loser.contains("private 4096..=8191: none (never runs: no registered object definition (OBJD) in this file)"),
        "{loser}"
    );
}

/// A `GLOB` name that resolves to a file in a mount a neighborhood's `Characters`
/// directory precedes (here `Downloads`) may resolve to a `Characters` file instead,
/// as the VM boots with that neighborhood; `lift` does not know which, so the
/// semi-global range is unknown.
#[test]
fn lift_glob_target_a_characters_file_could_shadow_is_unknown() {
    let install = SyntheticInstall::new();
    let downloads = install.root.join("Downloads");
    std::fs::create_dir_all(&downloads).expect("mkdir Downloads");
    std::fs::write(
        downloads.join("Shared.iff"),
        synthetic_bhav_iff(&[one_node_bhav(8192, 1)]),
    )
    .expect("write Downloads/Shared.iff");
    let characters = install.root.join("UserData").join("Characters");
    std::fs::create_dir_all(&characters).expect("mkdir Characters");
    std::fs::write(
        characters.join("Shared.iff"),
        synthetic_bhav_iff(&[one_node_bhav(8192, 6)]),
    )
    .expect("write Characters/Shared.iff");
    let owner = install
        .root
        .join("GameData")
        .join("Objects")
        .join("Owner.iff");
    std::fs::write(&owner, synthetic_object_iff(Some(b"Shared"))).expect("write Owner.iff");

    let (ok, stdout, stderr) =
        run_lift(&[owner.as_os_str(), OsStr::new("--tree"), OsStr::new("4096")]);
    assert!(ok, "stderr: {stderr}");
    assert!(
        stdout.contains("semi-global 8192+: none (a neighborhood's Characters file named Shared.iff would take precedence over Downloads/Shared.iff, and the neighborhood is not known)"),
        "{stdout}"
    );
    assert!(stdout.contains("structured lift fallback"), "{stdout}");
}
