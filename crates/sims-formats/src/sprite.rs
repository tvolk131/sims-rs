//! SPR2 decoding and an isolated-object DGRP preview, retaining straight alpha and depth.
use crate::iff::Iff;
use crate::reader::Reader;
use crate::{Error, Result};
use std::ops::{Range, RangeInclusive};
const MAX_PIXELS: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Palette(pub Vec<[u8; 3]>);
impl Palette {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        r.u32()?;
        let count = r.u32()? as usize;
        r.skip(8)?;
        if count > 256 {
            return r.fail("palette exceeds 256 colors");
        }
        r.count(count, 3)?;
        let mut colors = Vec::with_capacity(count);
        for _ in 0..count {
            colors.push(r.take(3)?.try_into().unwrap());
        }
        Ok(Self(colors))
    }
}
#[derive(Debug, Clone)]
pub struct SpriteSet {
    pub version: u32,
    pub default_palette: u32,
    pub frames: Vec<Range<usize>>,
}
impl SpriteSet {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let version = r.u32()?;
        let (count, default_palette) = match version {
            1000 => {
                let n = r.u32()?;
                let p = r.u32()?;
                (n, p)
            }
            1001 => {
                let p = r.u32()?;
                let n = r.u32()?;
                (n, p)
            }
            _ => return r.fail(format!("unsupported SPR2 version {version}")),
        };
        let count = count as usize;
        r.count(count, 4)?;
        let mut frames = Vec::with_capacity(count);
        if version == 1000 {
            let mut offsets = Vec::with_capacity(count + 1);
            for _ in 0..count {
                offsets.push(r.u32()? as usize);
            }
            offsets.push(data.len());
            for pair in offsets.windows(2) {
                if pair[0] < r.pos
                    || pair[0] > pair[1]
                    || pair[1] > data.len()
                    || pair[1] - pair[0] < 16
                {
                    return r.fail("invalid SPR2 frame offset/size");
                }
                frames.push(pair[0]..pair[1]);
            }
        } else {
            for _ in 0..count {
                let v = r.u32()?;
                if v != 1001 && v != 1000 {
                    return r.fail(format!("unsupported SPR2 frame version {v}"));
                }
                let n = r.u32()? as usize;
                let start = r.pos;
                r.skip(n)?;
                frames.push(start..r.pos);
            }
        }
        Ok(Self {
            version,
            default_palette,
            frames,
        })
    }
    pub fn decode(&self, data: &[u8], index: usize, iff: &Iff) -> Result<Frame> {
        let range = self
            .frames
            .get(index)
            .ok_or_else(|| Error::new(0, format!("SPR2 frame {index} does not exist")))?;
        let frame = data
            .get(range.clone())
            .ok_or_else(|| Error::new(range.start, "frame outside SPR2"))?;
        let mut r = Reader::new(frame);
        r.skip(8)?;
        let stored = r.u16()?;
        let palette = if self.version == 1000 || stored == 0 || stored == 0xA3A3 {
            self.default_palette
        } else {
            u32::from(stored)
        };
        let palette_id =
            u16::try_from(palette).map_err(|_| Error::new(8, "palette ID exceeds 16 bits"))?;
        let chunk = iff
            .get(b"PALT", palette_id)
            .ok_or_else(|| Error::new(8, format!("missing PALT #{palette_id}")))?;
        Frame::decode(frame, &Palette::parse(iff.data(chunk))?)
    }
}
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub flags: u32,
    pub rgba: Vec<u8>,
    pub depth: Vec<u8>,
}
impl Frame {
    pub fn decode(data: &[u8], palette: &Palette) -> Result<Self> {
        let mut r = Reader::new(data);
        let width = r.u16()? as usize;
        let height = r.u16()? as usize;
        let flags = r.u32()?;
        r.u16()?;
        r.u16()?;
        let y = i32::from(r.i16()?);
        let x = i32::from(r.i16()?);
        let pixels = width
            .checked_mul(height)
            .ok_or_else(|| Error::new(0, "sprite dimensions overflow"))?;
        if pixels > MAX_PIXELS {
            return r.fail("sprite exceeds 16 megapixel decode limit");
        }
        // Validate the entire compressed SPR2 row stream before allocating up
        // to 80 MiB of RGBA + depth buffers so malformed payloads fail fast.
        decode_spr2_rows(data, r.pos, width, height, flags, palette, None)?;
        let mut rgba = vec![0; pixels * 4];
        let mut depth = vec![255; pixels];
        decode_spr2_rows(
            data,
            r.pos,
            width,
            height,
            flags,
            palette,
            Some((&mut rgba, &mut depth)),
        )?;
        Ok(Self {
            width: width as u32,
            height: height as u32,
            x,
            y,
            flags,
            rgba,
            depth,
        })
    }
}

