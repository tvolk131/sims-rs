//! The original's static UI position tables that this crate copies, each
//! with its address, so a test can compare every one against an image of
//! the 1.91 executable (`tests/integration/native_tables.rs`, run when
//! `SIMS_BINARY` names the image).
//!
//! The tables live in the original's zero-initialised data (`0x6f0000` and
//! up), which its static initializers fill at start-up, so the image has
//! to be a dump of the loaded process (based at `0x400000`), not the file
//! on disk. Each table is a run of 32-bit `[x, y]` (or `[width, height]`)
//! pairs.
//!
//! The registry covers the tables this crate copies as whole arrays; it
//! is not every static position the original has. Positions the original
//! computes, reads from `UIText.iff` position strings (`STR# 140` to
//! `147`, `"(x;y)"`), or stores one at a time (the HUD cluster, checked
//! through the laid-out HUD by the same test file) are not here: they are
//! cited where they are used. A registered table only proves the copy is
//! right; that layout code reads the right copy is the layout tests' job.

use crate::build;
use crate::buy;
use crate::camera::SnapshotSize;
use crate::family_bin::FamilyBinButton;
use crate::hud::JobLayout;
use crate::neighborhood::BarButton;
use crate::travel::Destination;

/// One static table: where it is and the points this crate uses for it.
#[derive(Clone, Copy)]
pub struct NativeTable {
    /// Its address in the original's loaded image.
    pub address: u32,
    /// What it positions.
    pub what: &'static str,
    /// The pairs, in the table's order.
    pub points: fn() -> Vec<[i32; 2]>,
}

impl std::fmt::Debug for NativeTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTable")
            .field("address", &format_args!("{:#x}", self.address))
            .field("what", &self.what)
            .field("points", &(self.points)())
            .finish()
    }
}

/// Every table, in address order.
pub fn tables() -> Vec<NativeTable> {
    let mut tables = vec![
        NativeTable {
            address: 0x6f0ef0,
            what: "Camera Mode frame sizes, large to small",
            points: || {
                [
                    SnapshotSize::Large,
                    SnapshotSize::Medium,
                    SnapshotSize::Small,
                ]
                .map(|size| size.dimensions([0, 0]).map(|n| n as i32))
                .to_vec()
            },
        },
        NativeTable {
            address: 0x6f2bf0,
            what: "Build Mode tool buttons",
            points: || build::TOOL_BUTTONS.iter().map(|t| t.2).collect(),
        },
        NativeTable {
            address: 0x6f2c50,
            what: "Build Mode redo, then undo",
            points: || vec![build::REDO_POS, build::UNDO_POS],
        },
        NativeTable {
            address: 0x6f3610,
            what: "Buy Mode previous-page arrow",
            points: || vec![[buy::PREV_ARROW_X, buy::ARROW_Y]],
        },
        NativeTable {
            address: 0x6f3698,
            what: "dispose popup thumbnail rectangle",
            points: || {
                let r = buy::DISPOSE_THUMB_RECT;
                vec![[r.x, r.y], [r.x + r.width, r.y + r.height]]
            },
        },
    ];
    for (catalog, &address) in buy::ROOT_POSITION_TABLES.iter().enumerate() {
        tables.push(NativeTable {
            address,
            what: ROOT_WHAT[catalog],
            points: ROOT_POINTS[catalog],
        });
    }
    for (catalog, &address) in buy::SUBCATEGORY_POSITION_TABLES.iter().enumerate() {
        tables.push(NativeTable {
            address,
            what: SUBCATEGORY_WHAT[catalog],
            points: SUBCATEGORY_POINTS[catalog],
        });
    }
    tables.extend(crate::hud::native_tables());
    tables.extend(job_tables());
    tables.extend([
        NativeTable {
            address: 0x6f58d8,
            what: "neighborhood bar buttons before the logo",
            points: || {
                use BarButton::*;
                [
                    SelectFamily,
                    Bulldoze,
                    Quit,
                    Web,
                    Credits,
                    PreviousNeighborhood,
                    NextNeighborhood,
                    ImportFamily,
                    Downtown,
                ]
                .map(BarButton::native_origin)
                .to_vec()
            },
        },
        NativeTable {
            address: 0x6f5928,
            what: "neighborhood bar buttons after the logo",
            points: || {
                use BarButton::*;
                [VacationIsland, Rezone, StudioTown, MagicTown]
                    .map(BarButton::native_origin)
                    .to_vec()
            },
        },
        NativeTable {
            address: 0x6f5c18,
            what: "family bin buttons (the cancel button by its centre)",
            points: || {
                let origin = |b: FamilyBinButton| {
                    let r = b.native_rect();
                    [r.x, r.y]
                };
                let cancel = FamilyBinButton::Cancel.native_rect();
                vec![
                    origin(FamilyBinButton::CreateNewFamily),
                    origin(FamilyBinButton::MoveInFamily),
                    origin(FamilyBinButton::DeleteFamily),
                    [cancel.x + cancel.width / 2, cancel.y],
                ]
            },
        },
    ]);
    tables.extend(travel_tables());
    tables.sort_by_key(|t| t.address);
    tables
}

const ROOT_WHAT: [&str; 7] = [
    "Buy Mode by-room roots",
    "Buy Mode by-function roots",
    "Buy Mode first commercial roots",
    "Buy Mode second commercial roots",
    "Buy Mode third commercial roots",
    "Buy Mode fourth commercial roots",
    "Buy Mode fifth commercial roots",
];

