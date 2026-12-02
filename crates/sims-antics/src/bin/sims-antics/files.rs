//! Contained output directories and files, and path, text and stdout helpers.

use super::*;

/// A comment naming IDs shared by several BHAV chunks, if any.
pub(super) fn duplicates_note(
    duplicates: &std::collections::BTreeMap<u16, usize>,
) -> Option<String> {
    if duplicates.is_empty() {
        return None;
    }
    let ids: Vec<String> = duplicates
        .iter()
        .map(|(id, count)| format!("{id} ({count} chunks)"))
        .collect();
    Some(format!(
        "// duplicate BHAV IDs: {}; each shows the last chunk in file order, the one the VM keeps",
        ids.join(", ")
    ))
}

fn is_macos_system_symlink(path: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    if path.components().count() != 2 {
        return false;
    }
    std::fs::canonicalize(path)
        .map(|canon| canon.starts_with("/private/"))
        .unwrap_or(false)
}

/// Ensures `path` exists as a real directory by walking every component one step at a time,
/// refusing to traverse or create through any symlink ancestor (except macOS's top-level
/// `/var` / `/tmp` -> `/private/*` system firmlinks), and verifying containment under
/// `expected_parent_canon` when provided.
pub(super) fn ensure_real_dir(
    path: &Path,
    expected_parent_canon: Option<&Path>,
) -> Result<PathBuf, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("failed to resolve current directory: {e}"))?
            .join(path)
    };

    let mut cur = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => {
                cur.push(p.as_os_str());
                continue;
            }
            Component::RootDir => {
                cur.push(comp.as_os_str());
                continue;
            }
            Component::CurDir => continue,
            Component::ParentDir => {
                if !cur.pop() {
                    return Err(format!("invalid output path {}", path.display()));
                }
                continue;
            }
            Component::Normal(part) => cur.push(part),
        }

        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    if !is_macos_system_symlink(&cur) {
                        return Err(format!(
                            "refusing to write through symlink path {}",
                            cur.display()
                        ));
                    }
                } else if !meta.file_type().is_dir() {
                    return Err(format!(
                        "refusing to write through non-directory path {}",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&cur)
                    .map_err(|err| format!("failed to create {}: {err}", cur.display()))?;
            }
            Err(e) => {
                return Err(format!("failed to inspect {}: {e}", cur.display()));
            }
        }
    }

    let final_meta = std::fs::symlink_metadata(&cur)
        .map_err(|e| format!("failed to inspect {}: {e}", cur.display()))?;
    if final_meta.file_type().is_symlink() || !final_meta.file_type().is_dir() {
        return Err(format!(
            "refusing to write through non-directory or symlink path {}",
            cur.display()
        ));
    }

    let canon = std::fs::canonicalize(&cur)
        .map_err(|e| format!("failed to resolve {}: {e}", cur.display()))?;
    if let Some(parent) = expected_parent_canon
        && !canon.starts_with(parent)
    {
        return Err(format!(
            "output directory {} escapes root {}",
            canon.display(),
            parent.display()
        ));
    }
    Ok(canon)
}

/// Writes `bytes` into `parent_canon/<filename>` via an exclusive temp file (`O_CREAT | O_EXCL`)
/// followed by atomic rename, refusing to create or overwrite any symlink or non-regular file and
/// verifying parent directory identity `(dev, ino)` before commit.
pub(super) fn write_contained_file(
    parent_canon: &Path,
    filename: &str,
    bytes: &[u8],
) -> Result<(), String> {
    write_contained_file_verified(parent_canon, None, None, filename, bytes)
}

