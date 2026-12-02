//! Tests for the household snapshot, relations, careers and fame.

use super::acquaintances::{LISTED_ANYWAY, VISITOR};
use super::careers::CAREER_TITLE_MAX_BYTES;
use super::signs::{ZODIAC_PROFILES, nearest_sign};
use super::*;

mod career_panel;
mod fame_rules;
mod relation_lists;
mod snapshot_text;

fn snapshot(hour: i16, minute: i16, funds: i32) -> Snapshot {
    Snapshot {
        hour,
        minute,
        funds,
        show_money: true,
        paused: false,
        idle_speed: false,
        residential: true,
        emergency_active: false,
        residents: Vec::new(),
        selected: None,
        selected_guid: None,
        family_friends: 0,
        cluster_friends: 0,
        relations: Vec::new(),
        superstar: false,
        house: House::default(),
        inventory: Vec::new(),
    }
}

/// A neighbor record of a family (word 61 set) with rows toward
/// `rows` (target, daily value).
fn record(id: i16, guid: u32, rows: &[(i32, i32)]) -> sims_sim::neighbors::Neighbor {
    let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
    data[sims_sim::neighbors::FAMILY] = 7;
    sims_sim::neighbors::Neighbor {
        id,
        guid,
        revision: 1,
        data,
        relationships: rows
            .iter()
            .map(|&(target, daily)| sims_sim::neighbors::Row {
                target,
                values: vec![daily, 0, 0, 0],
            })
            .collect(),
        friends: 0,
        stale: false,
    }
}

/// The tuning's threshold, with every GUID from 100 to 999 a
/// neighborhood character.
fn known() -> Acquaintances {
    Acquaintances {
        friendship: 50,
        characters: (100..1000).collect(),
        superstar: true,
        portraits: (100..1000).collect(),
    }
}
