//! The Budget dialog (`Command::OpenBudget`, `cWinBudgetDlg`, vtable
//! 0x669fd4), opened by a press on the control panel's funds box, and
//! its rows (`cWinBudgetRow`, vtable 0x66a174), drawn the way the original
//! draws them. The text comes from the player's install (`STR#` 146 in
//! `UIText.iff`).
//!
//! - **Opening** (`0x53a757..0x53a897`): the panel's command handler
//!   (`0x53a2c3`, command 1) opens it for the funds box (`[panel +
//!   0x108]`) while global 32 is 0 (not the edit budget) on a residential
//!   lot (`0x40745f`). It sounds `UI_whoosh`, builds the dialog (ctor
//!   0x501f9f, `Init` 0x50202d), centres it on the screen, holds the pause
//!   button (`0x4d3d98(1)`) and runs it modally (`0x4f6b95`, as Help
//!   Topics).
//! - **Layout** (`Init`): 20 rows stacked from the table's origin, each as
//!   high as its font's line; every row as wide as the widest label,
//!   3-day column and today column plus 120 (`0x50325e`, `0x50330f`); the
//!   window the rows plus the table's margins; the OK button centred in
//!   the bottom margin.
//! - **Closing**: Escape and Enter (`0x502cc6`) and a click of the OK
//!   button (`0x502c8f`, posting close 0x10 through `0x5dad37`). A press
//!   outside the dialog does nothing.
//!
//! `docs/decisions/20261201-budget-dialog-and-tutorial-icon.md` says what
//! is read and what is left out.

use crate::art::Art;
use crate::dialog::{self, BUTTON_HOVER, BUTTON_SELECTED};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::house::Values;
use crate::hud::{LABEL, rgb565, text_box_y};
use crate::{Error, Result};
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_formats::{iff::Iff, strings::StringTable};
use sims_sim::World;

/// `kBudgetOK` (`0x1366`, set at `Init` through the button's `+0x19c`
/// with 4 cells): normal, pressed, hover and disabled side by side. The
/// button takes a cell's size.
pub const BUTTON: i32 = 4966;
/// The art the dialog draws with: its frame (`PopupInfoTiles`, drawn as
/// the message box draws it, `0x502bfd`) and its button.
pub const RESOURCES: [i32; 2] = [dialog::BACKGROUND, BUTTON];
/// The fonts the rows ([`ROW_FONTS`]) and the button read.
pub const FONT_SIZES: [u8; 5] = [9, 10, 12, 16, 20];

/// The dialog's strings in `UIText.iff`, read through `0x4fff1b`.
const TABLE: u16 = 146;
/// Rows the dialog makes (`Init`, `0x14` of them at `+0xdc`).
pub const ROWS: usize = 20;
/// Each row's indent, in steps of [`INDENT_STEP`] (`0x6cc328`).
const INDENTS: [i32; ROWS] = [0, 0, 0, 1, 1, 0, 0, 1, 1, 1, 1, 2, 2, 1, 0, 0, 0, 0, 0, 0];
/// Each row's font size (`0x6cc2d8`, through `[0x6f2ac4 + 4 * size]`).
const ROW_FONTS: [u8; ROWS] = [
    16, 10, 12, 10, 10, 10, 12, 10, 10, 10, 10, 9, 9, 10, 10, 12, 12, 10, 10, 10,
];
/// The button caption's font (`[dlg + 0x13c]`, the font manager's
/// `+0x10(1, 0x14, 0, 0)`).
const BUTTON_FONT: u8 = 20;
/// A step of indent (`lea ecx, [ecx + ecx*2]` then `*4`, 0x502fb7).
const INDENT_STEP: i32 = 12;
/// Where a row's label starts (0x502fc0: `left + indent * 12 + 0x1e`).
const LABEL_X: i32 = 30;
/// Where the columns start past the widest label (0x502fcd `+ 0x3c`) and
/// past the widest label and 3-day column (0x502fde `+ 0x5a`).
const COLUMN_X: [i32; 2] = [60, 90];
/// What a row is wider than its three columns (0x503330 `+ 0x78`).
const ROW_SLACK: i32 = 120;
/// Where the rows start and the margins past them when the table's
/// strings 0 and 1 cannot be read (the install's read (40;25) and
/// (40;100)).
const ORIGIN: [i32; 2] = [40, 25];
const MARGINS: [i32; 2] = [40, 100];
/// The button's size without its art (a `kBudgetOK` cell).
const BUTTON_CELL: [i32; 2] = [217, 52];
/// A row's height without its font.
const FALLBACK_LINE: i32 = 16;
/// The largest origin or margin coordinate read from the table.
const MAX_POINT: i32 = 4096;
/// A column whose value is below 0 draws in `[0x6f2aac]`, RGB(209, 0, 0)
/// made at `0x4ff419..0x4ff42e`.
pub const NEGATIVE: [u8; 3] = rgb565(0xd000);
const FALLBACK_FILL: [u8; 3] = [0, 0, 82];
const FALLBACK_EDGE: [u8; 3] = [123, 134, 189];
const FALLBACK_TRACK: [u8; 3] = [41, 57, 115];

