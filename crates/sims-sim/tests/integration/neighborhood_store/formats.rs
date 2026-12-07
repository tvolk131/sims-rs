//! Lot values, decoding, and the order made types keep.

use super::*;

#[test]
fn lot_total_value_and_net_worth_match_sims_exe_191_formula() {
    // Verified against Complete Collection shipped UserData FAMI vs SIMI:
    // House07: lot=6000 obj=6129 arch=7281 -> 6000 + 6129 + trunc(7281 * 0.7f) = 17225
    assert_eq!(
        lot_total_value(6000, 6129, 7281, DEFAULT_ARCH_VALUE_MULTIPLIER),
        17225
    );
    // House56: lot=4500 obj=16252 arch=9639 -> 27499
    assert_eq!(
        lot_total_value(4500, 16252, 9639, DEFAULT_ARCH_VALUE_MULTIPLIER),
        27499
    );
    // House77: lot=7000 obj=78210 arch=66685 -> 131889
    assert_eq!(
        lot_total_value(7000, 78210, 66685, DEFAULT_ARCH_VALUE_MULTIPLIER),
        131889
    );
    // Unoccupied House02: lot=11500 obj=0 arch=56110 -> 11500 + trunc(56110.0f32 * 0.7f32) = 50777
    assert_eq!(
        lot_total_value(11500, 0, 56110, DEFAULT_ARCH_VALUE_MULTIPLIER),
        50777
    );
    // Exact x87 fild + fmul f32 rounding (0x425408): 16_777_217 loses its LSB
    // if prematurely narrowed to f32 before multiplying by 0.7f, and
    // 830_472_197 * 0.7f double-rounds to 581_330_560 via f64 instead of the
    // single-rounded exact product 581_330_496.
    assert_eq!(
        lot_total_value(0, 0, 16_777_217, DEFAULT_ARCH_VALUE_MULTIPLIER),
        11_744_052
    );
    assert_eq!(
        lot_total_value(0, 0, 830_472_197, DEFAULT_ARCH_VALUE_MULTIPLIER),
        581_330_496
    );
    let fam = sample_family(5, 2542, 33116, vec![0x1111]);
    assert_eq!(family_net_worth(&fam), 35658);
}

#[test]
fn stored_neighborhood_decode_rejects_short_corrupt_and_other_versions() {
    assert_eq!(NEIGHBORHOOD_FORMAT, 6);

    // Truncated header (< 4 bytes).
    let short = StoredNeighborhood::decode("bad", &[1, 2]).unwrap_err();
    assert!(short.to_string().contains("shorter than 4-byte"), "{short}");

    // Every version but the current one is refused, never migrated.
    for other in [
        0u32,
        1,
        NEIGHBORHOOD_FORMAT - 1,
        NEIGHBORHOOD_FORMAT + 1,
        NEIGHBORHOOD_FORMAT + 99,
    ] {
        let mut wrong = sample_neighborhood("UserData").encode();
        wrong[0..4].copy_from_slice(&other.to_le_bytes());
        let refused = StoredNeighborhood::decode("UserData", &wrong).unwrap_err();
        assert!(
            refused
                .to_string()
                .contains(&format!("format {other}, expected {NEIGHBORHOOD_FORMAT}")),
            "{refused}"
        );
    }

    // A truncated payload fails cleanly.
    let mut truncated = NEIGHBORHOOD_FORMAT.to_le_bytes().to_vec();
    truncated.extend_from_slice(&[0xFF, 0xFF, 0xFF]);
    let refused = StoredNeighborhood::decode("UserData", &truncated).unwrap_err();
    assert!(
        refused.to_string().contains("corrupt format 6"),
        "{refused}"
    );

    // Trailing garbage appended to a valid payload is rejected.
    let mut with_trailing = sample_neighborhood("UserData").encode();
    with_trailing.push(0xAA);
    let refused = StoredNeighborhood::decode("UserData", &with_trailing).unwrap_err();
    assert!(refused.to_string().contains("trailing byte"), "{refused}");
}

/// The made person types keep the order made.
#[test]
fn made_types_keep_the_order_made() {
    let made = |guid: u32, file: i32| {
        (
            guid,
            Character {
                template: 0x1234,
                file,
                strings: BTreeMap::new(),
            },
        )
    };
    let mut neighborhood = sample_neighborhood("UserData");
    neighborhood.made_characters.made = [made(0x0005_7000, 1), made(0x0005_1000, 2)]
        .into_iter()
        .collect();
    let keys = |n: &StoredNeighborhood| n.made_characters.made.keys().copied().collect::<Vec<_>>();

    let bytes = neighborhood.encode();
    assert_eq!(bytes[..4], 6u32.to_le_bytes());
    let back = StoredNeighborhood::decode("UserData", &bytes).unwrap();
    assert_eq!(keys(&back), [0x0005_7000, 0x0005_1000]);
}