const ROOT_POINTS: [fn() -> Vec<[i32; 2]>; 7] = [
    || buy::ROOT_POSITIONS[0].to_vec(),
    || buy::ROOT_POSITIONS[1].to_vec(),
    || buy::ROOT_POSITIONS[2].to_vec(),
    || buy::ROOT_POSITIONS[3].to_vec(),
    || buy::ROOT_POSITIONS[4].to_vec(),
    || buy::ROOT_POSITIONS[5].to_vec(),
    || buy::ROOT_POSITIONS[6].to_vec(),
];

const SUBCATEGORY_WHAT: [&str; 7] = [
    "Buy Mode by-room subcategories",
    "Buy Mode by-function subcategories",
    "Buy Mode first commercial subcategories",
    "Buy Mode second commercial subcategories",
    "Buy Mode third commercial subcategories",
    "Buy Mode fourth commercial subcategories",
    "Buy Mode fifth commercial subcategories",
];

const SUBCATEGORY_POINTS: [fn() -> Vec<[i32; 2]>; 7] = [
    || buy::SUBCATEGORY_POSITIONS[0].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[1].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[2].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[3].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[4].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[5].to_vec(),
    || buy::SUBCATEGORY_POSITIONS[6].to_vec(),
];

/// Each destination's map-screen bar ([`Destination::bar_buttons`]).
fn travel_tables() -> [NativeTable; 4] {
    fn origins(destination: Destination) -> Vec<[i32; 2]> {
        destination
            .bar_buttons()
            .iter()
            .map(|&(_, at)| at)
            .collect()
    }
    [
        NativeTable {
            address: 0x6f53b0,
            what: "Downtown map bar buttons",
            points: || origins(Destination::Downtown),
        },
        NativeTable {
            address: 0x6f5750,
            what: "Magic Town map bar buttons",
            points: || origins(Destination::MagicTown),
        },
        NativeTable {
            address: 0x6f5f58,
            what: "Studio Town map bar buttons",
            points: || origins(Destination::StudioTown),
        },
        NativeTable {
            address: 0x6f62a0,
            what: "Vacation Island map bar buttons",
            points: || origins(Destination::VacationIsland),
        },
    ]
}

/// The job panel's tables ([`JobLayout`], `0x52ea21..0x52eec8`).
fn job_tables() -> [NativeTable; 13] {
    fn origins(gadgets: [[i32; 4]; 4]) -> Vec<[i32; 2]> {
        gadgets.map(|[x, y, _, _]| [x, y]).to_vec()
    }
    fn sizes(gadgets: [[i32; 4]; 4]) -> Vec<[i32; 2]> {
        gadgets.map(|[_, _, w, h]| [w, h]).to_vec()
    }
    [
        NativeTable {
            address: 0x6f41f0,
            what: "tall job gadget sizes",
            points: || sizes(JobLayout::for_language(0x11).gadgets),
        },
        NativeTable {
            address: 0x6f4210,
            what: "job gadget sizes",
            points: || sizes(JobLayout::WESTERN.gadgets),
        },
        NativeTable {
            address: 0x6f4230,
            what: "language 0x13 job gadget origins",
            points: || origins(JobLayout::for_language(0x13).gadgets),
        },
        NativeTable {
            address: 0x6f4250,
            what: "tall job gadget origins",
            points: || origins(JobLayout::for_language(0x11).gadgets),
        },
        NativeTable {
            address: 0x6f4270,
            what: "job gadget origins",
            points: || origins(JobLayout::WESTERN.gadgets),
        },
        NativeTable {
            address: 0x6f42d0,
            what: "tall job skill bars",
            points: || JobLayout::for_language(0x11).skill_bars.to_vec(),
        },
        NativeTable {
            address: 0x6f4300,
            what: "job skill bars",
            points: || JobLayout::WESTERN.skill_bars.to_vec(),
        },
        NativeTable {
            address: 0x6f4330,
            what: "language 0x0f job skill labels",
            points: || JobLayout::for_language(0x0f).skill_labels.to_vec(),
        },
        NativeTable {
            address: 0x6f4360,
            what: "language 0x12 job skill labels",
            points: || JobLayout::for_language(0x12).skill_labels.to_vec(),
        },
        NativeTable {
            address: 0x6f4390,
            what: "language 0x14 job skill labels",
            points: || JobLayout::for_language(0x14).skill_labels.to_vec(),
        },
        NativeTable {
            address: 0x6f43c0,
            what: "language 0x13 job skill labels",
            points: || JobLayout::for_language(0x13).skill_labels.to_vec(),
        },
        NativeTable {
            address: 0x6f43f0,
            what: "language 0x11 job skill labels",
            points: || JobLayout::for_language(0x11).skill_labels.to_vec(),
        },
        NativeTable {
            address: 0x6f4420,
            what: "job skill labels",
            points: || JobLayout::WESTERN.skill_labels.to_vec(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_sorted_distinct_and_disjoint() {
        let tables = tables();
        for pair in tables.windows(2) {
            let end = pair[0].address + 8 * (pair[0].points)().len() as u32;
            assert!(
                end <= pair[1].address,
                "{:?} runs into {:?}",
                pair[0],
                pair[1]
            );
        }
        assert!(tables.iter().all(|t| !(t.points)().is_empty()));
    }
}
