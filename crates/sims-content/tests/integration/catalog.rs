use crate::common::{Tree, far, iff, objd};
use sims_content::{Catalog, Index, Install};

fn catalog(tree: &Tree) -> (Index, Catalog) {
    let index = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    (index, catalog)
}

fn name(index: &Index, resource: usize) -> String {
    index.resources[resource].name()
}

/// A base game whose Global.far holds Global.iff and the given semi-globals.
fn base(tree: &Tree, semi_globals: &[(&str, &[u8])]) {
    let global = iff(&[]);
    let mut members = vec![("Global.iff", &global[..])];
    members.extend_from_slice(semi_globals);
    tree.file("GameData/Behavior.iff", b"")
        .file("GameData/Global/Global.far", &far(&members))
        .dir("GameData/Objects");
}

#[test]
fn registers_definitions_in_load_order_and_later_guids_win() {
    let tree = Tree::new("register");
    base(&tree, &[]);
    let mut tile = objd(0x2222);
    tile[20..22].copy_from_slice(&7u16.to_le_bytes()); // multi-tile group 7
    let chair = iff(&[(b"OBJD", 128, &objd(0x1111)), (b"OBJD", 129, &tile)]);
    let replacement = iff(&[(b"OBJD", 300, &objd(0x1111))]);
    tree.file(
        "GameData/Objects/Objects.far",
        &far(&[("Chair.iff", &chair)]),
    )
    .file("Downloads/Better.iff", &replacement);
    let (index, catalog) = catalog(&tree);
    assert_eq!(name(&index, catalog.global), "Global.iff");
    let registered: Vec<_> = catalog
        .objects
        .iter()
        .map(|o| (o.guid, name(&index, o.resource), o.chunk))
        .collect();
    assert_eq!(
        registered,
        [
            (0x1111, "Chair.iff".into(), 128),
            (0x2222, "Chair.iff".into(), 129),
            (0x1111, "Better.iff".into(), 300),
        ]
    );
    assert_eq!(catalog.object(0x1111).unwrap().chunk, 300);
    assert_eq!(catalog.object(0x2222).unwrap().chunk, 129);
    assert_eq!(catalog.object(0x2222).unwrap().master, 7);
    assert_eq!(catalog.object(0x1111).unwrap().master, 0);
    assert!(catalog.object(0x3333).is_none());
    assert_eq!(catalog.diagnostics.len(), 1);
    assert!(
        catalog.diagnostics[0].contains("0x00001111"),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn resolves_semi_global_links_by_file_name() {
    let tree = Tree::new("links");
    let sofa_globals = iff(&[]);
    base(&tree, &[("SofaGlobals.iff", &sofa_globals)]);
    let sofa = iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bsofaglobals")]);
    let rocker = iff(&[(b"OBJD", 128, &objd(2)), (b"GLOB", 128, b"\0")]);
    let lamp = iff(&[(b"OBJD", 128, &objd(3)), (b"GLOB", 128, b"\x0bLampGlobals")]);
    tree.file("Downloads/Sofa.iff", &sofa)
        .file("Downloads/Rocker.iff", &rocker)
        .file("Downloads/Lamp.iff", &lamp);
    let (index, catalog) = catalog(&tree);
    let link = |file: &str| {
        let (resource, _) = index.named(file).next().unwrap();
        catalog.semi_globals.get(&resource).copied()
    };
    let target = link("Sofa.iff").unwrap().unwrap();
    assert_eq!(name(&index, target), "SofaGlobals.iff");
    assert_eq!(link("Rocker.iff"), Some(None));
    assert_eq!(link("Lamp.iff"), None);
    assert_eq!(catalog.diagnostics.len(), 1);
    assert!(catalog.diagnostics[0].contains("LampGlobals.iff not found"));
}

#[test]
fn a_semi_global_is_read_from_the_global_folder_before_any_other() {
    // 0x43bbe4..0x43bc68: the link names a file of GameData/Global only,
    // when the object cache holds no file of that name (files that
    // register no definition are not held).
    let tree = Tree::new("links-global-first");
    let sofa_globals = iff(&[]);
    base(&tree, &[("SofaGlobals.iff", &sofa_globals)]);
    let shadow = iff(&[]);
    let sofa = iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bSofaGlobals")]);
    tree.file("Downloads/Sofa.iff", &sofa)
        .file("Downloads/SofaGlobals.iff", &shadow)
        .file("GameData/Objects/SofaGlobals.iff", &shadow);
    let (index, catalog) = catalog(&tree);
    let (sofa, _) = index.named("Sofa.iff").next().unwrap();
    let target = catalog.semi_globals[&sofa].unwrap();
    assert_eq!(
        index.resources[target].canonical_location(&tree.0),
        "gamedata/global/global.far/sofaglobals.iff"
    );
    assert_eq!(index.named("SofaGlobals.iff").count(), 3);
}

#[test]
fn a_semi_global_inside_an_archive_directory_is_found_by_file_name() {
    let tree = Tree::new("links-subdirectory");
    let sofa_globals = iff(&[]);
    base(&tree, &[("sub\\SofaGlobals.iff", &sofa_globals)]);
    let sofa = iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bSofaGlobals")]);
    tree.file("Downloads/Sofa.iff", &sofa);
    let (index, catalog) = catalog(&tree);
    let (sofa, _) = index.named("Sofa.iff").next().unwrap();
    let target = catalog.semi_globals[&sofa].unwrap();
    // The full name is kept for reporting.
    assert_eq!(name(&index, target), "sub\\SofaGlobals.iff");
    assert_eq!(index.resources[target].file_name(), "SofaGlobals.iff");
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}

#[test]
fn a_qualified_semi_global_link_matches_the_whole_member_name() {
    let tree = Tree::new("links-qualified");
    let globals = iff(&[]);
    base(
        &tree,
        &[
            ("a\\SofaGlobals.iff", &globals),
            ("sub\\SofaGlobals.iff", &globals),
        ],
    );
    let sofa = iff(&[
        (b"OBJD", 128, &objd(1)),
        (b"GLOB", 128, b"\x0fsub\\SofaGlobals"),
    ]);
    tree.file("Downloads/Sofa.iff", &sofa);
    let (index, catalog) = catalog(&tree);
    let (sofa, _) = index.named("Sofa.iff").next().unwrap();
    let target = catalog.semi_globals[&sofa].unwrap();
    assert_eq!(name(&index, target), "sub\\SofaGlobals.iff");
    assert_eq!(index.named("SofaGlobals.iff").count(), 2);
}

#[test]
fn bad_files_and_definitions_become_diagnostics() {
    let tree = Tree::new("bad");
    base(&tree, &[]);
    let mut short = objd(5);
    short.truncate(40);
    tree.file("Downloads/Broken.iff", b"IFF FILE 2.5: truncated")
        .file(
            "Downloads/Short.iff",
            &iff(&[(b"OBJD", 128, &short), (b"OBJD", 129, &objd(6))]),
        );
    let (_, catalog) = catalog(&tree);
    let guids: Vec<_> = catalog.objects.iter().map(|o| o.guid).collect();
    assert_eq!(guids, [6]);
    assert_eq!(catalog.diagnostics.len(), 2, "{:?}", catalog.diagnostics);
    assert!(catalog.diagnostics[0].contains("Broken.iff"));
    assert!(catalog.diagnostics[1].contains("Short.iff OBJD #128"));
}

#[test]
fn the_global_file_is_required() {
    let tree = Tree::new("no-global");
    tree.file("GameData/Behavior.iff", b"")
        .dir("GameData/Objects")
        .file("GameData/Global/Other.iff", &iff(&[]));
    let index = Index::build(&Install::detect(&tree.0).unwrap()).unwrap();
    let error = Catalog::build(&index).unwrap_err().to_string();
    assert!(error.contains("Global.iff"), "{error}");
}

/// The registered `(GUID, file location)` pairs, in registration order.
fn registered(index: &Index, catalog: &Catalog) -> Vec<(u32, String)> {
    catalog
        .objects
        .iter()
        .map(|o| (o.guid, index.resources[o.resource].location(&index.root)))
        .collect()
}

#[test]
fn a_second_file_of_a_name_the_object_cache_holds_adds_nothing() {
    // 0x43b89c asks the cache (0x43e44b) for the file's name alone,
    // lowercased: a name it holds gives the file held, in any directory,
    // whose definitions are registered already.
    let tree = Tree::new("cache-same-name");
    base(&tree, &[]);
    tree.file(
        "GameData/Objects/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(1))]),
    )
    .file(
        "Downloads/Mine/CHAIR.iff",
        &iff(&[(b"OBJD", 128, &objd(2))]),
    )
    .file("Downloads/Mine/Sofa.iff", &iff(&[(b"OBJD", 128, &objd(3))]))
    .file(
        "Downloads/Other/sofa.IFF",
        &iff(&[(b"OBJD", 129, &objd(4))]),
    );
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [
            (1, "GameData/Objects/Chair.iff".into()),
            (3, "Downloads/Mine/Sofa.iff".into()),
        ]
    );
    assert_eq!(catalog.diagnostics.len(), 2, "{:?}", catalog.diagnostics);
    assert!(
        catalog.diagnostics[0].contains("Downloads/Mine/CHAIR.iff")
            && catalog.diagnostics[0].contains("already holds GameData/Objects/Chair.iff"),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn names_sharing_their_first_31_bytes_share_one_cache_entry() {
    // 0x411b1b keys the cache by a 32-byte string: 0x46f748 keeps 31 bytes.
    let tree = Tree::new("cache-truncated");
    base(&tree, &[]);
    let shared = "a".repeat(31);
    let thirty = "b".repeat(30);
    tree.file(
        &format!("GameData/Objects/{shared}Long.iff"),
        &iff(&[(b"OBJD", 128, &objd(1))]),
    )
    .file(
        &format!("Downloads/{}Other.iff", shared.to_ascii_uppercase()),
        &iff(&[(b"OBJD", 128, &objd(2))]),
    )
    // Names that differ within their first 31 bytes are two entries.
    .file(
        &format!("GameData/Objects/{thirty}xTail.iff"),
        &iff(&[(b"OBJD", 128, &objd(3))]),
    )
    .file(
        &format!("Downloads/{thirty}yTail.iff"),
        &iff(&[(b"OBJD", 128, &objd(4))]),
    )
    // The cache is asked before the name's extension is tested (0x411bbf).
    .file(
        &format!("Downloads/Z/{shared}.v2.iff"),
        &iff(&[(b"OBJD", 128, &objd(5))]),
    );
    let (_, catalog) = catalog(&tree);
    let guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    assert_eq!(guids, [1, 3, 4]);
    assert_eq!(catalog.diagnostics.len(), 2, "{:?}", catalog.diagnostics);
    assert!(
        catalog
            .diagnostics
            .iter()
            .all(|d| d.contains("the object cache already holds")),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn a_file_that_registers_nothing_is_not_held() {
    // 0x43ba46 lets the file go; a file that registered no definition is
    // destroyed, and a later file of its name is opened as itself.
    let tree = Tree::new("cache-let-go");
    base(&tree, &[]);
    tree.file("GameData/Objects/Chair.iff", &iff(&[]))
        .file("Downloads/Chair.iff", &iff(&[(b"OBJD", 128, &objd(2))]));
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [(2, "Downloads/Chair.iff".into())]
    );
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}

#[test]
fn a_definition_with_word_16_set_is_not_registered() {
    // 0x43baba..0x43badb: with the catalog's flag +0x1240 set (0x43a9fc,
    // 0x413f86 → 0x43ae81), a definition whose word 16 (+0x20) is not 0
    // is passed over. It replaces no GUID, and a file holding only such
    // definitions registers nothing, so it is let go (0x43ba46) and its
    // semi-global link is never looked up.
    let tree = Tree::new("word-16");
    base(&tree, &[]);
    let passed_over = |guid: u32| {
        let mut bytes = objd(guid);
        bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
        bytes
    };
    // Only the high byte set counts too.
    let mut high = objd(0x4444);
    high[0x21] = 0x80;
    let first = iff(&[
        (b"OBJD", 128, &objd(0x1111)),
        (b"OBJD", 129, &passed_over(0x2222)),
        (b"OBJD", 130, &high),
    ]);
    tree.file("GameData/Objects/Chair.iff", &first)
        .file(
            "GameData/Objects/Lamp.iff",
            &iff(&[
                (b"OBJD", 128, &passed_over(0x1111)),
                (b"GLOB", 128, b"\x0bLampGlobals"),
            ]),
        )
        .file(
            "GameData/Objects/Shade.iff",
            &iff(&[(b"OBJD", 128, &passed_over(0x5555)), (b"GLOB", 128, b"\0")]),
        )
        .file("Downloads/Lamp.iff", &iff(&[(b"OBJD", 128, &objd(0x3333))]));
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [
            (0x1111, "GameData/Objects/Chair.iff".into()),
            (0x3333, "Downloads/Lamp.iff".into()),
        ]
    );
    assert!(catalog.object(0x2222).is_none());
    assert!(catalog.object(0x4444).is_none());
    assert_eq!(catalog.object(0x1111).unwrap().chunk, 128);
    // 0x43badb jumps past the link lookup (0x43bb61..0x43bb71): a file
    // that registers nothing links nothing, not even a missing file.
    assert!(
        catalog.semi_globals.is_empty(),
        "{:?}",
        catalog.semi_globals
    );
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}

#[test]
fn a_name_with_a_second_extension_is_not_opened() {
    // 0x43b89c asks for `chair.v2`, whose extension the IFF format refuses
    // (0x46aff9), so the cache opens nothing.
    let tree = Tree::new("cache-dotted");
    base(&tree, &[]);
    tree.file("Downloads/Chair.v2.iff", &iff(&[(b"OBJD", 128, &objd(1))]))
        .file("Downloads/.iff", &iff(&[(b"OBJD", 128, &objd(2))]))
        .file("Downloads/Chair.iff", &iff(&[(b"OBJD", 128, &objd(3))]));
    let (_, catalog) = catalog(&tree);
    let guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    assert_eq!(guids, [3]);
    assert_eq!(catalog.diagnostics.len(), 2, "{:?}", catalog.diagnostics);
    assert!(
        catalog
            .diagnostics
            .iter()
            .all(|d| d.contains("cannot open a file of this name")),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn a_semi_global_link_and_an_object_file_share_the_cache() {
    // The link asks the cache for its name (0x43bc68): an object file held
    // under that name is the link, and a semi-global held under a name
    // keeps a later object file of that name from opening.
    let tree = Tree::new("cache-semi-global");
    let globals = iff(&[]);
    base(
        &tree,
        &[("SofaGlobals.iff", &globals), ("LampGlobals.iff", &globals)],
    );
    let held = iff(&[(b"OBJD", 128, &objd(9))]);
    tree.file("GameData/Objects/SofaGlobals.iff", &held)
        .file(
            "Downloads/A/Lamp.iff",
            &iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bLampGlobals")]),
        )
        .file(
            "Downloads/B/Sofa.iff",
            &iff(&[(b"OBJD", 128, &objd(2)), (b"GLOB", 128, b"\x0bSofaGlobals")]),
        )
        .file("Downloads/C/LAMPGLOBALS.iff", &held)
        .file("Downloads/C/Global.iff", &held);
    let (index, catalog) = catalog(&tree);
    let link = |file: &str| {
        let (resource, _) = index.named(file).next().unwrap();
        index.resources[catalog.semi_globals[&resource].unwrap()].location(&index.root)
    };
    assert_eq!(link("Sofa.iff"), "GameData/Objects/SofaGlobals.iff");
    assert_eq!(
        link("Lamp.iff"),
        "GameData/Global/Global.far/LampGlobals.iff"
    );
    // The held semi-global and `Global` (held from startup, 0x43b59f)
    // keep the download files of their names from registering.
    let mut guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    guids.sort_unstable();
    assert_eq!(guids, [1, 2, 9]);
}

#[test]
fn a_semi_global_link_with_an_extension_opens_only_an_iff() {
    // 0x46aff9 adds `.iff` to a name without an extension, takes one that
    // has `.iff` and refuses any other.
    let tree = Tree::new("cache-link-extension");
    let globals = iff(&[]);
    base(&tree, &[("SofaGlobals.iff", &globals)]);
    tree.file(
        "Downloads/Sofa.iff",
        &iff(&[
            (b"OBJD", 128, &objd(1)),
            (b"GLOB", 128, b"\x0fSofaGlobals.IFF"),
        ]),
    )
    .file(
        "Downloads/Lamp.iff",
        &iff(&[
            (b"OBJD", 128, &objd(2)),
            (b"GLOB", 128, b"\x0fSofaGlobals.bak"),
        ]),
    );
    let (index, catalog) = catalog(&tree);
    let (sofa, _) = index.named("Sofa.iff").next().unwrap();
    let target = catalog.semi_globals[&sofa].unwrap();
    assert_eq!(name(&index, target), "SofaGlobals.iff");
    let (lamp, _) = index.named("Lamp.iff").next().unwrap();
    assert_eq!(catalog.semi_globals.get(&lamp), None);
    assert!(
        catalog.diagnostics[0].contains("semi-global SofaGlobals.bak not found"),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn the_cache_is_asked_before_a_file_is_read() {
    // 0x43e44b answers a held name, and 0x46aff9 refuses a second
    // extension, before anything is read: neither file's bytes matter.
    let tree = Tree::new("cache-before-read");
    base(&tree, &[]);
    tree.file(
        "GameData/Objects/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(1))]),
    )
    .file("Downloads/CHAIR.iff", b"not an IFF file")
    .file("Downloads/Chair.v2.iff", b"not an IFF file");
    let (_, catalog) = catalog(&tree);
    let guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    assert_eq!(guids, [1]);
    assert_eq!(catalog.diagnostics.len(), 2, "{:?}", catalog.diagnostics);
    assert!(
        catalog.diagnostics[0].contains("Downloads/CHAIR.iff: the object cache already holds"),
        "{:?}",
        catalog.diagnostics
    );
    assert!(
        catalog.diagnostics[1].contains("Downloads/Chair.v2.iff: the object cache cannot open"),
        "{:?}",
        catalog.diagnostics
    );
}

#[test]
fn the_cache_keys_names_in_their_windows_1252_bytes() {
    // The original holds names in the system's code page, one byte per
    // `é`: names sharing their first 31 such bytes share an entry, and
    // names that differ within them do not, whatever their UTF-8 length.
    let tree = Tree::new("cache-code-page");
    base(&tree, &[]);
    let twenty = "\u{e9}".repeat(20);
    let long = "\u{e9}".repeat(31);
    for (file, guid) in [
        (format!("GameData/Objects/{twenty}a.iff"), 1),
        (format!("Downloads/{twenty}b.iff"), 2),
        (format!("GameData/Objects/{long}x.iff"), 3),
        (format!("Downloads/{long}y.iff"), 4),
    ] {
        tree.file(&file, &iff(&[(b"OBJD", 128, &objd(guid))]));
    }
    let (_, catalog) = catalog(&tree);
    let mut guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    guids.sort_unstable();
    assert_eq!(guids, [1, 2, 3]);
}

#[test]
fn a_semi_global_link_opens_the_file_its_path_names() {
    // 0x43bc68 opens `GameData/Global/<name>`: a name with a folder opens
    // that folder's file, and a bare name the folder's own file, before
    // one a subfolder holds.
    let tree = Tree::new("cache-semi-global-path");
    let globals = iff(&[]);
    base(&tree, &[("LampGlobals.iff", &globals)]);
    tree.file(
        "GameData/Global/A/Pack.far",
        &far(&[("LampGlobals.iff", &globals)]),
    )
    .file("GameData/Global/Sub/SofaGlobals.iff", &globals)
    .file(
        "Downloads/Lamp.iff",
        &iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bLampGlobals")]),
    )
    .file(
        "Downloads/Sofa.iff",
        &iff(&[
            (b"OBJD", 128, &objd(2)),
            (b"GLOB", 128, b"\x0fSub\\SofaGlobals"),
        ]),
    );
    let (index, catalog) = catalog(&tree);
    let link = |file: &str| {
        let (resource, _) = index.named(file).next().unwrap();
        index.resources[catalog.semi_globals[&resource].unwrap()].location(&index.root)
    };
    assert_eq!(
        link("Lamp.iff"),
        "GameData/Global/Global.far/LampGlobals.iff"
    );
    assert_eq!(link("Sofa.iff"), "GameData/Global/Sub/SofaGlobals.iff");
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}

#[test]
fn a_semi_global_the_original_would_not_open_is_not_held() {
    // The cache holds only what 0x43bc68 opens: `GameData/Global/<name>`,
    // read. A link found only by the port's wider search, or to a file
    // that does not read, holds nothing, so later object files of those
    // names register.
    let tree = Tree::new("cache-semi-global-not-held");
    base(&tree, &[("SofaGlobals.iff", b"not an IFF file")]);
    tree.file(
        "Downloads/A/Lamp.iff",
        &iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bLampGlobals")]),
    )
    .file(
        "Downloads/A/Sofa.iff",
        &iff(&[(b"OBJD", 128, &objd(2)), (b"GLOB", 128, b"\x0bSofaGlobals")]),
    )
    .file("Downloads/B/LampGlobals.iff", &iff(&[]))
    .file(
        "Downloads/C/LAMPGLOBALS.iff",
        &iff(&[(b"OBJD", 128, &objd(3))]),
    )
    .file(
        "Downloads/C/SOFAGLOBALS.iff",
        &iff(&[(b"OBJD", 128, &objd(4))]),
    );
    let (index, catalog) = catalog(&tree);
    let link = |file: &str| {
        let (resource, _) = index.named(file).next().unwrap();
        index.resources[catalog.semi_globals[&resource].unwrap()].location(&index.root)
    };
    assert_eq!(link("Lamp.iff"), "Downloads/B/LampGlobals.iff");
    assert_eq!(
        link("Sofa.iff"),
        "GameData/Global/Global.far/SofaGlobals.iff"
    );
    let mut guids: Vec<u32> = catalog.objects.iter().map(|o| o.guid).collect();
    guids.sort_unstable();
    assert_eq!(guids, [1, 2, 3, 4]);
}

/// Needs the game: set `SIMS_INSTALL` to the install folder. No two of its
/// object or semi-global files share an object cache key, and no name has
/// a second extension, alone or with any template neighborhood's
/// characters mounted, so the cache changes nothing it registers.
#[test]
#[expect(clippy::disallowed_methods, reason = "sort paths before using them")]
fn the_installed_files_each_open_as_themselves() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to check the install's object cache keys");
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
    let mut indexes = vec![base.clone()];
    for characters in &neighborhoods {
        let mut index = base.clone();
        index.add_characters(characters).unwrap();
        indexes.push(index);
    }
    for index in &indexes {
        let catalog = Catalog::build(index).unwrap();
        assert!(!catalog.objects.is_empty());
        let refused: Vec<_> = catalog
            .diagnostics
            .iter()
            .filter(|d| d.contains("object cache"))
            .collect();
        assert!(refused.is_empty(), "{refused:?}");
    }
}

#[test]
fn a_name_ending_in_iff_twice_opens_its_sibling() {
    // 0x412196 strips only the last `.iff`, so the cache is asked for
    // `chair.iff`, and 0x46aff9 opens `Downloads/Chair.iff` as it is: the
    // file's own definitions are never read, its sibling's are registered
    // again under a second cache entry. Without a sibling nothing opens.
    let tree = Tree::new("cache-iff-iff");
    base(&tree, &[]);
    tree.file("Downloads/Chair.iff.iff", &iff(&[(b"OBJD", 128, &objd(9))]))
        .file("Downloads/Chair.iff", &iff(&[(b"OBJD", 128, &objd(3))]))
        .file("Downloads/Lamp.iff.iff", &iff(&[(b"OBJD", 128, &objd(5))]));
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [
            (3, "Downloads/Chair.iff".into()),
            (3, "Downloads/Chair.iff".into()),
        ]
    );
    assert!(catalog.object(9).is_none());
    assert!(catalog.object(5).is_none());
    let refused: Vec<_> = catalog
        .diagnostics
        .iter()
        .filter(|d| d.contains("cannot open a file of this name"))
        .collect();
    assert_eq!(refused.len(), 1, "{:?}", catalog.diagnostics);
    assert!(refused[0].contains("Lamp.iff.iff"), "{refused:?}");
}

#[test]
fn a_long_name_and_its_iff_iff_alias_register_once() {
    // The key keeps 31 bytes (0x41211a), so `<31>.iff` and `<31>.iff.iff`
    // key alike; the alias opens the same file, whose definitions the
    // entry's (file, ID) test (0x43b9d6..0x43ba0b) has already taken.
    let tree = Tree::new("cache-iff-iff-long");
    base(&tree, &[]);
    let stem = "a".repeat(31);
    tree.file(
        &format!("Downloads/{stem}.iff"),
        &iff(&[(b"OBJD", 128, &objd(4))]),
    )
    .file(
        &format!("Downloads/{stem}.iff.iff"),
        &iff(&[(b"OBJD", 128, &objd(6))]),
    );
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [(4, format!("Downloads/{stem}.iff"))]
    );
    assert!(catalog.object(6).is_none());
}

#[test]
fn definitions_in_the_global_folder_are_not_registered() {
    // The object scan (0x43c609) never visits GameData/Global: a global or
    // semi-global file's definitions stand for no object, though a link
    // still finds the file.
    let tree = Tree::new("cache-global-folder");
    let globals = iff(&[(b"OBJD", 128, &objd(7))]);
    base(&tree, &[("SofaGlobals.iff", &globals)]);
    tree.file(
        "GameData/Global/Loose.iff",
        &iff(&[(b"OBJD", 128, &objd(8))]),
    )
    .file(
        "Downloads/Sofa.iff",
        &iff(&[(b"OBJD", 128, &objd(1)), (b"GLOB", 128, b"\x0bsofaglobals")]),
    );
    let (index, catalog) = catalog(&tree);
    assert_eq!(
        registered(&index, &catalog),
        [(1, "Downloads/Sofa.iff".into())]
    );
    let (sofa, _) = index.named("Sofa.iff").next().unwrap();
    let target = catalog.semi_globals[&sofa].unwrap();
    assert_eq!(name(&index, target), "SofaGlobals.iff");
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}

#[test]
fn a_three_byte_file_name_registers_nothing() {
    // The object folders' `.iff` test (0x43a4df) looks for `.iff` from
    // `len - 4` and takes the name when the find returns that place
    // (0x46fa19 compares A–Z ignoring case). For a 3-byte name that place
    // is -1, which is also what the find returns when it finds nothing, so
    // the name is passed on to 0x43b89c. That asks for the extension after
    // the name's last `.` (0x412196 → 0x41200b, dot included) and goes on
    // only when it is `.iff` (0x43b937..0x43b945, through 0x46f874), which
    // no 3-byte name holds: such a file registers nothing and asks the
    // cache for nothing, as the port's `len >= 4` test gives.
    let tree = Tree::new("cache-three-bytes");
    base(&tree, &[]);
    let definition = iff(&[(b"OBJD", 128, &objd(3))]);
    tree.file("GameData/Objects/abc", &definition)
        .file("Downloads/iff", &iff(&[(b"OBJD", 128, &objd(4))]))
        .file("Downloads/a.i", &iff(&[(b"OBJD", 128, &objd(5))]))
        .file("Downloads/abc.iff", &iff(&[(b"OBJD", 128, &objd(6))]));
    let (index, catalog) = catalog(&tree);
    assert!(index.named("abc").next().is_some(), "the index holds it");
    assert_eq!(
        registered(&index, &catalog),
        [(6, "Downloads/abc.iff".into())]
    );
    assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
}
