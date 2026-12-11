//! Wave 6D-Lift: `lift --v2` writes a value tree's last `return` as a tail inside a final
//! `unsafe { }` block and before a `dead_nodes { .. }` footer (both forms build since Wave
//! 6D-2B-Prep), and an attribute word used only as a lock as a `Mutex<()>` /
//! `Mutex<ObjectId>` field taken with `try_lock`.
//!
//! Every object, identifier and GUID (`0x7E63_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, lift_source};
use sims_antics::v2::fmt::format_v2_source;

/// An object with the fields `fields` (each `name: type`) and the trees `items`.
fn object(fields: &str, items: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthPerch {{\n{fields}}}\n\nimpl Object for SynthPerch {{\n    const NAME: &str = \"Synth Perch\";\n    const GUID: u32 = 0x7E63_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthPerch {{\n{items}}}\n"
    )
}

/// The tree of `name` in `lifted`: from its `fn` line to the next tree's header.
fn tree<'a>(lifted: &'a str, name: &str) -> &'a str {
    let at = lifted
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no {name}:\n{lifted}"));
    let end = lifted[at..]
        .find("\n    }\n")
        .map_or(lifted.len(), |e| at + e + 6);
    &lifted[at..end]
}

/// `lifted` is the formatter's fixed point and builds `source`'s bytes.
#[track_caller]
fn settled_and_same(lifted: &str, source: &str) {
    assert_eq!(format_v2_source(lifted).expect("format"), lifted);
    assert_eq!(compile_bytes(lifted), compile_bytes(source), "{lifted}");
}

#[test]
fn a_tail_goes_before_a_dead_nodes_footer() {
    let src = object(
        "    n: i16,\n    m: i16,\n",
        "    #[bhav(id = 4200)]\n    fn t(&mut self, sim: &mut Sim) -> bool {\n        self.n = 1;\n        if self.m == 2 {\n            return false;\n        }\n        self.m = 0;\n        true\n        dead_nodes {\n            1: op 0x0002(0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00) -> true: 2, false: error;\n        }\n    }\n",
    );
    let strict = lift_source(&src, false);
    let t = tree(&strict, "t");
    assert!(
        t.contains("        self.attr_1 = 0;\n        true\n        dead_nodes {\n"),
        "{strict}"
    );
    assert!(!t.contains("return true;"), "{strict}");
    settled_and_same(&strict, &src);
}

#[test]
fn a_body_quarantined_whole_takes_its_tail_inside_unsafe() {
    let src = object(
        "    n: i16,\n",
        "    #[bhav(id = 4200)]\n    fn t(&mut self) -> bool {\n        unsafe {\n            temp[1] = 2;\n            if temp[0] == 1 {\n                return true;\n            }\n            temp[0] == 3\n        }\n    }\n",
    );
    let strict = lift_source(&src, false);
    let t = tree(&strict, "t");
    assert!(t.contains("unsafe {"), "{strict}");
    assert!(!t.contains("return temp[0] == 3;"), "{strict}");
    // The `if` that returns `true` before it joins the tail (v3.3 Wave 9B-2), inside the block.
    assert!(
        t.contains("\n            temp[0] == 1 || temp[0] == 3\n        }\n"),
        "{strict}"
    );
    settled_and_same(&strict, &src);
}

#[test]
fn a_try_lock_lifts_back_to_a_mutex() {
    let src = object(
        "    occupied: Mutex<()>,\n    rests: i16,\n",
        "    #[bhav(id = 4200)]\n    fn sit(&mut self, sim: &mut Sim) -> bool {\n        let Some(_guard) = self.occupied.try_lock() else {\n            return false;\n        };\n        if sim.priority == 0 {\n            return false;\n        }\n        self.rests += 1;\n        true\n    }\n\n    #[bhav(id = 4201)]\n    fn can_sit(&self, sim: &Sim) -> bool {\n        !self.occupied.is_locked() && sim.motive.comfort < 90\n    }\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(lifted.contains("    attr_0: Mutex<()>,\n"), "{lifted}");
        assert!(
            tree(&lifted, "sit").contains(
                "let Some(_guard) = self.attr_0.try_lock() else {\n            return false;\n        };\n"
            ),
            "{lifted}"
        );
        assert!(
            tree(&lifted, "can_sit").contains("self.attr_0.is_locked()"),
            "{lifted}"
        );
        assert!(!lifted.contains("self.attr_0 ="), "{lifted}");
        settled_and_same(&lifted, &src);
    }
}

#[test]
fn a_lock_holding_its_sim_lifts_to_a_mutex_of_ids() {
    let src = object(
        "    user: Mutex<ObjectId>,\n",
        "    #[bhav(id = 4200)]\n    fn sit(&mut self, sim: &mut Sim) -> bool {\n        let Some(_guard) = self.user.try_lock(sim.id) else {\n            return false;\n        };\n        sim.motive.comfort = 5;\n        true\n    }\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains("    attr_0: Mutex<ObjectId>,\n"),
            "{lifted}"
        );
        assert!(
            lifted.contains("let Some(_guard) = self.attr_0.try_lock(sim.id) else {"),
            "{lifted}"
        );
        settled_and_same(&lifted, &src);
    }
}

#[test]
fn a_busy_flag_another_tree_clears_stays_a_word() {
    // The flag is set by one tree and cleared by another: no guard's scope holds both.
    let src = object(
        "    busy: i16,\n",
        "    #[bhav(id = 4200)]\n    fn start(&mut self) -> bool {\n        if self.busy != 0 {\n            return false;\n        }\n        self.busy = 1;\n        true\n    }\n\n    #[bhav(id = 4201)]\n    fn stop(&mut self) {\n        self.busy = 0;\n    }\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(!lifted.contains("Mutex<"), "{lifted}");
        assert!(lifted.contains("    attr_0: i16,\n"), "{lifted}");
    }
}

#[test]
fn a_unit_tree_guard_lifts_back_with_its_bare_return() {
    let src = object(
        "    busy: Mutex<()>,\n    value: i16,\n",
        "    #[bhav(id = 4200)]\n    fn tidy(&mut self) {\n        let Some(_guard) = self.busy.try_lock() else {\n            return;\n        };\n        self.value = 7;\n    }\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(lifted.contains("    attr_0: Mutex<()>,\n"), "{lifted}");
        assert!(
            tree(&lifted, "tidy").contains(
                "let Some(_guard) = self.attr_0.try_lock() else {\n            return;\n        };\n"
            ),
            "{lifted}"
        );
        settled_and_same(&lifted, &src);
    }
}
