//! Old Town and imported homes, and opening and importing a neighborhood.

use super::*;

#[test]
fn an_old_town_home_loads_through_its_guid_table_and_steps() {
    // House 69 of the first neighborhood was saved under its family's
    // exported GUIDs; its GUID table (0x43a6fb) names the imported types.
    // Track 2 recorded it for 1,000 updates (`house69-ud1-ticks-20261120`).
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House69.iff");
    let frames = Frames::parse(UD1_RECORDED_FRAMES).unwrap();
    let bits = UD1_FRAME_TREE_BITS.into_iter().collect();
    let mut lot = Lot::load_with_frame_tree_bits(
        &root,
        &house,
        &[2; 8],
        frames,
        CrtRng::from_state(1),
        &bits,
    )
    .unwrap();
    lot.replay_dialogs(&UD1_DIALOGS.map(|(status, bitmap_id)| Answer {
        status,
        bitmap_id,
        text: None,
    }))
    .unwrap();
    // The C runtime's stream as the original entered the lot: the dog file
    // was read before the load (`sims_vm::READ_BEFORE_THE_FIRST_LOAD`).
    assert_eq!(lot.world().crt_rng.state(), 2_984_970_331);
    let report = lot.load_report();
    assert!(report.stopped.is_none(), "{:?}", report.stopped);
    assert!(report.finished.is_some());
    assert_eq!(lot.world().hash_hex(), OLD_TOWN_69);
    assert_eq!(digest(&format_31_bytes(lot.world())), OLD_TOWN_69_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), OLD_TOWN_69_30);
    for _ in 0..1000 {
        lot.step().unwrap();
    }
    assert_eq!(lot.ticks(), 1000);
    assert_eq!(lot.world().hash_hex(), OLD_TOWN_69_1000);
    assert_eq!(digest(&format_31_bytes(lot.world())), OLD_TOWN_69_1000_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), OLD_TOWN_69_1000_30);
}

/// The frames track 2's UserData1 House 69 recording drew
/// (`house69-ud1-ticks-20261120/watch.jsonl`, the frame watch outside an
/// update).
const UD1_RECORDED_FRAMES: &str = "0,1,2,3,4,32,62,92,101,102,128+30";
/// The saved frames whose arena words had bit 15 set when the original
/// read them (0x4746e4), as track 2's recording shows them at entry:
/// frame 1 of objects 263, 264, 265 and 268. The bit is what the arena
/// held before, not what the house file stores
/// (`20261115-household-selection-works-out-again-who-visitor.md`).
const UD1_FRAME_TREE_BITS: [(u16, usize); 4] = [(263, 1), (264, 1), (265, 1), (268, 1)];
/// The recording's dialogs after the load, in order. Each closed with
/// result 2. While the fourth was open, the wait check published 17
/// (`WinBtn.bmp`, 0x46d9c4), the bitmap of the button that closed it,
/// which global 12 holds until the next update. While the others were
/// open, global 12 did not change in the recording, so they publish
/// nothing.
const UD1_DIALOGS: [(u8, Option<i16>); 6] = [
    (2, None),
    (2, None),
    (2, None),
    (2, Some(17)),
    (2, None),
    (2, None),
];
/// UserData1's House 69 at entry (format 32), a regression pin of our
/// run. It differs from track 2's recording only in object 2's last
/// result; see `20261120-ud1-house-69-matches-the-recording.md`.
const OLD_TOWN_69: &str = "172352ec8506772dc53c275a815a04bcda552163e24aa4b2b851c7a164d03429";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
const OLD_TOWN_69_31: &str = "cdf5e94eb507086c61bdd5e1d18d64327e5dbba897130a7de54ee87ef99c9945";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const OLD_TOWN_69_30: &str = "e34ca24ca0aef8aa000507db5bd03ee074e85845278853616c02e38c191eae7b";
/// The same after 1000 ticks, a regression pin, which differs from the
/// recording's update 1000 only in object 2's last result.
const OLD_TOWN_69_1000: &str = "b7c954177ae6ef7f39b84ed9be036d69bb463040400a72971c81bccc6e5d6df5";
/// The same state's hash under snapshot format 31.
const OLD_TOWN_69_1000_31: &str =
    "2b4741e731424e6c7ce34462cdaff5461f69e8f19a4f5ddec37eba09efeaaac6";
