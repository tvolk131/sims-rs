//! *(code)* The original's smart list (vtable `0x6719ac`, made at
//! `0x57d273`): a hit list that does not repeat itself soon. It keeps
//! two lists, the items not chosen lately (`fresh`, +4) and those chosen
//! lately, oldest first (`played`, +8), and a count (`crit`, +0xc) of
//! how many may stay played. Unless `smart_setcrit` fixed it (+0x10),
//! `crit` is half the items, recounted on every add and remove.
//!
//! - **Add** (`0x5803e4`): to the front of `fresh`, so a list built
//!   item by item (the HOT reader's `[GlobalHitList]` lines, `0x57bab9`,
//!   and the stations, `0x574e74`) holds them last first.
//! - **Remove** (`0x58038e`): every copy, from both lists.
//! - **Clear** (`smart_removeall`, `0x57f114`): both lists; `crit` and
//!   whether it is fixed stay.
//! - **Choose** (slot 0, `0x58041e`): with `fresh` not empty, a random
//!   one of it (the manager's generator, `0x5bc882`) moves to the back
//!   of `played`, then while `played` holds more than `crit` its front
//!   goes back to the back of `fresh`. With `fresh` empty, the front of
//!   `played` moves to its back, with no random draw. With both empty
//!   the original reads past its list; `smart_choose` (`0x57f166`)
//!   refuses that case first (`0x57f198`), but kind 53 (`0x573f1b..
//!   0x573f24`) does not, and a script can empty a shared list
//!   (`smart_setlist` then `smart_removeall` or `smart_remove`). Here
//!   that choice is `None`, and kind 53 reports it and writes and starts
//!   nothing.

use std::collections::VecDeque;

/// The most items a script's `smart_add` may bring a list to here. The
/// original has no bound; a routine that adds in a loop would grow its
/// list until memory runs out. At this many, [`SmartList::add`] refuses
/// and the routine stops. A list a sound table builds
/// ([`SmartList::from_items`]) is bounded by the HOT reader instead
/// ([`crate::hot::MAX_HIT_LIST_ENTRIES`] across a file's lists) and may
/// hold more, in which case every `smart_add` to it is refused.
pub(super) const MAX_ITEMS: usize = 1 << 16;

/// One smart list (see the module documentation).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SmartList {
    fresh: VecDeque<u32>,
    played: VecDeque<u32>,
    crit: i32,
    fixed: bool,
}

impl SmartList {
    /// The list a sound table's line or a station builds: each item
    /// added in turn.
    pub(super) fn from_items(items: &[u32]) -> Self {
        let mut list = Self::default();
        for &item in items {
            list.fresh.push_front(item);
        }
        list.recount();
        list
    }

    /// How many items it holds, chosen lately or not.
    pub(super) fn len(&self) -> usize {
        self.fresh.len() + self.played.len()
    }

    /// Adds an item to the front of `fresh` (`0x5803e4`), or `false`
    /// when the list already holds [`MAX_ITEMS`].
    pub(super) fn add(&mut self, item: u32) -> bool {
        if self.len() >= MAX_ITEMS {
            return false;
        }
        self.fresh.push_front(item);
        self.recount();
        true
    }

    /// Removes every copy of an item from both lists (`0x58038e`).
    pub(super) fn remove(&mut self, item: u32) {
        self.fresh.retain(|&i| i != item);
        self.played.retain(|&i| i != item);
        self.recount();
    }

    /// Empties both lists, letting go of their memory; `crit` stays
    /// (`0x57f114`, and a fresh start's own list, `0x57db85..0x57dba7`).
    pub(super) fn clear(&mut self) {
        self.fresh = VecDeque::new();
        self.played = VecDeque::new();
    }

    /// Fixes `crit` (`smart_setcrit`, `0x57f14a..0x57f153`): adds and
    /// removes no longer recount it.
    pub(super) fn set_crit(&mut self, crit: i32) {
        self.crit = crit;
        self.fixed = true;
    }

    /// Chooses an item (`0x58041e`), drawing from `random` (a number
    /// below its argument) when `fresh` is not empty; `None` when the
    /// list is empty.
    pub(super) fn choose(&mut self, random: impl FnOnce(u32) -> u32) -> Option<u32> {
        if self.fresh.is_empty() {
            let item = self.played.pop_front()?;
            self.played.push_back(item);
            return Some(item);
        }
        let at = random(self.fresh.len() as u32) as usize;
        let item = self.fresh.remove(at.min(self.fresh.len() - 1))?;
        self.played.push_back(item);
        // The original compares signed (`0x5804b8`): a negative `crit`
        // sends every played item back. It stops when `played` is empty
        // only because the count is then 0; a negative `crit` would read
        // past the list, which here ends the loop instead.
        while i64::try_from(self.played.len()).unwrap_or(i64::MAX) > i64::from(self.crit) {
            let Some(back) = self.played.pop_front() else {
                break;
            };
            self.fresh.push_back(back);
        }
        Some(item)
    }