fn decode_spr2_rows(
    data: &[u8],
    start_pos: usize,
    width: usize,
    height: usize,
    flags: u32,
    palette: &Palette,
    mut out: Option<(&mut [u8], &mut [u8])>,
) -> Result<()> {
    let mut r = Reader::new(data);
    r.pos = start_pos;
    let mut row = 0;
    loop {
        // Some shipped frames end immediately after their final complete row.
        if r.remaining() == 0 && row == height {
            break;
        }
        let marker = r.u16()?;
        let command = marker >> 13;
        let count = (marker & 0x1FFF) as usize;
        match command {
            5 => break,
            4 => {
                if count == 0 || count > height.saturating_sub(row) {
                    return r.fail("transparent row run outside sprite");
                }
                row += count;
            }
            0 => {
                if row >= height || count < 2 {
                    return r.fail("pixel row outside sprite or invalid row size");
                }
                let row_data = r.take(count - 2)?;
                let mut line = Reader::new(row_data);
                let mut col = 0;
                while line.remaining() > 0 {
                    let run = line.u16()?;
                    let op = run >> 13;
                    let n = (run & 0x1FFF) as usize;
                    if n > width - col {
                        return r.fail("pixel run exceeds row width");
                    }
                    if !matches!(op, 1 | 2 | 3 | 6) {
                        return r.fail(format!("unknown SPR2 pixel command {op}"));
                    }
                    if op == 3 {
                        col += n;
                        continue;
                    }
                    for _ in 0..n {
                        let z = if op == 6 { 0 } else { line.u8()? };
                        let color = line.u8()? as usize;
                        let alpha = if op == 2 {
                            let a = line.u8()?;
                            if a > 31 {
                                return r.fail("SPR2 alpha exceeds 5-bit range");
                            }
                            ((u16::from(a) * 255) / 31) as u8
                        } else {
                            255
                        };
                        let rgb = palette.0.get(color).ok_or_else(|| {
                            Error::new(r.pos, format!("palette index {color} out of range"))
                        })?;
                        if let Some((rgba, depth)) = out.as_mut() {
                            let i = row * width + col;
                            rgba[i * 4..i * 4 + 3].copy_from_slice(rgb);
                            rgba[i * 4 + 3] = alpha;
                            if flags & 2 != 0 {
                                depth[i] = z;
                            }
                        }
                        col += 1;
                    }
                    if matches!(op, 2 | 6) && !n.is_multiple_of(2) {
                        line.skip(1)?;
                    }
                }
                row += 1;
            }
            _ => return r.fail(format!("unknown SPR2 row command {command}")),
        }
    }
    Ok(())
}
#[derive(Debug, Clone)]
pub struct DrawSprite {
    pub id: u32,
    pub frame: u32,
    pub x: i32,
    pub y: i32,
    pub flags: u32,
    pub object: [f32; 3],
}
#[derive(Debug, Clone)]
pub struct DrawView {
    pub direction: u32,
    pub zoom: u32,
    pub sprites: Vec<DrawSprite>,
}
/// The only sprite type the game keeps from a 16-bit DGRP (0x4079d9).
pub const LOADED_SPRITE_TYPE: i16 = -3;

#[derive(Debug, Clone)]
pub struct DrawGroup {
    pub version: u16,
    pub views: Vec<DrawView>,
}
impl DrawGroup {
    /// The chunk as the file lays it out, every sprite kept. Of the 16-bit
    /// versions, 20001 and 20002 carry the z float and 20000 does not
    /// (version `>= 20001`, 0x4079c2); the type word before each of their
    /// sprites is read and dropped.
    pub fn parse(data: &[u8]) -> Result<Self> {
        Self::read(data, false)
    }

    /// The chunk as the game loads it (0x407875). It reads the bytes as
    /// [`DrawGroup::parse`] does (0x4078b8 for the 16-bit versions, 0x407eca
    /// from 20003), but of the 16-bit versions keeps a sprite only when its
    /// type word is -3 (0x4079d9); the others are read and dropped.
    pub fn load(data: &[u8]) -> Result<Self> {
        Self::read(data, true)
    }

