//! Save records: encoding, envelopes, checksums and validated decoding.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AutosaveBodyV1 {
    slot: SaveSlot,
    neighborhood_id: String,
    lot_id: u32,
    sim_tick: u64,
    saved_at_unix_secs: Option<u64>,
    label: String,
    payload_kind: SavePayloadKind,
    payload_sha256: [u8; 32],
    payload: Vec<u8>,
}

/// Metadata prefix of a V2 autosave record, followed immediately in the
/// checksummed body by raw deflate (`flate2::Compression::fast()`) bytes of
/// `payload`. Splitting the header from the compressed payload allows
/// [`AutosaveStore::list_saves_metadata`] to verify the record checksum and
/// read metadata without decompressing or decoding the lot payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct AutosaveHeaderV2 {
    pub(super) slot: SaveSlot,
    pub(super) neighborhood_id: String,
    pub(super) lot_id: u32,
    pub(super) sim_tick: u64,
    pub(super) saved_at_unix_secs: Option<u64>,
    pub(super) label: String,
    pub(super) payload_kind: SavePayloadKind,
    pub(super) payload_len: u64,
    pub(super) payload_sha256: [u8; 32],
}

pub(super) fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn record_checksum(version: u32, body: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(RECORD_HASH_DOMAIN);
    hasher.update(version.to_le_bytes());
    hasher.update(body);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub(super) fn encode_record_v2(
    header: &AutosaveHeaderV2,
    payload: &[u8],
) -> std::result::Result<Vec<u8>, SaveError> {
    if payload.len() > MAX_AUTOSAVE_PAYLOAD_BYTES {
        return Err(SaveError::InvalidInput(format!(
            "save payload length {} exceeds maximum {MAX_AUTOSAVE_PAYLOAD_BYTES}",
            payload.len()
        )));
    }
    let mut out = Vec::with_capacity(RECORD_HEADER_LEN + 256 + payload.len() / 4);
    out.extend_from_slice(&AUTOSAVE_MAGIC);
    out.extend_from_slice(&AUTOSAVE_FORMAT.to_le_bytes());
    out.extend_from_slice(&[0u8; 32]);
    let mut out =
        postcard::serialize_with_flavor(header, ExtendFlavor::new(out)).map_err(|error| {
            SaveError::DecodeFailed {
                neighborhood_id: header.neighborhood_id.clone(),
                lot_id: header.lot_id,
                slot: header.slot,
                detail: format!("failed to encode save record header: {error}"),
            }
        })?;
    {
        let mut encoder = DeflateEncoder::new(&mut out, Compression::fast());
        encoder
            .write_all(payload)
            .and_then(|()| encoder.finish().map(|_| ()))
            .map_err(|error| SaveError::DecodeFailed {
                neighborhood_id: header.neighborhood_id.clone(),
                lot_id: header.lot_id,
                slot: header.slot,
                detail: format!("failed to compress save record payload: {error}"),
            })?;
    }
    let checksum = record_checksum(AUTOSAVE_FORMAT, &out[RECORD_HEADER_LEN..]);
    out[8..40].copy_from_slice(&checksum);
    Ok(out)
}

fn verify_envelope<'a>(
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
    bytes: &'a [u8],
) -> std::result::Result<(u32, &'a [u8]), SaveError> {
    if bytes.len() < 8 {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!("record shorter than 8-byte header ({} bytes)", bytes.len()),
        });
    }
    if bytes[0..4] != AUTOSAVE_MAGIC {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: "invalid autosave record magic".into(),
        });
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes"));
    if !(AUTOSAVE_MIN_FORMAT..=AUTOSAVE_FORMAT).contains(&version) {
        return Err(SaveError::UnsupportedVersion {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            found: version,
            min_supported: AUTOSAVE_MIN_FORMAT,
            max_supported: AUTOSAVE_FORMAT,
        });
    }
    if bytes.len() < RECORD_HEADER_LEN {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!(
                "record shorter than {RECORD_HEADER_LEN}-byte header ({} bytes)",
                bytes.len()
            ),
        });
    }
    let expected_record_sha: [u8; 32] = bytes[8..40].try_into().expect("32 bytes");
    let body_bytes = &bytes[RECORD_HEADER_LEN..];
    let actual_record_sha = record_checksum(version, body_bytes);
    if actual_record_sha != expected_record_sha {
        return Err(SaveError::CorruptChecksum {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            expected: expected_record_sha,
            actual: actual_record_sha,
        });
    }
    Ok((version, body_bytes))
}

