//! Map layout, thumbnail metrics, 5-6-5 surfaces, hit tests and the zoning
//! parser.

use super::*;

#[test]
fn map_origin_centers_800x600_inside_1024x768() {
    assert_eq!(map_origin([800, 600]), [0, 0]);
    assert_eq!(map_origin([1024, 768]), [112, 84]);
    assert_eq!(map_origin([640, 480]), [0, 0]);
    assert_eq!(map_clip_rect([800, 600]), [0, 0, 800, 600]);
    assert_eq!(map_clip_rect([1024, 768]), [112, 84, 912, 684]);
}

#[test]
fn thmb_parse_zero_pads_short_chunks_and_halves_toward_zero() {
    // 16-byte THMB leaves dy_extra = 0 (0x4e279f..0x4e27c6).
    let mut short = Vec::new();
    for v in [136i32, 131, -39, -3] {
        short.extend(v.to_le_bytes());
    }
    let parsed = ThmbMetrics::parse(&short).unwrap();
    assert_eq!(
        parsed,
        ThmbMetrics {
            anchor_x: 136,
            anchor_y: 131,
            anchor_y_extra: -39,
            dx_extra: -3,
            dy_extra: 0,
        }
    );

    let h = ThmbMetrics {
        dy_extra: 5,
        ..parsed
    }
    .halved();
    assert_eq!(h.anchor_x, 68);
    assert_eq!(h.anchor_y, 65);
    assert_eq!(h.anchor_y_extra, -19);
    assert_eq!(h.dx_extra, -1);
    assert_eq!(h.dy_extra, 2);
    // Present fallback THMB with sentinel X still halves all five fields (0x4e285a).
    assert_eq!(
        ThmbMetrics::CENTERED.halved().anchor_x,
        THMB_CENTER_SENTINEL / 2
    );
}

#[test]
fn cell_origin_handles_negative_extra_and_center_sentinel() {
    let m = ThmbMetrics {
        anchor_x: 57,
        anchor_y: 37,
        anchor_y_extra: 1,
        dx_extra: 0,
        dy_extra: -1,
    };
    assert_eq!(compute_cell_origin([699, 413], m, [114, 74]), [642, 374]);
    assert_eq!(
        compute_cell_origin([400, 300], ThmbMetrics::CENTERED, [101, 51]),
        [350, 275]
    );
}

#[test]
fn hostile_thmb_offsets_and_missing_thmb_sentinel_never_panic_or_bloat() {
    let off = Surface565::filled(4, 3, pack_565([10, 20, 30]));
    let on = Surface565::filled(6, 5, pack_565([40, 50, 60]));

    // dx_extra = i32::MIN previously panicked on `-dx` in debug builds.
    let min_metrics = ThmbMetrics {
        anchor_x: 0,
        anchor_y: 0,
        anchor_y_extra: 0,
        dx_extra: i32::MIN,
        dy_extra: i32::MIN,
    };
    let (normal, cutaway) = compose_lot_cells(&off, Some(&on), min_metrics);
    assert_eq!((normal.width, normal.height), (4, 3));
    assert!(cutaway.is_some());

    // Missing THMB installs THMB_CENTER_SENTINEL (0x7fffffff): roofs_on starts
    // off-surface (at x = 0x7fffffff) and roofs_off sits at (0, 0), bounded to
    // roofs_off's dimensions (matching 0x54e42e..0x54e8d6 without OOM).
    let (sent_normal, sent_cutaway) = compose_lot_cells(&off, Some(&on), ThmbMetrics::CENTERED);
    assert_eq!((sent_normal.width, sent_normal.height), (4, 3));
    assert_eq!(sent_normal.pixels, off.pixels);
    assert_eq!(sent_cutaway.unwrap().pixels, off.pixels);

    // Large positive offsets cannot allocate huge 2048×2048 buffers.
    let huge_metrics = ThmbMetrics {
        anchor_x: 0,
        anchor_y: 0,
        anchor_y_extra: 0,
        dx_extra: 50_000,
        dy_extra: 50_000,
    };
    let (bounded, _) = compose_lot_cells(&off, Some(&on), huge_metrics);
    assert_eq!((bounded.width, bounded.height), (4, 3));
}

