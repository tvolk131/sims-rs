//! Reading definition words and floor masks, decoding palettes, SPR2
//! sprites and legacy SPR# origins, and loading draw groups.

use super::*;

/// The height a SLOT entry holds its object at, in height units: set by
/// the entry's height category (low table 2.5, table and end table 4,
/// counter 4.05), or the entry's own z for the categories that keep it.
/// This is the original's conversion as the old prototype read it and
/// checked against the original's values
/// (`legacy-final:crates/sims-vm/src/routing.rs`, `containment_height`).
pub fn slot_height(category: i32, z: f32) -> f32 {
    match category {
        1 => 0.0,
        2 => 2.5,
        3 | 8 => 4.0,
        4 => f32::from_bits(0x4081_999a),
        _ => z,
    }
}

/// Where a definition whose word 20 (byte 0x28) is `slot_id` holds what
/// it contains ([`Definition::slots`]): the container entries (kind 0) of
/// its file's SLOT `slot_id`, in order.
///
/// The base constructor parses the definition's SLOT (0x46e2b9 → 0x46e2d1)
/// only when word 20 is not 0 (`cmp word [def+0x28], 0` at 0x431afb, `je`
/// past it at 0x431aff), so a definition whose word 20 is 0 has no
/// container records from a SLOT, whatever SLOT 0 of its file holds. (The
/// constructor's default record, appended at 0x431aee before that test,
/// is there either way; it is not one of these.) `sims-vm`'s
/// `slot_chunk` applies the same guard (#723). Of the installed files,
/// three have such a definition beside a SLOT 0, which holds two
/// container entries.
///
/// Only the kind, the offset and the height are read. 1.91's entry reader
/// leaves them as stored: its conversions for older versions
/// (0x46e254..0x46e2b0) touch only the flags, the facing, the proximities
/// and the gradient, and the entry's constructor starts the height at 0
/// (0x46e0d6), as [`Slots::parse`] does before version 8.
pub(super) fn container_slots(iff: &Iff, slot_id: i16) -> Vec<[f32; 3]> {
    if slot_id == 0 {
        return Vec::new();
    }
    iff.get(b"SLOT", slot_id as u16)
        .and_then(|c| Slots::parse(iff.data(c)).ok())
        .map(|s| {
            s.entries
                .iter()
                .filter(|e| e.kind == 0)
                .map(|e| [e.offset[0], e.offset[1], slot_height(e.height, e.offset[2])])
                .collect()
        })
        .unwrap_or_default()
}

/// Definition words of the floor shadow: the tile's place in its group
/// (high byte x, low byte y), the word that keeps a tile out of its
/// neighbours' shadow, the shadow word and the strength.
pub(super) const GROUP: usize = 10;
pub(super) const GROUP_PLACE: usize = 11;
const SHADOW_SKIP: usize = 56;
pub(super) const SHADOW: usize = 57;
pub(super) const SHADOW_STRENGTH: usize = 0x9e / 2;
/// The master's word that, at 7, lights the object at the brightest
/// (byte 0x8a, 0x437adb).
pub(super) const LIT_AT_BRIGHTEST: usize = 0x8a / 2;
/// The word whose bit 0 has an object drawn with what moves (byte 0xca).
pub(super) const ANIMATED: usize = 0xca / 2;

/// Word `n` of the master of the definition whose words `word` gives
/// (0x45728d): the definition itself unless it is a tile of a group (its
/// group word not 0), else the first definition in the file, in resource
/// order, of the same group and place -1 (`sims-vm` `group_master`). 0 if
/// the group has none; the original would read through a null pointer.
pub(super) fn master_word(iff: &Iff, word: &impl Fn(usize) -> i16, n: usize) -> i16 {
    let group = word(GROUP);
    if group == 0 {
        return word(n);
    }
    let words = |chunk| {
        let data = iff.data(chunk);
        move |n: usize| {
            data.get(n * 2..n * 2 + 2)
                .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
        }
    };
    iff.resource_order(b"OBJD")
        .ok()
        .and_then(|order| {
            order
                .into_iter()
                .map(words)
                .find(|w| w(GROUP) == group && w(GROUP_PLACE) == -1)
        })
        .map_or(0, |w| w(n))
}

