//! Clean-room custom-content resilience and malformed-asset tests for
//! `sims-content`. Synthetic fixtures only; temporary directories auto-clean
//! on drop.

use crate::common::{Tree, far, iff, objd};
use sims_content::ui_graphics::{TABLES, US_ENGLISH, UiGraphics};
use sims_content::{
    Animations, Assets, AvatarRegistry, Catalog, ImportWardrobe, Index, Install, Neighborhood,
    Search, SurfaceCatalog, SurfaceKind, Surfaces,
};

fn base_install(tree: &Tree) {
    let global = iff(&[]);
    tree.file("GameData/Behavior.iff", b"")
        .file(
            "GameData/Global/Global.far",
            &far(&[("Global.iff", &global)]),
        )
        .dir("GameData/Objects")
        .dir("GameData/UserObjects")
        .dir("GameData/Skins")
        .dir("Downloads");
}

fn minimal_skeleton_bcf(name: &str, scale: i32) -> Vec<u8> {
    let push = |out: &mut Vec<u8>, s: &str| {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    };
    let mut b = 1u32.to_le_bytes().to_vec();
    push(&mut b, name);
    b.extend(1u32.to_le_bytes());
    push(&mut b, "ROOT");
    push(&mut b, "NULL");
    b.extend(0u32.to_le_bytes());
    for v in [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
        b.extend(v.to_le_bytes());
    }
    b.extend([0u8; 12]);
    b.extend(scale.to_le_bytes());
    b.extend(0.0f32.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b
}

fn minimal_cmx(suit: &str) -> Vec<u8> {
    format!("// synthetic\r\nversion 300\r\n0\r\n1\r\n{suit}\r\n0\r\n0\r\n0\r\n0\r\n").into_bytes()
}

fn minimal_anim_bcf(name: &str, skill: &str) -> Vec<u8> {
    let push = |out: &mut Vec<u8>, s: &str| {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    };
    let mut b = Vec::new();
    b.extend(0u32.to_le_bytes()); // 0 skeletons
    b.extend(0u32.to_le_bytes()); // 0 appearances
    b.extend(1u32.to_le_bytes()); // 1 animation
    push(&mut b, name);
    push(&mut b, skill);
    b.extend(1000.0f32.to_le_bytes()); // duration_ms
    b.extend(0.0f32.to_le_bytes()); // distance
    b.extend(0u32.to_le_bytes()); // moving = false
    b.extend(0u32.to_le_bytes()); // translations
    b.extend(0u32.to_le_bytes()); // rotations
    b.extend(0u32.to_le_bytes()); // 0 motions
    b
}

fn minimal_bmp(rgb: [u8; 3]) -> Vec<u8> {
    let mut b = b"BM".to_vec();
    b.extend([0; 8]);
    b.extend(54u32.to_le_bytes());
    b.extend(40u32.to_le_bytes());
    b.extend(1i32.to_le_bytes());
    b.extend(1i32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(24u16.to_le_bytes());
    b.extend([0; 24]);
    b.extend([rgb[2], rgb[1], rgb[0], 0]);
    b
}

#[test]
fn corrupt_downloads_iff_and_far_do_not_break_avatar_registry_or_lenient_wardrobe() {
    let tree = Tree::new("cc-corrupt-downloads");
    base_install(&tree);
    let valid_obj = iff(&[(b"OBJD", 128, &objd(0x5555_0001))]);
    let short_objd = iff(&[(b"OBJD", 128, &[1, 2])]);
    let mut bad_rsmp = iff(&[(b"OBJD", 128, &objd(0x5555_0002))]);
    bad_rsmp[60..64].copy_from_slice(&9999u32.to_be_bytes());
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 12))
        .file("Downloads/good/ValidObj.iff", &valid_obj)
        .file("Downloads/good/custom.cmx", &minimal_cmx("b100mafit_cc"))
        .file("Downloads/Broken.iff", b"IFF FILE 2.5: truncated")
        .file("Downloads/ShortObjd.iff", &short_objd)
        .file("Downloads/BadRsmp.iff", &bad_rsmp)
        .file("Downloads/Corrupt.far", b"FAR!byAZ truncated");

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    assert!(catalog.object(0x5555_0001).is_some());
    assert!(!index.diagnostics.is_empty());
    assert!(!catalog.diagnostics.is_empty());

    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [12]);
    assert!(
        registry
            .diagnostics()
            .keys()
            .any(|k| k.contains("Broken.iff")),
        "{:?}",
        registry.diagnostics()
    );
    assert!(
        registry
            .diagnostics()
            .keys()
            .any(|k| k.contains("ShortObjd.iff")),
        "{:?}",
        registry.diagnostics()
    );
    assert!(
        registry
            .diagnostics()
            .keys()
            .any(|k| k.contains("BadRsmp.iff")),
        "{:?}",
        registry.diagnostics()
    );

    let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(
        errors.keys().any(|k| k.contains("Broken.iff")),
        "{errors:?}"
    );
    assert!(
        errors.keys().any(|k| k.contains("ShortObjd.iff")),
        "{errors:?}"
    );
    assert!(
        errors.keys().any(|k| k.contains("BadRsmp.iff")),
        "{errors:?}"
    );
    assert!(
        wardrobe
            .suits()
            .iter()
            .any(|s| s.eq_ignore_ascii_case(b"b100mafit_cc"))
    );
}

#[test]
fn underscore_and_unicode_cc_filenames_survive_lenient_startup_while_strict_rejects() {
    let tree = Tree::new("cc-underscore-unicode");
    base_install(&tree);
    let valid_obj = iff(&[(b"OBJD", 128, &objd(0x5555_0010))]);
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file(
            "GameData/Skins/_customskinwithoutsecond.bmp",
            &minimal_bmp([1, 2, 3]),
        )
        .file("GameData/Skins/_custom_skin.bmp", &minimal_bmp([4, 5, 6]))
        .file("GameData/Skins/_other_skin.bmp", &minimal_bmp([7, 8, 9]))
        .file("GameData/Skins/_123_numbered.bmp", &minimal_bmp([2, 3, 4]))
        .file(
            "GameData/Skins/_verylongprefix_body.cmx",
            &minimal_cmx("b200mafit_cc"),
        )
        .file("Downloads/日本語フォルダ/CustomChair.iff", &valid_obj)
        .file("Downloads/★ReadMe.txt", b"notes");

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    assert!(catalog.object(0x5555_0010).is_some());

    // Lenient startup paths must succeed with underscore and Unicode CC names.
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [7]);
    let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        wardrobe
            .suits()
            .iter()
            .any(|s| s.eq_ignore_ascii_case(b"b200mafit_cc"))
    );
    assert!(
        wardrobe
            .textures()
            .iter()
            .any(|t| t.eq_ignore_ascii_case(b"_customskinwithoutsecond"))
    );
    // Non-numeric `_word_` prefixes keep their full stem instead of stripping
    // to `skin` and deduplicating unrelated custom textures.
    assert!(
        wardrobe
            .textures()
            .iter()
            .any(|t| t.eq_ignore_ascii_case(b"_custom_skin"))
    );
    assert!(
        wardrobe
            .textures()
            .iter()
            .any(|t| t.eq_ignore_ascii_case(b"_other_skin"))
    );
    // Numeric `_123_` resource-ID prefixes still strip cleanly.
    assert!(
        wardrobe
            .textures()
            .iter()
            .any(|t| t.eq_ignore_ascii_case(b"numbered"))
    );

    let assets = Assets::scan(&tree.0).unwrap();
    assert!(assets.contains("_customskinwithoutsecond.bmp"));

    // Strict ImportWardrobe::load preserves native Windows-1252 / 0x5c17a3 rejection.
    assert!(ImportWardrobe::load(&install).is_err());
}

#[test]
fn assets_scan_skips_corrupt_far_and_non_directory_source_with_diagnostics() {
    let tree = Tree::new("cc-assets-corrupt-far");
    base_install(&tree);
    tree.file("Downloads/Corrupt.far", b"FAR!byAZ broken")
        .file("Downloads/custom.bmp", &minimal_bmp([9, 8, 7]))
        // Regular file colliding with a SOURCES directory name.
        .file("GameData/cmx", b"not a directory");

    let assets = Assets::scan(&tree.0).unwrap();
    assert!(assets.contains("custom.bmp"));
    assert_eq!(assets.diagnostics().len(), 1, "{:?}", assets.diagnostics());
    assert!(assets.diagnostics()[0].contains("Corrupt.far"));
}

