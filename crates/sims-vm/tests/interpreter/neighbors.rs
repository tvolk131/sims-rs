//! What a lot's scripts do with the neighborhood's records, and the
//! person primitives the Goth house's second tick reaches: an
//! expression's neighbor person data (scope 32) and neighbor fields
//! (scope 24, with a family's friend count), Relationship between
//! records, Manage Inventory, Idle For Input, Get Distance To and Get
//! Direction To.
//!
//! Each primitive's doc comment cites the original's code it was ported
//! from. These tests check the port's rules on synthetic data only.

use crate::support::*;
use sims_sim::neighbors::{FAMILY, Family, Inventory, Item, KIND, Neighbor, Row};
use sims_vm::{Interpreter, Status};

mod families;
mod idle_distance_direction;
mod inventory;
mod records;
mod tokens;

use records::ANNE;
use tokens::token;

const BUDGET: usize = 100;

/// A record whose person data counts up from 1000.
fn record(id: i16, guid: u32) -> Neighbor {
    Neighbor {
        id,
        guid,
        revision: 5,
        data: (0..256).map(|n| 1000 + n).collect(),
        relationships: Vec::new(),
        friends: 0,
        stale: false,
    }
}

/// Runs one instruction as the Sim's tree 4096.
fn sim_runs(
    fx: &mut Fixture,
    opcode: u16,
    operands: [u8; 8],
    stack_object: i16,
) -> Result<bool, sims_vm::Fault> {
    fx.add(
        SIM_FILE,
        4096,
        tree(vec![ins(opcode, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.run_with(SIM, 4096, stack_object, &[], BUDGET)
}

/// A family of the neighborhood, with its count out of date.
fn family(id: i32, house: i32, members: &[u32]) -> Family {
    Family {
        id,
        house,
        members: members.to_vec(),
        friends: 0,
        stale: true,
    }
}

/// A record of family `family` whose word 65 is 0.
fn member(id: i16, guid: u32, family: i16) -> Neighbor {
    let mut record = record(id, guid);
    record.data[FAMILY] = family;
    record.data[KIND] = 0;
    record
}

/// The Sim is neighbor 1. Slot 3 holds a record whose own ID is 7.
/// The families are up to date; the records' word 61 name families 1001
/// and 1006 (the first family 1001 in order is the one marked).
fn neighbors() -> Fixture {
    let mut fx = Fixture::new();
    fx.sim_mut().person.as_mut().unwrap().data[31] = 1;
    fx.sim_mut().temps = vec![0; 8].into();
    fx.world.neighbors.slots = vec![Some(record(1, SIM_GUID)), None, Some(record(7, LAMP_GUID))];
    fx.world.neighbors.get_mut(1).unwrap().data[FAMILY] = 1001;
    fx.world.neighbors.get_mut(3).unwrap().data[FAMILY] = 1006;
    fx.world.families = [1000, 1001, 1002, 1001, 1006]
        .into_iter()
        .map(|id| Family {
            stale: false,
            ..family(id, 1, &[])
        })
        .collect();
    fx
}
