//! The download folders whose sound modules load (`0x43bdc5`).
//!
//! The startup's download loop (`0x414462..0x414485`) lists `*.hit` in
//! each folder of a list `0x43bdc5` makes from the content scan's object
//! records: the folder of each downloaded object file, in the scan's
//! order, each once (compared without case, `0x46f874`).
//! [`download_folders`] makes that list from an [`Index`], and
//! [`load_modules`] hands it to [`Module::load_with_downloads`], so a
//! module in a download folder that holds no object is never read, nor is
//! one in a folder below an object's folder.

use super::*;
use sims_content::{Index, Install};
use sims_formats::iff::Iff;

/// The mount the downloaded objects come from (`0x43c609`).
const DOWNLOADS: &str = "Downloads";

/// The download folders of the install at `root`, as
/// [`download_folders`] finds them. An install that cannot be indexed
/// has none: its download modules are not read.
pub(super) fn install_download_folders(root: &Path) -> Vec<String> {
    Install::detect(root)
        .and_then(|install| Index::build(&install))
        .map(|index| download_folders(&index))
        .unwrap_or_default()
}

/// The folders of the Downloads mount's object files, relative to the
/// install root with `\` separators, in the index's order (the object
/// scan's), each once, compared ignoring ASCII case.
///
/// An object file is an `.iff` file, loose or in an archive (whose
/// folder is the archive's, and the folders of the member's name), with
/// an object definition the registration
/// keeps: one whose bytes `0x20..0x22`, zero past its end, are both 0, as
/// `sims-content`'s download providers take them (`0x43b89c`). A file
/// that cannot be read or parsed is skipped, as the content scan skips
/// it.
pub(super) fn download_folders(index: &Index) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for resource in &index.resources {
        let downloads = index
            .mounts
            .get(resource.mount)
            .is_some_and(|mount| mount.path.eq_ignore_ascii_case(DOWNLOADS));
        if !downloads || !resource.file_name().to_ascii_lowercase().ends_with(".iff") {
            continue;
        }
        let Some(folder) = folder_of(&index.root, resource) else {
            continue;
        };
        // `0x46f874` compares ASCII letters without case, as `sims-audio`'s
        // `files::key` does; other letters stay as they are.
        let key = folder.to_ascii_lowercase();
        if seen.contains(&key) || !holds_an_object(resource) {
            continue;
        }
        seen.insert(key);
        folders.push(folder);
    }
    folders
}

/// The folder of `resource` relative to `root`, with `\` separators: a
/// loose file's folder, or for an archive member the archive's folder and
/// then the folders the member's name holds (`0x5b9dbc` mounts a member
/// named `Pets\Bed.iff` in the archive's folder's `Pets`).
fn folder_of(root: &Path, resource: &sims_content::Resource) -> Option<String> {
    let parent = resource.path.strip_prefix(root).ok()?.parent()?;
    let mut parts: Vec<String> = parent
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if let Some(member) = &resource.member {
        let mut inner: Vec<&str> = member.name.split(['\\', '/']).collect();
        inner.pop();
        parts.extend(
            inner
                .into_iter()
                .filter(|p| !p.is_empty())
                .map(str::to_owned),
        );
    }
    Some(parts.join("\\"))
}

/// Whether `resource` holds an object definition the registration keeps.
fn holds_an_object(resource: &sims_content::Resource) -> bool {
    let Ok(bytes) = resource.read() else {
        return false;
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return false;
    };
    let Ok(definitions) = iff.resource_order(b"OBJD") else {
        return false;
    };
    let data: Vec<&[u8]> = definitions.iter().map(|chunk| iff.data(chunk)).collect();
    // A short definition stops the file's registration (`0x43b89c`).
    if data.iter().any(|data| data.len() < 4) {
        return false;
    }
    data.iter()
        .any(|data| data.iter().skip(0x20).take(2).all(|&byte| byte == 0))
}

