//! The material tints a person's words give their model and their bob
//! (`0x5a1a8f(a, b, c)`).
//!
//! **Which tint.** A person's draw (`0x590c20` to `0x590c61`, called at
//! `0x590f14` when the three flags change) passes:
//!
//! - `a`: bit 0 of person word 84 (`+0x634`) or of word 68 (`+0x614`);
//! - `b`: bit 0 of person word 74 (`+0x620`);
//! - `c`: bit 1 of person word 74.
//!
//! The bob over a person (`0x5862b2` to `0x58634d`) passes the holder's
//! word 68 bit 0 alone as `a`; as `b`, word 74 bit 0 or the holder hidden
//! (object data word 34, `+0x8e`), but never for the standard bob (graphic
//! `+0xfc` = 1, [`crate::bob::Mode::Arrow`]); and word 74 bit 1 as `c`.
//!
//! **The material.** With none of the three set, each mesh goes back to
//! the graphic's mesh mode (`[0x6d6390]` = 2) and the white material:
//! diffuse and ambient (1, 1, 1, 1), specular and emissive 0
//! (`0x5a1abb` to `0x5a1bdb`). Otherwise `a` comes first, then `c`, then
//! `b` (`0x5a1cd6` to `0x5a1d41`), and every mesh's diffuse, ambient,
//! specular and emissive colours are all the one colour, with alpha
//! `[0x67219c]` = 128/255:
//!
//! | flag | red | green | blue |
//! | --- | --- | --- | --- |
//! | `a` | 17/255 `[0x6721a4]` | 1 | 241/255 `[0x6721a0]` |
//! | `c` | 17/255 | 1 | 128/255 `[0x67219c]` |
//! | `b` | 248/255 `[0x672198]` | 248/255 | 1 |
//!
//! **The blend.** A mesh in mode 2 (every mesh, unless something set
//! another) with `a` or `b` set gets flag `+0xc4` bit 1 (`0x5a1c6b` to
//! `0x5a1c90`); `c` alone clears it. The test reads `a` and `b`
//! themselves, so `b` with `c` blends in `c`'s colour. The mesh draw then turns on alpha
//! blending with source factor `SRCCOLOR` and destination factor
//! `INVSRCCOLOR` (`0x5d3659` to `0x5d3682`: render states 27, 19 = 3,
//! 20 = 4): each channel is `s·s + d·(1 - s)`, so the alpha plays no
//! part. Without it, blending is off. Modes 1 and 2 modulate the texture
//! by the lit vertex colour (`0x5d35db` to `0x5d3608`).
//!
//! **The light.** Direct3D lights a vertex as the emissive colour plus
//! the ambient material times the ambient light plus the diffuse material
//! times the light times the cosine, each channel held to 1. With the
//! person's light ([`Lighting::standard`]: ambient `round(255·level)/255`,
//! the light `level`), a tinted vertex is the tint times
//! `1 + ambient + diffuse·cos`, held to 1: the green channel of `a` and
//! `c` is always full, and red stays dark.
//!
//! **Drawn.** The person's draw on the lot lights each vertex of a tinted
//! person with [`Tint::lit`] (the person's light and lamps, unheld) and
//! the bob's with its own light; a blending one draws through
//! [`Blended`], which reads what is on the target ([`Target::read`]).

use crate::math::Vec3;
use crate::raster::{Lighting, Target};

/// The colour a tinted material takes (`0x5a1cd6` to `0x5a1d41`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Colour {
    /// No flag: the white material.
    #[default]
    White,
    /// `a` set.
    A,
    /// `c` set, `a` not.
    C,
    /// `b` set, `a` and `c` not.
    B,
}

