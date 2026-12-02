//! Tests for the avatar registry and loading people.

use super::person_types::{decode_body_string_table, loaded_english_rows};
use super::skeleton_files::read_cmx_catalog;
use super::*;
use crate::{Expansions, Layout};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sims-content-people-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn install(&self) -> Install {
        Install {
            root: self.0.clone(),
            layout: Layout::Cd,
            expansions: Expansions(0),
        }
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An avatar file with no skeletons, the suits `names` (no bindings),
/// and then `tail`.
fn catalog(names: &[&str], tail: &[u8]) -> Vec<u8> {
    let mut bytes = 0u32.to_le_bytes().to_vec();
    bytes.extend((names.len() as u32).to_le_bytes());
    for name in names {
        bytes.push(name.len() as u8);
        bytes.extend(name.as_bytes());
        bytes.extend([0u8; 12]); // kind, reserved, no bindings
    }
    bytes.extend(tail);
    bytes
}

/// An avatar file holding the one-bone skeletons `skeletons`, each a
/// name and its bone's scale, and no suits.
fn skeletons(skeletons: &[(&str, i32)]) -> Vec<u8> {
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.push(text.len() as u8);
        bytes.extend(text.as_bytes());
    };
    let mut bytes = (skeletons.len() as u32).to_le_bytes().to_vec();
    for &(name, scale) in skeletons {
        string(&mut bytes, name);
        bytes.extend(1u32.to_le_bytes());
        string(&mut bytes, "ROOT");
        string(&mut bytes, "NULL");
        bytes.extend(0u32.to_le_bytes()); // no properties
        for value in [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            bytes.extend(value.to_le_bytes()); // translation, rotation
        }
        bytes.extend([0u8; 12]); // flags
        bytes.extend(scale.to_le_bytes());
        bytes.extend(0.0f32.to_le_bytes()); // amplitude
    }
    bytes.extend(0u32.to_le_bytes()); // no suits
    bytes
}

/// Builds an `.ndx` file with the given skeleton and appearance entries
/// (each `(name, catalog_without_bcf)`).
fn ndx(skels: &[(&str, &str)], apps: &[(&str, &str)]) -> Vec<u8> {
    let push_str = |out: &mut Vec<u8>, s: &str| {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    };
    let mut out = Vec::new();
    for group in [skels, apps, &[]] {
        out.extend((group.len() as i32).to_le_bytes());
        for &(name, cat) in group {
            push_str(&mut out, name);
            push_str(&mut out, cat);
        }
    }
    out
}

#[test]
fn skins_overrides_animation_ndx_and_objects_outside_search_are_ignored() {
    let dir = ScratchDir::new("skins-override");
    // Animation.ndx defines adult (scale 10) and child (scale 20).
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(
            &[
                ("adult", "adult-skeleton.cmx"),
                ("child", "child-skeleton.cmx"),
            ],
            &[("suit-from-ndx", "suits.cmx")],
        ),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 10)]),
    );
    dir.write(
        "GameData/Animation/child-skeleton.cmx.bcf",
        &skeletons(&[("child", 20)]),
    );
    dir.write(
        "GameData/Animation/suits.cmx.bcf",
        &catalog(&["suit-from-ndx"], &[]),
    );
    // Eager replacement rig in GameData/Skins overrides adult (scale 99)
    // and defines case-distinct Adult (scale 77). A second adult in the
    // same file (scale 55) loses to the first registration (0x59f132).
    dir.write(
        "GameData/Skins/override.cmx.bcf",
        &skeletons(&[("Adult", 77), ("adult", 99), ("adult", 55)]),
    );
    // A later eager folder (GameData/cmx, after GameData/Skins in 0x5835ed)
    // also loses to GameData/Skins's first registration.
    dir.write("GameData/cmx/later.cmx.bcf", &skeletons(&[("adult", 44)]));
    // An undecodable BCF in GameData/Objects (outside avatar search paths)
    // must not block skeleton or suit lookups.
    dir.write("GameData/Objects/broken.bcf", &[1, 0, 0, 0, 5, b'x']);

    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [99]);
    assert_eq!(registry.skeleton_scales("Adult").unwrap(), [77]);
    assert_eq!(registry.skeleton_scales("child").unwrap(), [20]);
    assert!(registry.suits.contains("suit-from-ndx"));
    assert!(registry.suit_errors.is_empty());

    let miss = registry.skeleton_scales("ADULT").unwrap_err().to_string();
    assert!(miss.contains("0x5a03c0"), "{miss}");
}

