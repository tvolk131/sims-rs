//! Record framing and checksums, encoding and decoding, and input checks.

use super::*;

fn decode_framed_body<'a>(
    record: &str,
    magic: [u8; 4],
    domain: &[u8],
    max_encoded_bytes: usize,
    bytes: &'a [u8],
) -> std::result::Result<(u32, &'a [u8]), AlbumError> {
    if bytes.len() < 8 {
        return Err(AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: format!("record shorter than 8-byte header ({} bytes)", bytes.len()),
        });
    }
    if bytes[0..4] != magic {
        return Err(AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: "invalid photo album record magic".into(),
        });
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if !(ALBUM_MIN_FORMAT..=ALBUM_FORMAT).contains(&version) {
        return Err(AlbumError::UnsupportedVersion {
            record: record.to_owned(),
            found: version,
            min_supported: ALBUM_MIN_FORMAT,
            max_supported: ALBUM_FORMAT,
        });
    }
    if bytes.len() > max_encoded_bytes {
        return Err(AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: format!(
                "encoded record size {} exceeds maximum {max_encoded_bytes}",
                bytes.len()
            ),
        });
    }
    if bytes.len() < HEADER_LEN {
        return Err(AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: format!(
                "record shorter than {HEADER_LEN}-byte header ({} bytes)",
                bytes.len()
            ),
        });
    }
    let expected: [u8; 32] = bytes[8..40].try_into().expect("32 bytes");
    let body = &bytes[HEADER_LEN..];
    let actual = record_checksum(domain, version, body);
    if actual != expected {
        return Err(AlbumError::CorruptChecksum {
            record: record.to_owned(),
            expected,
            actual,
        });
    }
    Ok((version, body))
}

fn decode_postcard_seed_exact<'a, S: serde::de::DeserializeSeed<'a>>(
    record: &str,
    body: &'a [u8],
    seed: S,
) -> std::result::Result<S::Value, AlbumError> {
    let mut de = postcard::Deserializer::from_bytes(body);
    let value = seed
        .deserialize(&mut de)
        .map_err(|error| AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: error.to_string(),
        })?;
    let trailing = de.finalize().map_err(|error| AlbumError::DecodeFailed {
        record: record.to_owned(),
        detail: error.to_string(),
    })?;
    if !trailing.is_empty() {
        return Err(AlbumError::DecodeFailed {
            record: record.to_owned(),
            detail: format!("{} unexpected trailing byte(s)", trailing.len()),
        });
    }
    Ok(value)
}

fn record_checksum(domain: &[u8], version: u32, body: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(version.to_le_bytes());
    hasher.update(body);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub(super) fn encode_framed<T: Serialize>(
    record: &str,
    magic: [u8; 4],
    domain: &[u8],
    max_encoded_bytes: usize,
    value: &T,
) -> std::result::Result<Vec<u8>, AlbumError> {
    let body = postcard::to_allocvec(value).map_err(|error| AlbumError::DecodeFailed {
        record: record.to_owned(),
        detail: format!("failed to encode record: {error}"),
    })?;
    let total_len = HEADER_LEN.saturating_add(body.len());
    if total_len > max_encoded_bytes {
        return Err(AlbumError::InvalidInput(format!(
            "{record}: encoded record size {total_len} exceeds maximum {max_encoded_bytes}"
        )));
    }
    let checksum = record_checksum(domain, ALBUM_FORMAT, &body);
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&magic);
    out.extend_from_slice(&ALBUM_FORMAT.to_le_bytes());
    out.extend_from_slice(&checksum);
    out.extend_from_slice(&body);
    Ok(out)
}

pub(super) fn decode_index(
    neighborhood_id: &str,
    family_id: u16,
    bytes: &[u8],
) -> std::result::Result<AlbumIndexV1, AlbumError> {
    let record = format!("{neighborhood_id}:family{family_id}:album-index");
    let max_bytes = MAX_ALBUM_INDEX_ENCODED_BYTES.saturating_add(neighborhood_id.len());
    let (_, body) = decode_framed_body(&record, INDEX_MAGIC, INDEX_HASH_DOMAIN, max_bytes, bytes)?;
    let index = decode_postcard_seed_exact(
        &record,
        body,
        AlbumIndexSeed {
            expected_neighborhood_id: neighborhood_id,
        },
    )?;
    if index.neighborhood_id != neighborhood_id || index.family_id != family_id {
        return Err(AlbumError::DecodeFailed {
            record,
            detail: format!(
                "index key binding mismatch: stored ({:?}, family {}), expected ({:?}, family {})",
                index.neighborhood_id, index.family_id, neighborhood_id, family_id
            ),
        });
    }
    if index.order.len() > MAX_ALBUM_ENTRIES {
        return Err(AlbumError::DecodeFailed {
            record,
            detail: format!(
                "index entry count {} exceeds maximum {MAX_ALBUM_ENTRIES}",
                index.order.len()
            ),
        });
    }
    let mut seen = BTreeSet::new();
    for &id in &index.order {
        if id == 0 {
            return Err(AlbumError::DecodeFailed {
                record,
                detail: "index contains zero photo_id".into(),
            });
        }
        if id > index.next_photo_id {
            return Err(AlbumError::DecodeFailed {
                record,
                detail: format!(
                    "index photo_id {id} exceeds next_photo_id {}",
                    index.next_photo_id
                ),
            });
        }
        if !seen.insert(id) {
            return Err(AlbumError::DecodeFailed {
                record,
                detail: format!("index contains duplicate photo_id {id}"),
            });
        }
    }
    Ok(index)
}