    fn read(data: &[u8], as_loaded: bool) -> Result<Self> {
        let mut r = Reader::new(data);
        let version = r.u16()?;
        if !(20000..=20004).contains(&version) {
            return r.fail(format!("unsupported DGRP version {version}"));
        }
        let count = if version < 20003 {
            r.u16()? as usize
        } else {
            r.u32()? as usize
        };
        let view_min = if version < 20003 { 4 } else { 12 };
        let with_z = version >= 20001;
        let sprite_min = match version {
            20000..=20002 if with_z => 16,
            20000..=20002 => 12,
            20003 => 24,
            20004 => 32,
            _ => unreachable!("validated above"),
        };
        r.count(count, view_min)?;
        let mut views = Vec::with_capacity(count);
        for _ in 0..count {
            let (n, direction, zoom) = if version < 20003 {
                let n = r.u16()? as usize;
                (n, u32::from(r.u8()?), u32::from(r.u8()?))
            } else {
                let d = r.u32()?;
                let z = r.u32()?;
                (r.u32()? as usize, d, z)
            };
            r.count(n, sprite_min)?;
            let mut sprites = Vec::with_capacity(n);
            for _ in 0..n {
                let mut kept = true;
                let (id, frame, x, y, flags, object) = if version < 20003 {
                    let kind = r.i16()?;
                    kept = !as_loaded || kind == LOADED_SPRITE_TYPE;
                    let id = u32::from(r.u16()?);
                    let frame = u32::from(r.u16()?);
                    let flags = u32::from(r.u16()?);
                    let x = i32::from(r.i16()?);
                    let y = i32::from(r.i16()?);
                    let z = if with_z { r.f32()? } else { 0.0 };
                    (id, frame, x, y, flags, [0.0, 0.0, z])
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
                    (id, frame, x, y, flags, [ox, oy, z])
                };
                if !kept {
                    continue;
                }
                if object.iter().any(|n| !n.is_finite()) {
                    return r.fail("non-finite DGRP object offset");
                }
                sprites.push(DrawSprite {
                    id,
                    frame,
                    x,
                    y,
                    flags,
                    object,
                });
            }
            views.push(DrawView {
                direction,
                zoom,
                sprites,
            });
        }
        Ok(Self { version, views })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Color,
    Alpha,
    Depth,
}
impl std::fmt::Display for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Color => "Color",
            Self::Alpha => "Alpha",
            Self::Depth => "Depth",
        })
    }
}
#[derive(Debug, Clone)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub origin: [i32; 2],
    pub rgba: Vec<u8>,
    pub depth: Vec<u8>,
    pub notes: Vec<String>,
}
impl Preview {
    pub fn channel(&self, channel: Channel, checker: bool) -> Vec<u8> {
        let mut result = self.rgba.clone();
        for (i, p) in result.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            match channel {
                Channel::Alpha => {
                    let a = p[3];
                    p.copy_from_slice(&[a, a, a, 255]);
                }
                Channel::Depth => {
                    let d = self.depth.get(i).copied().unwrap_or(255);
                    p.copy_from_slice(&[d, d, d, 255]);
                }
                Channel::Color => {
                    if checker {
                        let width = self.width as usize;
                        let (x, y) = if width > 0 {
                            (i % width, i / width)
                        } else {
                            (0, 0)
                        };
                        let bg = if (x / 8 + y / 8).is_multiple_of(2) {
                            38
                        } else {
                            48
                        };
                        let a = u32::from(p[3]);
                        for c in &mut p[..3] {
                            *c = ((u32::from(*c) * a + bg * (255 - a)) / 255) as u8;
                        }
                        p[3] = 255;
                    }
                }
            }
        }
        result
    }
}
pub fn render(iff: &Iff, view: &DrawView) -> Result<Preview> {
    let mut layers = Vec::new();
    let mut notes = Vec::new();
    let mut area = 0usize;
    for sprite in &view.sprites {
        let id =
            u16::try_from(sprite.id).map_err(|_| Error::new(0, "sprite ID exceeds 16 bits"))?;
        let chunk = iff.get(b"SPR2", id).ok_or_else(|| {
            Error::new(
                0,
                format!("missing SPR2 #{id}; SPR# fallback is not implemented"),
            )
        })?;
        let raw = iff.data(chunk);
        let frame = SpriteSet::parse(raw)?.decode(raw, sprite.frame as usize, iff)?;
        area += frame.rgba.len() / 4;
        if area > MAX_PIXELS {
            return Err(Error::new(0, "drawgroup exceeds decode budget"));
        }
        if frame.flags & 2 == 0 {
            notes.push(format!(
                "SPR2 #{id} frame {} has no depth channel",
                sprite.frame
            ));
        }
        if sprite.object != [0.0; 3] {
            notes.push(format!(
                "object offset {:?}; preview uses screen offsets, not world depth projection",
                sprite.object
            ));
        }
        let x = i64::from(sprite.x) + i64::from(frame.x);
        let y = i64::from(sprite.y) + i64::from(frame.y);
        layers.push((sprite, frame, x, y));
    }
    let min_x = layers.iter().map(|l| l.2).min().unwrap_or(0);
    let min_y = layers.iter().map(|l| l.3).min().unwrap_or(0);
    let max_x = layers
        .iter()
        .map(|l| l.2 + i64::from(l.1.width))
        .max()
        .unwrap_or(1);
    let max_y = layers
        .iter()
        .map(|l| l.3 + i64::from(l.1.height))
        .max()
        .unwrap_or(1);
    let w = max_x - min_x;
    let h = max_y - min_y;
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 || w * h > MAX_PIXELS as i64 {
        return Err(Error::new(0, "drawgroup canvas exceeds preview limits"));
    }
    let width = w as usize;
    let height = h as usize;
    let mut rgba = vec![0u8; width * height * 4];
    let mut depth = vec![255u8; width * height];
    for (sprite, frame, x, y) in layers {
        for fy in 0..frame.height as usize {
            for fx in 0..frame.width as usize {
                let sx = if sprite.flags & 1 != 0 {
                    frame.width as usize - 1 - fx
                } else {
                    fx
                };
                let source = fy * frame.width as usize + sx;
                let a = u32::from(frame.rgba[source * 4 + 3]);
                if a == 0 {
                    continue;
                }
                let dst = (y - min_y) as usize * width + fy * width + (x - min_x) as usize + fx;
                if frame.flags & 2 != 0
                    && rgba[dst * 4 + 3] != 0
                    && frame.depth[source] > depth[dst]
                {
                    continue;
                }
                let da = u32::from(rgba[dst * 4 + 3]);
                let alpha = a + da * (255 - a) / 255;
                for c in 0..3 {
                    rgba[dst * 4 + c] = ((u32::from(frame.rgba[source * 4 + c]) * a
                        + u32::from(rgba[dst * 4 + c]) * da * (255 - a) / 255)
                        / alpha) as u8;
                }
                rgba[dst * 4 + 3] = alpha as u8;
                depth[dst] = frame.depth[source];
            }
        }
    }
    Ok(Preview {
        width: width as u32,
        height: height as u32,
        origin: [min_x as i32, min_y as i32],
        rgba,
        depth,
        notes,
    })
}