fn check_key_binding(
    stored_neighborhood: &str,
    stored_lot: u32,
    stored_slot: SaveSlot,
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
) -> std::result::Result<(), SaveError> {
    if stored_neighborhood != neighborhood_id || stored_lot != lot_id || stored_slot != slot {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!(
                "record key binding mismatch: stored ({stored_neighborhood:?}, lot {stored_lot}, {stored_slot}), expected ({neighborhood_id:?}, lot {lot_id}, {slot})"
            ),
        });
    }
    Ok(())
}

fn decompress_v2_payload(
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
    compressed: &[u8],
    expected_len: usize,
) -> std::result::Result<Vec<u8>, SaveError> {
    if expected_len > MAX_AUTOSAVE_PAYLOAD_BYTES {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!(
                "declared payload length {expected_len} exceeds maximum {MAX_AUTOSAVE_PAYLOAD_BYTES}"
            ),
        });
    }
    let mut decoder = DeflateDecoder::new(compressed).take((expected_len as u64).saturating_add(1));
    let mut payload = Vec::with_capacity(expected_len.min(1024 * 1024));
    decoder
        .read_to_end(&mut payload)
        .map_err(|error| SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!("failed to decompress V2 save payload: {error}"),
        })?;
    if payload.len() != expected_len {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!(
                "decompressed V2 payload length {} does not match header length {expected_len}",
                payload.len()
            ),
        });
    }
    let consumed = decoder.into_inner().total_in();
    if consumed != compressed.len() as u64 {
        return Err(SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!(
                "V2 compressed payload has trailing bytes (consumed {consumed} of {} bytes)",
                compressed.len()
            ),
        });
    }
    Ok(payload)
}

pub(super) fn noop_payload_validator(
    _kind: &SavePayloadKind,
    _payload_sha256: &[u8; 32],
    _bytes: &[u8],
) -> std::result::Result<(), String> {
    Ok(())
}

pub(super) fn validate_payload_bytes_with_sha256<F>(
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
    kind: &SavePayloadKind,
    payload_sha256: &[u8; 32],
    payload: &[u8],
    validator: &F,
) -> std::result::Result<(), SaveError>
where
    F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
{
    if *kind == SavePayloadKind::WorldSnapshot {
        World::decode_snapshot(payload).map_err(|error| SaveError::DecodeFailed {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            detail: format!("invalid world snapshot payload: {error}"),
        })?;
    }
    validator(kind, payload_sha256, payload).map_err(|detail| SaveError::DecodeFailed {
        neighborhood_id: neighborhood_id.to_owned(),
        lot_id,
        slot,
        detail,
    })
}

