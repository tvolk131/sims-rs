//! Content-addressed, deflated character and base house files, and deflated
//! saved lots.
//!
//! [`NEIGHBORHOOD_BLOBS`] holds each distinct `Characters/*.iff` or base
//! `HouseXX.iff` once, keyed by the SHA-256 of its uncompressed bytes, so
//! neighborhoods that ship the same files share them. The per-neighborhood
//! reference tables map a file to that hash. A blob is removed in the same
//! write transaction that drops its last reference ([`release_blobs_in_txn`]).
//!
//! Blobs and saved lots are stored as a frame: a 4-byte magic, the 4-byte
//! little-endian uncompressed length, the SHA-256 of the uncompressed bytes,
//! then a raw deflate stream. Decoding refuses a wrong magic, a length over
//! [`MAX_STORED_FILE_BYTES`], a stream longer than any deflate of that
//! length, a stream that inflates to any other length or other bytes, and
//! bytes after the stream's end; a blob's digest must also be its key.

use super::*;

/// SHA-256 of a blob's uncompressed bytes.
pub(super) type BlobHash = [u8; 32];

/// Frame magic of a content-addressed character or base house file.
const BLOB_MAGIC: [u8; 4] = *b"NBB1";
/// Frame magic of a saved lot.
const LOT_MAGIC: [u8; 4] = *b"NBL1";
/// Magic, uncompressed length and SHA-256.
const FRAME_HEADER_LEN: usize = 40;

/// Largest uncompressed character file, base house file or saved lot the
/// store writes or reads (128 MiB).
pub const MAX_STORED_FILE_BYTES: usize = 128 << 20;

/// Deflate level of blobs. Blobs are written once per distinct file and an
/// import frames them on every core, so they take the default level: a
/// shipped neighborhood's 51 MB of files frame to 9.2 MB in about 190 ms on
/// 14 cores, against 12.6 MB in about 100 ms at level 1.
const BLOB_LEVEL: Compression = Compression::new(6);
/// Deflate level of saved lots, which every lot save writes.
const LOT_LEVEL: Compression = Compression::new(1);

/// The SHA-256 of `bytes`.
pub(super) fn blob_hash(bytes: &[u8]) -> BlobHash {
    Sha256::digest(bytes).into()
}

fn deflate_frame(magic: [u8; 4], bytes: &[u8], level: Compression) -> Result<Vec<u8>> {
    let len = u32::try_from(bytes.len())
        .ok()
        .filter(|_| bytes.len() <= MAX_STORED_FILE_BYTES)
        .ok_or_else(|| {
            Error::Store(format!(
                "stored file of {} bytes exceeds the {MAX_STORED_FILE_BYTES}-byte limit",
                bytes.len()
            ))
        })?;
    let mut out = Vec::with_capacity(FRAME_HEADER_LEN + bytes.len() / 3);
    out.extend_from_slice(&magic);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&blob_hash(bytes));
    let mut encoder = DeflateEncoder::new(out, level);
    encoder.write_all(bytes).map_err(store)?;
    encoder.finish().map_err(store)
}

/// Longest deflate stream accepted for `len` uncompressed bytes: above
/// zlib's bound for incompressible input, so no frame this store writes is
/// near it.
fn max_stream_len(len: usize) -> usize {
    len + len / 1024 + 1024
}

/// Checks the header of `framed` and returns its declared length, digest
/// and deflate stream.
fn split_frame<'a>(
    what: &str,
    magic: [u8; 4],
    framed: &'a [u8],
) -> Result<(usize, BlobHash, &'a [u8])> {
    let corrupt = |detail: String| Error::Snapshot(format!("{what}: {detail}"));
    let Some((header, stream)) = framed.split_first_chunk::<FRAME_HEADER_LEN>() else {
        return Err(corrupt(format!(
            "shorter than the {FRAME_HEADER_LEN}-byte frame header ({} bytes)",
            framed.len()
        )));
    };
    if header[..4] != magic {
        return Err(corrupt("bad frame magic".into()));
    }
    let len = u32::from_le_bytes(header[4..8].try_into().expect("4 bytes")) as usize;
    if len > MAX_STORED_FILE_BYTES {
        return Err(corrupt(format!(
            "declared length {len} exceeds the {MAX_STORED_FILE_BYTES}-byte limit"
        )));
    }
    if stream.len() > max_stream_len(len) {
        return Err(corrupt(format!(
            "{}-byte deflate stream is longer than any deflate of {len} bytes",
            stream.len()
        )));
    }
    let digest = header[8..].try_into().expect("32 bytes");
    Ok((len, digest, stream))
}