/// SPR# directories and paletted RLE images, including original wall coverings.
///
/// The game reads versions 501 to 506 (0x4c154e). Every version shares one
/// frame encoding; the game copies each frame's bytes as they are
/// (0x4c18e3). The version sets two things:
///
/// - Below 502 the directory has no palette word: the offsets follow the
///   count, and the game draws with its own default palette (0x4c158b,
///   0x4c1921). [`LegacySpriteSet::palette_id`] is then `None`.
/// - 501 and 503 keep their second half of frames as depth companions of
///   the first, and 506 splits its frames in five, the second fifth being
///   the depth companions (0x4c1607..0x4c1702). See
///   [`LegacySpriteSet::colour_frames`] and [`LegacySpriteSet::depth_frame`].
#[derive(Debug, Clone)]
pub struct LegacySpriteSet {
    pub version: u32,
    pub default_palette: u32,
    pub frames: Vec<Range<usize>>,
    big_endian: bool,
}
/// The resource flag whose absence makes the original byte-swap a
/// resource as it loads it (0x41d3a7: `[entry+4] >> 4`, inverted, bit 0).
pub const CONVERTED_FLAG: u16 = 0x10;

impl LegacySpriteSet {
    /// A set read without its resource's flags: its byte order guessed from
    /// its version word, which must be 501 to 506 in one order or the other.
    /// Every shipped set's word agrees with its flags; [`LegacySpriteSet::load`]
    /// reads a set as the game does.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let word = Reader::new(data).u32()?;
        let big_endian = match word {
            501..=506 => false,
            _ if matches!(word.swap_bytes(), 501..=506) => true,
            _ => return Reader::new(data).fail("unsupported legacy SPR# version"),
        };
        Self::read(data, big_endian, 501..=506)
    }

    /// A set as the game loads it, given its resource's flags
    /// ([`crate::iff::Iff::resource_flags`]: the resource map entry's when
    /// the map is used, else the chunk header's).
    ///
    /// - The byte order comes from the flags, not the version word: the
    ///   resource get (0x41d2fb) runs the `SPR#` swap callback (0x4c8f63,
    ///   passed by the sprite cache at 0x4c8e5a) when [`CONVERTED_FLAG`] is
    ///   clear (0x41d3a7), so such a set is big-endian. The callback swaps
    ///   the version, count, palette word (from 502), offsets and each
    ///   frame's rectangle (0x47300b); the word after the rectangle and the
    ///   row bytes are never swapped.
    /// - The version is read signed in that order. The loader (0x4c154e)
    ///   rejects none: below 502 there is no palette word, and only 501,
    ///   503 and 506 have depth companions. Below 500 the cache reports no
    ///   frames (0x4c8deb), and above 999 the draw sends the set to the
    ///   `SPR2` drawer (0x4c1a0c); both are refused here.
    pub fn load(data: &[u8], resource_flags: u16) -> Result<Self> {
        Self::read(data, resource_flags & CONVERTED_FLAG == 0, 500..=999)
    }

    fn read(data: &[u8], big_endian: bool, versions: RangeInclusive<u32>) -> Result<Self> {
        let mut r = Reader::new(data);
        let read = |r: &mut Reader<'_>| if big_endian { r.be32() } else { r.u32() };
        let version = read(&mut r)?;
        if !versions.contains(&version) {
            return r.fail(format!(
                "unsupported legacy SPR# version {}",
                version.cast_signed()
            ));
        }
        let count = read(&mut r)? as usize;
        let default_palette = if version < 502 {
            u32::MAX
        } else {
            read(&mut r)?
        };
        if count > 4096 {
            return r.fail("legacy sprite frame count exceeds limit");
        }
        r.count(count, 4)?;
        let mut offsets = Vec::with_capacity(count + 1);
        for _ in 0..count {
            offsets.push(read(&mut r)? as usize);
        }
        offsets.push(data.len());
        let mut frames = Vec::with_capacity(count);
        for pair in offsets.windows(2) {
            if pair[0] < r.pos
                || pair[0] >= pair[1]
                || pair[1] > data.len()
                || pair[1] - pair[0] < 8
            {
                return r.fail("invalid legacy sprite frame range");
            }
            frames.push(pair[0]..pair[1]);
        }
        Ok(Self {
            version,
            default_palette,
            frames,
            big_endian,
        })
    }
    /// The PALT chunk this set names, or None when the drawing code supplies
    /// the palette (wall masks store 0xFFFFFFFF; version 501 has no word).
    pub fn palette_id(&self) -> Option<u16> {
        u16::try_from(self.default_palette).ok()
    }

    /// Whether the game draws the set with its global palette instead of a
    /// `PALT` (0x4c158b..0x4c15d5): a version below 502, which has no
    /// palette word, or a negative word. That palette is
    /// `GameData/GlobalCLUT.pal`, read once at start-up (0x4140b2..0x4140d8,
    /// 0x4b9100). Any other word names the `PALT`, and a missing one fails
    /// the load (0x4b8c4e, 0x4c15c5).
    pub fn uses_global_palette(&self) -> bool {
        self.version < 502 || self.default_palette.cast_signed() < 0
    }

    /// Whether the chunk's words are big-endian.
    pub fn big_endian(&self) -> bool {
        self.big_endian
    }

    /// How many frames the game draws as colour (0x4c154e): half the
    /// frames of 501 and 503 and a fifth of 506's, cut toward zero, and
    /// all of any other version's.
    pub fn colour_frames(&self) -> usize {
        let n = self.frames.len();
        match self.version {
            501 | 503 => n / 2,
            506 => n / 5,
            _ => n,
        }
    }

    /// The frame holding colour frame `index`'s depth companion, which
    /// 501, 503 and 506 have (0x4c19c8): the frame [`colour_frames`]
    /// after it.
    ///
    /// [`colour_frames`]: LegacySpriteSet::colour_frames
    pub fn depth_frame(&self, index: usize) -> Option<usize> {
        let colour = self.colour_frames();
        (matches!(self.version, 501 | 503 | 506) && index < colour).then(|| colour + index)
    }

    /// Colour frame `index` as the game's object draw sees it (0x4c7213).
    /// With a depth companion (0x4c72a0) the frame's depth bytes are the
    /// companion's raw bytes, row by row from its top left, 255 where it
    /// has none; `flags` then holds 2, the bit an SPR2 frame with depth
    /// sets. A pixel whose depth byte is 255 is made transparent, as the
    /// depth blitters draw nothing there (0x4ca62e). Errs for an index past
    /// [`colour_frames`], which the game would read past its frame table
    /// for.
    ///
    /// [`colour_frames`]: LegacySpriteSet::colour_frames
    pub fn decode_drawn(&self, data: &[u8], index: usize, palette: &Palette) -> Result<Frame> {
        if index >= self.colour_frames() {
            return Err(Error::new(
                0,
                format!("SPR# colour frame {index} does not exist"),
            ));
        }
        let mut frame = self.decode_with_palette(data, index, palette)?;
        let Some(companion) = self.depth_frame(index) else {
            return Ok(frame);
        };
        let range = &self.frames[companion];
        let bytes = data
            .get(range.clone())
            .ok_or_else(|| Error::new(range.start, "frame outside SPR#"))?;
        let (width, height, depth) = crate::legacy_sprite::decode_indices(bytes, self.big_endian)?;
        let colour_width = frame.width as usize;
        for (y, row) in frame.depth.chunks_mut(colour_width.max(1)).enumerate() {
            if y >= height {
                break;
            }
            let n = width.min(colour_width);
            row[..n].copy_from_slice(&depth[y * width..y * width + n]);
        }
        for (pixel, &d) in frame
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&frame.depth)
        {
            if d == 255 {
                pixel[3] = 0;
            }
        }
        frame.flags |= 2;
        Ok(frame)
    }
    /// Decodes a frame with the palette the set names. Sets without one
    /// must use `decode_with_palette`.
    pub fn decode(&self, data: &[u8], index: usize, iff: &Iff) -> Result<Frame> {
        let id = self
            .palette_id()
            .ok_or_else(|| Error::new(8, "SPR# names no palette; the caller supplies one"))?;
        let c = iff
            .get(b"PALT", id)
            .ok_or_else(|| Error::new(8, format!("missing PALT #{id}")))?;
        self.decode_with_palette(data, index, &Palette::parse(iff.data(c))?)
    }
    pub fn decode_with_palette(
        &self,
        data: &[u8],
        index: usize,
        palette: &Palette,
    ) -> Result<Frame> {
        let range = self
            .frames
            .get(index)
            .ok_or_else(|| Error::new(0, format!("SPR# frame {index} does not exist")))?;
        let frame = data
            .get(range.clone())
            .ok_or_else(|| Error::new(range.start, "frame outside SPR#"))?;
        crate::legacy_sprite::decode_frame(frame, self.big_endian, palette)
    }
}

