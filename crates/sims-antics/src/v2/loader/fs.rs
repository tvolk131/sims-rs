//! Symlink-free, root-contained path resolution and file reads for module sources.

use super::*;

/// Resolves a relative dependency directory from `base_canon`, rejecting absolute paths
/// and any symlink component along the traversal.
pub(super) fn resolve_relative_dir_no_symlinks(
    base_canon: &Path,
    rel: &str,
    dep_name: &str,
) -> Result<PathBuf> {
    use std::path::Component;

    if rel.is_empty() {
        return Err(Error::new(format!(
            "[dependencies].{dep_name} path cannot be empty"
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(Error::new(format!(
            "[dependencies].{dep_name} must be a relative path, got '{}'",
            rel
        )));
    }
    let mut cur = base_canon.to_path_buf();
    for comp in rel_path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !cur.pop() {
                    return Err(Error::new(format!(
                        "[dependencies].{dep_name} path '{rel}' escapes filesystem root"
                    )));
                }
            }
            Component::Normal(seg) => {
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur).map_err(|e| {
                    Error::new(format!(
                        "failed to access dependency pack '{dep_name}' at {}: {e}",
                        cur.display()
                    ))
                })?;
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(Error::new(format!(
                        "dependency pack '{dep_name}' path component {} must be a real directory, not a symlink",
                        cur.display()
                    )));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(Error::new(format!(
                    "[dependencies].{dep_name} must be a relative path, got '{rel}'"
                )));
            }
        }
    }
    let final_meta = std::fs::symlink_metadata(&cur).map_err(|e| {
        Error::new(format!(
            "failed to access dependency pack '{dep_name}' at {}: {e}",
            cur.display()
        ))
    })?;
    if final_meta.file_type().is_symlink() || !final_meta.file_type().is_dir() {
        return Err(Error::new(format!(
            "dependency pack '{dep_name}' at {} must be a real directory, not a symlink",
            cur.display()
        )));
    }
    std::fs::canonicalize(&cur).map_err(|e| {
        Error::new(format!(
            "failed to resolve dependency pack '{dep_name}': {e}"
        ))
    })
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

/// Walks an uncanonicalized source path to catch symlinked ancestor components even when
/// `abs_file` does not lexically start with `base_to_check` or `root_canon` (e.g.
/// `/tmp/alias/sub/demo.antics` where `/tmp/alias -> /tmp/pack`).
pub(super) fn verify_no_symlink_ancestors_to_root(
    abs_file: &Path,
    base_to_check: &Path,
    root_canon: &Path,
) -> Result<()> {
    // 1. Check from the longest common lexical prefix with `base_to_check` down to `abs_file`
    //    (allows macOS's top-level `/var` / `/tmp` -> `/private/*` system symlinks while
    //    still catching any real symlink component like `/tmp/alias/...`).
    let mut common = PathBuf::new();
    for (a, b) in abs_file.components().zip(base_to_check.components()) {
        if a == b {
            common.push(a.as_os_str());
        } else {
            break;
        }
    }
    if let Ok(rel) = abs_file.strip_prefix(&common) {
        verify_no_symlink_components(&common, rel)?;
    }
    // 2. Also walk parent links upward while canonical path remains within `root_canon`
    //    (checking `symlink_metadata` at each step BEFORE testing canonical equality, so a
    //    symlink pointing directly to `root_canon` itself is rejected).
    let mut cur = abs_file;
    while std::fs::canonicalize(cur)
        .ok()
        .is_some_and(|c| c.starts_with(root_canon))
    {
        let meta = std::fs::symlink_metadata(cur)
            .map_err(|e| Error::new(format!("failed to inspect {}: {e}", cur.display())))?;
        if meta.file_type().is_symlink() && !is_macos_system_symlink(cur) {
            return Err(Error::new(format!(
                "refusing to follow symlink path component: {}",
                cur.display()
            )));
        }
        if std::fs::canonicalize(cur).ok().as_deref() == Some(root_canon) {
            break;
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    Ok(())
}

pub(super) fn verify_no_symlink_components(base: &Path, rel: &Path) -> Result<()> {
    use std::path::Component;
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur)
                    .map_err(|e| Error::new(format!("failed to inspect {}: {e}", cur.display())))?;
                if meta.file_type().is_symlink() && !is_macos_system_symlink(&cur) {
                    return Err(Error::new(format!(
                        "refusing to follow symlink path component: {}",
                        cur.display()
                    )));
                }
            }
            Component::ParentDir => {
                return Err(Error::new(format!(
                    "refusing '..' traversal component inside {}",
                    rel.display()
                )));
            }
            Component::RootDir | Component::Prefix(_) => {}
        }
    }
    Ok(())
}

pub(super) fn validate_ident_segment(seg: &str, span: Span) -> Result<()> {
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(Error::at(
            span,
            format!("invalid module path segment '{seg}'"),
        ));
    }
    Ok(())
}

