use super::*;

#[test]
fn neighborhood_id_maps_slots_one_through_eight() {
    assert_eq!(neighborhood_id_for_slot(0), "UserData");
    assert_eq!(neighborhood_id_for_slot(1), "UserData");
    assert_eq!(neighborhood_id_for_slot(2), "UserData2");
    assert_eq!(neighborhood_id_for_slot(8), "UserData8");
    assert_eq!(neighborhood_id_for_slot(99), "UserData8");
}

#[test]
fn street_names_formats_assigned_lot_addresses() {
    let streets = StreetNames {
        streets: vec!["%s Sim Lane".into(), "%s Ridge Road".into()],
        assignments: vec![Some(0), Some(1), None],
    };
    assert_eq!(streets.address_for(1).as_deref(), Some("1 Sim Lane"));
    assert_eq!(streets.address_for(2).as_deref(), Some("2 Ridge Road"));
    assert_eq!(streets.address_for(3), None);
    assert_eq!(streets.address_for(0), None);
}

#[test]
fn vacant_lot_thumbnail_draws_non_key_grass_diamond() {
    let thumb = vacant_lot_thumbnail(64, 48);
    assert_eq!((thumb.width, thumb.height), (64, 48));
    assert!(thumb.pixels.iter().any(|&p| p != COLOR_KEY_565));
    assert_eq!(thumb.pixels[0], COLOR_KEY_565);
}

#[test]
fn a_staged_save_carries_only_the_character_files_it_changed() {
    let dir = TempStagingDir::new("saved-character-files").unwrap();
    let staging = NeighborhoodStore::open(&dir.path().join("stage.redb")).unwrap();
    staging
        .save_character_file("UserData", "a.iff", b"a")
        .unwrap();
    staging
        .save_character_file("UserData", "b.iff", b"b")
        .unwrap();
    let before = character_files(&staging, "UserData").unwrap();
    // The save writes a's outfit rows.
    staging
        .save_character_file("UserData", "a.iff", b"a, edited")
        .unwrap();
    assert_eq!(
        saved_character_files(&before, &staging, "UserData").unwrap(),
        vec![("a.iff".to_owned(), b"a, edited".to_vec())]
    );
}

mod family_bin;
mod host_hooks;
mod opening;
mod store_layout;
mod ui_sounds;

#[test]
fn lot_thumbnail_downsample_keys_the_empty_canvas_and_filters_the_drawn() {
    // A 64×48 canvas with its left half drawn in one colour: the cell keeps
    // the colour on the left, the key on the right (empty pixels add no
    // weight, 0x4ba79c), and never a blend of the colour with the key.
    let mut canvas = Canvas::new(64, 48, [0, 0, 0]);
    let colour = [96, 160, 64];
    for y in 0..48 {
        for x in 0..32 {
            let i = y * 64 + x;
            canvas.color[i] = u32::from_be_bytes([0, colour[0], colour[1], colour[2]]);
            canvas.depth[i] = 0;
        }
    }
    let surf = downsample_canvas_to_565(&canvas, 32, 24);
    assert_eq!((surf.width, surf.height), (32, 24));
    let drawn = pack_565(colour);
    for y in 0..24 {
        let row = &surf.pixels[y * 32..(y + 1) * 32];
        assert!(row[..16].iter().all(|&p| p == drawn), "row {y}: {row:x?}");
        assert!(
            row[17..].iter().all(|&p| p == COLOR_KEY_565),
            "row {y}: {row:x?}"
        );
    }
}
