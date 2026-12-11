//! `Game::open` reports the first of its load errors in the order the
//! loads were once made one after another, however its parallel stages
//! finish.

use super::*;

/// A copy of the install made of links to it, without `GameData/floors.iff`.
/// Removed when dropped.
struct WithoutFloors(PathBuf);

impl WithoutFloors {
    fn new(install: &Path) -> Self {
        let root = std::env::temp_dir()
            .join(format!(
                "sims-game-open-errors-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ))
            .join("install");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("GameData")).expect("make the copy");
        let link = |from: &Path, to: &Path| {
            std::os::unix::fs::symlink(from, to).expect("link into the copy");
        };
        for entry in std::fs::read_dir(install).expect("read the install") {
            let entry = entry.expect("install entry");
            if entry.file_name() != "GameData" {
                link(&entry.path(), &root.join(entry.file_name()));
            }
        }
        for entry in std::fs::read_dir(install.join("GameData")).expect("read GameData") {
            let entry = entry.expect("GameData entry");
            if !entry.file_name().eq_ignore_ascii_case("floors.iff") {
                link(
                    &entry.path(),
                    &root.join("GameData").join(entry.file_name()),
                );
            }
        }
        Self(root)
    }
}

impl Drop for WithoutFloors {
    fn drop(&mut self) {
        if let Some(parent) = self.0.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }
}

#[test]
fn a_missing_base_asset_is_the_error_open_reports() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let copy = WithoutFloors::new(&install);
    let error = match Game::open(&Options {
        house: goth_house(&copy.0),
        install: copy.0.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    }) {
        Ok(_) => panic!("the lot opened without its floors"),
        Err(error) => error,
    };
    assert!(
        error.contains("floors.iff"),
        "the base-asset error comes first: {error}"
    );
}
