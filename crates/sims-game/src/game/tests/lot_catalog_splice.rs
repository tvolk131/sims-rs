//! Lot entry with the shared install assets splices the lot's people into
//! the VM cache's base catalog ([`load_lot_assets`]) and gets the catalog
//! and index the whole build gives: the base index with the files added,
//! then [`Catalog::build_with_pool`].

use super::opening::load_lot_assets;
use super::*;

/// The files of `directory`, by name, in name order.
#[expect(clippy::disallowed_methods, reason = "sorted before use")]
fn files_in(directory: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap())
        })
        .collect()
}

/// Every neighborhood folder of the install that has people, in name order.
#[expect(clippy::disallowed_methods, reason = "sorted before use")]
fn neighborhoods(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("Characters").is_dir())
        .collect();
    found.sort();
    found
}

/// The lot assets `shared` gives for `files` hold the index and catalog
/// the whole build gives for `shared`'s base index with `files` added.
fn assert_whole_build(
    root: &Path,
    shared: &Arc<InstallAssets>,
    files: &BTreeMap<String, Vec<u8>>,
    what: &str,
) {
    let pool = Arc::new(ArchivePool::new());
    let (_, index, catalog, ..) = load_lot_assets(root, files, &pool, Some(shared)).unwrap();
    let mut whole_index = (*shared.base_index).clone();
    whole_index.add_character_files(files).unwrap();
    let whole = Catalog::build_with_pool(&whole_index, &pool).unwrap();
    assert_eq!(index.root, whole_index.root, "{what}: root");
    assert_eq!(index.mounts, whole_index.mounts, "{what}: mounts");
    assert_eq!(index.resources, whole_index.resources, "{what}: resources");
    assert_eq!(index.diagnostics, whole_index.diagnostics, "{what}: index");
    assert_eq!(catalog.global, whole.global, "{what}: global");
    assert_eq!(catalog.objects, whole.objects, "{what}: objects");
    assert_eq!(catalog.by_guid, whole.by_guid, "{what}: by GUID");
    assert_eq!(
        catalog.semi_globals, whole.semi_globals,
        "{what}: semi-globals"
    );
    assert_eq!(
        catalog.diagnostics, whole.diagnostics,
        "{what}: diagnostics"
    );
}

/// Every installed neighborhood's people, and files that collide with the
/// base (which the cache builds whole for, or splices), enter a lot with
/// the whole build's catalog. The shared assets are loaded both on their
/// own and from the neighborhood shell's base index, whose resources are
/// the VM cache's; a supplied base index that is not the cache's keeps the
/// whole build on that index.
#[test]
fn lot_entry_splices_people_as_the_whole_build() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let install = Install::detect(&root).unwrap();
    let own =
        Arc::new(InstallAssets::load(&install, Arc::new(ArchivePool::new()), None, None).unwrap());
    let shell_index = Arc::new(Index::build(&install).unwrap());
    let from_shell = Arc::new(
        InstallAssets::load(
            &install,
            Arc::new(ArchivePool::new()),
            Some(Arc::clone(&shell_index)),
            None,
        )
        .unwrap(),
    );
    assert!(Arc::ptr_eq(&from_shell.base_index, &shell_index));
    for shared in [&own, &from_shell] {
        let cache = shared.vm_cache().base_index();
        assert_eq!(shared.base_index.mounts, cache.mounts);
        assert_eq!(shared.base_index.resources, cache.resources);
        assert_eq!(shared.base_index.diagnostics, cache.diagnostics);
        assert!(shared.splice_base);
    }

    // No people: the shared base, as it is.
    let pool = Arc::new(ArchivePool::new());
    let (_, index, catalog, ..) =
        load_lot_assets(&root, &BTreeMap::new(), &pool, Some(&own)).unwrap();
    assert!(Arc::ptr_eq(&index, &own.base_index));
    assert!(Arc::ptr_eq(&catalog, &own.base_catalog));

    let mut checked = 0;
    for directory in &neighborhoods(&root) {
        let files = files_in(&directory.join("Characters"));
        if files.is_empty() {
            continue;
        }
        checked += 1;
        let what = directory.display().to_string();
        assert_whole_build(&root, &own, &files, &what);
        assert_whole_build(&root, &from_shell, &files, &format!("{what} (shell)"));
    }
    assert!(checked >= 2, "{checked} neighborhoods with people");

    // A supplied base index without the install's last file is not the
    // cache's: the lot builds on it, not on the cache's base.
    let mut fewer = Index::build(&install).unwrap();
    fewer.resources.pop().expect("a file");
    let supplied = Arc::new(
        InstallAssets::load(
            &install,
            Arc::new(ArchivePool::new()),
            Some(Arc::new(fewer)),
            None,
        )
        .unwrap(),
    );
    assert!(!supplied.splice_base);
    let files = files_in(&root.join("UserData/Characters"));
    assert_whole_build(&root, &supplied, &files, "a supplied base");
    let (_, index, ..) = load_lot_assets(&root, &files, &pool, Some(&supplied)).unwrap();
    let (cached, _) = own.vm_cache().catalog_with_character_files(&files).unwrap();
    assert_eq!(index.resources.len() + 1, cached.resources.len());

    let base = &own.base_index;
    let people = files_in(&root.join("UserData/Characters"));
    let (first_name, first) = people.iter().next().expect("a person file");
    let characters = base.characters_mount();
    let start = base
        .resources
        .iter()
        .position(|r| r.mount >= characters)
        .unwrap_or(base.resources.len());
    let is_iff = |name: &str| name.to_ascii_lowercase().ends_with(".iff");
    let early = |global: bool| {
        base.resources[..start]
            .iter()
            .map(|r| r.file_name_cow().into_owned())
            .find(|name| {
                let lower = name.to_ascii_lowercase();
                is_iff(name)
                    && lower != "global.iff"
                    && lower != "work.iff"
                    && lower.ends_with("globals.iff") == global
            })
            .expect("a base file before the people")
    };
    let download = base.resources[start..]
        .iter()
        .find(|r| is_iff(&r.file_name_cow()))
        .expect("a download after the people");
    let download_bytes = download.read_with(&own.pool).unwrap();
    let cases = [
        (
            "a base object file's name",
            BTreeMap::from([(format!("Early/{}", early(false)), first.clone())]),
        ),
        (
            "a semi-global's name",
            BTreeMap::from([(format!("Early/{}", early(true)), first.clone())]),
        ),
        (
            "a held key",
            BTreeMap::from([
                (format!("A/{first_name}"), first.clone()),
                (format!("B/{first_name}"), first.clone()),
            ]),
        ),
        (
            "a sibling",
            BTreeMap::from([("User09990.iff.iff".to_owned(), first.clone())]),
        ),
        (
            "a later base file's GUIDs",
            BTreeMap::from([("User09991.iff".to_owned(), download_bytes)]),
        ),
        (
            "a Global.iff",
            BTreeMap::from([("Global.iff".to_owned(), first.clone())]),
        ),
    ];
    for (what, files) in &cases {
        assert_whole_build(&root, &own, files, what);
    }
}
