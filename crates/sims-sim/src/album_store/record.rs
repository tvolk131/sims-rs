//! Versioned index and photo records and their bounded deserializers.

use super::*;

struct ExpectedStrSeed<'a> {
    expected: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for ExpectedStrSeed<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<(), D::Error> {
        struct ExpectedStrVisitor<'a> {
            expected: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for ExpectedStrVisitor<'_> {
            type Value = ();

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("expected neighborhood_id key string")
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<(), E> {
                if v != self.expected {
                    return Err(E::custom(format!(
                        "record neighborhood_id mismatch (got {} byte(s), expected {} byte(s))",
                        v.len(),
                        self.expected.len()
                    )));
                }
                Ok(())
            }
        }

        deserializer.deserialize_str(ExpectedStrVisitor {
            expected: self.expected,
        })
    }
}

fn deserialize_bounded_string<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
    field: &'static str,
    max_bytes: usize,
    max_chars: Option<usize>,
) -> std::result::Result<String, D::Error> {
    struct BoundedStringVisitor {
        field: &'static str,
        max_bytes: usize,
        max_chars: Option<usize>,
    }

    impl<'de> serde::de::Visitor<'de> for BoundedStringVisitor {
        type Value = String;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a bounded UTF-8 string for {}", self.field)
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<String, E> {
            if v.len() > self.max_bytes {
                return Err(E::custom(format!(
                    "{} byte length {} exceeds maximum {}",
                    self.field,
                    v.len(),
                    self.max_bytes
                )));
            }
            if let Some(limit) = self.max_chars {
                let chars = v.chars().count();
                if chars > limit {
                    return Err(E::custom(format!(
                        "{} character length {chars} exceeds maximum {limit}",
                        self.field
                    )));
                }
            }
            Ok(v.to_owned())
        }
    }

    deserializer.deserialize_str(BoundedStringVisitor {
        field,
        max_bytes,
        max_chars,
    })
}

fn deserialize_title<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<String, D::Error> {
    deserialize_bounded_string(
        deserializer,
        "title",
        MAX_ALBUM_TITLE_CHARS * 4,
        Some(MAX_ALBUM_TITLE_CHARS),
    )
}

fn deserialize_caption<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<String, D::Error> {
    deserialize_bounded_string(
        deserializer,
        "caption",
        MAX_ALBUM_CAPTION_CHARS * 4,
        Some(MAX_ALBUM_CAPTION_CHARS),
    )
}

fn deserialize_bounded_order<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<u64>, D::Error> {
    struct OrderVisitor;

    impl<'de> serde::de::Visitor<'de> for OrderVisitor {
        type Value = Vec<u64>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {MAX_ALBUM_ENTRIES} photo IDs")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            if let Some(hint) = seq.size_hint()
                && hint > MAX_ALBUM_ENTRIES
            {
                return Err(serde::de::Error::custom(format!(
                    "index entry count {hint} exceeds maximum {MAX_ALBUM_ENTRIES}"
                )));
            }
            let cap = seq.size_hint().map_or(0, |h| h.min(MAX_ALBUM_ENTRIES));
            let mut out = Vec::with_capacity(cap);
            while let Some(id) = seq.next_element::<u64>()? {
                if out.len() >= MAX_ALBUM_ENTRIES {
                    return Err(serde::de::Error::custom(format!(
                        "index entry count exceeds maximum {MAX_ALBUM_ENTRIES}"
                    )));
                }
                out.push(id);
            }
            Ok(out)
        }
    }

    deserializer.deserialize_seq(OrderVisitor)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct AlbumIndexV1 {
    pub(super) neighborhood_id: String,
    pub(super) family_id: u16,
    pub(super) next_photo_id: u64,
    pub(super) order: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct AlbumPhotoV1 {
    pub(super) neighborhood_id: String,
    pub(super) family_id: u16,
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) caption: String,
    pub(super) sim_day: Option<u32>,
    pub(super) image: Option<AlbumImage>,
}

/// V2 compact image representation: raw little-endian RGB565 pixel bytes
/// compressed with `flate2::Compression::fast()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct AlbumImageV2 {
    pub(super) width: u32,
    pub(super) height: u32,
    deflated_rgb565_le: Vec<u8>,
}