pub(super) fn encode_photo_v2(
    record: &str,
    max_encoded_bytes: usize,
    photo: &AlbumPhotoV1,
) -> std::result::Result<Vec<u8>, AlbumError> {
    let image = match &photo.image {
        Some(img) => Some(AlbumImageV2::from_image(record, img)?),
        None => None,
    };
    let v2 = AlbumPhotoV2 {
        neighborhood_id: photo.neighborhood_id.clone(),
        family_id: photo.family_id,
        id: photo.id,
        title: photo.title.clone(),
        caption: photo.caption.clone(),
        sim_day: photo.sim_day,
        image,
    };
    encode_framed(
        record,
        PHOTO_MAGIC,
        PHOTO_HASH_DOMAIN,
        max_encoded_bytes,
        &v2,
    )
}

pub(super) fn decode_photo(
    neighborhood_id: &str,
    family_id: u16,
    photo_id: u64,
    bytes: &[u8],
) -> std::result::Result<AlbumPhotoV1, AlbumError> {
    let record = format!("{neighborhood_id}:family{family_id}:photo#{photo_id}");
    let max_bytes = MAX_ALBUM_PHOTO_ENCODED_BYTES.saturating_add(neighborhood_id.len());
    let (version, body) =
        decode_framed_body(&record, PHOTO_MAGIC, PHOTO_HASH_DOMAIN, max_bytes, bytes)?;
    let photo = match version {
        1 => decode_postcard_seed_exact(
            &record,
            body,
            AlbumPhotoSeed {
                expected_neighborhood_id: neighborhood_id,
            },
        )?,
        2 => {
            let v2 = decode_postcard_seed_exact(
                &record,
                body,
                AlbumPhotoV2Seed {
                    expected_neighborhood_id: neighborhood_id,
                },
            )?;
            let image = match v2.image {
                Some(img) => Some(img.into_image(&record)?),
                None => None,
            };
            AlbumPhotoV1 {
                neighborhood_id: v2.neighborhood_id,
                family_id: v2.family_id,
                id: v2.id,
                title: v2.title,
                caption: v2.caption,
                sim_day: v2.sim_day,
                image,
            }
        }
        _ => {
            return Err(AlbumError::UnsupportedVersion {
                record,
                found: version,
                min_supported: ALBUM_MIN_FORMAT,
                max_supported: ALBUM_FORMAT,
            });
        }
    };
    if photo.neighborhood_id != neighborhood_id
        || photo.family_id != family_id
        || photo.id != photo_id
    {
        return Err(AlbumError::DecodeFailed {
            record,
            detail: format!(
                "photo key binding mismatch: stored ({:?}, family {}, photo {}), \
                 expected ({:?}, family {}, photo {})",
                photo.neighborhood_id,
                photo.family_id,
                photo.id,
                neighborhood_id,
                family_id,
                photo_id
            ),
        });
    }
    Ok(photo)
}

pub(super) fn decode_photo_summary(
    neighborhood_id: &str,
    family_id: u16,
    photo_id: u64,
    bytes: &[u8],
) -> std::result::Result<AlbumPhotoSummary, AlbumError> {
    let record = format!("{neighborhood_id}:family{family_id}:photo#{photo_id}");
    let max_bytes = MAX_ALBUM_PHOTO_ENCODED_BYTES.saturating_add(neighborhood_id.len());
    let (version, body) =
        decode_framed_body(&record, PHOTO_MAGIC, PHOTO_HASH_DOMAIN, max_bytes, bytes)?;
    match version {
        1 => decode_photo(neighborhood_id, family_id, photo_id, bytes).map(AlbumPhotoSummary::from),
        2 => {
            let v2 = decode_postcard_seed_exact(
                &record,
                body,
                AlbumPhotoV2Seed {
                    expected_neighborhood_id: neighborhood_id,
                },
            )?;
            if v2.neighborhood_id != neighborhood_id
                || v2.family_id != family_id
                || v2.id != photo_id
            {
                return Err(AlbumError::DecodeFailed {
                    record,
                    detail: format!(
                        "photo key binding mismatch: stored ({:?}, family {}, photo {}), \
                         expected ({:?}, family {}, photo {})",
                        v2.neighborhood_id,
                        v2.family_id,
                        v2.id,
                        neighborhood_id,
                        family_id,
                        photo_id
                    ),
                });
            }
            if let Some(ref img) = v2.image {
                img.validate_stream(&record)?;
            }
            Ok(AlbumPhotoSummary {
                id: v2.id,
                title: v2.title,
                caption: v2.caption,
                sim_day: v2.sim_day,
                image_dimensions: v2.image.map(|img| (img.width, img.height)),
            })
        }
        _ => Err(AlbumError::UnsupportedVersion {
            record,
            found: version,
            min_supported: ALBUM_MIN_FORMAT,
            max_supported: ALBUM_FORMAT,
        }),
    }
}

