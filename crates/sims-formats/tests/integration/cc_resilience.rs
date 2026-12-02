//! Deterministic clean-room malformed-input, OOM-guard, and custom-content
//! resilience tests for `sims-formats`. Synthetic buffers only.

use sims_formats::{
    animation, avatar,
    behavior::{Behavior, InteractionTable, ObjectDefinition},
    bitmap,
    career::Career,
    execution::{ObjectFunctions, Slots, constants, global_link},
    family_file::FamilyFile,
    far,
    ffn::Font,
    field::Fields,
    iff::{Iff, ResourceMap},
    lot::{self, Array, GuidTable, House, HouseView, ObjectTypes, Simulator},
    neighborhood::{Family, Neighborhood, Neighbors},
    neighborhood_file::NeighborhoodFile,
    sprite::{Channel, DrawGroup, Frame, LegacySpriteSet, Palette, Preview, SpriteSet},
    strings::StringTable,
    tatt::Tatt,
    tuning::Constants,
    ui_table,
};
use std::collections::BTreeMap;

fn bmp_header(width: i32, height: i32, depth: u16, compression: u32, offset: u32) -> Vec<u8> {
    let mut b = b"BM".to_vec();
    b.extend(0u32.to_le_bytes()); // file size
    b.extend(0u32.to_le_bytes()); // reserved
    b.extend(offset.to_le_bytes());
    b.extend(40u32.to_le_bytes()); // DIB header size
    b.extend(width.to_le_bytes());
    b.extend(height.to_le_bytes());
    b.extend(1u16.to_le_bytes()); // planes
    b.extend(depth.to_le_bytes());
    b.extend(compression.to_le_bytes());
    b.extend([0u8; 20]);
    b
}

#[test]
fn truncated_or_unsupported_large_bmp_rejects_without_upfront_oom() {
    // 54-byte 4096x4096 24-bit BMP with zero pixel bytes (would allocate 48 MiB
    // if rows were allocated before validating pixel length).
    let short_24 = bmp_header(4096, 4096, 24, 0, 54);
    assert!(bitmap::bmp(&short_24).is_err());

    // 54-byte 4096x4096 unsupported depth/compression.
    let bad_depth = bmp_header(4096, 4096, 16, 3, 54);
    assert!(bitmap::bmp(&bad_depth).is_err());

    // 4096x4096 8-bit RLE8 with empty body.
    let mut rle_empty = bmp_header(4096, 4096, 8, 1, 54 + 4);
    rle_empty[46..50].copy_from_slice(&1u32.to_le_bytes()); // clr_used = 1
    rle_empty.extend([0, 0, 0, 0]);
    assert!(bitmap::bmp(&rle_empty).is_err());

    // 4096x4096 8-bit RLE8 with valid palette + incomplete 2-byte delta escape
    // must reject before allocating the 48 MiB RGB buffer.
    let mut rle_incomplete_escape = rle_empty.clone();
    rle_incomplete_escape.extend([0x00, 0x02]);
    assert!(bitmap::bmp(&rle_incomplete_escape).is_err());

    // Valid sparse RLE8 BMP (immediate EOB `[0, 1]`) still decodes cleanly.
    let mut rle_valid = bmp_header(4, 4, 8, 1, 54 + 4);
    rle_valid[46..50].copy_from_slice(&1u32.to_le_bytes());
    rle_valid.extend([30, 20, 10, 0]); // BGR -> RGB [10, 20, 30]
    rle_valid.extend([0x00, 0x01]);
    let img = bitmap::bmp(&rle_valid).unwrap();
    assert_eq!((img.width, img.height), (4, 4));
    assert_eq!(img.pixel(0, 0), Some([10, 20, 30, 255]));
}

