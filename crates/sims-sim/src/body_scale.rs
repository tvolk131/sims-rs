//! The body's scale: the matrix a person's body node holds (node `+0x68`),
//! which the person's tick samples from person data word 85 and keeps.
//!
//! The person's tick (0x45cc8c) runs the object's tick (0x4521f7) and keeps
//! what it returned. Then, whatever that was (`0x45cca3..0x45cd14`):
//!
//! 1. When object data word 34 (`+0x8e`) is not 0, it goes on
//!    (`0x45cca8`).
//! 2. When the tick it was given is not a multiple of 10 (a signed `idiv`
//!    by 10 with a remainder, `0x45ccb1..0x45ccbb`), it goes on.
//! 3. It multiplies word 85 (`+0x636`) by 0.01 ([`body_scale`]). When the
//!    product is not above 0.4 and below 10.0, it goes on
//!    (`0x45ccbd..0x45cce7`).
//! 4. Otherwise it sets the body node's scale to the product on all three
//!    axes (`0x45cce9..0x45cd0b`, the person's virtual `+0x8c`, then the
//!    node's `+0xac`, then 0x5a0932 with one float three times).
//!
//! It only then tests what the object's tick returned (`0x45cd14`), so a
//! person whose object tick returns false is still sampled. A skipped
//! sample leaves the node's scale as the last applied sample left it. A
//! new node starts at the identity (0x5a0646, from 0x584a78 and 0x588367,
//! which calls 0x5a0932 with three ones at `0x5a06bf`), and the saved
//! person holds word 85 but no applied scale, so a person made or read by
//! a load starts at 1.0. The port keeps the applied scale in
//! [`World::body_scales`].

use crate::World;
use sims_core::{Ext, F32};
use std::collections::{BTreeMap, BTreeSet};

/// The person data word that holds the body's scale, in hundredths (word
/// 85, `+0x636` of the person).
pub const BODY_SCALE: usize = 85;

/// The object data word that stops the sample when it is not 0 (word 34,
/// `+0x8e`; the same word stops the motives' decay).
pub const SAMPLE_HOLD: usize = 34;

/// The person's tick samples the scale on ticks that are multiples of this
/// (`0x45ccb3`).
pub const SAMPLE_PERIOD: i32 = 10;

/// The scale the person's tick takes from body-scale word `word`, or
/// `None` when the tick leaves the body's scale as it was
/// (0x45ccbd..0x45cd0b).
///
/// The tick multiplies the word by the float 0.01 (`[0x667420]`, which is
/// 0.0099999998). It applies the product only when it is above the double
/// 0.4 (`[0x667418]`) and below the double 10.0 (`[0x667410]`). The
/// product is compared as it is in the register (`0x45ccde`) and stored
/// as a float (`0x45ccd6`). The port assumes the single-precision control
/// the simulation's tick is taken to run with ([`Ext::single`]); that
/// control was observed in the room update, not measured at the person
/// tick. Under it, words 41 to 999 apply, and 0, negative words, 40 and
/// below, and 1000 and above do not. At a wider precision word 1000's
/// product (about 9.9999998) would pass and store 10.0.
pub fn body_scale(word: i16) -> Option<F32> {
    let hundredth = F32::from_bits(0x3c23_d70a);
    let product = (Ext::from_i32(word.into()) * hundredth.ext()).single();
    let above = Ext::from_f64_bits(0x3fd9_9999_9999_999a); // 0.4
    let below = Ext::from_f64_bits(0x4024_0000_0000_0000); // 10.0
    (product > above && product < below).then(|| product.to_f32())
}

/// The scale `scale` puts the body node's matrix at: `None` for the
/// identity.
///
/// 0x5a0932 copies the identity (flag `+0x40` set, `[0x6fe760]`) when all
/// three scales are within 1e-6 (`[0x67343c]`) of 1.0 (`[0x666748]`).
/// Otherwise it builds the diagonal matrix of the three, with 1 and `+0`
/// elsewhere (`0x5a09ae..0x5a0a14`). The tick passes one float three
/// times, so the scale is uniform. Word 100 stores exactly 1.0.
pub fn node_scale(scale: F32) -> Option<F32> {
    let one = F32::from_bits(0x3f80_0000);
    let epsilon = F32::from_bits(0x3586_37bd); // 1e-6
    ((scale.ext() - one.ext()).single().abs() > epsilon.ext()).then_some(scale)
}

