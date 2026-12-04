//! The order modules load in: a directory's listing, and the downloads'
//! directories (`Module::arrange_downloads`).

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
    assert_eq!(listing_key("root"), (String::new(), "ROOT".to_owned()));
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