#[test]
fn undecodable_skin_blocks_later_registrations_but_not_earlier_ones() {
    let dir = ScratchDir::new("broken-skin");
    // GameData/Skins precedes GameData/cmx, which precedes GameData/Animation
    // in 0x5835ed's search order.
    dir.write("GameData/Skins/first.bcf", &skeletons(&[("adult", 11)]));
    dir.write("GameData/cmx/broken.bcf", &[1, 0, 0, 0, 9, b'x']);
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("child", "child-skeleton.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/child-skeleton.cmx.bcf",
        &skeletons(&[("child", 22)]),
    );

    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    // Registered in GameData/Skins before GameData/cmx/broken.bcf failed.
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [11]);
    // Registered in Animation.ndx after broken.bcf failed: fails loudly.
    let blocked = registry.skeleton_scales("child").unwrap_err().to_string();
    assert!(blocked.contains("broken.bcf"), "{blocked}");
    // Unregistered name also reports broken.bcf rather than 0x5a03c0.
    let unknown = registry.skeleton_scales("other").unwrap_err().to_string();
    assert!(unknown.contains("broken.bcf"), "{unknown}");
}

#[test]
fn cmx_with_skeleton_section_blocks_later_skeleton_lookups() {
    let dir = ScratchDir::new("cmx-skel");
    dir.write(
        "GameData/Skins/custom.cmx",
        b"// test\r\nversion 300\r\n1\r\nadult\r\n",
    );
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("adult", "adult-skeleton.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 10)]),
    );

    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    let err = registry.skeleton_scales("adult").unwrap_err().to_string();
    assert!(err.contains("custom.cmx"), "{err}");
}

#[test]
fn missing_ndx_catalog_fails_at_0x5a3810() {
    let dir = ScratchDir::new("missing-ndx-cat");
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("adult", "missing.cmx")], &[]),
    );
    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    let err = registry.skeleton_scales("adult").unwrap_err().to_string();
    assert!(err.contains("0x5a3810"), "{err}");
}

#[test]
fn unrelated_malformed_far_does_not_abort_avatar_loading() {
    let dir = ScratchDir::new("unrelated-bad-far");
    dir.write("GameData/Objects/unrelated.far", b"not a valid FAR");
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("adult", "adult-skeleton.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 15)]),
    );
    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [15]);
}

#[test]
fn lazy_skeleton_load_registers_siblings_and_keeps_prefix_before_truncation() {
    let dir = ScratchDir::new("lazy-siblings");
    // alpha's catalog defines both alpha and beta; beta's own indexed
    // catalog is missing. Loading alpha populates beta (0x5a2207).
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(
            &[
                ("alpha", "shared.cmx"),
                ("beta", "missing.cmx"),
                ("gamma", "truncated.cmx"),
                ("delta", "truncated.cmx"),
            ],
            &[],
        ),
    );
    dir.write(
        "GameData/Animation/shared.cmx.bcf",
        &skeletons(&[("alpha", 11), ("beta", 22)]),
    );
    // truncated.cmx.bcf claims 2 skeletons: gamma succeeds, then record 2
    // is truncated. Native 0x59f087 registers gamma before failing.
    let mut truncated = skeletons(&[("gamma", 33)]);
    truncated[0..4].copy_from_slice(&2u32.to_le_bytes());
    truncated.truncate(truncated.len() - 4); // strip 0 suits count
    truncated.extend([9, b'x']);
    dir.write("GameData/Animation/truncated.cmx.bcf", &truncated);

    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("alpha").unwrap(), [11]);
    assert_eq!(registry.skeleton_scales("beta").unwrap(), [22]);
    assert_eq!(registry.skeleton_scales("gamma").unwrap(), [33]);
    let delta_err = registry.skeleton_scales("delta").unwrap_err().to_string();
    assert!(delta_err.contains("0x5a3810"), "{delta_err}");
}