/// The rows by role. The table's strings fill them in this order
/// (`Init`): the origin and margins (0, 1), the button (2), the title
/// (3, row 0), the column heads (4, 5, row 1), a label and tooltip each
/// for rows 2 to 15 but 5 and 14 (6 to 29), then a format and tooltip
/// each for rows 17, 19 and 18 (30 to 35).
mod row {
    pub const TITLE: usize = 0;
    pub const HEADS: usize = 1;
    /// The rows with a label of their own.
    pub const LABELLED: [usize; 12] = [2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 15];
    /// The section heads, whose columns are set empty (`0x503200`,
    /// `0x503224` with `0x6de5b0`).
    pub const SECTIONS: [usize; 3] = [2, 6, 10];
    /// The rows of the eight categories, by category (`0x5027f8` to
    /// `0x502915`): the category each row reads.
    pub const CATEGORIES: [(usize, usize); 8] = [
        (3, 1),
        (4, 2),
        (7, 4),
        (8, 3),
        (9, 5),
        (11, 6),
        (12, 7),
        (13, 0),
    ];
    /// The sum of the eight categories.
    pub const SUM: usize = 15;
    /// The centred lines: funds, net worth and days, and the string each
    /// one's format is.
    pub const FUNDS: usize = 17;
    pub const NET_WORTH: usize = 18;
    pub const DAYS: usize = 19;
    pub const FORMATS: [(usize, usize); 3] = [(FUNDS, 30), (DAYS, 32), (NET_WORTH, 34)];
    /// The row whose right edge, with the right margin, is the window's.
    pub const WIDTH: usize = 3;
}

/// The dialog's strings (`STR#` 146), in the table's order: the `index`th
/// in the language asked for, else the `index`th in English, as the
/// string loader looks one up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Strings(Vec<String>);

impl Strings {
    pub fn load(install: &Install, language: u8) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        Self::from_iff_bytes(std::fs::read(path).map_err(Error::Io)?, language)
    }

    pub fn from_iff_bytes(bytes: Vec<u8>, language: u8) -> Result<Self> {
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let Some(chunk) = iff.get(b"STR#", TABLE) else {
            return Ok(Self::default());
        };
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .map_err(Error::Format)?;
        let in_language = |wanted: u8| -> Vec<String> {
            table
                .entries
                .iter()
                .filter(|entry| entry.language == wanted)
                .map(|entry| entry.text.clone())
                .collect()
        };
        let (local, english) = (in_language(language), in_language(1));
        let count = local.len().max(english.len());
        Ok(Self(
            (0..count)
                .map(|index| {
                    local
                        .get(index)
                        .or_else(|| english.get(index))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        ))
    }

    /// Strings given in the table's order, as hosts and tests without an
    /// install make them.
    pub fn from_entries(entries: Vec<String>) -> Self {
        Self(entries)
    }

    /// String `index`, or empty when the table lacks it.
    pub fn get(&self, index: usize) -> &str {
        self.0.get(index).map_or("", String::as_str)
    }

    /// The button's caption (string 2), or "OK" without a table.
    pub fn ok(&self) -> &str {
        match self.get(2) {
            "" => "OK",
            caption => caption,
        }
    }

    /// A `(x;y)` point (strings 0 and 1), or `default`. Coordinates past
    /// any window ([`MAX_POINT`]) are taken as unreadable, so the layout's
    /// sums cannot overflow.
    fn point(&self, index: usize, default: [i32; 2]) -> [i32; 2] {
        parse_point(self.get(index))
            .filter(|point| point.iter().all(|n| (0..=MAX_POINT).contains(n)))
            .unwrap_or(default)
    }
}

/// `(x;y)`, with spaces allowed around each number.
fn parse_point(text: &str) -> Option<[i32; 2]> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (x, y) = inner.split_once(';')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

/// `sprintf(format, text)` for the dialog's formats: the first `%s` is
/// `text`, and `%%` is `%`. Other conversions are written as they are.
fn fill(format: &str, text: &str) -> String {
    let mut out = String::with_capacity(format.len() + text.len());
    let mut used = false;
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            match chars.peek() {
                Some('%') => {
                    chars.next();
                    out.push('%');
                    continue;
                }
                Some('s') if !used => {
                    chars.next();
                    out.push_str(text);
                    used = true;
                    continue;
                }
                _ => {}
            }
        }
        out.push(ch);
    }
    out
}

