use sims_formats::{
    behavior::{Behavior, InteractionTable, branch},
    execution::{Slots, constants, global_link},
    far,
    iff::{Iff, ResourceMap},
    sprite::{DrawGroup, DrawSprite, DrawView, Frame, Palette, SpriteSet, render},
    strings::StringTable,
};
fn header() -> Vec<u8> {
    let mut b = vec![0; 64];
    b[..13].copy_from_slice(b"IFF FILE 2.5:");
    b
}
fn add_chunk(b: &mut Vec<u8>, tag: &[u8; 4], id: u16, data: &[u8]) {
    b.extend(tag);
    b.extend(((76 + data.len()) as u32).to_be_bytes());
    b.extend(id.to_be_bytes());
    b.extend(0u16.to_be_bytes());
    b.extend([0; 64]);
    b.extend(data);
}
fn frame(width: u16, height: u16, commands: &[u16], pixels: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(width.to_le_bytes());
    b.extend(height.to_le_bytes());
    b.extend(7u32.to_le_bytes());
    b.extend([0; 8]);
    for v in commands {
        b.extend(v.to_le_bytes());
    }
    b.extend(pixels);
    b
}
fn solid(z: u8, color: u8) -> Vec<u8> {
    let mut b = frame(1, 1, &[6, 0x2001], &[z, color]);
    b.extend(0xA000u16.to_le_bytes());
    b
}
fn spr2(frame: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    for v in [1000u32, 1, 1, 16] {
        b.extend(v.to_le_bytes());
    }
    b.extend(frame);
    b
}
fn palette() -> Palette {
    Palette(vec![[0, 0, 0], [255, 0, 0], [0, 255, 0]])
}
#[test]
fn unknown_iff_chunks_are_lossless_and_zero_lengths_rejected() {
    let mut b = header();
    add_chunk(&mut b, b"Q?!z", 17, &[0xFF, 0, 42]);
    let iff = Iff::parse(b.clone()).unwrap();
    assert_eq!(iff.bytes, b);
    assert_eq!(iff.data(&iff.chunks[0]), [0xFF, 0, 42]);
    b[68..72].copy_from_slice(&0u32.to_be_bytes());
    assert!(Iff::parse(b).is_err());
}
#[test]
fn only_version_2_5_headers_name_a_resource_map() {
    let mut b = header();
    b[..13].copy_from_slice(b"IFF FILE 2.0:");
    b[56..64].copy_from_slice(b"S 1996\0\0");
    add_chunk(&mut b, b"TEST", 2, &[]);
    add_chunk(&mut b, b"TEST", 1, &[]);
    let iff = Iff::parse(b.clone()).unwrap();
    let ids: Vec<u16> = iff
        .resource_order(b"TEST")
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids, [2, 1]);
    b[..13].copy_from_slice(b"IFF FILE 2.5:");
    assert!(Iff::parse(b).unwrap().resource_order(b"TEST").is_err());
}
#[test]
fn every_iff_truncation_inside_a_chunk_is_rejected() {
    let mut b = header();
    add_chunk(&mut b, b"TEST", 0, &[9; 30]);
    for end in 65..b.len() {
        assert!(Iff::parse(b[..end].to_vec()).is_err(), "accepted {end}");
    }
}
#[test]
fn far_directory_rejects_bad_ranges_and_hostile_counts() {
    let mut b = 1u32.to_le_bytes().to_vec();
    for v in [10u32, 10, 16, 5] {
        b.extend(v.to_le_bytes());
    }
    b.extend(b"x.iff");
    assert_eq!(far::directory(&b, 26).unwrap()[0].name, "x.iff");
    assert!(far::directory(&b, 25).is_err());
    b[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(far::directory(&b, 100).is_err());
    let mut h = b"FAR!byAZ".to_vec();
    h.extend(1u32.to_le_bytes());
    h.extend(99u32.to_le_bytes());
    assert!(far::manifest_offset(&h, 100).is_err());
    // The directory is the rest of the file, within the cap.
    assert_eq!(far::directory_len(16, 116).unwrap(), 100);
    assert!(far::directory_len(16, 16 + far::MAX_DIRECTORY + 1).is_err());
}
#[test]
fn sprite_preserves_color_depth_and_transparent_tail() {
    let mut b = frame(3, 2, &[8, 0x2002], &[5, 1, 9, 2]);
    b.extend(0x8001u16.to_le_bytes());
    b.extend(0xA000u16.to_le_bytes());
    let f = Frame::decode(&b, &palette()).unwrap();
    assert_eq!(&f.rgba[..8], &[255, 0, 0, 255, 0, 255, 0, 255]);
    assert_eq!(f.depth, [5, 9, 255, 255, 255, 255]);
    assert!(f.rgba[8..].iter().all(|x| *x == 0));
}
#[test]
fn sprite_alpha_and_odd_run_padding() {
    let mut b = frame(1, 1, &[8, 0x4001], &[8, 1, 15, 0]);
    b.extend(0xA000u16.to_le_bytes());
    let f = Frame::decode(&b, &palette()).unwrap();
    assert_eq!(f.rgba, [255, 0, 0, 123]);
    assert_eq!(f.depth, [8]);
}
#[test]
fn pixel_only_runs_draw_palette_zero_opaque() {
    let mut b = frame(1, 1, &[6, 0xC001], &[0, 0]);
    b.extend(0xA000u16.to_le_bytes());
    assert_eq!(Frame::decode(&b, &palette()).unwrap().rgba, [0, 0, 0, 255]);
}
#[test]
fn malformed_sprite_runs_cannot_escape_rows_or_allocations() {
    let mut b = solid(1, 1);
    b[18..20].copy_from_slice(&0x2002u16.to_le_bytes());
    assert!(Frame::decode(&b, &palette()).is_err());
    assert!(Frame::decode(&solid(1, 9), &palette()).is_err());
    let b = frame(u16::MAX, u16::MAX, &[], &[]);
    assert!(Frame::decode(&b, &palette()).is_err());
    let b = solid(1, 1);
    for end in 0..b.len() {
        if end == b.len() - 2 {
            assert!(Frame::decode(&b[..end], &palette()).is_ok());
        } else {
            assert!(Frame::decode(&b[..end], &palette()).is_err());
        }
    }
}
#[test]
fn sprite_offsets_must_follow_the_header_and_stay_inside_payload() {
    let mut b = spr2(&solid(4, 1));
    assert_eq!(SpriteSet::parse(&b).unwrap().frames.len(), 1);
    b[12..16].copy_from_slice(&4u32.to_le_bytes());
    assert!(SpriteSet::parse(&b).is_err());
}
#[test]
fn sprite_end_marker_is_optional_only_after_all_rows() {
    let mut complete = solid(4, 1);
    complete.truncate(complete.len() - 2);
    assert!(Frame::decode(&complete, &palette()).is_ok());
    complete[2..4].copy_from_slice(&2u16.to_le_bytes());
    assert!(Frame::decode(&complete, &palette()).is_err());
}
#[test]
fn composite_depth_rejects_occluded_pixels() {
    let mut b = header();
    let mut p = vec![0; 4];
    p.extend(3u32.to_le_bytes());
    p.extend([0; 8]);
    p.extend([0, 0, 0, 255, 0, 0, 0, 255, 0]);
    add_chunk(&mut b, b"PALT", 1, &p);
    add_chunk(&mut b, b"SPR2", 1, &spr2(&solid(2, 1)));
    add_chunk(&mut b, b"SPR2", 2, &spr2(&solid(10, 2)));
    let iff = Iff::parse(b).unwrap();
    let sprites = (1..=2)
        .map(|id| DrawSprite {
            id,
            frame: 0,
            x: -7,
            y: -9,
            flags: 0,
            object: [0.0; 3],
        })
        .collect();
    let p = render(
        &iff,
        &DrawView {
            direction: 1,
            zoom: 3,
            sprites,
        },
    )
    .unwrap();
    assert_eq!(p.rgba, [255, 0, 0, 255]);
    assert_eq!(p.depth, [2]);
    assert_eq!(p.origin, [-7, -9]);
}
#[test]
fn bhav_versions_and_terminal_branches() {
    for v in [0x8000u16, 0x8001, 0x8002] {
        let mut b = v.to_le_bytes().to_vec();
        b.extend(1u16.to_le_bytes());
        b.extend([0; 8]);
        b.extend([2, 0, 0xFE, 0xFF]);
        b.extend([0; 8]);
        let h = Behavior::parse(&b).unwrap();
        assert_eq!(h.instructions.len(), 1);
        assert!(h.disassemble(|_| None).contains("RETURN TRUE"));
        for n in 0..b.len() {
            assert!(Behavior::parse(&b[..n]).is_err());
        }
    }
    assert_eq!(branch(5, 1), "INVALID (5)");
    assert!(Behavior::parse(&[3, 128, 0, 0]).is_err());
}
#[test]
fn strings_preserve_source_bytes_and_fall_back_to_english() {
    let bytes = [
        0xFD, 0xFF, 2, 0, 1, b'S', b'i', b't', 0, 0, 3, b'C', b'a', b'f', 0xE9, 0, 0,
    ];
    let s = StringTable::parse(&bytes).unwrap();
    assert_eq!(s.get(0, 3), Some("Café"));
    assert_eq!(s.get(0, 19), Some("Sit"));
    assert_eq!(s.entries[1].raw_text, b"Caf\xE9");
    assert!(StringTable::parse(&bytes[..bytes.len() - 1]).is_err());
}
#[test]
fn compressed_ttab_signed_field_widths_and_truncation() {
    let mut bits = Vec::<u8>::new();
    for (v, width) in [
        (0x1001u32, 16),
        (0x1002, 16),
        (2, 32),
        (1, 32),
        (0, 32),
        (3, 32),
        (0x3F800000, 32),
        (50, 32),
        (u32::MAX, 32),
        (u32::from((-100i16) as u16), 16),
        (32767, 16),
        (12, 16),
        (0, 16),
        (u32::from((-1000i16) as u16), 16),
        (0, 16),
    ] {
        if v == 0 {
            bits.push(0);
        } else {
            bits.extend([1, 1, 1]);
            for n in (0..width).rev() {
                bits.push(((v >> n) & 1) as u8);
            }
        }
    }
    let mut b = vec![1, 0, 9, 0, 1];
    for chunk in bits.chunks(8) {
        let mut byte = 0;
        for (i, v) in chunk.iter().enumerate() {
            byte |= v << (7 - i);
        }
        b.push(byte);
    }
    let table = InteractionTable::parse(&b).unwrap();
    assert_eq!(table.interactions[0].action, 0x1001);
    assert_eq!(table.interactions[0].autonomy, 50);
    assert_eq!(table.interactions[0].flags, 1);
    let i = &table.interactions[0];
    assert_eq!(
        (i.attenuation_code, i.attenuation, i.joining_index),
        (3, 1.0, -1)
    );
    assert_eq!(
        (
            i.motives[0].minimum,
            i.motives[0].delta,
            i.motives[0].personality
        ),
        (-100, 32767, 12)
    );
    assert_eq!(
        (
            i.motives[1].minimum,
            i.motives[1].delta,
            i.motives[1].personality
        ),
        (0, -1000, 0)
    );
    assert!(InteractionTable::parse(&b[..b.len() - 1]).is_err());
}
#[test]
fn an_empty_interaction_table_keeps_its_version() {
    for (bytes, version) in [(&[0, 0, 8, 0][..], 8), (&[0, 0, 9, 0, 0], 9)] {
        let table = InteractionTable::parse(bytes).unwrap();
        assert_eq!(table.version, version);
        assert!(table.interactions.is_empty());
    }
    // One that ends before its version word is rejected.
    for bytes in [&[0, 0][..], &[0, 0, 6]] {
        assert!(InteractionTable::parse(bytes).is_err());
    }
}
#[test]
fn arbitrary_bytes_do_not_panic_or_trigger_unbounded_allocations() {
    let mut seed = 12345u32;
    for n in 0..400 {
        let bytes: Vec<_> = (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect();
        let _ = Iff::parse(bytes.clone());
        let _ = far::directory(&bytes, 100000);
        let _ = Behavior::parse(&bytes);
        let _ = StringTable::parse(&bytes);
        let _ = InteractionTable::parse(&bytes);
        let _ = SpriteSet::parse(&bytes);
        let _ = DrawGroup::parse(&bytes);
        let _ = Palette::parse(&bytes);
        let _ = Slots::parse(&bytes);
        let _ = constants(&bytes);
        let _ = global_link(&bytes);
    }
}

#[test]
fn globals_and_constants_are_bounded_and_preserve_signed_words() {
    assert_eq!(global_link(b"\x04Sofa").unwrap().unwrap(), "Sofa");
    assert_eq!(
        global_link(b"SofaGlobals\0").unwrap().unwrap(),
        "SofaGlobals"
    );
    assert!(global_link(b"\x10abc").is_err());
    assert!(global_link(b"\x03a\0b").is_err());
    assert_eq!(global_link(b"\0").unwrap(), None);
    assert_eq!(constants(&[2, 0, 255, 255, 0, 128]).unwrap(), [-1, -32768]);
    assert!(constants(&[255, 0, 0, 0]).is_err());
}

#[test]
fn slot_versions_offsets_and_truncations() {
    for (version, stride) in [
        (4u32, 34),
        (5, 54),
        (6, 54),
        (7, 58),
        (8, 62),
        (9, 66),
        (10, 70),
    ] {
        let mut b = vec![0; 4];
        b.extend(version.to_le_bytes());
        b.extend(b"TOLS");
        b.extend(1u32.to_le_bytes());
        b.extend(3u16.to_le_bytes());
        for n in [1.5f32, -2.0, 7.0] {
            b.extend(n.to_le_bytes());
        }
        for n in [1i32, 0, 0, 1, -1] {
            b.extend(n.to_le_bytes());
        }
        b.resize(16 + stride, 0);
        let slots = Slots::parse(&b).unwrap();
        assert_eq!(slots.routing(0).unwrap().offset, [1.5, -2.0, 7.0]);
        assert_eq!(slots.routing(0).unwrap().snap_target, -1);
        assert!(slots.routing(1).is_none());
        for end in 0..b.len() {
            assert!(Slots::parse(&b[..end]).is_err(), "v{version} at {end}");
        }
        b[18..22].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Slots::parse(&b).is_err());
    }
}

/// One kind-0 entry of `version` with its version-5 field group set
/// (proximities 1, 2, 3, maximum size 4 and the word after it 6) and its
/// later fields zero.
fn slot_with_group(version: u32, stride: usize) -> Vec<u8> {
    let mut b = vec![0; 4];
    b.extend(version.to_le_bytes());
    b.extend(b"TOLS");
    b.extend(1u32.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend([0; 12]);
    for n in [1i32, 1, 1, 0, -1] {
        b.extend(n.to_le_bytes());
    }
    for n in [1i32, 2, 3, 4, 6] {
        b.extend(n.to_le_bytes());
    }
    b.resize(16 + stride, 0);
    b
}

#[test]
fn slot_version_5_reads_the_proximities_maximum_size_and_container_flags() {
    // 0x46e0de reads the proximities, the maximum size and the word after
    // it (the entry's +0x14, a container record's flags at 0x46debb) when
    // the version is 5 or more (0x46e1da), so a version-5 entry is 54 bytes.
    for version in [5u32, 6] {
        let b = slot_with_group(version, 54);
        let slots = Slots::parse(&b).unwrap();
        assert_eq!(slots.entries.len(), 1, "v{version}");
        let slot = &slots.entries[0];
        assert_eq!(slot.proximity, [1, 2, 3], "v{version}");
        assert_eq!(slot.max_size, 4, "v{version}");
        assert_eq!(slot.unknown, 6, "v{version}");
        assert_eq!(slot.container_flags(), 6, "v{version}");
        assert_ne!(slot.container_flags() & 2, 0, "v{version}: head-slot bit");
        // Fields later versions add keep their defaults.
        assert_eq!(slot.gradient, 0.0, "v{version}");
        assert_eq!(slot.height, 0, "v{version}");
        assert_eq!(slot.facing, -2, "v{version}");
        assert_eq!(slot.resolution, 16, "v{version}");
        // Two entries are 2 x 54 bytes; the second starts after the group.
        let mut two = b.clone();
        two[12..16].copy_from_slice(&2u32.to_le_bytes());
        two.extend_from_slice(&b[16..]);
        let slots = Slots::parse(&two).unwrap();
        assert_eq!(slots.entries[1], slots.entries[0], "v{version}");
        assert!(Slots::parse(&two[..two.len() - 1]).is_err(), "v{version}");
    }
    // Version 4 predates the group: 34 bytes, the defaults, and the 20
    // bytes a version-5 entry would add left unread.
    let b = slot_with_group(4, 54);
    let slot = &Slots::parse(&b).unwrap().entries[0];
    assert_eq!(slot.proximity, [0; 3]);
    assert_eq!(slot.max_size, 100);
    assert_eq!(slot.unknown, 0);
    assert_eq!(slot.container_flags(), 0);
    assert!(Slots::parse(&b[..16 + 34]).is_ok());
    // A version-5 entry cut to the old 34 bytes is short.
    assert!(Slots::parse(&slot_with_group(5, 54)[..16 + 34]).is_err());
}

fn add_flagged(b: &mut Vec<u8>, tag: &[u8; 4], id: u16, flags: u16, data: &[u8]) -> u32 {
    let offset = b.len() as u32;
    b.extend(tag);
    b.extend(((76 + data.len()) as u32).to_be_bytes());
    b.extend(id.to_be_bytes());
    b.extend(flags.to_be_bytes());
    b.extend([0; 64]);
    b.extend(data);
    offset
}
/// Appends a version-0 resource map listing `entries` as (tag, offset,
/// id, flags), each with an empty name, and points the header at it.
fn add_map(b: &mut Vec<u8>, entries: &[(&[u8; 4], u32, u16, u16)]) {
    let named: Vec<_> = entries
        .iter()
        .map(|&(tag, offset, id, flags)| (tag, offset, id, flags, &b""[..]))
        .collect();
    add_named_map(b, &named);
}
/// One resource-map entry: tag, offset, id, flags and name.
type MapEntry<'a> = (&'a [u8; 4], u32, u16, u16, &'a [u8]);
/// Appends a version-0 resource map listing `entries`, and points the
/// header at it.
fn add_named_map(b: &mut Vec<u8>, entries: &[MapEntry<'_>]) {
    let mut types: Vec<&[u8; 4]> = entries.iter().map(|e| e.0).collect();
    types.dedup();
    let mut map = vec![0; 8];
    map.extend(b"pmsr");
    map.extend(0u32.to_le_bytes());
    map.extend((types.len() as u32).to_le_bytes());
    for tag in types {
        let listed: Vec<_> = entries.iter().filter(|e| e.0 == tag).collect();
        map.extend(u32::from_be_bytes(*tag).to_le_bytes());
        map.extend((listed.len() as u32).to_le_bytes());
        for (_, offset, id, flags, name) in listed {
            map.extend(offset.to_le_bytes());
            map.extend(id.to_le_bytes());
            map.extend(flags.to_le_bytes());
            // The name and its NUL, padded to an even length.
            map.extend(*name);
            map.push(0);
            if !map.len().is_multiple_of(2) {
                map.push(0);
            }
        }
    }
    let at = add_flagged(b, b"rsmp", 0, 0, &map);
    b[60..64].copy_from_slice(&at.to_be_bytes());
}
/// Appends a chunk whose header label is `label`, returning its offset.
fn add_labelled(b: &mut Vec<u8>, tag: &[u8; 4], id: u16, label: &[u8], data: &[u8]) -> u32 {
    let at = add_flagged(b, tag, id, 0, data);
    let start = at as usize + 12;
    b[start..start + label.len()].copy_from_slice(label);
    at
}
fn payloads<'a>(iff: &'a Iff, tag: &'a [u8; 4]) -> Vec<&'a [u8]> {
    let all: Vec<_> = iff.all(tag).map(|c| iff.data(c)).collect();
    let ordered: Vec<_> = iff
        .resource_order(tag)
        .unwrap()
        .into_iter()
        .map(|c| iff.data(c))
        .collect();
    assert_eq!(all, ordered);
    all
}
#[test]
fn deleted_chunks_are_not_resources() {
    let mut b = header();
    add_flagged(&mut b, b"STR#", 1, 4, b"dead");
    add_flagged(&mut b, b"STR#", 1, 0, b"live");
    add_flagged(&mut b, b"STR#", 2, 4, b"gone");
    let iff = Iff::parse(b).unwrap();
    assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"live");
    assert!(iff.get(b"STR#", 2).is_none());
    assert_eq!(payloads(&iff, b"STR#"), [b"live"]);
    // With no map, a resource's flags are its chunk header's.
    let live = iff.get(b"STR#", 1).unwrap();
    assert_eq!(iff.resource_flags(live), live.flags);
    assert!(iff.map_error().is_none());
    // The chunks themselves are all still there.
    assert_eq!(iff.chunks.len(), 3);
}
#[test]
fn a_later_chunk_replaces_an_earlier_one_in_its_place() {
    let mut b = header();
    add_flagged(&mut b, b"STR#", 1, 0, b"old");
    add_flagged(&mut b, b"STR#", 2, 0, b"two");
    add_flagged(&mut b, b"STR#", 1, 0, b"new");
    let iff = Iff::parse(b).unwrap();
    assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"new");
    assert_eq!(payloads(&iff, b"STR#"), [&b"new"[..], b"two"]);
}
#[test]
fn the_flags_high_byte_is_part_of_a_resource_key() {
    let mut b = header();
    add_flagged(&mut b, b"BMP_", 7, 0x0410, b"high");
    add_flagged(&mut b, b"BMP_", 7, 0x0010, b"plain");
    add_flagged(&mut b, b"BMP_", 8, 0x0100, b"only high");
    let iff = Iff::parse(b).unwrap();
    assert_eq!(iff.data(iff.get(b"BMP_", 7).unwrap()), b"plain");
    assert!(iff.get(b"BMP_", 8).is_none());
    assert_eq!(
        payloads(&iff, b"BMP_"),
        [&b"high"[..], b"plain", b"only high"]
    );
}
#[test]
fn a_resource_map_decides_lookup_as_well_as_order() {
    let mut b = header();
    let old = add_flagged(&mut b, b"STR#", 1, 0, b"old");
    let new = add_flagged(&mut b, b"STR#", 1, 0, b"new");
    let other = add_flagged(&mut b, b"STR#", 2, 0, b"two");
    // The map lists 2 first, then the replacement, then the old chunk
    // again under the same key, which the first entry keeps.
    add_map(
        &mut b,
        &[
            (b"STR#", other, 2, 0),
            (b"STR#", new, 1, 0),
            (b"STR#", old, 1, 0),
        ],
    );
    let iff = Iff::parse(b).unwrap();
    assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"new");
    assert_eq!(payloads(&iff, b"STR#"), [&b"two"[..], b"new"]);
}
#[test]
fn a_resource_map_can_choose_the_earlier_chunk() {
    let mut b = header();
    let old = add_flagged(&mut b, b"STR#", 1, 0, b"old");
    add_flagged(&mut b, b"STR#", 1, 0, b"new");
    add_flagged(&mut b, b"STR#", 2, 0, b"unlisted");
    let low = add_flagged(&mut b, b"STR#", 3, 0x10, b"low bits");
    // A later entry for a listed key is dropped without being checked,
    // and the low flag bits are the map's to state.
    add_map(
        &mut b,
        &[
            (b"STR#", old, 1, 0),
            (b"STR#", 9999, 1, 0),
            (b"STR#", low, 3, 0),
        ],
    );
    let iff = Iff::parse(b).unwrap();
    // Without the map, the later chunk would replace the earlier one.
    assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"old");
    assert!(iff.get(b"STR#", 2).is_none());
    assert_eq!(payloads(&iff, b"STR#"), [&b"old"[..], b"low bits"]);
    // The resource's flags are the map's, not the chunk header's
    // (0x41b7fa to 0x41b813, 0x41d3a7).
    let low = iff.get(b"STR#", 3).unwrap();
    assert_eq!((low.flags, iff.resource_flags(low)), (0x10, 0));
    assert!(iff.map_error().is_none());
}
#[test]
fn without_a_map_a_resource_keeps_its_header_flags() {
    let mut b = header();
    add_flagged(&mut b, b"STR#", 3, 0x10, b"low bits");
    let iff = Iff::parse(b).unwrap();
    assert_eq!(iff.resource_flags(iff.get(b"STR#", 3).unwrap()), 0x10);
}
#[test]
fn a_map_listing_a_map_is_ignored() {
    let mut b = header();
    let first = add_flagged(&mut b, b"STR#", 1, 0, b"one");
    add_flagged(&mut b, b"STR#", 2, 0, b"two");
    // Offset 0 is no chunk: the map is not checked once it lists a map.
    add_map(&mut b, &[(b"STR#", first, 1, 0), (b"rsmp", 0, 0, 0)]);
    let iff = Iff::parse(b).unwrap();
    assert_eq!(payloads(&iff, b"STR#"), [&b"one"[..], b"two"]);
    // Nor is a map ever a resource.
    assert!(iff.get(b"rsmp", 0).is_none());
    assert_eq!(iff.all(b"rsmp").count(), 0);
}
#[test]
fn lookup_survives_a_resource_map_that_cannot_be_used() {
    let mut b = header();
    add_flagged(&mut b, b"STR#", 1, 4, b"dead");
    add_flagged(&mut b, b"STR#", 1, 0, b"live");
    // The map's entry names a chunk that is not there.
    add_map(&mut b, &[(b"STR#", 9999, 1, 0)]);
    let iff = Iff::parse(b).unwrap();
    assert!(iff.resource_order(b"STR#").is_err());
    assert!(iff.map_error().is_some());
    assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"live");
    assert_eq!(iff.all(b"STR#").count(), 1);
}
#[test]
fn far_members_must_lie_between_the_header_and_the_directory() {
    let entry = |offset, stored_size| far::Entry {
        name: "x".into(),
        raw_name: b"x".to_vec(),
        offset,
        stored_size,
        unpacked_size: stored_size,
    };
    assert!(entry(16, 10).within_payload(26));
    // Over the header, as an archive that holds itself would be.
    assert!(!entry(0, 26).within_payload(26));
    // Into the directory.
    assert!(!entry(16, 11).within_payload(26));
    assert!(!entry(u32::MAX, u32::MAX).within_payload(u32::MAX));
}
#[test]
fn a_resources_label_is_the_maps_when_the_map_is_used() {
    let resource_label = |iff: &Iff, id| {
        let chunk = iff.get(b"SPR2", id).unwrap();
        (
            iff.label_bytes(chunk).to_vec(),
            iff.resource_label_bytes(chunk).to_vec(),
        )
    };
    let long = [b'L'; 63];
    let chunks = |b: &mut Vec<u8>| {
        [
            add_labelled(b, b"SPR2", 1, b"Header one", b"one"),
            add_labelled(b, b"SPR2", 2, b"Header two", b"two"),
            add_labelled(b, b"SPR2", 3, b"Header three", b"three"),
            add_labelled(b, b"SPR2", 4, b"Header four", b"four"),
        ]
    };
    // The map lists its own labels (0x41b7cb reads them into the entry,
    // and 0x41cbe8 hands them out): odd and even lengths, an empty one and
    // one of 63 bytes, the most the entry's buffer keeps.
    let mut b = header();
    let [one, two, three, four] = chunks(&mut b);
    add_named_map(
        &mut b,
        &[
            (b"SPR2", one, 1, 0, b"M"),
            (b"SPR2", two, 2, 0, b"Map two"),
            (b"SPR2", two, 2, 0, b"Dropped repeat"),
            (b"SPR2", three, 3, 0, b""),
            (b"SPR2", four, 4, 0, &long),
        ],
    );
    let iff = Iff::parse(b).unwrap();
    assert!(iff.map_error().is_none());
    let expected: [(&[u8], &[u8]); 4] = [
        (b"Header one", b"M"),
        (b"Header two", b"Map two"),
        (b"Header three", b""),
        (b"Header four", &long),
    ];
    for (id, (header, map)) in (1..).zip(expected) {
        assert_eq!(resource_label(&iff, id), (header.to_vec(), map.to_vec()));
    }
    // A longer label keeps 63 bytes (0x46f748), and the next entry is read
    // 64 bytes after the label starts (0x464ccb), inside the label: here
    // the label's own bytes from there on are entry 2. When entry 2's own
    // label is cut too, the rest of it is left unread (1.91 stops after
    // the last entry). A 70,000-byte label takes the scanners' streaming
    // path, for maps over 64 KiB.
    for inside in [&b"Inside"[..], &[b'T'; 64], &[b'T'; 70_000]] {
        let mut b = header();
        let [one, two, ..] = chunks(&mut b);
        let mut label = vec![b'L'; 64];
        label.extend(two.to_le_bytes());
        label.extend(2u16.to_le_bytes());
        label.extend(0u16.to_le_bytes());
        label.extend(inside);
        add_named_map(&mut b, &[(b"SPR2", one, 1, 0, &label)]);
        // The map's one type lists two entries.
        let map = u32::from_be_bytes(b[60..64].try_into().unwrap()) as usize + 76;
        b[map + 24..map + 28].copy_from_slice(&2u32.to_le_bytes());
        let kept = &inside[..inside.len().min(63)];
        let iff = Iff::parse(b.clone()).unwrap();
        assert!(iff.map_error().is_none(), "{}", inside.len());
        let mapped: Vec<_> = iff
            .resource_order(b"SPR2")
            .unwrap()
            .iter()
            .map(|c| (c.id, c.offset))
            .collect();
        assert_eq!(mapped, [(1, one as usize), (2, two as usize)]);
        assert_eq!(resource_label(&iff, 1).1, [b'L'; 63]);
        assert_eq!(resource_label(&iff, 2).1, kept);
        // Both scanners read the map the same way.
        let scanned = Iff::scan_types(&b, &[*b"SPR2"]).unwrap();
        for scan in [scanned, stream(&b, &mut 0)] {
            assert!(scan.map_error().is_none(), "{}", inside.len());
            let ids: Vec<_> = scan
                .resource_order(b"SPR2")
                .unwrap()
                .iter()
                .map(|c| (c.id, c.offset))
                .collect();
            assert_eq!(ids, mapped);
        }
        let raw = ResourceMap::parse(&b[map..]).unwrap();
        let labels: Vec<_> = raw.types[b"SPR2"]
            .iter()
            .map(|e| (e.id, e.label.clone().into_bytes()))
            .collect();
        assert_eq!(labels, [(1, vec![b'L'; 63]), (2, kept.to_vec())]);
        // Other bytes after the last entry are still refused.
        let mut extra = b.clone();
        extra.extend([0, 0]);
        let at = map - 76 + 4;
        let size = u32::from_be_bytes(extra[at..at + 4].try_into().unwrap()) + 2;
        extra[at..at + 4].copy_from_slice(&size.to_be_bytes());
        assert!(Iff::parse(extra.clone()).unwrap().map_error().is_some());
        assert!(stream(&extra, &mut 0).map_error().is_some());
        assert!(ResourceMap::parse(&extra[map..]).is_err());
    }

    // Without a map, with a map listing a map (ignored), or with a map that
    // cannot be used, the table's labels are the chunk headers'.
    let mut unmapped = header();
    chunks(&mut unmapped);
    let mut ignored = header();
    let [one, ..] = chunks(&mut ignored);
    add_named_map(
        &mut ignored,
        &[(b"SPR2", one, 1, 0, b"Map one"), (b"rsmp", 0, 0, 0, b"")],
    );
    let mut broken = header();
    chunks(&mut broken);
    add_named_map(&mut broken, &[(b"SPR2", 9999, 1, 0, b"Map one")]);
    for b in [unmapped, ignored, broken] {
        let iff = Iff::parse(b).unwrap();
        for id in 1..=4 {
            let (header, resource) = resource_label(&iff, id);
            assert_eq!(header, resource);
        }
        assert_eq!(resource_label(&iff, 1).1, b"Header one");
    }
    // A chunk the map does not list is no resource; asked anyway, its
    // label is its header's.
    let mut b = header();
    let [one, ..] = chunks(&mut b);
    add_named_map(&mut b, &[(b"SPR2", one, 1, 0, b"Map one")]);
    let iff = Iff::parse(b).unwrap();
    assert!(iff.get(b"SPR2", 2).is_none());
    let unlisted = iff.chunks.iter().find(|c| c.id == 2).unwrap();
    assert_eq!(iff.resource_label_bytes(unlisted), b"Header two");
    assert_eq!(resource_label(&iff, 1).1, b"Map one");
    // A header label is kept to 63 bytes as well (0x41c582, 0x46f748).
    let mut b = header();
    add_labelled(&mut b, b"SPR2", 1, &[b'H'; 64], b"one");
    let iff = Iff::parse(b).unwrap();
    let (header, resource) = resource_label(&iff, 1);
    assert_eq!((header.len(), resource), (64, vec![b'H'; 63]));
}

