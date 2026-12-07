//! A store an older build laid out (before compact saves, #848) is refused
//! when the shell opens it, and the refusal names the save file
//! (`save_file_hint`). Needs no install: the store is opened before the
//! shell reads any of the install's files, so a stub install root that
//! `Install::detect` accepts is enough.

use super::*;
use redb::ReadableDatabase;

/// The store's metadata table and keys, as `sims_sim::neighborhood_store`
/// names them. They are private there, so they are spelled out here.
const META: redb::TableDefinition<&str, &[u8]> = redb::TableDefinition::new("neighborhood_meta");
const STORE_ID_KEY: &str = "store_id";
const STORE_LAYOUT_KEY: &str = "store_layout";

/// Writes a store at `path` that has an identity and, unless `layout` is
/// `None`, that table layout.
fn write_store(path: &Path, layout: Option<u32>) {
    let db = redb::Database::create(path).expect("create the store");
    let txn = db.begin_write().expect("begin write");
    {
        let mut meta = txn.open_table(META).expect("open the metadata table");
        meta.insert(STORE_ID_KEY, 0x1234_u128.to_le_bytes().as_slice())
            .expect("write the store id");
        if let Some(layout) = layout {
            meta.insert(STORE_LAYOUT_KEY, layout.to_le_bytes().as_slice())
                .expect("write the store layout");
        }
    }
    txn.commit().expect("commit");
}

/// The store's layout record, read without the store's own checks.
fn stored_layout(path: &Path) -> Option<Vec<u8>> {
    let db = redb::Database::open(path).expect("open the store");
    let txn = db.begin_read().expect("begin read");
    let meta = txn.open_table(META).expect("open the metadata table");
    meta.get(STORE_LAYOUT_KEY)
        .expect("read the layout")
        .map(|v| v.value().to_vec())
}

/// An install root `Install::detect` accepts, holding no game files.
fn stub_install(dir: &Path) -> PathBuf {
    let root = dir.join("install");
    std::fs::create_dir_all(root.join("GameData/Objects")).expect("objects directory");
    std::fs::write(root.join("GameData/Behavior.iff"), b"").expect("behavior file");
    root
}

#[test]
fn the_shell_refuses_a_store_an_older_build_laid_out_and_names_the_file() {
    let dir = TempStagingDir::new("older-store-layout").unwrap();
    let install_root = stub_install(dir.path());
    for (name, layout, found) in [
        ("layout-less.redb", None, "none"),
        ("layout-0.redb", Some(0), "0"),
    ] {
        let saves = dir.path().join(name);
        write_store(&saves, layout);
        let Err(err) = NeighborhoodShell::open(
            install_root.clone(),
            saves.clone(),
            1,
            false,
            Vec::new(),
            Frames::default(),
        ) else {
            panic!("{name}: the shell opened a store an older build laid out");
        };
        let refusal = format!("store layout {found}, expected {}", sims_sim::STORE_LAYOUT);
        assert!(err.contains(&refusal), "{name}: the store's words: {err}");
        assert!(
            err.contains(&format!("(save file: {};", saves.display())),
            "{name}: names the save file: {err}"
        );
        assert!(
            err.contains("start fresh with --saves <new file>."),
            "{name}: says how to start fresh: {err}"
        );
        // Refused, not migrated: the store is as it was written.
        assert_eq!(
            stored_layout(&saves),
            layout.map(|l| l.to_le_bytes().to_vec()),
            "{name}: the store is left as it was"
        );
    }
}
