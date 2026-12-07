//! Opening the shell over a new store compacts the import it runs, so a
//! first run's file holds no pages the import freed. Needs an install.

use super::*;

/// Bytes of the file at `path`.
fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).expect("store file").len()
}

#[test]
fn a_fresh_import_is_compacted_and_a_reopen_does_not_import_again() {
    let Some(install_root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL is not set; skipping the fresh import compaction test");
        return;
    };
    let dir = TempStagingDir::new("fresh-import").unwrap();
    let id = neighborhood_id_for_slot(1);

    // The same import without the compaction.
    let plain_path = dir.path().join("plain.redb");
    {
        let install = Install::detect(&install_root).unwrap();
        let plain = NeighborhoodStore::open(&plain_path).unwrap();
        import_neighborhood(&install, &plain, &id).unwrap();
    }
    let plain_len = file_len(&plain_path);

    let saves = dir.path().join("saves.redb");
    let open = || {
        NeighborhoodShell::open(
            install_root.clone(),
            saves.clone(),
            1,
            false,
            Vec::new(),
            Frames::default(),
        )
        .expect("open the neighborhood shell")
    };
    let shell = open();
    let imported = shell.stored_neighborhood().instance_id;
    drop(shell);
    let fresh_len = file_len(&saves);
    assert!(
        fresh_len < plain_len,
        "the first open compacts its import: {fresh_len} bytes, {plain_len} without"
    );

    // The second open finds the import and keeps the file as it was.
    let shell = open();
    assert_eq!(shell.stored_neighborhood().instance_id, imported);
    drop(shell);
    assert_eq!(file_len(&saves), fresh_len);
}