#[cfg(test)]
mod legacy_tests {
    use super::*;
    #[test]
    fn legacy_directory_preserves_big_endian_frame_ranges_and_checks_bounds() {
        let mut bytes = Vec::new();
        for n in [502u32, 2, 9, 20, 28] {
            bytes.extend_from_slice(&n.to_be_bytes());
        }
        bytes.resize(36, 0);
        let set = LegacySpriteSet::parse(&bytes).unwrap();
        assert_eq!(set.default_palette, 9);
        assert_eq!(set.frames, vec![20..28, 28..36]);
        for (offset, value) in [(12, 16u32), (16, 19), (16, 35), (16, 37)] {
            let mut bad = bytes.clone();
            bad[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
            assert!(LegacySpriteSet::parse(&bad).is_err());
        }
        for length in 0..20 {
            assert!(LegacySpriteSet::parse(&bytes[..length]).is_err());
        }
    }

    #[test]
    fn versions_501_to_506_in_either_byte_order_share_the_directory() {
        for version in 500u32..=507 {
            for big_endian in [false, true] {
                let mut bytes = Vec::new();
                // 501 has no palette word (0x4c158b): its offset follows
                // the count.
                let words: &[u32] = if version == 501 {
                    &[version, 1, 12]
                } else {
                    &[version, 1, 0xFFFF_FFFF, 16]
                };
                for &n in words {
                    let word = if big_endian {
                        n.to_be_bytes()
                    } else {
                        n.to_le_bytes()
                    };
                    bytes.extend_from_slice(&word);
                }
                bytes.resize(24, 0);
                let set = LegacySpriteSet::parse(&bytes);
                assert_eq!(set.is_ok(), (501..=506).contains(&version), "{version}");
                if let Ok(set) = set {
                    assert_eq!(set.version, version);
                    assert_eq!(set.big_endian(), big_endian);
                    assert_eq!(set.palette_id(), None);
                    assert_eq!(set.frames[0].start, if version == 501 { 12 } else { 16 });
                }
            }
        }
    }

    /// A set of `version` whose frames are `frames`, little-endian, naming
    /// palette 7 (501 names none).
    fn set_bytes(version: u32, frames: &[Vec<u8>]) -> Vec<u8> {
        let mut words = vec![version, frames.len() as u32];
        if version != 501 {
            words.push(7);
        }
        let mut at = (words.len() + frames.len()) * 4;
        for f in frames {
            words.push(at as u32);
            at += f.len();
        }
        let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        for f in frames {
            bytes.extend_from_slice(f);
        }
        bytes
    }

    /// A one-row frame `width` wide from (0, 0), the row's pixel commands
    /// given.
    fn frame_bytes(width: i16, commands: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for w in [0i16, 0, 1, width, 0] {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes.extend_from_slice(&[4, (commands.len() + 2) as u8]);
        bytes.extend_from_slice(commands);
        bytes.extend_from_slice(&[5, 0]);
        bytes
    }

    #[test]
    fn colour_frames_and_depth_companions_follow_the_version() {
        let frames = vec![frame_bytes(1, &[2, 1, 0, 0]); 10];
        for (version, colour, depth) in [
            (501, 5, Some(5)),
            (502, 10, None),
            (503, 5, Some(5)),
            (504, 10, None),
            (505, 10, None),
            (506, 2, Some(2)),
        ] {
            let set = LegacySpriteSet::parse(&set_bytes(version, &frames)).unwrap();
            assert_eq!(set.colour_frames(), colour, "{version}");
            assert_eq!(set.depth_frame(0), depth, "{version}");
            assert_eq!(set.depth_frame(1), depth.map(|d| d + 1), "{version}");
            // Past the colour frames there is no companion.
            assert_eq!(set.depth_frame(colour), None, "{version}");
        }
        // An odd count leaves the last frame out (n / 2 cut toward zero).
        let set = LegacySpriteSet::parse(&set_bytes(503, &frames[..3])).unwrap();
        assert_eq!(set.colour_frames(), 1);
        assert_eq!(set.depth_frame(0), Some(1));
    }

    /// A set laid out by hand: version, count, the palette word when the
    /// version has one (from 502), offsets and one-row frames, every word
    /// and rectangle in the given byte order.
    fn ordered_set(version: u32, frames: usize, big_endian: bool) -> Vec<u8> {
        let word = |n: u32| {
            if big_endian {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let half = |n: i16| {
            if big_endian {
                n.to_be_bytes()
            } else {
                n.to_le_bytes()
            }
        };
        let mut frame = Vec::new();
        for w in [0i16, 0, 1, 2] {
            frame.extend_from_slice(&half(w));
        }
        frame.extend_from_slice(&[0, 0, 4, 6, 3, 2, 9, 8, 5, 0]);
        let mut words = vec![version, frames as u32];
        if version >= 502 {
            words.push(7);
        }
        let start = (words.len() + frames) * 4;
        words.extend((0..frames).map(|i| (start + i * frame.len()) as u32));
        let mut bytes: Vec<u8> = words.into_iter().flat_map(word).collect();
        for _ in 0..frames {
            bytes.extend_from_slice(&frame);
        }
        bytes
    }

    #[test]
    fn a_loaded_set_takes_its_byte_order_from_the_converted_flag() {
        let palette = Palette((0..=255u8).map(|i| [i, 0, 0]).collect());
        for big_endian in [false, true] {
            let data = ordered_set(503, 2, big_endian);
            let flags = if big_endian { 0 } else { CONVERTED_FLAG };
            let set = LegacySpriteSet::load(&data, flags | 0x0100).unwrap();
            assert_eq!(set.version, 503);
            assert_eq!(set.big_endian(), big_endian);
            assert_eq!(set.palette_id(), Some(7));
            let frame = set.decode_with_palette(&data, 0, &palette).unwrap();
            assert_eq!((frame.width, frame.height), (2, 1));
            assert_eq!(frame.rgba, [9, 0, 0, 255, 8, 0, 0, 255]);
            // The other flag swaps the version into a word past 999.
            assert!(LegacySpriteSet::load(&data, flags ^ CONVERTED_FLAG).is_err());
        }
        // A 502 set marked converted but stored big-endian is refused.
        let data = ordered_set(502, 1, true);
        assert!(LegacySpriteSet::parse(&data).is_ok());
        assert!(LegacySpriteSet::load(&data, CONVERTED_FLAG).is_err());
    }

    #[test]
    fn a_loaded_set_takes_any_version_from_500_to_999() {
        // 0x4c154e rejects no version: 500 has no palette word and no
        // companions, 507 to 999 read as 502 does.
        for (version, palette) in [(500, None), (501, None), (507, Some(7)), (999, Some(7))] {
            let data = ordered_set(version, 4, false);
            let set = LegacySpriteSet::load(&data, CONVERTED_FLAG).unwrap();
            assert_eq!(set.palette_id(), palette, "{version}");
            assert_eq!(set.uses_global_palette(), palette.is_none(), "{version}");
            let companions = version == 501;
            assert_eq!(set.colour_frames(), if companions { 2 } else { 4 });
            assert_eq!(set.depth_frame(0).is_some(), companions, "{version}");
            // Without the flags only 501 to 506 are known.
            assert_eq!(LegacySpriteSet::parse(&data).is_ok(), version == 501);
        }
        // Below 500 the cache has no frames (0x4c8deb); past 999 the draw
        // takes the set for an SPR2 (0x4c1a0c).
        for version in [499, 1000, u32::MAX] {
            let data = ordered_set(version, 1, false);
            assert!(LegacySpriteSet::load(&data, CONVERTED_FLAG).is_err());
        }
    }

    #[test]
    fn a_negative_palette_word_takes_the_global_palette() {
        // 0x4c15b1: a negative word, like a version below 502, draws with
        // the global palette; any other word names a PALT, even one past
        // 16 bits, which then fails to load.
        for (word, global, id) in [
            (u32::MAX, true, None),
            (0x8000_0000, true, None),
            (0, false, Some(0)),
            (0x1_0000, false, None),
        ] {
            let mut data = ordered_set(502, 1, false);
            data[8..12].copy_from_slice(&word.to_le_bytes());
            let set = LegacySpriteSet::load(&data, CONVERTED_FLAG).unwrap();
            assert_eq!(set.uses_global_palette(), global, "{word:#x}");
            assert_eq!(set.palette_id(), id, "{word:#x}");
        }
    }

    #[test]
    fn a_bad_palette_index_is_reported_before_a_later_bad_row() {
        // Row 0 names index 5 of a 1-colour palette; row 1 is not a row
        // command. The check pass meets the index first.
        let mut frame = Vec::new();
        for w in [0i16, 0, 2, 1, 0] {
            frame.extend_from_slice(&w.to_le_bytes());
        }
        frame.extend_from_slice(&[4, 6, 3, 1, 5, 0, 7, 0]);
        let data = set_bytes(502, &[frame]);
        let set = LegacySpriteSet::parse(&data).unwrap();
        let palette = Palette(vec![[0; 3]]);
        let error = set.decode_with_palette(&data, 0, &palette).unwrap_err();
        assert!(error.to_string().contains("palette index 5"), "{error}");
    }

    #[test]
    fn a_drawn_frame_carries_its_depth_companion() {
        let palette = Palette((0..=255u8).map(|i| [i, 0, 0]).collect());
        // Colour: two literal pixels 10 and 11. Depth: the first pixel
        // skipped (left 255), the second 150, and a third past the colour
        // width that is cut.
        let colour = frame_bytes(2, &[3, 2, 10, 11]);
        let depth = frame_bytes(3, &[1, 1, 3, 2, 150, 160]);
        let data = set_bytes(503, &[colour.clone(), depth]);
        let set = LegacySpriteSet::parse(&data).unwrap();
        let frame = set.decode_drawn(&data, 0, &palette).unwrap();
        assert_eq!(frame.flags & 2, 2);
        assert_eq!(frame.depth, [255, 150]);
        // The pixel with no depth draws nothing (0x4ca62e skips 0xff).
        assert_eq!(frame.rgba, [10, 0, 0, 0, 11, 0, 0, 255]);
        // The companion itself is not a frame the game draws.
        assert!(set.decode_drawn(&data, 1, &palette).is_err());
        // Without a companion (502) the frame is colour only.
        let data = set_bytes(502, &[colour.clone(), colour]);
        let set = LegacySpriteSet::parse(&data).unwrap();
        let frame = set.decode_drawn(&data, 1, &palette).unwrap();
        assert_eq!(frame.flags & 2, 0);
        assert_eq!(frame.depth, [255, 255]);
    }

    /// An old-layout DGRP (20000 to 20002): one view, direction 1 at zoom
    /// 3, of sprites (type, id, z); z written only when `with_z`.
    fn old_group(version: u16, with_z: bool, sprites: &[(i16, u16, f32)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&(sprites.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&[1, 3]);
        for &(kind, id, z) in sprites {
            for w in [kind, id as i16, 2, 0, -4, 6] {
                bytes.extend_from_slice(&w.to_le_bytes());
            }
            if with_z {
                bytes.extend_from_slice(&z.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn a_loaded_group_keeps_only_type_minus_three_sprites() {
        // 0x4079d9 keeps a sprite only when its type word is -3.
        let data = old_group(20001, true, &[(-3, 5, 1.5), (-5, 0, 0.0), (0, 9, 2.0)]);
        let loaded = DrawGroup::load(&data).unwrap();
        let ids: Vec<u32> = loaded.views[0].sprites.iter().map(|s| s.id).collect();
        assert_eq!(ids, [5]);
        assert_eq!(loaded.views[0].sprites[0].object, [0.0, 0.0, 1.5]);
        assert_eq!(loaded.views[0].sprites[0].frame, 2);
        assert_eq!(loaded.views[0].sprites[0].x, -4);
        // The file layout keeps them all.
        assert_eq!(DrawGroup::parse(&data).unwrap().views[0].sprites.len(), 3);
        // 20000 has no z; the filter is the same.
        let data = old_group(20000, false, &[(-5, 0, 0.0), (-3, 7, 0.0)]);
        let ids: Vec<u32> = DrawGroup::load(&data).unwrap().views[0]
            .sprites
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, [7]);
    }

    #[test]
    fn a_20002_group_reads_z_like_20001_in_both_readers() {
        // 0x4079c2 reads the float z from 20001 up, so a 20001 or 20002
        // sprite is 16 bytes and a 20000 sprite 12.
        for version in [20001, 20002] {
            let data = old_group(version, true, &[(-3, 5, 3.0), (0, 6, 4.0)]);
            let z = |group: DrawGroup| -> Vec<f32> {
                group.views[0].sprites.iter().map(|s| s.object[2]).collect()
            };
            assert_eq!(z(DrawGroup::load(&data).unwrap()), [3.0], "{version}");
            // The file layout keeps the type 0 sprite too.
            assert_eq!(z(DrawGroup::parse(&data).unwrap()), [3.0, 4.0], "{version}");
            // A 12-byte sprite is too short for this version.
            let short = old_group(version, false, &[(-3, 5, 0.0)]);
            assert!(DrawGroup::parse(&short).is_err(), "{version}");
            assert!(DrawGroup::load(&short).is_err(), "{version}");
        }
        let data = old_group(20000, false, &[(-3, 5, 0.0), (0, 6, 0.0)]);
        let parsed = DrawGroup::parse(&data).unwrap();
        assert_eq!(parsed.views[0].sprites.len(), 2);
        assert!(parsed.views[0].sprites.iter().all(|s| s.object == [0.0; 3]));
        // A 20000 sprite has no z: four bytes after it are left unread.
        let long = old_group(20000, true, &[(-3, 5, 1.0)]);
        assert_eq!(DrawGroup::parse(&long).unwrap().views[0].sprites.len(), 1);
    }
}