#[test]
fn failed_lazy_lookup_stays_failed_and_unseen_sibling_survives_later_ndx_error() {
    // Case 1 (0x5a389b + 0x59f18c): looking up beta before alpha marks
    // beta as attempted, so loading alpha's shared catalog cannot later
    // overwrite beta.
    let dir = ScratchDir::new("lazy-attempted");
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("alpha", "shared.cmx"), ("beta", "missing.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/shared.cmx.bcf",
        &skeletons(&[("alpha", 11), ("beta", 22)]),
    );
    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    let beta_err = registry.skeleton_scales("beta").unwrap_err().to_string();
    assert!(beta_err.contains("0x5a3810"), "{beta_err}");
    assert_eq!(registry.skeleton_scales("alpha").unwrap(), [11]);
    let beta_still_err = registry.skeleton_scales("beta").unwrap_err().to_string();
    assert!(beta_still_err.contains("0x5a3810"), "{beta_still_err}");

    // Case 2: a truncated NDX registers alpha before failing. Loading
    // alpha decodes and registers unseen beta, which must be available
    // despite the later NDX error.
    let dir2 = ScratchDir::new("lazy-unseen-after-ndx-err");
    let mut bad_ndx = Vec::new();
    bad_ndx.extend(2i32.to_le_bytes()); // 2 skeletons, 2nd truncated
    bad_ndx.push(5);
    bad_ndx.extend_from_slice(b"alpha");
    bad_ndx.push(10);
    bad_ndx.extend_from_slice(b"shared.cmx");
    bad_ndx.extend([9, b'x']);
    dir2.write("GameData/Animation/Animation.ndx", &bad_ndx);
    dir2.write(
        "GameData/Animation/shared.cmx.bcf",
        &skeletons(&[("alpha", 11), ("beta", 22)]),
    );
    let install2 = dir2.install();
    let mut registry2 = AvatarRegistry::load(&install2).unwrap();
    assert_eq!(registry2.skeleton_scales("alpha").unwrap(), [11]);
    assert_eq!(registry2.skeleton_scales("beta").unwrap(), [22]);
}

#[test]
fn unreadable_suit_catalog_and_short_appearance_count_record_suit_errors_only() {
    let dir = ScratchDir::new("unreadable-suit-cat");
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(
            &[("adult", "adult-skeleton.cmx")],
            &[
                ("giant-suit", "oversized.cmx"),
                ("short-suit", "short-app.cmx"),
                ("alias-suit", "SHORT-APP.CMX"),
            ],
        ),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 19)]),
    );
    // Sparse file above the 128 MiB resource limit: unreadable for suits,
    // but must not abort AvatarRegistry::load or skeleton lookup.
    let oversized = dir.0.join("GameData/Animation/oversized.cmx.bcf");
    std::fs::File::create(&oversized)
        .unwrap()
        .set_len(sims_formats::far::MAX_MEMBER + 1)
        .unwrap();
    // 0 skeletons + 2-byte truncated appearance count (0x59f1c1 failure).
    dir.write("GameData/Animation/short-app.cmx.bcf", &[0, 0, 0, 0, 1, 0]);

    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [19]);
    assert!(!registry.suits.contains("giant-suit"));
    assert!(!registry.suits.contains("short-suit"));
    assert!(
        registry
            .suit_errors
            .keys()
            .any(|k| k.ends_with("oversized.cmx.bcf")),
        "{:?}",
        registry.suit_errors
    );
    assert!(
        registry
            .suit_errors
            .keys()
            .any(|k| k.ends_with("short-app.cmx.bcf")),
        "{:?}",
        registry.suit_errors
    );
}

#[test]
fn indexed_suits_keep_first_reference_and_require_catalog_definition() {
    let dir = ScratchDir::new("indexed-suits");
    // hat's first reference is missing; its later duplicate points to an
    // existing catalog with hat (must not override first reference).
    // ghost points to an existing empty catalog (must not register).
    // coat points to an existing catalog defining coat (must register).
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(
            &[],
            &[
                ("hat", "missing.cmx"),
                ("hat", "real.cmx"),
                ("ghost", "empty.cmx"),
                ("coat", "real.cmx"),
            ],
        ),
    );
    dir.write(
        "GameData/Animation/real.cmx.bcf",
        &catalog(&["hat", "coat"], &[]),
    );
    dir.write("GameData/Animation/empty.cmx.bcf", &catalog(&[], &[]));

    let install = dir.install();
    let registry = AvatarRegistry::load(&install).unwrap();
    assert!(registry.suits.contains("coat"));
    assert!(!registry.suits.contains("hat"));
    assert!(!registry.suits.contains("ghost"));
    assert!(registry.suit_errors.is_empty());
}

