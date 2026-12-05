use sims_antics::art::{DGRP_DIRECTIONS, DGRP_ZOOMS, FurnitureShape, generate_furniture_sprites};
use sims_antics::audio::{
    MAX_SAMPLE_RATE, SAMPLE_RATE, SoundPreset, SynthSpec, encode_pcm16_wav, synthesize_preset,
    synthesize_wav,
};
use sims_antics::compile::{compile_antics, compile_object_from_sources, package_far};
use sims_antics::encode::{
    encode_bcon, encode_bhav, encode_dgrp, encode_fwav, encode_iff_with_rsmp, encode_legacy_spr,
    encode_objd, encode_objf, encode_palt, encode_slot, encode_spr2, encode_string_table,
    encode_ttab,
};
use sims_antics::ir::{
    BconChunk, BhavChunk, DgrpChunk, DgrpSprite, DgrpView, FwavChunk, IFF_CONVERTED_FLAG,
    LegacySprChunk, LegacySprFrame, ObjdChunk, ObjdSpec, ObjfChunk, PaltChunk, SlotChunk,
    Spr2Chunk, Spr2Frame, Spr2Pixel, StringEntry, StringFormat, StringTableChunk, TtabChunk,
};
use sims_antics::lift::{format_bhav_antics, lift_bhav, lift_dgrp, lift_legacy_spr, lift_ttab};
use sims_antics::manifest::{ObjectManifest, SpriteSpec, parse_toml};
use sims_formats::behavior::{
    Behavior, Instruction, Interaction, InteractionTable, MotiveAdvertisement, ObjectDefinition,
};
use sims_formats::execution::{ObjectFunction, ObjectFunctions, Slot, Slots, constants};
use sims_formats::far;
use sims_formats::iff::{ChunkData, Iff};
use sims_formats::sprite::{
    DrawGroup, DrawSprite, DrawView, LOADED_SPRITE_TYPE, LegacySpriteSet, Palette, SpriteSet,
    render,
};
use sims_formats::strings::{Format, StringTable};

#[test]
fn bhav_formats_8000_through_8002_encode_and_8003_is_rejected() {
    let ins = Instruction {
        opcode: 2,
        on_true: 0xFE,
        on_false: 0xFF,
        operands: [1, 0, 2, 0, 0, 2, 7, 7],
    };
    for format in [0x8000u16, 0x8001, 0x8002] {
        let mut chunk = BhavChunk::new(4096, "Test", vec![ins.clone()]);
        chunk.format = format;
        chunk.kind = 1;
        chunk.args = 2;
        chunk.locals = 3;
        chunk.revision = 0x1234_5678;
        let bytes = encode_bhav(&chunk).unwrap();
        assert_eq!(bytes.len(), 24);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), format);
        let parsed = Behavior::parse(&bytes).unwrap();
        assert_eq!(parsed.format, format);
        assert_eq!(parsed.kind, 1);
        assert_eq!(parsed.args, 2);
        assert_eq!(parsed.locals, 3);
        assert_eq!(parsed.revision, 0x1234_5678);
        assert_eq!(parsed.instructions.len(), 1);
        assert_eq!(parsed.instructions[0].opcode, 2);
    }

    let mut unsupported = BhavChunk::new(4096, "Unsupported", vec![ins]);
    unsupported.format = 0x8003;
    assert!(encode_bhav(&unsupported).is_err());
    assert!(compile_antics(r#"tree 4096 "BadFmt" (format: 0x8003) { return true; }"#).is_err());
}

#[test]
fn string_table_all_formats_roundtrip() {
    let cases = [
        (StringFormat::Pascal, Format::Pascal),
        (StringFormat::Terminated, Format::Terminated),
        (StringFormat::Commented, Format::Commented),
        (StringFormat::Localized, Format::Localized),
        (StringFormat::MacResource, Format::MacResource),
    ];
    for (fmt, expected_fmt) in cases {
        let chunk = StringTableChunk::new(
            *b"STR#",
            300,
            "Sample",
            fmt,
            vec![
                StringEntry::with_comment("Alpha", "first note"),
                StringEntry::with_comment("Beta", "second note"),
            ],
        );
        let bytes = encode_string_table(&chunk).unwrap();
        let parsed = StringTable::parse(&bytes).unwrap();
        assert_eq!(parsed.format, expected_fmt);
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.entries[0].text, "Alpha");
        assert_eq!(parsed.entries[1].text, "Beta");
        if matches!(fmt, StringFormat::Commented | StringFormat::Localized) {
            assert_eq!(parsed.entries[0].comment, "first note");
            assert_eq!(parsed.entries[1].comment, "second note");
        }
    }
}

#[test]
fn ttab_uncompressed_and_compressed_roundtrip_across_versions() {
    let interaction = Interaction {
        action: 4096,
        test: 4097,
        string_index: 0,
        flags: 0x0000_0005,
        autonomy: 50,
        attenuation_code: 1,
        attenuation: 0.025,
        joining_index: -1,
        motives: vec![
            MotiveAdvertisement {
                minimum: -100,
                delta: 45,
                personality: 0,
            },
            MotiveAdvertisement {
                minimum: -20,
                delta: -10,
                personality: 2,
            },
        ],
        flags2: 0x0000_0003,
    };

    for version in 0..=10u16 {
        for compressed in [false, true] {
            if compressed && version < 9 {
                continue;
            }
            let mut chunk = TtabChunk::new(128, "Actions", vec![interaction.clone()]);
            chunk.version = version;
            chunk.compressed = compressed;
            let bytes = encode_ttab(&chunk).unwrap();
            let parsed = InteractionTable::parse(&bytes).unwrap();
            assert_eq!(parsed.version, version);
            assert_eq!(parsed.interactions.len(), 1);
            let got = &parsed.interactions[0];
            // Before version 6 each field a version lacks keeps the entry
            // constructor's default (0x475e23), and 16 motive slots hold the
            // deltas with minimum and personality 0 (0x47603d).
            assert_eq!(got.action, 4096);
            assert_eq!(got.test, if version > 0 { 4097 } else { 0 });
            assert_eq!(got.string_index, 0);
            assert_eq!(got.flags, if version > 2 { 5 } else { 0 });
            assert_eq!(got.autonomy, 50);
            assert_eq!(got.joining_index, -1);
            assert_eq!(
                got.attenuation.to_bits(),
                if version > 1 { 0.025f32 } else { 0.0 }.to_bits()
            );
            let code = match version {
                0 | 1 => 3,
                2..=5 => 0,
                _ => 1,
            };
            assert_eq!(got.attenuation_code, code);
            assert_eq!(got.motives.len(), if version > 5 { 2 } else { 16 });
            assert_eq!(got.motives[0].delta, 45);
            assert_eq!(got.motives[1].delta, -10);
            let (minimum, personality) = if version > 5 { (-100, 2) } else { (0, 0) };
            assert_eq!(got.motives[0].minimum, minimum);
            assert_eq!(got.motives[1].personality, personality);
            assert!(got.motives[2..].iter().all(|m| m.delta == 0));
            assert_eq!(got.flags2, if version > 9 { 3 } else { 0 });
            // And the encoded table lifts and encodes back byte for byte.
            let lifted = lift_ttab(128, "Actions", &bytes).unwrap();
            assert_eq!(encode_ttab(&lifted).unwrap(), bytes, "version {version}");
        }
    }
    // An entry before version 6 has 16 motive slots; from 6 the count is
    // the file's.
    let mut wide = interaction.clone();
    wide.motives = vec![interaction.motives[0].clone(); 17];
    for version in 0..=10u16 {
        let mut chunk = TtabChunk::new(128, "Actions", vec![wide.clone()]);
        chunk.version = version;
        assert_eq!(
            encode_ttab(&chunk).is_ok(),
            version > 5,
            "version {version}"
        );
    }
}

