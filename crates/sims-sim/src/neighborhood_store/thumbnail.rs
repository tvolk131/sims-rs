//! Lot thumbnails: the surface, its versioned records, and their encoding and checks.

use super::*;

/// 4-byte magic prefix for framed [`StoredLotThumbnail`] rows.
const LOT_THUMBNAIL_MAGIC: [u8; 4] = *b"THMB";

/// Domain separator for [`StoredLotThumbnail`] outer SHA-256 checksums.
const LOT_THUMBNAIL_HASH_DOMAIN: &[u8] = b"sims-sim:lot-thumbnail:v1";

/// Length of the fixed lot-thumbnail envelope header (magic + version + SHA-256).
const LOT_THUMBNAIL_HEADER_LEN: usize = 4 + 4 + 32;

/// Earliest supported [`StoredLotThumbnail`] wire format version.
pub const LOT_THUMBNAIL_MIN_FORMAT: u32 = 1;

/// Current [`StoredLotThumbnail`] wire format version (V2: deflate-compressed
/// raw little-endian RGB565 pixels without postcard varint bloat).
pub const LOT_THUMBNAIL_FORMAT: u32 = 2;

/// Maximum width or height accepted for a persisted lot map thumbnail surface
/// (matching `sims-render`'s `MAX_LOT_CELL_DIM`).
pub const MAX_LOT_THUMBNAIL_DIM: u32 = 1024;

/// Maximum pixel count accepted for a single persisted lot map thumbnail surface.
pub const MAX_LOT_THUMBNAIL_PIXELS: usize = 1024 * 1024;

/// Base maximum encoded byte length (excluding `neighborhood_id.len()`) accepted
/// for a single lot thumbnail row before hashing or deserializing (header +
/// metadata + up to 2 surfaces × `1024 × 1024` varint-encoded `u16`s at <= 3
/// bytes each).
pub const MAX_LOT_THUMBNAIL_ENCODED_BYTES: usize =
    LOT_THUMBNAIL_HEADER_LEN + 8 * 1024 + 2 * 3 * MAX_LOT_THUMBNAIL_PIXELS;

/// Default aggregate decoded RGB565 pixel-buffer memory budget enforced by
/// [`NeighborhoodStore::load_lot_thumbnails`] (32 MiB). Callers needing to
/// inspect subsets of large neighborhoods should use
/// [`NeighborhoodStore::load_lot_thumbnails_for`] or
/// [`NeighborhoodStore::load_lot_thumbnail`].
pub const DEFAULT_LOT_THUMBNAILS_MAX_BYTES: usize = 32 * 1024 * 1024;

fn checked_thumbnail_pixel_count(width: u32, height: u32) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(Error::Store(
            "lot thumbnail surface dimensions must be non-zero".into(),
        ));
    }
    if width > MAX_LOT_THUMBNAIL_DIM || height > MAX_LOT_THUMBNAIL_DIM {
        return Err(Error::Store(format!(
            "lot thumbnail dimensions {width}x{height} exceed maximum {MAX_LOT_THUMBNAIL_DIM}x{MAX_LOT_THUMBNAIL_DIM}"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| Error::Store("lot thumbnail pixel count overflows".into()))?;
    if expected > MAX_LOT_THUMBNAIL_PIXELS {
        return Err(Error::Store(format!(
            "lot thumbnail pixel count {expected} exceeds maximum {MAX_LOT_THUMBNAIL_PIXELS}"
        )));
    }
    Ok(expected)
}

/// A bounded 16-bit RGB565 surface for a persisted neighborhood map lot
/// thumbnail (`0xf81f` is the native magenta color key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThumbnailSurface565 {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u16>,
}

struct ExactThumbnailPixelsSeed {
    expected: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for ExactThumbnailPixelsSeed {
    type Value = Vec<u16>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct ExactThumbnailPixelsVisitor {
            expected: usize,
        }

        impl<'de> serde::de::Visitor<'de> for ExactThumbnailPixelsVisitor {
            type Value = Vec<u16>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    f,
                    "a sequence of exactly {} RGB565 u16 pixels",
                    self.expected
                )
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                if let Some(hint) = seq.size_hint()
                    && hint != self.expected
                {
                    return Err(serde::de::Error::custom(format!(
                        "lot thumbnail pixel count {hint} does not match expected {}",
                        self.expected
                    )));
                }
                let mut out = Vec::with_capacity(self.expected);
                for i in 0..self.expected {
                    let Some(px) = seq.next_element::<u16>()? else {
                        return Err(serde::de::Error::invalid_length(i, &self));
                    };
                    out.push(px);
                }
                if seq.next_element::<u16>()?.is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "lot thumbnail pixel count exceeds expected {}",
                        self.expected
                    )));
                }
                Ok(out)
            }
        }

        deserializer.deserialize_seq(ExactThumbnailPixelsVisitor {
            expected: self.expected,
        })
    }
}

