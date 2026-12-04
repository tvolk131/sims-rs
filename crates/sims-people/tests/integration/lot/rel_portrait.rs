//! The relationship faces (`BMP_` 2003) built at run time
//! ([`People::render_relationship_strip`], `0x4e94a4` → `0x4e8c5d`).

use super::*;
use sims_content::{Catalog, Index, Install, Neighborhood};
use sims_formats::iff::Iff;
use sims_people::caf_preview::{
    PortraitKind, REL_2003_BG_565, REL_2003_STRIP_SIZE, render_portrait, unpack_rgb565,
};
use sims_people::lot::relationship_sitter;

/// The pixels of face `face` (40×40) of `strip` that are not its
/// background.
fn head_pixels(strip: &Canvas, face: u32) -> usize {
    let bg = unpack_rgb565(REL_2003_BG_565[face as usize]);
    (0..40u32)
        .flat_map(|y| (0..40u32).map(move |x| (face * 40 + x, y)))
        .filter(|&(x, y)| {
            let p = ((y * strip.width + x) * 4) as usize;
            strip.rgba[p..p + 3] != bg
        })
        .count()
}

/// The stored `BMP_` 2003 of the type `guid`'s character file: None when
/// the file has none, an error when the install or the file cannot be
/// read.
fn stored_strip(
    root: &std::path::Path,
    house: &std::path::Path,
    guid: u32,
) -> Result<Option<sims_people::Texture>, String> {
    let install = Install::detect(root).map_err(|e| format!("install: {e}"))?;
    let neighborhood = house
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or("the house is not in a neighborhood")?;
    let neighborhood =
        Neighborhood::open(neighborhood).map_err(|e| format!("neighborhood: {e}"))?;
    let mut index = Index::build(&install).map_err(|e| format!("index: {e}"))?;
    if let Some(characters) = neighborhood
        .characters()
        .map_err(|e| format!("characters: {e}"))?
    {
        index
            .add_characters(&characters)
            .map_err(|e| format!("characters: {e}"))?;
    }
    let catalog = Catalog::build(&index).map_err(|e| format!("catalog: {e}"))?;
    let object = catalog
        .object(guid)
        .ok_or_else(|| format!("type {guid:#010x} is not in the catalog"))?;
    let bytes = index.resources[object.resource]
        .read()
        .map_err(|e| format!("character file: {e}"))?;
    let iff = Iff::parse(bytes).map_err(|e| format!("character file: {e}"))?;
    let Some(chunk) = iff.get(b"BMP_", 2003) else {
        return Ok(None);
    };
    sims_people::read_bmp(iff.data(chunk))
        .map(Some)
        .map_err(|e| format!("BMP_ 2003: {e}"))
}

/// How many pixels of `a` and `b` (RGBA, the same size) differ by more
/// than `tolerance` on some colour channel.
fn mismatches(a: &[u8], b: &[u8], tolerance: u8) -> usize {
    assert_eq!(a.len(), b.len());
    let pairs = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0);
    pairs
        .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > tolerance))
        .count()
}