/// The figures the dialog shows, read from the simulation when it opens
/// (`Init`); the dialog keeps them while it is open, as the simulation is
/// held then.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Figures {
    /// Today's eight categories (`0x46dad8`: simulator `+0x184`).
    pub today: [i32; 8],
    /// Today's and the two days' before, summed by category (`0x46daee`:
    /// `+0x184`, `+0xe4` and `+0x104`).
    pub three_days: [i32; 8],
    /// The household's funds (`0x46d8c9`: §999,999 under the edit
    /// budget, global 32 = 1).
    pub funds: i32,
    /// The household's net worth (`0x410271` → `0x4272c5`).
    pub net_worth: i32,
    /// Days since move-in (`0x46d9bf`: global 28).
    pub days: i32,
}

/// The edit budget's funds (`0x46d8ce`, `0xf423f`).
const EDIT_FUNDS: i32 = 999_999;

impl Figures {
    /// The figures of `world`, its net worth weighing the architecture by
    /// `architecture` (the global tuning's multiplier, `[0x6e4a88]`).
    ///
    /// - A day the save marked empty, or one it did not give, counts 0
    ///   (the original reads its words, whatever they are).
    /// - The net worth is the funds plus the lot's value: the lot's own,
    ///   and `values`, the objects' and the architecture's times the
    ///   multiplier, truncated
    ///   ([`sims_sim::neighborhood_store::lot_total_value`]). The original
    ///   reads the values its lot statistics last stored: on going to live
    ///   mode (0x416534), or here (`0x416558`) when global 19 is not 0.
    ///   So the caller passes the values as they are now
    ///   ([`crate::house::Values::read`]), not the ones the simulation
    ///   keeps, which going to live mode does not store.
    pub fn read(world: &World, values: Values, architecture: f32) -> Self {
        let day = |index: usize| -> [i32; 8] {
            world
                .budget
                .days
                .get(index)
                .copied()
                .flatten()
                .unwrap_or_default()
        };
        let today = day(0);
        let mut three_days = [0i32; 8];
        for index in 0..3 {
            for (sum, value) in three_days.iter_mut().zip(day(index)) {
                *sum = sum.wrapping_add(value);
            }
        }
        let global = |n: usize| world.globals.get(n).copied().unwrap_or(0);
        let budget = &world.budget;
        Self {
            today,
            three_days,
            funds: if global(32) == 1 {
                EDIT_FUNDS
            } else {
                budget.funds
            },
            net_worth: budget
                .funds
                .wrapping_add(sims_sim::neighborhood_store::lot_total_value(
                    budget.lot_value,
                    values.objects,
                    values.architecture,
                    architecture,
                )),
            days: i32::from(global(28)),
        }
    }
}

/// One row (`cWinBudgetRow`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Row {
    label: String,
    /// The 3-day and today columns' text (`+0xf4`, `+0x100`).
    columns: [String; 2],
    /// The columns' values as stored, negated (`+0xd4`, `+0xd8`): spending
    /// is below 0 and draws in [`NEGATIVE`].
    values: [i32; 2],
    /// A centred line (`+0x10c`): the title, or a format's text.
    centred: bool,
}

impl Row {
    /// 0x50317c / 0x5031be: a column's value, negated and written as
    /// money.
    fn set_value(&mut self, column: usize, value: i32) {
        let stored = value.wrapping_neg();
        self.values[column] = stored;
        self.columns[column] = crate::currency::simoleons(i64::from(stored));
    }
}

/// The rows' text, measured once.
#[derive(Debug, Clone, Default)]
struct Metrics {
    /// Each row's height: its font's line.
    heights: [i32; ROWS],
    /// The widest label (with its indent), 3-day column and today column
    /// (`0x50325e`; a centred row counts 0).
    widest: [i32; 3],
    /// The button's size: a `kBudgetOK` cell.
    button: [i32; 2],
}

/// The dialog's rectangles at a screen size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The whole window, centred on the screen.
    pub panel: Rect,
    /// Each row, on the screen.
    pub rows: [Rect; ROWS],
    /// The OK button.
    pub close: Rect,
}

