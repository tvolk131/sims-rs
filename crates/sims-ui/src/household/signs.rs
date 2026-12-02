//! Zodiac signs: the trait profiles, the saved sign and the nearest sign.

use super::*;

/// The person data words the sign is worked out from (0x6c5be4):
/// Outgoing, Nice, Playful, Neat and Active.
const ZODIAC_TRAITS: [usize; 5] = [6, 2, 5, 7, 3];

/// Each sign's traits, in [`ZODIAC_TRAITS`]' order, in points
/// (0x6c5bf8), Aries first.
pub(super) const ZODIAC_PROFILES: [[f32; 5]; 12] = [
    [8.0, 3.0, 3.0, 5.0, 6.0],
    [5.0, 4.0, 8.0, 5.0, 3.0],
    [7.0, 3.0, 3.0, 4.0, 8.0],
    [3.0, 6.0, 4.0, 6.0, 6.0],
    [10.0, 3.0, 4.0, 4.0, 4.0],
    [2.0, 5.0, 3.0, 9.0, 6.0],
    [8.0, 7.0, 6.0, 2.0, 2.0],
    [5.0, 3.0, 3.0, 6.0, 8.0],
    [3.0, 4.0, 7.0, 2.0, 9.0],
    [4.0, 5.0, 8.0, 7.0, 1.0],
    [4.0, 6.0, 7.0, 4.0, 4.0],
    [3.0, 7.0, 3.0, 5.0, 7.0],
];

/// The sign the personality panel shows for a person whose data word
/// `n` is `data(n)` (0x51cd11). A person of a kind above 1 (person data
/// 65) gets none. Otherwise the saved sign, held to 1 to 12 as the
/// name lookup holds it (0x4842de); where none is saved (0), the sign
/// whose traits are nearest (0x4841fc).
///
/// The original saves the sign it works out into the person's data
/// (0x51cd44); the panel here only reads, so a host that wants the
/// original's data writes it.
pub fn zodiac(data: impl Fn(usize) -> i16) -> Option<u8> {
    if data(sims_sim::neighbors::KIND) > 1 {
        return None;
    }
    Some(match data(ZODIAC) {
        0 => nearest_zodiac_sign(&data),
        // Held to 1..=12 just above, so it fits.
        sign => sign.clamp(1, 12) as u8,
    })
}

/// Computes the nearest zodiac sign (`1..=12`) from person data traits
/// (`0x4841fc`) without the Personality panel's `data[65] < 2` pet guard.
pub fn nearest_zodiac_sign(data: impl Fn(usize) -> i16) -> u8 {
    nearest_sign(ZODIAC_TRAITS.map(data))
}

/// Resolves the zodiac sign shown in a Relationships card balloon
/// (`0x528c6d..0x528cac`): returns `0` when `data` lacks word 70 or holds a
/// negative sign (`<= 0` after the zero-check skips `" (Sign)"`), computes the
/// nearest sign via `0x4841fc` when `data[70] == 0` (including pets, since
/// `0x528c6d` has no `data[65] < 2` check), and clamps positive signs to
/// `1..=12` (`0x4842de`).
pub fn relation_zodiac(data: &[i16]) -> u8 {
    let Some(&raw) = data.get(ZODIAC) else {
        return 0;
    };
    if raw == 0 {
        nearest_zodiac_sign(|n| data.get(n).copied().unwrap_or(0))
    } else if raw > 0 {
        raw.clamp(1, 12) as u8
    } else {
        0
    }
}

/// The sign whose traits are nearest `traits` (in hundredths of a point,
/// [`ZODIAC_TRAITS`]' order), as 0x4841fc measures: each trait times the
/// float 0.01, the squared distances summed, the least sum kept, the
/// first sign kept on a tie. The game sets the x87 to 24-bit precision
/// (0x4fad5c), so every step rounds as `f32` arithmetic does.
pub(super) fn nearest_sign(traits: [i16; 5]) -> u8 {
    let scale = f32::from_bits(0x3c23_d70a);
    let points = traits.map(|t| f32::from(t) * scale);
    let mut best = f32::from_bits(0x7e96_7699);
    let mut sign = 1;
    for (n, profile) in ZODIAC_PROFILES.iter().enumerate() {
        let distance = points.iter().zip(profile).fold(0.0f32, |sum, (p, q)| {
            let d = p - q;
            d * d + sum
        });
        if distance < best {
            best = distance;
            sign = n as u8 + 1;
        }
    }
    sign
}
