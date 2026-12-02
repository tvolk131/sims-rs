//! Neighborhood and trip requests, trip tails, and forgetting a trip tail
//! once the frame that asked has left the stack.

use super::*;

/// What a [`NeighborhoodRequest`] asks the neighborhood for (record +8):
/// the kind Generic Sims Call 39 or 40 queues it with (0x451326,
/// 0x451335).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeighborhoodRequestKind {
    /// Kind 0, from routine 39: the neighborhood makes a new character
    /// from the person's record and puts it on the lot in the person's
    /// place (0x42db51).
    Remake,
    /// Kind 1, from routine 40: the neighborhood makes a user character
    /// file from the person's record (0x42debe, 0x42e116).
    Promote,
}

/// Where a [`NeighborhoodRequest`] is (record +0xc): queued with 0
/// (0x46db3a), then 2 or 3 once served (0x46dc5c, 0x46dc61).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NeighborhoodRequestStatus {
    Pending,
    Done,
    Failed,
}

/// One 20-byte record of the simulator's neighborhood request list
/// (`cSimulator + 0x1a4`, nodes from 0x46dcff).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeighborhoodRequest {
    /// The ID of the object that queued it (+0, 0x451302), which it looks
    /// the request up by (0x46db69).
    pub object: u16,
    /// The object's temp 0 when it queued it (+2, 0x451314): the person
    /// it asks about. The service may rewrite it; it goes back to temp 0.
    pub subject: i16,
    /// The service's answer (+4), 0 when queued (0x451320): it goes to
    /// temp 1 when the request is done.
    pub answer: i16,
    pub kind: NeighborhoodRequestKind,
    pub status: NeighborhoodRequestStatus,
    /// The idle passes since it was queued (+0x10): zeroed on queueing
    /// (0x46db3a), counted after each serving pass, and the request is
    /// dropped at 100 (0x46dbab).
    pub age: u16,
}

/// A house change the game must make between ticks, as Generic Sims Call
/// 17 leaves it for the shell.
///
/// `Sims.exe` 1.91: routine 17 (0x450660) calls 0x45a22d, which ends in
/// 0x4fc713(house, leader GUID, family). Mode 0 passes the leader's GUID and
/// family 0 (the leader travels, with a companion if it holds one); mode 1
/// passes GUID 0 and the family's id (the whole family travels). Routine 17
/// then sets the game's byte +0x1c +0xe1, which the main loop reads to
/// leave the house.
///
/// `sims_vm`'s `Saved` keeps it from its format 12 on, so a lot saved
/// between the call and the departure goes on to the same trip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TripRequest {
    /// The house to load: a destination lot, or the home house on return.
    pub house: i16,
    /// The leader's GUID in mode 0, 0 in mode 1.
    pub leader_guid: u32,
    /// The family id in mode 1, 0 in mode 0.
    pub family: i16,
    /// The object id of the person that ran routine 17.
    pub caller: u16,
    /// The neighbor ids whose inventories 0x45a22d wrote saved-state
    /// tokens into, in the order written (not a field of the original's
    /// request: the trip's return takes back only these). A request made
    /// while one is pending adds its own to the pending one's.
    pub saved: Vec<i16>,
}

/// The frame that asked for a trip ([`World::trip_request_tail`]): its
/// depth in the caller's stack (1 for the outermost) and its tree.
///
/// A frame has no identity of its own, so the record is dropped the moment
/// the caller's stack loses that frame ([`World::forget_trip_tail_below`]):
/// a tree that returns and runs again at the same depth before the
/// departure is not taken for the one that asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TripTail {
    pub depth: usize,
    pub tree: u16,
}

impl TripTail {
    /// The frame `object` is running now, the top of its stack.
    pub fn running(object: &Object) -> Option<Self> {
        let frame = object.stack.last()?;
        Some(Self {
            depth: object.stack.len(),
            tree: frame.tree_id(),
        })
    }

    /// Whether `object`'s stack still holds this frame: a frame of the same
    /// tree at the same depth.
    pub fn held_by(self, object: &Object) -> bool {
        self.depth
            .checked_sub(1)
            .and_then(|index| object.stack.get(index))
            .is_some_and(|frame| frame.tree_id() == self.tree)
    }
}

impl World {
    /// Drops [`World::trip_request_tail`] when `object`, the caller of the
    /// pending [`World::trip_request`], now holds fewer than its depth of
    /// frames: the frame that asked has left the stack, and whatever frame
    /// comes to stand at that depth later is another one. Call it after
    /// every pop or clear of a stack.
    pub fn forget_trip_tail_below(&mut self, object: u16, depth: usize) {
        if let (Some(tail), Some(trip)) = (self.trip_request_tail, &self.trip_request)
            && trip.caller == object
            && depth < tail.depth
        {
            self.trip_request_tail = None;
        }
    }
}