/// The same state's hash under snapshot format 30.
const OLD_TOWN_69_1000_30: &str =
    "21a7f3b2ade639b129c5008949647519d12432993ce3b30f13dd56fbd0e17a86";

/// UserData2 as the original left it after opening it for the first time,
/// in a fresh directory: the install's UserData2, with the `Characters`
/// and `Houses` folders and `Neighborhood.iff` from the folder
/// `SIMS_UD2_AFTER` names, and the emptied `Patch` folder. That folder is
/// track 2's second copy (`ud2-import-20261119/after-run2`), taken after
/// the import's last write and before the lot load, in the session it
/// recorded House 69 in (`house69-ud2-ticks-20261120`). It lacks the
/// neighborhood's other files (`LotZoning.iff` among them), which the open
/// does not change, so they come from the install.
/// The directory is per process, so runs at the same time do not collide.
fn imported_userdata2(root: &Path) -> Option<PathBuf> {
    let after = PathBuf::from(std::env::var_os("SIMS_UD2_AFTER")?);
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("userdata2-imported-{}", std::process::id()));
    if directory.exists() {
        std::fs::remove_dir_all(&directory).unwrap();
    }
    copy_directory(&root.join("UserData2"), &directory);
    for folder in ["Characters", "Houses", "Patch"] {
        std::fs::remove_dir_all(directory.join(folder)).unwrap();
    }
    copy_directory(&after.join("Characters"), &directory.join("Characters"));
    copy_directory(&after.join("Houses"), &directory.join("Houses"));
    std::fs::create_dir(directory.join("Patch")).unwrap();
    // The install's copy may be read-only, so it is removed, not overwritten.
    std::fs::remove_file(directory.join("Neighborhood.iff")).unwrap();
    std::fs::copy(
        after.join("Neighborhood.iff"),
        directory.join("Neighborhood.iff"),
    )
    .unwrap();
    Some(directory)
}

#[expect(clippy::disallowed_methods, reason = "sort paths before using them")]
fn copy_directory(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(from)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_directory(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn an_imported_home_loads_from_the_originals_files_and_steps() {
    // House 69 of the second neighborhood, after the original's first open
    // imported its Patch families and filled its pools (2000, 3000 to 3009,
    // 5000, 5500 and 6000). Every dialog answers 2, as in track 2's recordings.
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let Some(directory) = imported_userdata2(&root) else {
        eprintln!("SIMS_UD2_AFTER not set; skipping");
        return;
    };
    let house = directory.join("Houses/House69.iff");
    let mut crt = CrtRng::from_state(1);
    for _ in 0..FILE_BOOT_DRAWS {
        crt.next_u15();
    }
    let frames = Frames::parse(RECORDED_FRAMES).unwrap();
    let mut lot = Lot::load_with(&root, &house, &[2; 8], frames, crt).unwrap();
    // The recording's C runtime state at entry, after the load's own draws.
    assert_eq!(lot.world().crt_rng.state(), 3_739_951_803);
    let report = lot.load_report();
    assert!(report.stopped.is_none(), "{:?}", report.stopped);
    assert!(report.finished.is_some());
    // The original's open: 444 records, the Charmings (family 13) in
    // House 69 under the GUIDs its import drew, and the pools.
    let world = lot.world();
    assert_eq!(world.neighbors.slots.len(), 444);
    let family = |id: i32| world.families.iter().find(|f| f.id == id).unwrap();
    assert_eq!(
        (family(13).house, family(13).members.as_slice()),
        (69, [0xd396_4bf5, 0xd868_148e].as_slice())
    );
    let pools = [2000, 5000, 5500, 6000].map(|id| (family(id).house, family(id).members.len()));
    assert_eq!(pools, [(0, 30), (0, 12), (0, 18), (0, 30)]);
    let tours = (3000..3010).map(|id| family(id).members.len());
    assert_eq!(tours.collect::<Vec<_>>(), [3, 4, 4, 3, 4, 4, 3, 3, 2, 3]);
    assert_eq!(lot.world().hash_hex(), IMPORTED_69);
    assert_eq!(digest(&format_31_bytes(lot.world())), IMPORTED_69_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), IMPORTED_69_30);
    for _ in 0..1000 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), IMPORTED_69_1000);
    assert_eq!(digest(&format_31_bytes(lot.world())), IMPORTED_69_1000_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), IMPORTED_69_1000_30);
    std::fs::remove_dir_all(&directory).unwrap();
}

