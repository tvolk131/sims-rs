//! The lot canvas, projection, culling and low-detail texels.

use super::*;

/// A person's pixel goes into the lot renderer's canvas by its sprite
/// rule: a tie or nearer wins and writes its depth, farther loses, a
/// faint texel is left out, and the shade darkens the colour.
#[test]
fn the_lot_canvas_takes_a_persons_pixels_by_the_sprite_rule() {
    use sims_render::Canvas as LotCanvas;
    let mut canvas = LotCanvas::new(2, 1, [0, 0, 0]);
    canvas.plot(0, 0, 100, [9, 9, 9]);
    let target: &mut dyn Target = &mut canvas;
    assert_eq!(target.size(), (2, 1));
    target.set_id(Some(5));
    assert!(!target.passes(0, 0, 101.0));
    // Cut toward zero: 100.9 is 100, a tie.
    assert!(target.passes(0, 0, 100.9));
    target.write(0, 0, 100.9, [200, 100, 50, 255], 0.5);
    target.write(
        1,
        0,
        -3.5,
        [200, 100, 50, sims_render::canvas::FAINT - 1],
        1.0,
    );
    assert_eq!(canvas.color_rgb(), vec![[100, 50, 25], [0, 0, 0]]);
    assert_eq!(canvas.depth, vec![100, sims_render::EMPTY_DEPTH]);
    // The pixel taken names the person; the one left out names nobody.
    assert_eq!([canvas.id_at(0, 0), canvas.id_at(1, 0)], [Some(5), None]);
}

/// `Packed565` truncates textured lot draws to 5-6-5 (`0x49f0ae`) and
/// expands them back to 8-bit unorm by MSB bit-replication before
/// modulation without modifying cached `Body` textures, while direct
/// writes (untextured meshes such as the plumb bob's `white` material at
/// `0x5d452b`) keep full 8-bit channels, and the lot canvas rounds
/// modulation so a 1-ULP barycentric shortfall below 1.0 never loses a
/// 5-6-5 step.
#[test]
fn the_lot_canvas_packs_textured_parts_to_565_and_rounds_modulation() {
    use sims_render::Canvas as LotCanvas;

    let mut canvas = LotCanvas::new(5, 1, [0, 0, 0]);
    // Textured grey write quantizes to 5-6-5 and expands via MSB bit-replication:
    // 207 -> r5=25 -> 206, 199 -> g6=49 -> 199, 55 -> b5=6 -> 49.
    {
        let mut packed = Packed565(&mut canvas);
        packed.write(0, 0, 0.0, [207, 199, 55, 255], 1.0);
        // Textured coloured (lamp-lit) write expands per channel and rounds:
        // [206*1.0, 199*0.5, 49*0.5] -> [206, 100, 25].
        packed.write_coloured(1, 0, 0.0, [207, 199, 55, 255], [1.0, 0.5, 0.5]);
        // Maximum 5-6-5 white [248, 252, 248] expands to full [255, 255, 255].
        packed.write(2, 0, 0.0, [248, 252, 248, 255], 1.0);
    }
    // 1 ULP below 1.0 (as barycentric weights w0 + w1 + w2 can give)
    // must round back to [40, 136, 40], not truncate to [39, 135, 39].
    let target: &mut dyn Target = &mut canvas;
    target.write(3, 0, 0.0, [40, 136, 40, 255], 0.999_999_94);
    // Untextured plumb bob modulated at full 255 without 5-6-5 packing.
    target.write_coloured(4, 0, 0.0, [255, 255, 255, 255], [0.5, 1.0, 0.25]);
    assert_eq!(
        canvas.color_rgb(),
        vec![
            [206, 199, 49],
            [206, 100, 25],
            [255, 255, 255],
            [40, 136, 40],
            [128, 255, 64],
        ]
    );
}