/// `Iff::scan_types_from_reader` over `b` for `SPR2`, adding the bytes it
/// reads to `read`.
fn stream(b: &[u8], read: &mut usize) -> sims_formats::iff::ScannedIff {
    Iff::scan_types_from_reader(
        b.len(),
        |at, dst: &mut [u8]| -> Result<(), ()> {
            *read += dst.len();
            dst.fill(0);
            let end = (at + dst.len()).min(b.len());
            if at < end {
                dst[..end - at].copy_from_slice(&b[at..end]);
            }
            Ok(())
        },
        &[*b"SPR2"],
    )
    .unwrap()
}

#[test]
fn a_map_of_long_labels_is_read_in_one_pass() {
    // One label of 80,000 bytes with no NUL until its end, and a count
    // that has every entry read from inside it: each entry takes 8 bytes
    // and a cut label of 64. Each label is looked at only as far as 0x46f748
    // keeps it, so the map is read once, not once per entry.
    let mut b = header();
    let one = add_labelled(&mut b, b"SPR2", 1, b"one", b"one");
    add_named_map(&mut b, &[(b"SPR2", one, 1, 0, &[b'L'; 80_000])]);
    let map = u32::from_be_bytes(b[60..64].try_into().unwrap()) as usize + 76;
    let entries = 80_000 / 72;
    b[map + 24..map + 28].copy_from_slice(&(entries as u32).to_le_bytes());
    let raw = ResourceMap::parse(&b[map..]).unwrap();
    assert_eq!(raw.types[b"SPR2"].len(), entries);
    assert!(raw.types[b"SPR2"].iter().all(|e| e.label == "L".repeat(63)));
    // The entries name no chunk, so the map cannot be used; reading it
    // still takes one pass.
    let mut read = 0;
    let scan = stream(&b, &mut read);
    assert!(scan.map_error().is_some());
    assert!(read < 4 * b.len(), "{read} bytes read for {}", b.len());
    assert!(Iff::parse(b).unwrap().map_error().is_some());
}

