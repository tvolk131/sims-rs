//! The Goths' lot booted and run by the simulation (`sims_vm::boot::Lot`),
//! with its people drawn from the state it reaches as it runs. Needs
//! `SIMS_INSTALL`; skipped when it is unset. Nothing from the game is
//! kept.

use sims_people::lot::NEAR_PIXELS_PER_UNIT;
use sims_people::raster::Target;
use sims_people::raster::{Camera, Canvas};
use sims_people::{
    Assets, Body, Cast, Library, People, Player, View, base_clip, placement, residents_of,
};
use sims_render::{Camera as LotCamera, Walls, Zoom};
use sims_sim::World;
use sims_vm::boot::{Frames, Lot, StepError};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn install() -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(root) => Some(PathBuf::from(root)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping the booted lot test");
            None
        }
    }
}

fn fixture_house(root: &std::path::Path) -> PathBuf {
    root.join("UserData/Houses/House05.iff")
}

const BACKGROUND: [u8; 4] = [0, 0, 0, 255];

/// Ticks between the states drawn.
const EVERY: u32 = 30;

/// More ticks than the boot runs today; the test stops there if the
/// simulation gets that far.
const LAST: u32 = 3000;

#[test]
fn the_people_of_a_running_lot_are_drawn_from_its_state() {
    let Some(root) = install() else { return };
    let house = fixture_house(&root);
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let cast = Cast::of_house(&root, &house).unwrap();
    let assets = Assets::scan(&root).unwrap();
    let library = Library::scan(&assets).unwrap();
    let mut player = Player::new(&assets, &library);
    // Each person's body and base clip, loaded when it first appears.
    let mut bodies = BTreeMap::new();
    // The most people placed in one drawn state, and the states drawn.
    let mut most = 0;
    let mut drawn = 0;
    loop {
        if lot.ticks().is_multiple_of(EVERY) {
            let world = lot.world();
            for resident in residents_of(&cast, world).unwrap() {
                bodies.entry(resident.id).or_insert_with(|| {
                    let body = Body::load(&assets, &resident.skeleton, &resident.outfit).unwrap();
                    (body, base_clip(&resident.person, &resident.skeleton))
                });
            }
            let mut placed = 0;
            for (id, animator) in &world.animators {
                let Some(root) = placement(animator) else {
                    continue;
                };
                let Some((body, base)) = bodies.get(id) else {
                    panic!("tick {}: person {id} is placed but not read", lot.ticks());
                };
                let pose = player
                    .pose(&body.skeleton, animator, world.base_layers.get(id), base)
                    .unwrap();
                let bones = pose.world(&body.skeleton, root);
                // Drawn alone, with the camera on the person, it covers
                // part of the frame, and only part. The camera is on the
                // skeleton's root bone (bone 0, `ROOT`), not on the
                // animator's position: a clip can carry the body tiles
                // away from it (climbing the stairs moves it four tiles
                // from the foot of the stairs).
                let body_root = bones.first().map_or(root.translation, |b| b.translation);
                let camera = Camera::house_view(40.0, body_root);
                let mut canvas = Canvas::new(200, 200, BACKGROUND);
                canvas.draw_body(&camera, body, &bones);
                let covered = canvas
                    .rgba
                    .chunks(4)
                    .filter(|p| *p != BACKGROUND.as_slice())
                    .count();
                assert!(
                    (500..20_000).contains(&covered),
                    "tick {}: person {id} covers {covered} pixels",
                    lot.ticks()
                );
                placed += 1;
            }
            most = most.max(placed);
            drawn += 1;
        }
        if lot.ticks() >= LAST {
            break;
        }
        match lot.step() {
            Ok(_) => {}
            // A tick or a frame that reaches what is not ported yet ends
            // the run; it is not this crate's to fix.
            Err(StepError::Tick { .. } | StepError::Frame { .. }) => break,
            Err(e) => panic!("tick {}: {e}", lot.ticks() + 1),
        }
    }
    eprintln!(
        "{} ticks run, {drawn} states drawn, at most {most} people placed",
        lot.ticks()
    );
    // The family is placed. How far the run gets is the simulation's to
    // say; the state before the first tick is always drawn.
    assert!(most >= 3, "at most {most} people placed");
    assert!(drawn >= 1, "no state was drawn");
}

/// A depth image that counts what is drawn into it, for [`People::draw`].
struct Frame {
    width: u32,
    height: u32,
    depth: Vec<f32>,
    /// Whether each pixel was written.
    written: Vec<bool>,
}

impl Frame {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            depth: vec![f32::INFINITY; (width * height) as usize],
            written: vec![false; (width * height) as usize],
        }
    }

    /// How many pixels were written within `reach` pixels of `at`.
    fn near(&self, [x, y]: [f32; 2], reach: f32) -> usize {
        let range = |c: f32, side: u32| {
            let low = (c - reach).max(0.0) as u32;
            let high = ((c + reach).max(0.0) as u32).min(side);
            low..high
        };
        range(y, self.height)
            .flat_map(|py| range(x, self.width).map(move |px| (py * self.width + px) as usize))
            .filter(|&i| self.written[i])
            .count()
    }
}

impl Target for Frame {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        z < self.depth[(y * self.width + x) as usize]
    }

    fn write(&mut self, x: u32, y: u32, z: f32, _: [u8; 4], _: f32) {
        let i = (y * self.width + x) as usize;
        self.depth[i] = z;
        self.written[i] = true;
    }
}

/// A stand-in for the lot renderer's depth: nearer the viewer and higher
/// is nearer. Only the order matters here.
fn stand_in_depth([x, y]: [f32; 2], elevation: f32, level: i32) -> f32 {
    -3.0 * (x + y) - elevation / 2.0 - 116.0 * (level - 1) as f32
}

#[test]
fn the_people_of_a_running_lot_are_drawn_in_the_lot_renderers_view() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    let mut drawn = 0;
    let mut most = 0;
    let mut checked = 0;
    loop {
        if lot.ticks().is_multiple_of(EVERY) {
            let world = lot.world();
            assert_eq!(people.update(world), Vec::<String>::new());
            // Each person drawn alone, in a world holding only them, so
            // the pixels near where they stand are theirs.
            let ids: Vec<u16> = world.animators.keys().copied().collect();
            let solos: Vec<(u16, World)> = ids
                .iter()
                .map(|&id| {
                    let mut solo = world.clone();
                    solo.animators.retain(|&other, _| other == id);
                    (id, solo)
                })
                .collect();
            for rotation in 0..4 {
                let mut camera = LotCamera {
                    zoom: Zoom::Far,
                    rotation,
                    level: 2,
                    origin: [0, 0],
                    walls: Walls::Up,
                    focus: Default::default(),
                };
                // The whole lot fits: its diagonal is 128 tiles of 16
                // pixels at the far zoom, its depth 128 of 8. People stand
                // on the road at the lot's corners.
                camera.center_on([32 * 16, 32 * 16], [1200, 700]);
                let (posed, problems) = people.posed(world, camera.level);
                assert!(problems.is_empty(), "{problems:?}");
                // Where the lot renderer puts each person's position: its
                // own projection, the animator's position rounded to a
                // sixteenth, raised by the ground, one column right as it
                // draws objects. A clip may carry the body away from the
                // position (the stair climb carries it four tiles); such
                // people are left out.
                let stands: Vec<(u16, [i32; 2])> = posed
                    .iter()
                    .filter(|p| {
                        let [r, b] = [p.root.translation, p.bones[0].translation];
                        (r.x - b.x).abs().max((r.z - b.z).abs()) < 1.5
                    })
                    .map(|p| {
                        let [x, y, _] = world.animators[&p.id].position.map(|v| v.to_f32());
                        let fine = [x, y].map(|v| v.round() as i32);
                        let [p0, p1, _] = world.animators[&p.id].position;
                        let ground = sims_sim::head::ground_height(world, [p0, p1])
                            .map(|h| h.to_f32())
                            .unwrap_or(0.0);
                        let elevation = (ground * NEAR_PIXELS_PER_UNIT).round() as i32;
                        let level = if p.level <= 1 { 1 } else { p.level };
                        let [sx, sy] =
                            camera.project_fine(camera.rotate_fine(fine), level, elevation);
                        (p.id, [sx + 1, sy])
                    })
                    .collect();
                let placed = posed.len();
                drop(posed);
                most = most.max(placed);
                for (id, [x, y]) in stands {
                    let solo = &solos.iter().find(|(other, _)| *other == id).unwrap().1;
                    let mut frame = Frame::new(2400, 1400);
                    let report = people.draw(solo, &camera, &mut frame, stand_in_depth);
                    assert_eq!(report.people, 1);
                    assert!(report.problems.is_empty(), "{:?}", report.problems);
                    let near = frame.near([x as f32, y as f32], 20.0);
                    assert!(
                        near > 20,
                        "tick {}, rotation {rotation}: person {id} at {x}, {y}: {near} pixels",
                        lot.ticks(),
                    );
                    checked += 1;
                }
            }
            drawn += 1;
        }
        if lot.ticks() >= LAST {
            break;
        }
        match lot.step() {
            Ok(_) => {}
            Err(StepError::Tick { .. } | StepError::Frame { .. }) => break,
            Err(e) => panic!("tick {}: {e}", lot.ticks() + 1),
        }
    }
    assert!(most >= 3, "at most {most} people placed");
    assert!(drawn >= 1);
    assert!(checked >= 4 * 3, "{checked} people checked");

    // People who change clothes are dressed again; people who leave are
    // forgotten.
    let mut world = lot.world().clone();
    let body_mesh_of = |people: &mut People, world: &World, id: u16| -> String {
        let expected_body = world
            .person_outfits
            .get(&id)
            .and_then(|po| po.body.as_ref())
            .map(|slot| slot.suit.as_str())
            .or_else(|| {
                world.objects[&id]
                    .person
                    .as_ref()
                    .map(|p| p.appearance[0].as_str())
            })
            .expect("person has a body appearance");
        let (posed, problems) = people.posed(world, 2);
        assert!(problems.is_empty(), "{problems:?}");
        let body = posed
            .iter()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("person {id} must be posed"))
            .body;
        body.parts
            .iter()
            .find(|part| part.appearance.eq_ignore_ascii_case(expected_body))
            .unwrap_or_else(|| panic!("person {id} must render body appearance {expected_body:?}"))
            .mesh
            .name
            .clone()
    };
    assert_eq!(people.update(&world), Vec::<String>::new());
    let posed_ids: Vec<u16> = people.posed(&world, 2).0.iter().map(|p| p.id).collect();
    let (&[first, second], _) = posed_ids.split_first_chunk::<2>().unwrap();
    let first_before = body_mesh_of(&mut people, &world, first);
    let second_before = body_mesh_of(&mut people, &world, second);
    assert_ne!(
        first_before, second_before,
        "test requires two posed residents with distinct body meshes"
    );
    // Authoritative `world.person_outfits` change invalidates and re-dresses.
    let second_outfit = world
        .person_outfits
        .get(&second)
        .expect("running lot dresses residents into person_outfits")
        .clone();
    world.person_outfits.insert(first, second_outfit);
    assert_eq!(people.update(&world), Vec::<String>::new());
    assert_eq!(
        body_mesh_of(&mut people, &world, first),
        second_before,
        "person {first} wears person {second}'s body via authoritative person_outfits"
    );
    // Fallback path when `world.person_outfits` is absent follows `person.appearance`.
    world.person_outfits.remove(&first);
    assert_eq!(people.update(&world), Vec::<String>::new());
    assert_eq!(
        body_mesh_of(&mut people, &world, first),
        first_before,
        "fallback restores person {first}'s saved body"
    );
    let theirs = world.objects[&second]
        .person
        .as_ref()
        .unwrap()
        .appearance
        .clone();
    world
        .objects
        .get_mut(&first)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .appearance = theirs;
    assert_eq!(people.update(&world), Vec::<String>::new());
    assert_eq!(
        body_mesh_of(&mut people, &world, first),
        second_before,
        "fallback re-dresses person {first}"
    );
    world.objects.remove(&first);
    people.update(&world);
    assert!(people.posed(&world, 2).0.iter().all(|p| p.id != first));
}

