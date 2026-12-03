//! In-memory chunk lifter from parsed `sims_formats` / raw IFF chunks into
//! `sims-antics` IR and canonical low-level `.air` (Antics IR) source text.
//!
//! Strictly in-memory: never writes any lifted representation to disk.

use crate::error::{Error, Result};
use crate::ir::{
    BconChunk, BhavChunk, DgrpChunk, DgrpSprite, DgrpView, LegacySprChunk, LegacySprFrame,
    MAX_LEGACY_SPR_SET_PIXELS, ObjdChunk, ObjfChunk, SlotChunk, StringEntry, StringFormat,
    StringTableChunk, TtabChunk, TtabMotiveWords,
};
use crate::structure_lift::{
    LiftOptions, LiftSymbols, decode_instruction_for_labeled_air, instruction_comment,
};
use sims_formats::behavior::{Behavior, Interaction, InteractionTable, MotiveAdvertisement};
use sims_formats::execution::{ObjectFunctions, Slots};
use sims_formats::sprite::{LOADED_SPRITE_TYPE, LegacySpriteSet, Palette};
use sims_formats::strings::{Format, StringTable};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Lifts a raw `BHAV` chunk payload into a [`BhavChunk`] IR.
pub fn lift_bhav(id: u16, label: &str, data: &[u8]) -> Result<BhavChunk> {
    let behavior = Behavior::parse(data)?;
    let consumed = 12 + behavior.instructions.len() * 12;
    let trailing = data.get(consumed..).unwrap_or(&[]).to_vec();
    Ok(BhavChunk {
        id,
        label: label.to_owned(),
        format: behavior.format,
        kind: behavior.kind,
        args: behavior.args,
        locals: behavior.locals,
        revision: behavior.revision,
        instructions: behavior.instructions,
        trailing,
    })
}

/// Formats a [`BhavChunk`] into canonical decoded labeled-CFG `.air` (Antics IR) source text
/// using [`LiftOptions::default`] (`strict_padding: true`), preserving `@n0:` labels and
/// `-> true: ..., false: ...` edges while decoding every clean modeled instruction so it
/// parses and lowers back to the exact same instruction stream and payload bytes.
#[must_use]
pub fn format_bhav_air(chunk: &BhavChunk) -> String {
    format_bhav_labeled_air(chunk, LiftOptions::default())
}

/// Alias for [`format_bhav_air`].
#[must_use]
pub fn format_bhav_antics(chunk: &BhavChunk) -> String {
    format_bhav_air(chunk)
}

/// Formats a [`BhavChunk`] into labeled-CFG `.air` (Antics IR) source text, keeping
/// `@n0:` labels and `-> true: ..., false: ...` edges while decoding every modeled
/// instruction according to `opts`.
///
/// With `opts.strict_padding == true`, every decoded instruction encodes back to the
/// exact original 8 operand bytes (falling back to `op 0xNNNN (...)` per instruction on
/// unmodeled opcodes, dirty padding bytes, or out-of-range operands), guaranteeing 100%
/// byte-exact BHAV round-tripping.
#[must_use]
pub fn format_bhav_labeled_air(chunk: &BhavChunk, opts: LiftOptions) -> String {
    format_bhav_labeled_air_with_arities(chunk, opts, None)
}

/// Formats a [`BhavChunk`] into labeled-CFG `.air` (Antics IR) source text using optional
/// `callee_arities` to protect trailing instruction records that may carry extended (>4-arg)
/// inline subroutine arguments when `opts.strict_padding == false` (`--relax-padding`).
///
/// Any instruction record consumed by an extended inline call (or any record following an
/// inline call whose callee arity is unknown) is decoded with `strict_padding: true` so its
/// 12 raw bytes are preserved identically.
#[must_use]
pub fn format_bhav_labeled_air_with_arities(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
) -> String {
    format_bhav_labeled_air_with_context(chunk, opts, callee_arities, None)
}