/// Builds a `TTAB` chunk from its header and little-endian words.
fn ttab_bytes(count: u16, version: u16, words: &[u16]) -> Vec<u8> {
    [count, version]
        .iter()
        .chain(words)
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

#[test]
fn ttab_compressed_with_wide_zero_fields_and_padding_bits_round_trips() {
    // Version 10, compressed: the action written as a zero 5-bit field
    // rather than one zero bit, nonzero padding bits, and a trailing byte.
    let bytes = [0x01, 0x00, 0x0a, 0x00, 0x01, 0x80, 0x00, 0x55, 0xee];
    let parsed = InteractionTable::parse(&bytes).unwrap();
    assert_eq!(parsed.interactions[0].action, 0);
    let lifted = lift_ttab(1, "T", &bytes).unwrap();
    assert_eq!(encode_ttab(&lifted).unwrap(), bytes);
}

#[test]
fn ttab_before_version_6_lifts_and_encodes_byte_for_byte() {
    let float = 0.5f32.to_bits();
    let (lo, hi) = (float as u16, (float >> 16) as u16);
    let tables: Vec<(&str, Vec<u8>)> = vec![
        // Version 0: action, count, then (motive, value) pairs, out of
        // order and repeated; a negative count reads no pairs.
        (
            "v0",
            ttab_bytes(2, 0, &[7, 3, 5, 9, 2, 0xfffe, 5, 11, 8, 0xffff]),
        ),
        // Version 1 adds the test word; trailing bytes are kept.
        ("v1", ttab_bytes(1, 1, &[7, 8, 1, 15, 0x8000, 0xabcd])),
        // Version 2: attenuation float, a dropped word, then 18 values,
        // of which 1.91 keeps 16.
        ("v2", {
            let mut w = vec![7, 8, 18, lo, hi, 0x1234];
            w.extend(1..=18);
            ttab_bytes(1, 2, &w)
        }),
        // Version 3: a negative flags word, which 1.91 sign-extends.
        (
            "v3",
            ttab_bytes(1, 3, &[7, 8, 2, 0xfff0, lo, hi, 4, 0xfffc]),
        ),
        // Version 4: a word count and no joining index; count 0.
        (
            "v4",
            ttab_bytes(1, 4, &[7, 8, 0, 9, 0, 3, 0, lo, hi, 40, 0]),
        ),
        // Version 5 as the install stores it, with a dword count: 1.91
        // reads the count's high word as the low half of the flags, and
        // every later field two bytes on, so the last value word is left
        // over as trailing bytes.
        (
            "v5",
            ttab_bytes(
                1,
                5,
                &[7, 8, 1, 0, 5, 0, 2, 0, lo, hi, 50, 0, 0xffff, 0xffff, 45],
            ),
        ),
        // Version 6 has the full layout 0x475f57 reads.
        (
            "v6",
            ttab_bytes(
                1,
                6,
                &[
                    7, 8, 1, 0, 3, 0, 2, 0, 0, 0, lo, hi, 50, 0, 0xffff, 0xffff, 0xff9c, 45, 2,
                ],
            ),
        ),
    ];
    for (name, bytes) in &tables {
        InteractionTable::parse(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let lifted = lift_ttab(1, name, bytes).unwrap();
        assert_eq!(&encode_ttab(&lifted).unwrap(), bytes, "{name}");
    }

    let v0 = lift_ttab(1, "v0", &tables[0].1).unwrap();
    assert_eq!(v0.motive_words.len(), 2);
    assert_eq!(v0.motive_words[0].words, [5, 9, 2, -2, 5, 11]);
    assert_eq!(v0.motive_words[1].count, -1);
    assert_eq!(v0.interactions[0].motives[5].delta, 11);
    assert_eq!(v0.interactions[1].string_index, 1);
    let v1 = lift_ttab(1, "v1", &tables[1].1).unwrap();
    assert_eq!(v1.trailing, 0xabcd_u16.to_le_bytes());
    let v2 = lift_ttab(1, "v2", &tables[2].1).unwrap();
    assert_eq!(v2.motive_words[0].dropped, 0x1234);
    assert_eq!(v2.motive_words[0].words.len(), 18);
    assert_eq!(v2.interactions[0].motives[15].delta, 16);
    let v3 = lift_ttab(1, "v3", &tables[3].1).unwrap();
    assert_eq!(v3.interactions[0].flags, 0xffff_fff0);
    let v5 = lift_ttab(1, "v5", &tables[5].1).unwrap();
    let entry = &v5.interactions[0];
    assert_eq!(entry.flags, 0x0005_0000);
    assert_eq!(entry.string_index, 0x0002_0000);
    assert_eq!(entry.autonomy, (50 << 16) | u32::from(hi));
    assert_eq!(entry.joining_index, 0xffff_0000_u32 as i32);
    assert_eq!(entry.motives[0].delta, -1);
    assert_eq!(v5.trailing, 45u16.to_le_bytes());

    // An edit to a motive that the kept words no longer fold into writes
    // the motives instead, and the edit reads back.
    let mut edited = v2.clone();
    edited.interactions[0].motives[3].delta = 99;
    let bytes = encode_ttab(&edited).unwrap();
    let reparsed = InteractionTable::parse(&bytes).unwrap();
    assert_eq!(reparsed.interactions[0].motives[3].delta, 99);
    assert_eq!(reparsed.interactions[0].motives[15].delta, 16);
    // The words 1.91 reads and drops are kept through the edit.
    let relifted = lift_ttab(1, "v2", &bytes).unwrap();
    assert_eq!(relifted.motive_words[0].dropped, 0x1234);
    assert_eq!(relifted.motive_words[0].words[16..], [17, 18]);
    let mut edited = v0;
    edited.interactions[0].motives[2].delta = 1;
    let bytes = encode_ttab(&edited).unwrap();
    let reparsed = InteractionTable::parse(&bytes).unwrap();
    assert_eq!(reparsed.interactions[0].motives[2].delta, 1);
    assert_eq!(reparsed.interactions[0].motives[5].delta, 11);
    // Shortening the motives keeps the values past the 16th, after zeros.
    let mut shortened = v2.clone();
    shortened.interactions[0].motives.truncate(15);
    let relifted = lift_ttab(1, "v2", &encode_ttab(&shortened).unwrap()).unwrap();
    assert_eq!(relifted.motive_words[0].words[14..], [15, 0, 17, 18]);
    // A seventeenth motive is refused rather than stored as a value 1.91
    // reads and drops.
    let mut widened = v2.clone();
    let first = widened.interactions[0].motives[0].clone();
    widened.interactions[0].motives.push(first);
    assert!(encode_ttab(&widened).is_err());
    // Kept words that disagree with their count are not reused.
    let mut malformed = v2.clone();
    malformed.interactions[0].motives[0].delta = 5;
    malformed.motive_words[0].count = 0;
    malformed.motive_words[0].words = vec![1; 32_768];
    let relifted = lift_ttab(1, "v2", &encode_ttab(&malformed).unwrap()).unwrap();
    assert_eq!(relifted.motive_words[0].count, 16);
    // Kept words are matched to interactions by place, so they are not used
    // once an interaction is removed.
    let mut pair = lift_ttab(
        1,
        "pair",
        &ttab_bytes(2, 2, &[7, 8, 0, lo, hi, 0x1111, 7, 8, 0, lo, hi, 0x2222]),
    )
    .unwrap();
    pair.interactions.remove(0);
    let relifted = lift_ttab(1, "pair", &encode_ttab(&pair).unwrap()).unwrap();
    assert_eq!(relifted.motive_words[0].dropped, 0);
    // Other fields are written from the interaction whatever the words.
    let mut edited = v5;
    edited.interactions[0].joining_index = 4;
    let bytes = encode_ttab(&edited).unwrap();
    assert_eq!(
        InteractionTable::parse(&bytes).unwrap().interactions[0].joining_index,
        4
    );
}

#[test]
fn objd_objf_bcon_slot_and_iff_rsmp_roundtrip() {
    let mut objd = ObjdSpec::new(128, "Clean Bench", 0x7F00_0010);
    objd.price = 175;
    objd.base_graphic_id = 100;
    objd.tree_table_id = 128;
    objd.slots_id = 128;
    objd.catalog_strings_id = 2000;
    let objd_bytes = encode_objd(&objd.to_chunk()).unwrap();
    let parsed_objd = ObjectDefinition::parse(&objd_bytes).unwrap();
    assert_eq!(parsed_objd.guid, 0x7F00_0010);
    assert_eq!(parsed_objd.price, 175);
    assert_eq!(parsed_objd.graphic, 100);
    assert_eq!(parsed_objd.table, 128);
    assert_eq!(parsed_objd.slots, 128);
    assert_eq!(parsed_objd.catalog, 2000);

    let objf = ObjfChunk::new(
        128,
        "Functions",
        vec![
            ObjectFunction {
                condition: 0,
                action: 4096,
            },
            ObjectFunction {
                condition: 0,
                action: 4097,
            },
        ],
    );
    let objf_bytes = encode_objf(&objf).unwrap();
    let parsed_objf = ObjectFunctions::parse(&objf_bytes).unwrap();
    assert_eq!(parsed_objf.entries, objf.entries);

    let bcon = BconChunk::new(4096, "Tuning", vec![-100, 0, 42, 1000]);
    let bcon_bytes = encode_bcon(&bcon).unwrap();
    assert_eq!(constants(&bcon_bytes).unwrap(), vec![-100, 0, 42, 1000]);

    for version in 0..=10u32 {
        let slot = SlotChunk {
            id: 128,
            label: "Slots".into(),
            reserved: 0,
            version,
            entries: vec![Slot {
                kind: 3,
                offset: [0.0, -0.75, 0.0],
                standing: 1,
                sitting: 1,
                ground: 1,
                flags: 1,
                snap_target: -1,
                proximity: [16, 32, 48],
                max_size: 100,
                unknown: 0,
                gradient: 0.5,
                height: 5,
                facing: 2,
                resolution: 16,
            }],
            dropped: Vec::new(),
            trailing: Vec::new(),
        };
        let slot_bytes = encode_slot(&slot).unwrap();
        let parsed_slots = Slots::parse(&slot_bytes).unwrap();
        assert_eq!(parsed_slots.version, version);
        assert_eq!(parsed_slots.entries.len(), 1);
        assert_eq!(parsed_slots.entries[0].kind, 3);
        assert_eq!(parsed_slots.entries[0].offset, [0.0, -0.75, 0.0]);
    }

    let iff_bytes = encode_iff_with_rsmp(&[
        ChunkData {
            tag: *b"OBJD",
            id: 128,
            flags: IFF_CONVERTED_FLAG,
            label: "Clean Bench".into(),
            data: objd_bytes,
        },
        ChunkData {
            tag: *b"BCON",
            id: 4096,
            flags: IFF_CONVERTED_FLAG,
            label: "Tuning".into(),
            data: bcon_bytes,
        },
    ])
    .unwrap();
    let iff = Iff::parse(iff_bytes.clone()).unwrap();
    assert!(iff.map_error().is_none());
    assert_eq!(iff.resource_order(b"OBJD").unwrap().len(), 1);
    assert_eq!(iff.resource_order(b"BCON").unwrap().len(), 1);

    // FAR archive roundtrip
    let far_bytes = package_far(&[("bench.iff", &iff_bytes)]).unwrap();
    let offset = far::manifest_offset(&far_bytes[..16], far_bytes.len() as u64).unwrap();
    let dir_len = far::directory_len(offset, far_bytes.len() as u64).unwrap();
    let entries = far::directory(
        &far_bytes[offset as usize..offset as usize + dir_len],
        far_bytes.len() as u64,
    )
    .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "bench.iff");
    assert!(entries[0].within_payload(offset));
    let start = entries[0].offset as usize;
    let end = start + entries[0].stored_size as usize;
    assert_eq!(&far_bytes[start..end], iff_bytes.as_slice());
}

#[test]
fn spr2_v1000_v1001_and_dgrp_versions_roundtrip_and_render() {
    let palt = PaltChunk {
        id: 100,
        label: "Pal".into(),
        colors: vec![[0, 0, 0], [200, 120, 60], [90, 180, 220]],
    };
    let frame = Spr2Frame {
        width: 4,
        height: 3,
        flags: 0x07,
        palette_id: 100,
        transparent_index: 0,
        x: -2,
        y: -3,
        pixels: vec![
            // Row 0: fully transparent
            Spr2Pixel::default(),
            Spr2Pixel::default(),
            Spr2Pixel::default(),
            Spr2Pixel::default(),
            // Row 1: transparent, opaque, alpha, transparent
            Spr2Pixel::default(),
            Spr2Pixel {
                color: 1,
                depth: 80,
                alpha: 31,
            },
            Spr2Pixel {
                color: 2,
                depth: 90,
                alpha: 16,
            },
            Spr2Pixel::default(),
            // Row 2: 3 translucent pixels (odd count exercises padding byte)
            Spr2Pixel {
                color: 1,
                depth: 70,
                alpha: 20,
            },
            Spr2Pixel {
                color: 2,
                depth: 71,
                alpha: 20,
            },
            Spr2Pixel {
                color: 1,
                depth: 72,
                alpha: 20,
            },
            Spr2Pixel::default(),
        ],
    };
    for spr_version in [1000u32, 1001] {
        let spr2 = Spr2Chunk {
            id: 100,
            label: "Spr".into(),
            version: spr_version,
            default_palette: 100,
            frames: vec![frame.clone()],
        };
        let palt_bytes = encode_palt(&palt).unwrap();
        let spr2_bytes = encode_spr2(&spr2).unwrap();
        let parsed_palt = Palette::parse(&palt_bytes).unwrap();
        assert_eq!(parsed_palt.0.len(), 3);
        let parsed_spr = SpriteSet::parse(&spr2_bytes).unwrap();
        assert_eq!(parsed_spr.version, spr_version);
        assert_eq!(parsed_spr.frames.len(), 1);
        let iff = Iff::parse(
            encode_iff_with_rsmp(&[
                ChunkData {
                    tag: *b"PALT",
                    id: 100,
                    flags: IFF_CONVERTED_FLAG,
                    label: "Pal".into(),
                    data: palt_bytes,
                },
                ChunkData {
                    tag: *b"SPR2",
                    id: 100,
                    flags: IFF_CONVERTED_FLAG,
                    label: "Spr".into(),
                    data: spr2_bytes,
                },
            ])
            .unwrap(),
        )
        .unwrap();
        let decoded = parsed_spr
            .decode(iff.data(iff.get(b"SPR2", 100).unwrap()), 0, &iff)
            .unwrap();
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 3);
        assert_eq!(decoded.x, -2);
        assert_eq!(decoded.y, -3);
        assert_eq!(decoded.depth[4 + 1], 80);
        assert_eq!(decoded.rgba[(4 + 1) * 4 + 3], 255);
    }

    for dgrp_version in 20000u16..=20004 {
        let dgrp = DgrpChunk {
            id: 100,
            label: "Group".into(),
            version: dgrp_version,
            views: vec![DgrpView::from(DrawView {
                direction: 1,
                zoom: 3,
                sprites: vec![DrawSprite {
                    id: 100,
                    frame: 0,
                    x: -16,
                    y: -32,
                    flags: 0,
                    object: [0.0, 0.0, 0.0],
                }],
            })],
        };
        let bytes = encode_dgrp(&dgrp).unwrap();
        // An authored sprite is type -3, which 1.91 keeps (0x4079d9).
        let loaded = DrawGroup::load(&bytes).unwrap();
        assert_eq!(loaded.version, dgrp_version);
        assert_eq!(loaded.views.len(), 1);
        assert_eq!(loaded.views[0].sprites[0].id, 100);
    }
}