/// The families the open's five pools fill after `Patch`: the Townies
/// (2000), the ten tourist families (3000 to 3009), the celebrities
/// (5000), the fans (5500) and Magic Town (6000).
const POOLS: [u16; 14] = [
    2000, 3000, 3001, 3002, 3003, 3004, 3005, 3006, 3007, 3008, 3009, 5000, 5500, 6000,
];

/// The first person type file the pools made in the original's UserData2
/// (`User00030.iff`); its import made 2 to 29.
const FIRST_POOL_FILE: u32 = 30;

/// A `Characters/User%05d.iff` file's number.
fn user_file(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    name.strip_prefix("user")?
        .strip_suffix(".iff")?
        .parse()
        .ok()
}

/// The person type files in a folder, sorted by path.
#[expect(clippy::disallowed_methods, reason = "sort paths before using them")]
fn user_files(characters: &Path) -> Vec<(u32, PathBuf)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(characters)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| Some((user_file(&path)?, path)))
        .collect()
}

fn recorded_character(path: &Path) -> (Iff, u32) {
    let iff = Iff::parse(std::fs::read(path).unwrap()).unwrap();
    let objd = iff.data(iff.all(b"OBJD").next().unwrap());
    let guid = ObjectDefinition::parse(objd).unwrap().guid;
    (iff, guid)
}

/// Read only the pool outcomes the port needs from the capture. The
/// FAMI member GUIDs identify each file's pool; the files give its
/// template, clock word and profile. NBRS supplies the non-CRT editor
/// outcomes. The open creates its own families and neighbors.
fn recorded_pools(original: &sims_content::Neighborhood, files: &[(u32, PathBuf)]) -> PoolInput {
    let mut people = BTreeMap::<u16, Vec<PoolPerson>>::new();
    for (_, path) in files
        .iter()
        .filter(|(number, _)| *number >= FIRST_POOL_FILE)
    {
        let (character, guid) = recorded_character(path);
        let family = POOLS
            .into_iter()
            .find(|id| original.families[id].members.contains(&guid))
            .expect("every recorded pool file belongs to a pool");
        let record = original
            .neighbors
            .iter()
            .flatten()
            .find(|record| record.guid == guid)
            .unwrap();
        let words: &[usize] = match (family, record.person_data[58]) {
            (5000, _) => &[10, 11, 12, 15, 17, 18, 80, 81, 82],
            (3000..=3009, 9) => &[9, 10, 11, 12, 15, 17, 18, 56, 57],
            _ => &[],
        };
        people.entry(family).or_default().push(PoolPerson {
            character,
            editor_words: words
                .iter()
                .map(|&word| (word, record.person_data[word]))
                .collect(),
        });
    }
    PoolInput {
        people,
        loaded_skeletons: ["adult".to_owned(), "child".to_owned()].into(),
        transition: Some(LotTransition {
            reload: true,
            crt_draws: 64,
        }),
    }
}