/// The three flags `0x5a1a8f(a, b, c)` takes, kept as they are: the
/// material's colour picks one of them (`a`, then `c`, then `b`), but the
/// blend tests `a` and `b` themselves (`0x5a1c77` to `0x5a1c89`), so
/// `b` with `c` blends in `c`'s colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tint {
    /// Person word 84 or 68 bit 0 (the bob: word 68 alone).
    pub a: bool,
    /// Person word 74 bit 0 (the bob: or the holder hidden).
    pub b: bool,
    /// Person word 74 bit 1.
    pub c: bool,
}

impl Tint {
    pub fn of_flags(a: bool, b: bool, c: bool) -> Self {
        Self { a, b, c }
    }

    /// A person's own flags from their person words (`0x590c20` to
    /// `0x590c61`). A word past the end of `words` counts as 0.
    pub fn of_person(words: &[i16]) -> Self {
        let word = |i: usize| words.get(i).copied().unwrap_or(0);
        Self::of_flags(
            word(84) & 1 != 0 || word(68) & 1 != 0,
            word(74) & 1 != 0,
            word(74) & 2 != 0,
        )
    }

    /// The flags of the bob over a holder with person words `words`
    /// (`0x5862b2` to `0x58630c`): `hidden` is the holder's object data
    /// word 34, and `standard` whether the bob is the standard one
    /// (graphic `+0xfc` = 1), which never takes `b`.
    pub fn of_bob(words: &[i16], hidden: bool, standard: bool) -> Self {
        let word = |i: usize| words.get(i).copied().unwrap_or(0);
        let b = (word(74) & 1 != 0 || hidden) && !standard;
        Self::of_flags(word(68) & 1 != 0, b, word(74) & 2 != 0)
    }

    /// Which colour the material takes: `a` first, then `c`, then `b`.
    pub fn colour_of(self) -> Colour {
        if self.a {
            Colour::A
        } else if self.c {
            Colour::C
        } else if self.b {
            Colour::B
        } else {
            Colour::White
        }
    }

    /// The material's colour and alpha: diffuse, ambient, specular and
    /// emissive alike (`0x5a1d44` to `0x5a1d96`). The white material has
    /// diffuse and ambient white, emissive black.
    pub fn colour(self) -> [f32; 4] {
        let dark = f32::from_bits(0x3d88_8889); // [0x6721a4] = 17/255
        let half = f32::from_bits(0x3f00_8081); // [0x67219c] = 128/255
        let near = f32::from_bits(0x3f71_f1f2); // [0x6721a0] = 241/255
        let pale = f32::from_bits(0x3f78_f8f9); // [0x672198] = 248/255
        match self.colour_of() {
            Colour::White => [1.0; 4],
            Colour::A => [dark, 1.0, near, half],
            Colour::C => [dark, 1.0, half, half],
            Colour::B => [pale, pale, 1.0, half],
        }
    }

    /// Whether a mode-2 mesh blends (`+0xc4` bit 1): `a` or `b` set,
    /// whatever the colour.
    pub fn blends(self) -> bool {
        self.a || self.b
    }

    /// A vertex's colour under `lighting` for its unit `normal`. Tinted:
    /// the emissive colour plus the material times the ambient light and
    /// the light times the cosine, each channel held to 0..1 as Direct3D
    /// holds a lit vertex's colour. White: the grey shade the raster
    /// already uses ([`Lighting::shade`]), held to 0..1 too.
    pub fn vertex(self, lighting: &Lighting, normal: Vec3) -> [f32; 3] {
        if self.colour_of() == Colour::White {
            return [lighting.shade(normal).clamp(0.0, 1.0); 3];
        }
        let towards = lighting.towards.normalize();
        let light = lighting.ambient + lighting.diffuse * normal.dot(towards).max(0.0);
        let [r, g, b, _] = self.colour();
        [r, g, b].map(|m| (m + m * light).clamp(0.0, 1.0))
    }
}