/// Formats a [`BhavChunk`] into labeled-CFG `.air` (Antics IR) source text with optional
/// `callee_arities` protection and optional in-memory [`LiftSymbols`] readability comments.
#[must_use]
pub fn format_bhav_labeled_air_with_context(
    chunk: &BhavChunk,
    opts: LiftOptions,
    callee_arities: Option<&BTreeMap<u16, usize>>,
    symbols: Option<&LiftSymbols>,
) -> String {
    let scoped = symbols.map(|s| s.for_caller(chunk.id));
    let symbols = scoped.as_deref();
    let mut out = format_bhav_header(chunk);
    let bounds = match chunk.format {
        0x8000 => Some((4usize, 0usize)),
        0x8001 => Some((
            usize::from(chunk.args).min(4),
            usize::from(chunk.locals as u8).min(4),
        )),
        0x8002 => Some((usize::from(chunk.args), usize::from(chunk.locals as u8))),
        _ => None,
    };

    // Protect instruction records whose raw bytes can be read as extended (>4) inline
    // subroutine arguments (`sims-vm/src/interpreter.rs:1548`) when relaxing padding.
    let n = chunk.instructions.len();
    let mut protected = vec![false; n];
    if !opts.strict_padding {
        for (i, ins) in chunk.instructions.iter().enumerate() {
            if ins.opcode >= 256 && ins.operands != [0xFF; 8] {
                match callee_arities.and_then(|m| m.get(&ins.opcode).copied()) {
                    Some(arity) if arity <= 4 => {}
                    Some(arity) => {
                        let extra_records = (arity * 2 - 8).div_ceil(12);
                        let end = (i + 1 + extra_records).min(n);
                        for slot in &mut protected[i + 1..end] {
                            *slot = true;
                        }
                    }
                    None => {
                        for slot in &mut protected[i + 1..n] {
                            *slot = true;
                        }
                        break;
                    }
                }
            }
        }
    }

    for (idx, ins) in chunk.instructions.iter().enumerate() {
        let _ = writeln!(out, "    @n{idx}:");
        let on_true = format_target(ins.on_true, n);
        let on_false = format_target(ins.on_false, n);
        let ins_opts = if protected[idx] {
            LiftOptions {
                strict_padding: true,
                annotate_comments: opts.annotate_comments,
            }
        } else {
            opts
        };
        let comment = if opts.annotate_comments {
            instruction_comment(ins, symbols)
        } else {
            None
        };
        if let Some((arg_bound, local_bound)) = bounds
            && let Some(decoded) =
                decode_instruction_for_labeled_air(ins, arg_bound, local_bound, ins_opts)
        {
            let _ = write!(out, "    {decoded} -> true: {on_true}, false: {on_false};");
        } else {
            let [b0, b1, b2, b3, b4, b5, b6, b7] = ins.operands;
            let _ = write!(
                out,
                "    op {:#06x} ({b0:#04x}, {b1:#04x}, {b2:#04x}, {b3:#04x}, {b4:#04x}, {b5:#04x}, {b6:#04x}, {b7:#04x}) -> true: {on_true}, false: {on_false};",
                ins.opcode
            );
        }
        if let Some(c) = comment {
            let _ = write!(out, " // {c}");
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

/// Formats a [`BhavChunk`] into raw hex-only `.air` (Antics IR) source text (`op 0xNNNN (...)`
/// for every instruction) for `--raw` inspection.
#[must_use]
pub fn format_bhav_raw_air(chunk: &BhavChunk) -> String {
    let mut out = format_bhav_header(chunk);
    for (idx, ins) in chunk.instructions.iter().enumerate() {
        let _ = writeln!(out, "    @n{idx}:");
        let on_true = format_target(ins.on_true, chunk.instructions.len());
        let on_false = format_target(ins.on_false, chunk.instructions.len());
        let [b0, b1, b2, b3, b4, b5, b6, b7] = ins.operands;
        let _ = writeln!(
            out,
            "    op {:#06x} ({b0:#04x}, {b1:#04x}, {b2:#04x}, {b3:#04x}, {b4:#04x}, {b5:#04x}, {b6:#04x}, {b7:#04x}) -> true: {on_true}, false: {on_false};",
            ins.opcode
        );
    }
    out.push_str("}\n");
    out
}

fn format_bhav_header(chunk: &BhavChunk) -> String {
    let mut out = String::new();
    let escaped_label = escape_antics_string(&chunk.label);
    let _ = write!(
        out,
        "tree {} \"{}\" (format: {:#06x}, kind: {}, args: {}, locals: {}, revision: {:#010x}",
        chunk.id, escaped_label, chunk.format, chunk.kind, chunk.args, chunk.locals, chunk.revision
    );
    if !chunk.trailing.is_empty() {
        out.push_str(", trailing: [");
        for (i, b) in chunk.trailing.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let _ = write!(out, "{b:#04x}");
        }
        out.push(']');
    }
    out.push_str(") {\n");
    out
}

fn format_target(target: u8, count: usize) -> String {
    match target {
        0xFD => "error".to_owned(),
        0xFE => "true".to_owned(),
        0xFF => "false".to_owned(),
        n if n <= 250 && usize::from(n) < count => format!("@n{n}"),
        n => format!("raw({n:#04x})"),
    }
}

fn escape_antics_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).as_bytes() {
                    let _ = write!(out, "\\x{b:02x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// Lifts a raw `BCON` chunk payload into a [`BconChunk`] IR.
pub fn lift_bcon(id: u16, label: &str, data: &[u8]) -> Result<BconChunk> {
    let values = sims_formats::execution::constants(data)?;
    let flags = *data
        .get(1)
        .ok_or_else(|| Error::new("BCON chunk missing flags byte"))?;
    let consumed = 2 + values.len() * 2;
    let trailing = data.get(consumed..).unwrap_or(&[]).to_vec();
    Ok(BconChunk {
        id,
        label: label.to_owned(),
        flags,
        values,
        trailing,
    })
}

/// Formats a [`BconChunk`] into `.antics` `bcon` syntax.
#[must_use]
pub fn format_bcon_antics(chunk: &BconChunk) -> String {
    let vals: Vec<String> = chunk.values.iter().map(ToString::to_string).collect();
    format!(
        "bcon {} \"{}\" (flags: {}) = [{}];\n",
        chunk.id,
        escape_antics_string(&chunk.label),
        chunk.flags,
        vals.join(", ")
    )
}

/// Lifts a raw `OBJD` chunk payload into an [`ObjdChunk`] IR.
pub fn lift_objd(id: u16, label: &str, data: &[u8]) -> Result<ObjdChunk> {
    let parsed = sims_formats::behavior::ObjectDefinition::parse(data)?;
    let word_count = data.len() / 2;
    let mut words = Vec::with_capacity(word_count);
    for pair in data[..word_count * 2].as_chunks::<2>().0 {
        words.push(u16::from_le_bytes(*pair));
    }
    let trailing_byte = if data.len() % 2 == 1 {
        Some(*data.last().unwrap())
    } else {
        None
    };
    Ok(ObjdChunk {
        id,
        label: label.to_owned(),
        version: parsed.version,
        words,
        trailing_byte,
    })
}

/// Lifts a raw `OBJf` chunk payload into an [`ObjfChunk`] IR.
pub fn lift_objf(id: u16, label: &str, data: &[u8]) -> Result<ObjfChunk> {
    let parsed = ObjectFunctions::parse(data)?;
    let reserved = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let consumed = 16 + parsed.entries.len() * 4;
    let trailing = data.get(consumed..).unwrap_or(&[]).to_vec();
    Ok(ObjfChunk {
        id,
        label: label.to_owned(),
        reserved,
        version: parsed.version,
        entries: parsed.entries,
        trailing,
    })
}

/// Lifts a raw `STR#`, `CTSS`, or `TTAs` chunk payload into a [`StringTableChunk`] IR,
/// preserving exact format, raw language bytes, and raw encoded text/comment bytes.
pub fn lift_string_table(
    tag: [u8; 4],
    id: u16,
    label: &str,
    data: &[u8],
) -> Result<StringTableChunk> {
    let parsed = StringTable::parse(data)?;
    let format = match parsed.format {
        Format::Pascal => StringFormat::Pascal,
        Format::Terminated => StringFormat::Terminated,
        Format::Commented => StringFormat::Commented,
        Format::Localized => StringFormat::Localized,
        Format::MacResource => StringFormat::MacResource,
    };

    let version_only_empty = format != StringFormat::MacResource && data.len() == 2;
    // Walk exact byte offsets to capture raw language bytes (e.g. 0 vs 1) and trailing bytes.
    let mut pos = match format {
        StringFormat::MacResource => 2usize,
        _ if version_only_empty => 2usize,
        _ => 4usize,
    };
    let mut entries = Vec::with_capacity(parsed.entries.len());
    for entry in &parsed.entries {
        let raw_lang = if format == StringFormat::Localized {
            let b = *data
                .get(pos)
                .ok_or_else(|| Error::new("truncated localized STR# language byte"))?;
            pos += 1;
            b
        } else {
            entry.language
        };
        match format {
            StringFormat::Pascal | StringFormat::MacResource => {
                pos += 1 + entry.raw_text.len();
            }
            StringFormat::Terminated => {
                pos += entry.raw_text.len() + 1;
            }
            StringFormat::Commented | StringFormat::Localized => {
                pos += entry.raw_text.len() + 1 + entry.raw_comment.len() + 1;
            }
        }
        entries.push(StringEntry {
            language: raw_lang,
            text: entry.text.clone(),
            comment: entry.comment.clone(),
            raw_text: Some(entry.raw_text.clone()),
            raw_comment: Some(entry.raw_comment.clone()),
        });
    }
    let trailing = data.get(pos..).unwrap_or(&[]).to_vec();

    Ok(StringTableChunk {
        tag,
        id,
        label: label.to_owned(),
        format,
        version_only_empty,
        entries,
        trailing,
    })
}

/// Lifts a raw `SLOT` chunk payload into a [`SlotChunk`] IR, any version
/// [`Slots::parse`] reads (`0..=10`, 1.91's `0x46e0de`). Version 2 keeps the
/// word it stores after each entry's kind, which 1.91 drops, so the chunk
/// encodes back to its bytes.
pub fn lift_slot(id: u16, label: &str, data: &[u8]) -> Result<SlotChunk> {
    let parsed = Slots::parse(data)?;
    let reserved = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let stride = slot_stride(parsed.version)
        .ok_or_else(|| Error::new(format!("unsupported SLOT version {}", parsed.version)))?;
    let consumed = 16 + parsed.entries.len() * stride;
    let mut dropped = Vec::new();
    if parsed.version == 2 {
        dropped = (0..parsed.entries.len())
            .map(|i| {
                let at = 16 + i * stride + 14;
                u16::from_le_bytes([data[at], data[at + 1]])
            })
            .collect();
        if dropped.iter().all(|&w| w == 0) {
            dropped.clear();
        }
    }
    let trailing = data.get(consumed..).unwrap_or(&[]).to_vec();
    Ok(SlotChunk {
        id,
        label: label.to_owned(),
        reserved,
        version: parsed.version,
        entries: parsed.entries,
        dropped,
        trailing,
    })
}

/// The bytes of one `SLOT` entry in `version` (1.91's `0x46e0de`), or
/// `None` for a version it has no layout for here.
pub(crate) fn slot_stride(version: u32) -> Option<usize> {
    Some(match version {
        0 => 12,
        1 => 14,
        2 => 16,
        3 => 30,
        4 => 34,
        5 | 6 => 54,
        7 => 58,
        8 => 62,
        9 => 66,
        10 => 70,
        _ => return None,
    })
}

/// A little-endian cursor over a chunk payload for the lifters that read
/// fields `sims_formats` does not keep.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    tag: &'static str,
}

impl<'a> Cursor<'a> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self
            .data
            .get(self.pos..self.pos + N)
            .ok_or_else(|| Error::new(format!("{} truncated at byte {}", self.tag, self.pos)))?;
        self.pos += N;
        Ok(bytes.try_into().expect("N bytes"))
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take()?))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.take()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take()?))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
}