#[test]
fn surface565_and_oversized_viewport_never_overflow_or_panic() {
    // Overflowing Surface565::filled / from_bitmap / get
    let overflow_filled = Surface565::filled(usize::MAX, 2, 0);
    assert_eq!((overflow_filled.width, overflow_filled.height), (0, 0));

    let bad_bmp = BitmapImage {
        width: u32::MAX,
        height: u32::MAX,
        rgba: Vec::new(),
    };
    let from_bad = Surface565::from_bitmap(&bad_bmp);
    assert_eq!((from_bad.width, from_bad.height), (0, 0));

    let bad_surf = Surface565 {
        width: usize::MAX,
        height: 2,
        pixels: vec![0x1234],
    };
    assert!(!bad_surf.is_valid());
    assert_eq!(bad_surf.get(1, 1), None);
    assert_eq!(resample_half_565(&bad_surf).pixels.len(), 0);
    let _ = highlight_surface(&bad_surf, DEFAULT_HIGHLIGHT_RGB);

    // Oversized viewport never panics in render() and errors in try_render().
    let map = make_test_map(NeighborhoodKind::Classic, Vec::new());
    let huge_opts = RenderOptions {
        viewport: [u32::MAX, u32::MAX],
        ..RenderOptions::default()
    };
    assert!(map.try_render(&huge_opts).is_err());
    let empty = map.render(&huge_opts);
    assert_eq!((empty.width, empty.height), (0, 0));
}

#[test]
fn resample_half_uses_ceil_and_preserves_colorkey_holes() {
    let mut src = Surface565::filled(5, 3, pack_565([120, 180, 60]));
    src.pixels[0] = COLOR_KEY_565;
    let half = resample_half_565(&src);
    assert_eq!((half.width, half.height), (3, 2));
    assert_ne!(half.pixels[half.width + 1], COLOR_KEY_565);

    let keyed = Surface565::filled(4, 4, COLOR_KEY_565);
    let half_keyed = resample_half_565(&keyed);
    assert!(half_keyed.pixels.iter().all(|&p| p == COLOR_KEY_565));

    let tiny = Surface565::filled(1, 1, pack_565([64, 128, 192]));
    let half_tiny = resample_half_565(&tiny);
    assert_eq!((half_tiny.width, half_tiny.height), (1, 1));
    assert_ne!(half_tiny.pixels[0], COLOR_KEY_565);
}

#[test]
fn highlight_brightens_interior_and_outlines_horizontal_edges() {
    let mid = pack_565([80, 100, 120]);
    let mut surf = Surface565::filled(5, 1, COLOR_KEY_565);
    surf.pixels[1] = mid;
    surf.pixels[2] = mid;
    surf.pixels[3] = mid;

    let hi = highlight_surface(&surf, DEFAULT_HIGHLIGHT_RGB);
    assert_eq!(hi.pixels[0], COLOR_KEY_565);
    assert_eq!(hi.pixels[4], COLOR_KEY_565);
    assert_eq!(hi.pixels[3], pack_565(DEFAULT_HIGHLIGHT_RGB));
    assert_eq!(
        hi.pixels[1],
        brighten_565(pack_565(DEFAULT_HIGHLIGHT_RGB), 1.0, HIGHLIGHT_Y_OFFSET)
    );
    assert_eq!(hi.pixels[2], brighten_565(mid, 1.0, HIGHLIGHT_Y_OFFSET));
    assert!(widen_565(hi.pixels[2])[0] > widen_565(mid)[0]);
}