impl<'de> Deserialize<'de> for ThumbnailSurface565 {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct SurfaceVisitor;

        impl<'de> serde::de::Visitor<'de> for SurfaceVisitor {
            type Value = ThumbnailSurface565;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("ThumbnailSurface565 { width, height, pixels }")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let width: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let height: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let expected = checked_thumbnail_pixel_count(width, height)
                    .map_err(serde::de::Error::custom)?;
                let pixels = seq
                    .next_element_seed(ExactThumbnailPixelsSeed { expected })?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                Ok(ThumbnailSurface565 {
                    width,
                    height,
                    pixels,
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                struct BoundedPixelsSeed;
                impl<'de> serde::de::DeserializeSeed<'de> for BoundedPixelsSeed {
                    type Value = Vec<u16>;
                    fn deserialize<D: serde::Deserializer<'de>>(
                        self,
                        deserializer: D,
                    ) -> std::result::Result<Self::Value, D::Error> {
                        struct V;
                        impl<'de> serde::de::Visitor<'de> for V {
                            type Value = Vec<u16>;
                            fn expecting(
                                &self,
                                f: &mut std::fmt::Formatter<'_>,
                            ) -> std::fmt::Result {
                                write!(f, "at most {MAX_LOT_THUMBNAIL_PIXELS} RGB565 u16 pixels")
                            }
                            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                                self,
                                mut seq: A,
                            ) -> std::result::Result<Self::Value, A::Error>
                            {
                                if let Some(hint) = seq.size_hint()
                                    && hint > MAX_LOT_THUMBNAIL_PIXELS
                                {
                                    return Err(serde::de::Error::custom(format!(
                                        "lot thumbnail pixel count {hint} exceeds maximum {MAX_LOT_THUMBNAIL_PIXELS}"
                                    )));
                                }
                                let cap = seq
                                    .size_hint()
                                    .map_or(0, |h| h.min(MAX_LOT_THUMBNAIL_PIXELS));
                                let mut out = Vec::with_capacity(cap);
                                while let Some(px) = seq.next_element::<u16>()? {
                                    if out.len() >= MAX_LOT_THUMBNAIL_PIXELS {
                                        return Err(serde::de::Error::custom(format!(
                                            "lot thumbnail pixel count exceeds maximum {MAX_LOT_THUMBNAIL_PIXELS}"
                                        )));
                                    }
                                    out.push(px);
                                }
                                Ok(out)
                            }
                        }
                        deserializer.deserialize_seq(V)
                    }
                }

                let mut width: Option<u32> = None;
                let mut height: Option<u32> = None;
                let mut pixels: Option<Vec<u16>> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "width" => {
                            if width.is_some() {
                                return Err(serde::de::Error::duplicate_field("width"));
                            }
                            width = Some(map.next_value()?);
                        }
                        "height" => {
                            if height.is_some() {
                                return Err(serde::de::Error::duplicate_field("height"));
                            }
                            height = Some(map.next_value()?);
                        }
                        "pixels" => {
                            if pixels.is_some() {
                                return Err(serde::de::Error::duplicate_field("pixels"));
                            }
                            if let (Some(w), Some(h)) = (width, height) {
                                let expected = checked_thumbnail_pixel_count(w, h)
                                    .map_err(serde::de::Error::custom)?;
                                pixels = Some(
                                    map.next_value_seed(ExactThumbnailPixelsSeed { expected })?,
                                );
                            } else {
                                pixels = Some(map.next_value_seed(BoundedPixelsSeed)?);
                            }
                        }
                        _ => {
                            let _: serde::de::IgnoredAny = map.next_value()?;
                        }
                    }
                }
                let width = width.ok_or_else(|| serde::de::Error::missing_field("width"))?;
                let height = height.ok_or_else(|| serde::de::Error::missing_field("height"))?;
                let pixels = pixels.ok_or_else(|| serde::de::Error::missing_field("pixels"))?;
                ThumbnailSurface565::new(width, height, pixels).map_err(serde::de::Error::custom)
            }
        }

        deserializer.deserialize_struct(
            "ThumbnailSurface565",
            &["width", "height", "pixels"],
            SurfaceVisitor,
        )
    }
}

