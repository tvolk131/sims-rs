use sims_formats::animation::{
    StoredIndices, read_bcf, read_bcf_with_stored_indices, read_cfp, sample_deltas,
};

fn word(out: &mut Vec<u8>, v: u32) {
    out.extend(v.to_le_bytes());
}
fn string(out: &mut Vec<u8>, v: &str) {
    out.push(v.len() as u8);
    out.extend(v.as_bytes());
}
fn bcf() -> Vec<u8> {
    let mut b = vec![];
    for n in [0, 0, 1] {
        word(&mut b, n);
    }
    string(&mut b, "test");
    string(&mut b, "samples");
    word(&mut b, 1000f32.to_bits());
    word(&mut b, 0);
    word(&mut b, 0);
    word(&mut b, 30);
    word(&mut b, 30);
    word(&mut b, 1);
    string(&mut b, "ROOT");
    word(&mut b, 30);
    word(&mut b, 1000f32.to_bits());
    for n in [1, 1, 0, 0, 0, 1, 2] {
        word(&mut b, n);
    }
    for (time, key, value) in [(500, "xevt", "7"), (0, "footstep", "-1")] {
        word(&mut b, time);
        word(&mut b, 1);
        string(&mut b, key);
        string(&mut b, value);
    }
    b
}
#[test]
fn bcf_preserves_names_samples_and_stable_timed_properties() {
    let a = read_bcf(&bcf()).unwrap().remove(0);
    assert_eq!(a.name, "test");
    assert_eq!(a.skill, "samples");
    assert_eq!(a.frames, 30);
    assert_eq!(a.motions[0].rotation, Some(0));
    assert_eq!(
        a.events.iter().map(|e| e.time_ms).collect::<Vec<_>>(),
        [0, 500]
    );
    assert_eq!(a.events[1].pairs[0], ("xevt".into(), "7".into()));
    assert_eq!(
        a.motions[0].event_lists[0]
            .iter()
            .map(|e| e.time_ms)
            .collect::<Vec<_>>(),
        [500, 0]
    );
}
#[test]
fn bcf_presence_words_and_signed_event_times_follow_native_motion_reader() {
    let mut b = bcf();
    // The fixture's timed-list presence word precedes its count and first time.
    let marker = b
        .windows(8)
        .position(|w| w == [1, 0, 0, 0, 2, 0, 0, 0])
        .unwrap();
    b[marker..marker + 4].copy_from_slice(&7_u32.to_le_bytes());
    b[marker + 8..marker + 12].copy_from_slice(&(-1_i32).to_le_bytes());
    let a = read_bcf(&b).unwrap().remove(0);
    assert_eq!(a.motions[0].event_lists.len(), 1);
    assert_eq!(a.motions[0].event_lists[0][0].time_ms, -1);
    assert_eq!(a.events.len(), 1);
    b[marker + 8..marker + 12].copy_from_slice(&1040_i32.to_le_bytes());
    let a = read_bcf(&b).unwrap().remove(0);
    assert_eq!(a.motions[0].event_lists[0][0].time_ms, 1040);
    assert_eq!(a.events.len(), 2);
}
#[test]
fn bcf_keeps_motions_with_no_frames() {
    let mut b = bcf();
    // The motion's frame count follows its bone name.
    let at = b.windows(5).position(|w| w == b"\x04ROOT").unwrap() + 5;
    assert_eq!(b[at..at + 4], 30_u32.to_le_bytes());
    b[at..at + 4].copy_from_slice(&0_u32.to_le_bytes());
    let a = read_bcf(&b).unwrap().remove(0);
    assert_eq!(a.motions[0].frames, 0);
}
#[test]
fn a_motion_keeps_its_stored_first_indices_whatever_its_flags() {
    // The motion's flags and first indices follow its frame count and
    // duration: translation flag, rotation flag, first translation, first
    // rotation.
    let channels = |b: &[u8]| b.windows(5).position(|w| w == b"\x04ROOT").unwrap() + 5 + 8;
    let with = |translation_flag: u32, first_translation: i32| {
        let mut b = bcf();
        let at = channels(&b);
        b[at..at + 4].copy_from_slice(&translation_flag.to_le_bytes());
        b[at + 8..at + 12].copy_from_slice(&first_translation.to_le_bytes());
        b
    };
    let read = |b: &[u8]| {
        let mut indexed = read_bcf_with_stored_indices(b).unwrap();
        // The animation is read_bcf's, unchanged.
        assert_eq!(read_bcf(b).unwrap(), vec![indexed[0].0.clone()]);
        let (animation, stored) = indexed.remove(0);
        assert_eq!(stored.len(), animation.motions.len());
        (animation.motions[0].translation, stored[0])
    };
    // With its flag set, the index is checked against the clip's 30
    // positions and kept both ways.
    assert_eq!(
        read(&with(1, 0)),
        (
            Some(0),
            StoredIndices {
                translation: 0,
                rotation: 0
            }
        )
    );
    assert!(read_bcf(&with(1, 7)).is_err());
    assert!(read_bcf_with_stored_indices(&with(1, 7)).is_err());
    // With its flag clear, the motion has no positions, but the index the
    // file stores is kept as stored (0x59657f), unchecked: past the
    // positions, or negative.
    for first in [7, 30, -1, i32::MIN] {
        let (translation, stored) = read(&with(0, first));
        assert_eq!(translation, None);
        assert_eq!(
            stored,
            StoredIndices {
                translation: first,
                rotation: 0
            }
        );
    }
    // It refuses what read_bcf refuses: every truncation.
    let b = with(0, 7);
    for n in 0..b.len() {
        assert!(read_bcf_with_stored_indices(&b[..n]).is_err(), "prefix {n}");
    }
}
#[test]
fn bcf_rejects_truncations_bad_counts_and_nonfinite_values() {
    let b = bcf();
    for n in 0..b.len() {
        assert!(read_bcf(&b[..n]).is_err(), "prefix {n}");
    }
    let mut bad = b.clone();
    bad[0] = 1;
    assert!(read_bcf(&bad).is_err());
    let mut bad = b.clone();
    bad[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(read_bcf(&bad).is_err());
    let at = 12 + 1 + 4 + 1 + 7;
    let mut bad = b.clone();
    bad[at..at + 4].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
    assert!(read_bcf(&bad).is_err());
    let mut bad = b;
    bad.push(0);
    assert!(read_bcf(&bad).is_err());
}
#[test]
fn cfp_literal_delta_repeat_and_component_reset_preserve_native_coordinates() {
    let mut data = vec![255];
    data.extend(2.0f32.to_le_bytes());
    data.extend([254, 1, 0]); // 3 X values
    data.extend([254, 2, 0]); // Y starts at zero, 3 copies
    data.extend([127, 126, 126]); // Z delta, then unchanged twice
    let s = read_cfp(&data, 3, 0).unwrap();
    assert_eq!(s.translations.len(), 3);
    assert_eq!(s.translations[0][0], 2.0);
    assert_eq!(s.translations[2][0], 2.0);
    assert_eq!(s.translations[0][1], 0.0);
    assert_eq!(s.translations[0][2].to_bits(), 0x2fda_2038);
    assert_eq!(s.translations[0], s.translations[2]);
    for n in 0..data.len() {
        assert!(read_cfp(&data[..n], 3, 0).is_err());
    }
}
/// The table of changes equals the one the original builds (0x5975d4)
/// in a dump of the running game's memory at 0x6f7188: its FNV-1a 64
/// digest over the entries' little-endian bytes, and a few entries.
#[test]
fn cfp_changes_are_the_originals() {
    let table = sample_deltas();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in table.iter().flat_map(|v| v.to_bits().to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    assert_eq!(hash, 0x38df_6758_2366_e4ca);
    let bits = |i: usize| table[i].to_bits();
    assert_eq!(bits(0), 0xbdcc_cccd);
    assert_eq!(bits(1), 0xbdc6_6019);
    assert_eq!(bits(125), 0xafda_1cdd);
    assert_eq!(bits(126), 0);
    assert_eq!(bits(127), 0x2fda_2038);
    assert_eq!(bits(252), 0x3dcc_cccd);
}
#[test]
fn cfp_rejects_boundary_crossing_nonfinite_reserved_and_oversized_streams() {
    for data in [
        vec![254, 3, 0],
        vec![253],
        vec![255, 0, 0, 128, 127],
        vec![126, 126, 126, 126],
    ] {
        assert!(read_cfp(&data, 1, 0).is_err());
    }
    assert!(read_cfp(&[], u32::MAX, 0).is_err());
    assert!(read_cfp(&[], 0, u32::MAX).is_err());
}
#[test]
fn each_motion_keeps_both_its_stored_indices() {
    // Two motions, (bone, translation flag, rotation flag, first
    // translation, first rotation), over 30 positions and 30 rotations.
    // Each index is kept as stored (0x5968d4, 0x5968e7), its flag set or
    // not.
    let motions = [("ROOT", 0, 1, 11, 3), ("SECOND", 1, 0, 25, -9)];
    let mut b = vec![];
    for n in [0, 0, 1] {
        word(&mut b, n);
    }
    string(&mut b, "two");
    string(&mut b, "motions");
    word(&mut b, 1000f32.to_bits());
    word(&mut b, 0);
    word(&mut b, 0);
    word(&mut b, 30);
    word(&mut b, 30);
    word(&mut b, motions.len() as u32);
    for (bone, translation, rotation, first_t, first_r) in motions {
        string(&mut b, bone);
        word(&mut b, 5);
        word(&mut b, 1000f32.to_bits());
        for n in [translation, rotation, first_t as u32, first_r as u32, 0, 0] {
            word(&mut b, n);
        }
    }
    let (animation, stored) = read_bcf_with_stored_indices(&b).unwrap().remove(0);
    assert_eq!(read_bcf(&b).unwrap(), vec![animation.clone()]);
    let channels: Vec<_> = animation
        .motions
        .iter()
        .map(|m| (m.translation, m.rotation))
        .collect();
    assert_eq!(channels, [(None, Some(3)), (Some(25), None)]);
    assert_eq!(
        stored,
        [
            StoredIndices {
                translation: 11,
                rotation: 3
            },
            StoredIndices {
                translation: 25,
                rotation: -9
            }
        ]
    );
}
