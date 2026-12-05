//! The Phase 2 lifter end to end.

use super::*;

// ============================================================================
// 6. Phase 2 Lifter End-to-End Tests (`decompile_iff_to_v2_report`, `fmt`, `lint`)
// ============================================================================

#[test]
fn lifter_phase2_dead_temp_random_and_locals_from_zero() {
    // Non-Main private helper (args = 0, locals = 0) uses `random(&mut temp[0], 5)` and dead
    // temp[1] scratch; Main calls it and overwrites temp[0..2] before returning.
    let src = r#"struct SynthRandomWidget {
    attr_0: i16,
    attr_1: i16,
}

impl Default for SynthRandomWidget {
    fn default() -> Self {
        Self {
            attr_0: 0,
            attr_1: 0,
        }
    }
}

impl Object for SynthRandomWidget {
    const NAME: &str = "Synth Random Widget";
    const GUID: u32 = 0x55AA_1501;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn run(&mut self) -> bool {
        if !self.roll_and_store() {
            return false;
        }
        temp[0] = 0;
        temp[1] = 0;
        return true;
    }
}

impl SynthRandomWidget {
    #[bhav(id = 4097, label = "roll and store", args = 0, locals = 0)]
    fn roll_and_store(&mut self) -> bool {
        random(&mut temp[0], 5)?;
        self.attr_0 = temp[0];
        temp[1] = self.attr_0 + 2;
        temp[1] *= 3;
        self.attr_1 = temp[1];
        return true;
    }
}
"#;
    let compiled = compile_v2_source("synth_random_widget", src, &PackResolverConfig::default())
        .expect("compile synthetic widget");
    let iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");

    // Behavioral lift: 0 Different, canonical fmt, 0 lint warnings, and dead temps eliminated!
    let beh_report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("behavioral decompile");
    for t in &beh_report.trees {
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "tree {} failed behavioral proof: {:?}",
            t.id,
            t.check
        );
    }
    check_fmt_and_lint("synth_random_widget_beh", &beh_report.source);
    assert!(
        !beh_report.source.contains("random(&mut temp["),
        "expected dead random(&mut temp[0], 5) to be eliminated in behavioral mode:\n{}",
        beh_report.source
    );
    assert!(
        !beh_report.source.contains("temp[1] = self.attr_0"),
        "expected dead temp[1] scratch in non-Main locals=0 helper to be promoted:\n{}",
        beh_report.source
    );

    // Strict lift: every tree Identical, 0 lint warnings.
    let strict_report =
        decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("strict decompile");
    for t in &strict_report.trees {
        assert_eq!(
            t.check,
            TreeCheck::Identical,
            "tree {} must remain Identical in strict mode",
            t.id
        );
    }
    check_fmt_and_lint("synth_random_widget_strict", &strict_report.source);
}

#[test]
fn lifter_phase2_lever3_passthrough_and_multiexit_ret_temp_k() {
    // Exercises:
    // 1. Multi-exit helper returning `temp[1]` on two branches (`#[ret(temp = 1)]`).
    // 2. Pass-through `#[temp(0)]` helper wrapping `run_tree_by_name(...)`.
    // 3. Private helper called with both an atomic arg and a compound arg in a `copy_staging`
    //    caller (atomic fallback in Stage 1 + compound fold in Stage 2 behavioral).
    let src = r#"struct SynthLever3Widget {
    attr_0: i16,
    attr_1: i16,
    attr_2: i16,
}

impl Default for SynthLever3Widget {
    fn default() -> Self {
        Self {
            attr_0: 0,
            attr_1: 0,
            attr_2: 0,
        }
    }
}

impl Object for SynthLever3Widget {
    const NAME: &str = "Synth Lever3 Widget";
    const GUID: u32 = 0x55AA_1502;
    const PRICE: u16 = 100;

    #[id(4096)]
    fn run(&mut self) -> bool {
        self.compute_band()?;
        self.attr_0 = temp[1];
        temp[0] = self.attr_0;
        self.forward_event()?;
        temp[0] = 4;
        self.apply_value()?;
        temp[0] = self.attr_0 + 1;
        self.apply_value()?;
        temp[0] = 0;
        temp[1] = 0;
        return true;
    }
}

impl SynthLever3Widget {
    #[strings(id = 303)]
    const TREE_NAMES = &["SynthDynamicTarget"];

    #[bhav(id = 4097, label = "compute band", args = 0, locals = 0)]
    fn compute_band(&self) -> bool {
        if self.attr_1 > 10 {
            temp[1] = 2;
            return true;
        }
        temp[1] = 1;
        return true;
    }

    #[bhav(id = 4098, label = "forward event", args = 0, locals = 0)]
    fn forward_event(&mut self) -> bool {
        RunTreeByName::new(303, 0).run()?;
        return true;
    }

    #[bhav(id = 4099, label = "apply value", args = 0, locals = 0)]
    fn apply_value(&mut self) -> bool {
        self.attr_2 = temp[0];
        return true;
    }
}
"#;
    let compiled = compile_v2_source("synth_lever3_widget", src, &PackResolverConfig::default())
        .expect("compile synth_lever3_widget");
    // Patch BHAV 4096 calls to 4098/4099 to `[0xFF; 8]` (temp-passing call convention used by
    // real IFF files when callers stage arguments in `temp[0..k]` for `args = 0` helpers).
    let raw_iff = Iff::parse(compiled.iff_bytes.clone()).expect("parse iff");
    let patched_chunks: Vec<ChunkData> = raw_iff
        .chunks
        .iter()
        .map(|c| {
            let mut data = raw_iff.data(c).to_vec();
            if &c.tag == b"BHAV" && c.id == 4096 {
                let mut bhav =
                    sims_antics::lift::lift_bhav(c.id, &c.label, &data).expect("lift 4096");
                for ins in &mut bhav.instructions {
                    if ins.opcode == 4098 || ins.opcode == 4099 {
                        ins.operands = [0xFF; 8];
                    }
                }
                data = encode_bhav(&bhav).expect("re-encode 4096");
            }
            ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data,
            }
        })
        .collect();
    let iff = Iff::parse(build_iff(patched_chunks)).expect("parse patched iff");

    let beh_report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("beh decompile");
    for t in &beh_report.trees {
        assert!(
            matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent),
            "tree {} failed behavioral proof: {:?}",
            t.id,
            t.check
        );
    }
    check_fmt_and_lint("synth_lever3_widget_beh", &beh_report.source);
    assert!(
        beh_report.source.contains("#[ret(temp = 1)]"),
        "expected multi-exit #[ret(temp = 1)] lift:\n{}",
        beh_report.source
    );
    assert!(
        beh_report
            .source
            .contains("self.forward_event(self.attr_0)"),
        "expected pass-through #[temp(0)] lift on forward_event:\n{}",
        beh_report.source
    );
    assert!(
        beh_report.source.contains("self.apply_value(4)"),
        "expected atomic apply_value(4) fold:\n{}",
        beh_report.source
    );

    let strict_report =
        decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("strict decompile");
    for t in &strict_report.trees {
        assert_eq!(
            t.check,
            TreeCheck::Identical,
            "tree {} must remain Identical in strict mode",
            t.id
        );
    }
    check_fmt_and_lint("synth_lever3_widget_strict", &strict_report.source);
}