/// Lifts a raw `DGRP` chunk payload (versions `20000..=20004`) into a
/// [`DgrpChunk`] IR, every sprite kept with its 16-bit type word.
///
/// The 16-bit versions are read as 1.91's loader reads them (`0x4078b8`): the
/// z float follows from 20001 up (`0x4079c2`), so 20002 carries one like 20001.
/// Versions `20003` and `20004` read as `0x407eca` does. A chunk with bytes past
/// its last view, or a non-finite offset, is refused.
pub fn lift_dgrp(id: u16, label: &str, data: &[u8]) -> Result<DgrpChunk> {
    let mut r = Cursor {
        data,
        pos: 0,
        tag: "DGRP",
    };
    let version = r.u16()?;
    if !(20000..=20004).contains(&version) {
        return Err(Error::new(format!("unsupported DGRP version {version}")));
    }
    let count = if version < 20003 {
        u32::from(r.u16()?)
    } else {
        r.u32()?
    };
    let mut views = Vec::new();
    for _ in 0..count {
        let (n, direction, zoom) = if version < 20003 {
            let n = u32::from(r.u16()?);
            let direction = u32::from(r.u8()?);
            (n, direction, u32::from(r.u8()?))
        } else {
            let direction = r.u32()?;
            let zoom = r.u32()?;
            (r.u32()?, direction, zoom)
        };
        let mut sprites = Vec::new();
        for _ in 0..n {
            let sprite = if version < 20003 {
                let kind = r.i16()?;
                let id = u32::from(r.u16()?);
                let frame = u32::from(r.u16()?);
                let flags = u32::from(r.u16()?);
                let x = i32::from(r.i16()?);
                let y = i32::from(r.i16()?);
                let z = if version >= 20001 { r.f32()? } else { 0.0 };
                DgrpSprite {
                    kind,
                    id,
                    frame,
                    x,
                    y,
                    flags,
                    object: [0.0, 0.0, z],
                }
            } else {
                let id = r.u32()?;
                let frame = r.u32()?;
                let x = r.i32()?;
                let y = r.i32()?;
                let z = r.f32()?;
                let flags = r.u32()?;
                let (ox, oy) = if version == 20004 {
                    (r.f32()?, r.f32()?)
                } else {
                    (0.0, 0.0)
                };
                DgrpSprite {
                    kind: LOADED_SPRITE_TYPE,
                    id,
                    frame,
                    x,
                    y,
                    flags,
                    object: [ox, oy, z],
                }
            };
            if sprite.object.iter().any(|v| !v.is_finite()) {
                return Err(Error::new("non-finite DGRP object offset"));
            }
            sprites.push(sprite);
        }
        views.push(DgrpView {
            direction,
            zoom,
            sprites,
        });
    }
    if r.pos != data.len() {
        return Err(Error::new(format!(
            "DGRP has {} bytes past its last view",
            data.len() - r.pos
        )));
    }
    Ok(DgrpChunk {
        id,
        label: label.to_owned(),
        version,
        views,
    })
}