impl Tint {
    /// A tinted vertex's colour from the light it takes with the white
    /// material, channel by channel and not held to 1 (the ambient light
    /// plus the light times the cosine, lamps included): the emissive
    /// colour plus the material times that light, held to 0..1. None for
    /// the white material, whose vertex keeps the light as it is.
    pub fn lit(self, light: [f32; 3]) -> Option<[f32; 3]> {
        if self.colour_of() == Colour::White {
            return None;
        }
        let [r, g, b, _] = self.colour();
        let mut out = [r, g, b];
        for (m, l) in out.iter_mut().zip(light) {
            *m = (*m + *m * l).clamp(0.0, 1.0);
        }
        Some(out)
    }
}

/// A target that blends what a mesh draws over what is there, as a mesh
/// with `+0xc4` bit 1 draws ([`blend`]): each pixel that passes takes
/// [`blend`] of the texel lit by its shade and the colour the target
/// [reads](Target::read) there, and writes its depth. Where the target
/// cannot read, the pixel draws unblended.
pub struct Blended<'a, T: ?Sized>(pub &'a mut T);

impl<T: Target + ?Sized> Blended<'_, T> {
    /// The pixel `texel` lit by `shade` blended over `under`, in 8 bits
    /// rounded half up, opaque.
    fn over(texel: [u8; 4], shade: [f32; 3], under: [u8; 3]) -> [u8; 4] {
        let unit = |c: u8| f32::from(c) / 255.0;
        let source = std::array::from_fn(|k| unit(texel[k]) * shade[k]);
        let out = blend(source, under.map(unit));
        let byte = |v: f32| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        [byte(out[0]), byte(out[1]), byte(out[2]), 255]
    }
}

impl<T: Target + ?Sized> Target for Blended<'_, T> {
    fn size(&self) -> (u32, u32) {
        self.0.size()
    }

    fn passes(&self, x: u32, y: u32, z: f32) -> bool {
        self.0.passes(x, y, z)
    }

    fn write(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured(x, y, z, texel, [shade; 3]);
    }

    fn write_coloured(&mut self, x: u32, y: u32, z: f32, texel: [u8; 4], shade: [f32; 3]) {
        match self.0.read(x, y) {
            Some(under) => self.0.write(x, y, z, Self::over(texel, shade, under), 1.0),
            None => self.0.write_coloured(x, y, z, texel, shade),
        }
    }

    fn set_id(&mut self, id: Option<u16>) {
        self.0.set_id(id);
    }

    fn read(&self, x: u32, y: u32) -> Option<[u8; 3]> {
        self.0.read(x, y)
    }

    #[inline]
    fn row_index(&self, y: u32) -> usize {
        self.0.row_index(y)
    }

    #[inline]
    fn passes_at(&self, row: usize, x: u32, y: u32, z: f32) -> bool {
        self.0.passes_at(row, x, y, z)
    }

    #[inline]
    fn write_passed_at(&mut self, row: usize, x: u32, y: u32, z: f32, texel: [u8; 4], shade: f32) {
        self.write_coloured_passed_at(row, x, y, z, texel, [shade; 3]);
    }

    #[inline]
    fn write_coloured_passed_at(
        &mut self,
        row: usize,
        x: u32,
        y: u32,
        z: f32,
        texel: [u8; 4],
        shade: [f32; 3],
    ) {
        match self.0.read(x, y) {
            Some(under) => {
                let pixel = Self::over(texel, shade, under);
                self.0.write_passed_at(row, x, y, z, pixel, 1.0);
            }
            None => self.0.write_coloured_passed_at(row, x, y, z, texel, shade),
        }
    }
}