#[test]
fn truncated_large_spr2_and_legacy_spr_reject_before_allocation() {
    let palette = Palette(vec![[0, 0, 0], [255, 255, 255]]);

    // 16-byte truncated 4096x4096 SPR2 frame (no row markers).
    let mut spr2_trunc = Vec::new();
    spr2_trunc.extend(4096u16.to_le_bytes());
    spr2_trunc.extend(4096u16.to_le_bytes());
    spr2_trunc.extend(7u32.to_le_bytes());
    spr2_trunc.extend([0u8; 8]);
    assert!(Frame::decode(&spr2_trunc, &palette).is_err());

    // 4096x4096 SPR2 frame with an invalid first row opcode (command 7) must
    // reject during dry-run validation before allocating 80 MiB.
    let mut spr2_bad_op = spr2_trunc.clone();
    spr2_bad_op.extend((7u16 << 13).to_le_bytes());
    assert!(Frame::decode(&spr2_bad_op, &palette).is_err());

    // Valid sparse SPR2 frame ending with a single 0xA000 end-of-sprite marker.
    let mut spr2_sparse = Vec::new();
    spr2_sparse.extend(4u16.to_le_bytes());
    spr2_sparse.extend(4u16.to_le_bytes());
    spr2_sparse.extend(7u32.to_le_bytes());
    spr2_sparse.extend([0u8; 8]);
    spr2_sparse.extend(0xA000u16.to_le_bytes());
    let decoded = Frame::decode(&spr2_sparse, &palette).unwrap();
    assert_eq!((decoded.width, decoded.height), (4, 4));
    assert!(decoded.rgba.iter().all(|&b| b == 0));

    // 10-byte truncated 4096x4096 SPR# frame inside a LegacySpriteSet.
    let mut spr1 = Vec::new();
    for word in [503u32, 1, 0xFFFF_FFFF, 16] {
        spr1.extend(word.to_le_bytes());
    }
    // Rect: top=0, left=0, bottom=4096, right=4096, plus 2 padding bytes; no RLE ops.
    for word in [0i16, 0, 4096, 4096, 0] {
        spr1.extend(word.to_le_bytes());
    }
    let set = LegacySpriteSet::parse(&spr1).unwrap();
    assert!(set.decode_with_palette(&spr1, 0, &palette).is_err());

    // 4096x4096 SPR# frame with invalid first row opcode (7) rejects before
    // allocating 64 MiB.
    let mut spr1_bad_op = spr1.clone();
    spr1_bad_op.extend([7u8, 0]);
    let set_bad = LegacySpriteSet::parse(&spr1_bad_op).unwrap();
    assert!(
        set_bad
            .decode_with_palette(&spr1_bad_op, 0, &palette)
            .is_err()
    );
}

#[test]
fn dgrp_exact_length_fixtures_for_all_supported_versions() {
    for version in 20000u16..=20004 {
        let mut raw = Vec::new();
        raw.extend(version.to_le_bytes());
        if version < 20003 {
            raw.extend(1u16.to_le_bytes()); // 1 view
            raw.extend(1u16.to_le_bytes()); // 1 sprite
            raw.push(0); // direction
            raw.push(1); // zoom
            // 12-byte base sprite header
            for word in [0u16, 100, 0, 0, 1, 2] {
                raw.extend(word.to_le_bytes());
            }
            if version >= 20001 {
                // z from 20001 up (0x4079c2): +4 bytes = 16
                raw.extend(0.5f32.to_le_bytes());
            }
        } else {
            raw.extend(1u32.to_le_bytes()); // 1 view
            raw.extend(0u32.to_le_bytes()); // direction
            raw.extend(1u32.to_le_bytes()); // zoom
            raw.extend(1u32.to_le_bytes()); // 1 sprite
            raw.extend(100u32.to_le_bytes()); // id
            raw.extend(0u32.to_le_bytes()); // frame
            raw.extend(1i32.to_le_bytes()); // x
            raw.extend(2i32.to_le_bytes()); // y
            raw.extend(0.5f32.to_le_bytes()); // z
            raw.extend(0u32.to_le_bytes()); // flags
            if version == 20004 {
                raw.extend(0.25f32.to_le_bytes()); // ox
                raw.extend(0.75f32.to_le_bytes()); // oy
            }
        }
        let group = DrawGroup::parse(&raw)
            .unwrap_or_else(|e| panic!("DGRP v{version} exact length failed: {e}"));
        assert_eq!(group.version, version);
        assert_eq!(group.views.len(), 1);
        assert_eq!(group.views[0].sprites.len(), 1);
        assert_eq!(group.views[0].sprites[0].id, 100);

        // One byte shorter must fail cleanly.
        assert!(
            DrawGroup::parse(&raw[..raw.len() - 1]).is_err(),
            "DGRP v{version} truncated by 1 byte should fail"
        );
    }
}

