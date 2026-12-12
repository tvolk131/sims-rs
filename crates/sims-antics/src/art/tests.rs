use super::*;

/// Every shape, in declaration order.
const ALL_SHAPES: [FurnitureShape; 26] = [
    FurnitureShape::Bench,
    FurnitureShape::Cot,
    FurnitureShape::Basin,
    FurnitureShape::Toilet,
    FurnitureShape::Sofa,
    FurnitureShape::Television,
    FurnitureShape::Bookshelf,
    FurnitureShape::Table,
    FurnitureShape::Chair,
    FurnitureShape::FloorLamp,
    FurnitureShape::TrashCan,
    FurnitureShape::FrontDoor,
    FurnitureShape::Mailbox,
    FurnitureShape::Box,
    FurnitureShape::DoubleBed,
    FurnitureShape::DoubleBedLeft,
    FurnitureShape::DoubleBedRight,
    FurnitureShape::Fridge,
    FurnitureShape::Counter,
    FurnitureShape::Stove,
    FurnitureShape::MealPlate,
    FurnitureShape::WallPhone,
    FurnitureShape::Shower,
    FurnitureShape::Mirror,
    FurnitureShape::Window,
    FurnitureShape::Houseplant,
];

/// A shape's place in [`ALL_SHAPES`]: a new shape fails to compile here until it is listed.
fn shape_index(shape: FurnitureShape) -> usize {
    match shape {
        FurnitureShape::Bench => 0,
        FurnitureShape::Cot => 1,
        FurnitureShape::Basin => 2,
        FurnitureShape::Toilet => 3,
        FurnitureShape::Sofa => 4,
        FurnitureShape::Television => 5,
        FurnitureShape::Bookshelf => 6,
        FurnitureShape::Table => 7,
        FurnitureShape::Chair => 8,
        FurnitureShape::FloorLamp => 9,
        FurnitureShape::TrashCan => 10,
        FurnitureShape::FrontDoor => 11,
        FurnitureShape::Mailbox => 12,
        FurnitureShape::Box => 13,
        FurnitureShape::DoubleBed => 14,
        FurnitureShape::DoubleBedLeft => 15,
        FurnitureShape::DoubleBedRight => 16,
        FurnitureShape::Fridge => 17,
        FurnitureShape::Counter => 18,
        FurnitureShape::Stove => 19,
        FurnitureShape::MealPlate => 20,
        FurnitureShape::WallPhone => 21,
        FurnitureShape::Shower => 22,
        FurnitureShape::Mirror => 23,
        FurnitureShape::Window => 24,
        FurnitureShape::Houseplant => 25,
    }
}

#[test]
fn every_shape_has_a_name_that_names_it() {
    for (i, &shape) in ALL_SHAPES.iter().enumerate() {
        assert_eq!(shape_index(shape), i, "{shape:?}");
        let name = shape.name();
        assert!(!name.is_empty(), "{shape:?} has a name");
        assert_eq!(FurnitureShape::from_name(name), Some(shape), "{name}");
    }
    // Every listed name names one shape, once.
    for (i, &(name, shape)) in FurnitureShape::NAMES.iter().enumerate() {
        assert_eq!(FurnitureShape::from_name(name), Some(shape), "{name}");
        assert!(
            FurnitureShape::NAMES[..i].iter().all(|&(n, _)| n != name),
            "{name} is listed once"
        );
    }
    assert_eq!(FurnitureShape::from_name("wardrobe"), None);
    assert_eq!(
        FurnitureShape::from_name("Mirror"),
        None,
        "names are lower case"
    );
    assert_eq!(FurnitureShape::Mirror.name(), "mirror");
    assert_eq!(FurnitureShape::Window.name(), "window");
    assert_eq!(FurnitureShape::Houseplant.name(), "houseplant");
}

#[test]
fn the_mirror_hangs_on_the_wall_framed_around_beveled_glass() {
    let (glass, light, wood) = ([200, 216, 228], [238, 244, 248], [138, 110, 74]);
    let boxes = shape_geometry(FurnitureShape::Mirror, glass, light, wood);
    // Wall-hung: nothing reaches the floor or the front of the tile, everything is against
    // the wall behind it (+y), like the wall phone.
    for b in &boxes {
        assert!(b.min[2] >= 0.4, "off the floor: {b:?}");
        assert!(b.min[1] >= 0.35 && b.max[1] <= 0.46, "on the wall: {b:?}");
    }
    let with = |rgb: [u8; 3]| boxes.iter().filter(move |b| b.base_rgb == rgb);
    // The glass face sits inside its bevel, which sits inside the frame.
    let face = with(glass).next().expect("a glass face");
    let bevel = with(shade(glass, 3, 4)).next().expect("a bevel");
    let frame = with(wood).next().expect("a frame");
    let inside = |a: &IsoBox, b: &IsoBox| {
        (0..3)
            .step_by(2)
            .all(|i| a.min[i] > b.min[i] && a.max[i] < b.max[i])
    };
    assert!(inside(face, bevel) && inside(bevel, frame));
    // In front of the wall: the glass nearer the room than its bevel, the bevel than the
    // frame, and the reflections on the glass.
    assert!(face.min[1] < bevel.min[1] && bevel.min[1] < frame.min[1]);
    let streaks: Vec<_> = with(light).collect();
    assert!(streaks.len() >= 2, "streaks of reflected light");
    for streak in streaks {
        assert!(streak.max[1] <= face.min[1], "on the glass: {streak:?}");
        assert!(inside(streak, face), "within it: {streak:?}");
    }
}