#[test]
fn an_opened_neighborhood_matches_the_originals_import() {
    // Our open of the install's UserData2, from house 0 through Patch
    // and the five pools, against track 2's second run (SIMS_UD2_AFTER).
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let Some(after) = std::env::var_os("SIMS_UD2_AFTER") else {
        eprintln!("SIMS_UD2_AFTER not set; skipping");
        return;
    };
    let after = PathBuf::from(after);
    let output = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("userdata2-opened-{}", std::process::id()));
    if output.exists() {
        std::fs::remove_dir_all(&output).unwrap();
    }
    copy_directory(&root.join("UserData2"), &output);
    let source_file = std::fs::read(root.join("UserData2/Neighborhood.iff")).unwrap();
    let source_patches = patch_count(&root.join("UserData2"));

    // The GUIDs the original drew, in file order: each made type's file
    // number follows its draw.
    let theirs: Vec<(u32, PathBuf)> = user_files(&after.join("Characters"));
    let original = sims_content::Neighborhood::open(&after).unwrap();
    // The surnames its pool RNG picked for the tourist families, which
    // only its saved file holds.
    let recorded = std::fs::read(after.join("Neighborhood.iff")).unwrap();
    let tourist_names: BTreeMap<u16, String> = SaveInputs::from_saved(&recorded)
        .unwrap()
        .family_names
        .into_iter()
        .filter(|(id, _)| (3000..3010).contains(id))
        .collect();
    let pools = recorded_pools(&original, &theirs);
    let mut guids = theirs
        .iter()
        .filter(|(number, _)| (2..FIRST_POOL_FILE).contains(number))
        .map(|(_, path)| recorded_character(path).1);
    let mut crt = CrtRng::from_state(1);
    for _ in 0..OPEN_DRAWS {
        crt.next_u15();
    }
    let (neighborhood, opened) = open_neighborhood_naming_tourists(
        &root,
        &root.join("UserData2"),
        &output,
        &mut || guids.next().expect("the original drew no more GUIDs"),
        &|house| std::fs::read(after.join(format!("Houses/House{house:02}.iff"))).ok(),
        &pools,
        &tourist_names,
        &mut crt,
    )
    .unwrap();
    assert!(guids.next().is_none(), "the import drew fewer GUIDs");
    assert_eq!(opened.patch.imports.len(), 6);
    assert_eq!(opened.patch.next_file, 30);
    assert_eq!(opened.pools.next_file, 153);
    assert_eq!(opened.pools.update_draws, 176_444);
    assert_eq!(opened.pools.townie_draws, 44_096);
    assert_eq!(opened.pools.tourist_draws, 97_027);
    assert_eq!(crt.state(), 0x0d1a_a553);
    assert!(opened.pools.loaded_skeletons.is_empty() && opened.pools.skeleton_files.is_empty());

    // The five house files, byte for byte, given the original's leftover
    // heap bytes.
    for house in [56, 63, 69, 76, 77] {
        let name = format!("Houses/House{house}.iff");
        assert!(
            std::fs::read(output.join(&name)).unwrap() == std::fs::read(after.join(&name)).unwrap(),
            "{name} differs"
        );
    }
    // Each imported family file is used up: the housed ones became their
    // house files and the houseless one was deleted, so the copy's `Patch`
    // folder is empty, as the original left it.
    assert_eq!(patch_count(&output), 0);
    assert!(opened.patch_left.is_empty(), "{:?}", opened.patch_left);
    // The inventories the view's set-up and each housed import made, which
    // the pools leave alone.
    assert_eq!(
        format!("{:?}", neighborhood.inventories),
        format!("{:?}", original.inventories)
    );

    assert_eq!(neighborhood.families.len(), original.families.len());
    for id in POOLS {
        assert_eq!(
            neighborhood.families[&id], original.families[&id],
            "family {id}"
        );
    }
    assert_eq!(neighborhood.options, original.options);
    assert_eq!(neighborhood.neighbors.len(), 444);
    assert_eq!(neighborhood.neighbors.len(), original.neighbors.len());
    for (slot, (ours, theirs)) in neighborhood.neighbors[321..]
        .iter()
        .zip(&original.neighbors[321..])
        .enumerate()
    {
        assert_eq!(ours, theirs, "pool record {}", 322 + slot);
    }
    famh_of_the_save_after_the_import(&opened.save_inputs, &after, &output);
    let written = opened.neighborhood_file.as_ref().unwrap();
    assert_eq!(written, &output.join("Neighborhood.iff"));
    // The open's `Neighborhood.iff` is the recorded one, byte for byte,
    // given the bytes the original left uninitialized.
    let saved = std::fs::read(written).unwrap();
    let (file, _) = NeighborhoodFile::parse(&saved).unwrap();
    let theirs_uninitialized = SaveInputs::from_saved(&recorded).unwrap().uninitialized;
    assert!(
        file.to_bytes(&theirs_uninitialized).unwrap() == recorded,
        "Neighborhood.iff differs"
    );
    // The install's own folder is only read.
    assert!(
        std::fs::read(root.join("UserData2/Neighborhood.iff")).unwrap() == source_file,
        "the install's Neighborhood.iff changed"
    );
    assert_eq!(patch_count(&root.join("UserData2")), source_patches);

    let house = output.join("Houses/House69.iff");
    let frames = Frames::parse(RECORDED_FRAMES).unwrap();
    // Run 2's handoff, as fitted: the adult skeleton read and the
    // indicators made before the lot load.
    let handoff = Handoff {
        skeletons_read: vec!["adult".to_owned()],
        indicators_made: true,
        game: None,
    };
    let lot =
        Lot::load_after_pools(&root, neighborhood, &house, &[2; 8], frames, crt, &handoff).unwrap();
    assert!(lot.load_report().finished.is_some());
    assert_eq!(lot.world().crt_rng.state(), 3_739_951_803);
    assert_eq!(lot.world().hash_hex(), IMPORTED_69);
    assert_eq!(digest(&format_31_bytes(lot.world())), IMPORTED_69_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), IMPORTED_69_30);
    the_opened_copy_opens_again_without_importing(&root, &output, &saved);
    std::fs::remove_dir_all(&output).unwrap();

    // Run 2's pools found `adult` and `child` loaded. Loaded on first use
    // instead (0x5a03cd), their catalogs' builds draw before the first
    // celebrity's copy, so the next pool person's GUID draw is off.
    let lazy = output.with_extension("lazy");
    if lazy.exists() {
        std::fs::remove_dir_all(&lazy).unwrap();
    }
    copy_directory(&root.join("UserData2"), &lazy);
    let mut pools = recorded_pools(&original, &theirs);
    pools.loaded_skeletons.clear();
    let mut guids = theirs
        .iter()
        .filter(|(number, _)| (2..FIRST_POOL_FILE).contains(number))
        .map(|(_, path)| recorded_character(path).1);
    let mut crt = CrtRng::from_state(1);
    for _ in 0..OPEN_DRAWS {
        crt.next_u15();
    }
    let error = open_neighborhood_naming_tourists(
        &root,
        &root.join("UserData2"),
        &lazy,
        &mut || guids.next().expect("the original drew no more GUIDs"),
        &|house| std::fs::read(after.join(format!("Houses/House{house:02}.iff"))).ok(),
        &pools,
        &tourist_names,
        &mut crt,
    )
    .unwrap_err()
    .to_string();
    assert!(error.starts_with("0x4725ff: User00031 "), "{error}");
    std::fs::remove_dir_all(&lazy).unwrap();
}