fn inflate_frame(what: &str, magic: [u8; 4], framed: &[u8]) -> Result<(Vec<u8>, BlobHash)> {
    let corrupt = |detail: String| Error::Snapshot(format!("{what}: {detail}"));
    let (len, digest, stream) = split_frame(what, magic, framed)?;
    let mut decoder = DeflateDecoder::new(stream).take(len as u64 + 1);
    // Grown as the stream inflates, not reserved up front from the header.
    let mut bytes = Vec::with_capacity(len.min(1 << 20));
    decoder
        .read_to_end(&mut bytes)
        .map_err(|error| corrupt(format!("deflate stream: {error}")))?;
    if bytes.len() != len {
        return Err(corrupt(format!(
            "inflated to {} bytes, frame declares {len}",
            bytes.len()
        )));
    }
    let consumed = decoder.into_inner().total_in();
    if consumed != stream.len() as u64 {
        return Err(corrupt(format!(
            "{} trailing bytes after the deflate stream",
            stream.len() as u64 - consumed
        )));
    }
    if blob_hash(&bytes) != digest {
        return Err(corrupt("contents do not match their SHA-256".into()));
    }
    Ok((bytes, digest))
}

/// Frames `bytes` as a stored blob.
pub(super) fn encode_blob(bytes: &[u8]) -> Result<Vec<u8>> {
    deflate_frame(BLOB_MAGIC, bytes, BLOB_LEVEL)
}

fn blob_what(hash: &BlobHash) -> String {
    format!("blob {}", hex(hash))
}

/// Checks a stored blob's header, and that it is filed under its own
/// digest, without inflating it.
pub(super) fn check_blob_header(hash: &BlobHash, framed: &[u8]) -> Result<()> {
    let (_, digest, _) = split_frame(&blob_what(hash), BLOB_MAGIC, framed)?;
    if digest != *hash {
        return Err(Error::Snapshot(format!(
            "{}: frame digest is not its key",
            blob_what(hash)
        )));
    }
    Ok(())
}

/// Inflates a stored blob, refusing it unless it hashes to `hash`.
pub(super) fn decode_blob(hash: &BlobHash, framed: &[u8]) -> Result<Vec<u8>> {
    check_blob_header(hash, framed)?;
    inflate_frame(&blob_what(hash), BLOB_MAGIC, framed).map(|(bytes, _)| bytes)
}

/// Frames a saved lot for [`NEIGHBORHOOD_LOTS`].
pub(super) fn encode_lot(bytes: &[u8]) -> Result<Vec<u8>> {
    deflate_frame(LOT_MAGIC, bytes, LOT_LEVEL)
}

/// Inflates a [`NEIGHBORHOOD_LOTS`] value.
pub(super) fn decode_lot(id: &str, house: u32, framed: &[u8]) -> Result<Vec<u8>> {
    inflate_frame(&format!("{id} saved lot {house}"), LOT_MAGIC, framed).map(|(bytes, _)| bytes)
}

fn hex(hash: &BlobHash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A file hashed and framed outside the write transaction that stores it.
pub(super) struct PreparedBlob {
    pub(super) hash: BlobHash,
    pub(super) framed: Vec<u8>,
}

impl PreparedBlob {
    pub(super) fn new(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            hash: blob_hash(bytes),
            framed: encode_blob(bytes)?,
        })
    }

    /// Hashes and frames every file of `files` on all cores.
    pub(super) fn all<B: AsRef<[u8]> + Sync>(files: &[B]) -> Result<Vec<Self>> {
        parallel_map(files, |bytes| Self::new(bytes.as_ref()))
            .into_iter()
            .collect()
    }
}