pub(super) fn decode_record_metadata(
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
    bytes: &[u8],
) -> std::result::Result<SaveMetadata, SaveError> {
    let (version, body_bytes) = verify_envelope(neighborhood_id, lot_id, slot, bytes)?;
    match version {
        1 => {
            let record_name = format!("{neighborhood_id}:lot{lot_id}:{slot}");
            let body: AutosaveBodyV1 = decode_postcard_exact(&record_name, version, body_bytes)
                .map_err(|error| SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: error.to_string(),
                })?;
            let actual_payload_sha = sha256_bytes(&body.payload);
            if actual_payload_sha != body.payload_sha256 {
                return Err(SaveError::CorruptChecksum {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    expected: body.payload_sha256,
                    actual: actual_payload_sha,
                });
            }
            check_key_binding(
                &body.neighborhood_id,
                body.lot_id,
                body.slot,
                neighborhood_id,
                lot_id,
                slot,
            )?;
            Ok(SaveMetadata {
                slot: body.slot,
                neighborhood_id: body.neighborhood_id,
                lot_id: body.lot_id,
                sim_tick: body.sim_tick,
                saved_at_unix_secs: body.saved_at_unix_secs,
                label: body.label,
                payload_kind: body.payload_kind,
                payload_len: body.payload.len(),
                payload_sha256: body.payload_sha256,
                format_version: version,
            })
        }
        2 | 3 => {
            let mut de = postcard::Deserializer::from_bytes(body_bytes);
            let header = AutosaveHeaderV2::deserialize(&mut de).map_err(|error| {
                SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: format!("failed to decode V2 save header: {error}"),
                }
            })?;
            check_key_binding(
                &header.neighborhood_id,
                header.lot_id,
                header.slot,
                neighborhood_id,
                lot_id,
                slot,
            )?;
            let payload_len =
                usize::try_from(header.payload_len).map_err(|_| SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: format!("V2 payload length {} overflows usize", header.payload_len),
                })?;
            if payload_len > MAX_AUTOSAVE_PAYLOAD_BYTES {
                return Err(SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: format!(
                        "declared payload length {payload_len} exceeds maximum {MAX_AUTOSAVE_PAYLOAD_BYTES}"
                    ),
                });
            }
            Ok(SaveMetadata {
                slot: header.slot,
                neighborhood_id: header.neighborhood_id,
                lot_id: header.lot_id,
                sim_tick: header.sim_tick,
                saved_at_unix_secs: header.saved_at_unix_secs,
                label: header.label,
                payload_kind: header.payload_kind,
                payload_len,
                payload_sha256: header.payload_sha256,
                format_version: version,
            })
        }
        _ => Err(SaveError::UnsupportedVersion {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            found: version,
            min_supported: AUTOSAVE_MIN_FORMAT,
            max_supported: AUTOSAVE_FORMAT,
        }),
    }
}