/// How many pixels of `canvas` differ from `base`, within `area` (left,
/// top, right, bottom; all of it when None).
fn changed(
    base: &sims_render::Canvas,
    canvas: &sims_render::Canvas,
    area: Option<[i32; 4]>,
) -> usize {
    let [l, t, r, b] = area.unwrap_or([0, 0, base.width as i32, base.height as i32]);
    (t.max(0)..b.min(base.height as i32))
        .flat_map(|y| (l.max(0)..r.min(base.width as i32)).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let i = y as usize * base.width + x as usize;
            base.color[i] != canvas.color[i]
        })
        .count()
}

/// The lot renderer's canvas, noting which pixels it takes by its sprite
/// rule (not faint, no farther than what is there), apart from its IDs.
struct Taken {
    canvas: sims_render::Canvas,
    taken: Vec<bool>,
}

impl Target for Taken {
    fn size(&self) -> (u32, u32) {
        Target::size(&self.canvas)
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        Target::passes(&self.canvas, x, y, z)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        if texel[3] >= sims_render::canvas::FAINT && Target::passes(&self.canvas, x, y, z) {
            self.taken[y as usize * self.canvas.width + x as usize] = true;
        }
        Target::write(&mut self.canvas, x, y, z, texel, shade);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        if texel[3] >= sims_render::canvas::FAINT && Target::passes(&self.canvas, x, y, z) {
            self.taken[y as usize * self.canvas.width + x as usize] = true;
        }
        Target::write_coloured(&mut self.canvas, x, y, z, texel, shade);
    }

    fn set_id(&mut self, id: Option<u16>) {
        Target::set_id(&mut self.canvas, id);
    }
}

/// Every pixel of `canvas`, as (x, y).
fn pixels(canvas: &sims_render::Canvas) -> impl Iterator<Item = (i32, i32)> + use<> {
    let [w, h] = [canvas.width as i32, canvas.height as i32];
    (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
}

/// Drawn over the lot the lot renderer drew, people are hidden by what
/// stands in front of them, and not by the floor or ground they stand
/// on. Each person is drawn alone and compared with the same person laid
/// over everything. The camera shows the ground level, where the Goths
/// are, with the walls down; seen from upstairs, the upper floor hides
/// everyone below it.
#[test]
fn the_lot_hides_the_people_behind_it() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    // Per person and view: pixels shown and laid, of the whole body and
    // of the feet.
    let mut seen: Vec<(u16, [usize; 4])> = Vec::new();
    while lot.ticks() < 600 {
        if lot.ticks().is_multiple_of(120) {
            let world = lot.world();
            assert_eq!(people.update(world), Vec::<String>::new());
            let shape = sims_render::Lot::from_world(world).unwrap();
            let ids: Vec<u16> = world.animators.keys().copied().collect();
            for rotation in 0..4 {
                let mut camera = LotCamera {
                    zoom: Zoom::Medium,
                    rotation,
                    level: 1,
                    origin: [0, 0],
                    walls: Walls::Down,
                    focus: Default::default(),
                };
                camera.center_on(shape.built_center(), [400, 300]);
                let view = View::new(&camera);
                let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
                sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut base);
                // The lot alone names objects at some pixels, never a
                // person.
                let named = pixels(&base).filter_map(|(x, y)| base.id_at(x, y));
                let named: Vec<u16> = named.collect();
                assert!(!named.is_empty());
                assert!(named.iter().all(|i| world.objects[i].person.is_none()));
                for &id in &ids {
                    let mut solo = world.clone();
                    solo.animators.retain(|&other, _| other == id);
                    let (posed, _) = people.posed(&solo, camera.level);
                    let Some(feet) = posed.first().map(|p| {
                        let (fine, elevation) = view.place(p.root.translation);
                        view.screen(fine, elevation, p.level).map(|v| v as i32)
                    }) else {
                        continue;
                    };
                    drop(posed);
                    let mut on = base.clone();
                    let report = people.draw_on_lot(&solo, &camera, &mut on);
                    assert!(report.problems.is_empty(), "{:?}", report.problems);
                    // Drawn again, noting apart from the IDs which pixels
                    // the canvas took: those name the person, or the
                    // plumb bob they hold where the bob's own draw took
                    // them, and every other pixel names what it named
                    // before. Which pixels are the bob's is told by a
                    // draw without it: a pixel the body took there, with
                    // the same colour, is the body's.
                    let bob = sims_people::bob::held_by(&solo, id);
                    let depth = sims_render::depth::Depth::new(&camera);
                    let mut note = |world: &World| {
                        let mut noted = Taken {
                            canvas: base.clone(),
                            taken: vec![false; base.width * base.height],
                        };
                        people.draw(world, &camera, &mut noted, |f, e, l| depth.point(f, e, l));
                        noted
                    };
                    let noted = note(&solo);
                    assert_eq!(noted.canvas, on);
                    let mut bobless = solo.clone();
                    if bob.is_some() {
                        bobless.objects.get_mut(&id).unwrap().slots[2].object = 0;
                    }
                    let body = note(&bobless);
                    for (x, y) in pixels(&on) {
                        let i = y as usize * on.width + x as usize;
                        let expected = if noted.taken[i] {
                            // The body's pixel if the bob-less draw gave it
                            // the same colour, else the bob's. A bob pixel
                            // drawn over the body in the body's very colour
                            // cannot be told apart this way (none in this
                            // fixture).
                            let bodys = body.taken[i] && body.canvas.color[i] == on.color[i];
                            if bodys { Some(id) } else { bob.or(Some(id)) }
                        } else {
                            assert_eq!(on.color[i], base.color[i], "{x}, {y}");
                            base.id_at(x, y)
                        };
                        assert_eq!(on.id_at(x, y), expected, "{x}, {y}");
                    }
                    // Laid over everything: clear the lot's depth buffer so
                    // nothing on the lot hides the person while keeping their
                    // real 16-bit depths (which `Canvas::put` clamps to
                    // `0..=65535`) so self-occlusion matches `on`.
                    let mut over = base.clone();
                    over.depth.fill(sims_render::EMPTY_DEPTH);
                    people.draw_on_lot(&solo, &camera, &mut over);
                    // The feet: a band a few pixels above the point the
                    // person stands on.
                    let [x, y] = feet;
                    let band = Some([x - 16, y - 10, x + 16, y + 3]);
                    let counts = [
                        changed(&base, &on, None),
                        changed(&base, &over, None),
                        changed(&base, &on, band),
                        changed(&base, &over, band),
                    ];
                    let [shown, laid, ..] = counts;
                    assert!(
                        shown <= laid,
                        "tick {}, rotation {rotation}, person {id}: {shown} > {laid}",
                        lot.ticks()
                    );
                    seen.push((id, counts));
                }
            }
        }
        match lot.step() {
            Ok(_) => {}
            Err(StepError::Tick { .. } | StepError::Frame { .. }) => break,
            Err(e) => panic!("tick {}: {e}", lot.ticks() + 1),
        }
    }
    // Something in front of someone hides them at times (in this run, a
    // hedge, the porch railing, a bookcase, a bed's posts).
    assert!(seen.iter().any(|(_, [shown, laid, ..])| shown < laid));
    // Their feet show on the floor and grass they stand on, unless
    // something stands in front of them: in most views, some of the feet
    // are drawn. A floor or ground drawn nearer than the person would
    // hide nearly all of them.
    let feet: Vec<bool> = seen
        .iter()
        .filter(|(_, c)| c[3] > 0)
        .map(|(_, c)| c[2] > 0)
        .collect();
    let shown = feet.iter().filter(|&&f| f).count();
    assert!(
        feet.len() >= 20 && shown * 4 >= feet.len() * 3,
        "feet shown in {shown} of {} views",
        feet.len()
    );
    // Nobody is hidden through the whole run.
    let mut by_person: BTreeMap<u16, [usize; 2]> = BTreeMap::new();
    for (id, [shown, laid, ..]) in &seen {
        let total = by_person.entry(*id).or_default();
        total[0] += shown;
        total[1] += laid;
    }
    for (id, [shown, laid]) in by_person {
        assert!(
            shown * 4 >= laid,
            "person {id}: {shown} of {laid} pixels shown"
        );
    }
}