impl ThumbnailSurface565 {
    /// Constructs a validated RGB565 thumbnail surface.
    pub fn new(width: u32, height: u32, pixels: Vec<u16>) -> Result<Self> {
        let surface = Self {
            width,
            height,
            pixels,
        };
        surface.validate()?;
        Ok(surface)
    }

    /// Size of the decoded RGB565 pixel buffer in bytes (`pixels.len() * 2`).
    #[must_use]
    pub fn pixel_bytes(&self) -> usize {
        self.pixels.len().saturating_mul(2)
    }

    /// Validates non-zero bounded dimensions and exact pixel count.
    pub fn validate(&self) -> Result<()> {
        let expected = checked_thumbnail_pixel_count(self.width, self.height)?;
        if self.pixels.len() != expected {
            return Err(Error::Store(format!(
                "lot thumbnail pixel count {} does not match {}x{} ({expected})",
                self.pixels.len(),
                self.width,
                self.height
            )));
        }
        Ok(())
    }
}

/// Persisted custom neighborhood map thumbnail for one lot (`normal` cell and
/// optional `roofs_off` cell), matching `cWinLot`'s two 5-6-5 thumbnail planes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredLotThumbnail {
    pub normal: ThumbnailSurface565,
    pub roofs_off: Option<ThumbnailSurface565>,
}

impl StoredLotThumbnail {
    /// Validates both the required `normal` surface and optional `roofs_off`
    /// surface.
    pub fn validate(&self) -> Result<()> {
        self.normal.validate()?;
        if let Some(roofs_off) = &self.roofs_off {
            roofs_off.validate()?;
        }
        Ok(())
    }

