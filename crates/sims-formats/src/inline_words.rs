//! [`InlineWords`]: a list of 16-bit words that keeps up to
//! [`InlineWords::INLINE`] of them inline and only spills to the heap past
//! that.
//!
//! Object temps and a frame's parameters and locals are almost always eight
//! words or fewer, and the interpreter copies them whenever it pushes a
//! frame or copies an object on write. Keeping them inline saves a heap
//! allocation (and the free) each time.
//!
//! The type serializes and deserializes exactly as `Vec<i16>` does: a
//! length-prefixed sequence. Saves, co-op messages and [`World`] hashes
//! therefore stay byte for byte what they were.
//!
//! [`World`]: https://docs.rs/sims-sim

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Deref, DerefMut};

/// Up to eight `i16`s held inline; more go to a `Vec`. Dereferences to a
/// slice, compares and prints as one, and serializes as `Vec<i16>`.
#[derive(Clone)]
pub struct InlineWords(Repr);

#[derive(Clone)]
enum Repr {
    Inline {
        len: u8,
        words: [i16; InlineWords::INLINE],
    },
    Heap(Vec<i16>),
}

impl InlineWords {
    /// How many words fit without a heap allocation.
    pub const INLINE: usize = 8;

    /// An empty list.
    #[inline]
    pub const fn new() -> Self {
        Self(Repr::Inline {
            len: 0,
            words: [0; Self::INLINE],
        })
    }

    /// `len` copies of `word`.
    pub fn from_elem(word: i16, len: usize) -> Self {
        if len <= Self::INLINE {
            Self(Repr::Inline {
                // `len` fits: it is at most `INLINE`.
                len: len as u8,
                words: [word; Self::INLINE],
            })
        } else {
            Self(Repr::Heap(vec![word; len]))
        }
    }

    /// The words as a slice.
    #[inline]
    pub fn as_slice(&self) -> &[i16] {
        match &self.0 {
            Repr::Inline { len, words } => &words[..usize::from(*len)],
            Repr::Heap(v) => v,
        }
    }