/// A person upstairs stands on the upper floor, which the terrain under
/// the house lifts as it lifts the ground floor. At tick 1000 Bella
/// (person 18) plays with the dollhouse on level 2; seen from there with
/// the walls down, most of her shows over the floor she kneels on (the
/// front wall's strip hides the rest). Standing at the floor's height
/// without the terrain, the floor hid all of her.
#[test]
fn a_person_upstairs_stands_on_the_upper_floor() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1000 {
        lot.step().unwrap();
    }
    let world = lot.world();
    assert_eq!(World::tile(world.objects[&18].position), [25, 25, 2]);
    assert_eq!(people.update(world), Vec::<String>::new());
    let mut solo = world.clone();
    solo.animators.retain(|&id, _| id == 18);
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 2,
        origin: [400, -350],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut base);
    let mut on = base.clone();
    let report = people.draw_on_lot(&solo, &camera, &mut on);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.people, 1);
    let mut over = base.clone();
    over.depth.fill(sims_render::EMPTY_DEPTH);
    people.draw_on_lot(&solo, &camera, &mut over);
    let [shown, laid] = [changed(&base, &on, None), changed(&base, &over, None)];
    assert!(laid > 200, "{laid}");
    assert!(shown * 3 >= laid * 2, "{shown} of {laid} pixels shown");
}

/// The bob's green: green well above red and blue, and bright.
fn bob_green([r, g, b]: [u8; 3]) -> bool {
    let [r, g, b] = [r, g, b].map(i32::from);
    g > r + 50 && g > b + 50 && g > 120
}

/// The plumb bob over the selected person: in a state where Mortimer
/// (person 21) reads on the porch bench, as in a screenshot of the
/// original at medium zoom (7:38 AM, camera origin (335, −560), cutaway),
/// its green pixels span the box the original's do, x 427 to 434 and
/// y 74 to 97, within a pixel in x and two pixels in y; the pixels inside
/// the box are not compared one by one. Taken out of his head slot, it is
/// not drawn.
#[test]
fn the_plumb_bob_floats_over_the_selected_persons_head() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let world = lot.world();
    assert_eq!(world.selected(), Some(21));
    assert_eq!(sims_people::bob::held_by(world, 21), Some(383));
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut base);
    assert_eq!(people.update(world), Vec::<String>::new());
    let mut green = |world: &World| {
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        let found: Vec<(i32, i32)> = pixels(&canvas)
            .filter(|&(x, y)| (400..470).contains(&x) && (50..130).contains(&y))
            .filter(|&(x, y)| bob_green(canvas.pixel_rgb(x as usize, y as usize)))
            .collect();
        (found, canvas)
    };
    let (found, canvas) = green(world);
    assert!(found.len() > 60, "{}", found.len());
    let xs = found.iter().map(|p| p.0);
    let ys = found.iter().map(|p| p.1);
    let [x0, x1, y0, y1] = [
        xs.clone().min().unwrap(),
        xs.max().unwrap(),
        ys.clone().min().unwrap(),
        ys.max().unwrap(),
    ];
    assert!(
        (x0 - 427).abs() <= 1 && (x1 - 434).abs() <= 1,
        "x {x0}..{x1}"
    );
    // At spin 0 under Direct3D 6's integer pixel centres, the bob's sharp
    // top and bottom tips (2.1 units ≈ 27.4 medium-zoom px) land on a pixel
    // column and reach y = 72..=99, within 2 px of the 7:38 AM screenshot's
    // 74..=97 at a different spin and pose.
    assert!((y0 - 74).abs() <= 2 && (y1 - 97).abs() <= 2, "y {y0}..{y1}");
    // Brighter on the viewer's left than on the right, as in the
    // screenshot.
    let middle = (x0 + x1) / 2;
    let mean = |side: &dyn Fn(i32) -> bool| {
        let g: Vec<u32> = found
            .iter()
            .filter(|p| side(p.0))
            .map(|&(x, y)| u32::from(canvas.pixel_rgb(x as usize, y as usize)[1]))
            .collect();
        g.iter().sum::<u32>() / g.len() as u32
    };
    assert!(mean(&|x| x < middle) > mean(&|x| x > middle));
    // Its pixels name the bob, not Mortimer.
    assert!(found.iter().all(|&(x, y)| canvas.id_at(x, y) == Some(383)));
    // Out of the slot, no bob.
    let mut without = world.clone();
    without.objects.get_mut(&21).unwrap().slots[2].object = 0;
    assert_eq!(green(&without).0, Vec::new());
}

/// A hidden person (object data word 34) is not drawn, nor what they
/// hold, but the standard bob in their head slot is (0x4aad39, 0x459dc2,
/// 0x5862b2). A date or star bob is not then, nor over a holder with bit
/// 0 of person word 74, and a hidden bob never is.
#[test]
fn a_hidden_person_shows_only_the_standard_bob() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    let cast = Cast::of_house(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 21);
    let shape = sims_render::Lot::from_world(&solo).unwrap();
    let mut base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw(&solo, &shape, &mut opened.assets, &camera, &mut base);
    // Something in view, put in Mortimer's carry slot.
    let carried = pixels(&base)
        .filter_map(|(x, y)| base.id_at(x, y))
        .find(|id| solo.objects[id].slots.iter().all(|s| s.object == 0))
        .expect("a plain object is in view");
    let position = solo.objects[&21].position;
    let object = solo.objects.get_mut(&carried).unwrap();
    object.position = position;
    object.data[2] = 21;
    object.data[3] = 0;
    solo.objects.get_mut(&21).unwrap().slots[1].object = carried as i16;
    assert!(sims_render::held_by(&solo, 21).contains(&carried));
    base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw_lot(&solo, &shape, &mut opened.assets, &camera, &mut base);
    // The pixels Mortimer, the bob and what he holds cover.
    let mut covered_at = |world: &World, camera: &LotCamera| {
        assert_eq!(people.update(world), Vec::<String>::new());
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        let attach = people.held_attach(camera);
        sims_render::draw_held_with_attach(
            world,
            &shape,
            &mut opened.assets,
            camera,
            Default::default(),
            &attach,
            &mut canvas,
        );
        let count = |wanted: &dyn Fn(u16) -> bool| {
            pixels(&canvas)
                .filter(|&(x, y)| canvas.id_at(x, y).is_some_and(wanted))
                .count()
        };
        let in_hand = count(&|id| id == carried);
        (
            drawn.people,
            count(&|id| id == 21),
            count(&|id| id == 383),
            in_hand,
        )
    };
    let (n, body, bob, book) = covered_at(&solo, &camera);
    assert!(
        n == 1 && body > 200 && bob > 60 && book > 0,
        "{n} {body} {bob} {book}"
    );
    let mut hidden = solo.clone();
    hidden.objects.get_mut(&21).unwrap().data[34] = 1;
    assert_eq!(covered_at(&hidden, &camera), (0, 0, bob, 0));
    // Above the top level shown, word 40 shows the person alone: the bob
    // is an object of its own.
    let mut above = solo.clone();
    let person = above.objects.get_mut(&21).unwrap().person.as_mut();
    person.unwrap().data[40] = 1;
    let (n, body, bob_above, _) = covered_at(&above, &LotCamera { level: 0, ..camera });
    assert!(
        n == 1 && body > 200 && bob_above == 0,
        "{n} {body} {bob_above}"
    );
    // The bob's own tile and level decide, not its holder's (0x4ab581):
    // up a level, or on the lot's edge, it is not drawn over him.
    let person_at = solo.objects[&21].position;
    for moved in [
        [person_at[0], person_at[1], person_at[2] + 1],
        [8, person_at[1], person_at[2]],
    ] {
        let mut away = solo.clone();
        away.objects.get_mut(&383).unwrap().position = moved;
        let (n, body, bob, _) = covered_at(&away, &camera);
        assert!(
            n == 1 && body > 200 && bob == 0,
            "{moved:?} {n} {body} {bob}"
        );
    }
    let mut no_bob = solo.clone();
    no_bob.objects.get_mut(&383).unwrap().data[34] = 1;
    let (n, body, bob, _) = covered_at(&no_bob, &camera);
    assert!(n == 1 && body > 200 && bob == 0, "{n} {body} {bob}");
    let others: Vec<u32> = lot
        .catalog()
        .objects
        .iter()
        .map(|o| o.guid)
        .filter(|&guid| {
            let mode = cast
                .animated_suit(guid)
                .and_then(|suit| sims_people::bob::Mode::of_suit(&suit));
            mode.is_some_and(|mode| mode != sims_people::bob::Mode::Arrow)
        })
        .collect();
    for guid in others {
        let mut other = solo.clone();
        other.objects.get_mut(&383).unwrap().guid = guid;
        assert!(covered_at(&other, &camera).2 > 0);
        let mut flagged = other.clone();
        let person = flagged.objects.get_mut(&21).unwrap().person.as_mut();
        person.unwrap().data[74] = 1;
        let (n, body, bob, _) = covered_at(&flagged, &camera);
        assert!(n == 1 && body > 200 && bob == 0, "{n} {body} {bob}");
        other.objects.get_mut(&21).unwrap().data[34] = 1;
        assert_eq!(covered_at(&other, &camera), (0, 0, 0, 0));
    }
}