/// A sprite of type `kind` naming sprite `id`, with z `z`.
fn dgrp_sprite(kind: i16, id: u32, z: f32) -> DgrpSprite {
    DgrpSprite {
        kind,
        id,
        frame: 2,
        x: -4,
        y: 6,
        flags: 1,
        object: [0.0, 0.0, z],
    }
}

/// A group of `version` with one view, direction 1 at zoom 3, of `sprites`.
fn dgrp_group(version: u16, sprites: Vec<DgrpSprite>) -> DgrpChunk {
    DgrpChunk {
        id: 100,
        label: "Group".into(),
        version,
        views: vec![DgrpView {
            direction: 1,
            zoom: 3,
            sprites,
        }],
    }
}

#[test]
fn dgrp_20000_to_20004_round_trip_with_type_words_and_20002_z() {
    for version in 20000u16..=20004 {
        let wide = version >= 20003;
        let with_z = version >= 20001;
        let z = if with_z { 1.5 } else { 0.0 };
        // The 16-bit versions keep a -5 sprite (as shipped DGRP 128s do) and a
        // type 0 one; the wide versions have no type word, so they lift as -3.
        let dropped = if wide { LOADED_SPRITE_TYPE } else { -5 };
        let other = if wide { LOADED_SPRITE_TYPE } else { 0 };
        let group = dgrp_group(
            version,
            vec![
                dgrp_sprite(LOADED_SPRITE_TYPE, 5, z),
                dgrp_sprite(dropped, 0, z),
                dgrp_sprite(other, 9, z),
            ],
        );
        let bytes = encode_dgrp(&group).unwrap();
        let sprite_size = match version {
            20000 => 12,
            20001 | 20002 => 16,
            20003 => 24,
            _ => 32,
        };
        let header = if wide { 6 + 12 } else { 4 + 4 };
        assert_eq!(bytes.len(), header + 3 * sprite_size, "{version}");
        if !wide {
            // Each sprite starts with its type word.
            for (i, kind) in [LOADED_SPRITE_TYPE, -5, 0].into_iter().enumerate() {
                let at = header + i * sprite_size;
                assert_eq!(bytes[at..at + 2], kind.to_le_bytes(), "{version}");
            }
        }

        let lifted = lift_dgrp(100, "Group", &bytes).unwrap();
        assert_eq!(lifted, group, "{version}");
        assert_eq!(encode_dgrp(&lifted).unwrap(), bytes, "{version}");

        // 1.91 keeps only type -3 from a 16-bit group (0x4079d9), and reads
        // z from 20001 up (0x4079c2), 20002 included.
        let loaded = DrawGroup::load(&bytes).unwrap();
        let ids: Vec<u32> = loaded.views[0].sprites.iter().map(|s| s.id).collect();
        assert_eq!(ids, if wide { vec![5, 0, 9] } else { vec![5] }, "{version}");
        let kept = &loaded.views[0].sprites[0];
        assert_eq!(kept.object, [0.0, 0.0, z], "{version}");
        assert_eq!((kept.frame, kept.x, kept.y, kept.flags), (2, -4, 6, 1));
    }

    // 20004 alone stores the object x and y.
    let mut sprite = dgrp_sprite(LOADED_SPRITE_TYPE, 5, 2.0);
    sprite.object = [0.25, -0.5, 2.0];
    let group = dgrp_group(20004, vec![sprite]);
    let bytes = encode_dgrp(&group).unwrap();
    assert_eq!(lift_dgrp(100, "Group", &bytes).unwrap(), group);
    assert_eq!(
        DrawGroup::load(&bytes).unwrap().views[0].sprites[0].object,
        [0.25, -0.5, 2.0]
    );
}