#[derive(Debug, Clone, Default)]
pub struct BudgetDialog {
    figures: Figures,
    rows: Vec<Row>,
    ok: String,
    origin: [i32; 2],
    margins: [i32; 2],
    metrics: Metrics,
    /// The OK button is held (captured by its press).
    held: bool,
    pointer: Option<[i32; 2]>,
    /// A press on the OK button since the last [`BudgetDialog::take_click`].
    clicked: bool,
}

impl BudgetDialog {
    /// The dialog for `figures`, with the table's `strings`, measured with
    /// `art`'s fonts.
    pub fn new(strings: &Strings, figures: Figures, art: &Art) -> Self {
        let mut rows = vec![Row::default(); ROWS];
        rows[row::TITLE].label = strings.get(3).to_owned();
        rows[row::TITLE].centred = true;
        rows[row::HEADS].columns = [strings.get(4).to_owned(), strings.get(5).to_owned()];
        for (n, &index) in row::LABELLED.iter().enumerate() {
            rows[index].label = strings.get(6 + n * 2).to_owned();
        }
        for (index, category) in row::CATEGORIES {
            rows[index].set_value(0, figures.three_days[category]);
            rows[index].set_value(1, figures.today[category]);
        }
        let sum = |values: &[i32; 8]| values.iter().fold(0i32, |sum, v| sum.wrapping_add(*v));
        rows[row::SUM].set_value(0, sum(&figures.three_days));
        rows[row::SUM].set_value(1, sum(&figures.today));
        for index in row::SECTIONS {
            rows[index].columns = Default::default();
        }
        let money = |amount: i32| crate::currency::simoleons(i64::from(amount));
        for (index, format) in row::FORMATS {
            let text = match index {
                row::FUNDS => money(figures.funds),
                row::NET_WORTH => money(figures.net_worth),
                _ => figures.days.to_string(),
            };
            rows[index].label = fill(strings.get(format), &text);
            rows[index].centred = true;
        }
        let mut dialog = Self {
            figures,
            rows,
            ok: strings.ok().to_owned(),
            origin: strings.point(0, ORIGIN),
            margins: strings.point(1, MARGINS),
            ..Self::default()
        };
        dialog.metrics = dialog.measure(art);
        dialog
    }

    /// 0x50325e for every row, and the button's cell.
    fn measure(&self, art: &Art) -> Metrics {
        let mut metrics = Metrics::default();
        for (index, row) in self.rows.iter().enumerate() {
            let font = art.font(ROW_FONTS[index]);
            metrics.heights[index] = font.map_or(FALLBACK_LINE, |font| font.line_height);
            if row.centred {
                continue;
            }
            let Some(font) = font else {
                continue;
            };
            let widths = [
                font.box_width(&row.label) + INDENTS[index] * INDENT_STEP,
                font.box_width(&row.columns[0]),
                font.box_width(&row.columns[1]),
            ];
            for (widest, width) in metrics.widest.iter_mut().zip(widths) {
                *widest = (*widest).max(width);
            }
        }
        metrics.button = art.cell(BUTTON, 4, 0).map_or(BUTTON_CELL, |cell| {
            [
                i32::try_from(cell.width).unwrap_or(0),
                i32::try_from(cell.height).unwrap_or(0),
            ]
        });
        metrics
    }

    /// The figures the dialog shows, as it read them when it opened.
    pub fn figures(&self) -> &Figures {
        &self.figures
    }

    /// The rows' text: each row's label and two columns. For tests and
    /// hosts that check what the dialog says.
    pub fn row_text(&self, index: usize) -> Option<(&str, &str, &str)> {
        self.rows.get(index).map(|row| {
            (
                row.label.as_str(),
                row.columns[0].as_str(),
                row.columns[1].as_str(),
            )
        })
    }

    /// The rectangles at a `width` by `height` screen (`Init`, then the
    /// opener's centring, `0x53a7d5..0x53a848`; each half truncated toward
    /// zero).
    pub fn layout(&self, [width, height]: [i32; 2]) -> Layout {
        let [ox, oy] = self.origin;
        let [mx, my] = self.margins;
        let row_width = self.metrics.widest.iter().sum::<i32>() + ROW_SLACK;
        let mut rows = [Rect::default(); ROWS];
        let mut top = oy;
        for (rect, &height) in rows.iter_mut().zip(&self.metrics.heights) {
            *rect = Rect::new(ox, top, row_width, height);
            top += height;
        }
        let last = rows[ROWS - 1];
        let panel_width = rows[row::WIDTH].x + rows[row::WIDTH].width + mx;
        let panel_height = last.y + last.height + my;
        let [bw, bh] = self.metrics.button;
        let x = (width - panel_width) / 2;
        let y = (height - panel_height) / 2;
        let close = Rect::new(
            x + (panel_width - bw) / 2,
            y + panel_height - my + (my - bh) / 2,
            bw,
            bh,
        );
        Layout {
            panel: Rect::new(x, y, panel_width, panel_height),
            rows: rows.map(|rect| rect.offset(x, y)),
            close,
        }
    }