#[test]
fn hit_test_matches_active_surface_and_allows_unclipped_silhouette() {
    let mut back = Surface565::filled(10, 10, pack_565([40, 80, 120]));
    back.pixels[0] = COLOR_KEY_565;

    let mut front = Surface565::filled(10, 10, COLOR_KEY_565);
    for i in 0..10 {
        front.pixels[5 * 10 + i] = pack_565([200, 60, 40]);
        front.pixels[i * 10 + 5] = pack_565([200, 60, 40]);
    }

    // Lot 3 overhangs past x = 800 (map right edge) to verify native
    // unclipped widget hit predicate (0x5e4071..0x5e40da).
    let overhang = Surface565::filled(10, 10, pack_565([90, 140, 180]));

    let map = make_test_map(
        NeighborhoodKind::Classic,
        vec![
            make_lot(1, [20, 20], back),
            make_lot(2, [20, 20], front),
            make_lot(3, [795, 50], overhang),
        ],
    );

    assert_eq!(map.hit_test([800, 600], [20, 20]), None);
    assert_eq!(map.hit_test([800, 600], [21, 21]), Some(1));
    assert_eq!(map.hit_test([800, 600], [25, 25]), Some(2));
    assert_eq!(map.hit_test([1024, 768], [25, 25]), None);
    assert_eq!(map.hit_test([1024, 768], [137, 109]), Some(2));
    // Overhanging pixel at 1024×768: 112 + 795 + 7 = 914 (> 912 map right edge).
    assert_eq!(map.hit_test([1024, 768], [914, 136]), Some(3));

    // Custom highlight RGB [255, 0, 255] turns a 1px isolated pixel into
    // COLOR_KEY_565: both Canvas::id_at and hit_test_with_options agree on None.
    let mut isolated = Surface565::filled(3, 1, COLOR_KEY_565);
    isolated.pixels[1] = 0x1234;
    let hi_map = make_test_map(
        NeighborhoodKind::Classic,
        vec![make_lot(1, [10, 10], isolated)],
    );
    let mut set = BTreeSet::new();
    set.insert(1);
    let opts = RenderOptions {
        viewport: [800, 600],
        highlighted_lots: set,
        highlight_rgb: [255, 0, 255],
        ..RenderOptions::default()
    };
    let canvas = hi_map.render(&opts);
    assert_eq!(canvas.id_at(11, 10), None);
    assert_eq!(hi_map.hit_test_with_options(&opts, [11, 10]), None);
    // Two-cell strip highlight boundary (0x54f347..0x54f3e1): when normal's
    // last pixel is opaque and cutaway's first pixel is COLOR_KEY_565, the
    // full-width scan turns normal's last pixel into outline_565 (which is
    // COLOR_KEY_565 for magenta highlight), so BOTH hit_test & Canvas::id_at
    // return None there.
    let mut two_cell_normal = Surface565::filled(2, 1, pack_565([40, 80, 120]));
    two_cell_normal.pixels[0] = pack_565([40, 80, 120]);
    let mut two_cell_cutaway = Surface565::filled(2, 1, pack_565([40, 80, 120]));
    two_cell_cutaway.pixels[0] = COLOR_KEY_565;
    let mut two_lot = make_lot(1, [10, 10], two_cell_normal);
    two_lot.roofs_off = Some(two_cell_cutaway);
    let two_map = make_test_map(NeighborhoodKind::Classic, vec![two_lot]);
    let two_canvas = two_map.render(&opts);
    assert_eq!(two_canvas.id_at(11, 10), None);
    assert_eq!(two_map.hit_test_with_options(&opts, [11, 10]), None);
}