    /// Combined decoded RGB565 pixel-buffer size in bytes across `normal` and
    /// optional `roofs_off`.
    #[must_use]
    pub fn pixel_bytes(&self) -> usize {
        self.normal.pixel_bytes().saturating_add(
            self.roofs_off
                .as_ref()
                .map_or(0, ThumbnailSurface565::pixel_bytes),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct LotThumbnailRecordV1 {
    neighborhood_id: String,
    lot_id: u32,
    normal: ThumbnailSurface565,
    roofs_off: Option<ThumbnailSurface565>,
}

/// V2 compact thumbnail surface: raw little-endian RGB565 pixel bytes
/// compressed with `flate2::Compression::fast()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ThumbnailSurface565V2 {
    width: u32,
    height: u32,
    deflated_rgb565_le: Vec<u8>,
}

impl ThumbnailSurface565V2 {
    fn from_surface(surface: &ThumbnailSurface565) -> Result<Self> {
        let mut raw = Vec::with_capacity(surface.pixels.len().saturating_mul(2));
        for &px in &surface.pixels {
            raw.extend_from_slice(&px.to_le_bytes());
        }
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder
            .write_all(&raw)
            .map_err(|e| Error::Snapshot(format!("compress V2 lot thumbnail: {e}")))?;
        let deflated_rgb565_le = encoder
            .finish()
            .map_err(|e| Error::Snapshot(format!("finish V2 lot thumbnail compression: {e}")))?;
        Ok(Self {
            width: surface.width,
            height: surface.height,
            deflated_rgb565_le,
        })
    }

    fn into_surface(self) -> Result<ThumbnailSurface565> {
        let expected_pixels = checked_thumbnail_pixel_count(self.width, self.height)?;
        let expected_bytes = expected_pixels
            .checked_mul(2)
            .ok_or_else(|| Error::Snapshot("lot thumbnail RGB565 byte count overflows".into()))?;
        let mut decoder = DeflateDecoder::new(self.deflated_rgb565_le.as_slice())
            .take((expected_bytes as u64).saturating_add(1));
        let mut raw = Vec::with_capacity(expected_bytes);
        decoder
            .read_to_end(&mut raw)
            .map_err(|e| Error::Snapshot(format!("decompress V2 lot thumbnail: {e}")))?;
        if raw.len() != expected_bytes {
            return Err(Error::Snapshot(format!(
                "decompressed V2 lot thumbnail byte length {} does not match expected {expected_bytes}",
                raw.len()
            )));
        }
        let consumed = decoder.into_inner().total_in();
        if consumed != self.deflated_rgb565_le.len() as u64 {
            return Err(Error::Snapshot(format!(
                "V2 lot thumbnail compressed stream has trailing bytes (consumed {consumed} of {} bytes)",
                self.deflated_rgb565_le.len()
            )));
        }
        let mut pixels = Vec::with_capacity(expected_pixels);
        for chunk in raw.as_chunks::<2>().0 {
            pixels.push(u16::from_le_bytes(*chunk));
        }
        Ok(ThumbnailSurface565 {
            width: self.width,
            height: self.height,
            pixels,
        })
    }
}

struct BoundedThumbnailBytesSeed {
    max_len: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for BoundedThumbnailBytesSeed {
    type Value = Vec<u8>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct Visitor {
            max_len: usize,
        }

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Vec<u8>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "at most {} bytes", self.max_len)
            }

            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> std::result::Result<Vec<u8>, E> {
                if v.len() > self.max_len {
                    return Err(E::custom(format!(
                        "compressed thumbnail buffer len {} exceeds maximum {}",
                        v.len(),
                        self.max_len
                    )));
                }
                Ok(v.to_vec())
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                if let Some(hint) = seq.size_hint()
                    && hint > self.max_len
                {
                    return Err(serde::de::Error::custom(format!(
                        "compressed thumbnail buffer len {hint} exceeds maximum {}",
                        self.max_len
                    )));
                }
                let cap = seq.size_hint().map_or(0, |h| h.min(self.max_len));
                let mut out = Vec::with_capacity(cap);
                while let Some(b) = seq.next_element::<u8>()? {
                    if out.len() >= self.max_len {
                        return Err(serde::de::Error::custom(format!(
                            "compressed thumbnail buffer exceeds maximum {}",
                            self.max_len
                        )));
                    }
                    out.push(b);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_seq(Visitor {
            max_len: self.max_len,
        })
    }
}

impl<'de> Deserialize<'de> for ThumbnailSurface565V2 {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct SurfaceV2Visitor;

        impl<'de> serde::de::Visitor<'de> for SurfaceV2Visitor {
            type Value = ThumbnailSurface565V2;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("ThumbnailSurface565V2 { width, height, deflated_rgb565_le }")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let width: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let height: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let expected_pixels = checked_thumbnail_pixel_count(width, height)
                    .map_err(serde::de::Error::custom)?;
                let max_len = expected_pixels
                    .saturating_mul(2)
                    .saturating_add(4096)
                    .min(MAX_LOT_THUMBNAIL_ENCODED_BYTES);
                let deflated_rgb565_le = seq
                    .next_element_seed(BoundedThumbnailBytesSeed { max_len })?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                Ok(ThumbnailSurface565V2 {
                    width,
                    height,
                    deflated_rgb565_le,
                })
            }
        }

        deserializer.deserialize_struct(
            "ThumbnailSurface565V2",
            &["width", "height", "deflated_rgb565_le"],
            SurfaceV2Visitor,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct LotThumbnailRecordV2 {
    neighborhood_id: String,
    lot_id: u32,
    normal: ThumbnailSurface565V2,
    roofs_off: Option<ThumbnailSurface565V2>,
}

struct LotThumbnailRecordV2Seed<'a> {
    expected_neighborhood_id: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for LotThumbnailRecordV2Seed<'_> {
    type Value = LotThumbnailRecordV2;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct RecordVisitor<'a> {
            expected_neighborhood_id: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for RecordVisitor<'_> {
            type Value = LotThumbnailRecordV2;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("LotThumbnailRecordV2")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                seq.next_element_seed(ExpectedThumbnailIdSeed {
                    expected: self.expected_neighborhood_id,
                })?
                .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let lot_id: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let normal: ThumbnailSurface565V2 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                let roofs_off: Option<ThumbnailSurface565V2> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(3, &self))?;
                Ok(LotThumbnailRecordV2 {
                    neighborhood_id: self.expected_neighborhood_id.to_owned(),
                    lot_id,
                    normal,
                    roofs_off,
                })
            }
        }

        deserializer.deserialize_struct(
            "LotThumbnailRecordV2",
            &["neighborhood_id", "lot_id", "normal", "roofs_off"],
            RecordVisitor {
                expected_neighborhood_id: self.expected_neighborhood_id,
            },
        )
    }
}

