//! `Sprite::procedural` shapes and `Sound::preset` presets go by the names in
//! [`FurnitureShape::NAMES`] and [`SoundPreset::NAMES`], the same names an `object.toml` takes:
//! the mirror, window and houseplant shapes and the stereo's music among them. An unknown name
//! is an error that lists the names there are, in `.antics` and in an `object.toml` alike.

use crate::v2_helpers::expect_err;
use sims_antics::art::FurnitureShape;
use sims_antics::audio::{SoundPreset, synthesize_preset};
use sims_antics::manifest::ObjectManifest;
use sims_antics::v2::{PackResolverConfig, compile_v2_source, expand_v2_source_to_objects};

/// An object drawn with `sprite` (a `Sprite::procedural(..)`) that plays `sound` (a
/// `Sound::preset(..)`) as `PLAYED`.
fn obj(sprite: &str, sound: &str) -> String {
    format!(
        r#"struct Names {{}}

impl Default for Names {{
    fn default() -> Self {{
        Self {{}}
    }}
}}

impl Object for Names {{
    const NAME: &str = "Names";
    const GUID: u32 = 0x7F40_0A10;
    const SPRITE: Sprite = {sprite};
}}

impl Names {{
    const PLAYED: Sound = {sound};

    #[bhav(id = 4200)]
    fn play(&mut self) {{
        play_sound(PLAYED);
    }}
}}
"#
    )
}

/// The manifest `src` expands to.
#[track_caller]
fn manifest(src: &str) -> ObjectManifest {
    let mut objects =
        expand_v2_source_to_objects("names.antics", src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("expected expand ok, got: {e}\n{src}"));
    assert_eq!(objects.len(), 1);
    objects.remove(0).manifest
}

/// Every shape name the two parsers took before they shared [`FurnitureShape::NAMES`], with the
/// shape it named, written out apart from that table so a name dropped or remapped there fails.
const PINNED_SHAPES: &[(&str, FurnitureShape)] = &[
    ("bench", FurnitureShape::Bench),
    ("cot", FurnitureShape::Cot),
    ("bed", FurnitureShape::Cot),
    ("basin", FurnitureShape::Basin),
    ("toilet", FurnitureShape::Toilet),
    ("sofa", FurnitureShape::Sofa),
    ("couch", FurnitureShape::Sofa),
    ("television", FurnitureShape::Television),
    ("tv", FurnitureShape::Television),
    ("bookshelf", FurnitureShape::Bookshelf),
    ("bookcase", FurnitureShape::Bookshelf),
    ("table", FurnitureShape::Table),
    ("chair", FurnitureShape::Chair),
    ("floor_lamp", FurnitureShape::FloorLamp),
    ("lamp", FurnitureShape::FloorLamp),
    ("trash_can", FurnitureShape::TrashCan),
    ("trash", FurnitureShape::TrashCan),
    ("front_door", FurnitureShape::FrontDoor),
    ("door", FurnitureShape::FrontDoor),
    ("mailbox", FurnitureShape::Mailbox),
    ("double_bed", FurnitureShape::DoubleBed),
    ("double_bed_left", FurnitureShape::DoubleBedLeft),
    ("double_bed_right", FurnitureShape::DoubleBedRight),
    ("fridge", FurnitureShape::Fridge),
    ("counter", FurnitureShape::Counter),
    ("stove", FurnitureShape::Stove),
    ("meal_plate", FurnitureShape::MealPlate),
    ("plate", FurnitureShape::MealPlate),
    ("wall_phone", FurnitureShape::WallPhone),
    ("phone", FurnitureShape::WallPhone),
    ("shower", FurnitureShape::Shower),
    ("mirror", FurnitureShape::Mirror),
    ("window", FurnitureShape::Window),
    ("houseplant", FurnitureShape::Houseplant),
    ("plant", FurnitureShape::Houseplant),
    ("box", FurnitureShape::Box),
];

