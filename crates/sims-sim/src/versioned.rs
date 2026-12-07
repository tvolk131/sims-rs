//! Strict decoding of version-prefixed `postcard` records.
//!
//! Each versioned record is stored as a 4-byte little-endian `u32` format
//! version followed by its `postcard` payload. Only the current format is
//! read: a record of any other version is refused, never migrated.

use serde::Deserialize;
use std::fmt;

/// Why a versioned record could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordError {
    /// Record is shorter than the 4-byte little-endian version header.
    TruncatedHeader { record: String, len: usize },
    /// Record version is not the current format (an older build's record or
    /// one written by a newer build).
    UnsupportedVersion {
        record: String,
        found: u32,
        expected: u32,
    },
    /// Record payload could not be decoded or had trailing bytes.
    CorruptPayload {
        record: String,
        version: u32,
        detail: String,
    },
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedHeader { record, len } => {
                write!(
                    f,
                    "{record}: shorter than 4-byte version header ({len} bytes)"
                )
            }
            Self::UnsupportedVersion {
                record,
                found,
                expected,
            } => write!(f, "{record}: format {found}, expected {expected}"),
            Self::CorruptPayload {
                record,
                version,
                detail,
            } => write!(f, "{record}: corrupt format {version} payload: {detail}"),
        }
    }
}

impl std::error::Error for RecordError {}

/// Splits `bytes` into its 4-byte format header and body, refusing any format
/// other than `expected`.
pub fn split_versioned<'a>(
    record: &str,
    bytes: &'a [u8],
    expected: u32,
) -> std::result::Result<&'a [u8], RecordError> {
    let Some((header, body)) = bytes.split_first_chunk::<4>() else {
        return Err(RecordError::TruncatedHeader {
            record: record.to_owned(),
            len: bytes.len(),
        });
    };
    let found = u32::from_le_bytes(*header);
    if found != expected {
        return Err(RecordError::UnsupportedVersion {
            record: record.to_owned(),
            found,
            expected,
        });
    }
    Ok(body)
}

/// Decodes a `postcard` value while strictly rejecting any trailing bytes.
pub fn decode_postcard_exact<'a, T: Deserialize<'a>>(
    record: &str,
    version: u32,
    body: &'a [u8],
) -> std::result::Result<T, RecordError> {
    let (value, trailing) =
        postcard::take_from_bytes::<T>(body).map_err(|error| RecordError::CorruptPayload {
            record: record.to_owned(),
            version,
            detail: error.to_string(),
        })?;
    if !trailing.is_empty() {
        return Err(RecordError::CorruptPayload {
            record: record.to_owned(),
            version,
            detail: format!("{} unexpected trailing byte(s)", trailing.len()),
        });
    }
    Ok(value)
}