#[test]
fn preview_channel_handles_zero_width_and_short_depth_without_panicking() {
    let preview = Preview {
        width: 0,
        height: 1,
        origin: [0, 0],
        rgba: vec![10, 20, 30, 128, 40, 50, 60, 255],
        depth: vec![7], // shorter than rgba.len() / 4
        notes: Vec::new(),
    };
    let color = preview.channel(Channel::Color, true);
    assert_eq!(color.len(), 8);
    assert_eq!(color[3], 255);
    assert_eq!(color[7], 255);

    let depth = preview.channel(Channel::Depth, false);
    assert_eq!(depth, [7, 7, 7, 255, 255, 255, 255, 255]);
}

#[test]
fn truncated_large_array_and_overflowing_cell_reject_cleanly() {
    for encoding in [0u32, 1, 99] {
        let mut raw = Vec::new();
        for word in [0u32, 4096, 4096, 4, encoding] {
            raw.extend(word.to_le_bytes());
        }
        assert!(Array::parse(&raw).is_err(), "encoding {encoding}");
    }

    let constructed = Array {
        width: usize::MAX,
        height: usize::MAX,
        stride: 14,
        encoding: 0,
        data: vec![0; 14],
    };
    assert!(constructed.cell(usize::MAX - 1, 0).is_none());
}

#[test]
fn cfp_rejects_undersized_and_malformed_streams_before_allocating() {
    assert!(animation::read_cfp(&[], 1_000_000, 1_000_000).is_err());
    assert!(animation::read_cfp(&[0; 16], 1_000_000, 1_000_000).is_err());

    // A 336-byte stream satisfies the lower bound for 1_000_000 translations +
    // 1_000_000 rotations, but begins with reserved opcode 0xFD and must fail
    // during zero-allocation validation before allocating 28 MiB.
    let mut bad_reserved = vec![0u8; 336];
    bad_reserved[0] = 253;
    let err = animation::read_cfp(&bad_reserved, 1_000_000, 1_000_000)
        .unwrap_err()
        .to_string();
    assert!(err.contains("reserved CFP opcode"), "{err}");

    // Valid single-sample CFP (1 delta byte per axis = 3 + 4 = 7 bytes) still works.
    let decoded = animation::read_cfp(&[126; 7], 1, 1).unwrap();
    assert_eq!(decoded.translations.len(), 1);
    assert_eq!(decoded.rotations.len(), 1);
}

#[test]
fn career_ttab_and_strings_reject_inflated_counts() {
    // Unpacked CARR claiming 1_000_000 levels in a small buffer.
    // Header is 13 bytes; "A\0" lands at offset 15 (odd), so 1 alignment pad
    // byte brings `pos` to 16 before the `i32` level count.
    let mut carr_raw = Vec::new();
    carr_raw.extend(0u32.to_le_bytes());
    carr_raw.extend(0u32.to_le_bytes());
    carr_raw.extend(b"RRAC");
    carr_raw.push(0); // unpacked
    carr_raw.extend(b"A\0\0"); // NUL + even-alignment pad byte
    carr_raw.extend(1_000_000i32.to_le_bytes());
    let err = Career::parse(&carr_raw).unwrap_err().to_string();
    assert!(err.contains("invalid CARR level count"), "{err}");

    // Packed CARR claiming 1000 levels in a tiny buffer.
    let mut carr_packed = Vec::new();
    carr_packed.extend(0u32.to_le_bytes());
    carr_packed.extend(0u32.to_le_bytes());
    carr_packed.extend(b"RRAC");
    carr_packed.push(1); // packed
    carr_packed.extend(b"A\0\0"); // padded name
    carr_packed.extend([0xFF; 8]);
    assert!(Career::parse(&carr_packed).is_err());

    // Uncompressed TTAB v8 claiming 500 entries in a 16-byte buffer.
    let mut ttab = Vec::new();
    ttab.extend(500u16.to_le_bytes());
    ttab.extend(8u16.to_le_bytes());
    ttab.extend([0u8; 16]);
    assert!(InteractionTable::parse(&ttab).is_err());

    // Localized STR# (-3) claiming 20 entries in a 20-byte body (needs >= 60 bytes).
    let mut str_table = Vec::new();
    str_table.extend((-3i16).to_le_bytes());
    str_table.extend(20u16.to_le_bytes());
    str_table.extend([0u8; 20]);
    assert!(StringTable::parse(&str_table).is_err());
}