/// A blended mesh's pixel (`SRCCOLOR`, `INVSRCCOLOR`): each channel of
/// `source` (the texel times the vertex colour) times itself, plus
/// `under` times one minus it. Both are held to 0..1 first, as the
/// colour a pixel stage hands on is.
pub fn blend(source: [f32; 3], under: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| {
        let s = source[i].clamp(0.0, 1.0);
        let d = under[i].clamp(0.0, 1.0);
        s * s + d * (1.0 - s)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colour_picks_a_then_c_then_b_but_the_blend_reads_a_and_b() {
        assert_eq!(
            Tint::of_flags(false, false, false).colour_of(),
            Colour::White
        );
        assert_eq!(Tint::of_flags(true, true, true).colour_of(), Colour::A);
        assert_eq!(Tint::of_flags(false, true, true).colour_of(), Colour::C);
        assert_eq!(Tint::of_flags(false, true, false).colour_of(), Colour::B);
        let mut words = vec![0i16; 90];
        assert_eq!(Tint::of_person(&words), Tint::default());
        words[74] = 1;
        assert_eq!(Tint::of_person(&words).colour_of(), Colour::B);
        // Word 74 = 3: c's colour, and b still blends (0x5a1c80).
        words[74] = 3;
        let both = Tint::of_person(&words);
        assert_eq!(both.colour_of(), Colour::C);
        assert!(both.blends());
        words[74] = 2;
        assert!(!Tint::of_person(&words).blends());
        words[84] = 1;
        assert_eq!(Tint::of_person(&words).colour_of(), Colour::A);
        words[84] = 2;
        words[68] = 1;
        assert_eq!(Tint::of_person(&words).colour_of(), Colour::A);
        assert!(Tint::of_person(&words).blends());
        // Short words count as 0.
        assert_eq!(Tint::of_person(&[]), Tint::default());
    }

    #[test]
    fn the_bob_reads_word_68_and_hiding_but_the_standard_bob_takes_no_b() {
        let mut words = vec![0i16; 90];
        assert_eq!(Tint::of_bob(&words, true, false).colour_of(), Colour::B);
        assert_eq!(Tint::of_bob(&words, true, true), Tint::default());
        words[84] = 1;
        assert_eq!(Tint::of_bob(&words, false, false), Tint::default());
        words[68] = 1;
        assert_eq!(Tint::of_bob(&words, false, true).colour_of(), Colour::A);
        words[68] = 0;
        words[74] = 3;
        let standard = Tint::of_bob(&words, false, true);
        assert_eq!(standard.colour_of(), Colour::C);
        assert!(!standard.blends());
    }

    #[test]
    fn the_colours_are_the_files_floats() {
        let of = |a, b, c| Tint::of_flags(a, b, c).colour();
        let half = 128.0 / 255.0;
        assert_eq!(
            of(true, false, false),
            [17.0 / 255.0, 1.0, 241.0 / 255.0, half]
        );
        assert_eq!(of(false, false, true), [17.0 / 255.0, 1.0, half, half]);
        assert_eq!(
            of(false, true, false),
            [248.0 / 255.0, 248.0 / 255.0, 1.0, half]
        );
        assert_eq!(of(false, false, false), [1.0; 4]);
    }

    #[test]
    fn a_tinted_vertex_adds_the_emissive_colour_and_holds_each_channel() {
        let up = Vec3::new(0.0, 0.0, 1.0);
        let lighting = Lighting::standard(up, 0.5);
        let c = Tint::of_flags(false, false, true);
        // Facing the light: 0.5 ambient (128/255) + 0.5.
        let light = 128.0 / 255.0 + 0.5;
        let [r, g, b] = c.vertex(&lighting, up);
        assert_eq!(r, 17.0 / 255.0 + 17.0 / 255.0 * light);
        assert_eq!(g, 1.0);
        assert_eq!(b, 1.0);
        // Under our own unheld light too, a tinted channel stays at 1.
        let [_, g, _] = c.vertex(&Lighting::ours(up), up);
        assert_eq!(g, 1.0);
        // White: the raster's grey shade, held or not.
        assert_eq!(
            Tint::default().vertex(&lighting, up),
            [lighting.shade(up); 3]
        );
        let ours = Lighting::ours(up);
        assert_eq!(
            Tint::default().vertex(&ours, up),
            [ours.shade(up).clamp(0.0, 1.0); 3]
        );
        // An unheld light brighter than 1 is held for the vertex.
        let bright = Lighting {
            ambient: 0.8,
            diffuse: 0.7,
            held: false,
            ..ours
        };
        assert!(bright.shade(up) > 1.0);
        assert_eq!(Tint::default().vertex(&bright, up), [1.0; 3]);
        // Facing away: the ambient light alone.
        let down = Vec3::new(0.0, 0.0, -1.0);
        let [r, ..] = Tint::of_flags(true, false, false).vertex(&lighting, down);
        assert_eq!(r, 17.0 / 255.0 + 17.0 / 255.0 * (128.0 / 255.0));
    }

    #[test]
    fn a_tinted_vertex_is_the_material_plus_the_material_times_the_light() {
        assert_eq!(Tint::default().lit([0.5; 3]), None);
        let c = Tint::of_flags(false, false, true);
        let [r, g, b] = c.lit([0.5, 0.5, 0.5]).unwrap();
        assert_eq!(r, 17.0 / 255.0 * 1.5);
        assert_eq!(g, 1.0, "held to 1");
        assert_eq!(b, (128.0 / 255.0 * 1.5f32).min(1.0));
        // No light: the emissive colour alone.
        assert_eq!(c.lit([0.0; 3]).unwrap(), [17.0 / 255.0, 1.0, 128.0 / 255.0]);
    }

    #[test]
    fn a_blended_target_writes_source_squared_over_what_is_there() {
        use crate::raster::Canvas;
        let mut canvas = Canvas::new(2, 1, [200, 100, 0, 255]);
        let mut blended = Blended(&mut canvas);
        // Texel white lit (1, 0, 0.5) over (200, 100, 0): red 1·1 + d·0,
        // green 0 + d·1, blue 0.25 + 0.
        blended.write_coloured(0, 0, 0.5, [255, 255, 255, 255], [1.0, 0.0, 0.5]);
        assert_eq!(&canvas.rgba[0..4], &[255, 100, 64, 255]);
        // It writes its depth: a farther pixel no longer passes.
        assert!(!canvas.passes(0, 0, 0.75));
        assert_eq!(&canvas.rgba[4..8], &[200, 100, 0, 255]);
    }

    #[test]
    fn a_blended_part_transparent_texel_is_written_opaque_once() {
        use crate::raster::Canvas;
        let mut canvas = Canvas::new(1, 1, [0, 0, 0, 255]);
        Blended(&mut canvas).write_coloured(0, 0, 0.5, [255, 0, 0, 128], [1.0; 3]);
        // The blend is the whole of it: the canvas does not blend again by
        // the texel's alpha, and the depth is written.
        assert_eq!(&canvas.rgba[0..4], &[255, 0, 0, 255]);
        assert!(!canvas.passes(0, 0, 0.75));
    }

    #[test]
    fn a_canvas_reads_nothing_outside_itself() {
        use crate::raster::{Canvas, Target};
        let mut canvas = Canvas::new(2, 2, [0, 0, 0, 255]);
        canvas.rgba[8..11].copy_from_slice(&[9, 9, 9]);
        assert_eq!(Target::read(&canvas, 0, 1), Some([9, 9, 9]));
        assert_eq!(Target::read(&canvas, 2, 0), None);
        assert_eq!(Target::read(&canvas, 0, 2), None);
        assert_eq!(Target::read(&canvas, 0, 1 << 31), None);
    }

    #[test]
    fn the_blend_weighs_each_channel_by_the_source() {
        assert_eq!(blend([1.0, 0.0, 0.5], [0.2, 0.4, 1.0]), [1.0, 0.4, 0.75]);
        // Out of range is held first.
        assert_eq!(blend([2.0, -1.0, 0.5], [0.2, 0.4, 3.0]), [1.0, 0.4, 0.75]);
    }
}
