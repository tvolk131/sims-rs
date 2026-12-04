//! The order modules load in: a directory's listing, and the downloads'
//! directories (`Module::arrange_downloads`).

use sims_audio::files::{Entry, SoundFiles, Source};
use sims_audio::module::{Module, listing_key};

fn named(name: &str) -> Module {
    let mut hit = b"HIT!".to_vec();
    hit.extend(1u32.to_le_bytes());
    hit.extend(8u32.to_le_bytes());
    hit.extend(b"TRAX");
    hit.push(12);
    Module::parse(name, &hit, b"", b"").unwrap()
}

fn names(modules: &[Module]) -> Vec<&str> {
    modules.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn a_directory_lists_its_names_in_upper_case_order() {
    let mut list = vec!["downloads\\a\\aa", "downloads\\a\\a_b", "downloads\\a\\a"];
    list.sort_by_key(|n| listing_key(n));
    // `_` (0x5f) sorts after `A` (0x41): NTFS compares upper case.
    assert_eq!(
        list,
        ["downloads\\a\\a", "downloads\\a\\aa", "downloads\\a\\a_b"]
    );
    // Lower case would put it first.
    let mut lower = list.clone();
    lower.sort_unstable();
    assert_eq!(lower[1], "downloads\\a\\a_b");
    // Directories still go by directory: a deeper one is its own.
    assert!(listing_key("sounddata\\z") < listing_key("sounddata\\sub\\a"));
    assert!(listing_key("sounddata\\z") < listing_key("sounddatab\\a"));
    assert_eq!(listing_key("root"), (String::new(), "ROOT.HIT".to_owned()));
}

#[test]
fn downloads_follow_their_folders_first_mention_then_their_names() {
    let modules = [
        "downloads\\b\\zed",
        "sounddata\\simssound",
        "downloads\\a\\x_y",
        "downloads\\a\\xa",
        "expansionpack\\sounds",
        "downloads\\b\\alpha",
        "downloads\\c\\never",
        "downloads\\a\\deeper\\below",
    ]
    .map(named)
    .to_vec();
    let arranged = Module::arrange_downloads(
        modules,
        // `B` and `b\` are one folder; `A\` comes after it.
        &["Downloads\\B", "downloads/a/", "downloads\\b\\"],
    );
    assert_eq!(
        names(&arranged),
        [
            // Base and expansion modules stay as they were.
            "sounddata\\simssound",
            "expansionpack\\sounds",
            // Folder b first, by name; then a, `_` after `A`.
            "downloads\\b\\alpha",
            "downloads\\b\\zed",
            "downloads\\a\\xa",
            "downloads\\a\\x_y",
            // No object in c, and a folder's subfolders are not listed:
            // neither loads.
        ]
    );
}

#[test]
fn a_semicolon_in_a_download_folder_is_part_of_its_name() {
    let modules = ["dl\\a;b\\one", "dl\\a\\two", "b\\three"]
        .map(named)
        .to_vec();
    // The folder is listed as it is, never split into `dl\a` and `b`.
    let arranged = Module::arrange_downloads(modules.clone(), &["dl\\a;b\\"]);
    assert_eq!(names(&arranged), ["dl\\a;b\\one"]);
    let arranged = Module::arrange_downloads(modules, &["dl\\a", "b"]);
    assert_eq!(names(&arranged), ["dl\\a\\two", "b\\three"]);
}

#[test]
fn no_folders_keep_only_the_base_and_expansion_modules() {
    let modules = ["sounddata\\sims", "loose", "expansionshared\\sound\\x"]
        .map(named)
        .to_vec();
    assert_eq!(
        names(&Module::arrange_downloads(modules.clone(), &[])),
        ["sounddata\\sims", "expansionshared\\sound\\x"]
    );
    // The root itself can be a folder.
    assert_eq!(
        names(&Module::arrange_downloads(modules, &[""])),
        ["sounddata\\sims", "expansionshared\\sound\\x", "loose"]
    );
}

#[test]
fn the_listing_compares_whole_file_names_with_their_extension() {
    // `A!.HIT` comes before `A.HIT`: `!` (0x21) is below `.` (0x2e).
    let modules = ["dl\\a", "dl\\a!", "dl\\a_"].map(named).to_vec();
    assert_eq!(
        names(&Module::arrange_downloads(modules, &["dl"])),
        ["dl\\a!", "dl\\a", "dl\\a_"]
    );
    assert!(listing_key("dl\\a!") < listing_key("dl\\a"));
}

#[test]
fn module_names_are_compared_in_key_form() {
    // A name given with `/` and in mixed case is still in its folder.
    let modules = ["Downloads/A/One", "downloads/b/two"].map(named).to_vec();
    assert_eq!(
        names(&Module::arrange_downloads(modules, &["downloads\\a"])),
        ["Downloads/A/One"]
    );
    assert_eq!(listing_key("Dl/X"), listing_key("dl\\x"));
}

#[test]
fn download_modules_in_no_listed_folder_are_never_read() {
    // A HIT file with no HSM or HOT file beside it, and nothing to read.
    let mut files = SoundFiles::default();
    files.insert(Entry {
        path: "downloads\\ghost\\ghost.hit".into(),
        source: Source::Loose("no such file".into()),
    });
    assert!(Module::load_all(&files).is_err());
    let loaded = Module::load_with_downloads(&files, &["downloads\\other"]).unwrap();
    assert!(loaded.is_empty());
    // Listed, it is read, and its missing files are an error.
    assert!(Module::load_with_downloads(&files, &["downloads\\ghost"]).is_err());
}

#[test]
fn letters_past_ascii_are_listed_in_upper_case_too() {
    assert_eq!(listing_key("dl\\é").1, "É.HIT");
    assert_eq!(listing_key("dl\\é"), listing_key("dl\\É"));
    // `ß`'s upper case is two letters; it stays.
    assert_eq!(listing_key("dl\\ß").1, "ß.HIT");
    // `_` (0x5f) comes before `É` (0xc9) as it does before `é`.
    assert!(listing_key("dl\\_") < listing_key("dl\\é"));
}

#[test]
fn a_download_loads_only_from_a_loose_hit_file() {
    // A lone HOT file and a HIT file inside an archive are not in the
    // folder's `*.hit` listing: neither is read, so neither is an error.
    let mut files = SoundFiles::default();
    files.insert(Entry {
        path: "downloads\\a\\lone.hot".into(),
        source: Source::Loose("no such file".into()),
    });
    files.insert(Entry {
        path: "downloads\\a\\packed.hit".into(),
        source: Source::Member {
            archive: "no such archive".into(),
            name: "packed.hit".into(),
            offset: 0,
            size: 0,
        },
    });
    let loaded = Module::load_with_downloads(&files, &["downloads\\a"]).unwrap();
    assert!(loaded.is_empty());
    // The base game's modules are read wherever their files are.
    files.insert(Entry {
        path: "sounddata\\packed.hit".into(),
        source: Source::Member {
            archive: "no such archive".into(),
            name: "packed.hit".into(),
            offset: 0,
            size: 0,
        },
    });
    assert!(Module::load_with_downloads(&files, &["downloads\\a"]).is_err());
}