/// Maps `f` over `items` on up to every available core, keeping order.
/// Workers take the next item as they finish, so files of very different
/// sizes still spread evenly. The calling thread works too, so the map
/// still finishes if no worker thread can be started.
pub(super) fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(items.len());
    if threads <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut out = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                break out;
            };
            out.push((index, f(item)));
        }
    };
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (1..threads)
            .map_while(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect();
        let mut done = work();
        for worker in workers {
            done.extend(
                worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            );
        }
        done
    });
    done.sort_unstable_by_key(|&(index, _)| index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Stores `framed` under `hash` in [`NEIGHBORHOOD_BLOBS`] unless a valid
/// blob is already there; a damaged one is replaced.
pub(super) fn put_blob(
    blobs: &mut redb::Table<'_, BlobHash, &'static [u8]>,
    hash: &BlobHash,
    framed: &[u8],
) -> Result<()> {
    let keep = match blobs.get(hash).map_err(store)? {
        Some(held) => held.value() == framed || decode_blob(hash, held.value()).is_ok(),
        None => false,
    };
    if !keep {
        blobs.insert(hash, framed).map_err(store)?;
    }
    Ok(())
}

/// Removes from [`NEIGHBORHOOD_BLOBS`] each hash of `released` that no
/// character or base house reference names any more. Call it once the
/// transaction's own handles on the reference tables are dropped.
pub(super) fn release_blobs_in_txn(
    txn: &redb::WriteTransaction,
    mut released: BTreeSet<BlobHash>,
) -> Result<()> {
    if released.is_empty() {
        return Ok(());
    }
    for item in txn
        .open_table(NEIGHBORHOOD_CHARACTER_REFS)
        .map_err(store)?
        .iter()
        .map_err(store)?
    {
        released.remove(&item.map_err(store)?.1.value());
    }
    for item in txn
        .open_table(NEIGHBORHOOD_HOUSE_REFS)
        .map_err(store)?
        .iter()
        .map_err(store)?
    {
        released.remove(&item.map_err(store)?.1.value());
    }
    let mut blobs = txn.open_table(NEIGHBORHOOD_BLOBS).map_err(store)?;
    for hash in &released {
        blobs.remove(hash).map_err(store)?;
    }
    Ok(())
}

/// Removes every character and base house reference of neighborhood `id`,
/// adding the hashes they named to `released`.
pub(super) fn remove_neighborhood_files_in_txn(
    txn: &redb::WriteTransaction,
    id: &str,
    released: &mut BTreeSet<BlobHash>,
) -> Result<()> {
    let mut char_refs = txn.open_table(NEIGHBORHOOD_CHARACTER_REFS).map_err(store)?;
    let mut names = Vec::new();
    for item in char_refs.range((id, "")..).map_err(store)? {
        let (key, value) = item.map_err(store)?;
        let (nh_key, name) = key.value();
        if nh_key != id {
            break;
        }
        names.push(name.to_owned());
        released.insert(value.value());
    }
    for name in names {
        char_refs.remove((id, name.as_str())).map_err(store)?;
    }
    let mut house_refs = txn.open_table(NEIGHBORHOOD_HOUSE_REFS).map_err(store)?;
    let mut houses = Vec::new();
    for item in house_refs
        .range((id, 0u32)..=(id, u32::MAX))
        .map_err(store)?
    {
        let (key, value) = item.map_err(store)?;
        houses.push(key.value().1);
        released.insert(value.value());
    }
    for house in houses {
        house_refs.remove((id, house)).map_err(store)?;
    }
    Ok(())
}

/// Points character file `(id, name)` at `blob`, storing the blob if new and
/// adding the hash it replaces to `released`.
pub(super) fn set_character_in_txn(
    char_refs: &mut redb::Table<'_, (&'static str, &'static str), BlobHash>,
    blobs: &mut redb::Table<'_, BlobHash, &'static [u8]>,
    id: &str,
    name: &str,
    blob: &PreparedBlob,
    released: &mut BTreeSet<BlobHash>,
) -> Result<()> {
    put_blob(blobs, &blob.hash, &blob.framed)?;
    if let Some(old) = char_refs.insert((id, name), &blob.hash).map_err(store)? {
        released.insert(old.value());
    }
    Ok(())
}

/// Reads and verifies the blob `hash` names.
pub(super) fn load_blob<T: ReadableTable<BlobHash, &'static [u8]>>(
    blobs: &T,
    hash: &BlobHash,
) -> Result<Vec<u8>> {
    let framed = blobs
        .get(hash)
        .map_err(store)?
        .ok_or_else(|| Error::Snapshot(format!("blob {} is missing", hex(hash))))?;
    decode_blob(hash, framed.value())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[test]
    fn blob_round_trips_and_shrinks() {
        let bytes = sample(100_000);
        let hash = blob_hash(&bytes);
        let framed = encode_blob(&bytes).unwrap();
        assert!(framed.len() < bytes.len() / 10, "{}", framed.len());
        assert_eq!(decode_blob(&hash, &framed).unwrap(), bytes);
        let empty = encode_blob(&[]).unwrap();
        assert_eq!(
            decode_blob(&blob_hash(&[]), &empty).unwrap(),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn blob_decode_refuses_tampering() {
        let bytes = sample(4096);
        let hash = blob_hash(&bytes);
        let framed = encode_blob(&bytes).unwrap();
        let refuse = |framed: &[u8], needle: &str| {
            let error = decode_blob(&hash, framed).unwrap_err().to_string();
            assert!(error.contains(needle), "{error}");
        };

        refuse(&framed[..5], "shorter than the 40-byte frame header");

        let mut bad_magic = framed.clone();
        bad_magic[0] ^= 1;
        refuse(&bad_magic, "bad frame magic");
        // A lot frame is not a blob frame.
        refuse(&encode_lot(&bytes).unwrap(), "bad frame magic");

        refuse(&framed[..framed.len() - 3], "deflate stream");

        let mut trailing = framed.clone();
        trailing.push(0);
        refuse(&trailing, "1 trailing bytes");

        let mut too_big = framed.clone();
        too_big[4..8].copy_from_slice(&(MAX_STORED_FILE_BYTES as u32 + 1).to_le_bytes());
        refuse(&too_big, "exceeds the 134217728-byte limit");

        let mut short_len = framed.clone();
        short_len[4..8].copy_from_slice(&4095u32.to_le_bytes());
        refuse(&short_len, "frame declares 4095");
        let mut long_len = framed.clone();
        long_len[4..8].copy_from_slice(&4097u32.to_le_bytes());
        refuse(&long_len, "inflated to 4096 bytes, frame declares 4097");

        let mut too_long = framed.clone();
        too_long.extend_from_slice(&[0; 6000]);
        refuse(&too_long, "longer than any deflate of 4096 bytes");

        // A valid frame filed under another file's hash.
        let other = encode_blob(&sample(4095)).unwrap();
        refuse(&other, "frame digest is not its key");

        // A stored-block literal flipped: both lengths still hold.
        let mut flipped = deflate_frame(BLOB_MAGIC, &bytes, Compression::none()).unwrap();
        let last = flipped.len() - 1;
        flipped[last] ^= 2;
        refuse(&flipped, "contents do not match their SHA-256");
    }

    #[test]
    fn lot_round_trips_and_refuses_tampering() {
        let bytes = sample(50_000);
        let framed = encode_lot(&bytes).unwrap();
        assert_eq!(decode_lot("N", 3, &framed).unwrap(), bytes);
        let error = decode_lot("N", 3, &bytes).unwrap_err().to_string();
        assert!(error.contains("N saved lot 3: bad frame magic"), "{error}");
        let mut trailing = framed.clone();
        trailing.extend_from_slice(&[1, 2]);
        let error = decode_lot("N", 3, &trailing).unwrap_err().to_string();
        assert!(error.contains("2 trailing bytes"), "{error}");
        let error = decode_lot("N", 3, &framed[..framed.len() / 2])
            .unwrap_err()
            .to_string();
        assert!(error.contains("deflate stream"), "{error}");

        // A stored-block literal flipped: both lengths still hold.
        let mut flipped = deflate_frame(LOT_MAGIC, &bytes, Compression::none()).unwrap();
        let last = flipped.len() - 1;
        flipped[last] ^= 2;
        let error = decode_lot("N", 3, &flipped).unwrap_err().to_string();
        assert!(
            error.contains("contents do not match their SHA-256"),
            "{error}"
        );
    }

    #[test]
    fn parallel_map_keeps_order() {
        let items: Vec<u32> = (0..1000).collect();
        assert_eq!(
            parallel_map(&items, |&n| n * 2),
            (0..1000).map(|n| n * 2).collect::<Vec<_>>()
        );
        assert!(parallel_map(&[] as &[u32], |&n| n).is_empty());
    }
}
