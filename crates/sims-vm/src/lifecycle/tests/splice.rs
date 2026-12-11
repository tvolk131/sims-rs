//! A neighborhood's `Characters` files spliced into the install cache's
//! base catalog ([`Catalog::splice`]) give what a whole build gives.

use super::super::store::{splice_characters, with_characters};
use super::*;

/// The Complete Collection's base catalog, without any neighborhood's
/// `Characters` files.
const BASE_OBJECTS: usize = 5282;

/// A collision case: what it is, the character files, and whether they
/// splice.
type Case = (&'static str, BTreeMap<String, Vec<u8>>, bool);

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

/// The catalogs `a` and `b` are the same, field for field.
fn assert_same_catalog(a: &Catalog, b: &Catalog, what: &str) {
    assert_eq!(a.global, b.global, "{what}: global");
    assert_eq!(a.objects, b.objects, "{what}: objects");
    assert_eq!(a.by_guid, b.by_guid, "{what}: by GUID");
    assert_eq!(a.semi_globals, b.semi_globals, "{what}: semi-globals");
    assert_eq!(a.diagnostics, b.diagnostics, "{what}: diagnostics");
}

/// The cached runtime for `files` is the uncached one: the same catalog,
/// program (every library whole), people and lot prices.
fn assert_same_runtime(
    root: &Path,
    cache: &VmInstallCache,
    stored: &StoredNeighborhood,
    files: &BTreeMap<String, Vec<u8>>,
    what: &str,
) {
    let cached = StoreRuntime::from_snapshot_with_cache(cache, stored.clone(), files).unwrap();
    let full = StoreRuntime::from_snapshot(root, stored.clone(), files).unwrap();
    assert_eq!(
        cached.index.resources.len(),
        full.index.resources.len(),
        "{what}: index"
    );
    assert_same_catalog(&cached.catalog, &full.catalog, what);
    let (c, f) = (&cached.program, &full.program);
    assert_eq!(c.global, f.global, "{what}: global library");
    assert_eq!(
        c.libraries.keys().collect::<Vec<_>>(),
        f.libraries.keys().collect::<Vec<_>>(),
        "{what}: libraries"
    );
    for (resource, library) in &c.libraries {
        assert_eq!(
            format!("{:?}", **library),
            format!("{:?}", &*f.libraries[resource]),
            "{what}: library {resource}"
        );
    }
    assert_eq!(
        c.semi_globals, f.semi_globals,
        "{what}: program semi-globals"
    );
    assert_eq!(c.careers, f.careers, "{what}: careers");
    assert_eq!(c.career_texts_end, f.career_texts_end, "{what}");
    assert_eq!(c.labels_hold_no_token, f.labels_hold_no_token, "{what}");
    assert_eq!(c.characters, f.characters, "{what}: characters");
    assert_eq!(c.character_files, f.character_files, "{what}: files");
    assert_eq!(c.people, f.people, "{what}: people");
    assert_eq!(
        cached.unresolved_people, full.unresolved_people,
        "{what}: unresolved people"
    );
    assert!(full.prices.floor_categories.complete, "{what}: floors read");
    assert_eq!(cached.prices, full.prices, "{what}: lot prices");
}

/// The UserData neighborhood's stored state, from a fresh store.
fn stored_user_data(root: &Path) -> StoredNeighborhood {
    let db = TempDb::new("splice");
    let store = NeighborhoodStore::open(&db.0).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    store.load_neighborhood("UserData").unwrap().unwrap()
}

/// Every neighborhood of the Complete Collection splices its people into
/// the cached base catalog of 5,282 objects without building the whole
/// index again, and gets the catalog the whole build gives; UserData's
/// whole runtime is the uncached one.
#[test]
fn every_installed_neighborhood_splices_as_the_whole_build_registers() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let cache = VmInstallCache::load(&root).unwrap();
    let inner = &cache.inner;
    assert_eq!(inner.base_catalog.objects.len(), BASE_OBJECTS);
    // The runtime comparisons below take the cached base program and
    // people, not a whole reload.
    assert!(inner.base_program.is_some() && inner.base_people.is_some());
    let found = neighborhoods(&root);
    assert!(found.len() >= 2, "{found:?}");
    for directory in &found {
        let files = files_in(&directory.join("Characters"));
        let what = directory.display().to_string();
        let (index, inserted) = with_characters(&inner.base_index, &files).unwrap();
        assert_eq!(inserted.start, inner.splice_base_start(), "{what}");
        let (catalog, spliced) = splice_characters(inner, &index, inserted).unwrap();
        assert!(spliced, "{what} builds the whole index");
        assert!(catalog.objects.len() >= BASE_OBJECTS, "{what}");
        let whole = Catalog::build_with_pool(&index, &inner.pool).unwrap();
        assert_same_catalog(&catalog, &whole, &what);
    }
    let files = files_in(&root.join("UserData/Characters"));
    let (index, catalog) = cache.catalog_with_character_files(&files).unwrap();
    let whole = Catalog::build_with_pool(&index, &inner.pool).unwrap();
    assert_same_catalog(&catalog, &whole, "public UserData");
    assert_same_runtime(&root, &cache, &stored_user_data(&root), &files, "UserData");
}