/// `View::eye` (`0x49b0de`) places the orthographic camera at the exact
/// depth and screen offset computed by `0x49b0de`: every world point
/// projects onto the same screen coordinates as `View::screen`, the
/// distance along the view axis matches `eye_dist = far - 12.5` at every
/// rotation and zoom (including odd viewports and negative horizontal
/// scroll), and shortening the viewport by the 100-pixel live strip shifts
/// the eye by `50 * scale_px` along the camera's up axis.
#[test]
fn the_house_camera_eye_projects_world_points_onto_the_lot_view() {
    let span = sims_render::camera::ARRAY_SIZE as f32 * UNITS_PER_TILE;
    let h = (255.0 / (2.0 * 6.0f32.sqrt())) * UNITS_PER_TILE + 68.0;
    let far = 3.0f32.sqrt() * (2.0f32.sqrt() * span) * 0.5 + h * 0.5;
    let expected_eye_dist = far - 12.5;
    let s2 = 0.5f32.sqrt();
    let s6 = (3.0f32 / 8.0).sqrt();
    let s3 = 0.75f32.sqrt();
    let h2 = 0.5 * s2;
    for zoom in Zoom::ALL {
        let scale_px = 2.0f32.sqrt() * UNITS_PER_TILE / zoom.tile_width() as f32;
        for rotation in 0..4 {
            let (corner, eye_dir, right, up) = match rotation {
                1 => (
                    Vec3::new(-span, 0.0, 0.0),
                    Vec3::new(s6, 0.5, -s6),
                    Vec3::new(s2, 0.0, s2),
                    Vec3::new(-h2, s3, h2),
                ),
                2 => (
                    Vec3::new(-span, 0.0, -span),
                    Vec3::new(s6, 0.5, s6),
                    Vec3::new(-s2, 0.0, s2),
                    Vec3::new(-h2, s3, -h2),
                ),
                3 => (
                    Vec3::new(0.0, 0.0, -span),
                    Vec3::new(-s6, 0.5, s6),
                    Vec3::new(-s2, 0.0, -s2),
                    Vec3::new(h2, s3, -h2),
                ),
                _ => (
                    Vec3::ZERO,
                    Vec3::new(-s6, 0.5, -s6),
                    Vec3::new(s2, 0.0, -s2),
                    Vec3::new(h2, s3, h2),
                ),
            };
            for &(origin, size) in &[
                ([279, -2004], (800, 600)),
                ([335, -560], (1024, 768)),
                ([-250, -560], (801, 599)),
            ] {
                let c = Camera {
                    zoom,
                    rotation,
                    level: 1,
                    origin,
                    walls: Walls::Down,
                    focus: Default::default(),
                };
                let view = View::new(&c);
                let eye = view.eye(size);
                // Depth along the view axis must equal `eye_dist` from `0x49b0de`.
                let depth_from_corner = (eye - corner).dot(eye_dir);
                assert!(
                    (depth_from_corner - expected_eye_dist).abs() < 1e-3,
                    "{zoom:?} rot={rotation}: depth {depth_from_corner} != {expected_eye_dist}"
                );
                for p in [
                    Vec3::new(-88.5, 8.674, -79.5),
                    Vec3::new(-79.5, 3.674, -72.0),
                    Vec3::new(-12.0, 0.0, -150.0),
                ] {
                    let (fine, elev) = view.place(p);
                    let want = view.screen(fine, elev, 1);
                    let rel = p - eye;
                    let sx = rel.dot(right) / scale_px + (size.0 / 2) as f32;
                    let sy = -rel.dot(up) / scale_px + (size.1 / 2) as f32;
                    assert!(
                        (sx - want[0]).abs() < 1e-3 && (sy - want[1]).abs() < 1e-3,
                        "{zoom:?} rot={rotation} {p:?}: got ({sx}, {sy}) != {want:?}"
                    );
                }
            }
        }
    }
    // Pin the absolute `near-r2-0805` eye position against `0x49b0de`.
    let r2 = View::new(&Camera {
        zoom: Zoom::Near,
        rotation: 2,
        level: 1,
        origin: [279, -2004],
        walls: Walls::Down,
        focus: Default::default(),
    })
    .eye((800, 600));
    assert!(
        (r2.x - 37.166).abs() < 1e-3
            && (r2.y - 101.228).abs() < 1e-3
            && (r2.z - 42.791).abs() < 1e-3,
        "near-r2-0805 eye: {r2:?}"
    );
    // Shortening an 800×600 viewport by the 100-pixel live strip moves the
    // eye by 50 * scale_px along `up` (≈ 6.629 model units at far zoom).
    let far_view = View::new(&Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [367, -130],
        walls: Walls::Cutaway,
        focus: Default::default(),
    });
    let full_eye = far_view.eye((800, 600));
    let strip_eye = far_view.eye((800, 500));
    let shift = (strip_eye - full_eye).length();
    let expected_shift = 50.0 * 2.0f32.sqrt() * UNITS_PER_TILE / Zoom::Far.tile_width() as f32;
    assert!(
        (shift - expected_shift).abs() < 1e-4,
        "far strip eye shift: {shift} != {expected_shift}"
    );
}