    /// A mouse-down at `point`: on the OK button it holds the button and
    /// sounds the interface click (the generic button, 0x5e4478; see
    /// [`BudgetDialog::take_click`]). Elsewhere, on the dialog or off it,
    /// nothing happens. Returns whether the dialog changed.
    pub fn press(&mut self, point: [i32; 2], size: [i32; 2]) -> bool {
        self.pointer = Some(point);
        let on = self.layout(size).close.contains(point[0], point[1]);
        self.held = on;
        self.clicked |= on;
        on
    }

    /// Whether a press sounded the interface click since the last call.
    pub fn take_click(&mut self) -> bool {
        std::mem::take(&mut self.clicked)
    }

    /// Moves the pointer. Returns whether the button's look changed.
    pub fn drag(&mut self, point: [i32; 2], size: [i32; 2]) -> bool {
        let layout = self.layout(size);
        let before = self.cell(&layout);
        self.pointer = Some(point);
        before != self.cell(&layout)
    }

    /// The pointer left the window. Returns whether the dialog changed.
    pub fn leave(&mut self) -> bool {
        self.pointer.take().is_some()
    }

    /// Lets go of the mouse button. Returns true for a click of the OK
    /// button: pressed and released on it.
    pub fn release(&mut self, point: Option<[i32; 2]>, size: [i32; 2]) -> bool {
        self.pointer = point;
        std::mem::take(&mut self.held)
            && point.is_some_and(|[x, y]| self.layout(size).close.contains(x, y))
    }

    /// The button's cell and caption colour: pressed while held with the
    /// pointer on it, lit with the pointer on it, else normal.
    fn cell(&self, layout: &Layout) -> (u32, [u8; 3]) {
        let inside = self
            .pointer
            .is_some_and(|[x, y]| layout.close.contains(x, y));
        match (self.held, inside) {
            (true, true) => (1, BUTTON_SELECTED),
            (false, true) => (2, BUTTON_HOVER),
            _ => (0, LABEL),
        }
    }

    /// The frame (`PopupInfoTiles`, 0x502bfd), the rows (0x502e44) and the
    /// button (0x5e3eb0) over it. The game under the dialog is left as it
    /// is.
    pub fn draw(&self, frame: &mut Frame, art: &Art) {
        let layout = self.layout([frame.width() as i32, frame.height() as i32]);
        match art.image(dialog::BACKGROUND) {
            Some(sheet) => dialog::draw_nine_slice(frame, sheet, layout.panel),
            None => {
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = layout.panel;
                frame.fill(layout.panel, FALLBACK_EDGE);
                frame.fill(
                    Rect::new(x + 2, y + 2, width - 4, height - 4),
                    FALLBACK_FILL,
                );
            }
        }
        for (index, (row, rect)) in self.rows.iter().zip(layout.rows).enumerate() {
            if let Some(font) = art.font(ROW_FONTS[index]) {
                self.draw_row(frame, font, index, row, rect);
            }
        }
        let (cell, rgb) = self.cell(&layout);
        let close = layout.close;
        match art.cell(BUTTON, 4, cell) {
            Some(image) => frame.draw_all(&image, [close.x, close.y]),
            None => {
                frame.fill(close, FALLBACK_EDGE);
                frame.fill(
                    Rect::new(close.x + 2, close.y + 2, close.width - 4, close.height - 4),
                    FALLBACK_TRACK,
                );
            }
        }
        if let Some(font) = art.font(BUTTON_FONT) {
            // 0x5e3ff2..0x5e4017 (centred) and 0x5e3f3c..0x5e3f78.
            let x = close.x + (close.width - font.box_width(&self.ok)) / 2;
            let y = text_box_y(font, close.y, close.height);
            font.draw(frame, &self.ok, [x, y], rgb);
        }
    }