#[test]
fn zoning_parser_preserves_duplicates_first_zone_and_stop_order() {
    let entry = |text: &str| TextEntry {
        language: US_ENGLISH,
        text: text.to_string(),
        comment: String::new(),
        raw_text: text.as_bytes().to_vec(),
        raw_comment: Vec::new(),
    };
    let table = StringTable {
        format: Format::Localized,
        entries: vec![
            entry("1, residential"),
            entry("1, community"),
            entry("3, bogus_zone"),
            entry("4, community (park)"),
            entry("5, residential community"),
            entry("65536 # stop, residential"),
            entry("2, residential"),
        ],
    };
    let parsed = parse_lot_zoning_table(&table);
    assert_eq!(parsed.rows.len(), 7);
    assert_eq!(parsed.first_zone.get(&1), Some(&LotZoning::Residential));
    // Unrecognized zoning text defaults to Residential (0x425052..0x42505e).
    assert_eq!(parsed.first_zone.get(&3), Some(&LotZoning::Residential));
    // Substring match after first comma (0x425004, 0x42502f).
    assert_eq!(parsed.first_zone.get(&4), Some(&LotZoning::Community));
    assert_eq!(parsed.first_zone.get(&5), Some(&LotZoning::Residential));
    let unleashed: Vec<u16> = parsed
        .rows
        .iter()
        .take_while(|&&(id, _)| id <= 80)
        .filter_map(|&(id, _)| u16::try_from(id).ok())
        .collect();
    // C atoi parses "65536 # stop" as 65536 and stops before lot 2 (0x557125).
    assert_eq!(unleashed, vec![1, 1, 3, 4, 5]);

    // NUL termination and 99-byte native buffer limit (0x424fb9..0x424fcb).
    let nul_entry = entry("6, neutral\0community");
    let mut long_text = String::from("7, ");
    long_text.push_str(&"x".repeat(96)); // 3 + 96 = 99 bytes before "community"
    long_text.push_str("community");
    let long_entry = entry(&long_text);
    let cstr_table = StringTable {
        format: Format::Pascal,
        entries: vec![nul_entry, long_entry],
    };
    let cstr_parsed = parse_lot_zoning_table(&cstr_table);
    assert_eq!(
        cstr_parsed.first_zone.get(&6),
        Some(&LotZoning::Residential)
    );
    assert_eq!(
        cstr_parsed.first_zone.get(&7),
        Some(&LotZoning::Residential)
    );

    // LotLocations parser accepts C atoi prefixes, NUL termination, and keeps
    // the first matching row for each lot ID (0x4e2501..0x4e257c).
    let loc_table = StringTable {
        format: Format::Pascal,
        entries: vec![
            entry("5 # lot, 300 # x, 120 # y"),
            entry("7, 100, 200"),
            entry("7, 999, 888"),
            entry("0, 50, 60\0, 999"),
            entry("8, only_one_comma"),
        ],
    };
    let locs = parse_lot_locations_table(&loc_table);
    assert_eq!(locs.get(&5), Some(&[300, 120]));
    assert_eq!(locs.get(&7), Some(&[100, 200]));
    assert_eq!(locs.get(&0), Some(&[50, 60]));
    assert_eq!(locs.get(&8), None);

    // Expansion tables (Downtown/Vacation/StudioTown/MagicTown) keep the
    // last matching row (0x4e215a..0x4e241a), and lookup dispatches by lot
    // ID across all six STR# tables with [0, 0] fallback (0x4e20a9..0x4e2440).
    let dt_table = StringTable {
        format: Format::Pascal,
        entries: vec![entry("21, 187, 236"), entry("21, 359, 152")],
    };
    let all_locs = LotLocations {
        classic: parse_lot_locations_table(&StringTable {
            format: Format::Pascal,
            entries: vec![entry("5, 11, 22")],
        }),
        downtown: parse_lot_locations_table_with(&dt_table, true, Some(49)),
        unleashed: locs,
        ..LotLocations::default()
    };
    // Unleashed screen listing Lot 21 still resolves via STR# 2 (last match).
    assert_eq!(all_locs.anchor_for(21, true), [359, 152]);
    assert_eq!(all_locs.anchor_for(5, true), [300, 120]);
    assert_eq!(all_locs.anchor_for(5, false), [11, 22]);
    // Missing STR# 7 (Magic Town) or unmapped lot ID retains [0, 0].
    assert_eq!(all_locs.anchor_for(90, false), [0, 0]);
    assert_eq!(all_locs.anchor_for(15, true), [0, 0]);

    // Legacy \0CST caret-delimited string table parsing (0x470178..0x470209).
    let cst = parse_cst_chunk(b"ignored^21, 410, 315^noise^22, 10, 20^unclosed");
    let cst_dt = parse_lot_locations_table_with(&cst, true, Some(49));
    assert_eq!(cst_dt.get(&21), Some(&[410, 315]));
    assert_eq!(cst_dt.get(&22), Some(&[10, 20]));

    // Interleaved language blocks in version -3 (Format::Localized) reset
    // insertion index on language change, putting later English blocks ahead
    // of earlier ones (0x470002, 0x470482).
    let entry_lang = |lang: u8, s: &str| TextEntry {
        language: lang,
        text: s.to_string(),
        comment: String::new(),
        raw_text: s.as_bytes().to_vec(),
        raw_comment: Vec::new(),
    };
    let interleaved = StringTable {
        format: Format::Localized,
        entries: vec![
            entry_lang(US_ENGLISH, "1, 235, 245"),
            entry_lang(2, "1, 999, 999"),
            entry_lang(US_ENGLISH, "1, 435, 445"),
        ],
    };
    let interleaved_locs = parse_lot_locations_table(&interleaved);
    assert_eq!(interleaved_locs.get(&1), Some(&[435, 445]));

    // Native IFF opener rejects damaged header bytes after "IFF FILE 2.5:"
    // and invalid nonzero resource-map offsets (0x41c2d6..0x41c4f7), while
    // keeping indexed files with trailing bytes or differing physical chunk
    // IDs (0x41c500, 0x41d33b).
    let valid_iff = sims_formats::iff::write(&[]).expect("write empty IFF");
    assert!(NativeIff::parse(valid_iff.clone()).is_some());
    let mut bad_sig = valid_iff.clone();
    bad_sig[20] ^= 0xff;
    assert!(NativeIff::parse(bad_sig).is_none());
    let mut bad_rsmp = valid_iff;
    bad_rsmp[60..64].copy_from_slice(&0x1234u32.to_be_bytes());
    assert!(NativeIff::parse(bad_rsmp).is_none());

    // Build an indexed IFF 2.5 where rsmp maps STR# 4 to offset 64 even
    // though the physical chunk at 64 carries ID 99, plus 1 trailing byte.
    let str_payload = b"\xff\xff\x01\x001, 481, 84\0".to_vec();
    let mut rsmp_payload = Vec::new();
    rsmp_payload.extend_from_slice(&[0u8; 8]);
    rsmp_payload.extend_from_slice(b"pmsr");
    rsmp_payload.extend_from_slice(&0u32.to_le_bytes());
    rsmp_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 type
    rsmp_payload.extend_from_slice(&u32::from_be_bytes(*b"STR#").to_le_bytes());
    rsmp_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 entry
    rsmp_payload.extend_from_slice(&64u32.to_le_bytes()); // offset 64
    rsmp_payload.extend_from_slice(&4u16.to_le_bytes()); // map ID = 4
    rsmp_payload.extend_from_slice(&0x0010u16.to_le_bytes()); // flags
    rsmp_payload.extend_from_slice(&[0u8, 0u8]); // empty NUL label + pad
    rsmp_payload.extend_from_slice(&[0xde, 0xad]); // trailing padding inside rsmp (0x41c038)
    let rsmp_offset = 64 + 76 + str_payload.len();
    let mut indexed = sims_formats::iff::write(&[
        sims_formats::iff::ChunkData {
            tag: *b"STR#",
            id: 99, // differs from rsmp entry ID 4
            flags: 0x0010,
            label: String::new(),
            data: str_payload,
        },
        sims_formats::iff::ChunkData {
            tag: *b"rsmp",
            id: 0,
            flags: 0,
            label: String::new(),
            data: rsmp_payload,
        },
    ])
    .expect("write indexed IFF");
    indexed[60..64].copy_from_slice(&(rsmp_offset as u32).to_be_bytes());
    indexed.push(0xaa); // trailing byte ignored when rsmp skips physical scan
    let parsed_indexed = NativeIff::parse(indexed).expect("indexed IFF opens");
    let tbl = load_native_string_table(&parsed_indexed, 4).expect("STR# 4 via rsmp");
    assert_eq!(parse_lot_locations_table(&tbl).get(&1), Some(&[481, 84]));

    // Missing SIMI 1 rejects the lot (0x427f21), SIMI version 0x4a is
    // accepted with globals[37] read (0x46cfb3), and a corrupt optional
    // BMP_ 513 still leaves an intact BMP_ 512 drawable as a single cell
    // (0x4ded62..0x4ded72, 0x54e685..0x54e6a7).
    let bmp_1x1 = {
        // Minimal valid uncompressed 24-bit 1×1 BMP.
        let mut b = vec![0u8; 58];
        b[0..2].copy_from_slice(b"BM");
        b[2..6].copy_from_slice(&58u32.to_le_bytes());
        b[10..14].copy_from_slice(&54u32.to_le_bytes());
        b[14..18].copy_from_slice(&40u32.to_le_bytes());
        b[18..22].copy_from_slice(&1i32.to_le_bytes());
        b[22..26].copy_from_slice(&1i32.to_le_bytes());
        b[26..28].copy_from_slice(&1u16.to_le_bytes());
        b[28..30].copy_from_slice(&24u16.to_le_bytes());
        b[54..57].copy_from_slice(&[0x10, 0x20, 0x30]);
        b
    };
    let house_bytes = sims_formats::iff::write(&[
        sims_formats::iff::ChunkData {
            tag: *b"BMP_",
            id: 512,
            flags: 0,
            label: String::new(),
            data: bmp_1x1,
        },
        sims_formats::iff::ChunkData {
            tag: *b"BMP_",
            id: 513,
            flags: 0,
            label: String::new(),
            data: b"corrupt".to_vec(),
        },
    ])
    .expect("write synthetic house IFF");
    let house_iff = NativeIff::parse(house_bytes).expect("synthetic house opens");
    assert_eq!(read_lot_filter_mask(&house_iff), None);
    let built = build_lot_cells(&house_iff, false, None)
        .expect("corrupt optional BMP_ 513 does not error")
        .expect("intact BMP_ 512 remains drawable");
    assert_eq!((built.normal.width, built.normal.height), (1, 1));
    assert!(built.roofs_off.is_none());

    let mut simi_4a = vec![0u8; 12 + 64 * 2];
    simi_4a[4..8].copy_from_slice(&0x4au32.to_le_bytes());
    simi_4a[8..12].copy_from_slice(b"IMIS");
    simi_4a[12 + 37 * 2..12 + 38 * 2].copy_from_slice(&0x0005u16.to_le_bytes());
    let simi_iff = NativeIff::parse(
        sims_formats::iff::write(&[sims_formats::iff::ChunkData {
            tag: *b"SIMI",
            id: 1,
            flags: 0x0010,
            label: String::new(),
            data: simi_4a,
        }])
        .expect("write SIMI 0x4a IFF"),
    )
    .expect("SIMI 0x4a IFF opens");
    assert_eq!(read_lot_filter_mask(&simi_iff), Some(0x0005));

    // Also verify an unpadded final rsmp entry (8 fixed bytes + single NUL
    // byte, no trailing pad byte past EOF) still opens (0x464c3e).
    let mut unpadded_rsmp = Vec::new();
    unpadded_rsmp.extend_from_slice(&[0u8; 8]);
    unpadded_rsmp.extend_from_slice(b"pmsr");
    unpadded_rsmp.extend_from_slice(&0u32.to_le_bytes());
    unpadded_rsmp.extend_from_slice(&1u32.to_le_bytes());
    unpadded_rsmp.extend_from_slice(&u32::from_be_bytes(*b"STR#").to_le_bytes());
    unpadded_rsmp.extend_from_slice(&1u32.to_le_bytes());
    unpadded_rsmp.extend_from_slice(&64u32.to_le_bytes());
    unpadded_rsmp.extend_from_slice(&4u16.to_le_bytes());
    unpadded_rsmp.extend_from_slice(&0x0010u16.to_le_bytes());
    unpadded_rsmp.push(0u8); // NUL with no alignment pad byte
    let mut unpadded_iff = sims_formats::iff::write(&[
        sims_formats::iff::ChunkData {
            tag: *b"STR#",
            id: 99,
            flags: 0x0010,
            label: String::new(),
            data: b"\xff\xff\x01\x005, 481, 84\0".to_vec(),
        },
        sims_formats::iff::ChunkData {
            tag: *b"rsmp",
            id: 0,
            flags: 0,
            label: String::new(),
            data: unpadded_rsmp,
        },
    ])
    .expect("write unpadded rsmp IFF");
    let unpadded_off = 64 + 76 + b"\xff\xff\x01\x005, 481, 84\0".len();
    unpadded_iff[60..64].copy_from_slice(&(unpadded_off as u32).to_be_bytes());
    let parsed_unpadded = NativeIff::parse(unpadded_iff).expect("unpadded rsmp opens");
    let utbl = load_native_string_table(&parsed_unpadded, 4).expect("STR# 4 via unpadded rsmp");
    assert_eq!(parse_lot_locations_table(&utbl).get(&5), Some(&[481, 84]));

    // Big-endian SIMI 1 (byte[0] = 1) with non-IMIS bytes 8..12 (0x464edd, 0x464936).
    let mut simi_be = vec![0u8; 12 + 64 * 2];
    simi_be[0] = 1;
    simi_be[4..8].copy_from_slice(&0x45u32.to_le_bytes());
    simi_be[8..12].copy_from_slice(b"XXXX");
    simi_be[12 + 37 * 2..12 + 38 * 2].copy_from_slice(&0x0002u16.to_be_bytes());
    let simi_be_iff = NativeIff::parse(
        sims_formats::iff::write(&[sims_formats::iff::ChunkData {
            tag: *b"SIMI",
            id: 1,
            flags: 0x0010,
            label: String::new(),
            data: simi_be,
        }])
        .expect("write big-endian SIMI IFF"),
    )
    .expect("big-endian SIMI IFF opens");
    assert_eq!(read_lot_filter_mask(&simi_be_iff), Some(0x0002));
}