/// Lifts a raw legacy `SPR#` chunk payload (versions `501..=506`, either byte
/// order) into a [`LegacySprChunk`] IR, through
/// `sims_formats::sprite::LegacySpriteSet` (`0x4c154e`). Each frame keeps its
/// rectangle and its raw indices; depth companions are lifted as the frames
/// they are in the file.
pub fn lift_legacy_spr(id: u16, label: &str, data: &[u8]) -> Result<LegacySprChunk> {
    let set = LegacySpriteSet::parse(data)?;
    // An identity palette reads each pixel's index back from its red byte.
    let identity = Palette((0..=255u8).map(|i| [i, 0, 0]).collect());
    let mut frames = Vec::with_capacity(set.frames.len());
    let mut total = 0usize;
    for index in 0..set.frames.len() {
        let frame = set.decode_with_palette(data, index, &identity)?;
        total = total.saturating_add(frame.rgba.len() / 4);
        if total > MAX_LEGACY_SPR_SET_PIXELS {
            return Err(Error::new("SPR# set exceeds 16 megapixels over its frames"));
        }
        let x = i16::try_from(frame.x).map_err(|_| Error::new("SPR# frame left exceeds i16"))?;
        let y = i16::try_from(frame.y).map_err(|_| Error::new("SPR# frame top exceeds i16"))?;
        let width =
            u16::try_from(frame.width).map_err(|_| Error::new("SPR# frame width exceeds u16"))?;
        let height =
            u16::try_from(frame.height).map_err(|_| Error::new("SPR# frame height exceeds u16"))?;
        let start = set.frames[index].start;
        let word = [data[start + 8], data[start + 9]];
        let flags = if set.big_endian() {
            u16::from_be_bytes(word)
        } else {
            u16::from_le_bytes(word)
        };
        let pixels = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (p[3] != 0).then_some(p[0]))
            .collect();
        frames.push(LegacySprFrame {
            x,
            y,
            width,
            height,
            flags,
            pixels,
        });
    }
    Ok(LegacySprChunk {
        id,
        label: label.to_owned(),
        version: set.version,
        default_palette: set.default_palette,
        big_endian: set.big_endian(),
        frames,
    })
}