/// Neighborhoods without people reuse the base catalog as it is.
#[test]
fn no_characters_reuse_the_base_catalog() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let cache = VmInstallCache::load(&root).unwrap();
    let inner = &cache.inner;
    let (index, inserted) = with_characters(&inner.base_index, &BTreeMap::new()).unwrap();
    assert!(Arc::ptr_eq(&index, &inner.base_index));
    assert!(inserted.is_empty());
    let (catalog, spliced) = splice_characters(inner, &index, inserted).unwrap();
    assert!(spliced);
    assert_same_catalog(&catalog, &inner.base_catalog, "no characters");
    let (index, catalog) = cache
        .catalog_with_character_files(&BTreeMap::new())
        .unwrap();
    assert!(Arc::ptr_eq(&index, cache.base_index()));
    assert_same_catalog(&catalog, cache.base_catalog(), "public, no characters");
}

/// Character files that collide with what the base already registers
/// still give the whole build's catalog, program and people, spliced or
/// not:
/// - a person file under the name of a base object file before the
///   splice (the cached splice's old name test built the whole index for
///   it; the cache's splice does not need to);
/// - a person file under the name of a semi-global a base link searched
///   for, which builds the whole index;
/// - the same person file twice, in two folders, so the second's key is
///   held and it adds nothing;
/// - a file that opens a sibling (`<name>.iff.iff`), which builds the
///   whole index;
/// - a later base file (a download) added as a person file, whose
///   definitions share GUIDs with it, which builds the whole index;
/// - a person file named `Global.iff`, the base's `work.iff` again, and a
///   `Careers.txt`, which the cache's old splice built whole for and which
///   now splice (the program reads the careers again when a `work.iff` or
///   `Careers.txt` is inserted).
#[test]
fn colliding_character_files_give_the_whole_build() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let cache = VmInstallCache::load(&root).unwrap();
    let inner = &cache.inner;
    assert!(inner.base_program.is_some() && inner.base_people.is_some());
    let stored = stored_user_data(&root);
    let people = files_in(&root.join("UserData/Characters"));
    let (first_name, first) = people.iter().next().expect("a person file");
    let start = inner.splice_base_start();
    let base = &inner.base_index;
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
            .expect("a base file before the splice")
    };
    let download = base.resources[start..]
        .iter()
        .find(|r| is_iff(&r.file_name_cow()))
        .expect("a download after the splice");
    let download_bytes = download.read_with(&inner.pool).unwrap().to_vec();
    let (_, work) = base.named("work.iff").next().expect("a work.iff");
    let work_bytes = work.read_with(&inner.pool).unwrap().to_vec();

    let cases: Vec<Case> = vec![
        (
            "a base object file's name",
            BTreeMap::from([(format!("Early/{}", early(false)), first.clone())]),
            true,
        ),
        (
            "a semi-global's name",
            BTreeMap::from([(format!("Early/{}", early(true)), first.clone())]),
            false,
        ),
        (
            "a held key",
            BTreeMap::from([
                (format!("A/{first_name}"), first.clone()),
                (format!("B/{first_name}"), first.clone()),
            ]),
            true,
        ),
        (
            "a sibling",
            BTreeMap::from([("User09990.iff.iff".to_owned(), first.clone())]),
            false,
        ),
        (
            "a later base file's GUIDs",
            BTreeMap::from([("User09991.iff".to_owned(), download_bytes)]),
            false,
        ),
        (
            "a Global.iff",
            BTreeMap::from([("Global.iff".to_owned(), first.clone())]),
            true,
        ),
        (
            "a WORK.IFF",
            BTreeMap::from([("WORK.IFF".to_owned(), work_bytes)]),
            true,
        ),
        (
            "a CAREERS.TXT",
            BTreeMap::from([("CAREERS.TXT".to_owned(), vec![0])]),
            true,
        ),
    ];
    for (what, files, splices) in &cases {
        let (index, inserted) = with_characters(&inner.base_index, files).unwrap();
        let (catalog, spliced) = splice_characters(inner, &index, inserted).unwrap();
        assert_eq!(spliced, *splices, "{what}");
        let whole = Catalog::build_with_pool(&index, &inner.pool).unwrap();
        assert_same_catalog(&catalog, &whole, what);
        let (_, public) = cache.catalog_with_character_files(files).unwrap();
        assert_same_catalog(&public, &whole, what);
        assert_same_runtime(&root, &cache, &stored, files, what);
    }
}