#[test]
fn dgrp_authored_views_draw_and_unstorable_offsets_are_refused() {
    // A view authored from sims_formats types is type -3, which 1.91 draws.
    let view = DgrpView::from(DrawView {
        direction: 4,
        zoom: 2,
        sprites: vec![DrawSprite {
            id: 7,
            frame: 1,
            x: 3,
            y: -3,
            flags: 0,
            object: [0.0, 0.0, 0.0],
        }],
    });
    assert_eq!(view.sprites[0].kind, LOADED_SPRITE_TYPE);
    for version in 20000u16..=20002 {
        let mut group = dgrp_group(version, Vec::new());
        group.views = vec![view.clone()];
        let loaded = DrawGroup::load(&encode_dgrp(&group).unwrap()).unwrap();
        assert_eq!(loaded.views[0].sprites.len(), 1, "{version}");
        assert_eq!(loaded.views[0].sprites[0].id, 7, "{version}");
    }

    // An offset the version has no field for is refused, not dropped.
    assert!(encode_dgrp(&dgrp_group(20000, vec![dgrp_sprite(-3, 5, 1.0)])).is_err());
    for version in 20000u16..=20003 {
        let mut sprite = dgrp_sprite(-3, 5, 0.0);
        sprite.object[0] = 1.0;
        assert!(
            encode_dgrp(&dgrp_group(version, vec![sprite])).is_err(),
            "{version}"
        );
    }
    // So is a type other than -3 where there is no type word, and -0.0 in a
    // field the version lacks: either would lift back differently.
    for version in [20003u16, 20004] {
        assert!(encode_dgrp(&dgrp_group(version, vec![dgrp_sprite(-5, 5, 0.0)])).is_err());
    }
    assert!(encode_dgrp(&dgrp_group(20000, vec![dgrp_sprite(-3, 5, -0.0)])).is_err());
    let mut sprite = dgrp_sprite(-3, 5, 0.0);
    sprite.object[1] = -0.0;
    assert!(encode_dgrp(&dgrp_group(20003, vec![sprite])).is_err());
    // A stored -0.0 keeps its sign.
    let group = dgrp_group(20002, vec![dgrp_sprite(-3, 5, -0.0)]);
    let lifted = lift_dgrp(100, "Group", &encode_dgrp(&group).unwrap()).unwrap();
    assert_eq!(
        lifted.views[0].sprites[0].object[2].to_bits(),
        (-0.0f32).to_bits()
    );
    let mut sprite = dgrp_sprite(-3, 5, 0.0);
    sprite.object[2] = f32::NAN;
    assert!(encode_dgrp(&dgrp_group(20001, vec![sprite])).is_err());
    assert!(encode_dgrp(&dgrp_group(19999, Vec::new())).is_err());
    assert!(encode_dgrp(&dgrp_group(20005, Vec::new())).is_err());

    // The lift refuses truncated groups, trailing bytes and other versions.
    let bytes = encode_dgrp(&dgrp_group(20002, vec![dgrp_sprite(-3, 5, 1.0)])).unwrap();
    for length in 0..bytes.len() {
        assert!(
            lift_dgrp(100, "Group", &bytes[..length]).is_err(),
            "{length}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(lift_dgrp(100, "Group", &trailing).is_err());
    let mut other = bytes;
    other[..2].copy_from_slice(&20005u16.to_le_bytes());
    assert!(lift_dgrp(100, "Group", &other).is_err());
}

/// A frame at (`x`, `y`) of `width` by `rows.len()`, its rows given.
fn legacy_frame(x: i16, y: i16, flags: u16, rows: &[Vec<Option<u8>>]) -> LegacySprFrame {
    LegacySprFrame {
        x,
        y,
        width: rows[0].len() as u16,
        height: rows.len() as u16,
        flags,
        pixels: rows.concat(),
    }
}

/// Frames exercising every command: empty rows (9), transparent runs (1),
/// fills (2), odd literals (3, padded), a long row (4 with a 16-bit length)
/// and depth bytes of 255.
fn legacy_frames() -> Vec<LegacySprFrame> {
    let wide: Vec<Option<u8>> = (0..300).map(|i| Some((i % 7) as u8)).collect();
    let mut row = vec![None; 300];
    row[..5].copy_from_slice(&[Some(1), Some(2), Some(3), Some(3), Some(3)]);
    let colour = legacy_frame(
        -3,
        2,
        0x1000,
        &[
            row.clone(),
            vec![None; 300],
            vec![None; 300],
            [vec![None; 4], vec![Some(9); 20], vec![None; 276]].concat(),
            [
                vec![Some(4); 3],
                vec![Some(5); 10],
                vec![Some(6)],
                vec![None; 286],
            ]
            .concat(),
            wide.clone(),
        ],
    );
    let depth = legacy_frame(
        -3,
        2,
        0,
        &[
            row,
            vec![None; 300],
            vec![None; 300],
            [vec![None; 4], vec![Some(255); 20], vec![None; 276]].concat(),
            [vec![Some(200); 14], vec![None; 286]].concat(),
            wide,
        ],
    );
    let small = legacy_frame(0, 0, 0, &[vec![Some(7), None, Some(8)], vec![None; 3]]);
    vec![colour.clone(), small.clone(), depth, small, colour]
}

#[test]
fn legacy_spr_501_to_506_round_trip_in_both_byte_orders() {
    for version in 501u32..=506 {
        for big_endian in [false, true] {
            let chunk = LegacySprChunk {
                id: 300,
                label: "Set".into(),
                version,
                default_palette: if version == 501 { u32::MAX } else { 7 },
                big_endian,
                frames: legacy_frames(),
            };
            let bytes = encode_legacy_spr(&chunk).unwrap();
            let word = |n: u32| {
                if big_endian {
                    n.to_be_bytes()
                } else {
                    n.to_le_bytes()
                }
            };
            assert_eq!(bytes[..4], word(version));
            // 501 has no palette word (0x4c158b): its offsets follow the count.
            let first_offset = if version == 501 { 8 } else { 12 };
            assert_eq!(
                bytes[first_offset..first_offset + 4],
                word(first_offset as u32 + 20)
            );

            let set = LegacySpriteSet::parse(&bytes).unwrap();
            assert_eq!(set.version, version);
            assert_eq!(set.big_endian(), big_endian);
            assert_eq!(set.palette_id(), (version != 501).then_some(7));
            assert_eq!(set.frames.len(), 5);
            // 501 and 503 split in halves, 506 in fifths (0x4c1607..0x4c1702).
            let (colour, companion) = match version {
                501 | 503 => (2, Some(2)),
                506 => (1, Some(1)),
                _ => (5, None),
            };
            assert_eq!(set.colour_frames(), colour, "{version}");
            assert_eq!(set.depth_frame(0), companion, "{version}");

            let lifted = lift_legacy_spr(300, "Set", &bytes).unwrap();
            assert_eq!(lifted, chunk, "{version} {big_endian}");
            assert_eq!(encode_legacy_spr(&lifted).unwrap(), bytes);
        }
    }

    // The depth companion of a 503 set (frame 2 of 4) and of a 506 set (frame
    // 1 of 5) gives its colour frame depth; the other frames hold other values.
    let frames = legacy_frames();
    let (colour, small, depth) = (frames[0].clone(), frames[1].clone(), frames[2].clone());
    let other = |c: u8| legacy_frame(1, 1, 0, &[vec![Some(c); 2], vec![None, Some(c)]]);
    for (version, frames) in [
        (503, vec![colour.clone(), small, depth.clone(), other(31)]),
        (506, vec![colour, depth, other(41), other(42), other(43)]),
    ] {
        let chunk = LegacySprChunk {
            id: 300,
            label: "Set".into(),
            version,
            default_palette: 7,
            big_endian: true,
            frames,
        };
        let bytes = encode_legacy_spr(&chunk).unwrap();
        let set = LegacySpriteSet::parse(&bytes).unwrap();
        assert_eq!(set.depth_frame(0), Some(if version == 503 { 2 } else { 1 }));
        let palette = Palette((0..=255u8).map(|i| [i, i, i]).collect());
        let drawn = set.decode_drawn(&bytes, 0, &palette).unwrap();
        assert_eq!((drawn.x, drawn.y, drawn.width), (-3, 2, 300), "{version}");
        assert_eq!(drawn.flags & 2, 2, "{version}");
        // Row 4's 14 depth bytes of 200, then no depth (255).
        assert_eq!(
            drawn.depth[4 * 300..4 * 300 + 15],
            [[200; 14].as_slice(), &[255]].concat(),
            "{version}"
        );
        // Row 3's companion bytes are 255: the depth blitter draws nothing.
        assert_eq!(drawn.rgba[(3 * 300 + 4) * 4 + 3], 0, "{version}");
        // Row 4's colour pixels are drawn with their own indices.
        assert_eq!(drawn.rgba[(4 * 300) * 4..(4 * 300) * 4 + 4], [4, 4, 4, 255]);
        assert_eq!(lift_legacy_spr(300, "Set", &bytes).unwrap(), chunk);
    }
}

#[test]
fn legacy_spr_rows_follow_the_shipped_layout_and_bad_sets_are_refused() {
    let chunk = LegacySprChunk {
        id: 300,
        label: "Set".into(),
        version: 504,
        default_palette: 7,
        big_endian: false,
        frames: vec![legacy_frame(
            0,
            0,
            0,
            &[
                // Transparent tail: no command after the last opaque pixel.
                vec![Some(1), Some(2), Some(3), None, None],
                // A uniform segment under 16 pixels is a literal...
                vec![Some(5); 15],
                // ...and from 16 a fill.
                vec![Some(5); 16],
                // A run of 8 inside a mixed segment is a fill; of 7, not.
                [vec![Some(1)], vec![Some(6); 8], vec![Some(2); 7]].concat(),
            ]
            .iter()
            .map(|r| [r.clone(), vec![None; 16 - r.len()]].concat())
            .collect::<Vec<_>>(),
        )],
    };
    let bytes = encode_legacy_spr(&chunk).unwrap();
    let rows = &bytes[16 + 10..];
    let expected: Vec<u8> = [
        &[4, 8, 3, 3, 1, 2, 3, 0][..],
        &[4, 20, 3, 15][..],
        &[5; 15][..],
        &[0][..],
        &[4, 6, 2, 16, 5, 5][..],
        &[4, 20, 3, 1, 1, 0, 2, 8, 6, 6, 3, 7][..],
        &[2; 7][..],
        &[0, 5, 0][..],
    ]
    .concat();
    assert_eq!(rows, expected);
    assert_eq!(lift_legacy_spr(300, "Set", &bytes).unwrap(), chunk);

    let mut bad = chunk.clone();
    for version in [500, 507] {
        bad.version = version;
        assert!(encode_legacy_spr(&bad).is_err(), "{version}");
    }
    bad.version = 501;
    assert!(encode_legacy_spr(&bad).is_err(), "501 with a palette word");
    bad.default_palette = u32::MAX;
    assert!(encode_legacy_spr(&bad).is_ok());
    assert!(lift_legacy_spr(300, "Set", &bytes[..20]).is_err());

    // Malformed frames are refused, not read past: a frame of 8 or 9 bytes
    // (the rectangle, without or with half the word after it), a long row cut
    // inside its 16-bit length, and an odd literal without its pad.
    let one_row = |row: Vec<Option<u8>>| {
        encode_legacy_spr(&legacy_set(legacy_frame(0, 0, 0, &[row]))).unwrap()
    };
    let short = one_row(vec![Some(1), Some(2), Some(3)]);
    assert_eq!(short[16 + 10..], [4, 8, 3, 3, 1, 2, 3, 0, 5, 0]);
    assert!(lift_legacy_spr(300, "Set", &short).is_ok());
    for len in [16 + 8, 16 + 9] {
        assert!(lift_legacy_spr(300, "Set", &short[..len]).is_err(), "{len}");
    }
    let unpadded = [&short[..16 + 10], &[4, 7, 3, 3, 1, 2, 3, 5, 0]].concat();
    assert!(lift_legacy_spr(300, "Set", &unpadded).is_err());
    let long = one_row((0..300).map(|i| Some((i % 7) as u8)).collect());
    assert_eq!(long[16 + 10..16 + 14], [4, 2, 5, 255]);
    assert!(lift_legacy_spr(300, "Set", &long).is_ok());
    assert!(lift_legacy_spr(300, "Set", &long[..16 + 15]).is_err());
}

/// A one-frame little-endian version 504 set.
fn legacy_set(frame: LegacySprFrame) -> LegacySprChunk {
    LegacySprChunk {
        id: 300,
        label: "Set".into(),
        version: 504,
        default_palette: 7,
        big_endian: false,
        frames: vec![frame],
    }
}

#[test]
fn legacy_spr_edge_frames_counts_past_255_and_long_rows_round_trip() {
    let round_trip = |chunk: &LegacySprChunk| {
        let bytes = encode_legacy_spr(chunk).unwrap();
        assert_eq!(&lift_legacy_spr(300, "Set", &bytes).unwrap(), chunk);
        bytes
    };
    let frame = |x: i16, y: i16, width: u16, pixels: Vec<Option<u8>>| LegacySprFrame {
        x,
        y,
        width,
        height: if width == 0 {
            3
        } else {
            (pixels.len() / usize::from(width)) as u16
        },
        flags: 0,
        pixels,
    };

    // Zero width and zero height.
    round_trip(&legacy_set(frame(2, 2, 0, Vec::new())));
    round_trip(&legacy_set(frame(2, 2, 5, Vec::new())));

    // A rectangle whose right or bottom edge passes i16::MAX is refused.
    assert!(encode_legacy_spr(&legacy_set(frame(32_765, 0, 3, vec![Some(1); 3]))).is_err());
    assert!(encode_legacy_spr(&legacy_set(frame(0, 32_767, 1, vec![Some(1)]))).is_err());
    round_trip(&legacy_set(frame(32_764, -5, 3, vec![Some(1); 3])));

    // 300 empty rows, then a row of a 300-pixel transparent run and a fill of
    // 600: every count splits at 255.
    let mut pixels = vec![None; 900 * 300];
    pixels.extend([vec![None; 300], vec![Some(4); 600]].concat());
    let bytes = round_trip(&legacy_set(frame(0, 0, 900, pixels)));
    let rows = &bytes[16 + 10..];
    assert_eq!(rows[..4], [9, 255, 9, 45]);
    assert_eq!(
        rows[4..],
        [
            4, 18, 1, 255, 1, 45, 2, 255, 4, 4, 2, 255, 4, 4, 2, 90, 4, 4, 5, 0
        ]
    );

    // A row the shipped layout would write past the 16-bit row length (uniform
    // 3-pixel segments as literals) falls back to fills and still round-trips.
    let pattern = [Some(7), None, Some(8), Some(8), Some(8), None];
    let row: Vec<Option<u8>> = pattern.iter().copied().cycle().take(30_000).collect();
    round_trip(&legacy_set(frame(0, 0, 30_000, row)));
    // A row too long in any layout is refused, not truncated.
    let row: Vec<Option<u8>> = [Some(1), None]
        .iter()
        .copied()
        .cycle()
        .take(32_000)
        .collect();
    assert!(encode_legacy_spr(&legacy_set(frame(0, 0, 32_000, row))).is_err());
    // A row only the previous layout writes short enough (runs of 6 inside
    // mixed segments, which the shipped layout keeps in literals) still
    // round-trips.
    let pattern = [
        [Some(1), None, Some(1), None, Some(1), None].as_slice(),
        &[Some(2); 6],
        &[Some(3), None],
    ]
    .concat();
    let row: Vec<Option<u8>> = pattern.iter().copied().cycle().take(30_800).collect();
    round_trip(&legacy_set(frame(0, 0, 30_800, row)));

    // A set past 16 megapixels over its frames is refused by the encoder
    // before its pixels are read, and by the lift before it keeps them.
    let huge = LegacySprFrame {
        x: 0,
        y: 0,
        width: 4096,
        height: 4096,
        flags: 0,
        pixels: Vec::new(),
    };
    let mut chunk = legacy_set(huge.clone());
    chunk.frames.push(huge);
    let error = encode_legacy_spr(&chunk).unwrap_err().to_string();
    assert!(error.contains("16 megapixels over its frames"), "{error}");
    // Two transparent 4096x4096 frames: each row run is command 9.
    let mut frame_bytes = Vec::new();
    for word in [0u16, 0, 4096, 4096, 0] {
        frame_bytes.extend_from_slice(&word.to_le_bytes());
    }
    for _ in 0..16 {
        frame_bytes.extend_from_slice(&[9, 255]);
    }
    frame_bytes.extend_from_slice(&[9, 16, 5, 0]);
    let mut bytes = Vec::new();
    for word in [504u32, 2, 7, 20, 20 + frame_bytes.len() as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&frame_bytes);
    bytes.extend_from_slice(&frame_bytes);
    // One such frame is within the budget.
    let one = [
        [504u32, 1, 7, 16].map(u32::to_le_bytes).concat(),
        frame_bytes.clone(),
    ]
    .concat();
    assert_eq!(
        lift_legacy_spr(300, "Set", &one).unwrap().frames[0]
            .pixels
            .len(),
        4096 * 4096
    );
    let error = lift_legacy_spr(300, "Set", &bytes).unwrap_err().to_string();
    assert!(error.contains("16 megapixels over its frames"), "{error}");
}

#[test]
fn procedural_isometric_sprites_render_all_4_rotations_and_3_zooms() {
    for shape in [
        FurnitureShape::Bench,
        FurnitureShape::Cot,
        FurnitureShape::Basin,
    ] {
        let spec = SpriteSpec {
            shape,
            primary_rgb: [148, 98, 56],
            accent_rgb: [204, 168, 120],
            trim_rgb: [72, 48, 32],
        };
        let generated = generate_furniture_sprites(&spec, 100, 100, 100, "Fixture");
        assert_eq!(generated.spr2.frames.len(), 12);
        assert_eq!(generated.dgrp.views.len(), 12);
        assert!(generated.palt.colors.len() >= 4 && generated.palt.colors.len() <= 256);

        let iff = Iff::parse(
            encode_iff_with_rsmp(&[
                ChunkData {
                    tag: *b"PALT",
                    id: 100,
                    flags: IFF_CONVERTED_FLAG,
                    label: generated.palt.label.clone(),
                    data: encode_palt(&generated.palt).unwrap(),
                },
                ChunkData {
                    tag: *b"SPR2",
                    id: 100,
                    flags: IFF_CONVERTED_FLAG,
                    label: generated.spr2.label.clone(),
                    data: encode_spr2(&generated.spr2).unwrap(),
                },
                ChunkData {
                    tag: *b"DGRP",
                    id: 100,
                    flags: IFF_CONVERTED_FLAG,
                    label: generated.dgrp.label.clone(),
                    data: encode_dgrp(&generated.dgrp).unwrap(),
                },
            ])
            .unwrap(),
        )
        .unwrap();

        let dgrp = DrawGroup::parse(iff.data(iff.get(b"DGRP", 100).unwrap())).unwrap();
        for &dir in &DGRP_DIRECTIONS {
            for &zoom in &DGRP_ZOOMS {
                let view = dgrp
                    .views
                    .iter()
                    .find(|v| v.direction == dir && v.zoom == zoom)
                    .expect("missing rotation/zoom view");
                let preview = render(&iff, view).unwrap();
                let opaque = preview
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] > 0)
                    .count();
                assert!(
                    opaque > 20,
                    "shape {shape:?} dir {dir} zoom {zoom} rendered blank"
                );
            }
        }
    }
}