impl From<AlbumPhotoV1> for AlbumPhoto {
    fn from(value: AlbumPhotoV1) -> Self {
        Self {
            id: value.id,
            title: value.title,
            caption: value.caption,
            sim_day: value.sim_day,
            image: value.image,
        }
    }
}

impl From<AlbumPhotoV1> for AlbumPhotoSummary {
    fn from(value: AlbumPhotoV1) -> Self {
        Self {
            id: value.id,
            title: value.title,
            caption: value.caption,
            sim_day: value.sim_day,
            image_dimensions: value.image.map(|img| (img.width, img.height)),
        }
    }
}

pub(super) fn validate_neighborhood_id(
    neighborhood_id: &str,
) -> std::result::Result<(), AlbumError> {
    if neighborhood_id.is_empty() {
        return Err(AlbumError::InvalidInput(
            "neighborhood_id must not be empty".into(),
        ));
    }
    Ok(())
}

pub(super) fn validate_family_id(family_id: u16) -> std::result::Result<(), AlbumError> {
    if family_id == 0 {
        return Err(AlbumError::InvalidInput(
            "family_id must be non-zero".into(),
        ));
    }
    Ok(())
}

pub(super) fn validate_family_token(
    token: AlbumFamilyToken,
) -> std::result::Result<(), AlbumError> {
    if token.instance_id == 0 {
        return Err(AlbumError::InvalidInput(
            "token.instance_id must be non-zero".into(),
        ));
    }
    validate_family_id(token.family_id)?;
    if token.family_epoch == 0 {
        return Err(AlbumError::InvalidInput(
            "token.family_epoch must be non-zero".into(),
        ));
    }
    Ok(())
}

pub(super) fn validate_text(title: &str, caption: &str) -> std::result::Result<(), AlbumError> {
    let title_chars = title.chars().count();
    if title_chars > MAX_ALBUM_TITLE_CHARS {
        return Err(AlbumError::InvalidInput(format!(
            "photo title length {title_chars} exceeds maximum {MAX_ALBUM_TITLE_CHARS} characters"
        )));
    }
    let caption_chars = caption.chars().count();
    if caption_chars > MAX_ALBUM_CAPTION_CHARS {
        return Err(AlbumError::InvalidInput(format!(
            "photo caption length {caption_chars} exceeds maximum {MAX_ALBUM_CAPTION_CHARS} characters"
        )));
    }
    Ok(())
}

pub(super) fn store_err(error: impl fmt::Display) -> AlbumError {
    AlbumError::Store(error.to_string())
}

pub(super) fn verify_family_token_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
    token: AlbumFamilyToken,
) -> std::result::Result<(), AlbumError> {
    let nh_table = txn.open_table(NEIGHBORHOODS_TABLE).map_err(store_err)?;
    let Some(raw) = nh_table.get(neighborhood_id).map_err(store_err)? else {
        return Err(AlbumError::StaleNeighborhoodInstance {
            neighborhood_id: neighborhood_id.to_owned(),
            expected_instance_id: token.instance_id,
            current_instance_id: None,
        });
    };
    let nh = StoredNeighborhood::decode(neighborhood_id, raw.value()).map_err(|error| {
        AlbumError::Store(format!(
            "cannot verify neighborhood {neighborhood_id:?} instance: {error}"
        ))
    })?;
    if nh.instance_id != token.instance_id {
        return Err(AlbumError::StaleNeighborhoodInstance {
            neighborhood_id: neighborhood_id.to_owned(),
            expected_instance_id: token.instance_id,
            current_instance_id: Some(nh.instance_id),
        });
    }
    if !nh.families.contains_key(&token.family_id) {
        return Err(AlbumError::StaleFamilyToken {
            neighborhood_id: neighborhood_id.to_owned(),
            family_id: token.family_id,
            expected_epoch: token.family_epoch,
            current_epoch: None,
        });
    }
    let epoch_table = txn.open_table(ALBUM_FAMILY_EPOCH).map_err(store_err)?;
    let current_epoch = epoch_table
        .get((neighborhood_id, token.family_id))
        .map_err(store_err)?
        .map_or(INITIAL_FAMILY_EPOCH, |v| v.value());
    if current_epoch != token.family_epoch {
        return Err(AlbumError::StaleFamilyToken {
            neighborhood_id: neighborhood_id.to_owned(),
            family_id: token.family_id,
            expected_epoch: token.family_epoch,
            current_epoch: Some(current_epoch),
        });
    }
    Ok(())
}