    /// Unless fixed, `crit` is half the items, rounded down
    /// (`0x5803f7..0x580413`, `0x5803bf..0x5803d9`).
    fn recount(&mut self) {
        if !self.fixed {
            self.crit = (self.len() >> 1) as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(fresh: &[u32], played: &[u32], crit: i32, fixed: bool) -> SmartList {
        SmartList {
            fresh: fresh.iter().copied().collect(),
            played: played.iter().copied().collect(),
            crit,
            fixed,
        }
    }

    #[test]
    fn built_lists_hold_their_items_last_first_with_half_as_crit() {
        assert_eq!(
            SmartList::from_items(&[1, 2, 3, 4, 5]),
            list(&[5, 4, 3, 2, 1], &[], 2, false)
        );
        assert_eq!(SmartList::from_items(&[]), list(&[], &[], 0, false));
        assert_eq!(SmartList::from_items(&[7]), list(&[7], &[], 0, false));
    }

    #[test]
    fn adds_and_removes_recount_crit_unless_it_is_fixed() {
        let mut l = SmartList::from_items(&[1, 2, 3]);
        assert!(l.add(9));
        assert_eq!(l, list(&[9, 3, 2, 1], &[], 2, false));
        l.played.push_back(9);
        l.remove(9);
        assert_eq!(l, list(&[3, 2, 1], &[], 1, false));
        l.set_crit(-4);
        assert!(l.add(3));
        l.remove(1);
        assert_eq!(l, list(&[3, 3, 2], &[], -4, true));
        l.remove(42);
        assert_eq!(l.len(), 3);
    }

    #[test]
    fn clearing_keeps_crit_and_whether_it_is_fixed() {
        let mut l = list(&[1, 2], &[3], 5, true);
        l.clear();
        assert_eq!(l, list(&[], &[], 5, true));
        let mut l = SmartList::from_items(&[1, 2, 3, 4]);
        l.clear();
        assert_eq!(l, list(&[], &[], 2, false));
    }

    #[test]
    fn a_choice_moves_to_played_and_the_oldest_past_crit_comes_back() {
        // Fresh 4,3,2,1; crit 2.
        let mut l = SmartList::from_items(&[1, 2, 3, 4]);
        assert_eq!(l.choose(|n| n - 1), Some(1));
        assert_eq!(l, list(&[4, 3, 2], &[1], 2, false));
        assert_eq!(l.choose(|_| 0), Some(4));
        assert_eq!(l, list(&[3, 2], &[1, 4], 2, false));
        // A third choice leaves three played: the oldest goes back.
        assert_eq!(l.choose(|_| 1), Some(2));
        assert_eq!(l, list(&[3, 1], &[4, 2], 2, false));
    }

    #[test]
    fn the_random_draw_is_below_the_fresh_count() {
        let mut l = SmartList::from_items(&[1, 2, 3, 4, 5, 6]);
        let mut asked = Vec::new();
        for _ in 0..4 {
            l.choose(|n| {
                asked.push(n);
                0
            });
        }
        // Crit 3: fresh 6, 5, 4, then 3 again (one went back).
        assert_eq!(asked, [6, 5, 4, 3]);
    }

    #[test]
    fn with_fresh_empty_played_rotates_without_a_draw() {
        let mut l = list(&[], &[1, 2, 3], 9, true);
        let choose = |l: &mut SmartList| l.choose(|_| panic!("no draw"));
        assert_eq!(choose(&mut l), Some(1));
        assert_eq!(choose(&mut l), Some(2));
        assert_eq!(l, list(&[], &[3, 1, 2], 9, true));
    }

    #[test]
    fn crit_zero_never_repeats_from_played_and_negative_crit_empties_it() {
        let mut l = SmartList::from_items(&[1]);
        assert_eq!(l.choose(|_| 0), Some(1));
        assert_eq!(l, list(&[1], &[], 0, false));
        let mut l = list(&[1, 2], &[3, 4], -1, true);
        assert_eq!(l.choose(|_| 1), Some(2));
        assert_eq!(l, list(&[1, 3, 4, 2], &[], -1, true));
        // A large fixed crit keeps everything played, then rotates.
        let mut l = list(&[1, 2], &[], 100, true);
        assert_eq!(l.choose(|_| 0), Some(1));
        assert_eq!(l.choose(|_| 0), Some(2));
        assert_eq!(l.choose(|_| panic!("no draw")), Some(1));
    }

    #[test]
    fn an_empty_list_chooses_nothing_and_a_full_one_refuses_adds() {
        let mut l = SmartList::default();
        assert_eq!(l.choose(|_| panic!("no draw")), None);
        let mut l = SmartList::from_items(&vec![0; MAX_ITEMS - 1]);
        assert!(l.add(1));
        assert!(!l.add(2));
        assert_eq!(l.len(), MAX_ITEMS);
        assert_eq!(l.crit, (MAX_ITEMS / 2) as i32);
    }
}
