//! The box the interface shows over a person: the money a person's action
//! cost or earned (`$10` over a Sim who ate from the fridge), or a number.
//!
//! A person's tick hands a nonzero person word 1 to the interface
//! (`0x45ce61` -> `0x4a69aa`), which writes it as text and keeps it in a
//! surface of its own for the person (`0x4d322c`). The person's draw puts
//! the surface over them for 100 ticks of the simulator's clock
//! (`0x437e68..0x437f65`).
//!
//! - **Kinds** (`0x4a69aa`). Below -20000 the value is -20000 less it,
//!   written as a number (`"%d"`), drawn magenta on black (`0x4d356a`).
//!   From -20000 up to -10001 the value is -10000 less it, also written
//!   `"%d"` (`0x6c08e4`), drawn yellow on black (`0x4d3516`); the tick
//!   plays a sound for it first (`0x4a6a5b`), which is the VM's. From
//!   -10000 up the value is money, written by the locale's currency
//!   formatter as the funds box writes it ([`crate::currency::simoleons`]),
//!   drawn green (`[0x6f2ab0]`) on navy (`[0x6f2aa4]`) (`0x4d34f7`).
//! - **The surface** (`0x4d322c`). The text is measured in font 7
//!   (`[0x6f2ae0]`); the surface is that size plus 4 each way, filled
//!   with the background, with the text at (2, 2).
//! - **The place** (`0x437ea8..0x437f04`). Centered on the person's screen
//!   point across (`sims_render::object_screen`, which includes `OBJECT_COLUMN`
//!   so it matches `[0x6f00d0]` across all rotations and zooms), and
//!   `0xaf >> (3 - zoom)` above it (175 near, 87 medium, 43 far), 4 more at
//!   far, centered on that row. The surface is copied there as it is
//!   (`0x49b994`), clipped to the view.

use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::hud::rgb565;

/// How many ticks of the simulator's clock the box stays (`0x437e9f`):
/// the person's draw shows it while the clock is less than 100 past its
/// making, and drops it after.
pub const LIFETIME: u32 = 100;

/// The font the text is measured and drawn in (`[0x6f2ae0]`).
pub const FONT: u8 = 7;

/// Money's colors: green text (`[0x6f2ab0]`) on navy (`[0x6f2aa4]`)
/// (`0x4d34f7`).
pub const MONEY_INK: [u8; 3] = rgb565(0x0647);
pub const MONEY_FILL: [u8; 3] = rgb565(0x000a);

/// A number's colors: magenta on black (`0x4d356a`).
pub const NUMBER_INK: [u8; 3] = rgb565(0xf81f);
pub const NUMBER_FILL: [u8; 3] = [0, 0, 0];

/// The sound kind's colors (`0x4d3516`): RGB (0xff, 0xcb, 0x17) on
/// (0, 0, 0), each through the display's 16-bit color (vtable `+0x38`),
/// so the ink is `0xfe42` widened back.
pub const SOUND_INK: [u8; 3] = rgb565(0xfe42);
pub const SOUND_FILL: [u8; 3] = [0, 0, 0];

/// Below this, person word 1 is a number (`0x4a69aa`, `0xffffb1e0`).
const NUMBER_BELOW: i16 = -20000;
/// From [`NUMBER_BELOW`] up to below this, it is the sound kind; from
/// this up, money (`0x4a69da`, `0xffffd8f0`).
const MONEY_FROM: i16 = -10000;

/// A box to show over a person: its text and colors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overhead {
    pub text: String,
    pub ink: [u8; 3],
    pub fill: [u8; 3],
}

impl Overhead {
    /// What the interface shows for person word 1 = `value` (`0x4a69aa`),
    /// or `None` for 0, which the tick never hands over (`0x45ce61`).
    pub fn of(value: i16) -> Option<Self> {
        if value == 0 {
            return None;
        }
        Some(if value < NUMBER_BELOW {
            Self {
                text: (i32::from(NUMBER_BELOW) - i32::from(value)).to_string(),
                ink: NUMBER_INK,
                fill: NUMBER_FILL,
            }
        } else if value < MONEY_FROM {
            Self {
                text: (i32::from(MONEY_FROM) - i32::from(value)).to_string(),
                ink: SOUND_INK,
                fill: SOUND_FILL,
            }
        } else {
            Self {
                text: crate::currency::simoleons(i64::from(value)),
                ink: MONEY_INK,
                fill: MONEY_FILL,
            }
        })
    }