#[test]
fn ndx_errors_are_attributed_by_failing_group() {
    // Case 1: complete skeleton group (0 skeletons) + truncated first
    // appearance must NOT block skeletons from a later index, only record
    // suit_errors.
    let dir = ScratchDir::new("ndx-app-err");
    let mut bad_app = Vec::new();
    bad_app.extend(0i32.to_le_bytes()); // 0 skeletons
    bad_app.extend(1i32.to_le_bytes()); // 1 appearance, truncated
    bad_app.extend([9, b'x']);
    dir.write("GameData/Animation/Animation.ndx", &bad_app);
    dir.write(
        "GameData/Animation/other.ndx",
        &ndx(&[("adult", "adult-skeleton.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 42)]),
    );
    // Ensure both .ndx files are read; Animation.ndx fails in appearance
    // group, so adult from other.ndx must still resolve.
    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    assert_eq!(registry.skeleton_scales("adult").unwrap(), [42]);
    let miss = registry
        .skeleton_scales("nonexistent")
        .unwrap_err()
        .to_string();
    assert!(miss.contains("0x5a03c0"), "{miss}");
    assert!(
        registry
            .suit_errors
            .keys()
            .any(|k| k.ends_with("Animation.ndx")),
        "{:?}",
        registry.suit_errors
    );

    // Case 2: complete skeleton and appearance groups + truncated
    // animation group must add neither a skeleton error nor suit_errors.
    let dir2 = ScratchDir::new("ndx-anim-err");
    let mut bad_anim = Vec::new();
    bad_anim.extend(1i32.to_le_bytes()); // 1 skeleton
    bad_anim.push(5);
    bad_anim.extend_from_slice(b"adult");
    bad_anim.push(14);
    bad_anim.extend_from_slice(b"adult-skeleton");
    bad_anim.extend(0i32.to_le_bytes()); // 0 appearances
    bad_anim.extend(1i32.to_le_bytes()); // 1 animation, truncated
    bad_anim.extend([9, b'x']);
    dir2.write("GameData/Animation/Animation.ndx", &bad_anim);
    dir2.write(
        "GameData/Animation/adult-skeleton.bcf",
        &skeletons(&[("adult", 50)]),
    );
    let install2 = dir2.install();
    let mut registry2 = AvatarRegistry::load(&install2).unwrap();
    assert_eq!(registry2.skeleton_scales("adult").unwrap(), [50]);
    assert!(
        registry2.suit_errors.is_empty(),
        "{:?}",
        registry2.suit_errors
    );
}

#[test]
fn missing_skeleton_count_in_eager_bcf_or_cmx_blocks_later_skeletons() {
    // 3-byte BCF in GameData/Skins must block later indexed skeletons and
    // must not report a misleading "catalog group out of sequence" error.
    let dir = ScratchDir::new("short-bcf");
    dir.write("GameData/Skins/short.bcf", &[1, 2, 3]);
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("adult", "adult-skeleton.cmx")], &[]),
    );
    dir.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 10)]),
    );
    let install = dir.install();
    let mut registry = AvatarRegistry::load(&install).unwrap();
    let err = registry.skeleton_scales("adult").unwrap_err().to_string();
    assert!(err.contains("short.bcf"), "{err}");
    let suit_err = registry
        .suit_errors
        .values()
        .next()
        .expect("suit_errors should record short.bcf");
    assert!(!suit_err.contains("out of sequence"), "{suit_err}");

    // Header-only CMX in GameData/Skins must also block later skeletons.
    let dir2 = ScratchDir::new("header-only-cmx");
    dir2.write(
        "GameData/Skins/empty.cmx",
        b"// header only\r\nversion 300\r\n",
    );
    dir2.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("adult", "adult-skeleton.cmx")], &[]),
    );
    dir2.write(
        "GameData/Animation/adult-skeleton.cmx.bcf",
        &skeletons(&[("adult", 10)]),
    );
    let install2 = dir2.install();
    let mut registry2 = AvatarRegistry::load(&install2).unwrap();
    let err2 = registry2.skeleton_scales("adult").unwrap_err().to_string();
    assert!(err2.contains("empty.cmx"), "{err2}");
}

