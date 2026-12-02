//! Store and instance identities, revisions, and reading a neighborhood directory.

use super::*;

/// `directory`'s `Neighborhood.iff`, matched without regard to case as the
/// original's file system does, if there is one.
pub(crate) fn neighborhood_iff_path(directory: &Path) -> Option<PathBuf> {
    let direct = directory.join("Neighborhood.iff");
    if direct.is_file() {
        return Some(direct);
    }
    #[expect(clippy::disallowed_methods, reason = "entries are sorted before use")]
    let entries = std::fs::read_dir(directory).ok()?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    paths.into_iter().find(|p| {
        p.is_file()
            && p.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("Neighborhood.iff"))
    })
}

/// Reads optional household surnames from `Neighborhood.iff` `FAMs` chunks for
/// every family present in `families`. Missing or unreadable `FAMs` chunks are
/// skipped non-fatally so synthetic or minimal neighborhood fixtures still
/// import cleanly.
pub fn read_family_surnames(
    file: &[u8],
    families: &BTreeMap<u16, Family>,
) -> BTreeMap<u16, String> {
    let mut surnames = BTreeMap::new();
    let Ok(iff) = Iff::parse(file.to_vec()) else {
        return surnames;
    };
    for chunk in iff.all(b"FAMs") {
        if !families.contains_key(&chunk.id) {
            continue;
        }
        let Ok(table) = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk)) else {
            continue;
        };
        let raw = table
            .get(0, 1)
            .or_else(|| table.entries.first().map(|entry| entry.text.as_str()));
        if let Some(name) = raw.map(str::trim).filter(|name| !name.is_empty()) {
            surnames.insert(chunk.id, name.to_owned());
        }
    }
    surnames
}

/// Mixes a store's persisted database ID with its OS file identity (device +
/// inode on Unix, falling back to canonical path when unavailable) so copying a
/// `.redb` file on disk yields a distinct store identity while reopening or
/// renaming the same file on the same volume preserves it.
pub(super) fn bind_store_file_identity(persisted_id: u128, canonical_path: &Path) -> u128 {
    let mut hasher = Sha256::new();
    hasher.update(b"store-file-identity");
    hasher.update(persisted_id.to_le_bytes());
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(canonical_path) {
        use std::os::unix::fs::MetadataExt;
        hasher.update(b"unix-dev-ino");
        hasher.update(meta.dev().to_le_bytes());
        hasher.update(meta.ino().to_le_bytes());
    } else {
        hasher.update(b"path");
        hasher.update(canonical_path.to_string_lossy().as_bytes());
    }
    #[cfg(not(unix))]
    {
        hasher.update(b"path");
        hasher.update(canonical_path.to_string_lossy().as_bytes());
    }
    let digest = hasher.finalize();
    let bytes: [u8; 16] = digest[..16].try_into().expect("sha256 is 32 bytes");
    let id = u128::from_le_bytes(bytes);
    if id == 0 { 1 } else { id }
}

/// Mints a strictly fresh non-zero 128-bit neighborhood `instance_id` using a
/// persisted monotonic counter inside [`NEIGHBORHOOD_META`], guaranteeing that
/// deleting and recreating a neighborhood (even with a retained snapshot across
/// process restarts) or rolling over `u64::MAX` never reuses an old `instance_id`.
pub(super) fn mint_instance_id(
    txn: &redb::WriteTransaction,
    store_id: u128,
    prev: u128,
    id: &str,
) -> Result<u128> {
    let mut meta = txn.open_table(NEIGHBORHOOD_META).map_err(store)?;
    let seq = meta
        .get(INSTANCE_SEQ_KEY)
        .map_err(store)?
        .and_then(|v| v.value().try_into().ok())
        .map_or(0u64, u64::from_le_bytes)
        .wrapping_add(1);
    meta.insert(INSTANCE_SEQ_KEY, seq.to_le_bytes().as_slice())
        .map_err(store)?;
    let mut hasher = Sha256::new();
    hasher.update(b"neighborhood-instance");
    hasher.update(store_id.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(prev.to_le_bytes());
    hasher.update(id.as_bytes());
    let digest = hasher.finalize();
    let bytes: [u8; 16] = digest[..16].try_into().expect("sha256 is 32 bytes");
    let candidate = u128::from_le_bytes(bytes);
    let candidate = if candidate == 0 { 1 } else { candidate };
    if candidate == prev {
        Ok(candidate.wrapping_add(1).max(1))
    } else {
        Ok(candidate)
    }
}

/// Strictly advances `(instance_id, revision)` past `(prev_instance_id, prev_revision)`:
/// - Normally keeps `prev_instance_id` and increments `revision` by 1.
/// - If `prev_revision == u64::MAX`, rotates to a brand-new `instance_id` and
///   resets `revision = 0` so stale-write protection can never saturate.
pub(super) fn advance_version(
    txn: &redb::WriteTransaction,
    store_id: u128,
    id: &str,
    prev_instance_id: u128,
    prev_revision: u64,
) -> Result<(u128, u64)> {
    match prev_revision.checked_add(1) {
        Some(next_rev) => Ok((prev_instance_id, next_rev)),
        None => Ok((mint_instance_id(txn, store_id, prev_instance_id, id)?, 0)),
    }
}

/// Strictly advances `NEIGHBORHOODS[id]`'s version inside an open write
/// transaction whenever neighborhood `id` already exists, invalidating any
/// already-open lot session against stale overwrites.
pub(super) fn bump_neighborhood_revision(
    txn: &redb::WriteTransaction,
    store_id: u128,
    id: &str,
) -> Result<()> {
    let mut table = txn.open_table(NEIGHBORHOODS).map_err(store)?;
    let existing = table
        .get(id)
        .map_err(store)?
        .map(|v| StoredNeighborhood::decode(id, v.value()))
        .transpose()?;
    if let Some(mut nh) = existing {
        let (next_instance, next_rev) =
            advance_version(txn, store_id, id, nh.instance_id, nh.revision)?;
        nh.instance_id = next_instance;
        nh.revision = next_rev;
        let encoded = nh.encode();
        table.insert(id, encoded.as_slice()).map_err(store)?;
    }
    Ok(())
}