#[test]
fn surfaces_skips_corrupt_flr_wll_and_far_with_diagnostics() {
    let tree = Tree::new("cc-surfaces-corrupt");
    base_install(&tree);
    let valid_floor = iff(&[(b"SPR2", 1, b""), (b"SPR2", 2, b""), (b"SPR2", 3, b"")]);
    let mut bad_map_floor = valid_floor.clone();
    bad_map_floor[60..64].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    let valid_wall = iff(&[(b"SPR#", 1, b""), (b"SPR#", 2, b""), (b"SPR#", 3, b"")]);

    // Baseline valid floor ID without the corrupt rsmp floor present.
    let baseline_tree = Tree::new("cc-surfaces-baseline");
    base_install(&baseline_tree);
    baseline_tree.file("GameData/Floors/GoodFloor.FLR", &valid_floor);
    let baseline_install = Install::detect(&baseline_tree.0).unwrap();
    let baseline_floors = SurfaceCatalog::build(&baseline_install, SurfaceKind::Floor).unwrap();
    let expected_floor_id = baseline_floors
        .key(baseline_floors.file("goodfloor.flr").unwrap(), 1)
        .unwrap();

    tree.file("GameData/Floors/AAABadMap.flr", &bad_map_floor)
        .file("GameData/Floors/GoodFloor.FLR", &valid_floor)
        .file("GameData/Floors/Truncated.flr", b"IFF FILE 2.5: short")
        .file("GameData/Floors/BadPack.far", b"FAR!byAZ bad")
        .file("GameData/Walls/GoodWall.WLL", &valid_wall)
        .file("GameData/Walls/Truncated.wll", b"not an iff")
        .file("GameData/Walls/BadPack.far", b"FAR!byAZ bad");

    let install = Install::detect(&tree.0).unwrap();
    let (floors, floor_diag) =
        SurfaceCatalog::build_with_diagnostics(&install, SurfaceKind::Floor).unwrap();
    let good_idx = floors.file("goodfloor.flr").unwrap();
    assert!(floors.file("aaabadmap.flr").is_none());
    assert!(floors.file("truncated.flr").is_none());
    // Corrupt rsmp floor before GoodFloor.FLR must not consume or shift IDs.
    assert_eq!(floors.key(good_idx, 1), Some(expected_floor_id));
    assert_eq!(floor_diag.len(), 3, "{floor_diag:?}");

    let (walls, wall_diag) =
        SurfaceCatalog::build_with_diagnostics(&install, SurfaceKind::Wall).unwrap();
    assert!(walls.file("goodwall.wll").is_some());
    assert!(walls.file("truncated.wll").is_none());
    assert_eq!(wall_diag.len(), 2, "{wall_diag:?}");

    let (both, combined_diag) = Surfaces::build_with_diagnostics(&install).unwrap();
    assert_eq!(both.floors.files.len(), 2);
    assert_eq!(both.walls.files.len(), 2);
    assert_eq!(combined_diag.len(), 5, "{combined_diag:?}");
}

#[test]
fn animations_load_skips_oversized_and_malformed_downloads_files() {
    let tree = Tree::new("cc-animations-corrupt");
    base_install(&tree);
    // Valid 1-translation, 0-rotation CFP (3 literal floats) plus a corrupt
    // same-name CFP in a subfolder: the valid candidate must still decode.
    let mut valid_cfp = Vec::new();
    for val in [0.5f32, 1.0, -0.5] {
        valid_cfp.push(255);
        valid_cfp.extend_from_slice(&val.to_le_bytes());
    }
    let mut anim_bcf = minimal_anim_bcf("a2o-custom-wave", "xskill-custom-wave");
    // Patch translation_count (u32 at len - 12: before rotations + 0 motions).
    let tc_pos = anim_bcf.len() - 12;
    anim_bcf[tc_pos..tc_pos + 4].copy_from_slice(&1u32.to_le_bytes());

    tree.file("Downloads/valid_anim.bcf", &anim_bcf)
        .file("Downloads/xskill-custom-wave.cfp", &valid_cfp)
        .file("Downloads/bad_cc/xskill-custom-wave.cfp", &[0xFD])
        .file("Downloads/bad_anim.bcf", &[0, 0, 0, 0, 0, 0, 0, 0, 0xFF])
        .file("Downloads/huge.bcf", b"")
        .file("Downloads/huge.cfp", b"");
    for rel in ["Downloads/huge.bcf", "Downloads/huge.cfp"] {
        std::fs::OpenOptions::new()
            .write(true)
            .open(tree.0.join(rel))
            .unwrap()
            .set_len(sims_formats::far::MAX_MEMBER + 1)
            .unwrap();
    }

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    let clip = animations.clip("a2o-custom-wave").unwrap();
    let samples = animations.samples(clip).unwrap();
    assert_eq!(samples.translations, vec![[0.5, 1.0, -0.5]]);
    assert!(
        animations
            .diagnostics()
            .iter()
            .any(|d| d.contains("bad_anim.bcf")),
        "{:?}",
        animations.diagnostics()
    );
    assert_eq!(
        animations.diagnostics().len(),
        3,
        "{:?}",
        animations.diagnostics()
    );
}

#[test]
fn duplicate_guid_cc_override_case_insensitive_and_v137_objd() {
    let tree = Tree::new("cc-override-and-v137");
    base_install(&tree);
    let mut base_v137 = objd(0x7777_0001);
    base_v137[..4].copy_from_slice(&137u32.to_le_bytes());
    let base_file = iff(&[(b"OBJD", 100, &base_v137)]);
    let user_obj_override = iff(&[(b"OBJD", 200, &objd(0x7777_0001))]);
    let downloads_override = iff(&[(b"OBJD", 300, &objd(0x7777_0001))]);
    let only_v137 = iff(&[(b"OBJD", 150, &{
        let mut d = objd(0x7777_0002);
        d[..4].copy_from_slice(&137u32.to_le_bytes());
        d
    })]);

    tree.file(
        "GameData/Objects/BASE.FAR",
        &far(&[("BASE.IFF", &base_file)]),
    )
    .file("GameData/UserObjects/USER.IFF", &user_obj_override)
    .file("Downloads/CUSTOM.IFF", &downloads_override)
    .file("Downloads/EARLY137.IFF", &only_v137);

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    // Precedence: Objects < UserObjects < Downloads (matching 0x43c609).
    let winner = catalog.object(0x7777_0001).unwrap();
    assert_eq!(winner.chunk, 300);
    assert!(
        index.resources[winner.resource]
            .name()
            .eq_ignore_ascii_case("CUSTOM.IFF")
    );
    // OBJD version 137 registers cleanly.
    assert_eq!(catalog.object(0x7777_0002).unwrap().chunk, 150);
}

#[test]
fn file_where_directory_expected_does_not_fail_with_not_a_directory() {
    let tree = Tree::new("cc-file-vs-dir");
    base_install(&tree);
    // Neighborhood with regular files at `Patch`, `Houses`, and `LotZoning.iff` dir.
    let nbhd_iff = iff(&[]);
    tree.file("UserData/Neighborhood.iff", &nbhd_iff)
        .file("UserData/Patch", b"not a dir")
        .file("UserData/Houses", b"not a dir")
        .dir("UserData/LotZoning.iff");

    let install = Install::detect(&tree.0).unwrap();
    assert!(matches!(
        install.file("GameData/Behavior.iff/child"),
        Err(sims_content::Error::Missing { .. })
    ));

    let nbhd = Neighborhood::open(&tree.0.join("UserData")).unwrap();
    assert!(nbhd.patches().unwrap().is_empty());
    assert!(nbhd.houses().unwrap().is_empty());
    assert!(nbhd.zoning(0).unwrap().is_empty());

    // UiGraphics with a loose file colliding with a subdirectory name and a
    // compressed FAR member that must be skipped cleanly.
    let header = b"const Sint32 kBtn = 10;\n";
    let table = b"{INCLUDE,A.h}\n{BITMAP,kBtn,\"Sub/Btn.bmp\"}\n";
    let empty = b"{INCLUDE,A.h}\n";
    let bmp = minimal_bmp([10, 20, 30]);
    let mut members: Vec<(&str, &[u8])> = vec![
        ("A.h", header),
        ("Sub\\Btn.bmp", &bmp),
        ("Sub\\Compressed.bmp", b"packed"),
    ];
    for name in TABLES {
        members.push((
            name,
            if name == "Res_CPanel.RT" {
                table
            } else {
                empty
            },
        ));
    }
    let mut ui_far = far(&members);
    // Mark `Sub\Compressed.bmp` (3rd entry) as compressed (unpacked != stored).
    let manifest = u32::from_le_bytes(ui_far[12..16].try_into().unwrap()) as usize;
    let mut cursor = manifest + 4;
    for idx in 0..3 {
        let name_len =
            u32::from_le_bytes(ui_far[cursor + 12..cursor + 16].try_into().unwrap()) as usize;
        if idx == 2 {
            ui_far[cursor..cursor + 4].copy_from_slice(&999u32.to_le_bytes());
        }
        cursor += 16 + name_len;
    }
    tree.file("UIGraphics/UIGraphics.far", &ui_far)
        .file("UIGraphics/Sub", b"file colliding with Sub dir");

    let ui = UiGraphics::open(&install).unwrap();
    let img = ui.bitmap(10, US_ENGLISH).unwrap().unwrap();
    assert_eq!(img.pixel(0, 0), Some([10, 20, 30, 255]));
    assert!(matches!(
        ui.read("Sub/Compressed.bmp"),
        Err(sims_content::Error::Missing { .. })
    ));
}

