//! FAR directory and member reads, the lift filter and bounded regular-file reads.

use super::*;

/// Resolves an arity-override member strictly: the exact name, else the whole name or its
/// last path component compared ASCII case-insensitively. Never a suffix match, and an
/// ambiguous tier is an error.
pub(super) fn resolve_far_entry_exact<'a>(
    entries: &'a [far::Entry],
    query: &str,
    archive_path: &Path,
) -> Result<&'a far::Entry, String> {
    let last = |name: &str| name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned();
    let tiers: [&dyn Fn(&far::Entry) -> bool; 3] = [
        &|e| e.name == query,
        &|e| e.name.eq_ignore_ascii_case(query),
        &|e| last(&e.name).eq_ignore_ascii_case(query),
    ];
    for tier in tiers {
        let matched: Vec<&far::Entry> = entries.iter().filter(|e| tier(e)).collect();
        match matched.len() {
            0 => {}
            1 => return Ok(matched[0]),
            _ => return Err(format_ambiguous_matches("FAR member", query, &matched)),
        }
    }
    Err(format!(
        "FAR member '{}' not found in {}",
        sanitize_single_line(query),
        sanitize_path_display(archive_path)
    ))
}

/// Reads a FAR archive's directory: the manifest offset and its entries.
/// Reads the raw FAR directory bytes and validated manifest offset from `file`.
pub(super) fn read_far_directory_raw(
    file: &mut std::fs::File,
    file_len: u64,
    header: &[u8],
    path: &Path,
) -> Result<(u32, Vec<u8>), CliError> {
    let safe_path = sanitize_path_display(path);
    if header.len() < 16 {
        return Err(
            format!("invalid FAR archive {safe_path}: file shorter than 16-byte header").into(),
        );
    }
    let manifest_off = far::manifest_offset(header, file_len)
        .map_err(|e| format!("failed to parse FAR header in {safe_path}: {e}"))?;
    let dir_len = far::directory_len(manifest_off, file_len)
        .map_err(|e| format!("invalid FAR directory in {safe_path}: {e}"))?;
    file.seek(SeekFrom::Start(u64::from(manifest_off)))
        .map_err(|e| format!("failed to seek {safe_path}: {e}"))?;
    let mut dir_buf = vec![0u8; dir_len];
    file.read_exact(&mut dir_buf)
        .map_err(|e| format!("failed to read FAR directory in {safe_path}: {e}"))?;
    Ok((manifest_off, dir_buf))
}

pub(super) fn read_far_directory(
    file: &mut std::fs::File,
    file_len: u64,
    header: &[u8],
    path: &Path,
) -> Result<(u32, Vec<far::Entry>), CliError> {
    let safe_path = sanitize_path_display(path);
    let (manifest_off, dir_buf) = read_far_directory_raw(file, file_len, header, path)?;
    let entries = far::directory(&dir_buf, file_len)
        .map_err(|e| format!("failed to parse FAR directory in {safe_path}: {e}"))?;
    Ok((manifest_off, entries))
}

/// Reads the uncompressed FAR member `entry`.
pub(super) fn read_far_member(
    file: &mut std::fs::File,
    entry: &far::Entry,
    manifest_off: u32,
    path: &Path,
) -> Result<Vec<u8>, CliError> {
    let safe_path = sanitize_path_display(path);
    let safe_entry = sanitize_single_line(&entry.name);
    if !entry.within_payload(manifest_off) {
        return Err(
            format!("FAR entry '{safe_entry}' in {safe_path} has out-of-bounds payload").into(),
        );
    }
    if entry.stored_size != entry.unpacked_size {
        return Err(format!(
            "compressed FAR entry '{safe_entry}' ({} stored / {} unpacked) is not supported",
            entry.stored_size, entry.unpacked_size
        )
        .into());
    }
    if u64::from(entry.stored_size) > far::MAX_MEMBER {
        return Err(format!(
            "FAR entry '{safe_entry}' exceeds maximum member size ({} > {})",
            entry.stored_size,
            far::MAX_MEMBER
        )
        .into());
    }
    file.seek(SeekFrom::Start(u64::from(entry.offset)))
        .map_err(|e| format!("failed to seek {safe_path}: {e}"))?;
    let mut member_bytes = vec![0u8; entry.stored_size as usize];
    file.read_exact(&mut member_bytes)
        .map_err(|e| format!("failed to read FAR entry '{safe_entry}' from {safe_path}: {e}"))?;
    Ok(member_bytes)
}

pub(super) fn bhav_matches_filter(id: u16, label: &str, filter_lower: &str) -> bool {
    if label.to_lowercase().contains(filter_lower) {
        return true;
    }
    let dec = id.to_string();
    if dec.contains(filter_lower) {
        return true;
    }
    let hex = format!("{id:#06x}");
    if hex.contains(filter_lower) {
        return true;
    }
    let hex_short = format!("{id:#x}");
    hex_short.contains(filter_lower)
}

pub(super) fn open_regular_file_nonblocking(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NONBLOCK: i32 = 0x0004;
        opts.custom_flags(O_NONBLOCK);
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "riscv64"
        )
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NONBLOCK: i32 = 0x0800;
        opts.custom_flags(O_NONBLOCK);
    }
    opts.open(path)
}

pub(super) fn read_regular_file_prefix(
    path: &Path,
) -> Result<(std::fs::File, u64, Vec<u8>), String> {
    let safe_path = sanitize_path_display(path);
    // Reject non-regular files (such as FIFOs/directories) before opening so a named pipe
    // cannot block waiting for a writer, then open non-blocking and re-verify the opened fd.
    let pre_meta =
        std::fs::metadata(path).map_err(|e| format!("failed to stat {safe_path}: {e}"))?;
    if !pre_meta.file_type().is_file() {
        return Err(format!("{safe_path} is not a regular file"));
    }
    let mut file = open_regular_file_nonblocking(path)
        .map_err(|e| format!("failed to open {safe_path}: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("failed to stat {safe_path}: {e}"))?;
    if !meta.file_type().is_file() {
        return Err(format!("{safe_path} is not a regular file"));
    }
    let file_len = meta.len();
    let mut header = Vec::with_capacity(16);
    (&mut file)
        .take(16)
        .read_to_end(&mut header)
        .map_err(|e| format!("failed to read {safe_path}: {e}"))?;
    Ok((file, file_len, header))
}

pub(super) fn read_bounded_iff_file(
    path: &Path,
    file: &mut std::fs::File,
    file_len: u64,
    header: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let safe_path = sanitize_path_display(path);
    if file_len > far::MAX_MEMBER {
        return Err(format!(
            "{safe_path} exceeds maximum IFF size ({file_len} bytes > {} bytes)",
            far::MAX_MEMBER
        ));
    }
    let mut bytes = Vec::with_capacity(file_len as usize);
    bytes.extend_from_slice(&header);
    let max_rest = far::MAX_MEMBER.saturating_sub(header.len() as u64);
    Read::by_ref(file)
        .take(max_rest.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read {safe_path}: {e}"))?;
    if bytes.len() as u64 > far::MAX_MEMBER {
        return Err(format!(
            "{safe_path} grew past maximum IFF size ({} bytes)",
            far::MAX_MEMBER
        ));
    }
    Ok(bytes)
}
