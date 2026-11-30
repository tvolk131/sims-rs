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
//!   From -20000 up to -10000 the interface plays a sound and shows
//!   -10000 less the value (`0x4d3516`); the port's tick refuses that
//!   kind, so it never reaches here. From -10000 up the value is money,
//!   written by the locale's currency formatter as the funds box writes
//!   it ([`crate::currency::simoleons`]), drawn green (`[0x6f2ab0]`) on
//!   navy (`[0x6f2aa4]`) (`0x4d34f7`).
//! - **The surface** (`0x4d322c`). The text is measured in font 7
//!   (`[0x6f2ae0]`); the surface is that size plus 4 each way, filled
//!   with the background, with the text at (2, 2).
//! - **The place** (`0x437ea8..0x437f04`). Centered on the person's screen
//!   point across ([`POINT_RIGHT`]), and `0xaf >> (3 - zoom)` above it
//!   (175 near, 87 medium, 43 far), 4 more at far, centered on that row.
//!   The surface is copied there as it is (`0x49b994`), clipped to the
//!   view.

use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::hud::rgb565;

/// How many ticks of the simulator's clock the box stays (`0x437e9f`):
/// the person's draw shows it while the clock is less than 100 past its
/// making, and drops it after.
pub const LIFETIME: u32 = 100;

/// How far right of where an object stands on the screen
/// (`sims_render::object_screen`) the person's point is that the box is
/// centered on (`[ebx + 0x10]` at `0x437ea8`). Measured: at far zoom
/// (`lot96-vendor-1046`) and near (`pet-groceries`), both at rotation 0,
/// the original's box is one pixel right of a box centered on the
/// object's point, and pixel for pixel the same once moved. Where the
/// pixel comes from is not found.
pub const POINT_RIGHT: i32 = 1;

/// The font the text is measured and drawn in (`[0x6f2ae0]`).
pub const FONT: u8 = 7;

/// Money's colors: green text (`[0x6f2ab0]`) on navy (`[0x6f2aa4]`)
/// (`0x4d34f7`).
pub const MONEY_INK: [u8; 3] = rgb565(0x0647);
pub const MONEY_FILL: [u8; 3] = rgb565(0x000a);

/// A number's colors: magenta on black (`0x4d356a`).
pub const NUMBER_INK: [u8; 3] = rgb565(0xf81f);
pub const NUMBER_FILL: [u8; 3] = [0, 0, 0];

/// Below this, person word 1 is a number (`0x4a69aa`).
const NUMBER_BELOW: i16 = -20000;
/// From [`NUMBER_BELOW`] up to this, it plays a sound as it shows.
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
    /// or `None` for 0 and for the sound kind (-20000 up to -10000),
    /// which the port does not show.
    pub fn of(value: i16) -> Option<Self> {
        if value == 0 || (NUMBER_BELOW..MONEY_FROM).contains(&value) {
            return None;
        }
        Some(if value < NUMBER_BELOW {
            Self {
                text: (i32::from(NUMBER_BELOW) - i32::from(value)).to_string(),
                ink: NUMBER_INK,
                fill: NUMBER_FILL,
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

    /// Draws the box over a person whose screen point is `point`.
    pub fn draw(&self, frame: &mut Frame, font: &Font, point: [i32; 2], zoom: u32) -> Rect {
        let rect = self.rect(font, point, zoom);
        frame.fill(rect, self.fill);
        font.draw(frame, &self.text, [rect.x + 2, rect.y + 2], self.ink);
        rect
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
    fn below_minus_20000_is_a_number_and_the_sound_kind_is_not_shown() {
        let number = Overhead::of(-20005).unwrap();
        assert_eq!(number.text, "5");
        assert_eq!((number.ink, number.fill), ([255, 0, 255], [0, 0, 0]));
        assert_eq!(Overhead::of(i16::MIN).unwrap().text, "12768");
        assert_eq!(Overhead::of(0), None);
        assert_eq!(Overhead::of(-20000), None);
        assert_eq!(Overhead::of(-10001), None);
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
        let mut frame = Frame::new(640, 480, [9, 9, 9]);
        let r = boxed.draw(&mut frame, &font, [300, 400], 3);
        assert_eq!(frame.pixel(r.x, r.y), Some(MONEY_FILL));
        let [right, bottom] = [r.x + r.width - 1, r.y + r.height - 1];
        assert_eq!(frame.pixel(right, bottom), Some(MONEY_FILL));
        assert_eq!(frame.pixel(r.x - 1, r.y), Some([9, 9, 9]));
        let inked =
            (r.y..=bottom).any(|y| (r.x..=right).any(|x| frame.pixel(x, y) == Some(MONEY_INK)));
        assert!(inked);
    }
}