#[cfg(unix)]
#[test]
fn fifo_in_downloads_skins_and_neighborhood_does_not_block_or_poison_skeletons() {
    let tree = Tree::new("cc-fifo");
    base_install(&tree);
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 15))
        .file("UserData2/Neighborhood.iff", &iff(&[]))
        .file("UserData2/Patch/ok.fam", b"not-a-fifo");
    std::fs::create_dir_all(tree.0.join("UserData")).unwrap();

    let fifo_iff = tree.0.join("Downloads/pipe.iff");
    let fifo_far = tree.0.join("Downloads/pipe.far");
    let fifo_bcf = tree.0.join("Downloads/pipe.bcf");
    let fifo_cmx = tree.0.join("GameData/Skins/aaa_pipe.cmx");
    let fifo_nbhd = tree.0.join("UserData/Neighborhood.iff");
    let fifo_patch = tree.0.join("UserData2/Patch/pipe.fam");
    for fifo in [
        &fifo_iff,
        &fifo_far,
        &fifo_bcf,
        &fifo_cmx,
        &fifo_nbhd,
        &fifo_patch,
    ] {
        let status = std::process::Command::new("mkfifo")
            .arg(fifo)
            .status()
            .expect("mkfifo should exist on unix");
        assert!(status.success(), "mkfifo failed for {}", fifo.display());
    }

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    assert!(
        index.diagnostics.iter().any(|d| d.contains("pipe.far")),
        "{:?}",
        index.diagnostics
    );
    let catalog = Catalog::build(&index).unwrap();
    assert!(
        catalog.diagnostics.iter().any(|d| d.contains("pipe.iff")),
        "{:?}",
        catalog.diagnostics
    );
    let assets = Assets::scan(&tree.0).unwrap();
    assert!(
        assets.diagnostics().iter().any(|d| d.contains("pipe.far")),
        "{:?}",
        assets.diagnostics()
    );
    let animations = Animations::load(&install, &index).unwrap();
    assert!(
        animations
            .diagnostics()
            .iter()
            .any(|d| d.contains("pipe.bcf")),
        "{:?}",
        animations.diagnostics()
    );
    // An unreadable eager CMX FIFO must record diagnostics without disabling
    // valid BCF skeleton lookups.
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert!(registry.is_order_independent());
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [15]);
    assert!(
        registry
            .diagnostics()
            .keys()
            .any(|k| k.contains("aaa_pipe.cmx")),
        "{:?}",
        registry.diagnostics()
    );

    // Neighborhood startup refuses a FIFO Neighborhood.iff without blocking and
    // filters FIFOs out of Patch listings.
    assert!(Neighborhood::open(&tree.0.join("UserData")).is_err());
    let nbhd2 = Neighborhood::open(&tree.0.join("UserData2")).unwrap();
    let patches = nbhd2.patches().unwrap();
    assert_eq!(patches.len(), 1, "{patches:?}");
    assert!(patches[0].ends_with("ok.fam"));

    let (_, pipe_res) = index.named("pipe.iff").next().unwrap();
    assert!(pipe_res.read().is_err());
}

#[test]
fn non_utf8_download_provider_directory_preserves_mounted_identity() {
    // Construct a FAR archive whose member paths live in a raw non-UTF-8
    // directory (`pack_\xff_dir\...`), which works on all platforms including
    // UTF-8-enforcing filesystems like APFS.
    let tree = Tree::new("cc-non-utf8-provider");
    base_install(&tree);
    let valid_obj = iff(&[(b"OBJD", 128, &objd(0x5555_0099))]);
    let suit_cmx = minimal_cmx("b300mafit_cc");
    let tex_bmp = minimal_bmp([5, 6, 7]);
    let members: &[(&[u8], &[u8])] = &[
        (b"pack_\xff_dir\\Chair.iff", &valid_obj),
        (b"pack_\xff_dir\\b300mafit_cc.cmx", &suit_cmx),
        (b"pack_\xff_dir\\b300mafit_cc.bmp", &tex_bmp),
    ];
    let payload_len: usize = members.iter().map(|(_, d)| d.len()).sum();
    let mut raw_far = b"FAR!byAZ".to_vec();
    raw_far.extend(1u32.to_le_bytes());
    raw_far.extend(((16 + payload_len) as u32).to_le_bytes());
    let mut offset = 16u32;
    let mut dir = (members.len() as u32).to_le_bytes().to_vec();
    for (name, bytes) in members {
        raw_far.extend_from_slice(bytes);
        let len = bytes.len() as u32;
        dir.extend(len.to_le_bytes());
        dir.extend(len.to_le_bytes());
        dir.extend(offset.to_le_bytes());
        dir.extend((name.len() as u32).to_le_bytes());
        dir.extend_from_slice(name);
        offset += len;
    }
    raw_far.extend(dir);
    tree.file("Downloads/RawDirPack.far", &raw_far);

    // Also test a loose non-UTF-8 directory on filesystems that allow raw bytes.
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let raw_dir = tree
            .0
            .join("Downloads")
            .join(OsStr::from_bytes(b"loose_\xfe_dir"));
        if std::fs::create_dir_all(&raw_dir).is_ok() {
            let valid_obj2 = iff(&[(b"OBJD", 129, &objd(0x5555_009A))]);
            std::fs::write(raw_dir.join("Chair2.iff"), &valid_obj2).unwrap();
            std::fs::write(
                raw_dir.join("b301mafit_cc.cmx"),
                minimal_cmx("b301mafit_cc"),
            )
            .unwrap();
            std::fs::write(raw_dir.join("b301mafit_cc.bmp"), minimal_bmp([8, 9, 10])).unwrap();
        }
    }

    let install = Install::detect(&tree.0).unwrap();
    let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        wardrobe
            .suits()
            .iter()
            .any(|s| s.eq_ignore_ascii_case(b"b300mafit_cc")),
        "sibling suit in non-UTF-8 download dir must be discovered"
    );
    assert!(
        wardrobe
            .textures()
            .iter()
            .any(|t| t.eq_ignore_ascii_case(b"b300mafit_cc")),
        "sibling texture in non-UTF-8 download dir must be discovered"
    );
}