    /// The box's size: the text's, plus 4 each way (`0x4d3288..0x4d32af`).
    pub fn size(&self, font: &Font) -> [i32; 2] {
        [font.width(&self.text) + 4, font.line_height + 4]
    }

    /// Where the box goes over a person whose screen point is `point`, at
    /// zoom `zoom` (the original's zoom number: 1 far, 2 medium, 3 near)
    /// (`0x437ea8..0x437f04`).
    pub fn rect(&self, font: &Font, point: [i32; 2], zoom: u32) -> Rect {
        let [w, h] = self.size(font);
        let mut top = point[1] - (0xaf >> 3u32.saturating_sub(zoom).min(31));
        if zoom == 1 {
            top -= 4;
        }
        Rect::new(point[0] - w / 2, top - h / 2, w, h)
    }

    /// The box's own surface (`0x4d322c`): its size, filled with the
    /// background, with the text at (2, 2).
    pub fn surface(&self, font: &Font) -> Frame {
        let [w, h] = self.size(font);
        let mut frame = Frame::new(w.max(0) as u32, h.max(0) as u32, self.fill);
        font.draw(&mut frame, &self.text, [2, 2], self.ink);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_green_on_navy_and_written_as_the_funds_box_writes_it() {
        let money = Overhead::of(10).unwrap();
        assert_eq!(money.text, "$10");
        assert_eq!((money.ink, money.fill), (MONEY_INK, MONEY_FILL));
        assert_eq!(
            MONEY_INK,
            [0, 203, 57],
            "RGB (0, 202, 57) packed to 16 bits"
        );
        assert_eq!(Overhead::of(1348).unwrap().text, "$1,348");
        assert_eq!(Overhead::of(-5).unwrap().text, "-$5");
        assert_eq!(Overhead::of(-10000).unwrap().text, "-$10,000");
    }

    #[test]
    fn below_minus_20000_is_a_magenta_number() {
        let number = Overhead::of(-20005).unwrap();
        assert_eq!(number.text, "5");
        assert_eq!((number.ink, number.fill), ([255, 0, 255], [0, 0, 0]));
        assert_eq!(Overhead::of(-20001).unwrap().text, "1");
        assert_eq!(Overhead::of(-20001).unwrap().ink, NUMBER_INK);
        assert_eq!(Overhead::of(i16::MIN).unwrap().text, "12768");
        assert_eq!(Overhead::of(0), None);
    }

    #[test]
    fn from_minus_20000_to_minus_10001_is_a_yellow_number() {
        // `0x4a69da..0x4a69ea`: -10000 less the value, `"%d"`.
        for (value, text) in [(-20000, "10000"), (-15000, "5000"), (-10001, "1")] {
            let shown = Overhead::of(value).unwrap();
            assert_eq!(shown.text, text, "{value}");
            assert_eq!((shown.ink, shown.fill), (SOUND_INK, SOUND_FILL), "{value}");
        }
        // RGB (0xff, 0xcb, 0x17) through 5-6-5 bits and widened back.
        assert_eq!(SOUND_INK, [0xff, 0xcb, 0x10]);
        assert_eq!(SOUND_FILL, [0, 0, 0]);
        // -10000 is money again, -20001 the magenta number.
        assert_eq!(Overhead::of(-10000).unwrap().ink, MONEY_INK);
        assert_eq!(Overhead::of(-20001).unwrap().ink, NUMBER_INK);
    }

    #[test]
    fn the_box_is_centered_above_the_point_by_the_zoom() {
        let font = crate::font::tests::font();
        let boxed = Overhead {
            text: "AB".into(),
            ..Overhead::of(10).unwrap()
        };
        let [w, h] = boxed.size(&font);
        assert_eq!([w, h], [font.width("AB") + 4, font.line_height + 4]);
        for (zoom, rise) in [(3, 175), (2, 87), (1, 43 + 4)] {
            let r = boxed.rect(&font, [300, 400], zoom);
            assert_eq!([r.x, r.y], [300 - w / 2, 400 - rise - h / 2], "zoom {zoom}");
        }
        let surface = boxed.surface(&font);
        let [right, bottom] = [w - 1, h - 1];
        assert_eq!([surface.width() as i32, surface.height() as i32], [w, h]);
        assert_eq!(surface.pixel(0, 0), Some(MONEY_FILL));
        assert_eq!(surface.pixel(right, bottom), Some(MONEY_FILL));
        let inked =
            (0..=bottom).any(|y| (0..=right).any(|x| surface.pixel(x, y) == Some(MONEY_INK)));
        assert!(inked);
    }
}
