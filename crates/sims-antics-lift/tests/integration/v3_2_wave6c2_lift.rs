//! Wave 6C-2: `lift --v2` names a cursor a tree moves as a `mut` handle (a `#[stack_obj] mut`
//! parameter, or `let mut obj: Object`), in strict and in behavioral mode; a behavioral lift
//! moves an undefined `let mut x: T;` into the block that assigns it first, drops a `match`
//! arm doing what its `_` arm does, and writes a guard opening an `else` as `else if`.
//!
//! Every object, identifier and GUID (`0x7E62_xxxx`) here is synthetic.

use crate::v2_helpers::lift_source;

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthKettle {{\n    heat: i16,\n    steam: i16,\n}}\n\nimpl Default for SynthKettle {{\n    fn default() -> Self {{\n        Self {{\n            heat: 0,\n            steam: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthKettle {{\n    const NAME: &str = \"Synth Kettle\";\n    const GUID: u32 = 0x7E62_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthKettle {{\n{items}}}\n"
    )
}

/// The tree of `name` in `lifted`: from its `#[bhav` header to the next one.
fn tree<'a>(lifted: &'a str, name: &str) -> &'a str {
    let at = lifted
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no {name}:\n{lifted}"));
    let start = lifted[..at].rfind("#[bhav").expect("header");
    let end = lifted[at..].find("#[bhav").map_or(lifted.len(), |e| at + e);
    &lifted[start..end]
}

#[test]
fn a_moved_cursor_lifts_as_a_mut_handle() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn boil(&mut self, lot: &Lot) -> bool {\n        stack_obj = self.id;\n        stack_obj.attr[1] = 2;\n        if !SetToNext::part().step(&mut stack_obj) {\n            return false;\n        }\n        stack_obj.attr[2] = 3;\n        true\n    }\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        let boil = tree(&lifted, "boil");
        assert!(
            boil.contains(
                "        let mut obj: Object = sim.id;\n        obj.attr[1] = 2;\n        if !SetToNext::part().step(&mut obj) {\n            return false;\n        }\n        obj.attr[2] = 3;\n        true\n"
            ),
            "{lifted}"
        );
        assert!(
            !boil.contains("stack_obj") && !boil.contains("unsafe"),
            "{lifted}"
        );
    }
}

#[test]
fn a_tree_entered_with_its_object_takes_a_mut_parameter() {
    let src = object(
        "    #[bhav(id = 4301)]\n    fn pour(&mut self, n: i16) {\n        stack_obj.attr[1] = n;\n        stack_obj = 7;\n        stack_obj.attr[2] = n;\n    }\n",
    );
    let strict = lift_source(&src, false);
    assert!(
        strict.contains(
            "    pub fn pour(&mut self, sim: &Sim, param_0: i16, #[stack_obj] mut obj: Object) {\n        obj.attr[1] = param_0;\n        obj = 7;\n        obj.attr[2] = param_0;\n    }\n"
        ),
        "{strict}"
    );
    // Behavioral mode names the moved cursor a second handle, as before.
    let behavioral = lift_source(&src, true);
    let pour = tree(&behavioral, "pour");
    assert!(pour.contains("#[stack_obj] obj: Object"), "{behavioral}");
    assert!(
        !pour.contains("stack_obj =") && !pour.contains("unsafe"),
        "{behavioral}"
    );
}

#[test]
fn a_declaration_moves_into_the_loop_assigning_it_first() {
    let src = object(
        "    #[bhav(id = 4304)]\n    fn stir(&mut self) {\n        let mut k: i16 = 0;\n        while self.heat < 9 {\n            k = self.heat * 2;\n            if k > 4 {\n                self.steam += k;\n            }\n            self.heat += 1;\n        }\n    }\n",
    );
    // Strict: the declaration keeps its place (the order numbers the locals).
    let strict = lift_source(&src, false);
    assert!(
        strict.contains("        #[slot(0)] let mut slot_0: i16;\n        while self.attr_0 < 9 {\n            slot_0 = self.attr_0;\n"),
        "{strict}"
    );
    let behavioral = lift_source(&src, true);
    assert!(
        behavioral.contains(
            "    pub fn stir(&mut self) {\n        while self.attr_0 < 9 {\n            let mut slot_0 = self.attr_0;\n            slot_0 *= 2;\n"
        ),
        "{behavioral}"
    );
}

#[test]
fn a_match_arm_doing_what_the_wildcard_does_goes() {
    let src = object(
        "    #[bhav(id = 4303)]\n    fn whistle(&mut self) {\n        self.steam = match self.heat {\n            1 => 0,\n            2 => 4,\n            3 => 0,\n            _ => 0\n        };\n    }\n",
    );
    let strict = lift_source(&src, false);
    assert!(
        strict.contains(
            "            1 => 0,\n            2 => 4,\n            3 => 0,\n            _ => 0\n"
        ),
        "{strict}"
    );
    let behavioral = lift_source(&src, true);
    assert!(
        behavioral.contains(
            "        let slot_0: i16 = match self.attr_0 {\n            2 => 4,\n            _ => 0\n        };\n"
        ),
        "{behavioral}"
    );
}
