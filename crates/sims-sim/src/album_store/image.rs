//! Family tokens and album images: RGB565 pixels, their bounds and their conversions.

use super::*;

/// Transactional lifetime token binding a household photo album mutation to
/// both the current neighborhood instance (`instance_id`) and the current
/// household lifetime (`family_id`, `family_epoch`).
///
/// Obtained via [`PhotoAlbumStore::family_token`]. Deleting or re-importing the
/// neighborhood, or deleting the family from `StoredNeighborhood::families`,
/// atomically invalidates every previously issued token for that household even
/// if a new household later reuses the same `family_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AlbumFamilyToken {
    pub instance_id: u128,
    pub family_id: u16,
    pub family_epoch: u64,
}

/// Bounded 16-bit RGB565 photo bitmap stored inside an [`AlbumPhoto`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AlbumImage {
    pub width: u32,
    pub height: u32,
    /// Row-major top-down 16-bit RGB565 pixels (`len == width * height`).
    pub rgb565: Vec<u16>,
}

struct ExactU16VecSeed {
    expected: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for ExactU16VecSeed {
    type Value = Vec<u16>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct ExactU16VecVisitor {
            expected: usize,
        }

        impl<'de> serde::de::Visitor<'de> for ExactU16VecVisitor {
            type Value = Vec<u16>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
                        "photo rgb565 pixel count {hint} does not match expected {}",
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
                        "photo rgb565 pixel count exceeds expected {}",
                        self.expected
                    )));
                }
                Ok(out)
            }
        }

        deserializer.deserialize_seq(ExactU16VecVisitor {
            expected: self.expected,
        })
    }
}

impl<'de> Deserialize<'de> for AlbumImage {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct AlbumImageVisitor;

        impl<'de> serde::de::Visitor<'de> for AlbumImageVisitor {
            type Value = AlbumImage;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("AlbumImage { width, height, rgb565 }")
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
                let expected =
                    checked_photo_pixel_count(width, height).map_err(serde::de::Error::custom)?;
                let rgb565 = seq
                    .next_element_seed(ExactU16VecSeed { expected })?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                Ok(AlbumImage {
                    width,
                    height,
                    rgb565,
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut width: Option<u32> = None;
                let mut height: Option<u32> = None;
                let mut rgb565: Option<Vec<u16>> = None;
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
                        "rgb565" => {
                            if rgb565.is_some() {
                                return Err(serde::de::Error::duplicate_field("rgb565"));
                            }
                            if let (Some(w), Some(h)) = (width, height) {
                                let expected = checked_photo_pixel_count(w, h)
                                    .map_err(serde::de::Error::custom)?;
                                rgb565 = Some(map.next_value_seed(ExactU16VecSeed { expected })?);
                            } else {
                                rgb565 = Some(map.next_value_seed(BoundedU16VecSeed {
                                    max_len: MAX_ALBUM_PHOTO_PIXELS,
                                })?);
                            }
                        }
                        _ => {
                            let _: serde::de::IgnoredAny = map.next_value()?;
                        }
                    }
                }
                let width = width.ok_or_else(|| serde::de::Error::missing_field("width"))?;
                let height = height.ok_or_else(|| serde::de::Error::missing_field("height"))?;
                let rgb565 = rgb565.ok_or_else(|| serde::de::Error::missing_field("rgb565"))?;
                AlbumImage::new(width, height, rgb565).map_err(serde::de::Error::custom)
            }
        }

        deserializer.deserialize_struct(
            "AlbumImage",
            &["width", "height", "rgb565"],
            AlbumImageVisitor,
        )
    }
}

struct BoundedU16VecSeed {
    max_len: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for BoundedU16VecSeed {
    type Value = Vec<u16>;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct BoundedVisitor {
            max_len: usize,
        }

        impl<'de> serde::de::Visitor<'de> for BoundedVisitor {
            type Value = Vec<u16>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "at most {} RGB565 u16 pixels", self.max_len)
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                if let Some(hint) = seq.size_hint()
                    && hint > self.max_len
                {
                    return Err(serde::de::Error::custom(format!(
                        "pixel count {hint} exceeds maximum {}",
                        self.max_len
                    )));
                }
                let cap = seq.size_hint().map_or(0, |h| h.min(self.max_len));
                let mut out = Vec::with_capacity(cap);
                while let Some(px) = seq.next_element::<u16>()? {
                    if out.len() >= self.max_len {
                        return Err(serde::de::Error::custom(format!(
                            "pixel count exceeds maximum {}",
                            self.max_len
                        )));
                    }
                    out.push(px);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_seq(BoundedVisitor {
            max_len: self.max_len,
        })
    }
}

impl AlbumImage {
    /// Constructs a validated RGB565 photo bitmap.
    pub fn new(width: u32, height: u32, rgb565: Vec<u16>) -> std::result::Result<Self, AlbumError> {
        let image = Self {
            width,
            height,
            rgb565,
        };
        image.validate()?;
        Ok(image)
    }