/// Every preset name, written out apart from [`SoundPreset::NAMES`] like [`PINNED_SHAPES`].
const PINNED_PRESETS: &[(&str, SoundPreset)] = &[
    ("ui_click", SoundPreset::UiClick),
    ("chime", SoundPreset::Chime),
    ("wood_creak", SoundPreset::WoodCreak),
    ("water_flush", SoundPreset::WaterFlush),
    ("soft_thud", SoundPreset::SoftThud),
    ("phone_ring", SoundPreset::PhoneRing),
    ("phone_dial", SoundPreset::PhoneDial),
    ("sizzle", SoundPreset::Sizzle),
    ("shower_spray", SoundPreset::ShowerSpray),
    ("wrench_clank", SoundPreset::WrenchClank),
    ("stereo_music", SoundPreset::StereoMusic),
];

#[test]
fn the_pinned_names_parse_to_their_shapes_and_presets_in_both_parsers() {
    assert_eq!(
        FurnitureShape::NAMES.len(),
        PINNED_SHAPES.len(),
        "no name added unpinned"
    );
    assert_eq!(
        SoundPreset::NAMES.len(),
        PINNED_PRESETS.len(),
        "no name added unpinned"
    );
    for &(name, shape) in PINNED_SHAPES {
        let src = obj(
            &format!(r#"Sprite::procedural("{name}")"#),
            r#"Sound::preset("ui_click", "names_click")"#,
        );
        assert_eq!(manifest(&src).sprite.shape, shape, ".antics {name}");
        let toml = ObjectManifest::parse(&object_toml(&format!("[sprite]\nshape = \"{name}\"")))
            .expect(name);
        assert_eq!(toml.sprite.shape, shape, "object.toml {name}");
    }
    for &(name, preset) in PINNED_PRESETS {
        let src = obj(
            r#"Sprite::procedural("box")"#,
            &format!(r#"Sound::preset("{name}", "names_played")"#),
        );
        assert_eq!(manifest(&src).sounds[0].preset, preset, ".antics {name}");
        let toml = ObjectManifest::parse(&object_toml(&format!(
            "[[sound]]\nid = 1\nname = \"played\"\npreset = \"{name}\""
        )))
        .expect(name);
        assert_eq!(toml.sounds[0].preset, preset, "object.toml {name}");
    }
}

#[test]
fn every_shape_name_parses_to_its_shape() {
    for &(name, shape) in FurnitureShape::NAMES {
        let src = obj(
            &format!(r#"Sprite::procedural("{name}", #C8D8E4, #EEF4F8, #8A6E4A)"#),
            r#"Sound::preset("ui_click", "names_click")"#,
        );
        let sprite = manifest(&src).sprite;
        assert_eq!(sprite.shape, shape, "{name}");
        assert_eq!(sprite.primary_rgb, [0xC8, 0xD8, 0xE4], "{name}");
        assert_eq!(sprite.accent_rgb, [0xEE, 0xF4, 0xF8], "{name}");
        assert_eq!(sprite.trim_rgb, [0x8A, 0x6E, 0x4A], "{name}");
    }
}

#[test]
fn the_mirror_window_and_houseplant_shapes_have_names() {
    for (name, shape) in [
        ("mirror", FurnitureShape::Mirror),
        ("window", FurnitureShape::Window),
        ("houseplant", FurnitureShape::Houseplant),
        ("plant", FurnitureShape::Houseplant),
    ] {
        let src = obj(
            &format!(r#"Sprite::procedural("{name}")"#),
            r#"Sound::preset("ui_click", "names_click")"#,
        );
        assert_eq!(manifest(&src).sprite.shape, shape, "{name}");
    }
    // Each draws its own art, not a placeholder's.
    let art = |name: &str| {
        let src = obj(
            &format!(r#"Sprite::procedural("{name}", #A8CCE4, #F4F8FA, #F0EEE8)"#),
            r#"Sound::preset("ui_click", "names_click")"#,
        );
        compile_v2_source("names.antics", &src, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .iff_bytes
    };
    let wall_phone = art("wall_phone");
    let trash_can = art("trash_can");
    for name in ["mirror", "window", "houseplant"] {
        let bytes = art(name);
        assert_ne!(bytes, wall_phone, "{name}");
        assert_ne!(bytes, trash_can, "{name}");
    }
}

#[test]
fn every_sound_preset_name_parses_to_its_preset() {
    for &(name, preset) in SoundPreset::NAMES {
        let src = obj(
            r#"Sprite::procedural("box")"#,
            &format!(r#"Sound::preset("{name}", "names_played")"#),
        );
        let sounds = manifest(&src).sounds;
        assert_eq!(sounds.len(), 1, "{name}");
        assert_eq!(sounds[0].preset, preset, "{name}");
    }
}

#[test]
fn the_stereo_music_preset_compiles_to_its_bar_of_music() {
    let src = obj(
        r#"Sprite::procedural("box")"#,
        r#"Sound::preset("stereo_music", "names_music")"#,
    );
    let object = compile_v2_source("names.antics", &src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        object.sounds_wav.get("names_music"),
        Some(&synthesize_preset(SoundPreset::StereoMusic))
    );
}

#[test]
fn an_unknown_shape_is_an_error_listing_the_shapes() {
    let src = obj(
        r#"Sprite::procedural("wardrobe")"#,
        r#"Sound::preset("ui_click", "names_click")"#,
    );
    expect_err(
        &src,
        "unknown sprite shape 'wardrobe' (expected one of: bench, cot, bed,",
    );
    expect_err(&src, "mirror, window, houseplant, plant)");
}

/// An `object.toml` with `section` after its `[object]` table.
fn object_toml(section: &str) -> String {
    format!(
        r#"
[object]
name = "Names"
guid = 0x7F40_0A11

{section}
"#
    )
}

#[test]
fn an_object_toml_takes_the_same_names() {
    let parse = |section: &str| ObjectManifest::parse(&object_toml(section));
    for &(name, shape) in FurnitureShape::NAMES {
        let manifest = parse(&format!("[sprite]\nshape = \"{name}\"")).expect(name);
        assert_eq!(manifest.sprite.shape, shape, "{name}");
    }
    for &(name, preset) in SoundPreset::NAMES {
        let manifest = parse(&format!(
            "[[sound]]\nid = 1\nname = \"played\"\npreset = \"{name}\""
        ))
        .expect(name);
        assert_eq!(manifest.sounds[0].preset, preset, "{name}");
    }
    // A sound with no preset clicks.
    let manifest = parse("[[sound]]\nid = 1\nname = \"played\"").expect("no preset");
    assert_eq!(manifest.sounds[0].preset, SoundPreset::UiClick);

    let err = parse("[sprite]\nshape = \"wardrobe\"")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains(&format!(
            "unknown [sprite].shape 'wardrobe' (expected one of: {})",
            FurnitureShape::valid_names()
        )),
        "{err}"
    );
    let err = parse("[[sound]]\nid = 1\nname = \"played\"\npreset = \"stereo_jazz\"")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains(&format!(
            "unknown [[sound]].preset 'stereo_jazz' (expected one of: {})",
            SoundPreset::valid_names()
        )),
        "{err}"
    );
}

#[test]
fn an_unknown_sound_preset_is_an_error_listing_the_presets() {
    let src = obj(
        r#"Sprite::procedural("box")"#,
        r#"Sound::preset("stereo_jazz", "names_music")"#,
    );
    expect_err(
        &src,
        "unknown sound preset 'stereo_jazz' (expected one of: ui_click, chime, wood_creak, \
         water_flush, soft_thud, phone_ring, phone_dial, sizzle, shower_spray, wrench_clank, \
         stereo_music)",
    );
}