/// The install's sound modules: the base game's and the expansions', and
/// those of the download folders listed, in `folders`' order
/// ([`Module::load_with_downloads`]).
pub(super) fn load_modules(files: &SoundFiles, folders: &[String]) -> Result<Vec<Module>, String> {
    let folders: Vec<&str> = folders.iter().map(String::as_str).collect();
    Module::load_with_downloads(files, &folders).map_err(|e| format!("sound modules: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::iff::{ChunkData, write};
    use std::path::PathBuf;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("sims-game-sound-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }

        fn put(&self, path: &str, bytes: &[u8]) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
            std::fs::write(path, bytes).expect("file");
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An object file of one definition whose byte 0x20 is `filter`.
    fn object_file(filter: u8) -> Vec<u8> {
        let mut data = vec![0; 0x40];
        data[0x20] = filter;
        write(&[ChunkData {
            tag: *b"OBJD",
            id: 128,
            flags: 0x10,
            label: String::new(),
            data,
        }])
        .expect("an object file")
    }

    /// A FAR 1a archive of stored `members`, its directory after them.
    fn far(members: &[(&str, &[u8])]) -> Vec<u8> {
        let payload: usize = members.iter().map(|(_, bytes)| bytes.len()).sum();
        let mut out = b"FAR!byAZ".to_vec();
        out.extend(1u32.to_le_bytes());
        out.extend(u32::try_from(16 + payload).expect("small").to_le_bytes());
        let mut offset = 16u32;
        let mut directory = u32::try_from(members.len())
            .expect("few")
            .to_le_bytes()
            .to_vec();
        for (name, bytes) in members {
            let len = u32::try_from(bytes.len()).expect("small");
            out.extend_from_slice(bytes);
            directory.extend(len.to_le_bytes());
            directory.extend(len.to_le_bytes());
            directory.extend(offset.to_le_bytes());
            directory.extend(u32::try_from(name.len()).expect("short").to_le_bytes());
            directory.extend(name.as_bytes());
            offset += len;
        }
        out.extend(directory);
        out
    }

    /// A module with no tracks, with its empty HSM and HOT files.
    fn put_module(dir: &TempDir, stem: &str) {
        let mut hit = b"HIT!".to_vec();
        hit.extend(1u32.to_le_bytes());
        hit.extend(8u32.to_le_bytes());
        hit.extend(b"TRAX");
        hit.push(12);
        dir.put(&format!("{stem}.hit"), &hit);
        dir.put(&format!("{stem}.hsm"), b"");
        dir.put(&format!("{stem}.hot"), b"");
    }

    /// `0x43bdc5`, `0x414462..0x414485`: only the folders that hold a
    /// downloaded object list their modules, and only those directly in
    /// them. The others are never read, so their broken files are no
    /// error, where loading every module fails on them.
    #[test]
    fn only_the_download_folders_of_objects_load_their_modules() {
        let dir = TempDir::new("downloads");
        dir.put("GameData/Behavior.iff", b"");
        std::fs::create_dir_all(dir.0.join("GameData/Objects")).expect("objects");
        dir.put("Downloads/Kept/Chair.iff", &object_file(0));
        put_module(&dir, "Downloads/Kept/Song");
        dir.put("Downloads/Kept/Deeper/Below.hit", b"never read");
        dir.put("Downloads/Also/Lamp.iff", &object_file(0));
        put_module(&dir, "Downloads/Also/Tune");
        // The registration drops a definition whose bytes 0x20..0x22 are
        // not 0, and its file then lists no folder.
        dir.put("Downloads/Dropped/Gone.iff", &object_file(1));
        dir.put("Downloads/Dropped/Never.hit", b"never read");
        dir.put("Downloads/Empty/Never.hit", b"never read");
        // An archive member named with a folder is in that folder of the
        // archive's (`0x5b9dbc`): `Downloads\Pets`, not `Downloads`.
        dir.put(
            "Downloads/Props.far",
            &far(&[("Pets\\Bed.iff", &object_file(0))]),
        );
        put_module(&dir, "Downloads/Pets/Purr");
        dir.put("Downloads/Root.hit", b"never read");

        let install = Install::detect(&dir.0).expect("an install");
        let index = Index::build(&install).expect("indexed");
        let mut folders = download_folders(&index);
        assert_eq!(install_download_folders(&dir.0), folders);
        folders.sort();
        assert_eq!(
            folders,
            ["Downloads\\Also", "Downloads\\Kept", "Downloads\\Pets"]
        );

        let files = SoundFiles::scan(&dir.0).expect("sound files");
        assert!(Module::load_all(&files).is_err(), "every module is read");
        let modules = load_modules(&files, &folders).expect("the listed modules");
        let mut names: Vec<String> = modules
            .iter()
            .map(|m| m.name.to_lowercase().replace('/', "\\"))
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "downloads\\also\\tune",
                "downloads\\kept\\song",
                "downloads\\pets\\purr"
            ]
        );
        // Listed in another order, the downloads follow it.
        let reversed: Vec<String> = folders.iter().rev().cloned().collect();
        let order: Vec<String> = load_modules(&files, &reversed)
            .expect("the listed modules")
            .iter()
            .map(|m| m.name.to_lowercase().replace('/', "\\"))
            .collect();
        assert_eq!(
            order,
            [
                "downloads\\pets\\purr",
                "downloads\\kept\\song",
                "downloads\\also\\tune"
            ]
        );
        // No folder: no download module.
        assert!(load_modules(&files, &[]).expect("none").is_empty());
    }
}