    /// 0x502e44: a centred row's text across the row; any other's label
    /// past its indent and its two columns past the widest label and
    /// 3-day column, a column below 0 in [`NEGATIVE`]. Empty text is not
    /// drawn.
    fn draw_row(&self, frame: &mut Frame, font: &Font, index: usize, row: &Row, rect: Rect) {
        let top = rect.y;
        if row.centred {
            if !row.label.is_empty() {
                let x = rect.x + (rect.width - font.box_width(&row.label)) / 2;
                font.draw(frame, &row.label, [x, top], LABEL);
            }
            return;
        }
        let [label, first, _] = self.metrics.widest;
        if !row.label.is_empty() {
            let x = rect.x + INDENTS[index] * INDENT_STEP + LABEL_X;
            font.draw(frame, &row.label, [x, top], LABEL);
        }
        let columns = [
            rect.x + label + COLUMN_X[0],
            rect.x + label + first + COLUMN_X[1],
        ];
        for ((text, value), x) in row.columns.iter().zip(row.values).zip(columns) {
            if text.is_empty() {
                continue;
            }
            let rgb = if value < 0 { NEGATIVE } else { LABEL };
            font.draw(frame, text, [x, top], rgb);
        }
    }
}

/// The dialog's art from the install: [`RESOURCES`], and the fonts
/// [`Art::load`] reads with the 16 and 20 the title and button use.
pub fn load_art(ui: &UiGraphics, language: u8) -> Result<Art> {
    let mut art = Art::load_with_optional(ui, language, &[], &RESOURCES)?;
    for size in [16u8, 20] {
        if let Ok(bytes) = ui.read(&format!("Fonts/variablesans_{size:02}.ffn"))
            && let Ok(parsed) = sims_formats::ffn::Font::parse(&bytes)
        {
            art.insert_font(size, Font::new(parsed));
        }
    }
    Ok(art)
}