#[test]
fn synthesized_wav_presets_emit_valid_deterministic_riff_wave() {
    for preset in [
        SoundPreset::UiClick,
        SoundPreset::Chime,
        SoundPreset::WoodCreak,
        SoundPreset::WaterFlush,
        SoundPreset::SoftThud,
    ] {
        let wav1 = synthesize_preset(preset);
        let wav2 = synthesize_preset(preset);
        assert_eq!(wav1, wav2, "WAV synthesis must be bit-deterministic");
        assert!(wav1.len() > 44);
        assert_eq!(&wav1[0..4], b"RIFF");
        assert_eq!(&wav1[8..12], b"WAVE");
        assert_eq!(&wav1[12..16], b"fmt ");
        assert_eq!(u16::from_le_bytes([wav1[20], wav1[21]]), 1); // PCM
        assert_eq!(u16::from_le_bytes([wav1[22], wav1[23]]), 1); // mono
        assert_eq!(
            u32::from_le_bytes([wav1[24], wav1[25], wav1[26], wav1[27]]),
            SAMPLE_RATE
        );
        assert_eq!(&wav1[36..40], b"data");
        let data_len = u32::from_le_bytes([wav1[40], wav1[41], wav1[42], wav1[43]]) as usize;
        assert_eq!(wav1.len(), 44 + data_len);
        // Verify non-silent audio energy
        let peak = wav1[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b).unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(
            peak > 500,
            "preset {preset:?} produced near-silent waveform"
        );
    }
}