#[cfg(unix)]
#[test]
fn permission_denied_directory_propagates_io_error_instead_of_missing() {
    use std::os::unix::fs::PermissionsExt;

    struct ChmodGuard(std::path::PathBuf);
    impl Drop for ChmodGuard {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    let tree = Tree::new("cc-perm-denied");
    base_install(&tree);
    let blocked = tree.0.join("GameData/Skins");
    std::fs::create_dir_all(blocked.join("Nested")).unwrap();
    std::fs::write(blocked.join("Nested/Item.iff"), b"x").unwrap();
    let _guard = ChmodGuard(blocked.clone());
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();

    // Only assert when not running as root (root bypasses 000 permissions).
    if std::fs::metadata(blocked.join("Nested")).is_err() {
        let install = Install::detect(&tree.0).unwrap();
        let err = install.file("GameData/Skins/Nested/Item.iff").unwrap_err();
        assert!(
            matches!(err, sims_content::Error::Io { .. }),
            "expected Io error, got {err:?}"
        );
        // Assets::scan must also propagate the permission error instead of
        // treating an unreadable source directory as missing.
        assert!(Assets::scan(&tree.0).is_err());
    }
}

/// 0x5c1f62 opens `dir\name.ext` before `dir\_<id>_name.ext`: a numbered
/// catalog whose plain twin shares its directory reads the plain file, and
/// a numbered catalog alone still reads itself.
#[test]
fn numbered_catalog_reads_its_plain_twin_first() {
    let suits = |tree: &Tree| {
        let install = Install::detect(&tree.0).unwrap();
        let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let has = |name: &[u8]| {
            wardrobe
                .suits()
                .iter()
                .any(|s| s.eq_ignore_ascii_case(name))
        };
        (has(b"plain_suit"), has(b"numbered_suit"))
    };

    let both = Tree::new("cc-numbered-plain-twin");
    base_install(&both);
    both.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file("GameData/Skins/Twin.cmx", &minimal_cmx("plain_suit"))
        .file("GameData/Skins/_17_twin.cmx", &minimal_cmx("numbered_suit"));
    assert_eq!(suits(&both), (true, false));

    let alone = Tree::new("cc-numbered-alone");
    base_install(&alone);
    alone
        .file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file("GameData/Skins/_17_twin.cmx", &minimal_cmx("numbered_suit"));
    assert_eq!(suits(&alone), (false, true));

    // A numbered ID spelled with zeros: the formatted `_17_` file wins over
    // `_00017_`, which the listing reaches first.
    let padded = Tree::new("cc-numbered-padded");
    base_install(&padded);
    padded
        .file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file("GameData/Skins/_00017_twin.cmx", &minimal_cmx("plain_suit"))
        .file("GameData/Skins/_17_twin.cmx", &minimal_cmx("numbered_suit"));
    assert_eq!(suits(&padded), (false, true));
}

/// When neither `name.ext` nor `_<id>_name.ext` opens, 0x5c1f62 opens the
/// pattern `_*_name.ext` itself, which always fails, and the loaders skip
/// the stream. So a catalog whose ID is not spelled in decimal (`_007_`)
/// and has no twin is not read; a texture spelled so is still listed, as
/// the texture names are listed without opening anything (0x40895a).
#[test]
fn numbered_catalog_whose_id_is_not_in_decimal_form_is_not_read() {
    let tree = Tree::new("cc-numbered-padded-alone");
    base_install(&tree);
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file("GameData/Skins/_007_twin.cmx", &minimal_cmx("padded_suit"))
        .file("GameData/Skins/_7_other.cmx", &minimal_cmx("decimal_suit"))
        .file("GameData/Skins/_007_skin.bmp", &minimal_bmp([1, 2, 3]));
    let install = Install::detect(&tree.0).unwrap();
    let (lenient, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    for wardrobe in [ImportWardrobe::load(&install).unwrap(), lenient] {
        let has = |name: &[u8]| wardrobe.suits().iter().any(|s| s == name);
        assert!(!has(b"padded_suit"));
        assert!(has(b"decimal_suit"));
        assert!(wardrobe.textures().iter().any(|t| t == b"skin"));
    }
}

/// A numbered prefix spelling the ID that means none (0x8000_0000) is left
/// out of both names 0x5c1f62 opens (0x5c200d), so such a catalog without a
/// plain twin is not read.
#[test]
fn numbered_catalog_whose_id_means_none_is_not_read() {
    let tree = Tree::new("cc-numbered-sentinel");
    base_install(&tree);
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file(
            "GameData/Skins/_-2147483648_twin.cmx",
            &minimal_cmx("sentinel_suit"),
        );
    let install = Install::detect(&tree.0).unwrap();
    let (lenient, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    for wardrobe in [ImportWardrobe::load(&install).unwrap(), lenient] {
        assert!(!wardrobe.suits().iter().any(|s| s == b"sentinel_suit"));
    }
}

/// A plain twin that cannot be opened leaves the numbered file to be read,
/// as 0x5c1f62 opens `_<id>_name.ext` after the plain open fails.
#[test]
fn numbered_catalog_reads_itself_when_its_plain_twin_cannot_be_opened() {
    use std::os::unix::fs::PermissionsExt;

    struct ChmodGuard(std::path::PathBuf);
    impl Drop for ChmodGuard {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o644));
        }
    }

    let tree = Tree::new("cc-numbered-unreadable-twin");
    base_install(&tree);
    tree.file("GameData/Skins/rig.bcf", &minimal_skeleton_bcf("adult", 7))
        .file("GameData/Skins/twin.cmx", &minimal_cmx("plain_suit"))
        .file("GameData/Skins/_17_twin.cmx", &minimal_cmx("numbered_suit"));
    let plain = tree.0.join("GameData/Skins/twin.cmx");
    let _guard = ChmodGuard(plain.clone());
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Only assert when not running as root (root bypasses 000 permissions).
    if std::fs::read(&plain).is_ok() {
        return;
    }
    let install = Install::detect(&tree.0).unwrap();
    let (wardrobe, _errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(
        wardrobe
            .suits()
            .iter()
            .any(|s| s.eq_ignore_ascii_case(b"numbered_suit"))
    );
}

/// An animation file of one clip `name` that plays `skill`, with
/// `translations` translation samples.
fn clip_bcf(name: &str, skill: &str, translations: u32) -> Vec<u8> {
    let mut bcf = minimal_anim_bcf(name, skill);
    let at = bcf.len() - 12;
    bcf[at..at + 4].copy_from_slice(&translations.to_le_bytes());
    bcf
}

/// A sample file of one literal translation `[x, 0, 0]`.
fn one_translation_cfp(x: f32) -> Vec<u8> {
    let mut cfp = Vec::new();
    for value in [x, 0.0, 0.0] {
        cfp.push(255);
        cfp.extend_from_slice(&value.to_le_bytes());
    }
    cfp
}

fn skill_of(animations: &Animations, clip: &str) -> String {
    animations.clip(clip).unwrap().skill.clone()
}

fn first_x(animations: &Animations, clip: &str) -> f32 {
    let clip = animations.clip(clip).unwrap();
    animations.samples(clip).unwrap().translations[0][0]
}

#[test]
fn a_download_folder_with_its_own_index_reads_after_the_animation_archive() {
    let tree = Tree::new("cc-animations-indexed-downloads");
    base_install(&tree);
    let archive = far(&[
        ("indexed.bcf", &clip_bcf("a2o-indexed", "from-animation", 0)),
        ("plain.bcf", &clip_bcf("a2o-plain", "from-animation", 0)),
        ("real.bcf", &clip_bcf("a2o-real", "from-animation", 0)),
        (
            "plainfar.bcf",
            &clip_bcf("a2o-plainfar", "from-animation", 0),
        ),
        ("from-animation.cfp", b""),
    ]);
    tree.file("GameData/Animation/Animation.far", &archive)
        // An index named after its folder puts the folder on the index's
        // path, after `GameData/Animation` (0x584166..0x5842b4).
        .file("Downloads/Pets/Pets.NDX", b"")
        .file(
            "Downloads/Pets/pets.bcf",
            &clip_bcf("a2o-indexed", "from-pets", 0),
        )
        // Without one, the folder is on the registry's path, read first.
        .file("Downloads/Plain/Other.ndx", b"")
        .file(
            "Downloads/Plain/plain.bcf",
            &clip_bcf("a2o-plain", "from-plain", 0),
        )
        // A real folder named like an archive is a folder; 0x41200b drops
        // its extension, so `Real.ndx` indexes `Real.far/`.
        .file("Downloads/Real.far/Real.ndx", b"")
        .file(
            "Downloads/Real.far/real.bcf",
            &clip_bcf("a2o-real", "from-real", 0),
        )
        .file(
            "Downloads/PlainFar.far/plainfar.bcf",
            &clip_bcf("a2o-plainfar", "from-plainfar", 0),
        );
    for skill in ["from-pets", "from-plain", "from-real", "from-plainfar"] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-indexed"), "from-animation");
    assert_eq!(skill_of(&animations, "a2o-plain"), "from-plain");
    assert_eq!(skill_of(&animations, "a2o-real"), "from-animation");
    assert_eq!(skill_of(&animations, "a2o-plainfar"), "from-plainfar");
    assert!(
        animations.diagnostics().is_empty(),
        "{:?}",
        animations.diagnostics()
    );
}

#[test]
fn an_index_read_clip_takes_its_samples_from_the_index_path() {
    let tree = Tree::new("cc-animations-index-samples");
    base_install(&tree);
    let archive = far(&[
        ("sampled.bcf", &clip_bcf("a2o-sampled", "xskill-sampled", 1)),
        ("xskill-sampled.cfp", &one_translation_cfp(1.0)),
    ]);
    tree.file("GameData/Animation/Animation.far", &archive)
        // The registry's path is searched first for a registry clip, but
        // an index clip's samples are looked up on the index's path
        // (0x5972a2 on the clip's path list, 0x59fc48).
        .file(
            "Downloads/Plain/xskill-sampled.cfp",
            &one_translation_cfp(2.0),
        )
        .file("Downloads/Pets/Pets.ndx", b"")
        .file(
            "Downloads/Pets/pets.bcf",
            &clip_bcf("a2o-pets-sampled", "xskill-pets-sampled", 1),
        )
        .file(
            "Downloads/Pets/xskill-pets-sampled.cfp",
            &one_translation_cfp(3.0),
        )
        .file(
            "GameData/Skins/xskill-pets-sampled.cfp",
            &one_translation_cfp(4.0),
        )
        // A registry clip still takes the registry's sample first.
        .file(
            "Downloads/Plain/registry.bcf",
            &clip_bcf("a2o-registry", "xskill-registry", 1),
        )
        .file(
            "Downloads/Plain/xskill-registry.cfp",
            &one_translation_cfp(5.0),
        )
        .file(
            "Downloads/Pets/xskill-registry.cfp",
            &one_translation_cfp(6.0),
        );

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(first_x(&animations, "a2o-sampled"), 1.0);
    assert_eq!(first_x(&animations, "a2o-pets-sampled"), 3.0);
    assert_eq!(first_x(&animations, "a2o-registry"), 5.0);
}

#[test]
fn a_registry_file_name_is_read_from_its_first_folder_only() {
    let tree = Tree::new("cc-animations-registry-dedup");
    base_install(&tree);
    // 0x5c11d6: `dup.bcf` in two registry folders is read from the first.
    // `GameData/Skins` is a base person folder no object mount holds.
    tree.file("GameData/Skins/dup.bcf", &clip_bcf("a2o-first", "first", 0))
        .file("Downloads/dup.bcf", &clip_bcf("a2o-second", "second", 0))
        .file("Downloads/own.bcf", &clip_bcf("a2o-own", "own", 0));
    for skill in ["first", "second", "own"] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }

    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-first"), "first");
    assert_eq!(skill_of(&animations, "a2o-own"), "own");
    assert!(animations.clip("a2o-second").is_err());
}