#[test]
fn objd_version_137_parses_for_early_custom_content() {
    let mut raw = vec![0u8; 216];
    raw[..4].copy_from_slice(&137u32.to_le_bytes());
    raw[28..32].copy_from_slice(&0xABCD_1234u32.to_le_bytes());
    raw[18..20].copy_from_slice(&4u16.to_le_bytes());
    let def = ObjectDefinition::parse(&raw).unwrap();
    assert_eq!(def.version, 137);
    assert_eq!(def.guid, 0xABCD_1234);
    assert_eq!(def.object_type, 4);

    // Adjacent unsupported versions stay rejected.
    for bad in [135u32, 143] {
        raw[..4].copy_from_slice(&bad.to_le_bytes());
        assert!(ObjectDefinition::parse(&raw).is_err(), "version {bad}");
    }
}

#[test]
fn neighborhood_file_rejects_zero_or_invalid_rsmp_offset() {
    let valid = NeighborhoodFile {
        neighborhood: Neighborhood {
            version: 0x49,
            data: [0; 16],
            inventories: Vec::new(),
            options: [false; 11],
            option_bytes: vec![0; 11],
            tail: Vec::new(),
        },
        neighbors: Neighbors {
            version: 0x49,
            entries: Vec::new(),
            tail: Vec::new(),
        },
        families: Vec::new(),
        type_attributes: Tatt {
            version: 0,
            packed: false,
            entries: Vec::new(),
            count_end: 0,
            consumed: 0,
        },
    };
    let good_bytes = valid
        .to_bytes(&sims_formats::neighborhood_file::Uninitialized::default())
        .unwrap();
    assert!(NeighborhoodFile::parse(&good_bytes).is_ok());

    // Mutating the header's rsmp offset to 0, <64, or a non-rsmp chunk (64 = NGBH)
    // must exercise `map_padding` and reject the invalid resource map cleanly.
    for bad_offset in [0u32, 12, 64] {
        let mut mutated = good_bytes.clone();
        mutated[60..64].copy_from_slice(&bad_offset.to_be_bytes());
        let err = NeighborhoodFile::parse(&mutated).unwrap_err().to_string();
        assert!(
            err.contains("resource map"),
            "offset {bad_offset} error: {err}"
        );
    }
}

#[test]
fn streaming_iff_scanner_rejects_huge_bogus_rsmp_without_allocating() {
    // Synthesize a virtual 100 MiB sparse IFF where the single `rsmp` chunk
    // spans nearly the whole file, testing:
    //  0: bad 8-byte zero prefix (exact offset 8 parity with slice parser)
    //  1: bad "pmsr" tag (exact offset 12 parity)
    //  2: valid header + count == 0 (unconsumed bytes at offset 20)
    //  3: valid header + 10_000_000 empty type groups (exceeds MAX_RSMP_TYPES at offset 20)
    let total_len: usize = 100 * 1024 * 1024;
    let rsmp_offset: usize = 64;
    let rsmp_chunk_len: usize = total_len - rsmp_offset;

    for (case, expected_offset, expected_substr) in [
        (0u8, 8usize, "unsupported resource-map stream header"),
        (1, 12, "unsupported resource-map stream header"),
        (2, 20, "unconsumed resource-map bytes"),
        (3, 20, "type-group limit"),
    ] {
        let mut header = [0u8; 64];
        header[..13].copy_from_slice(b"IFF FILE 2.5:");
        header[60..64].copy_from_slice(&(rsmp_offset as u32).to_be_bytes());

        let mut chunk_hdr = [0u8; 76];
        chunk_hdr[..4].copy_from_slice(b"rsmp");
        chunk_hdr[4..8].copy_from_slice(&(rsmp_chunk_len as u32).to_be_bytes());

        let mut rsmp_prefix = [0u8; 20];
        match case {
            0 => rsmp_prefix[0] = 1,
            1 => rsmp_prefix[8..12].copy_from_slice(b"NOPE"),
            2 => rsmp_prefix[8..12].copy_from_slice(b"pmsr"),
            3 => {
                rsmp_prefix[8..12].copy_from_slice(b"pmsr");
                rsmp_prefix[16..20].copy_from_slice(&10_000_000u32.to_le_bytes());
            }
            _ => unreachable!(),
        }

        let mut max_read = 0usize;
        let scanned = Iff::scan_types_from_reader(
            total_len,
            |offset, dst| -> std::result::Result<(), &'static str> {
                max_read = max_read.max(dst.len());
                dst.fill(0);
                let copy_region = |base: usize, src: &[u8], dst: &mut [u8]| {
                    let start = offset.max(base);
                    let end = (offset + dst.len()).min(base + src.len());
                    if start < end {
                        dst[start - offset..end - offset]
                            .copy_from_slice(&src[start - base..end - base]);
                    }
                };
                copy_region(0, &header, dst);
                copy_region(rsmp_offset, &chunk_hdr, dst);
                copy_region(rsmp_offset + 76, &rsmp_prefix, dst);
                Ok(())
            },
            &[*b"OBJD"],
        )
        .unwrap();
        let err = scanned
            .map_error()
            .unwrap_or_else(|| panic!("case {case} should record map_error"));
        assert_eq!(err.offset, expected_offset, "case {case}: {err}");
        assert!(
            err.to_string().contains(expected_substr),
            "case {case}: {err}"
        );
        assert!(
            max_read <= 64 * 1024,
            "case {case} allocated {max_read} bytes for huge bogus rsmp"
        );
    }
}