/// What a hidden person holds is not drawn by the lot renderer alone
/// either, which knows no one's attach points.
#[test]
fn what_a_hidden_person_holds_needs_no_attach_points_to_hide() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let mut world = lot.world().clone();
    let shape = sims_render::Lot::from_world(&world).unwrap();
    let mut seen = |world: &World, wanted: Option<u16>| {
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut canvas);
        pixels(&canvas)
            .filter_map(|(x, y)| canvas.id_at(x, y))
            .find(|id| match wanted {
                Some(wanted) => *id == wanted,
                None => world.objects[id].slots.iter().all(|s| s.object == 0),
            })
    };
    let carried = seen(&world, None).expect("a plain object is in view");
    let position = world.objects[&21].position;
    let object = world.objects.get_mut(&carried).unwrap();
    object.position = position;
    object.data[2] = 21;
    object.data[3] = 0;
    world.objects.get_mut(&21).unwrap().slots[1].object = carried as i16;
    assert_eq!(seen(&world, Some(carried)), Some(carried));
    world.objects.get_mut(&21).unwrap().data[34] = 1;
    assert_eq!(seen(&world, Some(carried)), None);
    // Nor with no slot to hold it at: no entry of the list names it and
    // its own slot word is -1 (0x459dbb ends the draw first).
    world.objects.get_mut(&21).unwrap().slots[1].object = 0;
    world.objects.get_mut(&carried).unwrap().data[3] = -1;
    assert_eq!(seen(&world, Some(carried)), None);
}

/// The person under the pointer goes to full light over 250 ms of the
/// clock and back again after (0x590ddb to 0x590e13), and at once while
/// the clock is 0.
#[test]
fn the_pointed_person_fades_to_full_light_and_back() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    // Cassandra, in room 4 at its light, below full.
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    assert!(sims_people::lot::level(&solo, 16) < 1.0);
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let [x, y, _] = solo.objects[&16].position;
    camera.center_on([x, y], [400, 300]);
    assert_eq!(people.update(&solo), Vec::<String>::new());
    let mut drawn = |pointed: Option<u16>, clock: u32| {
        people.set_pointed(pointed);
        people.set_clock(clock);
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        let report = people.draw_on_lot(&solo, &camera, &mut canvas);
        assert_eq!(report.people, 1);
        (canvas.color, people.level_fading())
    };
    let (room, _) = drawn(None, 0);
    let (full, fading) = drawn(Some(16), 0);
    assert!(room != full && !fading);
    // Someone else under the pointer is not them.
    assert_eq!(drawn(Some(21), 0), (room.clone(), false));
    assert_eq!(drawn(None, 1000), (room.clone(), false));
    assert_eq!(drawn(Some(16), 2000), (room.clone(), true));
    let (between, fading) = drawn(Some(16), 2125);
    assert!(fading && between != room && between != full);
    assert_eq!(drawn(Some(16), 2250), (full.clone(), false));
    assert_eq!(drawn(None, 3000), (full, true));
    assert_eq!(drawn(None, 3250), (room.clone(), false));
    // A fade ends with the draws of the person: not drawn, none is under
    // way, and one who comes back has their room's level.
    assert!(drawn(Some(16), 4000).1);
    let mut gone = solo.clone();
    gone.animators.remove(&16);
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    assert_eq!(people.draw_on_lot(&gone, &camera, &mut canvas).people, 0);
    assert!(!people.level_fading());
    people.set_pointed(None);
    people.set_clock(4100);
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    people.draw_on_lot(&solo, &camera, &mut canvas);
    assert!(canvas.color == room && !people.level_fading());
}

/// Poses are given for everyone on the lot, at any top level, its
/// outermost tiles too: only a draw leaves those out.
#[test]
fn poses_are_given_on_the_lots_outermost_tiles() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    solo.objects.get_mut(&16).unwrap().position[0] = 8;
    assert_eq!(people.update(&solo), Vec::<String>::new());
    for top in [1, i32::MAX] {
        let ids: Vec<u16> = people.posed(&solo, top).0.iter().map(|p| p.id).collect();
        assert_eq!(ids, [16], "top {top}");
    }
    assert!(people.posed(&solo, 0).0.is_empty());
    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    assert_eq!(people.draw_on_lot(&solo, &camera, &mut canvas).people, 0);
}

/// A person whose base slot holds a posture's clip and whose playback the
/// simulation does not keep is posed again when the clip's name changes,
/// though the clock has not, and rests when it has none (0x5904af).
#[test]
fn a_posture_clips_name_is_part_of_the_pose() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    let cast = Cast::of_house(&root, &house).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 16);
    solo.base_layers.remove(&16);
    let animator = solo.animators.get_mut(&16).unwrap();
    animator.base = sims_sim::animator::Base::Posture;
    animator.foreground = None;
    animator.carry = None;
    let object = solo.objects.get_mut(&16).unwrap();
    let definition = object.guid;
    object.person.as_mut().unwrap().animations[2].clear();
    let person = object.person.clone().unwrap();
    let definition = solo.characters.definition(definition);
    let names: Vec<Option<String>> = (0..3)
        .map(|posture| cast.base_clip(definition, &person, "adult", posture))
        .collect();
    assert!(names[0].is_some() && names[0] != names[1], "{names:?}");
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let [x, y, _] = solo.objects[&16].position;
    camera.center_on([x, y], [400, 300]);
    let draw = |people: &mut People, world: &World| {
        assert_eq!(people.update(world), Vec::<String>::new());
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        assert_eq!(people.draw_on_lot(world, &camera, &mut canvas).people, 1);
        canvas.color
    };
    let mut frames = Vec::new();
    for posture in [0, 1, 0] {
        solo.animators.get_mut(&16).unwrap().posture = posture;
        let kept = draw(&mut people, &solo);
        let mut fresh = People::open(&root, &house).unwrap();
        assert!(kept == draw(&mut fresh, &solo), "posture {posture}");
        frames.push(kept);
    }
    assert!(frames[0] != frames[1] && frames[0] == frames[2]);
}

/// A person one level above the top one shown is drawn while person word
/// 40 is set (0x4ab611 to 0x4ab62b), and not otherwise.
#[test]
fn a_person_above_the_levels_shown_is_drawn_while_word_40_is_set() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1000 {
        lot.step().unwrap();
    }
    let mut solo = lot.world().clone();
    solo.animators.retain(|&id, _| id == 18);
    assert_eq!(World::tile(solo.objects[&18].position)[2], 2);
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [400, -350],
        walls: Walls::Down,
        focus: Default::default(),
    };
    for (word, drawn) in [(0, 0), (1, 1)] {
        let person = solo.objects.get_mut(&18).unwrap().person.as_mut();
        person.unwrap().data[40] = word;
        assert_eq!(people.update(&solo), Vec::<String>::new());
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        let report = people.draw_on_lot(&solo, &camera, &mut canvas);
        assert_eq!(report.people, drawn, "word 40 = {word}");
        let covers = pixels(&canvas).any(|(x, y)| canvas.id_at(x, y) == Some(18));
        assert_eq!(covers, drawn == 1, "word 40 = {word}");
    }
}

/// Each Goth is lit at the light of the room they stand in, held between
/// a half and full light. A little after 7 in the morning (tick 1100)
/// Mortimer reads on the porch, outdoors in daylight; Cassandra is
/// indoors in room 4, at its light; and Bella is upstairs in a room whose
/// light is 0, which shows 0.8 because someone is in it.
#[test]
fn each_person_is_lit_at_their_rooms_light() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 1100 {
        lot.step().unwrap();
    }
    let world = lot.world();
    let level = |id| sims_people::lot::level(world, id);
    let room = |id: u16| world.room_at(world.objects[&id].position).unwrap();
    assert_eq!((room(21), level(21)), (0, 1.0));
    let kitchen = sims_render::lot::room_light(&world.rooms.rooms[&room(16)]);
    assert_eq!((room(16), level(16)), (4, f32::from(kitchen) / 255.0));
    assert!(level(16) > 0.5 && level(16) < 1.0, "{}", level(16));
    assert_eq!((room(18), level(18)), (1025, 204.0 / 255.0));
}