#[test]
fn a_registry_clip_and_an_index_clip_of_one_skill_keep_their_own_samples() {
    let tree = Tree::new("cc-animations-shared-skill");
    base_install(&tree);
    let archive = far(&[
        ("index.bcf", &clip_bcf("a2o-index", "xskill-shared", 1)),
        ("xskill-shared.cfp", &one_translation_cfp(2.0)),
    ]);
    tree.file("GameData/Animation/Animation.far", &archive)
        .file(
            "Downloads/Plain/registry.bcf",
            &clip_bcf("a2o-registry", "xskill-shared", 1),
        )
        .file(
            "Downloads/Plain/xskill-shared.cfp",
            &one_translation_cfp(1.0),
        );
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    // Decoded samples are cached; either order of asking gives each clip
    // the samples of its own path.
    for order in [["a2o-registry", "a2o-index"], ["a2o-index", "a2o-registry"]] {
        let animations = Animations::load(&install, &index).unwrap();
        for clip in order {
            let want = if clip == "a2o-registry" { 1.0 } else { 2.0 };
            assert_eq!(first_x(&animations, clip), want, "{order:?}");
        }
    }
}

#[test]
fn a_numbered_registry_file_is_read_as_the_registry_opens_it() {
    let tree = Tree::new("cc-animations-numbered-bcf");
    base_install(&tree);
    // 0x5c11d6 lists `_<id>_name.bcf` under its name and ID; 0x5c1f62
    // opens the plain twin of its folder first, then `_<decimal id>_name`,
    // and leaves out a file it cannot open either way.
    tree.file(
        "Downloads/A/_5_twin.bcf",
        &clip_bcf("a2o-numbered-twin", "twin-numbered", 0),
    )
    .file("Downloads/A/twin.bcf", &clip_bcf("a2o-twin", "twin", 0))
    .file("Downloads/B/_7_solo.bcf", &clip_bcf("a2o-solo", "solo", 0))
    // `_007_` is ID 7, opened as `_7_pad.bcf`, which is not there.
    .file("Downloads/C/_007_pad.bcf", &clip_bcf("a2o-pad", "pad", 0))
    .file("Downloads/C/plain.bcf", &clip_bcf("a2o-plain", "plain", 0))
    // ID -2147483648 drops the prefix from both names 0x5c1f62 tries
    // (0x5c200d), so with no `least.bcf` nothing is read.
    .file(
        "Downloads/D/_-2147483648_least.bcf",
        &clip_bcf("a2o-least", "least", 0),
    );
    for skill in ["twin-numbered", "twin", "solo", "pad", "plain", "least"] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-twin"), "twin");
    assert_eq!(skill_of(&animations, "a2o-solo"), "solo");
    assert_eq!(skill_of(&animations, "a2o-plain"), "plain");
    assert!(animations.clip("a2o-numbered-twin").is_err());
    assert!(animations.clip("a2o-pad").is_err());
    assert!(animations.clip("a2o-least").is_err());
    assert!(
        animations.diagnostics().is_empty(),
        "{:?}",
        animations.diagnostics()
    );
}

#[test]
fn a_numbered_registry_file_listed_first_holds_its_listing_though_it_opens_nothing() {
    let tree = Tree::new("cc-animations-numbered-order");
    base_install(&tree);
    // Both folders are providers (0x43bdc5, in scan order P, Q); the
    // registry's path takes them in reverse, so it lists Q's `_007_late`
    // first. That entry opens nothing (`_7_late.bcf` is not in Q), and P's
    // `_7_late.bcf`, listed alike, is never listed, though the walk meets
    // it first.
    tree.file(
        "Downloads/P/Pa.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00c0))]),
    )
    .file(
        "Downloads/Q/Qa.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00c1))]),
    )
    .file(
        "Downloads/P/_7_late.bcf",
        &clip_bcf("a2o-late-p", "late", 0),
    )
    .file(
        "Downloads/Q/_007_late.bcf",
        &clip_bcf("a2o-late-q", "late", 0),
    )
    .file("Downloads/late.cfp", b"");
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert!(animations.clip("a2o-late-p").is_err());
    assert!(animations.clip("a2o-late-q").is_err());
    assert!(
        animations.diagnostics().is_empty(),
        "{:?}",
        animations.diagnostics()
    );
}

#[test]
fn a_numbered_registry_file_reads_its_twin_at_the_numbered_place() {
    let tree = Tree::new("cc-animations-numbered-twin-place");
    base_install(&tree);
    // Providers P, Q and R (0x43bdc5); the registry's path reads Q, R, P.
    // Q's `twin.bcf` takes the plain listing, so R's `twin.bcf` is read
    // only when R's `_5_twin.bcf` opens it (0x5c1f62): at the numbered
    // entry's place, before P. Of the two definitions of `a2o-shared`, R's
    // is read first and kept (0x59ed2c).
    for (folder, guid) in [("P", 0x5555_00d0), ("Q", 0x5555_00d1), ("R", 0x5555_00d2)] {
        tree.file(
            &format!("Downloads/{folder}/{folder}a.iff"),
            &iff(&[(b"OBJD", 128, &objd(guid))]),
        );
    }
    tree.file("Downloads/Q/twin.bcf", &clip_bcf("a2o-held", "held", 0))
        .file(
            "Downloads/R/_5_twin.bcf",
            &clip_bcf("a2o-numbered", "numbered", 0),
        )
        .file("Downloads/R/twin.bcf", &clip_bcf("a2o-shared", "r", 0))
        .file("Downloads/P/rival.bcf", &clip_bcf("a2o-shared", "p", 0));
    for skill in ["held", "numbered", "r", "p"] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-held"), "held");
    assert!(animations.clip("a2o-numbered").is_err());
    assert_eq!(skill_of(&animations, "a2o-shared"), "r");
    assert!(
        animations.diagnostics().is_empty(),
        "{:?}",
        animations.diagnostics()
    );
}