/// `project_lot_vertex` (used by `People::draw`) adds `(+0.5, +0.5)` to
/// `View::screen` so `raster`'s half-integer pixel-centre sampler matches
/// Direct3D 6's integer pixel centres (0x49b0de, 0x5cf263, 0x5d3b44).
#[test]
fn direct3d_integer_pixel_centers_shift_projected_triangles_half_a_pixel() {
    use crate::appearance::Part;
    use crate::raster::draw_part;
    use crate::skin::Skinned;
    use crate::texture::Texture;
    use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
    use sims_render::Canvas as LotCanvas;

    let c = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: Default::default(),
    };
    let view = View::new(&c);
    // A world point whose `View::screen` lands on integer (sx, sy).
    let world_p = Vec3::new(0.0, 0.0, 0.0);
    let (fine, elev) = view.place_on(world_p, 1);
    let [sx, sy] = view.screen(fine, elev, 1);
    let projected = project_lot_vertex(&view, world_p, 1, &|_, _, _| 0.0);
    assert_eq!(projected.x, sx + 0.5);
    assert_eq!(projected.y, sy + 0.5);

    // Place a tiny world-space quad whose `View::screen` spans
    // [cx - 0.2, cx + 0.2] x [cy - 0.2, cy + 0.2] around an integer
    // pixel (cx, cy). Only `project_lot_vertex` hits pixel (cx, cy).
    let (cx, cy) = (sx.round() as i32, sy.round() as i32);
    let c = Camera {
        origin: [3 - cx, 3 - cy],
        ..c
    };
    let view = View::new(&c);
    let [sx, sy] = view.screen(fine, elev, 1);
    assert!((sx - 3.0).abs() < 1e-4 && (sy - 3.0).abs() < 1e-4);

    let vertex = |p: Vec3| Vertex {
        position: [p.x, p.y, p.z],
        normal: [0.0, 0.0, 1.0],
        uv: [0.5, 0.5],
        bone: 0,
    };
    // Along world (x - z), screen x moves; along world y, screen y moves.
    let dx = Vec3::new(0.005, 0.0, -0.005);
    let dy = Vec3::new(0.0, 0.008, 0.0);
    let corners = [
        world_p - dx - dy,
        world_p + dx - dy,
        world_p + dx + dy,
        world_p - dx + dy,
    ];
    let part = Part {
        appearance: "quad".into(),
        bone: 0,
        bones: vec![0],
        mesh: Mesh {
            name: "quad".into(),
            texture: String::new(),
            bones: vec!["ROOT".into()],
            bindings: vec![MeshBinding {
                bone: 0,
                first_vertex: 0,
                vertex_count: 4,
                first_blend: 0,
                blend_count: 0,
            }],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            vertices: corners.into_iter().map(vertex).collect(),
            blends: Vec::new(),
        },
        texture_name: None,
        texture: Texture::solid([248, 252, 248, 255]),
        censor: 0,
    };
    let skinned = Skinned {
        positions: corners.to_vec(),
        normals: vec![Vec3::new(0.0, 0.0, 1.0); 4],
    };
    let mut unshifted = LotCanvas::new(6, 6, [0, 0, 0]);
    draw_part(
        &mut unshifted,
        &part,
        &skinned,
        Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0),
        |p| {
            let (f, e) = view.place_on(p, 1);
            let [x, y] = view.screen(f, e, 1);
            Vec3::new(x, y, 0.0)
        },
    );
    let mut d3d6 = LotCanvas::new(6, 6, [0, 0, 0]);
    draw_part(
        &mut d3d6,
        &part,
        &skinned,
        Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0),
        |p| project_lot_vertex(&view, p, 1, &|_, _, _| 0.0),
    );
    assert_eq!(unshifted.pixel_rgb(3, 3), [0, 0, 0]);
    assert_eq!(d3d6.pixel_rgb(3, 3), [248, 252, 248]);
}

