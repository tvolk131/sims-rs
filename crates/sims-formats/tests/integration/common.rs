//! Helpers shared by the `sims-formats` integration tests. No game data.

use std::fs;
use std::path::{Path, PathBuf};

use sims_formats::far;

/// Walks `dir` in sorted listing order, entering each directory where it
/// is listed. Each file whose lower-cased path `keep_file` accepts goes to
/// `visit`, labelled by that path. Each `.far` archive with a manifest
/// gives `visit` the members inside its payload whose names
/// `keep_member` accepts, labelled `path:name`.
// The listing is sorted before use.
#[allow(clippy::disallowed_methods)]
pub fn walk_install(
    dir: &Path,
    keep_file: &dyn Fn(&str) -> bool,
    keep_member: &dyn Fn(&str) -> bool,
    visit: &mut dyn FnMut(&str, Vec<u8>),
) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk_install(&path, keep_file, keep_member, visit);
            continue;
        }
        let name = path.to_string_lossy().to_lowercase();
        if keep_file(&name) {
            visit(&name, fs::read(&path).unwrap());
        } else if name.ends_with(".far") {
            let bytes = fs::read(&path).unwrap();
            let len = bytes.len() as u64;
            let Ok(offset) = far::manifest_offset(&bytes, len) else {
                continue;
            };
            let directory = far::directory(&bytes[offset as usize..], len).unwrap();
            for entry in directory {
                if !entry.within_payload(offset) || !keep_member(&entry.name) {
                    continue;
                }
                let start = entry.offset as usize;
                let member = bytes[start..start + entry.stored_size as usize].to_vec();
                visit(&format!("{name}:{}", entry.name), member);
            }
        }
    }
}