fn patch_count(neighborhood: &Path) -> usize {
    #[expect(
        clippy::disallowed_methods,
        reason = "only counted, so order is irrelevant"
    )]
    let entries = std::fs::read_dir(neighborhood.join("Patch")).unwrap();
    entries.count()
}

/// The folder an open wrote holds the import: opened again, it imports
/// and fills nothing, so nothing is saved. The tourist worker, which
/// saves whether or not it made anyone (0x42b841), writes the same file
/// again. Neither writes the folder that is opened.
fn the_opened_copy_opens_again_without_importing(root: &Path, opened: &Path, saved: &[u8]) {
    let again = opened.with_extension("again");
    if again.exists() {
        std::fs::remove_dir_all(&again).unwrap();
    }
    copy_directory(opened, &again);
    let file = again.join("Neighborhood.iff");
    std::fs::write(&file, b"untouched").unwrap();
    let open = |output: &Path, pools: &PoolInput| {
        open_neighborhood(
            root,
            opened,
            output,
            &mut || panic!("nothing is imported again"),
            &|_| None,
            pools,
            &mut CrtRng::from_state(1),
        )
    };
    let (neighborhood, report) = open(&again, &PoolInput::default()).unwrap();
    assert!(report.patch.imports.is_empty() && report.neighborhood_file.is_none());
    assert_eq!(neighborhood.families.len(), 22);
    assert_eq!(std::fs::read(&file).unwrap(), b"untouched");

    let transition = PoolInput {
        transition: Some(LotTransition::default()),
        ..PoolInput::default()
    };
    let (_, report) = open(&again, &transition).unwrap();
    assert_eq!(report.neighborhood_file.as_ref(), Some(&file));
    // The reload writes each family's ID into word 61 of its members
    // (0x424e89 → 0x425244). The Townies (family 2000) and the tourists
    // (3000 on) were made after the first open's reload and saved with 0.
    // Nothing else changes, and the next save is equal.
    let second = std::fs::read(&file).unwrap();
    assert_eq!(second.len(), saved.len());
    let records = |bytes: &[u8]| NeighborhoodFile::parse(bytes).unwrap().0.neighbors.entries;
    let mut joined = BTreeSet::new();
    let mut words = 0;
    for (after, before) in records(&second).iter().zip(records(saved)) {
        let (Some(after), Some(before)) = (after, before) else {
            continue;
        };
        for (word, (new, old)) in after.person_data.iter().zip(before.person_data).enumerate() {
            if *new != old {
                assert_eq!((word, old), (61, 0));
                let family = &neighborhood.families[&u16::try_from(*new).unwrap()];
                assert!(family.members.contains(&after.guid));
                joined.insert(*new);
                words += 1;
            }
        }
    }
    let expected = std::iter::once(2000).chain(3000..3010);
    assert_eq!(
        joined.into_iter().collect::<Vec<_>>(),
        expected.collect::<Vec<_>>()
    );
    let changed = second.iter().zip(saved).filter(|(a, b)| a != b).count();
    assert_eq!((words, changed), (63, 2 * 63));
    let third = opened.with_extension("third");
    if third.exists() {
        std::fs::remove_dir_all(&third).unwrap();
    }
    copy_directory(&again, &third);
    open_neighborhood(
        root,
        &again,
        &third,
        &mut || panic!("nothing is imported again"),
        &|_| None,
        &transition,
        &mut CrtRng::from_state(1),
    )
    .unwrap();
    assert!(
        std::fs::read(third.join("Neighborhood.iff")).unwrap() == second,
        "the third save differs"
    );
    std::fs::remove_dir_all(&third).unwrap();
    assert!(!again.join("NTemp.iff").exists());

    // The folder itself is not a copy to write into.
    let error = open(opened, &transition).unwrap_err().to_string();
    assert!(error.ends_with("not a copy"), "{error}");
    assert!(std::fs::read(opened.join("Neighborhood.iff")).unwrap() == saved);
    std::fs::remove_dir_all(&again).unwrap();
}

