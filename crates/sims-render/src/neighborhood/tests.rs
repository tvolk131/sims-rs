//! The neighborhood map tests and their shared fixtures.

use super::cells::compose_vacation_badged_surface;
use super::iff::parse_cst_chunk;
use super::lot_data::{FamilyOccupancy, LotLocations, parse_lot_locations_table_with};
use super::surface::brighten_565_uncached;
use super::*;
use crate::canvas::blend565;
use sims_formats::strings::{Format, TextEntry};

mod badges;
mod layout;
mod rendering;

fn make_lot(id: u16, origin: [i32; 2], surface: Surface565) -> MapLot {
    MapLot {
        id,
        anchor: origin,
        metrics: ThmbMetrics {
            anchor_x: 0,
            anchor_y: 0,
            anchor_y_extra: 0,
            dx_extra: 0,
            dy_extra: 0,
        },
        cell_origin: origin,
        zoning: LotZoning::Residential,
        status: LotStatus::Vacant,
        has_primary_vacation_stay: false,
        has_vacation_occupancy: false,
        filter_mask: 0,
        normal: surface,
        roofs_off: None,
        vacation_badged: None,
        backdrop_size: [MAP_WIDTH, MAP_HEIGHT],
    }
}

fn make_test_map(kind: NeighborhoodKind, lots: Vec<MapLot>) -> NeighborhoodMap {
    NeighborhoodMap {
        kind,
        neighborhood: 1,
        non_us: false,
        backdrop: Surface565::filled(
            MAP_WIDTH as usize,
            MAP_HEIGHT as usize,
            pack_565([0, 64, 0]),
        ),
        large_frame: None,
        waves: Vec::new(),
        opaque_overlays: false,
        vacation_port: None,
        vacation_trees: None,
        vacation_logo: None,
        vacation_no_vacancy: None,
        filter_badges: BTreeMap::new(),
        lots,
    }
}