/// An unindexed IFF holding each `(tag, payload)` as resource 1, little-endian.
fn string_iff(chunks: &[(&[u8; 4], &[u8])]) -> NativeIff {
    let chunks: Vec<_> = chunks
        .iter()
        .map(|&(tag, data)| sims_formats::iff::ChunkData {
            tag: *tag,
            id: 1,
            flags: 0x0010,
            label: String::new(),
            data: data.to_vec(),
        })
        .collect();
    NativeIff::parse(sims_formats::iff::write(&chunks).expect("write IFF")).expect("IFF opens")
}

/// A count word, then length-prefixed rows (0x4700d7).
fn counted_rows(rows: &[&[u8]]) -> Vec<u8> {
    let mut data = (rows.len() as i16).to_le_bytes().to_vec();
    for row in rows {
        data.push(row.len() as u8);
        data.extend(*row);
    }
    data
}

#[test]
fn length_prefixed_rows_have_0xa1_and_0xd5_replaced() {
    // 0x4700f5..0x47010b: 0xa1 becomes `o`, 0xd5 becomes `'`.
    let data = counted_rows(&[b"3, c\xa1mmunity", b"\xd5x\xd5"]);
    let table = StringTable::parse_chunk(&data, 0x10).unwrap();
    assert_eq!(table.format, Format::MacResource);
    let rows = native_us_entries(&table);
    assert_eq!(rows, [&b"3, community"[..], b"'x'"]);
    assert_eq!(
        parse_lot_zoning_table(&table).first_zone.get(&3),
        Some(&LotZoning::Community)
    );
    // `StringTable::parse` reads a leading 0 as version 0 with a count
    // after it, and its rows are length-prefixed too. (Through the IFF
    // path, `parse_chunk` reads a leading 0 as an empty count, as 0x4700d7
    // does.)
    let mut pascal = 0i16.to_le_bytes().to_vec();
    pascal.extend(counted_rows(&[b"\xa1\xd5"]));
    let table = StringTable::parse(&pascal).unwrap();
    assert_eq!(table.format, Format::Pascal);
    assert_eq!(native_us_entries(&table), [&b"o'"[..]]);
    // Terminated rows keep both bytes.
    let mut terminated = (-1i16).to_le_bytes().to_vec();
    terminated.extend(1u16.to_le_bytes());
    terminated.extend(b"3, c\xa1mmunity\xd5\0");
    let table = StringTable::parse_chunk(&terminated, 0x10).unwrap();
    assert_eq!(native_us_entries(&table), [&b"3, c\xa1mmunity\xd5"[..]]);
    assert_eq!(
        parse_lot_zoning_table(&table).first_zone.get(&3),
        Some(&LotZoning::Residential)
    );
}