#[test]
fn a_file_with_animations_still_gives_its_suits() {
    // One animation follows, which neither this reader nor
    // `read_bcf` decodes.
    let bytes = catalog(&["Suit-Book101", "hat"], &1u32.to_le_bytes());
    let mut suits = BTreeSet::new();
    read_suits(&bytes, &mut suits).unwrap();
    assert_eq!(suits, ["hat", "suit-book101"].map(String::from).into());
}

#[test]
fn a_file_that_fails_keeps_the_suits_before_the_failure() {
    let mut bytes = catalog(&["cane"], &[]);
    // Claims a second suit, whose name runs past the end.
    bytes[4] = 2;
    bytes.extend([9, b'x']);
    let mut suits = BTreeSet::new();
    assert!(read_suits(&bytes, &mut suits).is_err());
    assert_eq!(suits, ["cane".to_string()].into());
    // Too short for the first count: nothing, and no error.
    read_suits(&[0, 0], &mut suits).unwrap();
}

#[test]
fn head_suits_match_bone_name_case_sensitively() {
    // 0x4e810d -> 0x4e81a4 -> 0x431726 compares the binding bone name
    // byte-for-byte against "HEAD".
    let cmx = b"// test\r\n\
version 300\r\n\
0\r\n\
3\r\n\
c001_exact\r\n\
0\r\n\
0\r\n\
1\r\n\
HEAD\r\n\
xskin-c001-HEAD-HEAD\r\n\
0\r\n\
0\r\n\
c002_lower\r\n\
0\r\n\
0\r\n\
1\r\n\
head\r\n\
xskin-c002-head\r\n\
0\r\n\
0\r\n\
b001_body\r\n\
0\r\n\
0\r\n\
1\r\n\
PELVIS\r\n\
xskin-b001-PELVIS-BODY\r\n\
0\r\n\
0\r\n";
    let mut suits = BTreeSet::new();
    let mut suit_table = SuitTable::default();
    let mut head_bindings = BTreeMap::new();
    read_cmx_catalog(cmx, &mut suits, &mut suit_table, &mut head_bindings).unwrap();
    assert_eq!(
        suits,
        ["b001_body", "c001_exact", "c002_lower"]
            .map(String::from)
            .into()
    );
    assert_eq!(
        head_bindings,
        BTreeMap::from([(
            "c001_exact".to_string(),
            vec!["xskin-c001-HEAD-HEAD".to_string()]
        )])
    );
}

