//! Pets, which the original draws as people: their skeletons load, and
//! the person type's body strings bind all their attach points. Needs
//! `SIMS_INSTALL`; skipped when it is unset, or on an install without
//! the pack that brings pets. Nothing from the game is
//! kept: the pet types are found by their skeleton files.

use sims_content::{Catalog, Index, Install};
use sims_people::appearance::load_skeleton;
use sims_people::math::Transform;
use sims_people::rig::Pose;
use sims_people::{Assets, Body, Cast, Outfit, attach};
use std::path::PathBuf;

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(root) => Some(PathBuf::from(root)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping the pet test");
            None
        }
    }
}

/// Every person type whose skeleton is in an underscored file (the
/// pets') loads its skeleton and binds the palm (point 0), the head top
/// (points 1 and 2) and the pelvis (point 3): their skeletons have the
/// bones the body strings name, so what a pet carries is drawn at its
/// paw, as the original's binding (`0x5924a4`) puts it. Each pet
/// skeleton has types whose whole body loads (a type may name a suit the
/// install lacks).
#[test]
fn pets_load_their_skeletons_and_bind_every_attach_point() {
    let Some(root) = install() else { return };
    let found = Install::detect(&root).unwrap();
    let index = Index::build(&found).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    let assets = Assets::scan(&root).unwrap();
    let cast = Cast::open(&root, &root.join("UserData")).unwrap();
    // Each pet skeleton, and how many of its types load a whole body.
    let mut bodies = std::collections::BTreeMap::<String, usize>::new();
    for object in catalog.objects.iter().filter(|o| o.kind == 2) {
        let Ok(rows) = cast.body_strings(object.guid) else {
            continue;
        };
        let Some(name) = rows.first() else {
            continue;
        };
        if assets.contains(&format!("{name}-skeleton.cmx.bcf"))
            || !assets.contains(&format!("{name}_skeleton.cmx.bcf"))
        {
            continue;
        }
        let skeleton = load_skeleton(&assets, name)
            .unwrap_or_else(|e| panic!("type {:#010x}: {e}", object.guid));
        let bones = Pose::rest(&skeleton).world(&skeleton, Transform::IDENTITY);
        let points = attach::attach(&skeleton, &bones, &rows);
        assert!(
            points.palm.is_some() && points.head_top.is_some() && points.pelvis.is_some(),
            "type {:#010x}: {points:?}",
            object.guid
        );
        let loaded = Body::load(&assets, name, &Outfit::from_body_strings(&rows))
            .is_ok_and(|body| !body.parts.is_empty());
        *bodies.entry(name.clone()).or_default() += usize::from(loaded);
    }
    // The pets come with the pack in bit 32 of `Expansions::ALL`; an
    // install with it must have both.
    if !found.expansions.contains(32) {
        assert!(bodies.is_empty(), "{bodies:?}");
        eprintln!("this install has no pets; skipping the pet test");
        return;
    }
    // Both kinds of pet (one shared archive brings them), each with
    // bodies that load.
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert!(bodies.values().all(|&n| n > 0), "{bodies:?}");
}

/// A pet with no saved base animation stands in the clip its own type's
/// table names (0x59db2f reads that table first): every pet type names
/// one, its file is there, it is not the adult's standing loop (the
/// fallback before), and its motions are for the pet skeleton's bones. A
/// grown person's type takes the global table's clip, a child's the
/// child's when that table names one.
#[test]
fn a_pet_with_no_saved_base_takes_its_own_types_posture_clip() {
    let Some(root) = install() else { return };
    let found = Install::detect(&root).unwrap();
    if !found.expansions.contains(32) {
        eprintln!("this install has no pets; skipping the pet test");
        return;
    }
    let index = Index::build(&found).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    let assets = Assets::scan(&root).unwrap();
    let library = sims_people::Library::scan(&assets).unwrap();
    let cast = Cast::open(&root, &root.join("UserData")).unwrap();
    let house = root.join("UserData/Houses/House05.iff");
    let mut person = sims_people::residents(&root, &house).unwrap()[0]
        .person
        .clone();
    let grown = sims_people::walk_clip("adult").replace("walking", "standing");
    let saved = sims_people::base_clip(&person, "adult");
    assert!(!saved.is_empty());
    person.data[58] = 30;
    person.data[64] = 0;
    let (mut pets, mut adults) = (0, 0);
    for object in catalog.objects.iter().filter(|o| o.kind == 2) {
        let Ok(rows) = cast.body_strings(object.guid) else {
            continue;
        };
        let Some(name) = rows.first() else {
            continue;
        };
        let pet = !assets.contains(&format!("{name}-skeleton.cmx.bcf"))
            && assets.contains(&format!("{name}_skeleton.cmx.bcf"));
        if !pet && name != "adult" {
            continue;
        }
        // A saved descriptor wins.
        assert_eq!(
            cast.base_clip(object.guid, &person, name, 0).as_deref(),
            Some(saved.as_str())
        );
        let mut unsaved = person.clone();
        unsaved.animations[2].clear();
        let clip = cast
            .base_clip(object.guid, &unsaved, name, 0)
            .unwrap_or_else(|| panic!("type {:#010x} has no standing clip", object.guid));
        if !pet {
            assert_eq!(clip, grown, "type {:#010x}", object.guid);
            // From a table, not the fallback; and a child's words pick
            // another table than a grown person's.
            let named = |age: i16, posture| {
                let mut words = unsaved.data.clone();
                words[58] = age;
                cast.posture_clip(object.guid, &words, posture)
            };
            assert_eq!(named(30, 0).as_deref(), Some(grown.as_str()));
            for posture in 0..3 {
                assert!(named(30, posture).is_some(), "posture {posture}");
            }
            assert!(named(17, 0).is_some() && named(17, 0) != named(18, 0));
            assert_eq!(named(30, 3), None);
            adults += 1;
            continue;
        }
        assert!(
            !clip.eq_ignore_ascii_case(&grown),
            "type {:#010x}",
            object.guid
        );
        let skeleton = load_skeleton(&assets, name).unwrap();
        let loaded = library
            .load(&assets, &clip)
            .unwrap_or_else(|e| panic!("type {:#010x}: {e}", object.guid));
        let bound = loaded
            .animation
            .motions
            .iter()
            .filter(|m| {
                skeleton
                    .bones
                    .iter()
                    .any(|b| b.name.eq_ignore_ascii_case(&m.bone))
            })
            .count();
        assert!(bound > 0, "type {:#010x}", object.guid);
        pets += 1;
    }
    assert!(pets > 0 && adults > 0, "{pets} {adults}");
}
