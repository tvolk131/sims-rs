//! `Catalog::splice`: a neighborhood's `Characters` files spliced into a
//! catalog built without them give what the whole build gives.

use crate::common::{Tree, far, iff, objd};
use sims_content::{ArchivePool, Catalog, Index, Install};
use std::collections::BTreeMap;

/// A base game whose Global.far holds Global.iff and the given semi-globals.
fn base(tree: &Tree, semi_globals: &[(&str, &[u8])]) {
    let global = iff(&[]);
    let mut members = vec![("Global.iff", &global[..])];
    members.extend_from_slice(semi_globals);
    tree.file("GameData/Behavior.iff", b"")
        .file("GameData/Global/Global.far", &far(&members))
        .dir("GameData/Objects");
}

/// A GLOB link to `name`.
fn link(name: &str) -> Vec<u8> {
    let mut bytes = vec![name.len() as u8];
    bytes.extend_from_slice(name.as_bytes());
    bytes
}

/// An object file defining `guid`, linking `link` when given.
fn object(guid: u32, glob: Option<&str>) -> Vec<u8> {
    let definition = objd(guid);
    let glob = glob.map(link);
    let mut chunks: Vec<(&[u8; 4], u16, &[u8])> = vec![(b"OBJD", 128, &definition)];
    if let Some(glob) = &glob {
        chunks.push((b"GLOB", 128, glob));
    }
    iff(&chunks)
}

fn assert_same(spliced: &Catalog, built: &Catalog) {
    assert_eq!(spliced.global, built.global);
    assert_eq!(spliced.objects, built.objects);
    assert_eq!(spliced.by_guid, built.by_guid);
    assert_eq!(spliced.semi_globals, built.semi_globals);
    assert_eq!(spliced.diagnostics, built.diagnostics);
}

/// Splices `characters` into the catalog of `index`, checks it against the
/// whole build, and gives the index with them, its catalog and whether it
/// was spliced.
fn splice(base: &Index, characters: &BTreeMap<String, Vec<u8>>) -> (Index, Catalog, bool) {
    let pool = ArchivePool::new();
    let (base_catalog, splice) = Catalog::build_with_splice_base(base, &pool).unwrap();
    assert_same(
        &base_catalog,
        &Catalog::build_with_pool(base, &pool).unwrap(),
    );
    let start = base
        .resources
        .iter()
        .position(|r| r.mount >= base.characters_mount())
        .unwrap_or(base.resources.len());
    let mut index = base.clone();
    index.add_character_files(characters).unwrap();
    let inserted = start..start + index.resources.len() - base.resources.len();
    let (catalog, spliced) = base_catalog
        .splice(&splice, &index, &pool, inserted)
        .unwrap();
    assert_same(&catalog, &Catalog::build_with_pool(&index, &pool).unwrap());
    (index, catalog, spliced)
}

fn characters(files: &[(&str, Vec<u8>)]) -> BTreeMap<String, Vec<u8>> {
    files
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.clone()))
        .collect()
}

/// A base game with a person linking `PersonGlobals`, a chair, and two
/// downloads: a lamp whose link `GameData/Global` lacks and a sofa that
/// replaces the chair.
fn game(name: &str) -> (Tree, Index) {
    let tree = Tree::new(name);
    base(&tree, &[("PersonGlobals.iff", &iff(&[]))]);
    tree.file(
        "GameData/Objects/People.iff",
        &object(1, Some("PersonGlobals")),
    )
    .file("GameData/Objects/Chair.iff", &object(2, None))
    .file("Downloads/Lamp.iff", &object(3, Some("LampGlobals")))
    .file("Downloads/Sofa.iff", &object(2, None));
    let index = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    (tree, index)
}