#[test]
fn download_folders_sharing_a_file_name_read_it_from_the_first() {
    let tree = Tree::new("cc-animations-download-dedup");
    base_install(&tree);
    tree.file("Downloads/A/dup.bcf", &clip_bcf("a2o-in-a", "in-a", 0))
        .file("Downloads/B/dup.bcf", &clip_bcf("a2o-in-b", "in-b", 0))
        .file("Downloads/A/in-a.cfp", b"")
        .file("Downloads/B/in-b.cfp", b"");
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-in-a"), "in-a");
    assert!(animations.clip("a2o-in-b").is_err());
}

#[test]
fn download_folders_sharing_a_file_name_read_it_in_the_walk_order() {
    let tree = Tree::new("cc-animations-download-walk");
    base_install(&tree);
    // The walk sorts upper-cased names: `ZED` before `_ALT`, though `_alt`
    // sorts before `zed`.
    tree.file(
        "Downloads/Zed/dup.bcf",
        &clip_bcf("a2o-in-zed", "in-zed", 0),
    )
    .file(
        "Downloads/_Alt/dup.bcf",
        &clip_bcf("a2o-in-alt", "in-alt", 0),
    )
    .file("Downloads/Zed/in-zed.cfp", b"")
    .file("Downloads/_Alt/in-alt.cfp", b"");
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-in-zed"), "in-zed");
    assert!(animations.clip("a2o-in-alt").is_err());
}

#[test]
fn archives_of_one_folder_sharing_a_file_name_read_it_from_the_first() {
    let tree = Tree::new("cc-animations-download-archives");
    base_install(&tree);
    tree.file(
        "Downloads/Pack/b.far",
        &far(&[("dup.bcf", &clip_bcf("a2o-in-b", "in-b", 0))]),
    )
    .file(
        "Downloads/Pack/a.far",
        &far(&[("dup.bcf", &clip_bcf("a2o-in-a", "in-a", 0))]),
    )
    .file("Downloads/Pack/in-a.cfp", b"")
    .file("Downloads/Pack/in-b.cfp", b"");
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-in-a"), "in-a");
    assert!(animations.clip("a2o-in-b").is_err());
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_under_a_base_person_folder_is_not_listed() {
    use std::os::unix::fs::PermissionsExt;
    let tree = Tree::new("cc-animations-base-unreadable");
    base_install(&tree);
    tree.file(
        "GameData/Skins/walk.bcf",
        &clip_bcf("a2o-walk", "xskill-walk", 1),
    )
    .file("GameData/Skins/xskill-walk.cfp", &one_translation_cfp(1.0))
    .file("GameData/Skins/old/old.bcf", b"");
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let old = tree.0.join("GameData/Skins/old");
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o000)).unwrap();
    let animations = Animations::load(&install, &index);
    std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
    let animations = animations.unwrap();
    assert_eq!(first_x(&animations, "a2o-walk"), 1.0);
    assert!(animations.diagnostics().is_empty());
}

#[test]
fn a_folder_under_a_base_person_folder_is_not_read() {
    let tree = Tree::new("cc-animations-base-subfolder");
    base_install(&tree);
    // The registry reads `GameData/Skins` itself, not `GameData/Skins/old`.
    tree.file(
        "GameData/Skins/walk.bcf",
        &clip_bcf("a2o-walk", "xskill-walk", 1),
    )
    .file("GameData/Skins/xskill-walk.cfp", &one_translation_cfp(1.0))
    .file(
        "GameData/Skins/old/xskill-walk.cfp",
        &one_translation_cfp(9.0),
    )
    .file(
        "GameData/Skins/old/old.bcf",
        &clip_bcf("a2o-old", "xskill-walk", 1),
    );
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(first_x(&animations, "a2o-walk"), 1.0);
    assert!(animations.clip("a2o-old").is_err());
}

fn has_suit(wardrobe: &ImportWardrobe, name: &[u8]) -> bool {
    wardrobe
        .suits()
        .iter()
        .any(|s| s.eq_ignore_ascii_case(name))
}

#[test]
fn a_download_file_the_object_cache_does_not_open_as_itself_adds_no_provider() {
    // 0x43bdc5 lists the folders of the download files that registered a
    // definition, and registering goes through the object cache
    // (0x43b89c → 0x43e44b): a file whose name the cache holds, or cannot
    // open, registers nothing. `<name>.iff.iff` registers its sibling's.
    let tree = Tree::new("cc-cached-provider");
    base_install(&tree);
    let mut passed_over = objd(0x5555_00b5);
    passed_over[0x20] = 1;
    tree.file(
        "GameData/Objects/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b0))]),
    )
    .file(
        "GameData/Objects/Rug.iff",
        &iff(&[(b"OBJD", 128, &passed_over)]),
    )
    .file(
        "Downloads/a/chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b1))]),
    )
    .file("Downloads/a/b500mafit_cc.cmx", &minimal_cmx("b500mafit_cc"))
    .file(
        "Downloads/b/Lamp.v2.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b2))]),
    )
    .file("Downloads/b/b501mafit_cc.cmx", &minimal_cmx("b501mafit_cc"))
    .file(
        "Downloads/c/Desk.iff.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b3))]),
    )
    .file(
        "Downloads/c/Desk.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b4))]),
    )
    .file("Downloads/c/b502mafit_cc.cmx", &minimal_cmx("b502mafit_cc"))
    .file(
        "Downloads/d/Sofa.iff.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b6))]),
    )
    .file("Downloads/d/b503mafit_cc.cmx", &minimal_cmx("b503mafit_cc"))
    .file(
        "Downloads/e/Bed.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b7))]),
    )
    .file("Downloads/e/b504mafit_cc.cmx", &minimal_cmx("b504mafit_cc"))
    .file(
        "Downloads/f/rug.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b8))]),
    )
    .file("Downloads/f/b505mafit_cc.cmx", &minimal_cmx("b505mafit_cc"))
    // A shadowed file is never opened, so even a strict load does not
    // read its broken bytes.
    .file("Downloads/g/CHAIR.iff", b"not an iff")
    .file("Downloads/g/b506mafit_cc.cmx", &minimal_cmx("b506mafit_cc"));
    let install = Install::detect(&tree.0).unwrap();
    for wardrobe in [
        ImportWardrobe::load(&install).unwrap(),
        ImportWardrobe::load_lenient(&install).unwrap().0,
    ] {
        // Shadowed by the base game's Chair.iff.
        assert!(!has_suit(&wardrobe, b"b500mafit_cc"));
        // `lamp.v2` has an extension 0x46aff9 refuses.
        assert!(!has_suit(&wardrobe, b"b501mafit_cc"));
        assert!(has_suit(&wardrobe, b"b502mafit_cc"));
        // `sofa.iff` has no sibling to open.
        assert!(!has_suit(&wardrobe, b"b503mafit_cc"));
        assert!(has_suit(&wardrobe, b"b504mafit_cc"));
        // The base game's Rug.iff registered nothing, so it was let go.
        assert!(has_suit(&wardrobe, b"b505mafit_cc"));
        assert!(!has_suit(&wardrobe, b"b506mafit_cc"));
    }
}

#[test]
fn a_download_opened_under_a_key_let_go_is_read() {
    // The base game's Rug.iff registers nothing (its one definition is
    // passed over, 0x43baba..0x43badb), so the cache lets it go (0x43ba46)
    // and opens the download rug.iff as itself (0x465949). A strict load
    // fails on its broken bytes and a lenient one records them, as for any
    // download file read; the shadowed CHAIR.iff is still never opened.
    let tree = Tree::new("cc-released-key-download");
    base_install(&tree);
    let mut passed_over = objd(0x5555_00e0);
    passed_over[0x20] = 1;
    tree.file(
        "GameData/Objects/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00e1))]),
    )
    .file(
        "GameData/Objects/Rug.iff",
        &iff(&[(b"OBJD", 128, &passed_over)]),
    )
    .file("Downloads/f/rug.iff", b"not an iff")
    .file("Downloads/f/b505mafit_cc.cmx", &minimal_cmx("b505mafit_cc"))
    .file("Downloads/g/CHAIR.iff", b"not an iff")
    .file("Downloads/g/b506mafit_cc.cmx", &minimal_cmx("b506mafit_cc"));
    let install = Install::detect(&tree.0).unwrap();
    let Err(error) = ImportWardrobe::load(&install) else {
        panic!("a strict load fails");
    };
    assert!(error.to_string().contains("rug.iff"), "{error}");
    let (wardrobe, diagnostics) = ImportWardrobe::load_lenient(&install).unwrap();
    let broken: Vec<_> = diagnostics.keys().collect();
    assert_eq!(broken.len(), 1, "{diagnostics:?}");
    assert!(
        broken[0].ends_with("Downloads/f/rug.iff"),
        "{diagnostics:?}"
    );
    assert!(!has_suit(&wardrobe, b"b505mafit_cc"));
    assert!(!has_suit(&wardrobe, b"b506mafit_cc"));
}

