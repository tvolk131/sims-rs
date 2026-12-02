//! Advertisements and house usage.

use super::*;

/// How many advertisements the record of [`World::advertisement_record`]
/// holds: its count (+4) is 16 in a memory image of the running game, and
/// the copy (0x4763c5) never changes it.
pub const ADVERTISEMENTS: usize = 16;

/// One advertisement as the original holds it, in six bytes: a
/// personality number, a minimum and an amount scaled by the personality.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advertisement {
    pub personality: i16,
    pub minimum: i16,
    pub delta: i16,
}

impl Advertisement {
    /// A field by its place in the original's six bytes: 0 the
    /// personality number, 1 the minimum, 2 the delta.
    pub fn field(&self, field: usize) -> i16 {
        *[self.personality, self.minimum, self.delta]
            .get(field)
            .unwrap_or(&self.delta)
    }

    /// A field to write, by its place as for [`Advertisement::field`].
    pub fn field_mut(&mut self, field: usize) -> &mut i16 {
        match field {
            0 => &mut self.personality,
            1 => &mut self.minimum,
            _ => &mut self.delta,
        }
    }
}

/// The house's usage counts: five earlier days and today, each a count of
/// samples and of the samples in which the person was following a route.
///
/// The original keeps them in the house model (HOUS 1), which the house
/// file holds and the load reads (0x416568; read with
/// [`World::read_house_model`]). In memory they are the six pairs at +0x38
/// of the object the application's first field points to, today's at
/// +0x60. Every tenth tick, each awake member of the household who is not
/// hidden adds a sample (0x4165e3, from the person's tick). The day's
/// rollover moves today into the history (signal 0xdc at 0x41637f, the
/// case at 0x416453; `sims-vm`'s `daily`), and a move-in, an eviction and
/// a bulldoze fill the five earlier days and clear today (0x4165f3).
///
/// The House panel's Layout rating reads the sums over the six pairs
/// (0x4166ee..0x41674f; [`HouseUsage::totals`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseUsage {
    /// The five earlier days, the most recent first.
    pub history: [Usage; 5],
    /// Today's.
    pub today: Usage,
}

/// One day's usage counts. Both wrap at 32 bits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Samples (the pair's word at +0).
    pub total: i32,
    /// Samples in which the person had a route context (+4).
    pub routing: i32,
}

impl HouseUsage {
    /// One sample (0x4165e3): `routing` adds to that count first, then the
    /// total goes up.
    pub fn sample(&mut self, routing: bool) {
        if routing {
            self.today.routing = self.today.routing.wrapping_add(1);
        }
        self.today.total = self.today.total.wrapping_add(1);
    }

    /// The six pairs in the original's order in memory: the five earlier
    /// days (+0x38..+0x5c), the most recent first, then today (+0x60, +0x64).
    pub fn days(&self) -> [Usage; 6] {
        let [a, b, c, d, e] = self.history;
        [a, b, c, d, e, self.today]
    }

    /// The sums of the six pairs, as the Layout rating adds them
    /// (0x4166ee..0x416706): both wrap at 32 bits.
    pub fn totals(&self) -> Usage {
        self.days()
            .into_iter()
            .fold(Usage::default(), |sum, day| Usage {
                total: sum.total.wrapping_add(day.total),
                routing: sum.routing.wrapping_add(day.routing),
            })
    }
}