/// The clean-room art with the dialog's two extra font sizes, for hosts
/// without an install.
pub fn clean_room_art() -> Art {
    let mut art = Art::clean_room_procedural();
    for size in [16u8, 20] {
        art.insert_font(size, crate::art::build_clean_room_font(size));
    }
    art
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [i32; 2] = [800, 600];

    /// Strings shaped like the table's, made up here.
    fn strings() -> Strings {
        let mut entries = vec![
            "(40;25)".to_owned(),
            "(40;100)".to_owned(),
            "Done".to_owned(),
            "Head".to_owned(),
            "Col A".to_owned(),
            "Col B".to_owned(),
        ];
        for n in 0..12 {
            entries.push(format!("Line {n}"));
            entries.push(format!("Tip {n}"));
        }
        for n in 0..3 {
            entries.push(format!("Fmt{n} %s %%"));
            entries.push(format!("Tip f{n}"));
        }
        Strings::from_entries(entries)
    }

    fn figures() -> Figures {
        Figures {
            today: [-50, 10, 0, 3, 4, 5, 6, 7],
            three_days: [-150, 30, 1, 9, 12, 15, 18, 1_000],
            funds: 20_000,
            net_worth: 123_456,
            days: 4,
        }
    }

    #[test]
    fn net_worth_weighs_the_values_passed_not_the_ones_the_world_keeps() {
        let mut world = World::empty();
        world.budget.funds = 1_000;
        world.budget.lot_value = 200;
        // Stale: what the simulation stored before a purchase.
        world.budget.objects_value = 9_999;
        world.budget.architecture_value = 9_999;
        world.budget.days = vec![Some([1; 8]), None, Some([2; 8])];
        world.globals.resize(33, 0);
        world.globals[28] = 6;
        let values = Values {
            objects: 300,
            architecture: 1_001,
        };
        let figures = Figures::read(&world, values, 0.7);
        // 1000 + 200 + 300 + trunc(1001 * 0.7) = 1500 + 700.
        assert_eq!(figures.net_worth, 2_200);
        assert_eq!(figures.funds, 1_000);
        assert_eq!(figures.today, [1; 8]);
        assert_eq!(figures.three_days, [3; 8]);
        assert_eq!(figures.days, 6);
        // The edit budget shows its funds; the net worth stays the
        // household's own.
        world.globals[32] = 1;
        let figures = Figures::read(&world, values, 0.7);
        assert_eq!(figures.funds, EDIT_FUNDS);
        assert_eq!(figures.net_worth, 2_200);
    }

    #[test]
    fn points_and_formats_read_as_the_original_scans_them() {
        assert_eq!(parse_point("(40;25)"), Some([40, 25]));
        assert_eq!(parse_point(" ( 7 ; -3 ) "), Some([7, -3]));
        assert_eq!(parse_point("40;25"), None);
        assert_eq!(parse_point("(x;1)"), None);
        assert_eq!(fill("A: %s", "$5"), "A: $5");
        assert_eq!(fill("%s and %s 100%%", "x"), "x and %s 100%");
        assert_eq!(fill("none", "x"), "none");
        let missing = Strings::default();
        assert_eq!(missing.point(0, ORIGIN), ORIGIN);
        let wild = Strings::from_entries(vec![
            "(40;2147483647)".into(),
            "(-1;5)".into(),
            "(4096;0)".into(),
        ]);
        assert_eq!(wild.point(0, ORIGIN), ORIGIN);
        assert_eq!(wild.point(1, MARGINS), MARGINS);
        assert_eq!(wild.point(2, ORIGIN), [4096, 0]);
        assert_eq!(missing.get(99), "");
        assert_eq!(missing.ok(), "OK");
    }

    #[test]
    fn fills_the_rows_in_the_tables_order_with_negated_money() {
        let art = clean_room_art();
        let dialog = BudgetDialog::new(&strings(), figures(), &art);
        assert_eq!(dialog.ok, "Done");
        assert_eq!(dialog.row_text(0), Some(("Head", "", "")));
        assert_eq!(dialog.row_text(1), Some(("", "Col A", "Col B")));
        // Section heads have labels and empty columns.
        assert_eq!(dialog.row_text(2), Some(("Line 0", "", "")));
        assert_eq!(dialog.row_text(6), Some(("Line 3", "", "")));
        assert_eq!(dialog.row_text(10), Some(("Line 7", "", "")));
        // Row 3 reads category 1, row 8 category 3, row 13 category 0;
        // each column is the value negated.
        assert_eq!(dialog.row_text(3), Some(("Line 1", "-$30", "-$10")));
        assert_eq!(dialog.row_text(8), Some(("Line 5", "-$9", "-$3")));
        assert_eq!(dialog.row_text(13), Some(("Line 10", "$150", "$50")));
        assert_eq!(dialog.rows[3].values, [-30, -10]);
        assert_eq!(dialog.rows[13].values, [150, 50]);
        // Row 15 sums all eight.
        assert_eq!(dialog.row_text(15), Some(("Line 11", "-$935", "$15")));
        assert_eq!(dialog.rows[15].values, [-935, 15]);
        // Blank spacers.
        for index in [5, 14, 16] {
            assert_eq!(dialog.row_text(index), Some(("", "", "")));
        }
        // Formats 30, 32, 34 go to rows 17, 19, 18.
        assert_eq!(dialog.row_text(17), Some(("Fmt0 $20,000 %", "", "")));
        assert_eq!(dialog.row_text(19), Some(("Fmt1 4 %", "", "")));
        assert_eq!(dialog.row_text(18), Some(("Fmt2 $123,456 %", "", "")));
        assert!(dialog.rows[17].centred && dialog.rows[0].centred);
        assert!(!dialog.rows[1].centred);
    }

    #[test]
    fn lays_out_rows_from_the_origin_and_centres_the_window_and_button() {
        let art = clean_room_art();
        let dialog = BudgetDialog::new(&strings(), figures(), &art);
        let mut label = 0;
        let mut columns = [0, 0];
        for (index, row) in dialog.rows.iter().enumerate() {
            if row.centred {
                continue;
            }
            let font = art.font(ROW_FONTS[index]).unwrap();
            label = label.max(font.box_width(&row.label) + INDENTS[index] * 12);
            columns[0] = columns[0].max(font.box_width(&row.columns[0]));
            columns[1] = columns[1].max(font.box_width(&row.columns[1]));
        }
        let row_width = label + columns[0] + columns[1] + 120;
        let heights: Vec<i32> = ROW_FONTS
            .iter()
            .map(|size| art.font(*size).unwrap().line_height)
            .collect();
        let rows_height: i32 = heights.iter().sum();
        let (width, height) = (40 + row_width + 40, 25 + rows_height + 100);
        let layout = dialog.layout(SIZE);
        let (x, y) = ((800 - width) / 2, (600 - height) / 2);
        assert_eq!(layout.panel, Rect::new(x, y, width, height));
        assert_eq!(
            layout.rows[0],
            Rect::new(x + 40, y + 25, row_width, heights[0])
        );
        assert_eq!(
            layout.rows[2],
            Rect::new(
                x + 40,
                y + 25 + heights[0] + heights[1],
                row_width,
                heights[2]
            )
        );
        // Without its art the button is a cell's size, centred in the
        // bottom margin.
        assert_eq!(
            layout.close,
            Rect::new(
                x + (width - 217) / 2,
                y + height - 100 + (100 - 52) / 2,
                217,
                52
            )
        );
    }

    #[test]
    fn a_kbudgetok_cell_sizes_the_button() {
        let mut art = clean_room_art();
        art.insert(BUTTON, numbered_sheet(4, 30, 20));
        let dialog = BudgetDialog::new(&strings(), figures(), &art);
        let layout = dialog.layout(SIZE);
        assert_eq!([layout.close.width, layout.close.height], [30, 20]);
        assert_eq!(
            layout.close.y,
            layout.panel.y + layout.panel.height - 100 + 40
        );
    }

    /// A sheet of `cells` cells `width` by `height`, cell `n` coloured
    /// `[n * 40 + 10, 0, 0]`.
    fn numbered_sheet(cells: u32, width: u32, height: u32) -> sims_formats::bitmap::Image {
        let mut rgba = Vec::new();
        for _ in 0..height {
            for x in 0..width * cells {
                rgba.extend([(x / width) as u8 * 40 + 10, 0, 0, 255]);
            }
        }
        sims_formats::bitmap::Image {
            width: width * cells,
            height,
            rgba,
        }
    }

    #[test]
    fn only_a_press_and_release_on_ok_closes_and_the_button_lights() {
        let mut art = clean_room_art();
        art.insert(BUTTON, numbered_sheet(4, 30, 20));
        let mut dialog = BudgetDialog::new(&strings(), figures(), &art);
        let layout = dialog.layout(SIZE);
        let on = [layout.close.x + 3, layout.close.y + 3];
        let row = [layout.rows[3].x + 3, layout.rows[3].y + 3];
        let outside = [2, 2];
        // A press off the button does nothing and releases nothing.
        for point in [row, outside] {
            assert!(!dialog.press(point, SIZE));
            assert!(!dialog.take_click());
            assert!(!dialog.release(Some(point), SIZE));
        }
        // Hover lights it.
        assert_eq!(dialog.cell(&layout), (0, LABEL));
        assert!(dialog.drag(on, SIZE));
        assert_eq!(dialog.cell(&layout), (2, BUTTON_HOVER));
        // Pressed: cell 1 and a click; dragged off, normal; released off,
        // no close.
        assert!(dialog.press(on, SIZE));
        assert!(dialog.take_click());
        assert!(!dialog.take_click());
        assert_eq!(dialog.cell(&layout), (1, BUTTON_SELECTED));
        assert!(dialog.drag(outside, SIZE));
        assert_eq!(dialog.cell(&layout), (0, LABEL));
        assert!(!dialog.release(Some(outside), SIZE));
        // Released on it after a press on it: closes.
        dialog.press(on, SIZE);
        assert!(dialog.release(Some(on), SIZE));
        // A release with no press before it does not.
        assert!(!dialog.release(Some(on), SIZE));
        assert!(dialog.leave());
        assert!(!dialog.leave());
    }

    #[test]
    fn draws_columns_below_zero_in_red_and_the_rest_in_the_label_colour() {
        let mut art = clean_room_art();
        art.insert(BUTTON, numbered_sheet(4, 30, 20));
        let dialog = BudgetDialog::new(&strings(), figures(), &art);
        let mut frame = Frame::new(800, 600, [1, 2, 3]);
        dialog.draw(&mut frame, &art);
        let layout = dialog.layout(SIZE);
        let colours_in = |rect: Rect| -> Vec<[u8; 3]> {
            let mut seen = Vec::new();
            for y in rect.y..rect.y + rect.height {
                for x in rect.x..rect.x + rect.width {
                    let pixel = frame.pixel(x, y).unwrap();
                    if !seen.contains(&pixel) {
                        seen.push(pixel);
                    }
                }
            }
            seen
        };
        let [label, first, _] = dialog.metrics.widest;
        let column = |index: usize, column: usize| {
            let rect = layout.rows[index];
            let x = rect.x + label + if column == 0 { 60 } else { first + 90 };
            Rect::new(x, rect.y, 30, rect.height)
        };
        // Row 3 spends (negative, red); row 13 earns (label colour).
        assert!(colours_in(column(3, 0)).contains(&NEGATIVE));
        assert!(!colours_in(column(3, 0)).contains(&LABEL));
        assert!(colours_in(column(13, 1)).contains(&LABEL));
        assert!(!colours_in(column(13, 1)).contains(&NEGATIVE));
        // The frame covers the window, and the button's normal cell is
        // drawn.
        let sheet = art.image(dialog::BACKGROUND).unwrap();
        let mut framed = Frame::new(800, 600, [1, 2, 3]);
        dialog::draw_nine_slice(&mut framed, sheet, layout.panel);
        assert_eq!(
            frame.pixel(layout.panel.x, layout.panel.y),
            framed.pixel(layout.panel.x, layout.panel.y)
        );
        assert_eq!(
            frame.pixel(layout.close.x, layout.close.y + layout.close.height - 1),
            Some([10, 0, 0])
        );
        // Outside the window nothing changes.
        assert_eq!(frame.pixel(0, 0), Some([1, 2, 3]));
    }
}
