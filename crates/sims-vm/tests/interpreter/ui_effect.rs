//! UI Effect (opcode 34, 0x44acff): interface highlight control for the
//! Tutorial and Help System, including mode 0's fallthrough into mode 1
//! (`0x47689c` → `0x4e92a8`), `BMP_` 2002 vs dirty rebuild (`0x4e92e5`,
//! `0x4e9338`, `0x4e938c`), `0x4e9652` off-lot failures, duplicate catalog
//! GUIDs (`0x4e8b3d`), runtime-made characters (`0x4e8add`), mode 2's
//! read-only relationship highlight (`0x476984`), and global 34's
//! uninitialized `[object + 0x128]` write (`0x45412b`). Synthetic; no game
//! data.

use crate::create_person::visitors;
use crate::factory::WIDGET;
use crate::person_factory::equip;
use crate::support::*;
use sims_content::{Object as CatalogObject, Wardrobe};
use sims_sim::PortraitFile;
use sims_sim::neighbors::{Family, Neighbor};
use std::collections::BTreeMap;

mod character_names;
mod dialogs;
mod modes;
mod new_character;
mod person_data;
mod portraits;
mod puts_and_faults;
mod round_18;
mod round_19;
mod rounds_16_17;
mod rounds_20_21;
mod rounds_22_23;
mod rounds_24_26;
mod rounds_27_29;

/// A neighbor record for `guid` with neighbor ID `id`: 88 zero data words,
/// no relationships or friends, revision 0, not stale.
fn neighbor(guid: u32, id: i16) -> Neighbor {
    Neighbor {
        guid,
        id,
        data: vec![0; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 0,
        stale: false,
    }
}

/// UI Effect (opcode 34).
const UI_EFFECT: u16 = 34;

/// Runs UI Effect on `object` (tree 4096 in `file`) with `(mode, scope, index, flags)`.
fn run_ui_effect(
    fx: &mut Fixture,
    object: u16,
    file: usize,
    mode: u8,
    var_scope: u8,
    index: i16,
    flags: u8,
) -> Result<bool, sims_vm::Fault> {
    let [lo, hi] = index.to_le_bytes();
    fx.add(
        file,
        4096,
        tree(vec![ins(
            UI_EFFECT,
            RETURN_TRUE,
            RETURN_FALSE,
            [mode, var_scope, lo, hi, flags, 0, 0, 0],
        )]),
    );
    fx.run_with(object, 4096, 0, &[], 1000)
}