/// At 8 in the morning (tick 2675) Mortimer stands at the bookcase in room
/// 4, whose two lamps are on, as they are in the original then (track 2's
/// recording of its day has data word 16 at 1 on both). The nearer, four
/// tiles away, lights him at full strength from in front of the viewer;
/// the farther, five tiles away, faintly, twice. Cassandra, outside room 4,
/// takes no lamp.
#[test]
fn the_lamps_of_a_persons_room_light_them() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 2675 {
        lot.step().unwrap();
    }
    let world = lot.world();
    let at = |id: u16| {
        let animator = &world.animators[&id];
        let mut root = placement(animator).unwrap().translation;
        let fine = [animator.position[0], animator.position[1]];
        root.y = sims_sim::head::ground_height(world, fine).unwrap().to_f32();
        root
    };
    let room = |id: u16| world.room_at(world.objects[&id].position).unwrap();
    assert_eq!(room(21), 4);
    let lit: Vec<u16> = world
        .objects
        .iter()
        .filter(|(_, o)| sims_render::lot::gives_light(o))
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(lit, [71, 194]);
    let camera = LotCamera {
        zoom: Zoom::Medium,
        rotation: 0,
        level: 1,
        origin: [335, -560],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    let eye = sims_people::lot::View::new(&camera).eye((800, 600));
    let lamps = sims_people::lot::lamps(world, 1, at(21), eye);
    // The farther lamp's tile is listed twice in room 4, so it lights
    // twice.
    assert_eq!(lamps.len(), 3, "{lamps:?}");
    assert_eq!(lamps[0].strength, 1.0);
    assert!(
        lamps[1].strength > 0.01 && lamps[1].strength < 0.1,
        "{lamps:?}"
    );
    assert_eq!(lamps[1], lamps[2]);
    // Direct3D 6's `D3DLIGHT_PARALLELPOINT` computes the parallel light
    // direction from the view-space origin (the house camera's eye) towards
    // the lamp's `dvPosition`, which at rotation 0 points away from the
    // viewer (+x, -y, +z in our drawing frame).
    assert!(
        lamps[0].towards.x > 0.5 && lamps[0].towards.y < 0.0 && lamps[0].towards.z > 0.5,
        "{lamps:?}"
    );
    assert_ne!(room(16), 4);
    assert!(sims_people::lot::lamps(world, 1, at(16), eye).is_empty());
    // And the drawing takes them: with both lamps off, Mortimer is drawn
    // darker, and nobody else changes.
    let mut people = People::open(&root, &house).unwrap();
    assert_eq!(people.update(world), Vec::<String>::new());
    let base = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    let mut draw = |world: &World| {
        let mut canvas = base.clone();
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        canvas
    };
    let lit = draw(world);
    let mut dark = world.clone();
    for lamp in [71, 194] {
        dark.objects.get_mut(&lamp).unwrap().data[16] = 0;
    }
    assert!(sims_people::lot::lamps(&dark, 1, at(21), eye).is_empty());
    let unlit = draw(&dark);
    let changed: Vec<usize> = (0..lit.color.len())
        .filter(|&i| lit.color[i] != unlit.color[i])
        .collect();
    assert!(changed.len() > 300, "{}", changed.len());
    let sum = |canvas: &sims_render::Canvas| -> u64 {
        changed
            .iter()
            .map(|&i| {
                sims_render::unpack_rgb(canvas.color[i])
                    .iter()
                    .map(|&c| u64::from(c))
                    .sum::<u64>()
            })
            .sum()
    };
    assert!(sum(&lit) > sum(&unlit) + changed.len() as u64 * 6);
}

/// A Sim on a bench, behind its backrest: in a state where Mortimer
/// (person 21) reads on the porch bench (174), as in a screenshot of the
/// original at near zoom (7:12 AM, rotation 2, camera origin (591, −2018),
/// walls down; our frame aligns with it at offset (0, 0)), the backrest's
/// soft top edge blends over his coat, because the original draws the
/// bench after its people (0x4aacb9, 0x4aa1d7). Drawn into the lot under
/// him, the edge blends over the floor. The original shows (32, 16, 8)
/// and (65, 32, 8) at the two pixels compared, in 16-bit colour; each
/// check allows 12 per channel.
#[test]
fn a_bench_in_use_draws_after_the_sim_on_it() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    lot.wait_for_answers();
    let mut people = People::open(&root, &house).unwrap();
    while lot.ticks() < 1260 {
        lot.step().unwrap();
    }
    let world = lot.world();
    // Both porch benches hold someone, and Mortimer holds the plumb bob.
    // Object 67, next to person 18 on their tile, is not held.
    assert_eq!(
        sims_render::holds_person(world),
        [173, 174, 383].into_iter().collect()
    );
    assert_eq!(people.update(world), Vec::<String>::new());
    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 2,
        level: 1,
        origin: [591, -2018],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut frame = |passes: bool| {
        let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
        if passes {
            sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut canvas);
        } else {
            sims_render::draw(world, &shape, &mut opened.assets, &camera, &mut canvas);
        }
        let drawn = people.draw_on_lot(world, &camera, &mut canvas);
        assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
        if passes {
            sims_render::draw_held(world, &shape, &mut opened.assets, &camera, &mut canvas);
        }
        canvas
    };
    let [after, under] = [frame(true), frame(false)];
    for ([x, y], original) in [([385, 311], [32, 16, 8]), ([405, 305], [65, 32, 8])] {
        let at = |c: &sims_render::Canvas| c.rgb565()[y * 800 + x];
        let near = |c: [u8; 3]| c.iter().zip(original).all(|(&a, b)| a.abs_diff(b) <= 12);
        assert!(near(at(&after)), "({x}, {y}): {:?}", at(&after));
        assert!(!near(at(&under)), "({x}, {y}): {:?}", at(&under));
    }
}