    /// Converts a top-down RGBA8 buffer (`width * height * 4` bytes) into a
    /// validated RGB565 [`AlbumImage`].
    pub fn from_rgba(
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> std::result::Result<Self, AlbumError> {
        let expected_pixels = checked_photo_pixel_count(width, height)?;
        let expected_bytes = expected_pixels
            .checked_mul(4)
            .ok_or_else(|| AlbumError::InvalidInput("photo RGBA byte length overflows".into()))?;
        if rgba.len() != expected_bytes {
            return Err(AlbumError::InvalidInput(format!(
                "photo RGBA buffer len {} does not match {width}x{height}x4 ({expected_bytes})",
                rgba.len()
            )));
        }
        let mut rgb565 = Vec::with_capacity(expected_pixels);
        for px in rgba.as_chunks::<4>().0 {
            rgb565.push(pack_rgb565(px[0], px[1], px[2]));
        }
        Ok(Self {
            width,
            height,
            rgb565,
        })
    }

    /// Expands this RGB565 photo bitmap into an opaque top-down RGBA8 buffer
    /// (`width * height * 4` bytes).
    #[must_use]
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.rgb565.len().saturating_mul(4));
        for &pixel in &self.rgb565 {
            let [r, g, b] = unpack_rgb565(pixel);
            out.extend_from_slice(&[r, g, b, 255]);
        }
        out
    }

    /// Size of the decoded RGB565 pixel buffer in bytes (`rgb565.len() * 2`).
    #[must_use]
    pub fn pixel_bytes(&self) -> usize {
        self.rgb565.len().saturating_mul(2)
    }

    /// Validates non-zero bounded dimensions and exact `rgb565` pixel count.
    pub fn validate(&self) -> std::result::Result<(), AlbumError> {
        let expected = checked_photo_pixel_count(self.width, self.height)?;
        if self.rgb565.len() != expected {
            return Err(AlbumError::InvalidInput(format!(
                "photo rgb565 pixel count {} does not match {}x{} ({expected})",
                self.rgb565.len(),
                self.width,
                self.height
            )));
        }
        Ok(())
    }
}

/// Packs 8-bit `(r, g, b)` into 16-bit RGB565 (`R5 G6 B5`).
#[inline]
const fn pack_rgb565(r: u8, g: u8, b: u8) -> u16 {
    ((r as u16 & 0xf8) << 8) | ((g as u16 & 0xfc) << 3) | ((b as u16) >> 3)
}

/// Expands 16-bit RGB565 into 8-bit `[r, g, b]` via high-bit replication.
#[inline]
const fn unpack_rgb565(pixel: u16) -> [u8; 3] {
    let r5 = ((pixel >> 11) & 0x1f) as u8;
    let g6 = ((pixel >> 5) & 0x3f) as u8;
    let b5 = (pixel & 0x1f) as u8;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

pub(super) fn checked_photo_pixel_count(
    width: u32,
    height: u32,
) -> std::result::Result<usize, AlbumError> {
    if width == 0 || height == 0 {
        return Err(AlbumError::InvalidInput(
            "photo dimensions must be non-zero".into(),
        ));
    }
    if width > MAX_ALBUM_PHOTO_DIM || height > MAX_ALBUM_PHOTO_DIM {
        return Err(AlbumError::InvalidInput(format!(
            "photo dimensions {width}x{height} exceed maximum {MAX_ALBUM_PHOTO_DIM}x{MAX_ALBUM_PHOTO_DIM}"
        )));
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| AlbumError::InvalidInput("photo pixel count overflows".into()))?;
    if pixels > MAX_ALBUM_PHOTO_PIXELS {
        return Err(AlbumError::InvalidInput(format!(
            "photo pixel count {pixels} exceeds maximum {MAX_ALBUM_PHOTO_PIXELS}"
        )));
    }
    Ok(pixels)
}