/// The save after the import (0x4252cc) writes each imported family's
/// FAMh from its `.FAM` file (0x4291e6, 0x4107a8): Kat_6, Burb_11,
/// Goth Sr_12 and Charming_13 have one, Hick_10 and Strays_4000 none, and
/// family 1 keeps the one `Neighborhood.iff` held. With the inputs the
/// open gives, the recorded save is written again byte for byte.
fn famh_of_the_save_after_the_import(ours: &SaveInputs, after: &Path, scratch: &Path) {
    let recorded = std::fs::read(after.join("Neighborhood.iff")).unwrap();
    let theirs = SaveInputs::from_saved(&recorded).unwrap();
    assert_eq!(
        ours.histories.keys().collect::<Vec<_>>(),
        [&1, &6, &11, &12, &13]
    );
    assert!(
        ours.histories == theirs.histories,
        "the FAMh payloads differ"
    );

    let db = scratch.with_extension("redb");
    let store = NeighborhoodStore::open(&db).unwrap();
    store.import_directory("UD2", after, 0xff).unwrap();
    store
        .update_save_inputs("UD2", |inputs| {
            inputs.histories.clone_from(&ours.histories);
        })
        .unwrap();
    let saved = scratch.with_extension("saved");
    std::fs::create_dir_all(&saved).unwrap();
    let written = std::fs::read(store.save_neighborhood_iff("UD2", &saved).unwrap()).unwrap();
    drop(store);
    std::fs::remove_file(&db).unwrap();
    std::fs::remove_dir_all(&saved).unwrap();
    let first = written.iter().zip(&recorded).position(|(a, b)| a != b);
    assert!(
        written == recorded,
        "{} bytes written, {} recorded, first difference at {first:?}",
        written.len(),
        recorded.len()
    );
}

#[test]
fn a_step_before_a_complete_load_says_so() {
    // Shown through the message the CLI prints.
    assert_eq!(
        StepError::Incomplete.to_string(),
        "ticks were asked for, but the load did not complete"
    );
    let frame = StepError::Frame {
        tick: 0,
        error: "x".into(),
        update: None,
    };
    assert_eq!(frame.to_string(), "the frame before tick 1 failed: x");
}