/// Mortimer standing without his book, at tick 2854, against the live
/// original at 8:05 AM (near zoom, rotation 2, walls down, scroll
/// (280, −2004), which is camera origin (279, −2004) here). He has put
/// the book back and stands by the stairs. The original's animator for
/// person 21 then held, read from its memory:
///
/// - the foreground layer (+0xc) at phase 0.5004169 (+0x28), clip time
///   599 ms (+0x30), duration 1199 ms (+0x20), speed 1 (+0x24) and
///   weight 1 (+0x2c): here `a2o-idle-neutral-trans-stand-Mstand`;
/// - the base layer (+0x14) at phase 0.4792362, clip time 957 ms,
///   duration 1999 ms, speed 1 and weight 1: here `a2o-standing-loop`;
/// - no carry layer (+0x13c);
/// - the head (+0x210 to +0x218) at heading 0.5969, target heading
///   5.896 (both read to four digits) and turn 0, with person data word
///   42 at 8 (not following).
///
/// The five pixels are inside his outline (the face twice, the hair, the
/// trousers, a shoe). Each is his in our frame (the canvas names person
/// 21 there). The original's colours are in 16-bit colour; each check
/// allows 12 per channel. The control frame is the same lot and held
/// objects without the people pass, which must not already match.
///
/// The same `People` follows the lot every tick: while Mortimer carries
/// his book its mesh is in his rendered body, and at 8:05 it is not.
///
/// His outline is checked at eleven edge points against the original
/// screenshot, including the trousers' edges and the lowest row of his
/// shoe that previously missed by a pixel before matching Direct3D 6's
/// integer pixel centres (0x5cf263, 0x5d3b44).
#[test]
fn mortimer_stands_without_his_book_as_the_original_draws_him() {
    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut opened = sims_render::open_house(&root, &house).unwrap();
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    lot.wait_for_answers();
    let mut people = People::open(&root, &house).unwrap();
    // The parts of Mortimer's rendered body, by appearance name.
    let drawn_parts = |people: &mut People, world: &World| -> Vec<String> {
        let (posed, problems) = people.posed(world, 1);
        assert!(problems.is_empty(), "{problems:?}");
        let mortimer = posed
            .iter()
            .find(|p| p.id == 21)
            .expect("Mortimer is posed");
        mortimer
            .body
            .parts
            .iter()
            .map(|p| p.appearance.clone())
            .collect()
    };
    // The same `People` follows the lot every tick, so the body drawn at
    // the end is the one left after the book is put back.
    let mut book: Option<Vec<String>> = None;
    while lot.ticks() < 2854 {
        lot.step().unwrap();
        let world = lot.world();
        assert_eq!(people.update(world), Vec::<String>::new());
        let held: Vec<String> = world.objects[&21]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .map(|a| a.name.clone())
            .collect();
        if book.is_none() && !held.is_empty() {
            let parts = drawn_parts(&mut people, world);
            for name in &held {
                assert!(parts.contains(name), "{name} is drawn: {parts:?}");
            }
            book = Some(held);
        }
    }
    let held = book.expect("Mortimer carries his book before 8:05");
    assert!(held.iter().any(|n| n.contains("book")), "{held:?}");
    let world = lot.world();
    let parts = drawn_parts(&mut people, world);
    for name in &held {
        assert!(!parts.contains(name), "{name} is still drawn: {parts:?}");
    }
    assert!(!parts.iter().any(|p| p.contains("book")), "{parts:?}");
    // The shared `Body` cache read by `People::posed` (used by the pie-menu
    // portrait renderer) keeps full 8-bit skin texels; 5-6-5 packing happens
    // only on the lot draw path (`Packed565`).
    {
        let (posed, problems) = people.posed(world, 1);
        assert!(problems.is_empty(), "{problems:?}");
        let mortimer_body = posed.iter().find(|p| p.id == 21).unwrap().body;
        assert!(
            mortimer_body
                .parts
                .iter()
                .filter(|p| p.texture_name.is_some())
                .flat_map(|p| p.texture.rgba.as_chunks::<4>().0)
                .any(|px| (px[0] & 0x07) != 0 || (px[1] & 0x03) != 0 || (px[2] & 0x07) != 0),
            "cached skin textures should preserve their original 8-bit low bits"
        );
    }
    let mortimer = world.objects[&21].person.as_ref().unwrap();
    let carried: Vec<&str> = mortimer
        .accessories
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(carried, Vec::<&str>::new(), "the book is put away");
    let animator = &world.animators[&21];
    let layers = [
        (
            animator.foreground.as_ref().unwrap(),
            "a2o-idle-neutral-trans-stand-Mstand",
            0.500_416_9,
            599,
            1199.0,
        ),
        (
            &world.base_layers[&21],
            "a2o-standing-loop",
            0.479_236_2,
            957,
            1999.0,
        ),
    ];
    for (layer, clip, phase, time, duration) in layers {
        assert_eq!(layer.clip, clip);
        assert!(
            (layer.phase.to_f32() - phase).abs() < 1e-6,
            "{clip}: {:?}",
            layer.phase
        );
        assert_eq!(layer.event_time, time, "{clip}");
        assert_eq!(layer.duration.to_f32(), duration, "{clip}");
        assert_eq!(layer.speed.to_f32(), 1.0, "{clip}");
        assert_eq!(layer.weight.to_f32(), 1.0, "{clip}");
    }
    assert!(animator.carry.is_none());
    assert_eq!(animator.head.turn.to_f32(), 0.0);
    assert!((animator.head.heading.to_f32() - 0.5969).abs() < 5e-5);
    assert!((animator.head.target_heading.to_f32() - 5.896).abs() < 5e-4);
    assert_eq!(mortimer.data[42], 8);

    let camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 2,
        level: 1,
        origin: [279, -2004],
        walls: Walls::Down,
        focus: Default::default(),
    };
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut canvas);
    let mut lot_only = canvas.clone();
    let drawn = people.draw_on_lot(world, &camera, &mut canvas);
    assert!(drawn.problems.is_empty(), "{:?}", drawn.problems);
    for c in [&mut canvas, &mut lot_only] {
        sims_render::draw_held(world, &shape, &mut opened.assets, &camera, c);
    }
    let pixels = [
        ([446, 240], [189, 133, 106]),
        ([435, 255], [213, 153, 123]),
        ([435, 244], [8, 8, 8]),
        ([442, 360], [41, 44, 57]),
        ([446, 382], [16, 16, 16]),
    ];
    for ([x, y], original) in pixels {
        let at = |c: &sims_render::Canvas| c.rgb565()[y * 800 + x];
        let near = |c: [u8; 3]| c.iter().zip(original).all(|(&a, b)| a.abs_diff(b) <= 12);
        assert_eq!(canvas.id_at(x as i32, y as i32), Some(21), "({x}, {y})");
        assert!(near(at(&canvas)), "({x}, {y}): {:?}", at(&canvas));
        assert!(
            !near(at(&lot_only)),
            "({x}, {y}) is the lot's: {:?}",
            at(&lot_only)
        );
    }
    // His outline against the original screenshot: for each, the pixel
    // inside and its neighbour outside (top of the head twice, the shoes'
    // soles including the lowest toe pixel at (449, 386) that Direct3D 6's
    // integer pixel centres align, the left edge at the hair and trousers,
    // and the right edge at the face and trousers). A half-pixel shift back
    // left/up breaks the trousers and toe edges.
    let edges = [
        ([434, 233], [434, 232]),
        ([447, 237], [447, 236]),
        ([437, 384], [437, 385]),
        ([446, 385], [446, 386]),
        ([449, 386], [449, 387]),
        ([431, 268], [430, 268]),
        ([433, 350], [432, 350]),
        ([434, 360], [433, 360]),
        ([450, 247], [451, 247]),
        ([447, 350], [448, 350]),
        ([447, 352], [448, 352]),
    ];
    for ([x, y], [ox, oy]) in edges {
        assert_eq!(canvas.id_at(x, y), Some(21), "({x}, {y}) is his");
        assert_ne!(canvas.id_at(ox, oy), Some(21), "({ox}, {oy}) is not his");
    }
}

#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn bench_people_draw() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut sim_lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..250 {
        let _ = sim_lot.step();
    }
    let world = sim_lot.world();
    let mut people = People::open(&root, &house).expect("open People");
    assert!(people.update(world).is_empty());

    let mut opened = sims_render::open_house(&root, &house).expect("open House05 render");
    let shape = sims_render::Lot::from_world(world).unwrap();
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 2,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    camera.center_on([22 * 16, 26 * 16], [512, 384]);
    let mut base = sims_render::Canvas::new(1024, 768, [0, 0, 0]);
    sims_render::draw_lot(world, &shape, &mut opened.assets, &camera, &mut base);

    // Warm up clips, bodies, and CPU frequency
    let mut canvas = base.clone();
    let drawn = people.draw_on_lot(world, &camera, &mut canvas);
    assert!(
        drawn.people >= 3,
        "expected >=3 placed Sims, got {}",
        drawn.people
    );
    for _ in 0..20 {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        let _ = people.update(world);
        people.draw_on_lot(world, &camera, &mut canvas);
    }

    // Measure steady-state update + draw (e.g. 60-120 FPS between 24 Hz sim ticks)
    let iters = 200usize;
    let mut steady_dur = std::time::Duration::ZERO;
    for i in 0..iters {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        let t0 = std::time::Instant::now();
        people.set_clock((i as u32) * 16);
        let _ = people.update(world);
        people.draw_on_lot(world, &camera, &mut canvas);
        steady_dur += t0.elapsed();
    }
    let ms = steady_dur.as_secs_f64() * 1000.0 / iters as f64;
    println!(
        "BENCH_PEOPLE steady (update+draw, {} Sims, 1024x768 Near): {ms:.3} ms/frame ({iters} frames)",
        drawn.people
    );

    // Measure draw with changing animator state every frame (forces re-pose + re-skin + raster)
    let mut world2 = world.clone();
    let mut dyn_dur = std::time::Duration::ZERO;
    for i in 0..iters {
        canvas.color.copy_from_slice(&base.color);
        canvas.depth.copy_from_slice(&base.depth);
        for layer in world2.base_layers.values_mut() {
            let phase = (i as f32 * 0.01) % 1.0;
            layer.phase = sims_core::F32::from_f32(phase);
        }
        let t0 = std::time::Instant::now();
        people.set_clock((i as u32) * 16);
        let _ = people.update(&world2);
        people.draw_on_lot(&world2, &camera, &mut canvas);
        dyn_dur += t0.elapsed();
    }
    let ms = dyn_dur.as_secs_f64() * 1000.0 / iters as f64;
    println!(
        "BENCH_PEOPLE dynamic (update+pose+skin+draw, {} Sims, 1024x768 Near): {ms:.3} ms/frame ({iters} frames)",
        drawn.people
    );
}

#[test]
fn cached_pose_and_skinning_match_fresh_people_bit_for_bit() {
    let Some(root) = install() else {
        return;
    };
    let house = root.join("UserData/Houses/House05.iff");
    let mut sim_lot = Lot::load(&root, &house, &[3], Frames::default()).expect("load House05");
    for _ in 0..250 {
        let _ = sim_lot.step();
    }
    let mut world = sim_lot.world().clone();
    let mut cached_people = People::open(&root, &house).expect("open cached People");
    assert!(cached_people.update(&world).is_empty());

    let mut opened = sims_render::open_house(&root, &house).expect("open House05 render");
    let shape = sims_render::Lot::from_world(&world).unwrap();
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 2,
        origin: [0, 0],
        walls: Walls::Cutaway,
        focus: Default::default(),
    };
    camera.center_on([22 * 16, 26 * 16], [512, 384]);
    let mut base = sims_render::Canvas::new(1024, 768, [0, 0, 0]);
    sims_render::draw_lot(&world, &shape, &mut opened.assets, &camera, &mut base);

    // 1. Prime cache, then render a steady-state frame and compare against a fresh People.
    let mut c1 = base.clone();
    cached_people.draw_on_lot(&world, &camera, &mut c1);
    let mut c_steady = base.clone();
    assert!(cached_people.update(&world).is_empty());
    cached_people.draw_on_lot(&world, &camera, &mut c_steady);
    assert_eq!(c1.color, c_steady.color);
    assert_eq!(c1.depth, c_steady.depth);
    assert_eq!(c1.ids(), c_steady.ids());

    // 2. Mutate phase, head turn, and position; cached People must invalidate and match fresh People bit-for-bit.
    for layer in world.base_layers.values_mut() {
        layer.phase = sims_core::F32::from_f32((layer.phase.to_f32() + 0.37) % 1.0);
    }
    for anim in world.animators.values_mut() {
        anim.head.turn = sims_core::F32::from_f32(0.5);
        anim.position[0] = sims_core::F32::from_f32(anim.position[0].to_f32() + 2.0);
    }
    let mut c_cached_dyn = base.clone();
    assert!(cached_people.update(&world).is_empty());
    cached_people.draw_on_lot(&world, &camera, &mut c_cached_dyn);

    let mut fresh_people = People::open(&root, &house).expect("open fresh People");
    assert!(fresh_people.update(&world).is_empty());
    let mut c_fresh_dyn = base.clone();
    fresh_people.draw_on_lot(&world, &camera, &mut c_fresh_dyn);

    assert_eq!(c_cached_dyn.color, c_fresh_dyn.color);
    assert_eq!(c_cached_dyn.depth, c_fresh_dyn.depth);
    assert_eq!(c_cached_dyn.ids(), c_fresh_dyn.ids());
}

