//! Clean-room custom-content resilience and malformed-asset tests for
//! `sims-content`. Synthetic fixtures only; temporary directories auto-clean
//! on drop.

use crate::common::{Tree, far, iff, objd};
use sims_content::ui_graphics::{TABLES, US_ENGLISH, UiGraphics};
use sims_content::{
    Animations, Assets, AvatarRegistry, Catalog, ImportWardrobe, Index, Install, Neighborhood,
    SurfaceCatalog, SurfaceKind, Surfaces,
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