    /// The words as a mutable slice.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [i16] {
        match &mut self.0 {
            Repr::Inline { len, words } => &mut words[..usize::from(*len)],
            Repr::Heap(v) => v,
        }
    }

    /// Moves the words to the heap, keeping their order, and returns that
    /// `Vec` to change.
    fn spill(&mut self, additional: usize) -> &mut Vec<i16> {
        if let Repr::Inline { len, words } = &self.0 {
            let len = usize::from(*len);
            let mut v = Vec::with_capacity(len + additional);
            v.extend_from_slice(&words[..len]);
            self.0 = Repr::Heap(v);
        }
        match &mut self.0 {
            Repr::Heap(v) => v,
            Repr::Inline { .. } => unreachable!("spilled above"),
        }
    }

    /// Appends `word`.
    #[inline]
    pub fn push(&mut self, word: i16) {
        match &mut self.0 {
            Repr::Inline { len, words } if usize::from(*len) < Self::INLINE => {
                words[usize::from(*len)] = word;
                *len += 1;
            }
            _ => self.spill(1).push(word),
        }
    }

    /// Removes and returns the last word.
    #[inline]
    pub fn pop(&mut self) -> Option<i16> {
        match &mut self.0 {
            Repr::Inline { len, words } => {
                let n = usize::from(*len);
                let last = n.checked_sub(1)?;
                *len -= 1;
                Some(words[last])
            }
            Repr::Heap(v) => v.pop(),
        }
    }

    /// Appends every word of `words`.
    pub fn extend_from_slice(&mut self, more: &[i16]) {
        match &mut self.0 {
            Repr::Inline { len, words } if usize::from(*len) + more.len() <= Self::INLINE => {
                let n = usize::from(*len);
                words[n..n + more.len()].copy_from_slice(more);
                // At most `INLINE`, checked above.
                *len = (n + more.len()) as u8;
            }
            _ => self.spill(more.len()).extend_from_slice(more),
        }
    }

    /// Shortens the list to `new_len` words, or pads it with `word` up to
    /// `new_len`, as `Vec::resize`.
    pub fn resize(&mut self, new_len: usize, word: i16) {
        match &mut self.0 {
            Repr::Inline { len, words } if new_len <= Self::INLINE => {
                let n = usize::from(*len);
                if new_len > n {
                    words[n..new_len].fill(word);
                }
                // At most `INLINE`, checked above.
                *len = new_len as u8;
            }
            Repr::Heap(v) => v.resize(new_len, word),
            Repr::Inline { .. } => {
                let more = new_len - self.len();
                self.spill(more).resize(new_len, word);
            }
        }
    }

    /// Keeps the first `new_len` words, as `Vec::truncate`.
    pub fn truncate(&mut self, new_len: usize) {
        match &mut self.0 {
            Repr::Inline { len, .. } => {
                if new_len < usize::from(*len) {
                    // Below the current length, so at most `INLINE`.
                    *len = new_len as u8;
                }
            }
            Repr::Heap(v) => v.truncate(new_len),
        }
    }

    /// Removes every word.
    pub fn clear(&mut self) {
        self.truncate(0);
    }

    /// Inserts `word` at `index`, moving the later words up, as
    /// `Vec::insert` (panicking when `index > len`).
    pub fn insert(&mut self, index: usize, word: i16) {
        match &mut self.0 {
            Repr::Inline { len, words } if usize::from(*len) < Self::INLINE => {
                let n = usize::from(*len);
                assert!(index <= n, "insertion index {index} past length {n}");
                words.copy_within(index..n, index + 1);
                words[index] = word;
                *len += 1;
            }
            _ => self.spill(1).insert(index, word),
        }
    }

    /// Removes and returns the word at `index`, moving the later words
    /// down, as `Vec::remove` (panicking when `index >= len`).
    pub fn remove(&mut self, index: usize) -> i16 {
        match &mut self.0 {
            Repr::Inline { len, words } => {
                let n = usize::from(*len);
                assert!(index < n, "removal index {index} past length {n}");
                let word = words[index];
                words.copy_within(index + 1..n, index);
                *len -= 1;
                word
            }
            Repr::Heap(v) => v.remove(index),
        }
    }

    /// The words as a new `Vec`.
    pub fn into_vec(self) -> Vec<i16> {
        match self.0 {
            Repr::Inline { len, words } => words[..usize::from(len)].to_vec(),
            Repr::Heap(v) => v,
        }
    }

    /// Whether the words are held inline (no heap allocation).
    pub fn is_inline(&self) -> bool {
        matches!(self.0, Repr::Inline { .. })
    }
}

impl Default for InlineWords {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for InlineWords {
    type Target = [i16];