/// Verifies end-to-end that `sims-vm`'s `dress_person` (`world.person_outfits`)
/// drives `sims-people` for costume suits (`6..=60`, including head swaps and
/// variants), that a missing optional slot warns without hiding the person, and
/// that an accessory attached to a Sim with empty `person.appearance[0]` renders
/// in both the authoritative `person_outfits` path and the fallback path.
#[test]
fn costume_suits_and_empty_appearance_accessories_render_through_world_person_outfits() {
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
    // Pick the first placed adult human resident without hardcoding names or IDs.
    let sim_id = lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            let p = obj.person.as_ref()?;
            let age = p.data.get(58).copied().unwrap_or(0);
            let kind = p.data.get(65).copied().unwrap_or(0);
            (age >= 18 && (kind & 6) == 0 && lot.world().animators.contains_key(&id)).then_some(id)
        })
        .expect("placed adult resident");

    // Derive the selected resident's skeleton name from the house cast rather
    // than hardcoding a skeleton name.
    let cast = Cast::of_house(&root, &house).expect("cast");
    let sim_obj = &lot.world().objects[&sim_id];
    let sim_skeleton = cast
        .residents_in(
            lot.world(),
            [(sim_id, sim_obj.guid, sim_obj.person.as_deref().unwrap())],
        )
        .expect("resident skeleton")
        .into_iter()
        .next()
        .expect("resident entry")
        .skeleton;

    let mut people = People::open(&root, &house).expect("open People");
    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Default::default(),
    };
    // Render ONLY `sim_id` (removing other animators from a cloned world) so
    // every drawn pixel on `canvas` is owned strictly by `sim_id`.
    let render_sim = |people: &mut People, world: &World, cam: &mut LotCamera| {
        let mut isolated = world.clone();
        isolated.animators.retain(|&id, _| id == sim_id);
        let pos = isolated.objects[&sim_id].position;
        cam.center_on([pos[0], pos[1]], [256, 256]);
        let mut canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn = people.draw_on_lot(&isolated, cam, &mut canvas);
        assert_eq!(drawn.people, 1, "isolated render must draw target resident");
        let (posed, problems) = people.posed(&isolated, 2);
        assert!(problems.is_empty(), "{problems:?}");
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("target resident posed")
            .body;
        let appearances: Vec<String> = body.parts.iter().map(|p| p.appearance.clone()).collect();
        let head_meshes: Vec<String> = body
            .parts
            .iter()
            .filter(|p| {
                body.skeleton.bones[p.bone]
                    .name
                    .eq_ignore_ascii_case("HEAD")
            })
            .map(|p| p.mesh.name.clone())
            .collect();
        (canvas, appearances, head_meshes)
    };

    let apply_suit = |lot: &mut Lot, suit: i16, variant: i16| {
        let saved = lot.save().expect("save lot");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world precedes tail");
        let mut world = saved.world().clone();
        let person = world
            .objects
            .get_mut(&sim_id)
            .and_then(|o| o.person.as_mut())
            .expect("resident");
        person.data[8] = suit;
        person.data[21] = variant;
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        lot.restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
        lot.step().expect("step with frame dress");
    };

    // Baseline everyday suit (0).
    apply_suit(&mut lot, 0, 0);
    assert!(people.update(lot.world()).is_empty());
    let base_body = lot
        .world()
        .person_outfits
        .get(&sim_id)
        .and_then(|po| po.body.as_ref())
        .expect("everyday suit binds body slot")
        .suit
        .clone();
    let (base_canvas, base_apps, base_heads) = render_sim(&mut people, lot.world(), &mut camera);
    assert!(
        base_apps.iter().any(|a| a == &base_body),
        "everyday suit must render bound body {base_body:?}, got {base_apps:?}"
    );
    assert!(!base_heads.is_empty());
    let base_pie = people
        .pie_head(sim_id, [128, 128], sims_people::pie_head::Look::neutral())
        .expect("everyday pie head");
    let base_pie_vp = people
        .pie_head_in_viewport(
            sim_id,
            [256, 256],
            [128, 128],
            Zoom::Near,
            sims_people::pie_head::Look::neutral(),
        )
        .expect("everyday pie head in viewport");

    // Costume suits (6, 41, 42, 55 variants 0 and 3) must dress into distinct
    // bound body appearances and target-owned pixels, and head-swapping suits
    // must update both lot head geometry and pie-menu 3D head entry points.
    let mut costume_bodies = Vec::new();
    for (suit, variant, expect_head_swap) in [
        (6, 0, true),
        (41, 0, false),
        (42, 0, false),
        (55, 0, true),
        (55, 3, true),
    ] {
        apply_suit(&mut lot, suit, variant);
        let po = lot
            .world()
            .person_outfits
            .get(&sim_id)
            .expect("dressed person_outfits entry");
        assert_eq!(po.last_dressed[0], i32::from(suit));
        assert_eq!(po.last_dressed[1], i32::from(variant));
        let bound_body = po
            .body
            .as_ref()
            .unwrap_or_else(|| panic!("suit {suit} v{variant} must bind body slot"))
            .suit
            .clone();
        let problems = people.update(lot.world());
        let (canvas, apps, heads) = render_sim(&mut people, lot.world(), &mut camera);
        assert!(
            apps.iter().any(|a| a == &bound_body),
            "suit {suit} v{variant} must render bound body {bound_body:?}, got {apps:?} (problems: {problems:?})"
        );
        assert_ne!(
            bound_body, base_body,
            "suit {suit} v{variant} must not fall back to everyday body {base_body:?}"
        );
        assert!(
            changed(&base_canvas, &canvas, None) > 0,
            "suit {suit} v{variant} must render visibly distinct target-owned pixels"
        );
        if expect_head_swap {
            assert_ne!(
                heads, base_heads,
                "suit {suit} v{variant} must swap the rendered head mesh"
            );
            let pie = people
                .pie_head(sim_id, [128, 128], sims_people::pie_head::Look::neutral())
                .expect("costume pie head");
            assert_ne!(
                pie.rgba, base_pie.rgba,
                "suit {suit} v{variant} must update People::pie_head pixels"
            );
            let pie_vp = people
                .pie_head_in_viewport(
                    sim_id,
                    [256, 256],
                    [128, 128],
                    Zoom::Near,
                    sims_people::pie_head::Look::neutral(),
                )
                .expect("costume pie head in viewport");
            assert_ne!(
                pie_vp.canvas.rgba, base_pie_vp.canvas.rgba,
                "suit {suit} v{variant} must update People::pie_head_in_viewport pixels"
            );
        }
        costume_bodies.push((suit, variant, bound_body));
    }
    // Variants 0 and 3 of suit 55 resolve distinct body meshes.
    assert_ne!(
        costume_bodies[3].2, costume_bodies[4].2,
        "suit 55 variants 0 and 3 should resolve distinct body appearances"
    );

    // Restore everyday suit 0 (whose body mesh contains `BODY`) for the
    // resilience and empty-appearance accessory checks below.
    apply_suit(&mut lot, 0, 0);
    let assets = Assets::scan(&root).expect("scan assets");

    // Resilience: an unresolvable optional accessory in `person_outfits` emits
    // a warning without hiding the rest of the Sim.
    {
        let mut world = lot.world().clone();
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .accessories
            .push(sims_sim::BoundSlot {
                suit: "nonexistent_optional_slot_xyz".into(),
                texture: String::new(),
                has_head: Some(false),
                order: 999,
                catalog: None,
            });
        let warnings = people.update(&world);
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("nonexistent_optional_slot_xyz")),
            "expected warning for missing optional slot, got {warnings:?}"
        );
        let (posed, _) = people.posed(&world, 2);
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("Sim still renders despite missing optional slot")
            .body;
        assert!(!body.parts.is_empty());

        // Missing matched override texture warns and follows `0x5d1486`
        // ("Flesh" if present, else untextured — never mesh default) without
        // hiding the Sim.
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .accessories
            .pop();
        let body_suit = world.person_outfits[&sim_id]
            .body
            .as_ref()
            .unwrap()
            .suit
            .clone();
        world
            .person_outfits
            .get_mut(&sim_id)
            .unwrap()
            .body
            .as_mut()
            .unwrap()
            .texture = "BODY=nonexistent_override_tex_xyz".into();
        let tex_warnings = people.update(&world);
        assert!(
            tex_warnings
                .iter()
                .any(|w| w.contains("nonexistent_override_tex_xyz")),
            "expected warning for missing override texture, got {tex_warnings:?}"
        );
        let (posed, _) = people.posed(&world, 2);
        let body = posed
            .iter()
            .find(|p| p.id == sim_id)
            .expect("Sim still renders despite missing override texture")
            .body;
        let body_part = body
            .parts
            .iter()
            .find(|p| p.appearance == body_suit)
            .expect("body part still attached despite missing override texture");
        let expected_flesh = sims_people::appearance::builtin_material_rgba("Flesh").unwrap();
        assert_eq!(
            body_part.texture_name.as_deref(),
            Some("Flesh"),
            "missing matched override must fall back to built-in 0x5d1486/0x5d41db Flesh material"
        );
        assert_eq!(
            body_part.texture.rgba, expected_flesh,
            "missing matched override must use built-in Flesh diffuse color, not mesh default"
        );
    }

    // Bug #2 & P1 regression: dynamically discover two real renderable
    // accessory appearances from the install catalog (no hardcoded asset names)
    // and test authoritative, accessory-only live, and fallback paths on a Sim
    // whose `person.appearance[0]` is empty.
    let skel =
        sims_people::appearance::load_skeleton(&assets, &sim_skeleton).expect("resident skel");
    let mut acc_names = sims_people::appearance::appearance_names(&assets).filter_map(|name| {
        if !name.starts_with("suit-") {
            return None;
        }
        let app = sims_people::appearance::load_appearance(&assets, name).ok()?;
        if app.bindings.is_empty() {
            return None;
        }
        let outfit = sims_people::Outfit {
            parts: vec![(name.to_owned(), String::new())],
        };
        Body::load(&assets, &skel.name, &outfit)
            .ok()
            .map(|_| name.to_owned())
    });
    let acc_name = acc_names
        .next()
        .expect("install has at least one renderable suit-* accessory");
    let acc_name_2 = acc_names
        .next()
        .expect("install has at least two renderable suit-* accessories");

    let mut world = lot.world().clone();
    {
        let person = world
            .objects
            .get_mut(&sim_id)
            .and_then(|o| o.person.as_mut())
            .unwrap();
        person.appearance = Default::default();
        person.accessories.clear();
    }
    // 1. Authoritative `person_outfits` path with empty `person.appearance[0]`.
    world
        .person_outfits
        .get_mut(&sim_id)
        .unwrap()
        .accessories
        .clear();
    assert!(people.update(&world).is_empty());
    let (auth_without, _, _) = render_sim(&mut people, &world, &mut camera);
    world
        .person_outfits
        .get_mut(&sim_id)
        .unwrap()
        .accessories
        .push(sims_sim::BoundSlot {
            suit: acc_name.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: 999,
            catalog: None,
        });
    assert!(people.update(&world).is_empty());
    let (auth_with, auth_apps, _) = render_sim(&mut people, &world, &mut camera);
    assert!(
        auth_apps.iter().any(|a| a.eq_ignore_ascii_case(&acc_name)),
        "authoritative path must include accessory {acc_name:?}: {auth_apps:?}"
    );
    assert!(
        changed(&auth_without, &auth_with, None) > 0,
        "authoritative path accessory {acc_name:?} must change rendered pixels"
    );

    // 2. Accessory-only live `person_outfits` (no base slots, saved
    //    `person.accessories` unchanged) renders the live accessory and
    //    invalidates cleanly when the live accessory changes.
    {
        let mut acc_only = sims_sim::PersonOutfit::new();
        let o1 = acc_only.next_order();
        acc_only.accessories.push(sims_sim::BoundSlot {
            suit: acc_name.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: o1,
            catalog: None,
        });
        world.person_outfits.insert(sim_id, acc_only);
        assert!(people.update(&world).is_empty());
        let (_, acc_only_apps_1, _) = render_sim(&mut people, &world, &mut camera);
        assert_eq!(acc_only_apps_1, std::slice::from_ref(&acc_name));

        let po = world.person_outfits.get_mut(&sim_id).unwrap();
        let o2 = po.next_order();
        po.accessories = vec![sims_sim::BoundSlot {
            suit: acc_name_2.clone(),
            texture: String::new(),
            has_head: Some(false),
            order: o2,
            catalog: None,
        }];
        assert!(people.update(&world).is_empty());
        let (_, acc_only_apps_2, _) = render_sim(&mut people, &world, &mut camera);
        assert_eq!(acc_only_apps_2, std::slice::from_ref(&acc_name_2));
    }

    // 3. Fallback path (`world.person_outfits` absent) with empty `person.appearance[0]`.
    world.person_outfits.remove(&sim_id);
    assert!(people.update(&world).is_empty());
    let (fb_without, _, _) = render_sim(&mut people, &world, &mut camera);
    world
        .objects
        .get_mut(&sim_id)
        .and_then(|o| o.person.as_mut())
        .unwrap()
        .accessories
        .push(sims_formats::saved_objects::Accessory {
            name: acc_name.clone(),
            binding: String::new(),
        });
    assert!(people.update(&world).is_empty());
    let (fb_with, fb_apps, _) = render_sim(&mut people, &world, &mut camera);
    assert!(
        fb_apps.iter().any(|a| a.eq_ignore_ascii_case(&acc_name)),
        "fallback path with empty appearance[0] must include accessory {acc_name:?}: {fb_apps:?}"
    );
    assert!(
        changed(&fb_without, &fb_with, None) > 0,
        "fallback path accessory {acc_name:?} must change rendered pixels"
    );
}