/// Lifts a raw `TTAB` chunk payload into a [`TtabChunk`] IR, capturing exact
/// bit-width hints for compressed v9/v10 tables, and the stored motive words
/// of tables before version 6, so re-encoding is byte-for-byte identical.
pub fn lift_ttab(id: u16, label: &str, data: &[u8]) -> Result<TtabChunk> {
    // Validate with sims_formats::behavior::InteractionTable first.
    let parsed = InteractionTable::parse(data)?;
    if parsed.interactions.is_empty() {
        let trailing = data.get(4..).unwrap_or(&[]).to_vec();
        return Ok(TtabChunk {
            id,
            label: label.to_owned(),
            version: parsed.version,
            compressed: false,
            compression_byte: 0,
            interactions: Vec::new(),
            compressed_width_hints: Vec::new(),
            trailing_bits: 0,
            motive_words: Vec::new(),
            trailing,
        });
    }

    let version = parsed.version;
    if version < 6 {
        return lift_ttab_before_version_6(id, label, data, parsed);
    }
    let compression_byte = if version >= 9 { data[4] } else { 0 };
    let compressed = version >= 9 && compression_byte == 1;
    let payload_start = if version >= 9 { 5usize } else { 4usize };

    if !compressed {
        // Compute exact consumed byte count for uncompressed stream.
        let mut pos = payload_start;
        for inter in &parsed.interactions {
            // Every version from 6 has the layout 0x475f57 reads.
            // action, test, motives_len, flags, string_index, attenuation_code
            pos += 2 + 2 + 4 + 4 + 4 + 4;
            pos += 4 + 4 + 4; // attenuation, autonomy, joining_index
            pos += inter.motives.len() * 6; // minimum, delta, personality
            if version > 9 {
                pos += 4; // flags2
            }
        }
        let trailing = data.get(pos..).unwrap_or(&[]).to_vec();
        return Ok(TtabChunk {
            id,
            label: label.to_owned(),
            version,
            compressed: false,
            compression_byte,
            interactions: parsed.interactions,
            compressed_width_hints: Vec::new(),
            trailing_bits: 0,
            motive_words: Vec::new(),
            trailing,
        });
    }

    // Walk the compressed bitstream to record exact bit-width codes and trailing bits/bytes.
    let stream = &data[payload_start..];
    let mut br = BitInspector {
        data: stream,
        bit: 0,
        hints: Vec::new(),
    };
    let mut interactions = Vec::with_capacity(parsed.interactions.len());
    for _ in 0..parsed.interactions.len() {
        let action = br.read(16)? as u16;
        let test = br.read(16)? as u16;
        let motives_len = br.read(32)? as usize;
        let flags = br.read(32)?;
        let string_index = br.read(32)?;
        let attenuation_code = if version > 6 { br.read(32)? } else { 0 };
        let attenuation = f32::from_bits(br.read(32)?);
        let autonomy = br.read(32)?;
        let joining_index = br.read(32)? as i32;
        let mut motives = Vec::with_capacity(motives_len);
        for _ in 0..motives_len {
            let minimum = if version > 6 { br.read(16)? as i16 } else { 0 };
            let delta = br.read(16)? as i16;
            let personality = if version > 6 { br.read(16)? as u16 } else { 0 };
            motives.push(MotiveAdvertisement {
                minimum,
                delta,
                personality,
            });
        }
        let flags2 = if version > 9 { br.read(32)? } else { 0 };
        interactions.push(Interaction {
            action,
            test,
            string_index,
            flags,
            autonomy,
            attenuation_code,
            attenuation,
            joining_index,
            motives,
            flags2,
        });
    }
    let rem_bits = br.bit % 8;
    let trailing_bits = if rem_bits != 0 {
        let remaining = 8 - rem_bits;
        let byte = stream[br.bit / 8];
        byte & ((1u8 << remaining) - 1)
    } else {
        0
    };
    let consumed_bytes = br.bit.div_ceil(8);
    let trailing = stream.get(consumed_bytes..).unwrap_or(&[]).to_vec();

    Ok(TtabChunk {
        id,
        label: label.to_owned(),
        version,
        compressed: true,
        compression_byte,
        interactions,
        compressed_width_hints: br.hints,
        trailing_bits,
        motive_words: Vec::new(),
        trailing,
    })
}

