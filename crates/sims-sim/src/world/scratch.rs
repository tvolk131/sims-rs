//! Scratch pointer flags and their bit-plane serializer.

use super::*;

/// Bit 0 of [`ScratchPtrs`]: `[object + 0x128]` has been populated by a safe
/// writer (`Expression`, `Random Number`, `Get Direction To`, `Relationship`).
pub const SCRATCH_PTR_SET: u8 = 1 << 0;
/// Bit 1 of [`ScratchPtrs`]: last `[object + 0x128]` writer was `Set To Next`.
pub const SCRATCH_PTR_SET_TO_NEXT: u8 = 1 << 1;
/// Bit 2 of [`ScratchPtrs`]: last `[object + 0x128]` writer was `Expression`.
pub const SCRATCH_PTR_EXPRESSION: u8 = 1 << 2;
/// Bit 3 of [`ScratchPtrs`]: last `[object + 0x128]` writer was `Random Number`
/// or `Get Direction To`.
pub const SCRATCH_PTR_ARG_SLOT: u8 = 1 << 3;

const SCRATCH_DENSE_LIMIT: usize = 4096;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ScratchPtrsInner {
    dense: Vec<u8>,
    overflow: BTreeMap<u16, u8>,
    counts: [usize; 4],
}

impl ScratchPtrsInner {
    #[inline]
    fn get(&self, id: u16) -> u8 {
        let idx = usize::from(id);
        if idx < SCRATCH_DENSE_LIMIT {
            self.dense.get(idx).copied().unwrap_or(0)
        } else {
            self.overflow.get(&id).copied().unwrap_or(0)
        }
    }

    fn set(&mut self, id: u16, mask: u8) {
        let mask = mask & 0x0f;
        let prev = self.get(id);
        if prev == mask {
            return;
        }
        let changed = prev ^ mask;
        for bit in 0..4u8 {
            let flag = 1u8 << bit;
            if changed & flag != 0 {
                if mask & flag != 0 {
                    self.counts[usize::from(bit)] += 1;
                } else {
                    self.counts[usize::from(bit)] -= 1;
                }
            }
        }
        let idx = usize::from(id);
        if idx < SCRATCH_DENSE_LIMIT {
            if mask == 0 {
                if idx < self.dense.len() {
                    self.dense[idx] = 0;
                    while self.dense.last() == Some(&0) {
                        self.dense.pop();
                    }
                }
            } else {
                if idx >= self.dense.len() {
                    self.dense.resize(idx + 1, 0);
                }
                self.dense[idx] = mask;
            }
        } else if mask == 0 {
            self.overflow.remove(&id);
        } else {
            self.overflow.insert(id, mask);
        }
    }
}

/// Compact copy-on-write per-object bitmask consolidating the four
/// `[object + 0x128]` scratch-pointer state flags (`SCRATCH_PTR_*`).
///
/// Cloning is `O(1)` via [`CowBox`]; unmodified flags skip CoW detachment.
#[derive(Debug, Clone, Default, Eq)]
pub struct ScratchPtrs(CowBox<ScratchPtrsInner>);

impl PartialEq for ScratchPtrs {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0) || *self.0 == *other.0
    }
}

impl ScratchPtrs {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn get(&self, id: u16) -> u8 {
        self.0.get(id)
    }

    #[inline]
    pub fn has(&self, id: u16, bit: u8) -> bool {
        self.0.get(id) & bit != 0
    }

    #[inline]
    pub fn set(&mut self, id: u16, mask: u8) {
        let mask = mask & 0x0f;
        if self.0.get(id) == mask {
            return;
        }
        self.0.set(id, mask);
    }

    #[inline]
    pub fn insert_bit(&mut self, id: u16, bit: u8) {
        let prev = self.0.get(id);
        let next = (prev | bit) & 0x0f;
        if prev != next {
            self.0.set(id, next);
        }
    }

    #[inline]
    pub fn remove_bit(&mut self, id: u16, bit: u8) {
        let prev = self.0.get(id);
        let next = prev & !bit;
        if prev != next {
            self.0.set(id, next);
        }
    }

    #[inline]
    pub fn clear_id(&mut self, id: u16) {
        if self.0.get(id) != 0 {
            self.0.set(id, 0);
        }
    }

    /// Reconstructs a `BTreeSet<u16>` of all object IDs having `bit` set.
    pub fn to_btreeset(&self, bit: u8) -> BTreeSet<u16> {
        self.iter_bit(bit).collect()
    }

    /// Builds [`ScratchPtrs`] from the four legacy `BTreeSet<u16>` sets
    /// (used when hydrating saved lots).
    pub fn from_btreesets(
        set: &BTreeSet<u16>,
        set_to_next: &BTreeSet<u16>,
        expression: &BTreeSet<u16>,
        arg_slot: &BTreeSet<u16>,
    ) -> Self {
        let mut inner = ScratchPtrsInner::default();
        for &id in set {
            inner.set(id, inner.get(id) | SCRATCH_PTR_SET);
        }
        for &id in set_to_next {
            inner.set(id, inner.get(id) | SCRATCH_PTR_SET_TO_NEXT);
        }
        for &id in expression {
            inner.set(id, inner.get(id) | SCRATCH_PTR_EXPRESSION);
        }
        for &id in arg_slot {
            inner.set(id, inner.get(id) | SCRATCH_PTR_ARG_SLOT);
        }
        Self(CowBox::new(inner))
    }

    /// Iterates all object IDs with `bit` set in strictly ascending order.
    pub fn iter_bit(&self, bit: u8) -> impl Iterator<Item = u16> + '_ {
        let dense = self
            .0
            .dense
            .iter()
            .enumerate()
            .filter(move |&(_, &m)| m & bit != 0)
            .map(|(i, _)| i as u16);
        let overflow = self
            .0
            .overflow
            .iter()
            .filter(move |&(_, &m)| m & bit != 0)
            .map(|(&id, _)| id);
        dense.chain(overflow)
    }

    /// Number of object IDs having `bit` (a single `SCRATCH_PTR_*` flag) set.
    #[inline]
    pub fn count_bit(&self, bit: u8) -> usize {
        debug_assert!(bit.is_power_of_two() && bit <= 0x08);
        self.0.counts[bit.trailing_zeros() as usize]
    }

    /// Zero-allocation [`Serialize`] adapter that emits the exact `postcard`
    /// wire representation of `BTreeSet<u16>` for `bit`.
    #[inline]
    pub fn serialize_bit(&self, bit: u8) -> ScratchPtrBitSerialize<'_> {
        ScratchPtrBitSerialize { ptrs: self, bit }
    }
}

/// Zero-allocation `Serialize` adapter emitting a single bit plane of
/// [`ScratchPtrs`] identically to `BTreeSet<u16>`.
pub struct ScratchPtrBitSerialize<'a> {
    ptrs: &'a ScratchPtrs,
    bit: u8,
}

impl Serialize for ScratchPtrBitSerialize<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let len = self.ptrs.count_bit(self.bit);
        let mut seq = serializer.serialize_seq(Some(len))?;
        for id in self.ptrs.iter_bit(self.bit) {
            seq.serialize_element(&id)?;
        }
        seq.end()
    }
}