/// Like [`write_contained_file`], also re-verifying every ancestor directory component against
/// `expected_root` and confirming both `expected_root` and `parent_canon` still match their
/// preflight [`FileIdentity`] immediately before creating the temp file and before atomic rename.
pub(super) fn write_contained_file_verified(
    parent_canon: &Path,
    expected_root: Option<(&Path, &FileIdentity)>,
    expected_parent_id: Option<&FileIdentity>,
    filename: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let mut comps = Path::new(filename).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => {
            return Err(format!("invalid output filename '{filename}'"));
        }
    }

    let verify_ancestors_and_identity = || -> Result<(), String> {
        if let Some((root_canon, root_id)) = expected_root {
            let re_root = ensure_real_dir(root_canon, None)?;
            if re_root != root_canon {
                return Err(format!(
                    "output root {} moved during batch execution",
                    root_canon.display()
                ));
            }
            let cur_root_id = FileIdentity::of_path(root_canon).map_err(|e| {
                format!(
                    "failed to re-inspect output root {}: {e}",
                    root_canon.display()
                )
            })?;
            if &cur_root_id != root_id {
                return Err(format!(
                    "output root {} was replaced during batch execution",
                    root_canon.display()
                ));
            }
        }
        let re_parent = ensure_real_dir(parent_canon, expected_root.map(|(r, _)| r))?;
        if re_parent != parent_canon {
            return Err(format!(
                "output directory {} moved or was replaced by a symlink",
                parent_canon.display()
            ));
        }
        Ok(())
    };

    verify_ancestors_and_identity()?;

    let parent_pin = std::fs::File::open(parent_canon).map_err(|e| {
        format!(
            "failed to pin output directory {}: {e}",
            parent_canon.display()
        )
    })?;
    let parent_meta = parent_pin.metadata().map_err(|e| {
        format!(
            "failed to stat output directory {}: {e}",
            parent_canon.display()
        )
    })?;
    if !parent_meta.file_type().is_dir() {
        return Err(format!(
            "output parent {} is not a directory",
            parent_canon.display()
        ));
    }
    if let Some(expected_id) = expected_parent_id {
        let opened_id = FileIdentity::of_open(&parent_pin, parent_canon).map_err(|e| {
            format!(
                "failed to identify output directory {}: {e}",
                parent_canon.display()
            )
        })?;
        if &opened_id != expected_id {
            return Err(format!(
                "output directory {} was replaced after preflight",
                parent_canon.display()
            ));
        }
    }

    let verify_parent_unchanged = || -> Result<(), String> {
        verify_ancestors_and_identity()?;
        let cur_meta = std::fs::symlink_metadata(parent_canon).map_err(|e| {
            format!(
                "failed to re-inspect output directory {}: {e}",
                parent_canon.display()
            )
        })?;
        if cur_meta.file_type().is_symlink() || !cur_meta.file_type().is_dir() {
            return Err(format!(
                "output directory {} was replaced by a symlink or non-directory",
                parent_canon.display()
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if cur_meta.dev() != parent_meta.dev() || cur_meta.ino() != parent_meta.ino() {
                return Err(format!(
                    "output directory {} changed during write",
                    parent_canon.display()
                ));
            }
        }
        if let Some(expected_id) = expected_parent_id {
            let cur_id = FileIdentity::from_metadata(&cur_meta, parent_canon).map_err(|e| {
                format!(
                    "failed to re-identify output directory {}: {e}",
                    parent_canon.display()
                )
            })?;
            if &cur_id != expected_id {
                return Err(format!(
                    "output directory {} changed during write",
                    parent_canon.display()
                ));
            }
        }
        Ok(())
    };

    verify_parent_unchanged()?;
    let dest = parent_canon.join(filename);
    let existing_perms = match std::fs::symlink_metadata(&dest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(format!(
                    "refusing to overwrite symlink or non-regular file {}",
                    dest.display()
                ));
            }
            Some(meta.permissions())
        }
        Err(_) => None,
    };

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".sims-antics-tmp-{}-{seq}", std::process::id());
    let tmp_path = parent_canon.join(tmp_name);
    let mut open_opts = std::fs::OpenOptions::new();
    open_opts.write(true).create_new(true);
    #[cfg(unix)]
    if existing_perms.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        // Start restrictive when replacing an existing file so a 0600 file's contents are
        // never briefly world-readable before original permissions are restored below.
        open_opts.mode(0o600);
    }
    let mut tmp_file = open_opts
        .open(&tmp_path)
        .map_err(|e| format!("failed to create temp file {}: {e}", tmp_path.display()))?;
    if let Err(e) = tmp_file.write_all(bytes) {
        drop(tmp_file);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed to write {}: {e}", tmp_path.display()));
    }
    if let Some(perms) = existing_perms
        && let Err(e) = tmp_file.set_permissions(perms)
    {
        drop(tmp_file);
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to preserve permissions on {}: {e}",
            tmp_path.display()
        ));
    }
    drop(tmp_file);

    // Re-verify parent identity and destination immediately before atomic rename.
    if let Err(e) = verify_parent_unchanged() {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Ok(meta) = std::fs::symlink_metadata(&dest)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "refusing to overwrite symlink or non-regular file {}",
            dest.display()
        ));
    }
    if let Err(e) = std::fs::rename(&tmp_path, &dest) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("failed to commit {}: {e}", dest.display()));
    }
    Ok(())
}

