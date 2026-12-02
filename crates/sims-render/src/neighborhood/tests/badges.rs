//! Filter badges, vacation badges and family occupancy.

use super::*;

#[test]
fn filter_badge_animation_offsets_and_vacation_surface_match_native() {
    assert_eq!(
        (0..6).map(filter_badge_cell).collect::<Vec<_>>(),
        vec![0, 1, 2, 2, 1, 0]
    );
    assert_eq!(
        NeighborhoodKind::Downtown.filter_badge_offset(23),
        [-24, -10]
    );
    assert_eq!(
        NeighborhoodKind::Downtown.filter_badge_offset(24),
        [-24, -70]
    );
    assert_eq!(
        NeighborhoodKind::Vacation.filter_badge_offset(40),
        [-24, -10]
    );
    assert_eq!(
        NeighborhoodKind::Vacation.filter_badge_offset(42),
        [-24, -10]
    );
    assert_eq!(
        NeighborhoodKind::Vacation.filter_badge_offset(43),
        [-24, -70]
    );
    assert_eq!(
        NeighborhoodKind::StudioTown.filter_badge_offset(83),
        [-24, -10]
    );
    assert_eq!(
        NeighborhoodKind::StudioTown.filter_badge_offset(84),
        [-24, -70]
    );

    assert!(NeighborhoodKind::Unleashed.supports_filter(CommunityFilter::Park));
    assert!(!NeighborhoodKind::Unleashed.supports_filter(CommunityFilter::Spa));
    assert!(NeighborhoodKind::StudioTown.supports_filter(CommunityFilter::Music));
    assert!(!NeighborhoodKind::StudioTown.supports_filter(CommunityFilter::Magic));
    assert!(NeighborhoodKind::MagicTown.supports_filter(CommunityFilter::Rides));
}

