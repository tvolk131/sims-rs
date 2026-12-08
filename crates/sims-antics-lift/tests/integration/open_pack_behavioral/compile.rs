//! Compiling `open-pack/` from disk, `check`, spec coverage, and filename collisions.

use super::*;
use crate::common::assert_contains_all;

#[test]
fn open_pack_compiles_from_disk_and_all_chunks_and_sprites_validate_without_clipping() {
    let pack = compiled_open_pack();
    assert_eq!(pack.name, "Open Starter Pack");
    assert_eq!(pack.archive_name, "open-pack.far");
    assert_eq!(pack.objects.len(), 27);

    // Determinism check: compiling twice yields bit-identical FAR and WAV bytes.
    let pack2 = compile_pack_dir(&open_pack_dir()).expect("second compile failed");
    assert_eq!(pack.far_bytes, pack2.far_bytes);
    assert_eq!(pack.sounds_wav, pack2.sounds_wav);

    let manifest_off =
        far::manifest_offset(&pack.far_bytes[..16], pack.far_bytes.len() as u64).unwrap();
    let dir_len = far::directory_len(manifest_off, pack.far_bytes.len() as u64).unwrap();
    let dir = far::directory(
        &pack.far_bytes[manifest_off as usize..manifest_off as usize + dir_len],
        pack.far_bytes.len() as u64,
    )
    .unwrap();
    assert_eq!(dir.len(), 27);

    for (member, entry) in pack.objects.iter().zip(&dir) {
        assert_eq!(entry.name, member.iff_name);
        assert!(entry.within_payload(manifest_off));
        let slice =
            &pack.far_bytes[entry.offset as usize..(entry.offset + entry.stored_size) as usize];
        let iff = Iff::parse(slice.to_vec()).expect("IFF parse failed");
        assert!(
            iff.map_error().is_none(),
            "IFF rsmp error in {}",
            member.slug
        );

        // OBJD + OBJf for every definition, and every referenced DGRP exists!
        let objds: Vec<_> = iff.all(b"OBJD").collect();
        assert!(!objds.is_empty());
        for objd_chunk in objds {
            let parsed = ObjectDefinition::parse(iff.data(objd_chunk)).unwrap();
            assert!(parsed.guid >= 0x7F00_0001);
            let objf_chunk = iff
                .get(b"OBJf", objd_chunk.id)
                .expect("missing matching OBJf for OBJD");
            let objf = ObjectFunctions::parse(iff.data(objf_chunk)).unwrap();
            assert!(objf.entries.len() >= 2);
            if parsed.graphic != 0 {
                assert!(
                    iff.get(b"DGRP", parsed.graphic).is_some(),
                    "{} OBJD #{} references missing DGRP #{}",
                    member.slug,
                    objd_chunk.id,
                    parsed.graphic
                );
            }
        }

        // Verify double bed emits distinct left/right tile DGRPs (101 & 102) in addition to master (100).
        if member.slug == "open-double-bed" {
            assert!(iff.get(b"DGRP", 100).is_some());
            assert!(iff.get(b"DGRP", 101).is_some());
            assert!(iff.get(b"DGRP", 102).is_some());
        }

        // CTSS
        let ctss_chunk = iff.get(b"CTSS", 2000).expect("missing CTSS #2000");
        let ctss = StringTable::parse(iff.data(ctss_chunk)).unwrap();
        assert_eq!(ctss.get(0, 1), Some(member.object.name.as_str()));

        // TTAB + TTAs + SLOT
        let ttab_chunk = iff.get(b"TTAB", 128).expect("missing TTAB #128");
        let ttab = InteractionTable::parse(iff.data(ttab_chunk)).unwrap();
        let ttas_chunk = iff.get(b"TTAs", 128).expect("missing TTAs #128");
        let ttas = StringTable::parse(iff.data(ttas_chunk)).unwrap();
        assert_eq!(ttab.interactions.len(), ttas.entries.len());

        let slot_chunk = iff.get(b"SLOT", 128).expect("missing SLOT #128");
        let slots = Slots::parse(iff.data(slot_chunk)).unwrap();
        // A window has no interactions, and so nowhere a Sim stands to use it.
        assert_eq!(
            slots.entries.is_empty(),
            member.slug == "open-window",
            "SLOT entries for {}",
            member.slug
        );

        // Validate EVERY emitted PALT + SPR2 + DGRP across all 12 views (4 rotations * 3 zooms),
        // AND verify ZERO border-pixel clipping on every rendered sprite (including tall Fridge/Shower)!
        for dgrp_chunk in iff.all(b"DGRP") {
            let palt = Palette::parse(iff.data(iff.get(b"PALT", dgrp_chunk.id).unwrap())).unwrap();
            assert!(palt.0.len() >= 4);
            let spr2 =
                SpriteSet::parse(iff.data(iff.get(b"SPR2", dgrp_chunk.id).unwrap())).unwrap();
            assert_eq!(spr2.frames.len(), 12);
            let dgrp = DrawGroup::parse(iff.data(dgrp_chunk)).unwrap();
            assert_eq!(dgrp.views.len(), 12);
            for (v_idx, view) in dgrp.views.iter().enumerate() {
                let rendered = render(&iff, view).expect("DGRP view render failed");
                assert!(rendered.width > 0 && rendered.height > 0);
                // Top and bottom rows of the canvas must remain transparent (no vertical clipping).
                let w = rendered.width as usize;
                let h = rendered.height as usize;
                for x in 0..w {
                    let top_alpha = rendered.rgba[x * 4 + 3];
                    let bot_alpha = rendered.rgba[((h - 1) * w + x) * 4 + 3];
                    assert_eq!(
                        top_alpha, 0,
                        "{} DGRP #{} view {v_idx} clipped top row at x={x}",
                        member.slug, dgrp_chunk.id
                    );
                    assert_eq!(
                        bot_alpha, 0,
                        "{} DGRP #{} view {v_idx} clipped bottom row at x={x}",
                        member.slug, dgrp_chunk.id
                    );
                }
            }
        }

        for chunk in iff.all(b"BHAV") {
            Behavior::parse(iff.data(chunk)).expect("BHAV parse failed");
        }
        for chunk in iff.all(b"BCON") {
            constants(iff.data(chunk)).expect("BCON parse failed");
        }
        for chunk in iff.all(b"STR#") {
            StringTable::parse(iff.data(chunk)).expect("STR# parse failed");
        }
    }

    assert!(pack.sounds_wav.len() >= 12);
    for (name, wav) in &pack.sounds_wav {
        assert!(wav.len() > 44, "WAV '{name}' too small");
        assert_eq!(&wav[..4], b"RIFF", "WAV '{name}' missing RIFF");
        assert_eq!(&wav[8..12], b"WAVE", "WAV '{name}' missing WAVE");
    }
}