pub(super) fn resolve_module_file_in_root(
    root_canon: &Path,
    mod_segs: &[String],
    span: Span,
) -> Result<PathBuf> {
    if mod_segs.is_empty() {
        return Err(Error::at(span, "module path must specify a module name"));
    }
    let mut candidates = Vec::new();
    let mut push_candidates = |segs: &[String]| {
        let last = segs.last().expect("non-empty");
        let prefix = &segs[..segs.len() - 1];

        let mut direct_file: Vec<String> = prefix.to_vec();
        direct_file.push(format!("{last}.antics"));
        candidates.push(direct_file);

        let mut direct_mod: Vec<String> = segs.to_vec();
        direct_mod.push("mod.antics".to_owned());
        candidates.push(direct_mod);

        let mut direct_obj: Vec<String> = segs.to_vec();
        direct_obj.push("object.antics".to_owned());
        candidates.push(direct_obj);

        let mut src_file: Vec<String> = vec!["src".to_owned()];
        src_file.extend(prefix.iter().cloned());
        src_file.push(format!("{last}.antics"));
        candidates.push(src_file);

        let mut src_mod: Vec<String> = vec!["src".to_owned()];
        src_mod.extend(segs.iter().cloned());
        src_mod.push("mod.antics".to_owned());
        candidates.push(src_mod);
    };

    push_candidates(mod_segs);
    let kebab_segs: Vec<String> = mod_segs.iter().map(|s| s.replace('_', "-")).collect();
    if kebab_segs != mod_segs {
        push_candidates(&kebab_segs);
    }

    let mut found = BTreeSet::new();
    for candidate in &candidates {
        if let Some(path) = try_contained_regular_file(root_canon, candidate, span)? {
            found.insert(path);
        }
    }
    match found.len() {
        0 => Err(Error::at(
            span,
            format!(
                "could not find module '{}' under pack root {}",
                mod_segs.join("::"),
                root_canon.display()
            ),
        )),
        1 => Ok(found.into_iter().next().expect("len == 1")),
        _ => Err(Error::at(
            span,
            format!(
                "ambiguous module '{}' matched multiple files under {}",
                mod_segs.join("::"),
                root_canon.display()
            ),
        )),
    }
}

fn try_contained_regular_file(
    root_canon: &Path,
    rel_parts: &[String],
    span: Span,
) -> Result<Option<PathBuf>> {
    let mut cur = root_canon.to_path_buf();
    for (idx, part) in rel_parts.iter().enumerate() {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(Error::at(
                        span,
                        format!(
                            "refusing to follow symlink while resolving module: {}",
                            cur.display()
                        ),
                    ));
                }
                let is_last = idx + 1 == rel_parts.len();
                if is_last && !meta.file_type().is_file() {
                    return Ok(None);
                }
                if !is_last && !meta.file_type().is_dir() {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(Error::at(
                    span,
                    format!("failed to inspect {}: {e}", cur.display()),
                ));
            }
        }
    }
    let canon = std::fs::canonicalize(&cur).map_err(|e| {
        Error::at(
            span,
            format!("failed to canonicalize {}: {e}", cur.display()),
        )
    })?;
    if !canon.starts_with(root_canon) {
        return Err(Error::at(
            span,
            format!(
                "resolved module path {} escapes pack root {}",
                canon.display(),
                root_canon.display()
            ),
        ));
    }
    Ok(Some(canon))
}

pub(crate) fn read_regular_file_checked(path: &Path, root_canon: &Path) -> Result<String> {
    use std::io::Read;

    let pre_meta = std::fs::symlink_metadata(path)
        .map_err(|e| Error::new(format!("failed to stat {}: {e}", path.display())))?;
    if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
        return Err(Error::new(format!(
            "expected regular file at {}",
            path.display()
        )));
    }
    let canon = std::fs::canonicalize(path)
        .map_err(|e| Error::new(format!("failed to resolve {}: {e}", path.display())))?;
    if !canon.starts_with(root_canon) {
        return Err(Error::new(format!(
            "file {} escapes root {}",
            canon.display(),
            root_canon.display()
        )));
    }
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
    let mut file = opts
        .open(&canon)
        .map_err(|e| Error::new(format!("failed to open {}: {e}", canon.display())))?;
    let open_meta = file
        .metadata()
        .map_err(|e| Error::new(format!("failed to stat open {}: {e}", canon.display())))?;
    if !open_meta.file_type().is_file() {
        return Err(Error::new(format!(
            "expected regular file at {}",
            canon.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if open_meta.dev() != pre_meta.dev() || open_meta.ino() != pre_meta.ino() {
            return Err(Error::new(format!(
                "file {} changed between validation and open",
                canon.display()
            )));
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| Error::new(format!("failed to read {}: {e}", canon.display())))?;
    Ok(text)
}