#[test]
fn the_mirror_renders_in_every_view() {
    let spec = SpriteSpec {
        shape: FurnitureShape::Mirror,
        primary_rgb: [200, 216, 228],
        accent_rgb: [238, 244, 248],
        trim_rgb: [138, 110, 74],
    };
    let sprites = generate_furniture_sprites(&spec, 100, 100, 100, "Mirror");
    assert_eq!(
        sprites.spr2.frames.len(),
        12,
        "four rotations at three zooms"
    );
    for (i, frame) in sprites.spr2.frames.iter().enumerate() {
        let opaque = frame.pixels.iter().filter(|p| p.alpha > 0).count();
        assert!(opaque > 20, "view {i} draws the mirror ({opaque} pixels)");
    }
}

/// Every view of `shape` draws it, in four rotations at three zooms.
fn renders_in_every_view(shape: FurnitureShape, label: &str) {
    let spec = SpriteSpec {
        shape,
        primary_rgb: [168, 204, 228],
        accent_rgb: [78, 154, 72],
        trim_rgb: [240, 238, 232],
    };
    let sprites = generate_furniture_sprites(&spec, 100, 100, 100, label);
    assert_eq!(
        sprites.spr2.frames.len(),
        12,
        "four rotations at three zooms"
    );
    for (i, frame) in sprites.spr2.frames.iter().enumerate() {
        let opaque = frame.pixels.iter().filter(|p| p.alpha > 0).count();
        assert!(opaque > 20, "view {i} draws the {label} ({opaque} pixels)");
    }
}

#[test]
fn the_window_hangs_on_the_wall_its_glass_framed_and_split_into_panes() {
    let (glass, sky, frame_rgb) = ([168, 204, 228], [244, 248, 250], [240, 238, 232]);
    let boxes = shape_geometry(FurnitureShape::Window, glass, sky, frame_rgb);
    // Wall-hung: nothing reaches the floor, everything is against the wall behind it (+y).
    for b in &boxes {
        assert!(b.min[2] >= 0.4, "off the floor: {b:?}");
        assert!(b.min[1] >= 0.30 && b.max[1] <= 0.46, "on the wall: {b:?}");
    }
    let with = |rgb: [u8; 3]| boxes.iter().filter(move |b| b.base_rgb == rgb);
    let pane = with(glass).next().expect("the glass");
    let trim: Vec<_> = with(frame_rgb).collect();
    let frame = trim
        .iter()
        .find(|b| b.max[1] == 0.46 && b.min[1] == 0.40)
        .expect("a frame");
    // The glass sits inside the frame, in front of it.
    assert!(pane.min[0] > frame.min[0] && pane.max[0] < frame.max[0]);
    assert!(pane.min[2] > frame.min[2] && pane.max[2] < frame.max[2]);
    assert!(pane.max[1] <= frame.min[1]);
    // Two muntins cross the glass in front of it: one up it, one across it.
    let muntins: Vec<_> = trim.iter().filter(|b| b.max[1] <= pane.min[1]).collect();
    assert_eq!(muntins.len(), 2, "{muntins:?}");
    assert!(
        muntins
            .iter()
            .any(|m| m.min[2] == pane.min[2] && m.max[2] == pane.max[2])
    );
    assert!(
        muntins
            .iter()
            .any(|m| m.min[0] == pane.min[0] && m.max[0] == pane.max[0])
    );
    // A sill under the frame, out into the room further than the frame.
    let sill = trim
        .iter()
        .find(|b| b.min[2] < frame.min[2])
        .expect("a sill");
    assert!(sill.min[1] < pane.min[1] && sill.max[2] > frame.min[2]);
    // A glint of sky on the glass.
    for glint in with(sky) {
        assert!(glint.max[1] <= pane.min[1], "on the glass: {glint:?}");
        assert!(glint.min[2] > pane.min[2] && glint.max[2] < pane.max[2]);
    }
}

#[test]
fn the_houseplant_stands_in_its_pot_its_fronds_spreading_above_it() {
    let (clay, leaf, rim) = ([184, 100, 62], [78, 154, 72], [140, 74, 44]);
    let boxes = shape_geometry(FurnitureShape::Houseplant, clay, leaf, rim);
    // On the floor, within its tile.
    assert!(boxes.iter().any(|b| b.min[2] == 0.0), "on the floor");
    for b in &boxes {
        assert!(b.min[0] >= -0.5 && b.max[0] <= 0.5 && b.min[1] >= -0.5 && b.max[1] <= 0.5);
    }
    let pot = boxes.iter().find(|b| b.base_rgb == clay).expect("a pot");
    let rim = boxes.iter().find(|b| b.base_rgb == rim).expect("a rim");
    assert!(rim.min[2] >= pot.max[2] && rim.min[0] < pot.min[0]);
    // The leaves grow above the rim and spread wider than it.
    let leaves: Vec<_> = boxes
        .iter()
        .filter(|b| b.base_rgb == leaf || b.base_rgb == shade(leaf, 4, 5))
        .collect();
    assert!(leaves.len() >= 5, "a crown of fronds");
    for l in &leaves {
        assert!(l.min[2] >= rim.max[2], "above the rim: {l:?}");
    }
    let spread = leaves.iter().map(|l| l.max[0]).fold(f32::MIN, f32::max);
    assert!(spread > rim.max[0], "wider than the pot");
}

#[test]
fn the_window_and_the_houseplant_render_in_every_view() {
    renders_in_every_view(FurnitureShape::Window, "Window");
    renders_in_every_view(FurnitureShape::Houseplant, "Houseplant");
}