struct ExpectedThumbnailIdSeed<'a> {
    expected: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for ExpectedThumbnailIdSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<(), D::Error> {
        struct IdVisitor<'a> {
            expected: &'a str,
        }
        impl<'de> serde::de::Visitor<'de> for IdVisitor<'_> {
            type Value = ();
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("expected thumbnail neighborhood_id key string")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<(), E> {
                if v != self.expected {
                    return Err(E::custom(format!(
                        "key binding mismatch: neighborhood_id len {} != expected len {}",
                        v.len(),
                        self.expected.len()
                    )));
                }
                Ok(())
            }
        }
        deserializer.deserialize_str(IdVisitor {
            expected: self.expected,
        })
    }
}

struct LotThumbnailRecordSeed<'a> {
    expected_neighborhood_id: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for LotThumbnailRecordSeed<'_> {
    type Value = LotThumbnailRecordV1;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct RecordVisitor<'a> {
            expected_neighborhood_id: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for RecordVisitor<'_> {
            type Value = LotThumbnailRecordV1;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("LotThumbnailRecordV1")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                seq.next_element_seed(ExpectedThumbnailIdSeed {
                    expected: self.expected_neighborhood_id,
                })?
                .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let lot_id: u32 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let normal: ThumbnailSurface565 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                let roofs_off: Option<ThumbnailSurface565> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(3, &self))?;
                Ok(LotThumbnailRecordV1 {
                    neighborhood_id: self.expected_neighborhood_id.to_owned(),
                    lot_id,
                    normal,
                    roofs_off,
                })
            }
        }

        deserializer.deserialize_struct(
            "LotThumbnailRecordV1",
            &["neighborhood_id", "lot_id", "normal", "roofs_off"],
            RecordVisitor {
                expected_neighborhood_id: self.expected_neighborhood_id,
            },
        )
    }
}

fn lot_thumbnail_checksum(version: u32, body: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(LOT_THUMBNAIL_HASH_DOMAIN);
    hasher.update(version.to_le_bytes());
    hasher.update(body);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub(super) fn encode_lot_thumbnail(
    neighborhood_id: &str,
    lot_id: u32,
    thumbnail: &StoredLotThumbnail,
) -> Result<Vec<u8>> {
    thumbnail.validate()?;
    let record = LotThumbnailRecordV2 {
        neighborhood_id: neighborhood_id.to_owned(),
        lot_id,
        normal: ThumbnailSurface565V2::from_surface(&thumbnail.normal)?,
        roofs_off: match &thumbnail.roofs_off {
            Some(surface) => Some(ThumbnailSurface565V2::from_surface(surface)?),
            None => None,
        },
    };
    let body = postcard::to_allocvec(&record).map_err(|e| {
        Error::Snapshot(format!(
            "encode lot thumbnail ({neighborhood_id}, {lot_id}): {e}"
        ))
    })?;
    let total_len = LOT_THUMBNAIL_HEADER_LEN.saturating_add(body.len());
    let max_bytes = MAX_LOT_THUMBNAIL_ENCODED_BYTES.saturating_add(neighborhood_id.len());
    if total_len > max_bytes {
        return Err(Error::Store(format!(
            "encoded lot thumbnail size {total_len} exceeds maximum {max_bytes}"
        )));
    }
    let checksum = lot_thumbnail_checksum(LOT_THUMBNAIL_FORMAT, &body);
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&LOT_THUMBNAIL_MAGIC);
    out.extend_from_slice(&LOT_THUMBNAIL_FORMAT.to_le_bytes());
    out.extend_from_slice(&checksum);
    out.extend_from_slice(&body);
    Ok(out)
}

