//! *(code)* The sound manager's object instances (+0xd4): a hash
//! multimap from a track to each object it plays for, which 1.91 builds
//! with its C++ library's hash table. The order it goes through them,
//! and so the order tracks are placed and let go in, is the table's own.
//!
//! - The table starts with `hashtable(100)` (0x5757de → 0x575b22), so
//!   with 193 buckets: the first prime of the list at 0x666474 that is
//!   not below 100 (0x402a88).
//! - A pair's bucket is its track modulo the bucket count (0x5761c2).
//!   A pair whose track the bucket already has goes right after the
//!   first such node. Any other goes to the front of the bucket.
//! - Before each insertion the table grows (0x5762c7) when it would hold
//!   more pairs than buckets: to the first listed prime not below the new
//!   count. It moves every node, bucket by bucket from the first and
//!   front to back, to the front of its new bucket. So the pairs of one
//!   track, which share a bucket and lie next to each other, come out in
//!   reverse order.
//! - Going through the table (0x5807c2, 0x576be5) takes the buckets in
//!   order, each front to back. Erasing a node (0x43ecfe) keeps the
//!   others' order, and clearing (0x43ed58) keeps the bucket count.

use crate::registry::PRIMES;

/// The first of [`PRIMES`] (0x666474) not below `n`, or the last one
/// (0x402a88).
fn next_prime(n: usize) -> usize {
    PRIMES
        .iter()
        .map(|&p| p as usize)
        .find(|&p| p >= n)
        .unwrap_or(PRIMES[PRIMES.len() - 1] as usize)
}

/// The instance table: buckets of `(track, object)` pairs, each front
/// first.
#[derive(Debug, Clone)]
pub(super) struct Instances {
    buckets: Vec<Vec<(u32, u32)>>,
    len: usize,
}

impl Default for Instances {
    fn default() -> Self {
        Self::new()
    }
}

impl Instances {
    /// An empty table as the manager's constructor makes it
    /// (`hashtable(100)`: 193 buckets).
    pub(super) fn new() -> Self {
        Self {
            buckets: vec![Vec::new(); next_prime(100)],
            len: 0,
        }
    }

    /// How many pairs the table holds.
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// The pairs in the table's own order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.buckets.iter().flatten().copied()
    }

    /// Whether the table holds this pair.
    pub(super) fn contains(&self, pair: (u32, u32)) -> bool {
        self.buckets[self.bucket(pair.0)].contains(&pair)
    }

    /// Whether the table holds a pair of this track.
    pub(super) fn has_track(&self, track: u32) -> bool {
        self.buckets[self.bucket(track)]
            .iter()
            .any(|&(t, _)| t == track)
    }

    /// The objects of a track, in the table's order.
    pub(super) fn objects(&self, track: u32) -> Vec<u32> {
        self.buckets[self.bucket(track)]
            .iter()
            .filter(|&&(t, _)| t == track)
            .map(|&(_, object)| object)
            .collect()
    }

    /// The tracks with pairs, each once, in the table's order (0x57447f
    /// takes each track's range at once). A track's pairs lie next to
    /// each other in its bucket: insertion keeps them together, and
    /// growth moves them together.
    pub(super) fn tracks(&self) -> Vec<u32> {
        let mut tracks: Vec<u32> = Vec::new();
        for (track, _) in self.iter() {
            if tracks.last() != Some(&track) {
                tracks.push(track);
            }
        }
        tracks
    }

    /// Grows the table for one more pair if it needs to, then inserts it
    /// (0x57442d: 0x5762c7, then 0x5761c2). The caller checks it is not
    /// there already.
    pub(super) fn insert(&mut self, pair: (u32, u32)) {
        self.grow(self.len + 1);
        let bucket = self.bucket(pair.0);
        let chain = &mut self.buckets[bucket];
        match chain.iter().position(|&(t, _)| t == pair.0) {
            Some(first) => chain.insert(first + 1, pair),
            None => chain.insert(0, pair),
        }
        self.len += 1;
    }

    /// Keeps only the pairs `keep` accepts, the others in their order.
    pub(super) fn retain(&mut self, mut keep: impl FnMut((u32, u32)) -> bool) {
        for chain in &mut self.buckets {
            chain.retain(|&pair| keep(pair));
        }
        self.len = self.buckets.iter().map(Vec::len).sum();
    }

    /// Empties the table and keeps its bucket count (0x43ed58).
    pub(super) fn clear(&mut self) {
        for chain in &mut self.buckets {
            chain.clear();
        }
        self.len = 0;
    }

    fn bucket(&self, track: u32) -> usize {
        track as usize % self.buckets.len()
    }

    /// 0x5762c7: grows to the first listed prime not below `hint` when
    /// `hint` is above the bucket count. Each node goes to the front of
    /// its new bucket, old buckets first, each front to back.
    fn grow(&mut self, hint: usize) {
        let old = self.buckets.len();
        if hint <= old {
            return;
        }
        let count = next_prime(hint);
        if count <= old {
            return;
        }
        let mut buckets: Vec<Vec<(u32, u32)>> = vec![Vec::new(); count];
        for chain in std::mem::take(&mut self.buckets) {
            for pair in chain {
                buckets[pair.0 as usize % count].insert(0, pair);
            }
        }
        self.buckets = buckets;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_keeps_its_first_object_first_and_buckets_go_in_order() {
        let mut table = Instances::new();
        // 5 and 198 share bucket 5 of 193; 4 is in bucket 4.
        for pair in [(5, 1), (5, 2), (5, 3), (198, 9), (4, 7)] {
            table.insert(pair);
        }
        assert_eq!(
            table.iter().collect::<Vec<_>>(),
            [(4, 7), (198, 9), (5, 1), (5, 3), (5, 2)]
        );
        assert_eq!(table.tracks(), [4, 198, 5]);
        assert_eq!(table.objects(5), [1, 3, 2]);
    }

    #[test]
    fn growing_at_the_194th_pair_turns_each_track_around() {
        let mut table = Instances::new();
        for object in 0..3 {
            table.insert((5, object));
        }
        for track in 1000..1190 {
            table.insert((track, 0));
        }
        assert_eq!(table.len(), 193);
        assert_eq!(table.objects(5), [0, 2, 1]);
        table.insert((2000, 0));
        assert_eq!(table.buckets.len(), 389);
        assert_eq!(table.objects(5), [1, 2, 0]);
        // Clearing keeps the grown bucket count.
        table.clear();
        assert_eq!(table.buckets.len(), 389);
        assert_eq!(table.len(), 0);
    }
}