/// The shadow code of a definition whose words `word` gives, among the
/// definitions of its file (0x4573e7, see [`crate::shadows`]).
pub(super) fn shadow_code(iff: &Iff, word: &impl Fn(usize) -> i16) -> Option<u8> {
    if word(SHADOW) == -1 {
        return None;
    }
    let group = word(GROUP);
    if group == 0 {
        return Some(word(SHADOW) as u8);
    }
    let places: Vec<u16> = iff
        .all(b"OBJD")
        .filter_map(|chunk| {
            let data = iff.data(chunk);
            let w = |n: usize| {
                data.get(n * 2..n * 2 + 2)
                    .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
            };
            (w(GROUP) == group && w(SHADOW_SKIP) == 0 && w(SHADOW) != -1)
                .then(|| w(GROUP_PLACE) as u16)
        })
        .collect();
    let place = word(GROUP_PLACE);
    // The original refuses a negative place, then packs the rest as a
    // word with only `y`'s low byte (0x43ac5c, 0x43185a), so a `y` of 256
    // wraps to 0.
    let shaded =
        |x: i32, y: i32| x >= 0 && y >= 0 && places.contains(&(((x << 8) | (y & 0xff)) as u16));
    Some(shadows::group_code(
        i32::from(place >> 8),
        i32::from(place & 0xff),
        shaded,
    ))
}

/// The floor shadow code of `definition` (an `OBJD`'s bytes) among the
/// definitions of `iff`, its file (0x4573e7, see [`crate::shadows`]): None
/// when its shadow word is -1.
pub fn definition_shadow_code(iff: &Iff, definition: &[u8]) -> Option<u8> {
    let word = |n: usize| {
        definition
            .get(n * 2..n * 2 + 2)
            .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]))
    };
    shadow_code(iff, &word)
}

/// One SPR2 frame of `floors.iff` as palette indices: its width, height,
/// transparent index and, for each pixel, the index or None where the
/// frame draws nothing.
fn indices(floors: &Iff, id: u16) -> Option<(usize, usize, u8, Vec<Option<u8>>)> {
    let data = floors.data(floors.get(b"SPR2", id)?);
    let set = SpriteSet::parse(data).ok()?;
    let frame = data.get(set.frames.first()?.clone())?;
    let transparent = *frame.get(10)?;
    let identity = Palette((0..=255u8).map(|i| [i; 3]).collect());
    let decoded = sims_formats::sprite::Frame::decode(frame, &identity).ok()?;
    let pixels = decoded
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (p[3] != 0).then_some(p[0]))
        .collect();
    Some((
        decoded.width as usize,
        decoded.height as usize,
        transparent,
        pixels,
    ))
}

/// A floor tile's shape for working out shadow masks: its indices, 255
/// where it draws nothing or its transparent index (0x4a3cd3 and its
/// decoder).
pub(super) fn tile_mask(floors: &Iff, id: u16) -> Option<Mask> {
    let (width, height, transparent, pixels) = indices(floors, id)?;
    let values = pixels
        .into_iter()
        .map(|p| p.filter(|&i| i != transparent).unwrap_or(255))
        .collect();
    Some(Mask {
        width,
        height,
        values,
    })
}

/// A hand-drawn shadow mask: its indices, with the transparent index
/// where it draws nothing, and the runs of the transparent index at each
/// row's two ends made 255 (0x4c90c1, 0x4c92af).
pub(super) fn drawn_mask(floors: &Iff, id: u16) -> Option<Mask> {
    let (width, height, transparent, pixels) = indices(floors, id)?;
    let mut values: Vec<u8> = pixels
        .into_iter()
        .map(|p| p.unwrap_or(transparent))
        .collect();
    for row in values.chunks_mut(width.max(1)) {
        for v in row.iter_mut().take_while(|v| **v == transparent) {
            *v = 255;
        }
        for v in row.iter_mut().rev().take_while(|v| **v == transparent) {
            *v = 255;
        }
    }
    Some(Mask {
        width,
        height,
        values,
    })
}

pub(super) fn four(mut frame: impl FnMut(usize) -> Option<Image>) -> Option<[Image; 4]> {
    Some([frame(0)?, frame(1)?, frame(2)?, frame(3)?])
}

