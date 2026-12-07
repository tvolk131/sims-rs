//! Review round 2 regressions and symlinked paths.

use super::*;

#[test]
fn sol_r2_regressions() {
    let empty_cfg = PackResolverConfig::default();

    // R2 P1-1: void helper containing `break` called inside caller's `repeat ... cancel_on_abort` must be rejected!
    let err = compile_v2_source(
        "r2_p1_1.antics",
        r#"fn stop() {
    break;
}

struct BreakEscape {
    count: i16,
}

impl Default for BreakEscape {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for BreakEscape {
    const NAME: &str = "Break Escape";
    const GUID: u32 = 0x7F32_0001;
}

impl BreakEscape {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        for _ in 0..2 cancel_on_abort {
            defer {
                self.count += 1;
            }
            stop();
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("break inside helper with no helper-local loop must fail");
    assert!(err.message.contains("'break' outside of a loop"), "{err}");

    // R2 P1-2: re-entrant `with lock(self.busy)` inside `defer` registered under `with lock(self.busy)` must fail!
    let err = compile_v2_source(
        "r2_p1_2.antics",
        r#"struct DeferRelock {
    busy: bool,
}

impl Default for DeferRelock {
    fn default() -> Self {
        Self {
            busy: false,
        }
    }
}

impl Object for DeferRelock {
    const NAME: &str = "Defer Relock";
    const GUID: u32 = 0x7F32_0002;
}

impl DeferRelock {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        with lock(self.busy) {
            defer {
                with lock(self.busy) {}
                sleep(1);
            }
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("re-entrant lock inside defer while outer lock is still held must fail");
    assert!(err.message.contains("re-entrant"), "{err}");

    // Non-overlapping `defer { with lock(self.busy) {} }` registered OUTSIDE `with lock(self.busy)` is allowed!
    compile_v2_source(
        "r2_p1_2_ok.antics",
        r#"struct DeferRelockOk {
    busy: bool,
}

impl Default for DeferRelockOk {
    fn default() -> Self {
        Self {
            busy: false,
        }
    }
}

impl Object for DeferRelockOk {
    const NAME: &str = "Defer Relock Ok";
    const GUID: u32 = 0x7F32_0003;
}

impl DeferRelockOk {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        defer {
            with lock(self.busy) {}
        }
        with lock(self.busy) {
            sleep(1);
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect("defer outside lock runs after unlock and may reacquire lock");

    // R2 P1-3: `raw` block with explicit branch targets (`-> true: true, false: true`) or unbranched `call` under `with lock` must fail!
    let err = compile_v2_source(
        "r2_p1_3_branch.antics",
        r#"struct RawBranch {
    busy: bool,
}

impl Default for RawBranch {
    fn default() -> Self {
        Self {
            busy: false,
        }
    }
}

impl Object for RawBranch {
    const NAME: &str = "Raw Branch";
    const GUID: u32 = 0x7F32_0004;
}

impl RawBranch {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        with lock(self.busy) {
            raw { random(temp[0], 1) -> true: true, false: true; }
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("raw branch exiting tree under with lock must fail");
    assert!(err.message.contains("cannot branch"), "{err}");

    let err = compile_v2_source(
        "r2_p1_3_call.antics",
        r#"struct RawCall {
    busy: bool,
}

impl Default for RawCall {
    fn default() -> Self {
        Self {
            busy: false,
        }
    }
}

impl Object for RawCall {
    const NAME: &str = "Raw Call";
    const GUID: u32 = 0x7F32_0005;
}

impl RawCall {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim, lot: &mut Lot, world: &mut World, neighborhood: &mut Neighborhood, advert: &mut Advert) {
        with lock(self.busy) {
            raw { call 4096(); }
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("raw unbranched call under with lock must fail");
    assert!(err.message.contains("unbranched subroutine call"), "{err}");

    // R2 P1-4: same-module `fn tag()` + `fn bridge() { tag(); }` + object-local `fn tag() { bridge(); }` must NOT report false recursion!
    let same_mod_obj = compile_v2_source(
        "r2_p1_4.antics",
        r#"fn tag(out: &mut i16) {
    *out = 55;
}

fn bridge(out: &mut i16) {
    tag(out);
}

struct SameModNonRecursive {
    res: i16,
}

impl Default for SameModNonRecursive {
    fn default() -> Self {
        Self {
            res: 0,
        }
    }
}

impl Object for SameModNonRecursive {
    const NAME: &str = "Same Mod Non Recursive";
    const GUID: u32 = 0x7F32_0006;
}

impl SameModNonRecursive {
    fn tag(out: &mut i16) {
        bridge(out);
    }

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        tag(&mut self.res);
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect("distinct local::tag -> mod::bridge -> mod::tag must not be flagged recursive");
    let mut vm = V2VmFixture::from_objects(&[&same_mod_obj], 100);
    let oid = vm.spawn(0x7F32_0006, 3, 3);
    vm.run_interaction(oid, "Go", None);
    assert_eq!(vm.obj_attr(oid, 0), 55);

    // R2 P2-1: unbounded postfix chain rejected cleanly!
    let deep_postfix = format!(
        "#[derive(Default)]\nstruct DeepPostfix {{}}\n\nimpl Object for DeepPostfix {{\n    const NAME: &str = \"Deep Postfix\";\n    const GUID: u32 = 0x7F32_0007;\n}}\n\nimpl DeepPostfix {{\n    #[interaction(\"G\")]\n    fn g(&mut self, sim: &mut Sim) {{\n        let x = self{};\n        return true;\n    }}\n}}\n",
        ".a".repeat(320)
    );
    let err = compile_v2_source("deep_postfix.antics", &deep_postfix, &empty_cfg)
        .expect_err("deep postfix chain must be rejected");
    assert!(err.message.contains("nesting depth"), "{err}");

    // R2 P2-2: valid uses of `raw` as identifier (`while raw`, `let mut raw`, `template raw`)!
    compile_v2_source(
        "r2_p2_2.antics",
        r#"trait raw: Object {}

struct RawIdent {
    ok: bool,
}

impl Default for RawIdent {
    fn default() -> Self {
        Self {
            ok: false,
        }
    }
}

impl Object for RawIdent {
    const NAME: &str = "Raw Ident";
    const GUID: u32 = 0x7F32_0008;
}

impl raw for RawIdent {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let mut raw = true;
        while raw {
            raw = false;
            break;
        }
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect("using 'raw' as variable and template identifier must succeed");

    // R2 P2-3: `Object` and `ObjectId` helper params reject plain `i16` locals!
    let err = compile_v2_source(
        "r2_p2_3_obj.antics",
        r#"fn write_obj(o: Object) {
    o.attr[0] = 1;
}

#[derive(Default)]
struct BadObjArg {}

impl Object for BadObjArg {
    const NAME: &str = "Bad Obj Arg";
    const GUID: u32 = 0x7F32_0009;
}

impl BadObjArg {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let n: i16 = 5;
        write_obj(n);
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("i16 must not be accepted as Object parameter");
    assert!(err.message.contains("expects 'self' or ObjectId"), "{err}");

    let err = compile_v2_source(
        "r2_p2_3_oid.antics",
        r#"fn accept_id(id: ObjectId) {
    let x = id;
}

#[derive(Default)]
struct BadOidArg {}

impl Object for BadOidArg {
    const NAME: &str = "Bad Oid Arg";
    const GUID: u32 = 0x7F32_000A;
}

impl BadOidArg {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let n: i16 = 5;
        accept_id(n);
        return true;
    }
}
"#,
        &empty_cfg,
    )
    .expect_err("i16 must not be accepted as ObjectId parameter");
    assert!(err.message.contains("expects ObjectId"), "{err}");

    // R2 P2-5: implicit tile DGRP ID skips explicit tile DGRP ID `103` without colliding!
    let mixed_dgrp = compile_v2_source(
        "r2_p2_5.antics",
        r#"#[derive(Default)]
struct MixedTileDGRP {}

impl Object for MixedTileDGRP {
    const NAME: &str = "Mixed Tile DGRP";
    const GUID: u32 = 0x7F32_000B;
    const MASTER_ID: u16 = 1;
    const GRAPHICS: &[Sprite] = &[
        Sprite::procedural("floor_lamp", #988C74, #B4A890, #604E34),
        Sprite::procedural("floor_lamp", #F2E0AE, #FCF0CE, #745E3E),
    ];
    const TILES: &[Tile] = &[
        Tile {
            name: "Explicit",
            guid: 0x7F32_000C,
            objd_id: 129,
            offset: [0, 0],
            lead: true,
            interaction_group: -1,
            dgrp_id: 103,
            shape: "cot"
        },
        Tile {
            name: "Implicit",
            guid: 0x7F32_000D,
            objd_id: 130,
            offset: [1, 0],
            lead: false,
            interaction_group: 1,
            shape: "cot"
        },
    ];
}
"#,
        &empty_cfg,
    )
    .expect("implicit tile dgrp_id must skip reserved explicit id 103");
    let iff = Iff::parse(mixed_dgrp.iff_bytes).expect("parse iff");
    assert!(iff.get(b"DGRP", 100).is_some());
    assert!(iff.get(b"DGRP", 101).is_some());
    assert!(iff.get(b"DGRP", 102).is_some());
    assert!(iff.get(b"DGRP", 103).is_some());

    // R2 P2-4 & R2 P1-5: CLI `check` & `equiv` with `--pack` on `.air` input, plus symlinked alias to pack root!
    let tmp = CleanupDir::new("r2-cli");
    let pack = tmp.path().join("pack");
    std::fs::create_dir_all(pack.join("sub")).expect("mkdir sub");
    std::fs::write(
        pack.join("pack.toml"),
        "[pack]\nid = \"r2_pack\"\nname = \"R2\"\nversion = \"0.1.0\"\narchive = \"r2.far\"\nobjects = []\n",
    )
    .expect("write pack.toml");
    let air_file = pack.join("sub/raw.air");
    std::fs::write(&air_file, "tree 4096 \"Init\" { return true; }\n").expect("write raw.air");
    let v2_file = pack.join("sub/demo.antics");
    std::fs::write(&v2_file, "#[derive(Default)]\nstruct Demo {}\n\nimpl Object for Demo {\n    const NAME: &str = \"Demo\";\n    const GUID: u32 = 0x7F32_0010;\n}\n").expect("write demo");
    let demo_obj = compile_v2_object_file(&v2_file, Some(&pack)).expect("compile demo");
    let demo_iff = tmp.path().join("demo.iff");
    std::fs::write(&demo_iff, &demo_obj.iff_bytes).expect("write demo.iff");

    // R2 P2-4: `check` and `equiv` with `--pack` still support `.air` files!
    let check_air = Command::new(cli_bin())
        .args(["check"])
        .arg(&air_file)
        .args(["--pack"])
        .arg(&pack)
        .output()
        .expect("check air with --pack");
    assert!(
        check_air.status.success(),
        "check .air --pack failed: {}",
        String::from_utf8_lossy(&check_air.stderr)
    );
    let equiv_air = Command::new(cli_bin())
        .args(["equiv"])
        .arg(&air_file)
        .arg(&demo_iff)
        .args(["--tree", "4096", "--pack"])
        .arg(&pack)
        .output()
        .expect("equiv air with --pack");
    assert!(
        equiv_air.status.success(),
        "equiv .air --pack failed: {}",
        String::from_utf8_lossy(&equiv_air.stderr)
    );

    // R2 P1-5: alternate source path through symlink alias `/tmp/alias -> /tmp/pack` must be rejected!
    #[cfg(unix)]
    {
        let alias = tmp.path().join("alias");
        std::os::unix::fs::symlink(&pack, &alias).expect("symlink alias -> pack");
        let aliased_src = alias.join("sub/demo.antics");
        let err = compile_v2_object_file(&aliased_src, Some(&pack))
            .expect_err("aliased source path through symlinked pack root must be rejected");
        assert!(err.message.contains("symlink"), "{err}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_system_symlink_paths_work_while_user_symlinks_remain_rejected() {
    struct TmpCleanup(PathBuf);
    impl Drop for TmpCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    // Explicitly use uncanonicalized `/tmp/...` (where `/tmp -> /private/tmp` on macOS).
    let root = PathBuf::from(format!(
        "/tmp/sims-antics-macos-syslink-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("pack/objects")).expect("mkdir /tmp pack");
    let _guard = TmpCleanup(root.clone());

    let pack_dir = root.join("pack");
    std::fs::write(
        pack_dir.join("pack.toml"),
        "[pack]\nid = \"mac_pack\"\nname = \"Mac Pack\"\nversion = \"0.1.0\"\narchive = \"mac.far\"\nobjects = [\"demo\"]\n",
    )
    .expect("write pack.toml");
    let obj_path = pack_dir.join("objects/demo.antics");
    std::fs::write(
        &obj_path,
        "struct MacDemo {\n    busy: bool,\n}\n\nimpl Default for MacDemo {\n    fn default() -> Self {\n        Self {\n            busy: false,\n        }\n    }\n}\n\nimpl Object for MacDemo {\n    const NAME: &str = \"Mac Demo\";\n    const GUID: u32 = 0x7F33_0001;\n}\n\nimpl MacDemo {\n    #[interaction(\"Ping\", guard = Self::can_ping)]\n    fn ping(&mut self, sim: &mut Sim) {\n        with lock(self.busy) {\n            sleep(1);\n        }\n        return true;\n    }\n\n    fn can_ping(&self, sim: &Sim) -> bool {\n        !self.busy\n    }\n}\n",
    )
    .expect("write demo.antics");

    for subcmd in ["check", "expand", "verify"] {
        let out = Command::new(cli_bin())
            .args([subcmd])
            .arg(&obj_path)
            .output()
            .expect("run cli subcommand");
        assert!(
            out.status.success(),
            "sims-antics {subcmd} failed on /tmp path: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let out_dir = root.join("built");
    let build_out = Command::new(cli_bin())
        .args(["build"])
        .arg(&pack_dir)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .expect("run cli build");
    assert!(
        build_out.status.success(),
        "sims-antics build failed on /tmp path: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    // Real user symlink under `/tmp/...` must STILL be rejected!
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&pack_dir, &alias).expect("symlink alias");
    let aliased_file = alias.join("objects/demo.antics");
    let err = compile_v2_object_file(&aliased_file, Some(&pack_dir))
        .expect_err("user symlink under /tmp must still be rejected");
    assert!(err.message.contains("symlink"), "{err}");
}