/// A neighborhood whose `work.iff` and a person's behavior both fail to
/// parse fails with the error the uncached load gives: the careers' first,
/// as `Program::link_with_pool` reads them.
#[test]
fn a_spliced_failure_is_the_whole_build_failure() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let cache = VmInstallCache::load(&root).unwrap();
    let stored = stored_user_data(&root);
    let people = files_in(&root.join("UserData/Characters"));
    let (_, first) = people.iter().next().expect("a person file");
    let person = sims_formats::iff::Iff::parse(first.clone()).unwrap();
    let mut chunks: Vec<_> = person
        .chunks
        .iter()
        .filter(|chunk| chunk.tag == *b"OBJD")
        .map(|chunk| sims_formats::iff::ChunkData {
            tag: chunk.tag,
            id: chunk.id,
            flags: chunk.flags,
            label: chunk.label.clone(),
            data: person.data(chunk).to_vec(),
        })
        .collect();
    chunks.push(sims_formats::iff::ChunkData {
        tag: *b"BHAV",
        id: 4096,
        flags: 0,
        label: "broken".into(),
        data: vec![0, 0],
    });
    let files = BTreeMap::from([
        ("work.iff".to_owned(), vec![0]),
        (
            "User09999.iff".to_owned(),
            sims_formats::iff::write(&chunks).unwrap(),
        ),
    ]);
    let (index, inserted) = with_characters(&cache.inner.base_index, &files).unwrap();
    let (_, spliced) = splice_characters(&cache.inner, &index, inserted).unwrap();
    assert!(spliced);
    let error = |result: Result<StoreRuntime, LifecycleError>| match result {
        Ok(_) => panic!("the broken files load"),
        Err(error) => error.to_string(),
    };
    let cached = error(StoreRuntime::from_snapshot_with_cache(
        &cache,
        stored.clone(),
        &files,
    ));
    let full = error(StoreRuntime::from_snapshot(&root, stored, &files));
    assert_eq!(cached, full);
    assert!(cached.contains("work.iff"), "{cached}");
}

/// A person file holding one person definition (`OBJD` version 138,
/// type 2) for `guid`, whose body strings (`STR#` 200) are missing.
fn person_without_body(guid: u32) -> Vec<u8> {
    let mut definition = vec![0; 216];
    definition[..4].copy_from_slice(&138u32.to_le_bytes());
    definition[18..20].copy_from_slice(&2u16.to_le_bytes());
    definition[28..32].copy_from_slice(&guid.to_le_bytes());
    definition[38..40].copy_from_slice(&200u16.to_le_bytes());
    sims_formats::iff::write(&[sims_formats::iff::ChunkData {
        tag: *b"OBJD",
        id: 128,
        flags: 0,
        label: "person".into(),
        data: definition,
    }])
    .unwrap()
}

/// Two inserted people that both fail to load: a new one in the first
/// inserted file, and a base person replaced in the second. The whole load
/// asks for the base person's GUID first, where its base definition stands,
/// so the cached load must fail on the second file too.
#[test]
fn a_replaced_base_person_fails_first_as_in_the_whole_load() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let cache = VmInstallCache::load(&root).unwrap();
    let inner = &cache.inner;
    assert!(inner.base_program.is_some() && inner.base_people.is_some());
    let start = inner.splice_base_start();
    let base_person = inner
        .base_catalog
        .objects
        .iter()
        .find(|o| {
            o.kind == 2
                && o.resource < start
                && inner.base_catalog.object(o.guid).map(|w| w.resource) == Some(o.resource)
        })
        .expect("a base person")
        .guid;
    let new_person = (1u32..)
        .find(|guid| inner.base_catalog.object(*guid).is_none())
        .unwrap();
    // Which of the two names the index puts first.
    let names = ["Replacement.iff", "Newcomer.iff"];
    let probe = BTreeMap::from(names.map(|name| (name.to_owned(), Vec::new())));
    let (index, inserted) = with_characters(&inner.base_index, &probe).unwrap();
    let order: Vec<String> = index.resources[inserted]
        .iter()
        .map(|r| r.file_name_cow().into_owned())
        .collect();
    let (first, second) = (order[0].clone(), order[1].clone());
    let files = BTreeMap::from([
        (first, person_without_body(new_person)),
        (second.clone(), person_without_body(base_person)),
    ]);
    let (index, inserted) = with_characters(&inner.base_index, &files).unwrap();
    let (_, spliced) = splice_characters(inner, &index, inserted).unwrap();
    assert!(spliced);
    let stored = stored_user_data(&root);
    let error = |result: Result<StoreRuntime, LifecycleError>| match result {
        Ok(_) => panic!("the broken people load"),
        Err(error) => error.to_string(),
    };
    let cached = error(StoreRuntime::from_snapshot_with_cache(
        &cache,
        stored.clone(),
        &files,
    ));
    let full = error(StoreRuntime::from_snapshot(&root, stored, &files));
    assert_eq!(cached, full);
    assert!(cached.contains(&second), "{cached}");
}
