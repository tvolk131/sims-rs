//! A trip a script asked for (Generic Sims Call 17) that the shell declines.

use super::*;

impl Lot {
    /// Drops the trip a script asked for with Generic Sims Call 17
    /// ([`World::trip_request`]) that the shell will not carry out, so a
    /// later routine 17 asks again instead of adding to it. The original
    /// has no refusal: its main loop always leaves the house. As an abort
    /// does, the saved-state tokens routine 17 wrote (kind 2, with the
    /// arrival clock) are taken back, so the script's tail, which goes on
    /// on this lot, restores nothing from them. A companion's kind-1 token
    /// the script wrote stays. Returns the request dropped.
    pub fn cancel_trip_request(&mut self) -> Option<sims_sim::TripRequest> {
        self.declined_trip = None;
        cancel_trip_request_in(&mut self.world)
    }

    /// Marks `trip` declined while the world cannot drop it (co-op, where
    /// it changes only through the lockstep): the lot keeps the request,
    /// but a save made to keep ([`Lot::save`]) drops it, with its tokens,
    /// while the pending request is still this one. `None` clears the mark.
    pub fn set_declined_trip(&mut self, trip: Option<sims_sim::TripRequest>) {
        self.declined_trip = trip;
    }

    /// The trip marked declined ([`Lot::set_declined_trip`]).
    pub fn declined_trip(&self) -> Option<&sims_sim::TripRequest> {
        self.declined_trip.as_ref()
    }
}

/// Whether two requests are the same trip: the house, the leader, the
/// family and the caller. A later Generic Sims Call 17 adds neighbors to
/// a pending request (`saved`) without making it another trip.
pub(crate) fn same_trip(a: &sims_sim::TripRequest, b: &sims_sim::TripRequest) -> bool {
    a.house == b.house
        && a.leader_guid == b.leader_guid
        && a.family == b.family
        && a.caller == b.caller
}

/// [`Lot::cancel_trip_request`] on `world`.
pub(crate) fn cancel_trip_request_in(world: &mut World) -> Option<sims_sim::TripRequest> {
    let trip = world.trip_request.take()?;
    world.trip_request_tail = None;
    for &neighbor in &trip.saved {
        clear_saved_state_tokens(world, neighbor);
    }
    let caller = world.objects.get(&trip.caller).map(|o| o.guid);
    if let Some(neighbor) = caller.and_then(|guid| world.neighbors.first_of(guid)) {
        let neighbor = neighbor.id;
        clear_arrival_clock_tokens(world, neighbor);
    }
    Some(trip)
}