#[test]
fn spliced_characters_register_as_the_whole_build_registers_them() {
    // 1.91 registers a neighborhood's people in its one object scan
    // (0x43c609), after the user objects and before Downloads, through
    // the object cache (0x43b89c → 0x43e44b → 0x411b1b). A person links
    // the held PersonGlobals; one replaces the first's GUID; one shares the
    // key of an object file the cache holds, so it adds nothing.
    let (_tree, base) = game("splice");
    let files = characters(&[
        ("User00001.iff", object(0x10, Some("PersonGlobals"))),
        ("User00002.iff", object(1, None)),
        ("chair.iff", object(0x11, None)),
        ("Notes.txt", b"not an object".to_vec()),
    ]);
    let (index, catalog, spliced) = splice(&base, &files);
    assert!(spliced, "{:?}", catalog.diagnostics);
    let people = index.named("User00001.iff").next().unwrap().0;
    let globals = index.named("PersonGlobals.iff").next().unwrap().0;
    assert_eq!(catalog.semi_globals.get(&people), Some(&Some(globals)));
    assert!(catalog.object(0x11).is_none());
    assert_eq!(
        index.resources[catalog.object(1).unwrap().resource].name(),
        "User00002.iff"
    );
    assert!(
        catalog
            .diagnostics
            .iter()
            .any(|d| d.contains("already holds") && d.contains("chair.iff")),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn no_characters_splice_to_the_base_catalog() {
    let (_tree, base) = game("splice-none");
    let (_, _, spliced) = splice(&base, &BTreeMap::new());
    assert!(spliced);
}

#[test]
fn characters_a_later_file_could_see_build_the_whole_index() {
    // Each of these changes what a download registers, so the splice
    // builds the whole index: the download Lamp.iff asks the cache for the
    // key a character file now holds; Lamp.iff's link, searched further
    // for, finds a character file of its name; a character definition
    // shares the GUID the sofa replaces.
    for (name, files) in [
        ("splice-key", [("Lamp.iff", object(0x20, None))]),
        ("splice-search", [("LampGlobals.iff", object(0x21, None))]),
        ("splice-guid", [("User00001.iff", object(2, None))]),
    ] {
        let (_tree, base) = game(name);
        let (_, _, spliced) = splice(&base, &characters(&files));
        assert!(!spliced, "{name}");
    }
}

#[test]
fn a_semi_global_a_character_holds_first_is_the_one_a_download_opens() {
    // A pet linking a semi-global no earlier file has linked holds it under
    // the link's key (0x43bc68). The download asking for that key then
    // finds it held: the file it would have opened, and held, itself.
    let tree = Tree::new("splice-link-key");
    base(&tree, &[("PetGlobals.iff", &iff(&[]))]);
    tree.file("Downloads/Cat.iff", &object(5, Some("PetGlobals")));
    let base = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let files = characters(&[("User00001.iff", object(0x10, Some("PetGlobals")))]);
    let (index, catalog, spliced) = splice(&base, &files);
    assert!(spliced);
    let globals = index.named("PetGlobals.iff").next().unwrap().0;
    let cat = index.named("Cat.iff").next().unwrap().0;
    assert_eq!(catalog.semi_globals.get(&cat), Some(&Some(globals)));
}

#[test]
fn a_link_key_a_character_holds_for_another_file_builds_the_whole_index() {
    // The cache keeps 31 bytes of a key (0x411b1b), so two links whose
    // names share them ask for one entry: held by the character's link,
    // it gives the download the character's semi-global, not its own.
    let shared = "SemiGlobalsSharingThirtyOneByte";
    assert_eq!(shared.len(), 31);
    let (a, b) = (format!("{shared}A"), format!("{shared}B"));
    let tree = Tree::new("splice-link-long-key");
    base(
        &tree,
        &[
            (&format!("{a}.iff"), &iff(&[])),
            (&format!("{b}.iff"), &iff(&[])),
        ],
    );
    tree.file("Downloads/Cat.iff", &object(5, Some(&b)));
    let base = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let files = characters(&[("User00001.iff", object(0x10, Some(&a)))]);
    let (index, catalog, spliced) = splice(&base, &files);
    assert!(!spliced);
    let globals = index.named(&format!("{a}.iff")).next().unwrap().0;
    let cat = index.named("Cat.iff").next().unwrap().0;
    assert_eq!(catalog.semi_globals.get(&cat), Some(&Some(globals)));
}

#[test]
fn a_sibling_on_either_side_builds_the_whole_index() {
    // `<name>.iff.iff` opens `<name>.iff` in its folder (0x412196 →
    // 0x46aff9), which can lie across the inserted files: a character
    // file opening one, or a base file that does, builds the whole index.
    let (_tree, base_index) = game("splice-sibling-inserted");
    let files = characters(&[
        ("Desk.iff.iff", object(0x30, None)),
        ("Desk.iff", object(0x31, None)),
    ]);
    let (_, catalog, spliced) = splice(&base_index, &files);
    assert!(!spliced);
    assert_eq!(catalog.objects.iter().filter(|o| o.guid == 0x31).count(), 2);

    let tree = Tree::new("splice-sibling-base");
    base(&tree, &[]);
    tree.file("Downloads/Desk.iff.iff", &object(0x32, None))
        .file("Downloads/Desk.iff", &object(0x33, None));
    let base_index = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let files = characters(&[("User00001.iff", object(0x10, None))]);
    let (_, _, spliced) = splice(&base_index, &files);
    assert!(!spliced);
}

#[test]
fn another_catalog_builds_the_whole_index() {
    // A catalog other than the one `build_with_splice_base` gave with the
    // base, however alike in size, is not spliced into.
    let (_tree, base_index) = game("splice-other-catalog");
    let pool = ArchivePool::new();
    let (mut other, splice_base) = Catalog::build_with_splice_base(&base_index, &pool).unwrap();
    other.objects[0].guid ^= 0x8000_0000;
    let (catalog, spliced) = other
        .splice(
            &splice_base,
            &base_index,
            &pool,
            splice_base_start(&base_index),
        )
        .unwrap();
    assert!(!spliced);
    assert_same(
        &catalog,
        &Catalog::build_with_pool(&base_index, &pool).unwrap(),
    );
}

/// An empty insertion where `base` puts the `Characters` files.
fn splice_base_start(base: &Index) -> std::ops::Range<usize> {
    let start = base
        .resources
        .iter()
        .position(|r| r.mount >= base.characters_mount())
        .unwrap_or(base.resources.len());
    start..start
}

/// Needs the game: set `SIMS_INSTALL` to the install folder. Each
/// template neighborhood's characters splice into the Complete Collection's
/// 5,282 objects as the whole build registers them, without building it.
#[test]
#[expect(clippy::disallowed_methods, reason = "sort paths before using them")]
fn the_installed_neighborhoods_splice() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to splice the install's neighborhoods");
        return;
    };
    let install = Install::detect(std::path::Path::new(&root)).unwrap();
    let base = crate::common::installed_index(&install);
    let mut neighborhoods: Vec<_> = std::fs::read_dir(&install.root)
        .unwrap()
        .map(|entry| entry.unwrap().path().join("Characters"))
        .filter(|characters| characters.is_dir())
        .collect();
    neighborhoods.sort();
    assert!(!neighborhoods.is_empty());
    for directory in &neighborhoods {
        let mut files = BTreeMap::new();
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                files.insert(name, std::fs::read(&path).unwrap());
            }
        }
        let (_, catalog, spliced) = splice(&base, &files);
        assert!(spliced, "{}", directory.display());
        assert!(catalog.objects.len() >= 5282, "{}", directory.display());
    }
    let catalog = Catalog::build(&base).unwrap();
    assert_eq!(catalog.objects.len(), 5282);
}