pub(super) fn cached_iff_palette(
    iff: &Iff,
    palt_id: u16,
    cache: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Option<Arc<Palette>> {
    cache
        .entry(palt_id)
        .or_insert_with(|| {
            let chunk = iff.get(b"PALT", palt_id)?;
            Palette::parse(iff.data(chunk)).ok().map(Arc::new)
        })
        .clone()
}

/// The palette an `SPR#` set draws with (0x4c158b..0x4c15d5): the game's
/// global palette (`GameData/GlobalCLUT.pal`, [`Assets`]'s
/// `global_palette`) when [`LegacySpriteSet::uses_global_palette`], else
/// the `PALT` its word names, from `iff`. None when that is missing: the
/// load fails (0x4c15c5) and the sprite draws nothing.
pub(super) fn legacy_palette(
    iff: &Iff,
    set: &LegacySpriteSet,
    global: Option<&Arc<Palette>>,
    cache: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Option<Arc<Palette>> {
    if set.uses_global_palette() {
        return global.cloned();
    }
    cached_iff_palette(iff, set.palette_id()?, cache)
}

fn spr2_palette_id(set: &SpriteSet, frame: &[u8]) -> Option<u16> {
    let stored = u16::from_le_bytes([*frame.get(8)?, *frame.get(9)?]);
    let palette = if set.version == 1000 || stored == 0 || stored == 0xA3A3 {
        set.default_palette
    } else {
        u32::from(stored)
    };
    u16::try_from(palette).ok()
}

pub(super) fn decode_spr2_with_cache(
    data: &[u8],
    index: usize,
    iff: &Iff,
    cache: &mut BTreeMap<u16, Option<Arc<Palette>>>,
) -> Option<SpriteFrame> {
    let set = SpriteSet::parse(data).ok()?;
    let range = set.frames.get(index)?;
    let frame = data.get(range.clone())?;
    let palt_id = spr2_palette_id(&set, frame)?;
    let palette = cached_iff_palette(iff, palt_id, cache)?;
    SpriteFrame::decode(frame, &palette).ok()
}

/// Reads a legacy `SPR#` frame's signed horizontal `left` origin (`0x4c19b1`).
pub(super) fn legacy_spr_frame_left(
    data: &[u8],
    set: &LegacySpriteSet,
    frame: usize,
) -> Option<i32> {
    let big_endian = set.big_endian();
    let range = set.frames.get(frame)?;
    let left_bytes: [u8; 2] = data
        .get(range.start + 2..range.start + 4)?
        .try_into()
        .ok()?;
    Some(i32::from(if big_endian {
        i16::from_be_bytes(left_bytes)
    } else {
        i16::from_le_bytes(left_bytes)
    }))
}

pub(super) fn load_group_cached(
    iff: &Iff,
    group: u16,
    direction: u32,
    zoom: u32,
    palettes: &mut BTreeMap<u16, Option<Arc<Palette>>>,
    global: Option<&Arc<Palette>>,
) -> Vec<Part> {
    let Some(chunk) = iff.get(b"DGRP", group) else {
        return Vec::new();
    };
    let Ok(dgrp) = DrawGroup::load(iff.data(chunk)) else {
        return Vec::new();
    };
    // 0x407847: the first view whose direction mask holds the asked
    // direction's bit (`test [view+0xc], dir`) at the asked zoom.
    let Some(view) = dgrp
        .views
        .iter()
        .find(|v| v.direction & direction != 0 && v.zoom == zoom)
    else {
        return Vec::new();
    };
    view_parts(iff, view, palettes, global)
}

/// Decodes every sprite of one DGRP view into parts.
fn view_parts(
    iff: &Iff,
    view: &DrawView,
    palettes: &mut BTreeMap<u16, Option<Arc<Palette>>>,
    global: Option<&Arc<Palette>>,
) -> Vec<Part> {
    view.sprites
        .iter()
        .filter_map(|s| sprite_part(iff, s, palettes, global))
        .collect()
}

/// Decodes one sprite of a DGRP view into a part, or None when it draws
/// nothing. `global` is the game's global palette ([`legacy_palette`]).
pub(super) fn sprite_part(
    iff: &Iff,
    s: &sims_formats::sprite::DrawSprite,
    palettes: &mut BTreeMap<u16, Option<Arc<Palette>>>,
    global: Option<&Arc<Palette>>,
) -> Option<Part> {
    let id = u16::try_from(s.id).ok()?;
    // 0x4c8e0d looks for the id's SPR# (0x4c8e64) before its SPR2
    // (0x4c8ed4); an SPR# that is there but unreadable draws nothing.
    // An SPR# frame with a depth companion (501, 503 and 506) draws
    // through the depth blitters (0x4c738b..0x4c73ce, 0x4ca62e and
    // 0x4ca78f flipped): the companion's byte b gives the pixel depth
    // T[b] + w10, drawn if not deeper than what is there, and 255 draws
    // nothing. That is the SPR2 depth sprite's rule, so such a part
    // becomes one. Without a companion it stays colour only (0x4c27c6).
    let (frame, left, legacy_no_depth) = if let Some(chunk) = iff.get(b"SPR#", id) {
        let data = iff.data(chunk);
        let set = LegacySpriteSet::load(data, iff.resource_flags(chunk)).ok()?;
        let left = legacy_spr_frame_left(data, &set, s.frame as usize)?;
        let palette = legacy_palette(iff, &set, global, palettes)?;
        let f = set.decode_drawn(data, s.frame as usize, &palette).ok()?;
        (f, left, set.depth_frame(s.frame as usize).is_none())
    } else {
        let chunk = iff.get(b"SPR2", id)?;
        let f = decode_spr2_with_cache(iff.data(chunk), s.frame as usize, iff, palettes)?;
        (f, 0, false)
    };
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    let image = Image::from(frame);
    Some(Part {
        offset: [s.x.saturating_add(left), s.y],
        flip: s.flags & 1 != 0,
        luminous: s.flags & 4 != 0,
        legacy_no_depth,
        object: s.object,
        sprite: id,
        image,
    })
}