    #[inline]
    fn deref(&self) -> &[i16] {
        self.as_slice()
    }
}

impl DerefMut for InlineWords {
    #[inline]
    fn deref_mut(&mut self) -> &mut [i16] {
        self.as_mut_slice()
    }
}

impl AsRef<[i16]> for InlineWords {
    fn as_ref(&self) -> &[i16] {
        self
    }
}

impl fmt::Debug for InlineWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As a `Vec<i16>` prints.
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl PartialEq for InlineWords {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for InlineWords {}

impl std::hash::Hash for InlineWords {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl PartialEq<[i16]> for InlineWords {
    fn eq(&self, other: &[i16]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[i16]> for InlineWords {
    fn eq(&self, other: &&[i16]) -> bool {
        self.as_slice() == *other
    }
}

impl PartialEq<Vec<i16>> for InlineWords {
    fn eq(&self, other: &Vec<i16>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[i16; N]> for InlineWords {
    fn eq(&self, other: &[i16; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<InlineWords> for Vec<i16> {
    fn eq(&self, other: &InlineWords) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl From<Vec<i16>> for InlineWords {
    fn from(v: Vec<i16>) -> Self {
        if v.len() <= Self::INLINE {
            Self::from(v.as_slice())
        } else {
            Self(Repr::Heap(v))
        }
    }
}

impl From<&[i16]> for InlineWords {
    fn from(s: &[i16]) -> Self {
        if s.len() <= Self::INLINE {
            let mut words = [0; Self::INLINE];
            words[..s.len()].copy_from_slice(s);
            Self(Repr::Inline {
                // At most `INLINE`, checked above.
                len: s.len() as u8,
                words,
            })
        } else {
            Self(Repr::Heap(s.to_vec()))
        }
    }
}

impl From<&Vec<i16>> for InlineWords {
    fn from(v: &Vec<i16>) -> Self {
        Self::from(v.as_slice())
    }
}

impl<const N: usize> From<[i16; N]> for InlineWords {
    fn from(a: [i16; N]) -> Self {
        Self::from(a.as_slice())
    }
}

impl From<InlineWords> for Vec<i16> {
    fn from(w: InlineWords) -> Self {
        w.into_vec()
    }
}

impl FromIterator<i16> for InlineWords {
    fn from_iter<I: IntoIterator<Item = i16>>(iter: I) -> Self {
        let mut words = Self::new();
        words.extend(iter);
        words
    }
}

impl Extend<i16> for InlineWords {
    fn extend<I: IntoIterator<Item = i16>>(&mut self, iter: I) {
        for word in iter {
            self.push(word);
        }
    }
}

impl<'a> Extend<&'a i16> for InlineWords {
    fn extend<I: IntoIterator<Item = &'a i16>>(&mut self, iter: I) {
        self.extend(iter.into_iter().copied());
    }
}

impl<'a> IntoIterator for &'a InlineWords {
    type Item = &'a i16;
    type IntoIter = std::slice::Iter<'a, i16>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl<'a> IntoIterator for &'a mut InlineWords {
    type Item = &'a mut i16;
    type IntoIter = std::slice::IterMut<'a, i16>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_mut_slice().iter_mut()
    }
}

impl IntoIterator for InlineWords {
    type Item = i16;
    type IntoIter = std::vec::IntoIter<i16>;

    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl Serialize for InlineWords {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // `Vec<i16>`'s own encoding: a sequence with its length.
        self.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for InlineWords {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<i16>::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::InlineWords;

    fn check(w: &InlineWords, v: &[i16]) {
        assert_eq!(w.as_slice(), v);
        assert_eq!(w.len(), v.len());
        assert_eq!(format!("{w:?}"), format!("{:?}", v.to_vec()));
        assert_eq!(
            serde_json::to_string(w).unwrap(),
            serde_json::to_string(&v.to_vec()).unwrap()
        );
    }

    #[test]
    fn inline_words_act_as_a_vec_across_the_spill() {
        let mut w = InlineWords::new();
        let mut v: Vec<i16> = Vec::new();
        for n in 0..20 {
            w.push(n);
            v.push(n);
            check(&w, &v);
            assert_eq!(w.is_inline(), v.len() <= InlineWords::INLINE);
        }
        assert_eq!(w.pop(), v.pop());
        w.truncate(3);
        v.truncate(3);
        check(&w, &v);
        w.insert(1, 77);
        v.insert(1, 77);
        check(&w, &v);
        assert_eq!(w.remove(0), v.remove(0));
        check(&w, &v);
        w.resize(12, -1);
        v.resize(12, -1);
        check(&w, &v);
        w.resize(2, 5);
        v.resize(2, 5);
        check(&w, &v);
        w.extend_from_slice(&[1, 2, 3]);
        v.extend_from_slice(&[1, 2, 3]);
        check(&w, &v);
        w.clear();
        v.clear();
        check(&w, &v);
        assert_eq!(w.pop(), None);
    }

    #[test]
    fn inline_words_stay_inline_up_to_eight() {
        let mut w = InlineWords::new();
        w.resize(8, 3);
        assert!(w.is_inline());
        w.insert(0, 1);
        assert!(!w.is_inline());
        check(&w, &[1, 3, 3, 3, 3, 3, 3, 3, 3]);
        let mut w = InlineWords::from_elem(4, 7);
        w.insert(7, 9);
        assert!(w.is_inline());
        check(&w, &[4, 4, 4, 4, 4, 4, 4, 9]);
        assert!(InlineWords::from(vec![0; 8]).is_inline());
        assert!(!InlineWords::from(vec![0; 9]).is_inline());
        let r: Vec<i16> = serde_json::from_str::<InlineWords>("[1,2,3]")
            .unwrap()
            .into();
        assert_eq!(r, vec![1, 2, 3]);
    }
}