impl AlbumImageV2 {
    pub(super) fn from_image(
        record: &str,
        image: &AlbumImage,
    ) -> std::result::Result<Self, AlbumError> {
        let mut raw = Vec::with_capacity(image.rgb565.len().saturating_mul(2));
        for &px in &image.rgb565 {
            raw.extend_from_slice(&px.to_le_bytes());
        }
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder
            .write_all(&raw)
            .map_err(|e| AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!("failed to compress V2 photo pixels: {e}"),
            })?;
        let deflated_rgb565_le = encoder.finish().map_err(|e| AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: format!("failed to finish V2 photo compression: {e}"),
        })?;
        Ok(Self {
            width: image.width,
            height: image.height,
            deflated_rgb565_le,
        })
    }

    pub(super) fn into_image(self, record: &str) -> std::result::Result<AlbumImage, AlbumError> {
        let expected_pixels = checked_photo_pixel_count(self.width, self.height)?;
        let expected_bytes =
            expected_pixels
                .checked_mul(2)
                .ok_or_else(|| AlbumError::DecodeFailed {
                    record: record.to_owned(),
                    detail: "photo RGB565 byte count overflows".into(),
                })?;
        let mut decoder = DeflateDecoder::new(self.deflated_rgb565_le.as_slice())
            .take((expected_bytes as u64).saturating_add(1));
        let mut raw = Vec::with_capacity(expected_bytes);
        decoder
            .read_to_end(&mut raw)
            .map_err(|e| AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!("failed to decompress V2 photo pixels: {e}"),
            })?;
        if raw.len() != expected_bytes {
            return Err(AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!(
                    "decompressed V2 photo byte length {} does not match expected {expected_bytes}",
                    raw.len()
                ),
            });
        }
        let consumed = decoder.into_inner().total_in();
        if consumed != self.deflated_rgb565_le.len() as u64 {
            return Err(AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!(
                    "V2 photo compressed stream has trailing bytes (consumed {consumed} of {} bytes)",
                    self.deflated_rgb565_le.len()
                ),
            });
        }
        let mut rgb565 = Vec::with_capacity(expected_pixels);
        for chunk in raw.as_chunks::<2>().0 {
            rgb565.push(u16::from_le_bytes(*chunk));
        }
        Ok(AlbumImage {
            width: self.width,
            height: self.height,
            rgb565,
        })
    }

    /// Validates the V2 compressed pixel stream into a fixed stack discard
    /// buffer so summary listings enforce exact parity with full reads without
    /// allocating or retaining pixel buffers.
    pub(super) fn validate_stream(&self, record: &str) -> std::result::Result<(), AlbumError> {
        let expected_pixels = checked_photo_pixel_count(self.width, self.height)?;
        let expected_bytes =
            expected_pixels
                .checked_mul(2)
                .ok_or_else(|| AlbumError::DecodeFailed {
                    record: record.to_owned(),
                    detail: "photo RGB565 byte count overflows".into(),
                })?;
        let mut decoder = DeflateDecoder::new(self.deflated_rgb565_le.as_slice())
            .take((expected_bytes as u64).saturating_add(1));
        let mut scratch = [0u8; 4096];
        let mut total = 0usize;
        loop {
            let n = decoder
                .read(&mut scratch)
                .map_err(|e| AlbumError::DecodeFailed {
                    record: record.to_owned(),
                    detail: format!("failed to decompress V2 photo pixels: {e}"),
                })?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n);
            if total > expected_bytes {
                return Err(AlbumError::DecodeFailed {
                    record: record.to_owned(),
                    detail: format!(
                        "decompressed V2 photo byte length exceeds expected {expected_bytes}"
                    ),
                });
            }
        }
        if total != expected_bytes {
            return Err(AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!(
                    "decompressed V2 photo byte length {total} does not match expected {expected_bytes}"
                ),
            });
        }
        let consumed = decoder.into_inner().total_in();
        if consumed != self.deflated_rgb565_le.len() as u64 {
            return Err(AlbumError::DecodeFailed {
                record: record.to_owned(),
                detail: format!(
                    "V2 photo compressed stream has trailing bytes (consumed {consumed} of {} bytes)",
                    self.deflated_rgb565_le.len()
                ),
            });
        }
        Ok(())
    }
}

struct BoundedBytesSeed {
    max_len: usize,
}