#[test]
fn the_cst_table_is_read_only_when_str_is_absent() {
    let cst: &[u8] = b"^4, community^";
    // No STR# 1: the loader's second call reads the CST chunk (0x47033b).
    let iff = string_iff(&[(b"\0CST", cst)]);
    let table = load_native_string_table(&iff, 1).expect("CST 1");
    assert_eq!(native_us_entries(&table), [&b"4, community"[..]]);
    // A STR# 1 that reads is the table, even with a CST beside it.
    let str_rows = counted_rows(&[b"5, community"]);
    let iff = string_iff(&[(b"STR#", &str_rows), (b"\0CST", cst)]);
    let table = load_native_string_table(&iff, 1).expect("STR# 1");
    assert_eq!(native_us_entries(&table), [&b"5, community"[..]]);
    // A STR# 1 that does not read gives no table: 0x46feac found the
    // resource, so the CST chunk is never tried (0x470326).
    let mut broken = (-1i16).to_le_bytes().to_vec();
    broken.extend(2u16.to_le_bytes());
    broken.extend(b"5, community\0");
    assert!(StringTable::parse_chunk(&broken, 0x10).is_err());
    let iff = string_iff(&[(b"STR#", &broken), (b"\0CST", cst)]);
    assert!(load_native_string_table(&iff, 1).is_none());
    // Neither table: none.
    assert!(load_native_string_table(&string_iff(&[]), 1).is_none());
}