#[test]
fn duplicate_appearances_missing_meshes_empty_rig_and_indexed_catalogs() {
    let dir = ScratchDir::new("round14-people");
    let bcf_with_apps = |skels: &[(&str, i32)], apps: &[(&str, &str, &str)]| {
        let push_str = |out: &mut Vec<u8>, s: &str| {
            out.push(s.len() as u8);
            out.extend_from_slice(s.as_bytes());
        };
        let mut bytes = (skels.len() as u32).to_le_bytes().to_vec();
        for &(name, scale) in skels {
            push_str(&mut bytes, name);
            bytes.extend(1u32.to_le_bytes());
            push_str(&mut bytes, "HEAD");
            push_str(&mut bytes, "NULL");
            bytes.extend(0u32.to_le_bytes());
            for value in [0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
                bytes.extend(value.to_le_bytes());
            }
            bytes.extend([0u8; 12]);
            bytes.extend(scale.to_le_bytes());
            bytes.extend(0.0f32.to_le_bytes());
        }
        bytes.extend((apps.len() as u32).to_le_bytes());
        for &(name, bone, mesh) in apps {
            push_str(&mut bytes, name);
            bytes.extend([0u8; 8]);
            bytes.extend(1u32.to_le_bytes());
            push_str(&mut bytes, bone);
            push_str(&mut bytes, mesh);
            bytes.extend([0u8; 8]);
        }
        bytes
    };
    let valid_skn = b"xskin-valid\r\n\
        tex\r\n\
        1\r\n\
        HEAD\r\n\
        1\r\n\
        0 1 2\r\n\
        1\r\n\
        0 0 3 0 0\r\n\
        3\r\n\
        0 0\r\n\
        1 0\r\n\
        0 1\r\n\
        0\r\n\
        3\r\n\
        0 0 0 0 0 1\r\n\
        1 0 0 0 0 1\r\n\
        0 1 0 0 0 1\r\n";
    dir.write(
        "GameData/Skins/test.bcf",
        &bcf_with_apps(
            &[("adult", 1)],
            &[
                ("dup_pelvis_first", "PELVIS", "xskin-valid"),
                ("dup_pelvis_first", "HEAD", "xskin-valid"),
                ("missing_mesh_head", "HEAD", "xskin-absent"),
                ("corrupt_bmf_fallback", "HEAD", "xskin-fallback"),
                ("good_head", "HEAD", "xskin-valid"),
            ],
        ),
    );
    dir.write("GameData/Skins/xskin-valid.skn", valid_skn);
    dir.write("GameData/Skins/xskin-fallback.bmf", b"not-a-valid-bmf");
    dir.write("GameData/Skins/xskin-fallback.skn", valid_skn);
    // Indexed alpha.bcf also defines sibling beta(scale 3) vs beta.bcf beta(scale 4).
    dir.write(
        "GameData/Animation/Animation.ndx",
        &ndx(&[("alpha", "alpha"), ("beta", "beta")], &[]),
    );
    dir.write(
        "GameData/Animation/alpha.bcf",
        &bcf_with_apps(&[("alpha", 2), ("beta", 3)], &[]),
    );
    dir.write(
        "GameData/Animation/beta.bcf",
        &bcf_with_apps(&[("beta", 4)], &[]),
    );

    let iff_person = |guid: u32, rows: &[&[u8]]| {
        let mut def = vec![0u8; 216];
        def[..4].copy_from_slice(&138u32.to_le_bytes());
        def[18..20].copy_from_slice(&2u16.to_le_bytes());
        def[28..32].copy_from_slice(&guid.to_le_bytes());
        def[38..40].copy_from_slice(&200u16.to_le_bytes());
        let mut data = (rows.len() as u16).to_le_bytes().to_vec();
        for row in rows {
            data.push(row.len() as u8);
            data.extend_from_slice(row);
        }
        sims_formats::iff::write(&[
            sims_formats::iff::ChunkData {
                tag: *b"OBJD",
                id: 128,
                flags: 0,
                label: String::new(),
                data: def,
            },
            sims_formats::iff::ChunkData {
                tag: *b"STR#",
                id: 200,
                flags: 0x10,
                label: String::new(),
                data,
            },
        ])
        .unwrap()
    };
    dir.write(
        "GameData/Objects/missing.iff",
        &iff_person(1, &[b"missing", b"", b"good_head,HEAD-HEAD=tex"]),
    );
    dir.write(
        "GameData/Objects/empty.iff",
        &iff_person(2, &[b"", b"", b"good_head,HEAD-HEAD=tex"]),
    );

    let install = dir.install();
    let resources = vec![
        Resource {
            mount: 0,
            path: dir.0.join("GameData/Objects/missing.iff"),
            member: None,
            inline: None,
        },
        Resource {
            mount: 0,
            path: dir.0.join("GameData/Objects/empty.iff"),
            member: None,
            inline: None,
        },
    ];
    let index = Index {
        root: dir.0.clone(),
        mounts: vec![],
        resources,
        diagnostics: vec![],
    };
    let catalog = Catalog {
        global: 0,
        objects: vec![
            crate::Object {
                guid: 1,
                resource: 0,
                chunk: 128,
                kind: 2,
                master: 0,
            },
            crate::Object {
                guid: 2,
                resource: 1,
                chunk: 128,
                kind: 2,
                master: 0,
            },
        ],
        by_guid: BTreeMap::from([(1, 0), (2, 1)]),
        semi_globals: BTreeMap::new(),
        diagnostics: vec![],
    };

    // People::load_each succeeds for both missing-rig and empty-row-0 types,
    // retaining Profile and portrait_head for both!
    let (people, unresolved) = People::load_each(&install, &index, &catalog, [1, 2]).unwrap();
    assert!(unresolved.contains_key(&1));
    assert!(unresolved.contains_key(&2));
    assert!(people.profiles.contains_key(&1));
    assert!(people.profiles.contains_key(&2));
    assert_eq!(people.portrait_head.get(&1), Some(&true));
    assert_eq!(people.portrait_head.get(&2), Some(&true));

    // Duplicate appearance (first PELVIS wins), missing mesh, and corrupt
    // BMF (0x59e3be -> 0x59e3e1 does NOT fall back to SKN) are excluded;
    // valid SKN with no BMF is included.
    assert!(!people.head_suits.contains("dup_pelvis_first"));
    assert!(!people.head_suits.contains("missing_mesh_head"));
    assert!(!people.head_suits.contains("corrupt_bmf_fallback"));
    assert!(people.head_suits.contains("good_head"));
    assert_eq!(
        people.head_mesh_bones.get("good_head"),
        Some(&vec![vec!["HEAD".to_owned()]])
    );

    // Indexed alpha and beta stay unloaded in indexed_skeletons / indexed_catalogs,
    // preserving alpha.bcf's sibling beta(scale 3) for runtime load order.
    assert!(!people.skeletons_by_name.contains_key("alpha"));
    assert!(!people.skeletons_by_name.contains_key("beta"));
    let alpha_loc = people.indexed_skeletons["alpha"].as_ref().unwrap();
    assert!(
        people.indexed_catalogs[alpha_loc]
            .0
            .iter()
            .any(|s| s.name == "beta" && s.scales[s.place] == vec![3])
    );
}

