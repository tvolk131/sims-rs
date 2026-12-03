//! The default lawn (0x47b55c, seed 0) against the installed houses' saved
//! grass and target grass (Arry 6 and 7).

use sims_formats::iff::Iff;
use sims_formats::lot::Array;
use sims_sim::World;
use sims_sim::grass::{GRASS, TARGET_GRASS};
use std::fs;
use std::path::{Path, PathBuf};

#[expect(clippy::disallowed_methods, reason = "sort paths before using them")]
fn sorted(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    paths
}

/// The default lawn, 64 square, as the architecture's resize makes it
/// (0x477f70).
fn default_lawn() -> Vec<u8> {
    let mut world = World::empty();
    for id in [GRASS, TARGET_GRASS] {
        world.arrays.insert(
            id,
            Array {
                width: 64,
                height: 64,
                stride: 1,
                encoding: 0,
                data: vec![0; 64 * 64],
            },
        );
    }
    world.generate_grass(0).unwrap();
    world.arrays[&GRASS].data.clone()
}

/// The houses whose saved grass and target grass are both the default
/// lawn, by number, in every installed neighborhood.
const BOTH: [u32; 15] = [50, 51, 52, 53, 54, 55, 56, 59, 62, 65, 69, 72, 78, 79, 80];

/// The houses whose target grass is the default lawn but whose grass is
/// not (a lawn worn after it was generated: the target is where it grows
/// back to).
const TARGET_ONLY: [u32; 5] = [60, 64, 66, 68, 76];

/// The installed directories with houses: the template and the eight
/// neighborhoods.
const NEIGHBORHOODS: [&str; 9] = [
    "TemplateUserData",
    "UserData",
    "UserData2",
    "UserData3",
    "UserData4",
    "UserData5",
    "UserData6",
    "UserData7",
    "UserData8",
];

/// The houses in each whose grass and target grass both differ from the
/// default lawn.
const NEITHER: usize = 61;

/// The default lawn (seed 0, 0x1de48a) is, bit for bit, the saved grass
/// and target grass of 15 installed houses and the target grass of 5
/// more, the same houses in the template and every neighborhood.
#[test]
fn default_lawn_is_the_installed_lots_grass() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        return;
    };
    let root = PathBuf::from(root);
    let lawn = default_lawn();
    let mut neighborhoods = Vec::new();
    for directory in sorted(&root) {
        let houses = sorted(&directory.join("Houses"));
        if houses.is_empty() {
            continue;
        }
        neighborhoods.push(directory.file_name().unwrap().to_str().unwrap().to_owned());
        let (mut both, mut target_only, mut neither) = (Vec::new(), Vec::new(), 0);
        for path in houses {
            let name = path
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_ascii_lowercase();
            let Some(number) = name
                .strip_prefix("house")
                .and_then(|name| name.strip_suffix(".iff"))
                .and_then(|number| number.parse::<u32>().ok())
            else {
                continue;
            };
            let iff = Iff::parse(fs::read(&path).unwrap()).unwrap();
            let saved = |id| {
                let chunk = iff.get(b"Arry", id).unwrap();
                let array = Array::parse(iff.data(chunk)).unwrap();
                assert_eq!((array.width, array.height, array.stride), (64, 64, 1));
                array.data == lawn
            };
            match (saved(GRASS), saved(TARGET_GRASS)) {
                (true, true) => both.push(number),
                (false, true) => target_only.push(number),
                (true, false) => panic!("{}: grass without its target", path.display()),
                (false, false) => neither += 1,
            }
        }
        assert_eq!(both, BOTH, "{}", directory.display());
        assert_eq!(target_only, TARGET_ONLY, "{}", directory.display());
        assert_eq!(neither, NEITHER, "{}", directory.display());
    }
    assert_eq!(neighborhoods, NEIGHBORHOODS);
}