/// `draw_lot_part` culls counter-clockwise screen-space back faces so a
/// nearer back-facing triangle (such as hair or limb interior geometry)
/// never overwrites a front-facing triangle, matching Direct3D 6's
/// default `D3DCULL_CCW`.
#[test]
fn draw_lot_part_culls_counter_clockwise_back_faces() {
    use crate::appearance::Part;
    use crate::skin::Skinned;
    use crate::texture::Texture;
    use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
    use sims_render::Canvas as LotCanvas;

    let make_part = |triangles: Vec<[u32; 3]>, color: [u8; 4]| Part {
        appearance: "tri".into(),
        bone: 0,
        bones: vec![0],
        mesh: Mesh {
            name: "tri".into(),
            texture: String::new(),
            bones: vec!["ROOT".into()],
            bindings: vec![MeshBinding {
                bone: 0,
                first_vertex: 0,
                vertex_count: 3,
                first_blend: 0,
                blend_count: 0,
            }],
            triangles,
            vertices: vec![
                Vertex {
                    position: [0.0; 3],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.5, 0.5],
                    bone: 0,
                };
                3
            ],
            blends: Vec::new(),
        },
        texture_name: None,
        texture: Texture::solid(color),
        censor: 0,
    };
    let lighting = Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 1.0);
    let front = make_part(vec![[0, 1, 2]], [200, 100, 50, 255]);
    let back = make_part(vec![[0, 2, 1]], [50, 200, 100, 255]);
    let skinned = |z: f32| Skinned {
        positions: vec![
            Vec3::new(1.0, 1.0, z),
            Vec3::new(7.0, 1.0, z),
            Vec3::new(4.0, 7.0, z),
        ],
        normals: vec![Vec3::new(0.0, 0.0, 1.0); 3],
    };
    let mut canvas = LotCanvas::new(8, 8, [0, 0, 0]);
    draw_lot_part(&mut canvas, &front, &skinned(100.0), lighting, &[], |p| p);
    draw_lot_part(&mut canvas, &back, &skinned(50.0), lighting, &[], |p| p);
    assert_eq!(canvas.pixel_rgb(4, 3), [200, 100, 50]);
}

/// Character Detail: a model at Low draws each texel as it is, however
/// dim its light (`0x5d3588`, `D3DTOP_SELECTARG1`); Medium and High
/// light it alike (`0x5d35db`).
#[test]
fn a_model_at_low_detail_draws_its_texels_unlit() {
    use crate::appearance::Part;
    use crate::skin::Skinned;
    use crate::texture::Texture;
    use sims_formats::avatar::{Mesh, MeshBinding, Vertex};
    use sims_render::Canvas as LotCanvas;

    let part = Part {
        appearance: "tri".into(),
        bone: 0,
        bones: vec![0],
        mesh: Mesh {
            name: "tri".into(),
            texture: String::new(),
            bones: vec!["ROOT".into()],
            bindings: vec![MeshBinding {
                bone: 0,
                first_vertex: 0,
                vertex_count: 3,
                first_blend: 0,
                blend_count: 0,
            }],
            triangles: vec![[0, 1, 2]],
            vertices: vec![
                Vertex {
                    position: [0.0; 3],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.5, 0.5],
                    bone: 0,
                };
                3
            ],
            blends: Vec::new(),
        },
        texture_name: None,
        texture: Texture::solid([200, 100, 50, 255]),
        censor: 0,
    };
    let skinned = Skinned {
        positions: vec![
            Vec3::new(1.0, 1.0, 100.0),
            Vec3::new(7.0, 1.0, 100.0),
            Vec3::new(4.0, 7.0, 100.0),
        ],
        normals: vec![Vec3::new(0.0, 0.0, 1.0); 3],
    };
    // A dim room: the lit texel is darker than the texture.
    let lighting = Lighting::standard(Vec3::new(0.0, 0.0, 1.0), 0.4);
    let drawn = |meshes: Meshes| {
        let mut canvas = LotCanvas::new(8, 8, [0, 0, 0]);
        let (mut shades, mut screen) = (Vec::new(), Vec::new());
        draw_person_part(
            &mut canvas,
            &part,
            &part.texture,
            &skinned,
            lighting,
            &[],
            meshes,
            |p| p,
            &mut shades,
            &mut screen,
        );
        canvas.pixel_rgb(4, 3)
    };
    let low = drawn(Meshes::new(MeshDetail::Low));
    let medium = drawn(Meshes::new(MeshDetail::Medium));
    let high = drawn(Meshes::new(MeshDetail::High));
    assert_eq!(low, [200, 100, 50]);
    assert_ne!(high, low);
    assert_eq!(medium, high);
    // A tinted model is never at Low, and at Medium does not blend.
    let mut tinted = Meshes::new(MeshDetail::Low);
    tinted.draw(Tint::of_flags(true, false, false), MeshDetail::Low);
    assert_eq!(tinted.detail, MeshDetail::Medium);
    assert!(!tinted.blends());
    assert_ne!(drawn(tinted), low);
}