#[test]
fn loaded_english_rows_inserts_later_us_english_run_first() {
    let entry = |language: u8, text: &str| sims_formats::strings::TextEntry {
        language,
        text: text.to_owned(),
        comment: String::new(),
        raw_text: text.as_bytes().to_vec(),
        raw_comment: Vec::new(),
    };
    let rows = loaded_english_rows(&[
        entry(1, "kat"),
        entry(1, "old_body"),
        entry(2, "de_filler"),
        entry(1, "human-custom"),
    ]);
    assert_eq!(rows, vec!["human-custom", "kat", "old_body"]);
}

#[test]
fn decode_body_string_table_supports_le_length_prefixed_and_english_rescan() {
    // 35-row little-endian length-prefixed STR# with flag 0x10
    // (0x4700d7..0x47014c): header `23 00` is 35 rows, not 8960.
    let mut le_pascal = Vec::from(35u16.to_le_bytes());
    for i in 0..35usize {
        let s = if i == 0 {
            "adult".to_string()
        } else {
            format!("row{i}")
        };
        le_pascal.push(s.len() as u8);
        le_pascal.extend_from_slice(s.as_bytes());
    }
    let rows = decode_body_string_table(&le_pascal, 0x10, "test").unwrap();
    assert_eq!(rows.len(), 35);
    assert_eq!(rows[0], "adult");
    assert_eq!(rows[34], "row34");

    // Length-prefixed string with embedded NUL (0x470404..0x470434):
    // bytes after the first NUL are dropped, and short tables are padded
    // to 35 empty rows (0x587b7b..0x587ba5).
    let mut nul_pascal = Vec::from(1u16.to_le_bytes());
    nul_pascal.push(7);
    nul_pascal.extend_from_slice(b"adult\0x");
    let rows = decode_body_string_table(&nul_pascal, 0x10, "nul").unwrap();
    assert_eq!(rows.len(), 35);
    assert_eq!(rows[0], "adult");
    assert_eq!(rows[13], "");
    assert_eq!(rows[14], "");

    // Version -3 table with no US-English entries (language 3 only) whose
    // bytes include an embedded 0x01 byte: 0x587b65 -> 0x47006b..0x4700d0
    // rescans byte-by-byte and extracts the string following 0x01, then
    // pads to 35 rows.
    let mut rescan = Vec::new();
    rescan.extend_from_slice(&(-3i16).to_le_bytes());
    rescan.extend_from_slice(&2u16.to_le_bytes());
    rescan.push(3); // non-US-English language byte
    rescan.extend_from_slice(b"\x01adult\0\0");
    rescan.push(3);
    rescan.extend_from_slice(b"unused\0\0");
    let rows = decode_body_string_table(&rescan, 0x10, "rescan").unwrap();
    assert_eq!(rows.len(), 35);
    assert_eq!(rows[0], "adult");
    assert_eq!(rows[13], "");
    assert_eq!(rows[14], "");
}