pub(super) fn decode_record_validated_with_sha256<F>(
    neighborhood_id: &str,
    lot_id: u32,
    slot: SaveSlot,
    bytes: &[u8],
    validator: &F,
) -> std::result::Result<LoadedSave, SaveError>
where
    F: Fn(&SavePayloadKind, &[u8; 32], &[u8]) -> std::result::Result<(), String>,
{
    let (version, body_bytes) = verify_envelope(neighborhood_id, lot_id, slot, bytes)?;
    match version {
        1 => {
            let record_name = format!("{neighborhood_id}:lot{lot_id}:{slot}");
            let body: AutosaveBodyV1 = decode_postcard_exact(&record_name, version, body_bytes)
                .map_err(|error| SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: error.to_string(),
                })?;
            let actual_payload_sha = sha256_bytes(&body.payload);
            if actual_payload_sha != body.payload_sha256 {
                return Err(SaveError::CorruptChecksum {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    expected: body.payload_sha256,
                    actual: actual_payload_sha,
                });
            }
            check_key_binding(
                &body.neighborhood_id,
                body.lot_id,
                body.slot,
                neighborhood_id,
                lot_id,
                slot,
            )?;
            validate_payload_bytes_with_sha256(
                neighborhood_id,
                lot_id,
                slot,
                &body.payload_kind,
                &actual_payload_sha,
                &body.payload,
                validator,
            )?;
            let metadata = SaveMetadata {
                slot: body.slot,
                neighborhood_id: body.neighborhood_id,
                lot_id: body.lot_id,
                sim_tick: body.sim_tick,
                saved_at_unix_secs: body.saved_at_unix_secs,
                label: body.label,
                payload_kind: body.payload_kind,
                payload_len: body.payload.len(),
                payload_sha256: body.payload_sha256,
                format_version: version,
            };
            Ok(LoadedSave {
                metadata,
                payload: body.payload,
            })
        }
        2 | 3 => {
            let mut de = postcard::Deserializer::from_bytes(body_bytes);
            let header = AutosaveHeaderV2::deserialize(&mut de).map_err(|error| {
                SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: format!("failed to decode V2 save header: {error}"),
                }
            })?;
            let compressed = de.finalize().map_err(|error| SaveError::DecodeFailed {
                neighborhood_id: neighborhood_id.to_owned(),
                lot_id,
                slot,
                detail: format!("failed to read V2 compressed payload: {error}"),
            })?;
            check_key_binding(
                &header.neighborhood_id,
                header.lot_id,
                header.slot,
                neighborhood_id,
                lot_id,
                slot,
            )?;
            let expected_len =
                usize::try_from(header.payload_len).map_err(|_| SaveError::DecodeFailed {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    detail: format!("V2 payload length {} overflows usize", header.payload_len),
                })?;
            let payload =
                decompress_v2_payload(neighborhood_id, lot_id, slot, compressed, expected_len)?;
            let actual_payload_sha = sha256_bytes(&payload);
            if actual_payload_sha != header.payload_sha256 {
                return Err(SaveError::CorruptChecksum {
                    neighborhood_id: neighborhood_id.to_owned(),
                    lot_id,
                    slot,
                    expected: header.payload_sha256,
                    actual: actual_payload_sha,
                });
            }
            validate_payload_bytes_with_sha256(
                neighborhood_id,
                lot_id,
                slot,
                &header.payload_kind,
                &actual_payload_sha,
                &payload,
                validator,
            )?;
            let metadata = SaveMetadata {
                slot: header.slot,
                neighborhood_id: header.neighborhood_id,
                lot_id: header.lot_id,
                sim_tick: header.sim_tick,
                saved_at_unix_secs: header.saved_at_unix_secs,
                label: header.label,
                payload_kind: header.payload_kind,
                payload_len: payload.len(),
                payload_sha256: header.payload_sha256,
                format_version: version,
            };
            Ok(LoadedSave { metadata, payload })
        }
        _ => Err(SaveError::UnsupportedVersion {
            neighborhood_id: neighborhood_id.to_owned(),
            lot_id,
            slot,
            found: version,
            min_supported: AUTOSAVE_MIN_FORMAT,
            max_supported: AUTOSAVE_FORMAT,
        }),
    }
}

pub(super) fn verify_neighborhood_instance_in_txn(
    txn: &redb::WriteTransaction,
    neighborhood_id: &str,
    expected_instance_id: u128,
) -> std::result::Result<(), SaveError> {
    let nh_table = txn.open_table(NEIGHBORHOODS_TABLE).map_err(store_err)?;
    let Some(raw) = nh_table.get(neighborhood_id).map_err(store_err)? else {
        return Err(SaveError::StaleNeighborhoodInstance {
            neighborhood_id: neighborhood_id.to_owned(),
            expected_instance_id,
            current_instance_id: None,
        });
    };
    let nh = StoredNeighborhood::decode(neighborhood_id, raw.value()).map_err(|error| {
        SaveError::Store(format!(
            "cannot verify neighborhood {neighborhood_id:?} instance: {error}"
        ))
    })?;
    if nh.instance_id != expected_instance_id {
        return Err(SaveError::StaleNeighborhoodInstance {
            neighborhood_id: neighborhood_id.to_owned(),
            expected_instance_id,
            current_instance_id: Some(nh.instance_id),
        });
    }
    Ok(())
}

pub(super) fn validate_neighborhood_id(
    neighborhood_id: &str,
) -> std::result::Result<(), SaveError> {
    if neighborhood_id.is_empty() {
        return Err(SaveError::InvalidInput(
            "neighborhood_id must not be empty".into(),
        ));
    }
    Ok(())
}

pub(super) fn store_err(error: impl fmt::Display) -> SaveError {
    SaveError::Store(error.to_string())
}