#[test]
fn low_level_and_high_level_antics_compile_and_diagnose_errors() {
    // Low-level exact roundtrip
    let low_src = r#"
tree 4096 "ExactTree" (format: 0x8002, kind: 0, args: 1, locals: 0, revision: 0x00000001) {
    @entry:
    expr(my.attr[0] := 7) -> true: @sleep_step, false: error;
    @sleep_step:
    sleep(param[0]) -> true: true, false: false;
}
bcon 4096 "Rates" (flags: 0) = [5, 10, 25];
"#;
    let compiled = compile_antics(low_src).unwrap();
    let bhav = &compiled.behaviors[&4096];
    assert_eq!(bhav.instructions.len(), 2);
    assert_eq!(bhav.instructions[0].opcode, 2);
    assert_eq!(bhav.instructions[0].on_true, 1);
    assert_eq!(bhav.instructions[0].on_false, 0xFD);
    assert_eq!(bhav.instructions[1].opcode, 0);
    assert_eq!(bhav.instructions[1].on_true, 0xFE);
    assert_eq!(compiled.constants[&4096].values, vec![5, 10, 25]);

    // Lift back to text and recompile -> byte-identical BHAV!
    let orig_bytes = encode_bhav(bhav).unwrap();
    let lifted = lift_bhav(4096, "ExactTree", &orig_bytes).unwrap();
    let lifted_text = format_bhav_antics(&lifted);
    let recompiled = compile_antics(&lifted_text).unwrap();
    let re_bytes = encode_bhav(&recompiled.behaviors[&4096]).unwrap();
    assert_eq!(orig_bytes, re_bytes);

    // Unresolved label produces span diagnostic
    let bad_label = r#"
tree 4096 "Broken" {
    @start:
    op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: @missing_label, false: false;
}
"#;
    let err = compile_antics(bad_label).unwrap_err();
    assert!(err.span.is_some());
    assert!(err.message.contains("missing_label"), "{err}");

    // Out-of-bounds node index rejected
    let bad_node = r#"
tree 4096 "OutOfBounds" {
    op 0x0002 (0, 0, 0, 0, 0, 2, 7, 7) -> true: 99, false: false;
}
"#;
    let err = compile_antics(bad_node).unwrap_err();
    assert!(err.message.contains("out of bounds"), "{err}");
}