#[test]
fn two_downloads_of_a_key_let_go_are_not_told_apart() {
    // Which of two download files of one key the scan opens depends on how
    // their folders' names sort, which the cache's replay need not match:
    // neither is taken as opened, so neither broken file is read.
    let tree = Tree::new("cc-released-key-two-downloads");
    base_install(&tree);
    let mut passed_over = objd(0x5555_00e0);
    passed_over[0x20] = 1;
    tree.file(
        "GameData/Objects/Rug.iff",
        &iff(&[(b"OBJD", 128, &passed_over)]),
    )
    .file("Downloads/f/rug.iff", b"not an iff")
    .file("Downloads/h/RUG.iff", b"not an iff either");
    let install = Install::detect(&tree.0).unwrap();
    ImportWardrobe::load(&install).unwrap();
    let (_, diagnostics) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn a_semicolon_in_a_download_folder_name_splits_the_avatar_search_path() {
    // 0x5835ed joins the avatar folders with `;` and 0x5c2f41 splits them
    // again: `.\Downloads\x;Extra\` becomes `.\Downloads\x\` and `.\Extra\`
    // (mounted and scanned), and `y; Extra2` loses the space after its `;`.
    let tree = Tree::new("cc-semicolon-provider");
    base_install(&tree);
    tree.file(
        "Downloads/x;Extra/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a0))]),
    )
    .file(
        "Downloads/x;Extra/b400mafit_cc.cmx",
        &minimal_cmx("b400mafit_cc"),
    )
    // A file of its own name: a second `Chair.iff` would add nothing to
    // the object cache, leaving its folder off the path.
    .file(
        "Downloads/y; Extra2/Sofa.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a1))]),
    )
    .file(
        "Downloads/y; Extra2/b402mafit_cc.cmx",
        &minimal_cmx("b402mafit_cc"),
    )
    .file("Extra/b401mafit_cc.cmx", &minimal_cmx("b401mafit_cc"))
    .file("Extra2/b403mafit_cc.cmx", &minimal_cmx("b403mafit_cc"))
    .file("Unlisted/b404mafit_cc.cmx", &minimal_cmx("b404mafit_cc"));
    let install = Install::detect(&tree.0).unwrap();
    for wardrobe in [
        ImportWardrobe::load(&install).unwrap(),
        ImportWardrobe::load_lenient(&install).unwrap().0,
    ] {
        assert!(!has_suit(&wardrobe, b"b400mafit_cc"));
        assert!(!has_suit(&wardrobe, b"b402mafit_cc"));
        assert!(has_suit(&wardrobe, b"b401mafit_cc"));
        assert!(has_suit(&wardrobe, b"b403mafit_cc"));
        assert!(!has_suit(&wardrobe, b"b404mafit_cc"));
    }
}

#[test]
fn a_semicolon_in_a_download_folder_name_splits_the_person_file_paths() {
    // `Assets` ranks as the search paths do once 0x5c2f41 (library) and
    // 0x41505c (textures) split them: `Downloads/x;Extra` is on no path,
    // and `Extra`, which no source lists, ranks as a download folder.
    let tree = Tree::new("cc-semicolon-assets");
    base_install(&tree);
    tree.file(
        "Downloads/x;Extra/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a4))]),
    )
    .file("Downloads/x;Extra/split.cmx", &minimal_cmx("split"))
    .file("Downloads/x;Extra/split.bmp", &minimal_bmp([1, 2, 3]))
    .file("Extra/piece.cmx", &minimal_cmx("piece"))
    .file("Extra/piece.bmp", &minimal_bmp([4, 5, 6]))
    .file("Unlisted/away.cmx", &minimal_cmx("away"))
    .file(
        "Downloads/Plain/Sofa.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a5))]),
    )
    .file("Downloads/Plain/plain.cmx", &minimal_cmx("plain"));
    let assets = Assets::scan(&tree.0).unwrap();
    assert!(
        assets.diagnostics().is_empty(),
        "{:?}",
        assets.diagnostics()
    );
    let on_path = |name: &str, search: Search| {
        assets
            .find_on_path(name, search)
            .map(|resource| assets.folder(resource))
    };
    assert!(assets.contains("split.cmx"));
    assert_eq!(on_path("split.cmx", Search::Skins), None);
    assert_eq!(on_path("split.bmp", Search::Textures), None);
    assert_eq!(
        on_path("piece.cmx", Search::Skins).as_deref(),
        Some("extra")
    );
    assert_eq!(
        on_path("piece.bmp", Search::Textures).as_deref(),
        Some("extra")
    );
    assert_eq!(
        on_path("plain.cmx", Search::Skins).as_deref(),
        Some("downloads/plain")
    );
    assert!(!assets.contains("away.cmx"));
    assert_eq!(
        assets.rank(Search::Skins, "extra"),
        assets.rank(Search::Skins, "downloads/plain")
    );
    assert_eq!(assets.path_of("extra"), Search::Skins);
}

#[test]
fn a_semicolon_in_an_indexed_download_folder_name_splits_the_index_path() {
    // 0x5844a2 splits the index folders as 0x5842f1 does the others: an
    // indexed `w;Extra3` puts `Extra3` on the index path, whose `.ndx`
    // files are then read; one outside every path is not.
    let tree = Tree::new("cc-semicolon-indexed");
    base_install(&tree);
    tree.file(
        "Downloads/w;Extra3/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a3))]),
    )
    .file("Downloads/w;Extra3/w;Extra3.ndx", b"")
    .file("Unlisted3/bad.ndx", b"not an index");
    let install = Install::detect(&tree.0).unwrap();
    // A `.ndx` that does not decode marks the registry order-dependent.
    let registry = AvatarRegistry::load(&install).unwrap();
    assert!(registry.is_order_independent());
    tree.file("Extra3/bad.ndx", b"not an index");
    let install = Install::detect(&tree.0).unwrap();
    let registry = AvatarRegistry::load(&install).unwrap();
    assert!(!registry.is_order_independent());
}

#[test]
fn an_archive_folder_with_a_dot_part_stays_on_the_search_path() {
    // A member path `pack\.\x` files its folder under a key with a `.`
    // part. Joined and split, the folder comes back as it went in, so it
    // is searched as before rather than refused.
    let tree = Tree::new("cc-dot-part-archive");
    base_install(&tree);
    tree.file(
        "Downloads/Pack.far",
        &far(&[
            (
                "pack\\.\\Chair.iff",
                &iff(&[(b"OBJD", 128, &objd(0x5555_00a4))]),
            ),
            ("pack\\.\\b405mafit_cc.cmx", &minimal_cmx("b405mafit_cc")),
        ]),
    );
    let install = Install::detect(&tree.0).unwrap();
    let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(has_suit(&wardrobe, b"b405mafit_cc"));
}

#[test]
fn a_split_piece_already_mounted_is_searched_as_it_is() {
    // `pack\.\;Split` splits into the archive folder `pack\.\`, mounted
    // already (with its `.` part), and the new folder `Split`.
    let tree = Tree::new("cc-semicolon-mounted-piece");
    base_install(&tree);
    tree.file(
        "Downloads/Pack.far",
        &far(&[
            ("pack\\.\\b407mafit_cc.cmx", &minimal_cmx("b407mafit_cc")),
            (
                "pack\\.\\;Split\\Chair.iff",
                &iff(&[(b"OBJD", 128, &objd(0x5555_00a5))]),
            ),
        ]),
    )
    .file("Split/b408mafit_cc.cmx", &minimal_cmx("b408mafit_cc"));
    let install = Install::detect(&tree.0).unwrap();
    let (wardrobe, errors) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(has_suit(&wardrobe, b"b407mafit_cc"));
    assert!(has_suit(&wardrobe, b"b408mafit_cc"));
}

#[test]
fn a_split_piece_outside_windows_1252_is_found_by_a_lenient_load() {
    // A lenient mount keys a name outside Windows-1252 by its UTF-8 bytes;
    // the piece after the `;` is found on disk under that same name.
    let tree = Tree::new("cc-semicolon-utf8-piece");
    base_install(&tree);
    tree.file(
        "Downloads/x;Extra\u{65e5}\u{672c}/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a6))]),
    )
    .file(
        "Extra\u{65e5}\u{672c}/b406mafit_cc.cmx",
        &minimal_cmx("b406mafit_cc"),
    );
    let install = Install::detect(&tree.0).unwrap();
    let (wardrobe, _) = ImportWardrobe::load_lenient(&install).unwrap();
    assert!(has_suit(&wardrobe, b"b406mafit_cc"));
}

#[test]
fn a_download_folder_name_ending_in_a_semicolon_is_refused() {
    // `.\Downloads\z;\` splits into `.\Downloads\z\` and `\`, which
    // normalizes to `.\\`: a folder with an empty part, which the port
    // cannot mount.
    let tree = Tree::new("cc-semicolon-tail");
    base_install(&tree);
    tree.file(
        "Downloads/z;/Chair.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00a2))]),
    );
    let install = Install::detect(&tree.0).unwrap();
    let error = ImportWardrobe::load(&install).unwrap_err().to_string();
    assert!(error.contains("search path"), "{error}");
    assert!(AvatarRegistry::load(&install).is_err());
}

/// An animation file of the clips `(name, skill)`, in order.
fn clips_bcf(clips: &[(&str, &str)]) -> Vec<u8> {
    let mut bcf = Vec::new();
    bcf.extend(0u32.to_le_bytes()); // 0 skeletons
    bcf.extend(0u32.to_le_bytes()); // 0 appearances
    bcf.extend((clips.len() as u32).to_le_bytes());
    for (name, skill) in clips {
        // Each clip of `minimal_anim_bcf`, without its three counts.
        bcf.extend_from_slice(&minimal_anim_bcf(name, skill)[12..]);
    }
    bcf
}

#[test]
fn a_clip_one_file_defines_twice_keeps_its_first_definition() {
    // 0x59ed2c destroys a clip read under a name the library holds.
    let tree = Tree::new("cc-animations-twice-in-a-file");
    base_install(&tree);
    tree.file(
        "Downloads/Twice/twice.bcf",
        &clips_bcf(&[("a2o-twice", "from-first"), ("a2o-twice", "from-second")]),
    );
    for skill in ["from-first", "from-second"] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-twice"), "from-first");
}

#[test]
fn download_folders_defining_a_clip_differently_keep_the_one_read_first() {
    // Download folders share a rank. The registry pass reads its path's
    // folders in order, the providers in reverse of the order the
    // `Downloads` scan meets them (0x5842a5), and each folder's files in
    // its file map's order (0x5c1a7d), keeping the first definition of a
    // name (0x59ed2c). The scan meets `e` (bucket 91 of 193) before `f`
    // (bucket 100), so `F` is read first, though `E` sorts first.
    let tree = Tree::new("cc-animations-download-tie");
    base_install(&tree);
    tree.file(
        "Downloads/E/ChairE.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b0))]),
    )
    .file(
        "Downloads/F/ChairF.iff",
        &iff(&[(b"OBJD", 128, &objd(0x5555_00b1))]),
    )
    .file("Downloads/E/e.bcf", &clip_bcf("a2o-tie", "from-e", 0))
    .file("Downloads/F/f.bcf", &clip_bcf("a2o-tie", "from-f", 0))
    // Two files of one folder: `zulu.bcf` (bucket 74) is listed before
    // `alpha.bcf` (bucket 109).
    .file(
        "Downloads/E/alpha.bcf",
        &clip_bcf("a2o-pair", "from-alpha", 0),
    )
    .file(
        "Downloads/E/zulu.bcf",
        &clip_bcf("a2o-pair", "from-zulu", 0),
    )
    // A folder with no object is on neither path, so its files are not
    // read.
    .file("Downloads/C/c.bcf", &clip_bcf("a2o-off", "from-c", 0))
    .file("Downloads/E/e2.bcf", &clip_bcf("a2o-off", "from-e", 0))
    // Of a file name two folders hold, only the first folder's is read
    // (0x5c11d6): `F`'s `shared.bcf`, so `E`'s defines nothing, and the
    // clip `F`'s defines ties with `E/other.bcf`, read after it.
    .file(
        "Downloads/F/shared.bcf",
        &clip_bcf("a2o-shared", "from-f", 0),
    )
    .file(
        "Downloads/E/shared.bcf",
        &clip_bcf("a2o-unread", "from-e", 0),
    )
    .file(
        "Downloads/E/other.bcf",
        &clip_bcf("a2o-shared", "from-other", 0),
    );
    for skill in [
        "from-e",
        "from-f",
        "from-c",
        "from-alpha",
        "from-zulu",
        "from-other",
    ] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    assert_eq!(skill_of(&animations, "a2o-tie"), "from-f");
    assert_eq!(skill_of(&animations, "a2o-pair"), "from-zulu");
    assert_eq!(skill_of(&animations, "a2o-off"), "from-e");
    assert_eq!(skill_of(&animations, "a2o-shared"), "from-f");
    assert!(animations.clip("a2o-unread").is_err());
}

#[test]
fn a_semicolon_in_a_download_folder_name_splits_the_library_paths() {
    // 0x5842f1 and 0x5844a2 split the registry's and the index's path
    // lists at `;` (0x5c2f41): `x;Extra` puts `Downloads/x` and `Extra`
    // on the registry's path instead of itself, and an indexed `w;Extra3`
    // puts `Extra3` on the index's path, after `GameData/Animation`.
    let tree = Tree::new("cc-animations-semicolon");
    base_install(&tree);
    let archive = far(&[
        ("extra.bcf", &clip_bcf("a2o-extra", "from-animation", 0)),
        ("semi.bcf", &clip_bcf("a2o-semi", "from-animation", 0)),
        ("index.bcf", &clip_bcf("a2o-index", "from-animation", 0)),
        ("windex.bcf", &clip_bcf("a2o-windex", "from-animation", 0)),
    ]);
    tree.file("GameData/Animation/Animation.far", &archive)
        .file(
            "Downloads/x;Extra/ChairX.iff",
            &iff(&[(b"OBJD", 128, &objd(0x5555_00b2))]),
        )
        .file(
            "Downloads/x;Extra/semi.bcf",
            &clip_bcf("a2o-semi", "from-semi", 0),
        )
        .file("Extra/extra.bcf", &clip_bcf("a2o-extra", "from-extra", 0))
        .file(
            "Downloads/w;Extra3/ChairW.iff",
            &iff(&[(b"OBJD", 128, &objd(0x5555_00b3))]),
        )
        .file("Downloads/w;Extra3/w;Extra3.ndx", b"")
        .file("Extra3/index.bcf", &clip_bcf("a2o-index", "from-extra3", 0))
        .file("Extra3/only.bcf", &clip_bcf("a2o-only", "from-extra3", 0))
        // `w;Extra3` also puts `Downloads/w` on the index's path only,
        // though `w` holds no index of its own.
        .file("Downloads/w/w.bcf", &clip_bcf("a2o-windex", "from-w", 0));
    for skill in [
        "from-animation",
        "from-semi",
        "from-extra",
        "from-extra3",
        "from-w",
    ] {
        tree.file(&format!("Downloads/{skill}.cfp"), b"");
    }
    let install = Install::detect(&tree.0).unwrap();
    let index = Index::build(&install).unwrap();
    let animations = Animations::load(&install, &index).unwrap();
    // The registry's piece is read before `GameData/Animation` ...
    assert_eq!(skill_of(&animations, "a2o-extra"), "from-extra");
    // ... the index's piece after it, and read.
    assert_eq!(skill_of(&animations, "a2o-index"), "from-animation");
    assert_eq!(skill_of(&animations, "a2o-only"), "from-extra3");
    assert_eq!(skill_of(&animations, "a2o-windex"), "from-animation");
    // The folder itself is on neither path, so a definition there that
    // differs from one on a path is refused.
    let refused = animations.clip("a2o-semi").unwrap_err().to_string();
    assert!(refused.contains("defined differently"), "{refused}");
    assert!(
        animations.diagnostics().is_empty(),
        "{:?}",
        animations.diagnostics()
    );
}
