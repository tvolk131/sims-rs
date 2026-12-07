//! Files the game keeps for a saves file, beside it.
//!
//! Each saves file (`slot.redb`) has a folder named for its whole file
//! name, `slot.redb.userdata`, so saves files whose names differ only in
//! extension (`slot.redb`, `slot.backup`) never share a file.

use std::path::{Path, PathBuf};

/// `<saves file name>.userdata`, beside `saves`.
pub fn userdata_dir(saves: &Path) -> PathBuf {
    let mut dir = saves.as_os_str().to_owned();
    dir.push(".userdata");
    PathBuf::from(dir)
}

/// Where the user's Options (`Options.iff`, `Optn` 128) are saved:
/// `<saves file name>.userdata/Options.iff`.
pub fn options_path(saves: &Path) -> PathBuf {
    userdata_dir(saves).join("Options.iff")
}

/// Where exported HTML household and neighborhood web pages are written when
/// **Export HTML** (`opt+5`) is enabled: `<saves file name>.userdata/Web Pages`.
pub fn web_pages_dir(saves: &Path) -> PathBuf {
    userdata_dir(saves).join("Web Pages")
}

/// The Options file to load: [`options_path`] once it exists, else None.
pub fn options_to_load(saves: &Path) -> Option<PathBuf> {
    Some(options_path(saves)).filter(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "sims-game-user-files-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("temp dir");
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saves_files_differing_in_extension_keep_their_own_options() {
        let dir = Path::new("/saves");
        let redb = options_path(&dir.join("slot.redb"));
        let backup = options_path(&dir.join("slot.backup"));
        assert_eq!(redb, dir.join("slot.redb.userdata/Options.iff"));
        assert_eq!(backup, dir.join("slot.backup.userdata/Options.iff"));
        assert_eq!(
            web_pages_dir(&dir.join("slot.redb")),
            dir.join("slot.redb.userdata/Web Pages")
        );
        assert_eq!(
            web_pages_dir(&dir.join("slot.backup")),
            dir.join("slot.backup.userdata/Web Pages")
        );
    }

    #[test]
    fn options_load_only_from_the_folder() {
        let dir = TempDir::new("options");
        let saves = dir.0.join("slot.redb");
        assert_eq!(options_to_load(&saves), None, "no options yet");

        let sibling = dir.0.join("slot.options.iff");
        std::fs::write(&sibling, b"sibling").expect("sibling options");
        assert_eq!(options_to_load(&saves), None, "a sibling file is not read");

        let new = options_path(&saves);
        std::fs::create_dir_all(new.parent().expect("a folder")).expect("folder");
        std::fs::write(&new, b"new").expect("new options");
        assert_eq!(options_to_load(&saves), Some(new));
    }
}
