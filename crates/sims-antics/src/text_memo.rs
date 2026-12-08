//! A process-wide memo of pure functions of a text: the `.air` lexer and parser results that
//! the v2 lowering and the `.air` backend read many times over for the same text (a `raw { .. }`
//! block's code, which every build of its object reads again, or a finished tree, which most
//! trial builds of a lift or `lint --fix` leave as it was).
//!
//! An entry is the function's result for its key for good, so a hit is the value a fresh call
//! gives. The memo is bounded: once it holds more than its byte budget (keys and the caller's
//! estimate of each value) it starts over empty.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, RwLock};

/// One memo: `key text -> value`, with its byte budget.
pub(crate) struct TextMemo<V> {
    map: RwLock<(BTreeMap<Box<str>, V>, usize)>,
    budget: usize,
}

impl<V: Clone> TextMemo<V> {
    /// An empty memo that starts over once it holds `budget` bytes.
    pub(crate) const fn new(budget: usize) -> Self {
        Self {
            map: RwLock::new((BTreeMap::new(), 0)),
            budget,
        }
    }

    /// The value for `key`: the memo's, or `compute()`'s (which the memo keeps, weighing
    /// `weight(&value)` bytes besides the key's).
    pub(crate) fn get_or(
        &self,
        key: &str,
        compute: impl FnOnce() -> V,
        weight: impl FnOnce(&V) -> usize,
    ) -> V {
        if let Some(hit) = self
            .map
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .get(key)
        {
            return hit.clone();
        }
        let value = compute();
        let bytes = key.len() + weight(&value) + 64;
        if bytes <= self.budget {
            let mut map = self.map.write().unwrap_or_else(PoisonError::into_inner);
            // Another thread may have stored the key since the read: keep and return its
            // entry rather than count this one against the budget (and start over for
            // nothing), so every caller shares one value per key.
            if let Some(stored) = map.0.get(key) {
                return stored.clone();
            }
            if map.1 + bytes > self.budget {
                *map = (BTreeMap::new(), 0);
            }
            map.0.insert(key.into(), value.clone());
            map.1 += bytes;
        }
        value
    }
}

/// A shared result: the value, or the error a fresh call gives.
pub(crate) type Shared<T> = std::result::Result<Arc<T>, crate::error::Error>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A key another caller stored while this one computed it (here, re-entrantly; in
    /// `check-corpus`, another job) keeps that entry and evicts nothing.
    #[test]
    fn a_key_stored_meanwhile_does_not_start_the_memo_over() {
        // Room for two entries of 65 bytes, not three.
        let memo = TextMemo::<u32>::new(150);
        let computed = Cell::new(0);
        let get = |key: &str, value: u32| {
            memo.get_or(
                key,
                || {
                    computed.set(computed.get() + 1);
                    value
                },
                |_| 0,
            )
        };
        assert_eq!(get("a", 1), 1);
        let k = memo.get_or("k", || get("k", 2), |_| 0);
        assert_eq!(k, 2);
        assert_eq!(computed.get(), 2);
        assert_eq!(get("a", 9), 1, "'a' is still held");
        assert_eq!(computed.get(), 2);
    }

    /// A caller whose key another caller stored meanwhile gets the stored value, not its own:
    /// one shared value per key (an `Arc` of lazily read facts is read once).
    #[test]
    fn a_key_stored_meanwhile_returns_the_stored_value() {
        let memo = TextMemo::<Arc<u32>>::new(1 << 10);
        let inner = std::cell::OnceCell::new();
        let outer = memo.get_or(
            "k",
            || {
                let _ = inner.set(memo.get_or("k", || Arc::new(1), |_| 0));
                Arc::new(1)
            },
            |_| 0,
        );
        assert!(Arc::ptr_eq(&outer, inner.get().expect("stored")));
    }
}