#[test]
fn negative_lot_edge_animator_offset_hides_body_draw() {
    use sims_core::F32;

    let Some(root) = install() else { return };
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    while lot.ticks() < 120 {
        lot.step().unwrap();
    }
    let sim_id = lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            let p = obj.person.as_ref()?;
            let age = p.data.get(58).copied().unwrap_or(0);
            let kind = p.data.get(65).copied().unwrap_or(0);
            (age >= 18
                && (kind & 6) == 0
                && obj.position[0] >= 0
                && lot.world().animators.contains_key(&id))
            .then_some(id)
        })
        .expect("placed adult resident");

    let mut people = People::open(&root, &house).expect("open People");
    let mut world = lot.world().clone();
    world.animators.retain(|&id, _| id == sim_id);
    // Flatten terrain so tile (1, 1) sits at zero elevation in view.
    if let Some(alt) = world.arrays.get_mut(&0) {
        alt.data.fill(0);
    }
    // Place the owning object on in-bounds tile (1, 1) at fine (24, 24),
    // with the camera framed over the lot edge.
    let obj = world.objects.get_mut(&sim_id).unwrap();
    obj.position = [24, 24, 1];
    if let Some(hidden_word) = obj.data.get_mut(34) {
        *hidden_word = 0;
    }
    let anim = world.animators.get_mut(&sim_id).unwrap();
    anim.position = [24.0, 24.0, 0.0].map(F32::from_f32);
    anim.offset = [F32::ZERO; 3];
    assert!(people.update(&world).is_empty());

    let mut camera = LotCamera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Down,
        focus: Default::default(),
    };
    camera.center_on([24, 24], [128, 200]);
    let blank = sims_render::Canvas::new(256, 256, [0, 0, 0]);

    // In bounds: body draws pixels.
    let mut visible_canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let drawn_visible = people.draw_on_lot(&world, &camera, &mut visible_canvas);
    assert_eq!(drawn_visible.people, 1);
    let visible_px = changed(&blank, &visible_canvas, None);
    assert!(
        visible_px > 0,
        "sim {sim_id} expected visible pixels at (24, 24), got 0 (drawn={drawn_visible:?})"
    );

    // Offset moves adjusted X or Y below 0 while the owning object stays on
    // tile (1, 1): native `0x590b9f` / `0x590bb6` / `0x590dc0` skips the body.
    for offset in [[-32.0, 0.0, 0.0], [0.0, -32.0, 0.0]] {
        world.animators.get_mut(&sim_id).unwrap().offset = offset.map(F32::from_f32);
        let mut hidden_canvas = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn_hidden = people.draw_on_lot(&world, &camera, &mut hidden_canvas);
        assert_eq!(drawn_hidden.people, 0, "offset {offset:?}");
        assert_eq!(
            changed(&blank, &hidden_canvas, None),
            0,
            "offset {offset:?} must skip body pixels"
        );
    }

    // Native `0x590dc7 -> 0x5912e1` skips lighting fade updates while the body
    // is culled. Settle the person at dark room light (0.5 at night) while
    // visible, then change lighting target to 1.0 (pointed) while culled across
    // more than LEVEL_FADE (250 ms), and verify the fade begins fresh upon
    // re-entry instead of completing while culled.
    if let Some(hour) = world.globals.get_mut(4) {
        *hour = 22; // night -> brightest = 0.8 (or dark room -> 0.5)
    }
    world.animators.get_mut(&sim_id).unwrap().offset = [F32::ZERO; 3];
    people.set_pointed(None);
    people.set_clock(0);
    let mut c = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let _ = people.draw_on_lot(&world, &camera, &mut c);
    assert!(!people.level_fading());

    // Cull the body across the negative edge, then switch lighting target to
    // full light (1.0) and advance well past the 250 ms fade duration.
    world.animators.get_mut(&sim_id).unwrap().offset = [-32.0, 0.0, 0.0].map(F32::from_f32);
    people.set_pointed(Some(sim_id));
    for clock in [1000, 1100, 2000] {
        people.set_clock(clock);
        let mut c = sims_render::Canvas::new(256, 256, [0, 0, 0]);
        let drawn = people.draw_on_lot(&world, &camera, &mut c);
        assert_eq!(drawn.people, 0);
        assert!(
            !people.level_fading(),
            "culled body must not fade at {clock}"
        );
    }

    // Re-enter at clock 2000: fade must start fresh now (still fading at 2000
    // and 2100, settled by 2250).
    world.animators.get_mut(&sim_id).unwrap().offset = [F32::ZERO; 3];
    people.set_clock(2000);
    let mut reentry = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let drawn = people.draw_on_lot(&world, &camera, &mut reentry);
    assert_eq!(drawn.people, 1);
    assert!(
        people.level_fading(),
        "fade must begin on re-entry rather than completing while culled"
    );
    people.set_clock(2250);
    let mut settled = sims_render::Canvas::new(256, 256, [0, 0, 0]);
    let _ = people.draw_on_lot(&world, &camera, &mut settled);
    assert!(!people.level_fading());
}
