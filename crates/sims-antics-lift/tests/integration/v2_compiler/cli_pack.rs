//! The on-disk v2 pack through the CLI: `expand`, `check`, `verify-equiv`, `build` and `lift`.

use super::*;

// ===========================================================================
// 4. On-Disk V2 Pack & CLI Tests (`expand`, `check`, `verify`, `equiv`, `build`, `lift`)
// ===========================================================================

#[test]
fn cli_expand_check_verify_equiv_build_and_lift_air_labels() {
    let tmp = CleanupDir::new("cli-v2");
    let pack_dir = tmp.path().join("proto-pack");
    std::fs::create_dir_all(pack_dir.join("objects")).expect("mkdir objects");

    std::fs::write(
        pack_dir.join("pack.toml"),
        r#"
[pack]
id = "proto_pack"
name = "Proto V2 Pack"
version = "0.1.0"
archive = "proto-pack.far"
objects = ["open-cot", "open-tv", "open-floor-lamp"]
"#,
    )
    .expect("write pack.toml");
    std::fs::write(pack_dir.join("common.antics"), COMMON_HELPERS_V2).expect("write common");
    std::fs::write(pack_dir.join("templates.antics"), REST_TEMPLATE_V2).expect("write templates");
    let cot_path = pack_dir.join("objects/open-cot.antics");
    std::fs::write(&cot_path, CAMP_COT_V2).expect("write open-cot.antics");
    std::fs::write(pack_dir.join("objects/open-tv.antics"), RETRO_TV_V2).expect("write open-tv");
    std::fs::write(
        pack_dir.join("objects/open-floor-lamp.antics"),
        FLOOR_LAMP_V2,
    )
    .expect("write open-floor-lamp");

    // Library API: `compile_v2_pack_dir`, `compile_v2_object_file`, `expand_v2_to_air`
    let compiled_pack = compile_v2_pack_dir(&pack_dir).expect("compile_v2_pack_dir");
    assert_eq!(compiled_pack.objects.len(), 3);
    let pack_report = verify_pack_safety(&compiled_pack).expect("verify_pack_safety");
    assert!(pack_report.is_ok(), "violations: {:?}", pack_report.objects);

    let cot_obj =
        compile_v2_object_file(&cot_path, Some(&pack_dir)).expect("compile_v2_object_file");
    let expanded_air = expand_v2_to_air(&cot_path, Some(&pack_dir)).expect("expand_v2_to_air");
    assert!(expanded_air.contains("bcon 4096"), "{expanded_air}");
    assert!(
        expanded_air.contains("my.person.priority == 0"),
        "{expanded_air}"
    );
    assert!(
        expanded_air.contains("stack.attr[0] := 1;"),
        "{expanded_air}"
    );
    assert!(
        expanded_air.contains("stack.attr[0] := 0;"),
        "{expanded_air}"
    );
    // Lowered `.air` must compile cleanly through `compile_air`!
    let air_mod = compile_air(&expanded_air).expect("expanded .air must compile via compile_air");
    assert_eq!(air_mod.behaviors.len(), cot_obj.behaviors.len());

    // 1. CLI `sims-antics expand` is strictly stdout-only (no files created).
    let cwd = tmp.path().join("cwd");
    std::fs::create_dir_all(&cwd).expect("mkdir cwd");
    let before_cwd = list_dir(&cwd);
    let expand_out = Command::new(cli_bin())
        .current_dir(&cwd)
        .args(["expand"])
        .arg(&cot_path)
        .args(["--pack"])
        .arg(&pack_dir)
        .output()
        .expect("run expand");
    assert!(
        expand_out.status.success(),
        "expand stderr: {}",
        String::from_utf8_lossy(&expand_out.stderr)
    );
    assert_eq!(list_dir(&cwd), before_cwd, "expand must write zero files");
    let stdout_air = String::from_utf8(expand_out.stdout).expect("utf8 stdout");
    assert_eq!(stdout_air, expanded_air);

    // 2. CLI `check` & `verify` on both single v2 file and full v2 pack directory.
    let check_file = Command::new(cli_bin())
        .args(["check"])
        .arg(&cot_path)
        .output()
        .expect("run check file");
    assert!(
        check_file.status.success(),
        "check file stderr: {}",
        String::from_utf8_lossy(&check_file.stderr)
    );
    let check_pack = Command::new(cli_bin())
        .args(["check"])
        .arg(&pack_dir)
        .output()
        .expect("run check pack");
    assert!(
        check_pack.status.success(),
        "check pack stderr: {}",
        String::from_utf8_lossy(&check_pack.stderr)
    );

    let verify_file = Command::new(cli_bin())
        .args(["verify"])
        .arg(&cot_path)
        .output()
        .expect("run verify file");
    assert!(
        verify_file.status.success(),
        "verify file stderr: {}",
        String::from_utf8_lossy(&verify_file.stderr)
    );
    let verify_pack = Command::new(cli_bin())
        .args(["verify"])
        .arg(&pack_dir)
        .output()
        .expect("run verify pack");
    assert!(
        verify_pack.status.success(),
        "verify pack stderr: {}",
        String::from_utf8_lossy(&verify_pack.stderr)
    );

    // 3. CLI `build` on v2 pack + `equiv` on v2 `.antics` vs built `.iff` + `lift` `.air` label!
    let out_dir = tmp.path().join("built");
    let build_out = Command::new(cli_bin())
        .args(["build"])
        .arg(&pack_dir)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .expect("run build");
    assert!(
        build_out.status.success(),
        "build stderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let built_cot_iff = out_dir.join("objects/open_cot.iff");
    assert!(built_cot_iff.is_file());

    let equiv_out = Command::new(cli_bin())
        .args(["equiv"])
        .arg(&cot_path)
        .arg(&built_cot_iff)
        .args(["--tree", "4099", "--pack"])
        .arg(&pack_dir)
        .output()
        .expect("run equiv");
    assert!(
        equiv_out.status.success(),
        "equiv stderr: {}",
        String::from_utf8_lossy(&equiv_out.stderr)
    );
    assert!(String::from_utf8_lossy(&equiv_out.stdout).contains("EQUIVALENT"));

    let lift_out = Command::new(cli_bin())
        .args(["lift"])
        .arg(&built_cot_iff)
        .args(["--tree", "4099"])
        .output()
        .expect("run lift");
    assert!(
        lift_out.status.success(),
        "lift stderr: {}",
        String::from_utf8_lossy(&lift_out.stderr)
    );
    let lift_stdout = String::from_utf8_lossy(&lift_out.stdout);
    assert!(
        lift_stdout.contains(".air (Antics IR)"),
        "lift must label output as .air (Antics IR): {lift_stdout}"
    );
}