pub(super) fn parse_path_and_optional_pack(
    args: &[OsString],
    cmd_name: &str,
) -> Result<(PathBuf, Option<PathBuf>), CliError> {
    let mut target_path: Option<PathBuf> = None;
    let mut pack_dir: Option<PathBuf> = None;
    let mut end_of_flags = false;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_os_str();
        if !end_of_flags {
            if let Some(s) = arg.to_str() {
                match s {
                    "-h" | "--help" => {
                        print_usage();
                        return Err(CliError::BrokenPipe);
                    }
                    "--" => {
                        end_of_flags = true;
                        i += 1;
                        continue;
                    }
                    "--pack" | "-p" => {
                        if pack_dir.is_some() {
                            return Err("duplicate --pack flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing directory path after --pack".to_owned())?;
                        pack_dir = Some(PathBuf::from(val));
                        i += 2;
                        continue;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("unknown flag '{other}'").into());
                    }
                    _ => {}
                }
            } else if os_arg_starts_with_dash(arg) {
                return Err(
                    "unknown non-UTF-8 flag (use '--' before file paths starting with '-')"
                        .to_owned()
                        .into(),
                );
            }
        }
        if target_path.is_some() {
            return Err(format!("unexpected extra argument '{}'", Path::new(arg).display()).into());
        }
        target_path = Some(PathBuf::from(arg));
        i += 1;
    }
    let target_path = target_path.ok_or_else(|| {
        print_usage();
        format!("{cmd_name} requires a path argument")
    })?;
    Ok((target_path, pack_dir))
}

/// Reads a regular UTF-8 text file safely without following symlinks or blocking on FIFOs.
pub(super) fn read_regular_text_file(path: &Path) -> Result<String, CliError> {
    let safe_path = sanitize_path_display(path);
    let pre_meta =
        std::fs::symlink_metadata(path).map_err(|e| format!("failed to stat {safe_path}: {e}"))?;
    if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
        return Err(format!(
            "{safe_path} is not a regular file (refusing symlinks and special files)"
        )
        .into());
    }
    let mut file = open_regular_file_nonblocking(path)
        .map_err(|e| format!("failed to open {safe_path}: {e}"))?;
    let open_meta = file
        .metadata()
        .map_err(|e| format!("failed to stat {safe_path}: {e}"))?;
    if !open_meta.file_type().is_file() {
        return Err(format!("{safe_path} is not a regular file").into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if open_meta.dev() != pre_meta.dev() || open_meta.ino() != pre_meta.ino() {
            return Err(format!("{safe_path} changed between validation and open").into());
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| format!("failed to read {safe_path}: {e}"))?;
    Ok(text)
}

pub(super) fn write_stdout_line(line: &str) -> Result<(), CliError> {
    let mut out = OutWriter::stdout();
    out.writeln_str(line)?;
    out.flush()
}