pub(super) fn decode_lot_thumbnail(
    neighborhood_id: &str,
    lot_id: u32,
    bytes: &[u8],
) -> Result<StoredLotThumbnail> {
    let record_name = format!("{neighborhood_id}:lot{lot_id}:thumbnail");
    if bytes.len() < 8 {
        return Err(Error::Snapshot(format!(
            "{record_name}: shorter than 8-byte header ({} bytes)",
            bytes.len()
        )));
    }
    if bytes[0..4] != LOT_THUMBNAIL_MAGIC {
        return Err(Error::Snapshot(format!(
            "{record_name}: invalid lot thumbnail magic"
        )));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if !(LOT_THUMBNAIL_MIN_FORMAT..=LOT_THUMBNAIL_FORMAT).contains(&version) {
        return Err(Error::Snapshot(format!(
            "{record_name}: unsupported lot thumbnail format {version} (supported {LOT_THUMBNAIL_MIN_FORMAT}..={LOT_THUMBNAIL_FORMAT})"
        )));
    }
    let max_bytes = MAX_LOT_THUMBNAIL_ENCODED_BYTES.saturating_add(neighborhood_id.len());
    if bytes.len() > max_bytes {
        return Err(Error::Snapshot(format!(
            "{record_name}: encoded lot thumbnail size {} exceeds maximum {max_bytes}",
            bytes.len()
        )));
    }
    if bytes.len() < LOT_THUMBNAIL_HEADER_LEN {
        return Err(Error::Snapshot(format!(
            "{record_name}: shorter than {LOT_THUMBNAIL_HEADER_LEN}-byte header ({} bytes)",
            bytes.len()
        )));
    }
    let expected: [u8; 32] = bytes[8..40].try_into().expect("32 bytes");
    let body = &bytes[LOT_THUMBNAIL_HEADER_LEN..];
    let actual = lot_thumbnail_checksum(version, body);
    if actual != expected {
        return Err(Error::Snapshot(format!(
            "{record_name}: corrupt lot thumbnail checksum"
        )));
    }
    let mut de = postcard::Deserializer::from_bytes(body);
    let (stored_neighborhood, stored_lot, normal, roofs_off) = match version {
        1 => {
            let decoded = serde::de::DeserializeSeed::deserialize(
                LotThumbnailRecordSeed {
                    expected_neighborhood_id: neighborhood_id,
                },
                &mut de,
            )
            .map_err(|e| Error::Snapshot(format!("{record_name}: {e}")))?;
            (
                decoded.neighborhood_id,
                decoded.lot_id,
                decoded.normal,
                decoded.roofs_off,
            )
        }
        2 => {
            let decoded = serde::de::DeserializeSeed::deserialize(
                LotThumbnailRecordV2Seed {
                    expected_neighborhood_id: neighborhood_id,
                },
                &mut de,
            )
            .map_err(|e| Error::Snapshot(format!("{record_name}: {e}")))?;
            let normal = decoded.normal.into_surface()?;
            let roofs_off = match decoded.roofs_off {
                Some(surface) => Some(surface.into_surface()?),
                None => None,
            };
            (decoded.neighborhood_id, decoded.lot_id, normal, roofs_off)
        }
        _ => {
            return Err(Error::Snapshot(format!(
                "{record_name}: unsupported lot thumbnail format {version} (supported {LOT_THUMBNAIL_MIN_FORMAT}..={LOT_THUMBNAIL_FORMAT})"
            )));
        }
    };
    let trailing = de
        .finalize()
        .map_err(|e| Error::Snapshot(format!("{record_name}: {e}")))?;
    if !trailing.is_empty() {
        return Err(Error::Snapshot(format!(
            "{record_name}: {} unexpected trailing byte(s)",
            trailing.len()
        )));
    }
    if stored_neighborhood != neighborhood_id || stored_lot != lot_id {
        return Err(Error::Snapshot(format!(
            "{record_name}: key binding mismatch: stored ({stored_neighborhood:?}, lot {stored_lot}), expected ({neighborhood_id:?}, lot {lot_id})"
        )));
    }
    Ok(StoredLotThumbnail { normal, roofs_off })
}