#[test]
fn toml_manifest_parser_handles_tables_arrays_and_inline_tables() {
    let toml_src = r#"
# Clean-room object manifest
[object]
name = "Open Pine Bench"
description = "Clean-room starter seating."
guid = 0x7F00_0001
price = 120
init = "Init"
main = "Main"
scripts = ["bench.antics"]

[sprite]
shape = "bench"
primary_rgb = [148, 98, 56]
accent_rgb = [196, 152, 102]
trim_rgb = [72, 48, 30]

[[interaction]]
name = "Sit and Rest"
action = "SitAndRest"
test = "CanSit"
autonomy = 60
attenuation = 0.02
motives = [
    { motive = "comfort", min = -100, delta = 45, personality = 0 },
]

[[slot]]
kind = 3
offset = [0.0, -0.75, 0.0]
facing = 0

[[sound]]
id = 1
name = "open_bench_creak"
preset = "wood_creak"
"#;
    let raw = parse_toml(toml_src).unwrap();
    assert!(raw.contains_key("object"));
    let manifest = ObjectManifest::parse(toml_src).unwrap();
    assert_eq!(manifest.guid, 0x7F00_0001);
    assert_eq!(manifest.interactions.len(), 1);
    assert_eq!(manifest.interactions[0].motives[0].motive_index, 6);
    assert_eq!(manifest.slots.len(), 1);
    assert_eq!(manifest.sounds.len(), 1);
}