#[test]
fn field_string_alignment_near_usize_max_origin_does_not_overflow() {
    let mut fields = Fields::new(b"ab\0\0", usize::MAX);
    assert_eq!(fields.string().unwrap(), "ab");
}

#[test]
fn deterministic_fuzz_all_format_parsers_never_panic() {
    let mut state = 0x9E37_79B9u32;
    let empty_palette = Palette(vec![[0, 0, 0]]);
    let empty_types = ObjectTypes {
        version: 2,
        entries: Vec::new(),
    };
    let empty_constants = BTreeMap::new();
    for len in 0..=256usize {
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bytes.push((state >> 24) as u8);
        }
        let _ = Iff::parse(bytes.clone());
        let _ = Iff::scan_types(&bytes, &[*b"OBJD", *b"GLOB"]);
        let _ = ResourceMap::parse(&bytes);
        if bytes.len() >= 16 {
            let hdr: [u8; 16] = bytes[..16].try_into().unwrap();
            let _ = far::manifest_offset(&hdr, bytes.len() as u64);
        }
        let _ = far::directory(&bytes, bytes.len() as u64);
        let _ = Behavior::parse(&bytes);
        let _ = ObjectDefinition::parse(&bytes);
        let _ = InteractionTable::parse(&bytes);
        let _ = StringTable::parse(&bytes);
        let _ = StringTable::parse_chunk(&bytes, 0x10);
        let _ = StringTable::parse_chunk(&bytes, 0x00);
        let _ = SpriteSet::parse(&bytes);
        let _ = LegacySpriteSet::parse(&bytes);
        let _ = Frame::decode(&bytes, &empty_palette);
        let _ = DrawGroup::parse(&bytes);
        let _ = Palette::parse(&bytes);
        let _ = bitmap::bmp(&bytes);
        let _ = bitmap::tga(&bytes);
        let _ = Font::parse(&bytes);
        let _ = Slots::parse(&bytes);
        let _ = ObjectFunctions::parse(&bytes);
        let _ = constants(&bytes);
        let _ = global_link(&bytes);
        let _ = Career::parse(&bytes);
        let _ = Constants::parse(&bytes);
        let _ = Tatt::parse(&bytes);
        let _ = Array::parse(&bytes);
        let _ = ObjectTypes::parse(&bytes);
        let _ = GuidTable::parse(&bytes);
        let _ = Simulator::parse(&bytes);
        let _ = HouseView::parse(&bytes);
        let _ = House::parse(&bytes);
        let _ = lot::surface_map(&bytes, 0, true);
        let _ = lot::surface_map(&bytes, 1, false);
        let _ = Family::parse(&bytes);
        let _ = Family::parse_chunk(&bytes, 0);
        let _ = Neighbors::parse(&bytes);
        let _ = Neighborhood::parse(&bytes);
        let _ = NeighborhoodFile::parse(&bytes);
        let _ = FamilyFile::parse(&bytes);
        let _ = sims_formats::saved_objects::Objects::parse(&bytes, &empty_types, |_| Some(false));
        let _ = avatar::read_bcf(&bytes);
        let _ = avatar::read_bmf(&bytes);
        let _ = avatar::read_cmx(&bytes);
        let _ = avatar::read_skn(&bytes);
        let _ = animation::read_bcf(&bytes);
        let _ = animation::read_cfp(&bytes, 4, 4);
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let mut map = BTreeMap::new();
            let _ = ui_table::constants(text, &mut map);
            let _ = ui_table::includes(text);
            let _ = ui_table::table(text, &empty_constants);
        }
    }
}