/// Reads the body scales a snapshot holds ([`World::body_scales`],
/// postcard) from the front of `bytes`, and returns them with the bytes
/// after them. The IDs must rise, as the map writes them: a repeated ID,
/// which a map read would take the last of, is refused. What the scales
/// are is checked by [`World::check_body_scales`].
pub fn take_body_scales(bytes: &[u8]) -> Result<(BTreeMap<u16, F32>, &[u8]), String> {
    let (pairs, rest) =
        postcard::take_from_bytes::<Vec<(u16, F32)>>(bytes).map_err(|e| e.to_string())?;
    if pairs.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
        return Err("person IDs that repeat or do not rise".into());
    }
    Ok((pairs.into_iter().collect(), rest))
}

impl World {
    /// The person's tick's sample of person `id`'s body scale
    /// (`0x45cca8..0x45cd0b`; see the module's documentation) on tick
    /// `tick`: when the person's object data word 34 is 0, `tick` is a
    /// multiple of 10 and word 85 gives a scale ([`body_scale`]), the body
    /// node takes that scale ([`World::body_scales`]). Returns whether it
    /// did. Anything else, or an object that is missing or not a person,
    /// leaves the scale the node holds.
    pub fn sample_body_scale(&mut self, id: u16, tick: i32) -> bool {
        let Some(object) = self.objects.get(&id) else {
            return false;
        };
        let Some(person) = object.person.as_ref() else {
            return false;
        };
        if object.data.get(SAMPLE_HOLD).copied().unwrap_or(0) != 0 || tick % SAMPLE_PERIOD != 0 {
            return false;
        }
        let Some(scale) = person.data.get(BODY_SCALE).copied().and_then(body_scale) else {
            return false;
        };
        match node_scale(scale) {
            Some(scale) => self.body_scales.insert(id, scale),
            None => self.body_scales.remove(&id),
        };
        true
    }

    /// The scale person `id`'s body node holds ([`World::body_scales`]):
    /// `None` for the identity, which a node starts with.
    pub fn body_scale(&self, id: u16) -> Option<F32> {
        self.body_scales.get(&id).copied()
    }

    /// Whether `scales` could be [`World::body_scales`] for this lot, as a
    /// snapshot that holds them must: at least one, each for a person on
    /// the lot, and each a scale some word gives ([`body_scale`]) other
    /// than the identity.
    pub fn check_body_scales(&self, scales: &BTreeMap<u16, F32>) -> Result<(), String> {
        if scales.is_empty() {
            return Err("none, where the part is written only to hold one".into());
        }
        // Every scale a sample stores other than the identity.
        let stored: BTreeSet<u32> = (i16::MIN..=i16::MAX)
            .filter_map(body_scale)
            .filter_map(node_scale)
            .map(F32::to_bits)
            .collect();
        for (&id, &scale) in scales {
            if !self.objects.get(&id).is_some_and(|o| o.person.is_some()) {
                return Err(format!(
                    "one for object {id}, which is not a person on the lot"
                ));
            }
            if !stored.contains(&scale.to_bits()) {
                return Err(format!(
                    "{} for person {id}, which no sample stores",
                    scale.to_f32()
                ));
            }
        }
        Ok(())
    }

    /// Puts person `id`'s body node back at the identity, as a new node
    /// starts (0x5a0646): for a person made, or read by a load.
    pub fn reset_body_scale(&mut self, id: u16) {
        self.body_scales.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_41_to_999_apply_and_word_100_is_the_identity() {
        for word in [i16::MIN, -100, -1, 0, 1, 40, 1000, 1001, i16::MAX] {
            assert_eq!(body_scale(word), None, "word {word}");
        }
        for (word, bits) in [
            (41, 0x3ed1_eb85),
            (99, 0x3f7d_70a3),
            (100, 0x3f80_0000),
            (200, 0x4000_0000),
            (999, 0x411f_d70a),
        ] {
            assert_eq!(
                body_scale(word).map(F32::to_bits),
                Some(bits),
                "word {word}"
            );
        }
        assert_eq!(body_scale(100).and_then(node_scale), None);
        for word in [41, 99, 101, 200, 999] {
            assert_eq!(
                body_scale(word).and_then(node_scale).map(F32::to_bits),
                body_scale(word).map(F32::to_bits),
                "word {word}"
            );
        }
    }
}