#[test]
fn sol_round1_compiler_and_encoder_regressions() {
    // 1. P0: Label before `return false;` must return false (0xFF), never fall through or return true.
    let labeled_ret = compile_antics(
        r#"
tree 4096 "LabeledReturn" {
    @start:
    return false;
    my.attr[0] := 99;
}
"#,
    )
    .unwrap();
    let bhav = &labeled_ret.behaviors[&4096];
    assert_eq!(bhav.instructions[0].on_true, 0xFF);
    assert_eq!(bhav.instructions[0].on_false, 0xFF);

    // 2. P0: Two-part BCON addressing uses (table << 7) | entry and validates bounds.
    let bcon_tree = compile_antics(
        r#"
tree 4096 "ReadBcon" {
    my.attr[0] := bcon[1:0];
    my.attr[1] := bcon[64:5];
    return true;
}
"#,
    )
    .unwrap();
    let ops0 = bcon_tree.behaviors[&4096].instructions[0].operands;
    let ops1 = bcon_tree.behaviors[&4096].instructions[1].operands;
    assert_eq!(u16::from_le_bytes([ops0[2], ops0[3]]), 128);
    assert_eq!(u16::from_le_bytes([ops1[2], ops1[3]]), (64 << 7) | 5);
    assert!(compile_antics(r#"tree 4096 "Bad" { my.attr[0] := bcon[192:0]; }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "Bad" { my.attr[0] := bcon[0:128]; }"#).is_err());

    // 3. P0: Stale compressed TTAB hints must not corrupt mutated fields.
    let mut base_ttab = TtabChunk::new(
        128,
        "T",
        vec![Interaction {
            action: 4, // fits in 5-bit signed hint
            test: 0,
            string_index: 0,
            flags: 0,
            autonomy: 50,
            attenuation_code: 0,
            attenuation: 0.0,
            joining_index: -1,
            motives: Vec::new(),
            flags2: 0,
        }],
    );
    base_ttab.version = 10;
    base_ttab.compressed = true;
    let bytes = encode_ttab(&base_ttab).unwrap();
    let mut lifted = lift_ttab(128, "T", &bytes).unwrap();
    lifted.interactions[0].action = 4096; // no longer fits in 5-bit hint!
    let reencoded = encode_ttab(&lifted).unwrap();
    let reparsed = InteractionTable::parse(&reencoded).unwrap();
    assert_eq!(reparsed.interactions[0].action, 4096);

    // 4. P0 & P1: Fresh IFF rejects duplicate resources, preserves distinct variants & flags == 0.
    let mac_str = encode_string_table(&StringTableChunk::new(
        *b"STR#",
        300,
        "Mac",
        StringFormat::MacResource,
        vec![StringEntry::english("OnlyOne")],
    ))
    .unwrap();
    let iff_bytes = encode_iff_with_rsmp(&[
        ChunkData {
            tag: *b"STR#",
            id: 300,
            flags: 0, // big-endian Mac resource: must NOT be mutated to 0x10!
            label: "Mac".into(),
            data: mac_str,
        },
        ChunkData {
            tag: *b"BMP_",
            id: 1,
            flags: IFF_CONVERTED_FLAG,
            label: "V0".into(),
            data: vec![1, 2],
        },
        ChunkData {
            tag: *b"BMP_",
            id: 1,
            flags: 0x0210, // distinct variant 2: must NOT replace variant 0!
            label: "V2".into(),
            data: vec![3, 4],
        },
    ])
    .unwrap();
    let iff = Iff::parse(iff_bytes).unwrap();
    assert!(iff.map_error().is_none());
    let str_chunk = iff.get(b"STR#", 300).unwrap();
    assert_eq!(iff.resource_flags(str_chunk), 0);
    let parsed_mac =
        StringTable::parse_chunk(iff.data(str_chunk), iff.resource_flags(str_chunk)).unwrap();
    assert_eq!(parsed_mac.entries.len(), 1);
    assert_eq!(parsed_mac.entries[0].text, "OnlyOne");
    assert_eq!(iff.resource_order(b"BMP_").unwrap().len(), 2);

    // Duplicate resource identity rejected
    assert!(
        encode_iff_with_rsmp(&[
            ChunkData {
                tag: *b"FWAV",
                id: 1,
                flags: IFF_CONVERTED_FLAG,
                label: "A".into(),
                data: b"a\0".to_vec(),
            },
            ChunkData {
                tag: *b"FWAV",
                id: 1,
                flags: IFF_CONVERTED_FLAG,
                label: "B".into(),
                data: b"b\0".to_vec(),
            },
        ])
        .is_err()
    );

    // 5. P1: Frame inference rejects unaddressable indices and format limits.
    assert!(compile_antics(r#"tree 4096 "P" { my.attr[0] := param[255]; }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "L" { local[255] := 1; }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "L8000" (format: 0x8000) { local[0] := 1; }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "L8001" (format: 0x8001) { local[4] := 1; }"#).is_err());
    assert!(
        compile_antics(r#"tree 4096 "L256" (format: 0x8002, locals: 256) { return true; }"#)
            .is_err()
    );

    // 6. P1: Call syntax preserves `temps` in conditions & rejects sentinel collision.
    let cond_temps = compile_antics(
        r#"
tree 4096 "CondTemps" {
    if call 4097(temps) {
        return true;
    }
    return false;
}
"#,
    )
    .unwrap();
    assert_eq!(
        cond_temps.behaviors[&4096].instructions[0].operands,
        [0xFF; 8]
    );
    assert!(compile_antics(r#"tree 4096 "Mix" { call 4097(1, temps); }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "MixSub" { subroutine(4097, temps, 1); }"#).is_err());
    assert!(compile_antics(r#"tree 4096 "Coll" { call 4097(-1, -1, -1, -1); }"#).is_err());

    // 7. P1: Dialog operand layout places message in byte 2 and title/buttons in bytes 0,3,4,6.
    let dlg = compile_antics(
        r#"
tree 4096 "Dlg" {
    dialog(0, 1);
    dialog(kind: 1, message: 2, title: 3, button1: 4, button2: 5, button3: 6, flags: 1);
    return true;
}
"#,
    )
    .unwrap();
    let d0 = dlg.behaviors[&4096].instructions[0].operands;
    assert_eq!(d0, [0, 0, 1, 0, 0, 0, 0, 0]);
    let d1 = dlg.behaviors[&4096].instructions[1].operands;
    assert_eq!(d1, [6, 0, 2, 4, 5, 1, 3, 1]);

    // 8. P1: Manifest validates sections and compiles [[constant]] and [[callback]].
    assert!(
        ObjectManifest::parse(
            r#"
[object]
name = "Bad"
guid = 0x7F00_0099
[interaction]
name = "WrongSectionType"
action = 4096
"#
        )
        .is_err()
    );
    assert!(
        ObjectManifest::parse(
            r#"
[object]
name = "Bad"
guid = 0x7F00_0099
[unknown_section]
foo = 1
"#
        )
        .is_err()
    );
    let obj_with_consts = compile_object_from_sources(
        r#"
[object]
name = "With Consts"
guid = 0x7F00_0098
init = "Init"

[[constant]]
id = 4096
label = "Rates"
values = [10, 20, 30]

[[callback]]
index = 7
action = "RoomsChanged"
"#,
        &[(
            "s.antics",
            r#"
tree 4096 "Init" { return true; }
tree 4097 "RoomsChanged" { return true; }
"#,
        )],
    )
    .unwrap();
    let compiled_iff = Iff::parse(obj_with_consts.iff_bytes).unwrap();
    assert_eq!(
        constants(compiled_iff.data(compiled_iff.get(b"BCON", 4096).unwrap())).unwrap(),
        vec![10, 20, 30]
    );
    let objf =
        ObjectFunctions::parse(compiled_iff.data(compiled_iff.get(b"OBJf", 128).unwrap())).unwrap();
    assert_eq!(objf.entries[0].action, 4096);
    assert_eq!(objf.entries[7].action, 4097);

    // 9. P1: Depth limits & iterative negation prevent stack overflow.
    let deep_not = format!(
        "tree 4096 \"N\" {{ if {}my.attr[0] == 1 {{ return true; }} return false; }}",
        "!".repeat(512)
    );
    assert!(compile_antics(&deep_not).is_ok());
    let deep_if = format!(
        "tree 4096 \"Deep\" {{ {} return true; {} }}",
        "if my.attr[0] == 1 { ".repeat(310),
        "}".repeat(310)
    );
    assert!(compile_antics(&deep_if).is_err());
    let deep_toml = format!("a = {}{}", "[".repeat(80), "]".repeat(80));
    assert!(parse_toml(&deep_toml).is_err());

    // 10. P1: Encoder & audio bounds.
    let bad_objd_v137 = ObjdChunk {
        id: 128,
        label: "Bad".into(),
        version: 137,
        words: vec![0; 108],
        trailing_byte: None,
    };
    assert!(encode_objd(&bad_objd_v137).is_err());
    let short_objd = ObjdChunk {
        id: 128,
        label: "Short".into(),
        version: 138,
        words: vec![0; 10],
        trailing_byte: None,
    };
    assert!(encode_objd(&short_objd).is_err());
    let huge_spr2 = Spr2Chunk {
        id: 100,
        label: "Huge".into(),
        version: 1001,
        default_palette: 100,
        frames: vec![Spr2Frame {
            width: 5000,
            height: 5000,
            flags: 7,
            palette_id: 100,
            transparent_index: 0,
            x: 0,
            y: 0,
            pixels: Vec::new(),
        }],
    };
    assert!(encode_spr2(&huge_spr2).is_err());
    // FWAV rejects non-Latin-1 (e.g. '€') so sims-vm decoding matches sounds_wav keys.
    assert!(
        encode_fwav(&FwavChunk {
            id: 1,
            label: "Euro".into(),
            sound_name: "price_€".into(),
        })
        .is_err()
    );
    // Custom WAV bounds reject huge durations & invalid rates before allocating.
    assert!(
        synthesize_wav(&SynthSpec {
            sample_rate: MAX_SAMPLE_RATE,
            duration_ms: u32::MAX,
            start_hz: 440.0,
            end_hz: 440.0,
            harmonic_mix: 0.0,
            noise_mix: 0.0,
            attack_ms: 1,
            decay_rate: 1.0,
            amplitude: 0.5,
            seed: 1,
        })
        .is_err()
    );
    assert!(encode_pcm16_wav(u32::MAX, &[0, 1]).is_err());

    // 11. Sol Round 2 P1 fixes: implicit param[0] in set_to_next(6) and animate(),
    // plus rejecting raw `op` mixed with high-level `idle()`.
    let stn6 = compile_antics(
        r#"
tree 4096 "Stn6Idle" {
    idle(2);
    set_to_next(6);
    return true;
}
"#,
    )
    .unwrap();
    assert!(
        stn6.behaviors[&4096].args >= 1,
        "set_to_next(6) must infer args >= 1"
    );
    assert!(
        stn6.behaviors[&4096].locals >= 1,
        "set_to_next(6) + idle() must allocate scratch local to preserve param[0]"
    );

    let anim_p0 = compile_antics(
        r#"
tree 4096 "AnimParam0Idle" {
    idle(2);
    animate(clip: 0, flags: 4);
    return true;
}
"#,
    )
    .unwrap();
    assert!(anim_p0.behaviors[&4096].args >= 1);
    assert!(
        anim_p0.behaviors[&4096].locals >= 1,
        "animate(clip: 0, flags: 4) + idle() must preserve param[0]"
    );

    let anim_ev = compile_antics(
        r#"
tree 4096 "AnimEvents" {
    animate(clip: 1, events: 2);
    return true;
}
"#,
    )
    .unwrap();
    assert!(
        anim_ev.behaviors[&4096].args >= 1,
        "foreground animate with events != 0 writes param[0], so args >= 1 must be inferred"
    );

    // Mixing raw `op` and high-level `idle()` is rejected so raw locals cannot be clobbered.
    assert!(
        compile_antics(
            r#"
tree 4096 "MixedRawIdle" (locals: 1) {
    op 0x0002 (0, 0, 7, 0, 0, 5, 25, 7) -> true: 1, false: 1;
    idle(2);
    my.attr[0] := param[0];
    return true;
}
"#
        )
        .is_err()
    );
}

/// `compile_pack_dir` rejects a catalog variant whose GUID another object of the pack
/// also defines, not only clashing primary and tile GUIDs.
#[test]
fn pack_dir_rejects_variant_guid_collisions_across_objects() {
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("variant-guid-collision-{}", std::process::id()));
    let pack = |name: &str, second_guid: &str| {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join("objects")).expect("mkdir objects");
        std::fs::write(
            dir.join("pack.toml"),
            "[pack]\nid = \"variant_guids\"\nname = \"Variant GUIDs\"\nversion = \"0.1.0\"\n\
             archive = \"variant-guids.far\"\nobjects = [\"first\", \"second\"]\n",
        )
        .expect("write pack.toml");
        std::fs::write(
            dir.join("objects/first.antics"),
            "struct First {\n    level: i16,\n}\n\nimpl Default for First {\n    fn default() -> Self {\n        Self {\n            level: 0,\n        }\n    }\n}\n\nimpl Object for First {\n    const NAME: &str = \"First\";\n    const GUID: u32 = 0x7F51_0001;\n    const VARIANTS: &[Variant] = &[\n        Variant {\n            name: \"First Variant\",\n            guid: 0x7F51_0002\n        },\n    ];\n\n    fn init(&mut self) {\n        self.level = 1;\n    }\n}\n",
        )
        .expect("write first");
        std::fs::write(
            dir.join("objects/second.antics"),
            format!(
                "struct Second {{\n    level: i16,\n}}\n\nimpl Default for Second {{\n    fn default() -> Self {{\n        Self {{\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for Second {{\n    const NAME: &str = \"Second\";\n    const GUID: u32 = {second_guid};\n\n    fn init(&mut self) {{\n        self.level = 2;\n    }}\n}}\n"
            ),
        )
        .expect("write second");
        dir
    };
    let clash = sims_antics::compile_pack_dir(&pack("clash", "0x7F51_0002"))
        .expect_err("a variant GUID shared with another object must be rejected");
    assert!(
        clash.to_string().contains("duplicate GUID 0x7f510002"),
        "{clash}"
    );
    let distinct = sims_antics::compile_pack_dir(&pack("distinct", "0x7F51_0003"))
        .expect("distinct GUIDs compile");
    assert_eq!(distinct.objects.len(), 2);
}