impl<'de> serde::de::DeserializeSeed<'de> for BoundedBytesSeed {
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

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "at most {} bytes", self.max_len)
            }

            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> std::result::Result<Vec<u8>, E> {
                if v.len() > self.max_len {
                    return Err(E::custom(format!(
                        "compressed pixel buffer len {} exceeds maximum {}",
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
                        "compressed pixel buffer len {hint} exceeds maximum {}",
                        self.max_len
                    )));
                }
                let cap = seq.size_hint().map_or(0, |h| h.min(self.max_len));
                let mut out = Vec::with_capacity(cap);
                while let Some(b) = seq.next_element::<u8>()? {
                    if out.len() >= self.max_len {
                        return Err(serde::de::Error::custom(format!(
                            "compressed pixel buffer exceeds maximum {}",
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

impl<'de> Deserialize<'de> for AlbumImageV2 {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = AlbumImageV2;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("AlbumImageV2 { width, height, deflated_rgb565_le }")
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
                let expected_pixels =
                    checked_photo_pixel_count(width, height).map_err(serde::de::Error::custom)?;
                // Deflate worst-case expansion is <= 1% + small block header; cap tightly.
                let max_len = expected_pixels
                    .saturating_mul(2)
                    .saturating_add(4096)
                    .min(MAX_ALBUM_PHOTO_ENCODED_BYTES);
                let deflated_rgb565_le = seq
                    .next_element_seed(BoundedBytesSeed { max_len })?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                Ok(AlbumImageV2 {
                    width,
                    height,
                    deflated_rgb565_le,
                })
            }
        }

        deserializer.deserialize_struct(
            "AlbumImageV2",
            &["width", "height", "deflated_rgb565_le"],
            Visitor,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct AlbumPhotoV2 {
    pub(super) neighborhood_id: String,
    pub(super) family_id: u16,
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) caption: String,
    pub(super) sim_day: Option<u32>,
    pub(super) image: Option<AlbumImageV2>,
}

pub(super) struct AlbumPhotoV2Seed<'a> {
    pub(super) expected_neighborhood_id: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for AlbumPhotoV2Seed<'_> {
    type Value = AlbumPhotoV2;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct Visitor<'a> {
            expected_neighborhood_id: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for Visitor<'_> {
            type Value = AlbumPhotoV2;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("AlbumPhotoV2")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                seq.next_element_seed(ExpectedStrSeed {
                    expected: self.expected_neighborhood_id,
                })?
                .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let family_id: u16 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let id: u64 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                #[derive(Deserialize)]
                struct BoundedTitle(#[serde(deserialize_with = "deserialize_title")] String);
                #[derive(Deserialize)]
                struct BoundedCaption(#[serde(deserialize_with = "deserialize_caption")] String);
                let BoundedTitle(title) = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(3, &self))?;
                let BoundedCaption(caption) = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(4, &self))?;
                let sim_day: Option<u32> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(5, &self))?;
                let image: Option<AlbumImageV2> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(6, &self))?;
                Ok(AlbumPhotoV2 {
                    neighborhood_id: self.expected_neighborhood_id.to_owned(),
                    family_id,
                    id,
                    title,
                    caption,
                    sim_day,
                    image,
                })
            }
        }

        deserializer.deserialize_struct(
            "AlbumPhotoV2",
            &[
                "neighborhood_id",
                "family_id",
                "id",
                "title",
                "caption",
                "sim_day",
                "image",
            ],
            Visitor {
                expected_neighborhood_id: self.expected_neighborhood_id,
            },
        )
    }
}

pub(super) struct AlbumIndexSeed<'a> {
    pub(super) expected_neighborhood_id: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for AlbumIndexSeed<'_> {
    type Value = AlbumIndexV1;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct Visitor<'a> {
            expected_neighborhood_id: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for Visitor<'_> {
            type Value = AlbumIndexV1;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("AlbumIndexV1")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                seq.next_element_seed(ExpectedStrSeed {
                    expected: self.expected_neighborhood_id,
                })?
                .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let family_id: u16 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let next_photo_id: u64 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                #[derive(Deserialize)]
                struct BoundedOrder(
                    #[serde(deserialize_with = "deserialize_bounded_order")] Vec<u64>,
                );
                let BoundedOrder(order) = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(3, &self))?;
                Ok(AlbumIndexV1 {
                    neighborhood_id: self.expected_neighborhood_id.to_owned(),
                    family_id,
                    next_photo_id,
                    order,
                })
            }
        }

        deserializer.deserialize_struct(
            "AlbumIndexV1",
            &["neighborhood_id", "family_id", "next_photo_id", "order"],
            Visitor {
                expected_neighborhood_id: self.expected_neighborhood_id,
            },
        )
    }
}

pub(super) struct AlbumPhotoSeed<'a> {
    pub(super) expected_neighborhood_id: &'a str,
}

impl<'de> serde::de::DeserializeSeed<'de> for AlbumPhotoSeed<'_> {
    type Value = AlbumPhotoV1;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        struct Visitor<'a> {
            expected_neighborhood_id: &'a str,
        }

        impl<'de> serde::de::Visitor<'de> for Visitor<'_> {
            type Value = AlbumPhotoV1;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("AlbumPhotoV1")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                seq.next_element_seed(ExpectedStrSeed {
                    expected: self.expected_neighborhood_id,
                })?
                .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
                let family_id: u16 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
                let id: u64 = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
                #[derive(Deserialize)]
                struct BoundedTitle(#[serde(deserialize_with = "deserialize_title")] String);
                #[derive(Deserialize)]
                struct BoundedCaption(#[serde(deserialize_with = "deserialize_caption")] String);
                let BoundedTitle(title) = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(3, &self))?;
                let BoundedCaption(caption) = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(4, &self))?;
                let sim_day: Option<u32> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(5, &self))?;
                let image: Option<AlbumImage> = seq
                    .next_element()?
                    .ok_or_else(|| serde::de::Error::invalid_length(6, &self))?;
                Ok(AlbumPhotoV1 {
                    neighborhood_id: self.expected_neighborhood_id.to_owned(),
                    family_id,
                    id,
                    title,
                    caption,
                    sim_day,
                    image,
                })
            }
        }

        deserializer.deserialize_struct(
            "AlbumPhotoV1",
            &[
                "neighborhood_id",
                "family_id",
                "id",
                "title",
                "caption",
                "sim_day",
                "image",
            ],
            Visitor {
                expected_neighborhood_id: self.expected_neighborhood_id,
            },
        )
    }
}