/// On the lot, the strip is the first person of the type, as they are
/// loaded (`0x4e9608`); with no one of the type on the lot, it is the
/// type's default outfit. Both are 200×40 with a head in every face, and
/// on the fixture both match the strip 1.91 saved in the type's character
/// file but for at most one pixel. The on-lot strip follows the loaded
/// body, not the type: a person given another type's record and outfit
/// no longer draws their own type's default faces.
#[test]
fn relationship_strips_render_for_people_on_and_off_the_lot() {
    let Some(root) = install() else {
        return;
    };
    let house = fixture_house(&root);
    let frames = Frames::parse("0+1").unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], frames).expect("load house");
    lot.wait_for_answers();
    for _ in 0..3 {
        lot.step().expect("initial ticks");
    }
    let world = lot.world().clone();
    let mut people = People::open(&root, &house).expect("open People");
    let problems = people.update(&world);
    assert!(problems.is_empty(), "{problems:?}");

    // (type, sitter, on-lot strip, off-lot strip)
    let mut strips = Vec::new();
    let mut stored_checked = 0;
    for &id in &world.people {
        let object = &world.objects[&id];
        if object.person.is_none() || relationship_sitter(&world, object.guid) != Some(id) {
            continue;
        }
        let guid = object.guid;
        let on_lot = people
            .render_relationship_strip(&world, guid)
            .expect("strip on the lot");
        assert_eq!([on_lot.width, on_lot.height], REL_2003_STRIP_SIZE);
        let (posed, _) = people.posed(&world, i32::MAX);
        let body = posed.iter().find(|p| p.id == id).expect("posed").body;
        let direct = render_portrait(body, PortraitKind::Relationship2003).unwrap();
        assert_eq!(on_lot.rgba, direct.rgba, "person {id}");

        let mut away = world.clone();
        away.objects.retain(|_, o| o.guid != guid);
        away.people.retain(|i| away.objects.contains_key(i));
        assert_eq!(relationship_sitter(&away, guid), None);
        let off_lot = people
            .render_relationship_strip(&away, guid)
            .expect("strip off the lot");
        assert_eq!([off_lot.width, off_lot.height], REL_2003_STRIP_SIZE);

        for strip in [&on_lot, &off_lot] {
            for face in 0..5 {
                assert!(
                    head_pixels(strip, face) > 200,
                    "type {guid:#010x} face {face}"
                );
            }
        }

        let stored =
            stored_strip(&root, &house, guid).unwrap_or_else(|e| panic!("type {guid:#010x}: {e}"));
        if let Some(stored) = stored {
            assert_eq!([stored.width, stored.height], REL_2003_STRIP_SIZE);
            let exact = [
                mismatches(&on_lot.rgba, &stored.rgba, 0),
                mismatches(&off_lot.rgba, &stored.rgba, 0),
            ];
            let near = [
                mismatches(&on_lot.rgba, &stored.rgba, 8),
                mismatches(&off_lot.rgba, &stored.rgba, 8),
            ];
            eprintln!(
                "type {guid:#010x}: pixels unlike the stored BMP_ 2003 (on, off): {exact:?} \
                 exactly, {near:?} by more than 8"
            );
            // Measured 2026-12-03 on the fixture: at most one pixel of the
            // 8000 differs, by at most 8 on any channel.
            assert!(
                exact.iter().all(|&n| n <= 1),
                "type {guid:#010x}: {exact:?}"
            );
            assert_eq!(near, [0, 0], "type {guid:#010x}");
            stored_checked += 1;
        }
        strips.push((guid, id, on_lot, off_lot));
    }
    assert!(strips.len() >= 2, "only {} types checked", strips.len());
    assert!(
        stored_checked >= 2,
        "only {stored_checked} stored strips compared"
    );

    // The first type's sitter, still of its type, wearing the second
    // type's record and outfit: the first type's strip is now drawn from
    // that body, not from the type's default.
    let (a, sitter_a, _, a_default) = &strips[0];
    let (_, sitter_b, b_on_lot, _) = &strips[1];
    assert!(mismatches(&a_default.rgba, &b_on_lot.rgba, 8) > 100);
    let mut redressed = world.clone();
    let b_record = redressed.objects[sitter_b].person.clone();
    let a_object = redressed.objects.get_mut(sitter_a).expect("sitter");
    a_object.person = b_record;
    match world.person_outfits.get(sitter_b) {
        Some(outfit) => redressed.person_outfits.insert(*sitter_a, outfit.clone()),
        None => redressed.person_outfits.remove(sitter_a),
    };
    assert_eq!(relationship_sitter(&redressed, *a), Some(*sitter_a));
    let mut dressed = People::open(&root, &house).expect("open People");
    let problems = dressed.update(&redressed);
    assert!(problems.is_empty(), "{problems:?}");
    let followed = dressed
        .render_relationship_strip(&redressed, *a)
        .expect("strip of the redressed sitter");
    let (posed, _) = dressed.posed(&redressed, i32::MAX);
    let body = posed
        .iter()
        .find(|p| p.id == *sitter_a)
        .expect("posed")
        .body;
    let direct = render_portrait(body, PortraitKind::Relationship2003).unwrap();
    assert_eq!(followed.rgba, direct.rgba);
    let (from_a, from_b) = (
        mismatches(&followed.rgba, &a_default.rgba, 8),
        mismatches(&followed.rgba, &b_on_lot.rgba, 8),
    );
    eprintln!(
        "redressed sitter: {from_a} pixels from its type's default, {from_b} from the other's"
    );
    assert!(from_a > 100, "{from_a}");

    // A type that is not a person has no strip.
    let not_a_person = world
        .objects
        .values()
        .find(|o| o.person.is_none() && o.guid != 0)
        .expect("an object")
        .guid;
    assert!(
        people
            .render_relationship_strip(&world, not_a_person)
            .is_err()
    );
}