/// Needs the game: set `SIMS_INSTALL` to the install folder.
///
/// Every floor pattern file of the install (the base game's `floors.iff`
/// and the `.flr` files, loose or in archives) has a resource map that the
/// open uses, and each sprite's map label is its header label. The first
/// byte is what a floor's footstep category is read from (0x49fd95).
#[test]
fn the_installs_floor_sprites_map_labels_are_their_header_labels() {
    use std::path::{Path, PathBuf};
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to read the install's floor files");
        return;
    };
    #[derive(Default)]
    struct Count {
        files: usize,
        sprites: usize,
    }
    fn check(label: &str, bytes: Vec<u8>, count: &mut Count) {
        let iff = Iff::parse(bytes).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(iff.map_error().is_none(), "{label}");
        assert!(iff.bytes[60..64] != [0; 4], "{label}: no resource map");
        // The map is used: it does not list a map with ID 0 and flags'
        // high byte 0, which would make the open ignore it (0x41c4c2).
        // The map the header points at, the one the open reads.
        let at = u32::from_be_bytes(iff.bytes[60..64].try_into().unwrap()) as usize;
        let map = iff.chunks.iter().find(|c| c.offset == at).unwrap();
        assert_eq!(map.tag, *b"rsmp", "{label}");
        let map = ResourceMap::parse(iff.data(map)).unwrap();
        let ignored = map
            .types
            .get(b"rsmp")
            .is_some_and(|entries| entries.iter().any(|e| e.id == 0 && e.flags >> 8 == 0));
        assert!(!ignored, "{label}: ignored map");
        count.files += 1;
        for chunk in iff.all(b"SPR2") {
            let (header, map) = (iff.label_bytes(chunk), iff.resource_label_bytes(chunk));
            assert_eq!(header, map, "{label} #{}", chunk.id);
            count.sprites += 1;
        }
    }
    // The listing is sorted before use.
    #[allow(clippy::disallowed_methods)]
    fn walk(dir: &Path, count: &mut Count) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, count);
                continue;
            }
            let name = path.to_string_lossy().to_lowercase();
            if name.ends_with(".flr") || name.ends_with("/floors.iff") {
                check(&name, std::fs::read(&path).unwrap(), count);
            } else if name.ends_with(".far") {
                let bytes = std::fs::read(&path).unwrap();
                let len = bytes.len() as u64;
                let Ok(offset) = far::manifest_offset(&bytes, len) else {
                    continue;
                };
                let directory = far::directory(&bytes[offset as usize..], len).unwrap();
                for entry in directory {
                    if !entry.within_payload(offset) || !entry.name.to_lowercase().ends_with(".flr")
                    {
                        continue;
                    }
                    let start = entry.offset as usize;
                    let member = bytes[start..start + entry.stored_size as usize].to_vec();
                    check(&format!("{name}:{}", entry.name), member, count);
                }
            }
        }
    }
    let mut count = Count::default();
    walk(&root, &mut count);
    eprintln!("{} floor files, {} sprites", count.files, count.sprites);
    // The Complete Collection: 209 files (11 loose, 198 archived) and 796
    // sprites. Extra copies only raise the counts.
    assert!(count.files >= 209, "{}", count.files);
    assert!(count.sprites >= 796, "{}", count.sprites);
}