#[test]
fn cli_check_validates_on_disk_open_pack() {
    let bin = env!("CARGO_BIN_EXE_sims-antics");
    let output = std::process::Command::new(bin)
        .arg("check")
        .arg(open_pack_dir())
        .output()
        .expect("failed to execute sims-antics CLI");
    assert!(
        output.status.success(),
        "sims-antics check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_contains_all(&stdout, &["Open Starter Pack", "27 objects"]);
}

#[test]
fn every_open_pack_object_has_a_behavioral_spec() {
    let pack = open_pack_dir();
    let manifest = sims_antics::manifest::PackManifest::parse(
        &std::fs::read_to_string(pack.join("pack.toml")).unwrap(),
    )
    .expect("pack.toml parses");
    assert_eq!(manifest.objects.len(), 27, "{:?}", manifest.objects);
    let tests = pack.join("tests");
    for object in &manifest.objects {
        let source = pack.join("objects").join(format!("{object}.antics"));
        let source = source
            .canonicalize()
            .unwrap_or_else(|e| panic!("{object}: {}: {e}", source.display()));
        let spec = tests.join(format!("{object}.test.toml"));
        let text = std::fs::read_to_string(&spec)
            .unwrap_or_else(|e| panic!("{object} has no spec at {}: {e}", spec.display()));
        let file = sims_antics_verify::test_runner::TestFile::parse(&text, &tests)
            .unwrap_or_else(|e| panic!("{}: {e}", spec.display()));
        let subject = file.subject.path().canonicalize().unwrap_or_else(|e| {
            panic!(
                "{}: subject {}: {e}",
                spec.display(),
                file.subject.path().display()
            )
        });
        assert_eq!(subject, source, "{} does not test {object}", spec.display());
        assert!(!file.cases.is_empty(), "{} has no case", spec.display());
    }
}

#[test]
fn pack_compiler_rejects_normalized_filename_collisions_and_symlink_escapes() {
    let unique = format!("sims-antics-sec-test-{}", std::process::id());
    let root = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&root);

    // 1. Normalized filename collision: `foo-bar` vs `foo_bar` both map to `foo_bar.iff`.
    let collide_pack = root.join("collide-pack");
    std::fs::create_dir_all(collide_pack.join("objects/foo-bar")).unwrap();
    std::fs::create_dir_all(collide_pack.join("objects/foo_bar")).unwrap();
    std::fs::write(
        collide_pack.join("pack.toml"),
        "[pack]\nname = \"Collide\"\narchive = \"collide.far\"\nobjects = [\"foo-bar\", \"foo_bar\"]\n",
    )
    .unwrap();
    std::fs::write(
        collide_pack.join("objects/foo-bar/object.toml"),
        "[object]\nname = \"A\"\nguid = 0x7F00_1001\n",
    )
    .unwrap();
    std::fs::write(
        collide_pack.join("objects/foo-bar/behavior.antics"),
        "tree 4096 \"Init\" { return true; }\n",
    )
    .unwrap();
    std::fs::write(
        collide_pack.join("objects/foo_bar/object.toml"),
        "[object]\nname = \"B\"\nguid = 0x7F00_1002\n",
    )
    .unwrap();
    std::fs::write(
        collide_pack.join("objects/foo_bar/behavior.antics"),
        "tree 4096 \"Init\" { return true; }\n",
    )
    .unwrap();
    let err =
        compile_pack_dir(&collide_pack).expect_err("expected normalized filename collision error");
    assert!(err.to_string().contains("foo_bar.iff"));

    // 2. Unix symlink escape in pack input and CLI build output.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let outside = root.join("outside.antics");
        std::fs::write(&outside, "tree 4096 \"Init\" { return true; }\n").unwrap();

        let sym_pack = root.join("sym-pack");
        std::fs::create_dir_all(sym_pack.join("objects/esc")).unwrap();
        std::fs::write(
            sym_pack.join("pack.toml"),
            "[pack]\nname = \"Sym\"\narchive = \"sym.far\"\nobjects = [\"esc\"]\n",
        )
        .unwrap();
        std::fs::write(
            sym_pack.join("objects/esc/object.toml"),
            "[object]\nname = \"Esc\"\nguid = 0x7F00_1003\nscripts = [\"behavior.antics\"]\n",
        )
        .unwrap();
        symlink(&outside, sym_pack.join("objects/esc/behavior.antics")).unwrap();
        assert!(
            compile_pack_dir(&sym_pack).is_err(),
            "expected symlinked script outside pack root to be rejected"
        );

        let outside_dir = root.join("outside-obj-dir");
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(
            outside_dir.join("object.toml"),
            "[object]\nname = \"EscDir\"\nguid = 0x7F00_1004\n",
        )
        .unwrap();
        let sym_dir_pack = root.join("sym-dir-pack");
        std::fs::create_dir_all(sym_dir_pack.join("objects")).unwrap();
        std::fs::write(
            sym_dir_pack.join("pack.toml"),
            "[pack]\nname = \"SymDir\"\narchive = \"sym_dir.far\"\nobjects = [\"esc\"]\n",
        )
        .unwrap();
        symlink(&outside_dir, sym_dir_pack.join("objects/esc")).unwrap();
        assert!(
            compile_pack_dir(&sym_dir_pack).is_err(),
            "expected symlinked object directory outside pack root to be rejected"
        );

        let out_dir = root.join("build-out");
        let outside_far = root.join("outside.far");
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(&outside_far, b"sentinel").unwrap();
        symlink(&outside_far, out_dir.join("open-pack.far")).unwrap();
        let bin = env!("CARGO_BIN_EXE_sims-antics");
        let output = std::process::Command::new(bin)
            .args(["build"])
            .arg(open_pack_dir())
            .args(["--out"])
            .arg(&out_dir)
            .output()
            .expect("failed to execute sims-antics CLI");
        assert!(
            !output.status.success(),
            "CLI build should reject pre-existing output symlink"
        );
        assert_eq!(std::fs::read(&outside_far).unwrap(), b"sentinel");

        // Symlinked ancestor directory under `--out` must also be rejected!
        let outside_target_dir = root.join("outside-target-dir");
        std::fs::create_dir_all(&outside_target_dir).unwrap();
        let sym_ancestor = root.join("sym-ancestor");
        symlink(&outside_target_dir, &sym_ancestor).unwrap();
        let nested_out = sym_ancestor.join("nested-out");
        let output_ancestor = std::process::Command::new(bin)
            .args(["build"])
            .arg(open_pack_dir())
            .args(["--out"])
            .arg(&nested_out)
            .output()
            .expect("failed to execute sims-antics CLI");
        assert!(
            !output_ancestor.status.success(),
            "CLI build should reject symlinked ancestor directory under --out"
        );
        assert!(!outside_target_dir.join("nested-out").exists());

        // Normal clean `--out` directory succeeds and writes open-pack.far, objects/, sounds/.
        let clean_out = root.join("clean-out/sub");
        let output_ok = std::process::Command::new(bin)
            .args(["build"])
            .arg(open_pack_dir())
            .args(["--out"])
            .arg(&clean_out)
            .output()
            .expect("failed to execute sims-antics CLI");
        assert!(
            output_ok.status.success(),
            "clean CLI build failed: {}",
            String::from_utf8_lossy(&output_ok.stderr)
        );
        assert!(clean_out.join("open-pack.far").is_file());
        assert!(clean_out.join("objects/open_double_bed.iff").is_file());
    }

    let _ = std::fs::remove_dir_all(&root);
}