/// Lifts a table before version 6, which `InteractionTable::parse` has read
/// as 1.91's 0x47603d does, keeping each entry's motive words as stored
/// (see [`TtabMotiveWords`]).
///
/// After the action (and from version 1 the test) and the signed motive
/// count word, each version has fixed fields of its own: none in versions 0
/// and 1; the attenuation and a dropped word in version 2; a flags word and
/// the attenuation in version 3; flags, string index, attenuation and
/// autonomy dwords in version 4; and the joining index dword as well in
/// version 5. The motive words follow: two per motive in versions 0 and 1,
/// one from version 2, none when the count is below 1.
fn lift_ttab_before_version_6(
    id: u16,
    label: &str,
    data: &[u8],
    parsed: InteractionTable,
) -> Result<TtabChunk> {
    let version = parsed.version;
    let word = |pos: usize| {
        data.get(pos..pos + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .ok_or_else(|| Error::new("truncated TTAB entry"))
    };
    let mut pos = 4;
    let mut motive_words = Vec::with_capacity(parsed.interactions.len());
    for _ in &parsed.interactions {
        pos += if version > 0 { 4 } else { 2 };
        let count = word(pos)?;
        pos += 2;
        let mut dropped = 0;
        pos += match version {
            0 | 1 => 0,
            2 => {
                dropped = word(pos + 4)? as u16;
                6
            }
            3 => 6,
            4 => 16,
            _ => 20,
        };
        let per_motive = if version < 2 { 2 } else { 1 };
        let len = usize::try_from(count).unwrap_or(0) * per_motive;
        let words = (0..len)
            .map(|k| word(pos + 2 * k))
            .collect::<Result<Vec<_>>>()?;
        pos += 2 * len;
        motive_words.push(TtabMotiveWords {
            count,
            dropped,
            words,
        });
    }
    Ok(TtabChunk {
        id,
        label: label.to_owned(),
        version,
        compressed: false,
        compression_byte: 0,
        interactions: parsed.interactions,
        compressed_width_hints: Vec::new(),
        trailing_bits: 0,
        motive_words,
        trailing: data.get(pos..).unwrap_or(&[]).to_vec(),
    })
}

struct BitInspector<'a> {
    data: &'a [u8],
    bit: usize,
    hints: Vec<u8>,
}

impl BitInspector<'_> {
    fn bits(&mut self, n: usize) -> Result<u32> {
        if n > self.data.len().saturating_mul(8).saturating_sub(self.bit) {
            return Err(Error::new("truncated compressed TTAB bitstream"));
        }
        let mut value = 0u32;
        for _ in 0..n {
            value = (value << 1) | u32::from((self.data[self.bit / 8] >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }

    fn read(&mut self, size: usize) -> Result<u32> {
        if self.bits(1)? == 0 {
            self.hints.push(255);
            return Ok(0);
        }
        let code = self.bits(2)? as usize;
        self.hints.push(code as u8);
        let width = if size == 16 {
            [5, 8, 13, 16][code]
        } else {
            [6, 11, 21, 32][code]
        };
        let value = self.bits(width)?;
        let signed = if width < 32 && value & (1 << (width - 1)) != 0 {
            value | (!0u32 << width)
        } else {
            value
        };
        Ok(if size == 16 { signed & 0xFFFF } else { signed })
    }
}