#[test]
fn vacation_badge_surface_centers_on_roofs_off_and_fami_v8_occupancy_matches() {
    // roofs_off = 20×10, roofs_on = 30×10, dx_extra = 4 => combined 34×10.
    // Badge (4×2) centers on roofs_off (20×10): bx = (20-4)/2 = 8, by = (10-2)/2 = 4.
    let off = Surface565::filled(20, 10, pack_565([10, 20, 30]));
    let on = Surface565::filled(30, 10, pack_565([40, 80, 120]));
    let badge_c = pack_565([240, 16, 16]);
    let badge = Surface565::filled(4, 2, badge_c);
    let metrics = ThmbMetrics {
        anchor_x: 0,
        anchor_y: 0,
        anchor_y_extra: 0,
        dx_extra: 4,
        dy_extra: 0,
    };
    let badged = compose_vacation_badged_surface(&off, &on, metrics, &badge);
    assert_eq!((badged.width, badged.height), (34, 10));
    assert_eq!(badged.get(8, 4), Some(badge_c));
    assert_eq!(badged.get(11, 5), Some(badge_c));
    assert_ne!(badged.get(7, 4), Some(badge_c));

    // Occupancy: native GetFamilyByLot (0x425d95) adds default family 0 when
    // absent (0x424c65..0x424cb5), sorts descending by (number, id) (0x425209),
    // looks up family ID 0 for lot 0, and picks the first matching family.
    let mut occ = FamilyOccupancy::default();
    occ.record_family_houses(1, 10, 5, 0);
    occ.record_family_houses(9, 10, 5, 41); // same number, higher ID wins over 1
    occ.record_family_houses(4, 20, 40, 0); // higher number
    occ.finalize_native();
    // Default family 0 was synthesized even though no FAMI #0 was recorded.
    assert_eq!(
        resolve_lot_status(0, NeighborhoodKind::Unleashed, LotZoning::Residential, &occ),
        LotStatus::Occupied {
            family_id: 0,
            vacation_lot: None,
        }
    );
    assert_eq!(
        resolve_lot_status(40, NeighborhoodKind::Vacation, LotZoning::Community, &occ),
        LotStatus::Community {
            occupied_by_family: Some(4)
        }
    );
    assert_eq!(
        resolve_lot_status(41, NeighborhoodKind::Vacation, LotZoning::Community, &occ),
        LotStatus::Community {
            occupied_by_family: Some(9)
        }
    );
    assert_eq!(
        resolve_lot_status(5, NeighborhoodKind::Unleashed, LotZoning::Residential, &occ),
        LotStatus::Occupied {
            family_id: 9,
            vacation_lot: Some(41),
        }
    );

    // On Unleashed, a residential lot 41 that is ONLY a family's secondary
    // house must NOT trigger the vacation badge (0x54eb49..0x54eb64).
    let mut sec_only_lot = make_lot(41, [10, 10], on.clone());
    sec_only_lot.vacation_badged = Some(badged.clone());
    sec_only_lot.status = resolve_lot_status(
        41,
        NeighborhoodKind::Unleashed,
        LotZoning::Residential,
        &occ,
    );
    sec_only_lot.has_primary_vacation_stay = occ.has_primary_vacation_stay(41);
    sec_only_lot.has_vacation_occupancy = occ.has_vacation_occupancy(41);
    assert!(!sec_only_lot.has_primary_vacation_stay);
    assert!(sec_only_lot.has_vacation_occupancy);
    let unleashed_sec_map = make_test_map(NeighborhoodKind::Unleashed, vec![sec_only_lot]);
    assert!(!unleashed_sec_map.has_vacation_badge(&unleashed_sec_map.lots[0]));

    // Custom 600×400 backdrop centers at (100, 100) in an 800×600 viewport
    // (0x568fa7..0x568fe6), numbered wave slots skip missing slot 1
    // (0x56bb7a..0x56bb8d), and Vacation port without trees is not drawn (0x56bac8).
    let mut custom_vac = make_test_map(
        NeighborhoodKind::Vacation,
        vec![make_lot(
            40,
            [0, 0],
            Surface565::filled(4, 4, pack_565([10, 200, 10])),
        )],
    );
    let bg_c = pack_565([20, 40, 80]);
    let wave2_c = pack_565([200, 200, 20]);
    let port_c = pack_565([240, 40, 240]);
    custom_vac.backdrop = Surface565::filled(600, 400, bg_c);
    custom_vac.lots[0].backdrop_size = [600, 400];
    custom_vac.large_frame = Some(Surface565::filled(800, 600, pack_565([240, 0, 0])));
    custom_vac.waves = vec![
        Some(Surface565::filled(600, 400, COLOR_KEY_565)),
        None,
        Some(Surface565::filled(600, 400, wave2_c)),
    ];
    custom_vac.opaque_overlays = true;
    custom_vac.vacation_port = Some(Surface565::filled(600, 400, port_c));
    custom_vac.vacation_trees = None;
    assert_eq!(custom_vac.map_origin_for([800, 600]), [100, 100]);
    assert_eq!(
        custom_vac.lots[0].screen_rect([800, 600]),
        [100, 100, 104, 104]
    );
    assert_eq!(
        custom_vac.lot_screen_rect(&custom_vac.lots[0], [800, 600]),
        [100, 100, 104, 104]
    );
    assert_eq!(custom_vac.hit_test([800, 600], [100, 100]), Some(40));
    assert_eq!(custom_vac.hit_test([800, 600], [0, 0]), None);
    let vac_frame1 = custom_vac.render(&RenderOptions {
        viewport: [800, 600],
        water_frame: Some(1),
        show_vacation_overlays: true,
        ..RenderOptions::default()
    });
    // Outer frame requires viewport width > 800 (0x569025), so (0, 0) stays black.
    assert_eq!(unpack_rgb(vac_frame1.color[0]), [0, 0, 0]);
    // Frame 1 is None (not shifted to frame 2) and port alone is suppressed,
    // so (110, 110) stays backdrop color rather than wave2_c or port_c.
    assert_eq!(
        unpack_rgb(vac_frame1.color[110 * 800 + 110]),
        widen_565(bg_c)
    );
    // Local JPEG overlays keep color-keying disabled (0x4b8285), so solid
    // magenta (0xf81f) in frame 0 draws opaquely rather than transparent.
    let vac_frame0 = custom_vac.render(&RenderOptions {
        viewport: [800, 600],
        water_frame: Some(0),
        show_vacation_overlays: true,
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(vac_frame0.color[110 * 800 + 110]),
        widen_565(COLOR_KEY_565)
    );
    let vac_frame2 = custom_vac.render(&RenderOptions {
        viewport: [800, 600],
        water_frame: Some(2),
        show_vacation_overlays: true,
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(vac_frame2.color[110 * 800 + 110]),
        widen_565(wave2_c)
    );

    // Filter badges use a null/full-viewport clip (0x56bec5) so edge-lot
    // badges extend into the 1024×768 outer frame; Classic waves clip to
    // the centered backdrop rectangle (0x55f95f..0x55f98a).
    let mut badge_vac = make_test_map(
        NeighborhoodKind::Vacation,
        vec![{
            let mut l = make_lot(
                40,
                [10, 10],
                Surface565::filled(4, 4, pack_565([0, 200, 0])),
            );
            l.filter_mask = CommunityFilter::Lodging.bit();
            l
        }],
    );
    let badge_px = pack_565([250, 220, 0]);
    badge_vac.filter_badges.insert(
        CommunityFilter::Lodging,
        Surface565::filled(12, 8, badge_px), // 3 cells of 4×8
    );
    // Lot 40 at anchor (10, 10) with Vacation offset (-24, -10) -> map (-14, 0),
    // screen (112 - 14, 84) = (98, 84), outside the 800×600 lot clip x >= 112.
    let badge_1024 = badge_vac.render(&RenderOptions {
        viewport: [1024, 768],
        active_filter: Some(CommunityFilter::Lodging),
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(badge_1024.color[84 * 1024 + 98]),
        widen_565(badge_px)
    );

    let mut classic_small = make_test_map(NeighborhoodKind::Classic, Vec::new());
    let frame_c = pack_565([40, 40, 40]);
    let left_c = pack_565([20, 200, 20]);
    let right_c = pack_565([200, 20, 200]);
    classic_small.backdrop = Surface565::filled(600, 400, bg_c);
    classic_small.large_frame = Some(Surface565::filled(1024, 768, frame_c));
    // Classic stretches the full wave into the centered 600×400 backdrop
    // (0x55f95f..0x55f98a -> 0x605091), so a 2-pixel-wide [left_c, right_c]
    // wave maps to x=212..512 (left_c) and x=512..812 (right_c), leaving
    // x=850 as outer frame.
    classic_small.waves = vec![Some(Surface565 {
        width: 2,
        height: 1,
        pixels: vec![left_c, right_c],
    })];
    classic_small.opaque_overlays = true;
    // Classic wraps at 4 (`0x55f8fe..0x55f92f`): step 0 skips the wave blit
    // (backdrop only), while steps 1..=3 draw wave slots 0..=2.
    let classic_step0 = classic_small.render(&RenderOptions {
        viewport: [1024, 768],
        water_frame: Some(0),
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(classic_step0.color[200 * 1024 + 300]),
        widen_565(bg_c)
    );
    let classic_1024 = classic_small.render(&RenderOptions {
        viewport: [1024, 768],
        water_frame: Some(1),
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(classic_1024.color[200 * 1024 + 850]),
        widen_565(frame_c)
    );
    assert_eq!(
        unpack_rgb(classic_1024.color[200 * 1024 + 300]),
        widen_565(left_c)
    );
    assert_eq!(
        unpack_rgb(classic_1024.color[200 * 1024 + 700]),
        widen_565(right_c)
    );

    // When Classic's backdrop exceeds the viewport (900px backdrop, 800px
    // wave, 800px viewport), `cRZGraphic::Blt` (`0x5def65..0x5def81`)
    // subtracts the 100px right overhang from `src.right`, cropping the
    // wave to columns `0..700` before stretching to `0..800`.
    let mut classic_wide = make_test_map(NeighborhoodKind::Classic, Vec::new());
    let green_c = pack_565([20, 220, 20]);
    let red_c = pack_565([240, 20, 20]);
    classic_wide.backdrop = Surface565::filled(900, 600, bg_c);
    let mut striped_wave = Surface565::filled(800, 600, green_c);
    for y in 0..600 {
        for x in 700..800 {
            striped_wave.pixels[y * 800 + x] = red_c;
        }
    }
    classic_wide.waves = vec![Some(striped_wave)];
    classic_wide.opaque_overlays = true;
    let classic_800 = classic_wide.render(&RenderOptions {
        viewport: [800, 600],
        water_frame: Some(1),
        ..RenderOptions::default()
    });
    assert!(
        classic_800
            .color
            .iter()
            .all(|&c| c == widen_565_packed(green_c)),
        "rightmost 100 wave columns must be cropped out by 0x5def65"
    );

    // Downtown and Vacation overlays pass a null clip and use their own
    // dimensions (0x54cb3e, 0x56baf4, 0x56bb29, 0x56bb92), so an 800×600
    // wave over a 600×400 backdrop at origin (212, 184) draws at (850, 200).
    // Their playback cycles `0,1,2,3,4,4,3,2,1,0` (`0x54caf5`, `0x56baa5`),
    // so `water_frame: Some(5)` draws slot 4 and never slot 5.
    let mut dt_small = make_test_map(NeighborhoodKind::Downtown, Vec::new());
    let slot4_c = pack_565([10, 180, 240]);
    let slot5_c = pack_565([240, 10, 10]);
    dt_small.backdrop = Surface565::filled(600, 400, bg_c);
    dt_small.large_frame = Some(Surface565::filled(1024, 768, frame_c));
    dt_small.waves = vec![
        Some(Surface565::filled(800, 600, wave2_c)),
        None,
        None,
        None,
        Some(Surface565::filled(800, 600, slot4_c)),
        Some(Surface565::filled(800, 600, slot5_c)),
    ];
    dt_small.opaque_overlays = true;
    let dt_1024 = dt_small.render(&RenderOptions {
        viewport: [1024, 768],
        water_frame: Some(0),
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(dt_1024.color[200 * 1024 + 850]),
        widen_565(wave2_c)
    );
    let dt_step5 = dt_small.render(&RenderOptions {
        viewport: [1024, 768],
        water_frame: Some(5),
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(dt_step5.color[200 * 1024 + 850]),
        widen_565(slot4_c)
    );
    let mut vac_cycle = make_test_map(NeighborhoodKind::Vacation, Vec::new());
    vac_cycle.waves = vec![
        Some(Surface565::filled(10, 10, wave2_c)),
        None,
        None,
        None,
        Some(Surface565::filled(10, 10, slot4_c)),
        Some(Surface565::filled(10, 10, slot5_c)),
    ];
    vac_cycle.opaque_overlays = true;
    let vac_step5 = vac_cycle.render(&RenderOptions {
        water_frame: Some(5),
        ..RenderOptions::default()
    });
    assert_eq!(unpack_rgb(vac_step5.color[0]), widen_565(slot4_c));

    // Unleashed skips widget updates when a custom wave slot is absent
    // (`0x557e87..0x557e90`), keeping the previous wave visible on slot 1.
    let mut ul_sparse = make_test_map(NeighborhoodKind::Unleashed, Vec::new());
    ul_sparse.waves = vec![
        Some(Surface565::filled(10, 10, wave2_c)),
        None,
        Some(Surface565::filled(10, 10, slot4_c)),
        None,
        None,
        None,
    ];
    ul_sparse.opaque_overlays = true;
    let ul_step1 = ul_sparse.render(&RenderOptions {
        water_frame: Some(1),
        ..RenderOptions::default()
    });
    assert_eq!(unpack_rgb(ul_step1.color[0]), widen_565(wave2_c));

    // 4-component CMYK baseline JPEG decodes through the same YCbCr->RGB
    // path as shipped `gimex.dll` + `ijl10.dll` (`JPGColor = IJL_YCBCR`,
    // channel 4 ignored): (255, 0, 0, 255) -> RGB565 `0x4fe3`.
    let cmyk_1x1_jpeg: &[u8] = &[
        0xff, 0xd8, // SOI
        0xff, 0xee, 0x00, 0x0e, b'A', b'd', b'o', b'b', b'e', 0x00, 0x64, 0x00, 0x00, 0x00, 0x00,
        0x00, // Adobe APP14 transform=0 (CMYK)
        0xff, 0xdb, 0x00, 0x43, 0x00, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        // SOF0: 8-bit, 1×1, 4 components (ids 1..=4, 1×1, qt=0)
        0xff, 0xc0, 0x00, 0x14, 0x08, 0x00, 0x01, 0x00, 0x01, 0x04, 0x01, 0x11, 0x00, 0x02, 0x11,
        0x00, 0x03, 0x11, 0x00, 0x04, 0x11, 0x00,
        // DHT DC 0: 1 symbol length 1 (0 -> size 10)
        0xff, 0xc4, 0x00, 0x14, 0x00, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0a,
        // DHT AC 0: 1 symbol length 1 (0 -> EOB)
        0xff, 0xc4, 0x00, 0x14, 0x10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00,
        // SOS: 4 components (all dc=0, ac=0)
        0xff, 0xda, 0x00, 0x0e, 0x04, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x3f,
        0x00, // 4 blocks: (+1016 => 255), (-1024 => 0), (-1024 => 0), (+1016 => 255)
        0x7f, 0x80, 0x00, 0x00, 0x07, 0xf8, 0xff, 0xd9,
    ];
    let cmyk_decoded = decode_jpeg_to_surface565(cmyk_1x1_jpeg).expect("decode 4-comp CMYK");
    assert_eq!((cmyk_decoded.width, cmyk_decoded.height), (1, 1));
    assert_eq!(cmyk_decoded.pixels[0], 0x4fe3);

    // Header-only JPEG with zero SOS image scans must be rejected so the
    // loader falls back to bundled artwork rather than drawing gray.
    let zero_scan_jpeg: &[u8] = &[
        0xff, 0xd8, // SOI
        0xff, 0xdb, 0x00, 0x43, 0x00, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // SOF0: 8×8, 1 comp, NO SOS!
        0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00, 0xff,
        0xd9, // EOI
    ];
    assert!(decode_jpeg_to_surface565(zero_scan_jpeg).is_none());

    // On a 900px-wide backdrop, lot clip remains 800×600 from origin (0x56928b).
    let mut wide_map = make_test_map(
        NeighborhoodKind::Vacation,
        vec![make_lot(
            40,
            [850, 10],
            Surface565::filled(10, 10, pack_565([250, 250, 0])),
        )],
    );
    wide_map.backdrop = Surface565::filled(900, 600, bg_c);
    let wide_canvas = wide_map.render(&RenderOptions {
        viewport: [900, 600],
        ..RenderOptions::default()
    });
    assert_eq!(
        unpack_rgb(wide_canvas.color[15 * 900 + 855]),
        widen_565(bg_c)
    );

    // Version-0 FAMI retains default number = -1 (0x410083, 0x4104f9), so a
    // version-1 family #9 with number 0 beats version-0 family #10 on lot 5.
    let mut v0_fami = Vec::new();
    v0_fami.extend_from_slice(&0u32.to_le_bytes());
    v0_fami.extend_from_slice(&0i32.to_le_bytes()); // version 0
    v0_fami.extend_from_slice(b"IMAF");
    v0_fami.extend_from_slice(&5i32.to_le_bytes()); // house 5
    v0_fami.extend_from_slice(&[0u8, 0u8]); // empty NUL name + pad
    v0_fami.extend_from_slice(&0i32.to_le_bytes()); // 0 members
    let mut v1_fami = Vec::new();
    v1_fami.extend_from_slice(&0u32.to_le_bytes());
    v1_fami.extend_from_slice(&1i32.to_le_bytes()); // version 1
    v1_fami.extend_from_slice(b"IMAF");
    v1_fami.extend_from_slice(&5i32.to_le_bytes()); // house 5
    v1_fami.extend_from_slice(&[0u8, 0u8]); // empty NUL name + pad
    v1_fami.extend_from_slice(&0i32.to_le_bytes()); // number = 0
    v1_fami.extend_from_slice(&0i32.to_le_bytes()); // 0 members
    let mut legacy_occ = FamilyOccupancy::default();
    legacy_occ.record_fami_chunk(10, &v0_fami, 0x0010);
    legacy_occ.record_fami_chunk(9, &v1_fami, 0x0010);
    legacy_occ.finalize_native();
    assert_eq!(
        resolve_lot_status(
            5,
            NeighborhoodKind::Unleashed,
            LotZoning::Residential,
            &legacy_occ
        ),
        LotStatus::Occupied {
            family_id: 9,
            vacation_lot: None,
        }
    );

    // Verify vacation badge draws unhighlighted (0x54ec5a) while picking
    // tests the regular thumbnail (0x5e40b4), and works on Magic Town homes (0x54eb49).
    let mut cutaway = Surface565::filled(34, 10, COLOR_KEY_565);
    cutaway.pixels[0] = pack_565([20, 40, 60]); // only (0,0) opaque in cutaway
    let mut lot = make_lot(90, [10, 10], on.clone());
    lot.roofs_off = Some(cutaway);
    lot.vacation_badged = Some(badged.clone());
    lot.zoning = LotZoning::Community;
    lot.status = LotStatus::Community {
        occupied_by_family: None,
    };
    // Even under Community zoning, primary vacation stay triggers the badge (0x54f20e).
    lot.has_primary_vacation_stay = true;
    let magic_map = make_test_map(NeighborhoodKind::MagicTown, vec![lot]);
    let hover_opts = RenderOptions {
        hovered_lot: Some(90),
        hover_roofs_off: true,
        highlight_hovered: true,
        show_vacation_badges: true,
        ..RenderOptions::default()
    };
    let canvas = magic_map.render(&hover_opts);
    // Badge pixel at (10+8, 10+4) renders at its exact unhighlighted color.
    assert_eq!(unpack_rgb(canvas.color[14 * 800 + 18]), widen_565(badge_c));
    // Picking tests the regular cutaway thumbnail: (10+0, 10+0) hits,
    // while (10+8, 10+4) (transparent in cutaway) misses on BOTH hit_test & Canvas::id_at.
    assert_eq!(
        magic_map.hit_test_with_options(&hover_opts, [10, 10]),
        Some(90)
    );
    assert_eq!(canvas.id_at(10, 10), Some(90));
    assert_eq!(magic_map.hit_test_with_options(&hover_opts, [18, 14]), None);
    assert_eq!(canvas.id_at(18, 14), None);

    // Multiple FAMI records sharing lot 5 (secondary 41 followed by 0),
    // negative nonzero secondary (-1), lot 0, and FAMI version 10 (no upper
    // version check at 0x410602) all preserve vacation stay eligibility (0x54f20e),
    // while non-default FAMI variants (flags >> 8 != 0) are ignored (0x41bad8).
    let make_fami_chunk = |version: i32, family_id: i32, house: i32, secondary: i32| {
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // LE marker
        b.extend_from_slice(&version.to_le_bytes());
        b.extend_from_slice(b"IMAF");
        b.extend_from_slice(&house.to_le_bytes());
        b.extend_from_slice(&1i32.to_le_bytes()); // number
        b.extend_from_slice(&0i32.to_le_bytes()); // budget
        b.extend_from_slice(&0i32.to_le_bytes()); // arch
        b.extend_from_slice(&0i32.to_le_bytes()); // friends
        b.extend_from_slice(&0u32.to_le_bytes()); // flags
        if family_id != 0 {
            b.extend_from_slice(&0i32.to_le_bytes()); // 0 members
        }
        if version >= 8 {
            b.extend_from_slice(&secondary.to_le_bytes());
        }
        if version >= 9 {
            // Six trailing magic-history shorts consumed at 0x41063d.
            b.extend_from_slice(&[0u8; 12]);
        }
        b
    };
    let fami_iff = NativeIff::parse(
        sims_formats::iff::write(&[
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 5,
                flags: 0x0110, // variant 1: must be ignored (0x41bad8)
                label: String::new(),
                data: make_fami_chunk(9, 5, 5, 45),
            },
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 1,
                flags: 0x0010,
                label: String::new(),
                data: make_fami_chunk(8, 1, 5, 41),
            },
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 2,
                flags: 0x0010,
                label: String::new(),
                data: make_fami_chunk(8, 2, 5, 0),
            },
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 3,
                flags: 0x0010,
                label: String::new(),
                data: make_fami_chunk(9, 3, 6, -1),
            },
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 4,
                flags: 0x0010,
                label: String::new(),
                data: make_fami_chunk(9, 4, 0, 41),
            },
            sims_formats::iff::ChunkData {
                tag: *b"FAMI",
                id: 6,
                flags: 0x0010,
                label: String::new(),
                data: make_fami_chunk(10, 6, 7, 42),
            },
        ])
        .expect("write FAMI test IFF"),
    )
    .expect("FAMI test IFF opens");
    let mut multi_occ = FamilyOccupancy::default();
    for (id, data, flags) in fami_iff.all_variant_zero_sorted(b"FAMI") {
        multi_occ.record_fami_chunk(i32::from(id), data, flags);
    }
    assert!(multi_occ.has_primary_vacation_stay(5));
    assert!(multi_occ.has_primary_vacation_stay(6));
    assert!(multi_occ.has_primary_vacation_stay(0));
    assert!(multi_occ.has_primary_vacation_stay(7));
    assert!(multi_occ.has_vacation_occupancy(41));
    assert!(multi_occ.has_vacation_occupancy(42));
    // Variant-1 FAMI #5 referencing lot 45 was ignored.
    assert!(!multi_occ.has_vacation_occupancy(45));

    // Verify pure-Rust JPEG decoder handles a valid baseline 1×1 white JPEG.
    // Minimal standard baseline JFIF 1×1 grayscale JPEG (DC = +127 => white 255).
    let white_1x1_jpeg: &[u8] = &[
        0xff, 0xd8, // SOI
        0xff, 0xdb, 0x00, 0x43, 0x00, // DQT table 0 (all 1s)
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, // SOF0: 8-bit, 1×1, 1 component (id=1, 1×1, qt=0)
        0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x01, 0x00, 0x01, 0x01, 0x01, 0x11, 0x00,
        // DHT DC table 0: 1 symbol of length 1 (code 0 -> size 10)
        0xff, 0xc4, 0x00, 0x14, 0x00, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0a,
        // DHT AC table 0: 1 symbol of length 1 (code 0 -> EOB 0x00)
        0xff, 0xc4, 0x00, 0x14, 0x10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00,
        // SOS: 1 comp (id=1, dc=0, ac=0), ss=0, se=63, ah/al=0
        0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3f, 0x00,
        // Entropy bits: DC code '0' + 10 bits '1111111000' (+1016 => 1016/8 + 128 = 255)
        // + AC EOB '0' + 4 pad bits '1111' => 0111_1111 1000_0111 = 0x7f, 0x87
        0x7f, 0x87, // EOI
        0xff, 0xd9,
    ];
    let decoded = decode_jpeg_to_surface565(white_1x1_jpeg).expect("decode 1×1 JPEG");
    assert_eq!((decoded.width, decoded.height), (1, 1));
    assert_eq!(decoded.pixels[0], pack_565([255, 255, 255]));

    // Real 16×16 3-component YCbCr 4:2:0 solid-red baseline JPEG (with DRI=1).
    let red_16x16_jpeg: &[u8] = &[
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x48, 0x00, 0x48, 0x00, 0x00, 0xff, 0xe1, 0x00, 0x4c, 0x45, 0x78, 0x69, 0x66, 0x00, 0x00,
        0x4d, 0x4d, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x08, 0x00, 0x01, 0x87, 0x69, 0x00, 0x04, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x1a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xa0, 0x01,
        0x00, 0x03, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xa0, 0x02, 0x00, 0x04, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x10, 0xa0, 0x03, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0xff, 0xed, 0x00, 0x38, 0x50, 0x68, 0x6f,
        0x74, 0x6f, 0x73, 0x68, 0x6f, 0x70, 0x20, 0x33, 0x2e, 0x30, 0x00, 0x38, 0x42, 0x49, 0x4d,
        0x04, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x38, 0x42, 0x49, 0x4d, 0x04, 0x25, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x10, 0xd4, 0x1d, 0x8c, 0xd9, 0x8f, 0x00, 0xb2, 0x04, 0xe9, 0x80,
        0x09, 0x98, 0xec, 0xf8, 0x42, 0x7e, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x10,
        0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xff, 0xc4, 0x00, 0x1f, 0x00,
        0x00, 0x01, 0x05, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0xff, 0xc4,
        0x00, 0xb5, 0x10, 0x00, 0x02, 0x01, 0x03, 0x03, 0x02, 0x04, 0x03, 0x05, 0x05, 0x04, 0x04,
        0x00, 0x00, 0x01, 0x7d, 0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41,
        0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42,
        0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17,
        0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
        0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
        0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77,
        0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95,
        0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2,
        0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8,
        0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4,
        0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9,
        0xfa, 0xff, 0xc4, 0x00, 0x1f, 0x01, 0x00, 0x03, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
        0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
        0x08, 0x09, 0x0a, 0x0b, 0xff, 0xc4, 0x00, 0xb5, 0x11, 0x00, 0x02, 0x01, 0x02, 0x04, 0x04,
        0x03, 0x04, 0x07, 0x05, 0x04, 0x04, 0x00, 0x01, 0x02, 0x77, 0x00, 0x01, 0x02, 0x03, 0x11,
        0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81,
        0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72,
        0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28,
        0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
        0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
        0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86,
        0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3,
        0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9,
        0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6,
        0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3,
        0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x02, 0x02, 0x02,
        0x02, 0x02, 0x02, 0x03, 0x02, 0x02, 0x03, 0x05, 0x03, 0x03, 0x03, 0x05, 0x06, 0x05, 0x05,
        0x05, 0x05, 0x06, 0x08, 0x06, 0x06, 0x06, 0x06, 0x06, 0x08, 0x0a, 0x08, 0x08, 0x08, 0x08,
        0x08, 0x08, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0a, 0x0c, 0x0c, 0x0c, 0x0c, 0x0c,
        0x0c, 0x0e, 0x0e, 0x0e, 0x0e, 0x0e, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f, 0x0f,
        0x0f, 0xff, 0xdb, 0x00, 0x43, 0x01, 0x02, 0x02, 0x02, 0x04, 0x04, 0x04, 0x07, 0x04, 0x04,
        0x07, 0x10, 0x0b, 0x09, 0x0b, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10,
        0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10,
        0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10,
        0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0xff, 0xdd, 0x00, 0x04, 0x00,
        0x01, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00,
        0xf8, 0xbe, 0x8a, 0x28, 0xaf, 0xe5, 0x33, 0xfd, 0xfc, 0x3f, 0xff, 0xd9,
    ];
    let red_decoded = decode_jpeg_to_surface565(red_16x16_jpeg).expect("decode 16×16 red JPEG");
    assert_eq!((red_decoded.width, red_decoded.height), (16, 16));
    // Gimex's in-place BGR->BGRA expansion (`0x6001860b..0x600186aa`)
    // overwrites G & R with B at column 1 and R with B at column 2, so a
    // solid-red JPEG decodes columns 1 and 2 to black while columns 0 and
    // 3..16 stay red.
    for y in 0..16 {
        for x in 0..16 {
            let [r, g, b] = widen_565(red_decoded.pixels[y * 16 + x]);
            if x == 1 || x == 2 {
                assert!(
                    r <= 8 && g <= 8 && b <= 8,
                    "expected Gimex column-{x} overwrite to black, got [{r}, {g}, {b}]"
                );
            } else {
                assert!(
                    r >= 240 && g <= 8 && b <= 8,
                    "expected solid red at ({x}, {y}), got [{r}, {g}, {b}]"
                );
            }
        }
    }

    // Direct-RGB 3-component JPEG (component IDs 'R','G','B' + Adobe APP14
    // transform=0) still runs through `ijl10.dll`'s default YCbCr->RGB
    // conversion (`JPGColor = IJL_YCBCR`), so (255, 0, 0) decodes to 0x4fe3.
    let direct_rgb_1x1_jpeg: &[u8] = &[
        0xff, 0xd8, // SOI
        0xff, 0xee, 0x00, 0x0e, b'A', b'd', b'o', b'b', b'e', 0x00, 0x64, 0x00, 0x00, 0x00, 0x00,
        0x00, // Adobe APP14 transform=0 (RGB)
        0xff, 0xdb, 0x00, 0x43, 0x00, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        // SOF0: 8-bit, 1×1, 3 components ('R', 'G', 'B')
        0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x01, 0x00, 0x01, 0x03, b'R', 0x11, 0x00, b'G', 0x11,
        0x00, b'B', 0x11, 0x00, // DHT DC 0: 0 -> size 10; DHT AC 0: 0 -> EOB
        0xff, 0xc4, 0x00, 0x14, 0x00, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0xff,
        0xc4, 0x00, 0x14, 0x10, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x00,
        // SOS: 3 components ('R', 'G', 'B')
        0xff, 0xda, 0x00, 0x0c, 0x03, b'R', 0x00, b'G', 0x00, b'B', 0x00, 0x00, 0x3f, 0x00,
        // 3 blocks: (+1016 => 255), (-1024 => 0), (-1024 => 0) = 36 bits + 4 pad bits
        0x7f, 0x80, 0x00, 0x00, 0x0f, 0xff, 0xd9,
    ];
    let direct_rgb_decoded =
        decode_jpeg_to_surface565(direct_rgb_1x1_jpeg).expect("decode direct-RGB JPEG");
    assert_eq!(direct_rgb_decoded.pixels[0], 0x4fe3);
}
