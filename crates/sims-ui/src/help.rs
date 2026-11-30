//! The Help Topics dialog (`Command::OpenHelp`), drawn the way the original
//! draws it, with topic text read from the player's install.
//!
//! The layout is the original's (`Init` at 0x50e9b8, draw at 0x50eee4,
//! messages at 0x50ef57), read from the exe and checked against a
//! screenshot of the original at 800 by 600;
//! `docs/decisions/20261129-help-system-dialog.md` says what is read and
//! what is measured.

use crate::art::Art;
use crate::dialog::{self, BUTTON_HOVER, BUTTON_SELECTED, BUTTON_SIZE};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::hud::LABEL;
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::{iff::Iff, strings::StringTable};

/// `WinScrol.bmp` (CtrlMgr's scrollbar slot): twelve 17×20 cells, six for
/// a horizontal bar and six for a vertical one, each set holding up, up
/// pressed, thumb, track, down and down pressed. The cell is the sheet's
/// width over 12, and a vertical bar draws from the second set (0x5f729f
/// moves the cell rect on by 6 cells, `0x5f7331..0x5f733c`), whose arrows'
/// top corners blend into the track.
pub const SCROLLBAR: i32 = 21;
/// The art the dialog draws with beyond [`dialog::RESOURCES`]; optional, as
/// a missing scrollbar sheet only leaves the scrollbars undrawn.
pub const RESOURCES: [i32; 1] = [SCROLLBAR];

/// The topic titles and articles, in pairs (`STR#` 0xa6 in `UIText.iff`).
const TOPICS_TABLE: u16 = 166;
/// The list's font (`[0x6f2af4]`, passed by the caller at 0x53aaad).
const LIST_FONT: u8 = 12;
/// The article's font: the text pane's default (measured: 21-pixel lines).
const ARTICLE_FONT: u8 = 11;
/// Rows the list shows (`+0xe8 = 12` at 0x50ebb1).
const ROWS: i32 = 12;
/// A row is the list font's line height plus 3 (0x5f5091).
const ROW_GAP: i32 = 3;
/// The space around and between the panes (`[0x6f36c4]`, `[0x6f36d0]`,
/// `[0x6f36d4]`, and the 0x14 added at 0x50edd2..0x50ee11).
const MARGIN: i32 = 20;
/// The article pane's width (`[0x6f36b8]`).
const ARTICLE_WIDTH: i32 = 340;
/// The list is its widest title plus 25 (0x4ec07f).
const LIST_SLACK: i32 = 25;
/// Where the list's scrollbar starts from the pane's right edge: a
/// `WinScrol` cell's height (0x5f683e is placed at `list.width - bitmap
/// height`, `0x5f5160..0x5f5176`).
const BAR_WIDTH: i32 = 20;
/// The scrollbar's own width, which is a `WinScrol` cell's (`0x5f732c`
/// sets a vertical bar's width to it): what it draws and what takes a
/// press.
const BAR_CELL_WIDTH: i32 = 17;
/// The first of the vertical bar's cells in `WinScrol` ([`SCROLLBAR`]).
const VERTICAL_CELLS: i32 = 6;
/// The height of an arrow and of the thumb.
const BAR_CELL: i32 = 20;
/// Where a row's title is drawn inside the row (measured).
const ROW_TEXT: [i32; 2] = [0, 0];
/// Where the article's first line is drawn inside its pane (measured).
const ARTICLE_TEXT: [i32; 2] = [2, 2];
/// The frame's fill when no `PopupInfoTiles` sheet is loaded.
const FALLBACK_FILL: [u8; 3] = [0, 0, 82];
const FALLBACK_EDGE: [u8; 3] = [123, 134, 189];
const FALLBACK_TRACK: [u8; 3] = [41, 57, 115];
const EMPTY: &str = "Help topics are unavailable in this installation.";
const OK: &str = "OK";

#[derive(Debug, PartialEq, Eq)]
pub struct Topic {
    pub title: String,
    pub body: String,
}

impl Topic {
    pub fn load(install: &Install, language: u8) -> Result<Vec<Self>> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        Self::from_iff_bytes(std::fs::read(path).map_err(Error::Io)?, language)
    }

    fn from_iff_bytes(bytes: Vec<u8>, language: u8) -> Result<Vec<Self>> {
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let Some(chunk) = iff.get(b"STR#", TOPICS_TABLE) else {
            return Ok(Vec::new());
        };
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .map_err(Error::Format)?;
        // `StringTable::get` in one pass: the `index`th entry in
        // `language`, else the `index`th in English.
        let in_language = |wanted: u8| -> Vec<&str> {
            table
                .entries
                .iter()
                .filter(|entry| entry.language == wanted)
                .map(|entry| entry.text.as_str())
                .collect()
        };
        let (local, english) = (in_language(language), in_language(1));
        let get = |index: usize| local.get(index).or_else(|| english.get(index)).copied();
        let mut topics = Vec::new();
        for index in (0..table.entries.len()).step_by(2) {
            let Some((title, body)) = get(index).zip(get(index + 1)) else {
                break;
            };
            if !title.trim().is_empty() {
                topics.push(Self {
                    title: title.trim().to_owned(),
                    body: body.replace("\r\n", "\n").replace('\r', "\n"),
                });
            }
        }
        Ok(topics)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Topics,
    Article,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    Close,
    /// A held scrollbar arrow: its pane and direction.
    Arrow(Pane, i32),
    /// A held scrollbar track: its pane, and -1 above the thumb or 1 below.
    Page(Pane, i32),
    /// A held thumb: its pane, and the pointer's y, the pane's offset and
    /// the thumb's place on its track when it was pressed.
    Thumb(Pane, i32, i32, i32),
}

/// The dialog's rectangles at a screen size.
#[derive(Debug)]
pub struct Layout {
    /// The whole window, centred on the screen.
    pub panel: Rect,
    /// The topic list, its scrollbar at its right edge.
    pub topics: Rect,
    /// The article pane.
    pub article: Rect,
    /// The OK button.
    pub close: Rect,
}

/// What the layout takes from the fonts and topics, measured once.
#[derive(Debug, Clone, Copy)]
struct Metrics {
    list_width: i32,
    row_height: i32,
    line_height: i32,
}

impl Metrics {
    fn new(topics: &[Topic], art: &Art) -> Self {
        let list = art.font(LIST_FONT);
        let widest = list.map_or(0, |font| {
            topics
                .iter()
                .map(|topic| font.box_width(&topic.title))
                .max()
                .unwrap_or(0)
        });
        Self {
            list_width: widest.saturating_add(LIST_SLACK).min(400),
            row_height: list.map_or(23, |font| font.line_height).max(1) + ROW_GAP,
            line_height: art
                .font(ARTICLE_FONT)
                .map_or(21, |font| font.line_height)
                .max(1),
        }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            list_width: LIST_SLACK,
            row_height: 23 + ROW_GAP,
            line_height: 21,
        }
    }
}

impl Layout {
    /// 0x50ebdf..0x50ee6e: the list at (20, 20), the article 20 to its
    /// right and as tall, the window 20 past the article and two button
    /// heights below the list, the button centred half a button height
    /// under the list, and the window centred on the screen.
    fn new(metrics: Metrics, [width, height]: [i32; 2]) -> Self {
        let list_height = metrics.row_height * ROWS;
        let panel_width = metrics.list_width + ARTICLE_WIDTH + MARGIN * 3;
        let panel_height = MARGIN + list_height + BUTTON_SIZE[1] * 2;
        let x = (width - panel_width).div_euclid(2);
        let y = (height - panel_height).div_euclid(2);
        Self {
            panel: Rect::new(x, y, panel_width, panel_height),
            topics: Rect::new(x + MARGIN, y + MARGIN, metrics.list_width, list_height),
            article: Rect::new(
                x + MARGIN * 2 + metrics.list_width,
                y + MARGIN,
                ARTICLE_WIDTH,
                list_height,
            ),
            close: Rect::new(
                x + (panel_width - BUTTON_SIZE[0]).div_euclid(2),
                y + MARGIN + list_height + BUTTON_SIZE[1] / 2,
                BUTTON_SIZE[0],
                BUTTON_SIZE[1],
            ),
        }
    }
}

/// A scrollbar's parts: arrows at its ends, a fixed-size thumb travelling
/// the track between them.
#[derive(Debug, Clone, Copy)]
struct Scrollbar {
    up: Rect,
    down: Rect,
    track: Rect,
    thumb: Rect,
}

impl Scrollbar {
    fn new(pane: Rect, offset: i32, max: i32) -> Option<Self> {
        if pane.width < BAR_WIDTH || pane.height < BAR_CELL * 3 {
            return None;
        }
        let x = pane.x + pane.width - BAR_WIDTH;
        let track = Rect::new(
            x,
            pane.y + BAR_CELL,
            BAR_CELL_WIDTH,
            pane.height - BAR_CELL * 2,
        );
        let travel = track.height - BAR_CELL;
        let thumb_y = if max > 0 {
            let moved = i64::from(travel) * i64::from(offset.clamp(0, max)) / i64::from(max);
            track.y + i32::try_from(moved).unwrap_or(travel)
        } else {
            track.y
        };
        Some(Self {
            up: Rect::new(x, pane.y, BAR_CELL_WIDTH, BAR_CELL),
            down: Rect::new(x, track.y + track.height, BAR_CELL_WIDTH, BAR_CELL),
            track,
            thumb: Rect::new(x, thumb_y, BAR_CELL_WIDTH, BAR_CELL),
        })
    }

    /// Draws the bar as `0x5f68d2` does a vertical one: the up arrow, the
    /// track's cell repeated down to the down arrow, the down arrow, then
    /// the thumb, each from the vertical set of cells.
    fn draw(self, frame: &mut Frame, art: &Art, held: Option<i32>) {
        let width = BAR_CELL_WIDTH as u32;
        let Some(sheet) = art
            .image(SCROLLBAR)
            .filter(|sheet| sheet.width / 12 == width && sheet.height >= BAR_CELL as u32)
        else {
            // Without the sheet the parts are still drawn, flat, so what
            // takes a press can be seen.
            frame.fill(
                Rect::new(self.track.x, self.track.y, 17, self.track.height),
                FALLBACK_TRACK,
            );
            for (part, pressed) in [
                (self.up, held == Some(-1)),
                (self.down, held == Some(1)),
                (self.thumb, false),
            ] {
                let rgb = if pressed {
                    BUTTON_SELECTED
                } else {
                    FALLBACK_EDGE
                };
                frame.fill(Rect::new(part.x, part.y, 17, part.height), rgb);
            }
            return;
        };
        let cell = |n: i32| {
            Rect::new(
                BAR_CELL_WIDTH * (VERTICAL_CELLS + n),
                0,
                BAR_CELL_WIDTH,
                BAR_CELL,
            )
        };
        let up = if held == Some(-1) { 1 } else { 0 };
        frame.draw(sheet, cell(up), [self.up.x, self.up.y]);
        // The track's cell repeats from the top of the track.
        let mut y = self.track.y;
        while y < self.track.y + self.track.height {
            let rows = (self.track.y + self.track.height - y).min(BAR_CELL);
            let mut source = cell(3);
            source.height = rows;
            frame.draw(sheet, source, [self.track.x, y]);
            y += BAR_CELL;
        }
        let down = if held == Some(1) { 5 } else { 4 };
        frame.draw(sheet, cell(down), [self.down.x, self.down.y]);
        frame.draw(sheet, cell(2), [self.thumb.x, self.thumb.y]);
    }
}

#[derive(Debug, Default)]
pub struct HelpDialog {
    topics: Vec<Topic>,
    ok: String,
    metrics: Metrics,
    selected: usize,
    first_topic: i32,
    first_line: i32,
    lines: Vec<String>,
    wrapped: Option<(usize, bool)>,
    capture: Option<Capture>,
    pointer: Option<[i32; 2]>,
    open: bool,
    /// The held arrow's or track's stopwatch (scrollbar `+0x130`): the time
    /// of its last step. A press leaves it unset for the next
    /// [`HelpDialog::tick`] to start, since the clock before the press can
    /// be an idle wakeup's, long stale.
    stepped_us: Option<u64>,
    /// A press landed on a row or the OK button since the last
    /// [`HelpDialog::take_click`].
    clicked: bool,
}

/// How long a held scrollbar arrow or track waits, strictly longer, before
/// stepping again (0x5f6dc8 compares the stopwatch against 0xc8 ms).
pub const REPEAT_US: u64 = 200_000;

impl HelpDialog {
    /// A dialog listing `topics`, measured with `art`'s fonts, its button
    /// reading `ok` (the standard OK label, `0x5e5214(3)`), or "OK" if none.
    pub fn new(topics: Vec<Topic>, ok: Option<&str>, art: &Art) -> Self {
        Self {
            metrics: Metrics::new(&topics, art),
            topics,
            ok: ok.unwrap_or(OK).to_owned(),
            ..Self::default()
        }
    }

    pub fn topics(&self) -> &[Topic] {
        &self.topics
    }

    pub fn selected(&self) -> Option<usize> {
        (!self.topics.is_empty()).then_some(self.selected)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the dialog on the topic selected when it last closed. The
    /// original builds a new list each time (0x53aaf4: `[panel + 0x1f0]`
    /// back into 0x5f579e), so the list starts at its top and scrolls only
    /// as far as showing that topic takes, and the article starts at its top.
    pub fn open(&mut self) {
        self.open = true;
        let selected = i32::try_from(self.selected).unwrap_or(i32::MAX);
        self.first_topic = (selected - ROWS + 1).max(0);
        self.first_line = 0;
        self.capture = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.capture = None;
        self.pointer = None;
    }

    pub fn layout(&self, size: [i32; 2]) -> Layout {
        Layout::new(self.metrics, size)
    }

    /// Rewraps the selected article when it or the art changed.
    fn sync(&mut self, layout: &Layout, art: &Art) {
        let fonts = art.font(ARTICLE_FONT).is_some();
        if self.wrapped != Some((self.selected, fonts)) {
            self.lines = art.font(ARTICLE_FONT).map_or_else(Vec::new, |font| {
                let text = self
                    .topics
                    .get(self.selected)
                    .map_or(EMPTY, |topic| &topic.body);
                let page = Self::page(Pane::Article, layout, self.metrics) as usize;
                let lines = wrap(font, text, text_width(false));
                if lines.len() > page {
                    wrap(font, text, text_width(true))
                } else {
                    lines
                }
            });
            self.wrapped = Some((self.selected, fonts));
        }
        self.scroll(Pane::Topics, 0, layout);
        self.scroll(Pane::Article, 0, layout);
    }

    fn page(pane: Pane, layout: &Layout, metrics: Metrics) -> i32 {
        match pane {
            Pane::Topics => ROWS,
            Pane::Article => (layout.article.height - ARTICLE_TEXT[1]) / metrics.line_height,
        }
        .max(1)
    }

    fn max_scroll(&self, pane: Pane, layout: &Layout) -> i32 {
        let len = match pane {
            Pane::Topics => self.topics.len(),
            Pane::Article => self.lines.len(),
        };
        let len = i32::try_from(len).unwrap_or(i32::MAX);
        (len - Self::page(pane, layout, self.metrics)).max(0)
    }

    fn offset(&mut self, pane: Pane) -> &mut i32 {
        match pane {
            Pane::Topics => &mut self.first_topic,
            Pane::Article => &mut self.first_line,
        }
    }

    fn scroll(&mut self, pane: Pane, delta: i32, layout: &Layout) -> bool {
        let max = self.max_scroll(pane, layout);
        let offset = self.offset(pane);
        let next = offset.saturating_add(delta).clamp(0, max);
        next != std::mem::replace(offset, next)
    }

    /// A pane shows its scrollbar only when it holds more than it shows:
    /// the list hides its bar with 12 topics or fewer (`0x5f5188..0x5f520a`,
    /// and again on each insert and removal), and the article shows one
    /// only when its text runs past the pane.
    fn bar(&self, pane: Pane, layout: &Layout) -> Option<Scrollbar> {
        let max = self.max_scroll(pane, layout);
        if max <= 0 {
            return None;
        }
        match pane {
            Pane::Topics => Scrollbar::new(layout.topics, self.first_topic, max),
            Pane::Article => Scrollbar::new(layout.article, self.first_line, max),
        }
    }

    /// Selecting a row shows its article from the top (0x50ef57, message
    /// 0x15), scrolling the list just far enough to show it (0x5f57f9).
    fn select(&mut self, index: usize) -> bool {
        if index >= self.topics.len() || index == self.selected {
            return false;
        }
        self.selected = index;
        self.first_line = 0;
        self.wrapped = None;
        self.drop_thumb(Pane::Topics);
        self.drop_thumb(Pane::Article);
        let index = i32::try_from(index).unwrap_or(i32::MAX);
        self.first_topic = self.first_topic.clamp((index - ROWS + 1).max(0), index);
        true
    }

    fn row_at(&self, [x, y]: [i32; 2], layout: &Layout) -> Option<usize> {
        let list = layout.topics;
        if !(list.contains(x, y) && x < list.x + list.width - BAR_WIDTH) {
            return None;
        }
        let row = (y - list.y) / self.metrics.row_height;
        let index = usize::try_from(self.first_topic + row).ok()?;
        (row < ROWS && index < self.topics.len()).then_some(index)
    }

    pub fn key(&mut self, key: Key, size: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(size);
        self.sync(&layout, art);
        let page = Self::page(Pane::Article, &layout, self.metrics);
        match key {
            Key::Up => self.select(self.selected.saturating_sub(1)),
            Key::Down => self.select(self.selected.saturating_add(1)),
            Key::PageUp => self.scroll_by_hand(Pane::Article, -page, &layout),
            Key::PageDown => self.scroll_by_hand(Pane::Article, page, &layout),
        }
    }

    /// Scrolls `pane` by a key or the wheel, letting go of its thumb.
    fn scroll_by_hand(&mut self, pane: Pane, delta: i32, layout: &Layout) -> bool {
        let moved = self.scroll(pane, delta, layout);
        if moved {
            self.drop_thumb(pane);
        }
        moved
    }

    pub fn wheel(
        &mut self,
        delta: i32,
        point: Option<[i32; 2]>,
        size: [i32; 2],
        art: &Art,
    ) -> bool {
        let layout = self.layout(size);
        self.sync(&layout, art);
        let pane = if point.is_some_and(|[x, y]| layout.topics.contains(x, y)) {
            Pane::Topics
        } else {
            Pane::Article
        };
        self.scroll_by_hand(pane, delta, &layout)
    }

    /// A mouse-down at `point`. The OK button and the rows are the generic
    /// button (0x5e4478), whose press sounds the interface click (mask 9,
    /// event 1, 0x5e4855); see [`HelpDialog::take_click`]. The scrollbars
    /// (0x5f6eb1) are silent: an arrow or the track steps once here, then
    /// again on [`HelpDialog::tick`] while it is held. Returns whether the
    /// dialog changed.
    pub fn press(&mut self, point: [i32; 2], size: [i32; 2], art: &Art) -> bool {
        let [x, y] = point;
        let layout = self.layout(size);
        self.sync(&layout, art);
        self.pointer = Some(point);
        self.capture = None;
        if layout.close.contains(x, y) {
            self.capture = Some(Capture::Close);
            self.clicked = true;
            return true;
        }
        for pane in [Pane::Topics, Pane::Article] {
            let Some(bar) = self.bar(pane, &layout) else {
                continue;
            };
            if bar.thumb.contains(x, y) {
                let offset = *self.offset(pane);
                let pixel = bar.thumb.y - bar.track.y;
                self.capture = Some(Capture::Thumb(pane, y, offset, pixel));
                return true;
            }
            let page = Self::page(pane, &layout, self.metrics);
            let (capture, delta) = if bar.up.contains(x, y) {
                (Capture::Arrow(pane, -1), -1)
            } else if bar.down.contains(x, y) {
                (Capture::Arrow(pane, 1), 1)
            } else if bar.track.contains(x, y) {
                if y < bar.thumb.y {
                    (Capture::Page(pane, -1), -page)
                } else {
                    (Capture::Page(pane, 1), page)
                }
            } else {
                continue;
            };
            self.capture = Some(capture);
            self.stepped_us = None;
            self.scroll(pane, delta, &layout);
            return true;
        }
        let row = self.row_at(point, &layout);
        self.clicked |= row.is_some();
        row.is_some_and(|index| self.select(index))
    }

    /// Whether a press sounded the interface click since the last call.
    pub fn take_click(&mut self) -> bool {
        std::mem::take(&mut self.clicked)
    }

    /// The frame's clock, `now_us` in microseconds. A held arrow or track
    /// steps again once its stopwatch is past [`REPEAT_US`] while the
    /// pointer is on the part that was pressed, and the stopwatch restarts
    /// (0x5f6dc8); off that part it waits (0x5f6fd5), and steps as soon as
    /// the pointer is back. A track stops once the thumb reaches the
    /// pointer. Returns whether the dialog changed.
    pub fn tick(&mut self, now_us: u64, size: [i32; 2], art: &Art) -> bool {
        if !matches!(self.capture, Some(Capture::Arrow(..) | Capture::Page(..))) {
            return false;
        }
        let stepped = *self.stepped_us.get_or_insert(now_us);
        if now_us.saturating_sub(stepped) <= REPEAT_US {
            return false;
        }
        let layout = self.layout(size);
        self.sync(&layout, art);
        let Some((pane, delta)) = self.held_step(&layout) else {
            return false;
        };
        self.stepped_us = Some(now_us);
        self.scroll(pane, delta, &layout)
    }

    /// Microseconds from `now_us` until a held arrow or track steps again
    /// (0 while its press still needs a [`HelpDialog::tick`] to start the
    /// stopwatch), or `None` when nothing would: no part held, or the
    /// pointer off it.
    pub fn next_step_us(&self, now_us: u64, size: [i32; 2]) -> Option<u64> {
        self.held_step(&self.layout(size))?;
        let Some(stepped) = self.stepped_us else {
            return Some(0);
        };
        Some((REPEAT_US + 1).saturating_sub(now_us.saturating_sub(stepped)))
    }

    /// The step of the held arrow or track while the pointer is on it.
    fn held_step(&self, layout: &Layout) -> Option<(Pane, i32)> {
        let [x, y] = self.pointer?;
        let (pane, delta, on) = match self.capture? {
            Capture::Arrow(pane, direction) => {
                let bar = self.bar(pane, layout)?;
                let arrow = if direction < 0 { bar.up } else { bar.down };
                (pane, direction, arrow.contains(x, y))
            }
            Capture::Page(pane, direction) => {
                let bar = self.bar(pane, layout)?;
                let side = if direction < 0 {
                    y < bar.thumb.y
                } else {
                    y >= bar.thumb.y + bar.thumb.height
                };
                let page = Self::page(pane, layout, self.metrics);
                (pane, direction * page, bar.track.contains(x, y) && side)
            }
            Capture::Close | Capture::Thumb(..) => return None,
        };
        on.then_some((pane, delta))
    }

    /// Moves the pointer: drags a held thumb, and updates the hover colours.
    /// Returns whether the dialog changed.
    pub fn drag(&mut self, point: [i32; 2], size: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(size);
        self.sync(&layout, art);
        let before = self.lit(&layout);
        self.pointer = Some(point);
        let hover = before != self.lit(&layout);
        let Some(Capture::Thumb(pane, pressed_y, pressed_offset, pressed_pixel)) = self.capture
        else {
            return hover;
        };
        let Some(bar) = self.bar(pane, &layout) else {
            return hover;
        };
        let travel = i64::from(bar.track.height - bar.thumb.height);
        if travel <= 0 {
            return hover;
        }
        // The thumb follows the pointer's vertical movement since the
        // press, and its place on the track picks the offset, so the
        // track's ends are the pane's ends. Back at the press's height, the
        // offset is the one it had then, so a sideways move scrolls nothing.
        let max = i64::from(self.max_scroll(pane, &layout));
        let moved = i64::from(point[1]) - i64::from(pressed_y);
        let next = if moved == 0 {
            i64::from(pressed_offset)
        } else {
            let pixel = (i64::from(pressed_pixel) + moved).clamp(0, travel);
            (pixel * max + travel / 2) / travel
        };
        let next = i32::try_from(next.clamp(0, max)).unwrap_or(0);
        (next != std::mem::replace(self.offset(pane), next)) || hover
    }

    /// Everything the pointer changes the look of: what it lights, and
    /// which held arrow shows pressed.
    fn lit(&self, layout: &Layout) -> (Option<Option<usize>>, [Option<i32>; 2]) {
        (
            self.hovered(layout),
            [Pane::Topics, Pane::Article].map(|pane| self.held_arrow(pane, layout)),
        )
    }

    /// The held arrow of `pane`'s scrollbar, while the pointer is on it.
    fn held_arrow(&self, pane: Pane, layout: &Layout) -> Option<i32> {
        let Some(Capture::Arrow(held, direction)) = self.capture else {
            return None;
        };
        let bar = self.bar(pane, layout).filter(|_| held == pane)?;
        let arrow = if direction < 0 { bar.up } else { bar.down };
        let [x, y] = self.pointer?;
        arrow.contains(x, y).then_some(direction)
    }

    /// Lets go of a held thumb of `pane` when something else moved its
    /// pane, so the drag does not carry the old offset back.
    fn drop_thumb(&mut self, pane: Pane) {
        if matches!(self.capture, Some(Capture::Thumb(held, ..)) if held == pane) {
            self.capture = None;
        }
    }

    /// What the pointer lights: the OK button (`Some(None)`), a row, or
    /// nothing.
    fn hovered(&self, layout: &Layout) -> Option<Option<usize>> {
        let point = self.pointer?;
        if layout.close.contains(point[0], point[1]) {
            return Some(None);
        }
        self.row_at(point, layout).map(Some)
    }

    /// The pointer left the window: nothing is lit, and a held OK shows
    /// unpressed until the pointer comes back. A capture lasts until the
    /// release. Returns whether the dialog changed.
    pub fn leave(&mut self) -> bool {
        self.pointer.take().is_some()
    }

    /// Ends pointer capture. Returns true for a click on the confirmation button.
    pub fn release(&mut self, point: Option<[i32; 2]>, size: [i32; 2]) -> bool {
        self.pointer = point;
        matches!(self.capture.take(), Some(Capture::Close))
            && point.is_some_and(|[x, y]| self.layout(size).close.contains(x, y))
    }

    /// 0x50eee4: the frame, then the controls over it. The game under the
    /// dialog is left as it is.
    pub fn draw(&mut self, frame: &mut Frame, art: &Art) {
        let layout = self.layout([frame.width() as i32, frame.height() as i32]);
        self.sync(&layout, art);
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
        let hovered = self.hovered(&layout);
        if let Some(font) = art.font(LIST_FONT) {
            self.draw_rows(frame, font, &layout, hovered.flatten());
        }
        if let Some(font) = art.font(ARTICLE_FONT) {
            let x = layout.article.x + ARTICLE_TEXT[0];
            let top = layout.article.y + ARTICLE_TEXT[1];
            let page = Self::page(Pane::Article, &layout, self.metrics);
            let skip = usize::try_from(self.first_line).unwrap_or(0);
            for (row, line) in self.lines.iter().skip(skip).take(page as usize).enumerate() {
                let y = top + row as i32 * self.metrics.line_height;
                font.draw(frame, line, [x, y], LABEL);
            }
        }
        for pane in [Pane::Topics, Pane::Article] {
            if let Some(bar) = self.bar(pane, &layout) {
                bar.draw(frame, art, self.held_arrow(pane, &layout));
            }
        }
        let inside = self
            .pointer
            .is_some_and(|[x, y]| layout.close.contains(x, y));
        let (cell, rgb) = match (self.capture == Some(Capture::Close), inside) {
            (true, true) => (1, BUTTON_SELECTED),
            (false, true) => (2, BUTTON_HOVER),
            _ => (0, LABEL),
        };
        if art.image(dialog::BUTTON).is_none() {
            let Rect {
                x,
                y,
                width,
                height,
            } = layout.close;
            frame.fill(layout.close, FALLBACK_EDGE);
            frame.fill(
                Rect::new(x + 2, y + 2, width - 4, height - 4),
                FALLBACK_TRACK,
            );
        }
        dialog::draw_button(frame, art, layout.close, &self.ok, cell, rgb);
    }

    /// The rows are text-only buttons (0x5e3844) as wide as the list less
    /// its scrollbar: the selected one in cyan, the one under the pointer
    /// in white, the rest in the label colour.
    fn draw_rows(&self, frame: &mut Frame, font: &Font, layout: &Layout, hovered: Option<usize>) {
        let list = layout.topics;
        let width = list.width - BAR_WIDTH;
        let skip = usize::try_from(self.first_topic).unwrap_or(0);
        for (row, topic) in self
            .topics
            .iter()
            .enumerate()
            .skip(skip)
            .take(ROWS as usize)
        {
            let top = list.y + (row - skip) as i32 * self.metrics.row_height;
            let rgb = if row == self.selected {
                BUTTON_SELECTED
            } else if hovered == Some(row) {
                BUTTON_HOVER
            } else {
                LABEL
            };
            draw_clipped(
                frame,
                font,
                &topic.title,
                [list.x + ROW_TEXT[0], top + ROW_TEXT[1]],
                width,
                rgb,
            );
        }
    }
}

/// The article's wrap width: the pane less its inset on both sides, and
/// less its scrollbar when it has one.
fn text_width(scrolls: bool) -> i32 {
    ARTICLE_WIDTH - ARTICLE_TEXT[0] * 2 - if scrolls { BAR_WIDTH } else { 0 }
}

fn wrap(font: &Font, text: &str, width: i32) -> Vec<String> {
    font.break_lines(text, width)
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

/// Draws `text`, cut short at the last character that fits in `width`.
fn draw_clipped(
    frame: &mut Frame,
    font: &Font,
    text: &str,
    at: [i32; 2],
    width: i32,
    rgb: [u8; 3],
) {
    if width <= 0 {
        return;
    }
    let mut end = 0;
    let mut used = 0i32;
    let mut buffer = [0; 4];
    for (i, ch) in text.char_indices() {
        used = used.saturating_add(font.width(ch.encode_utf8(&mut buffer)));
        if used > width {
            break;
        }
        end = i + ch.len_utf8();
    }
    font.draw(frame, &text[..end], at, rgb);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::iff::{self, ChunkData};

    const SIZE: [i32; 2] = [800, 600];

    fn point(rect: Rect) -> [i32; 2] {
        [rect.x + rect.width / 2, rect.y + rect.height / 2]
    }

    fn dialog(topics: usize, art: &Art) -> HelpDialog {
        HelpDialog::new(
            (0..topics)
                .map(|i| Topic {
                    title: format!("Entry {i}"),
                    body: "A short sentence repeated to make a long article. ".repeat(80),
                })
                .collect(),
            None,
            art,
        )
    }

    #[test]
    fn loads_ordered_pairs_with_language_fallback_and_normalizes_newlines() {
        let entries: [(u8, &str); 7] = [
            (1, "First entry"),
            (1, "Line one\r\nLine two\rLine three"),
            (1, "Second entry"),
            (1, "Second article"),
            (1, "Incomplete pair"),
            (3, "Local heading"),
            (3, "Local article"),
        ];
        let mut data = vec![0xfd, 0xff, entries.len() as u8, 0];
        for (language, text) in entries {
            data.push(language);
            data.extend(text.bytes());
            data.extend([0, 0]);
        }
        let bytes = iff::write(&[ChunkData {
            tag: *b"STR#",
            id: TOPICS_TABLE,
            flags: 0x10,
            label: String::new(),
            data,
        }])
        .unwrap();
        let english = Topic::from_iff_bytes(bytes.clone(), 1).unwrap();
        assert_eq!(english[0].body, "Line one\nLine two\nLine three");
        let localized = Topic::from_iff_bytes(bytes, 3).unwrap();
        assert_eq!(localized.len(), 2);
        assert_eq!(localized[0].title, "Local heading");
        assert_eq!(localized[0].body, "Local article");
        assert_eq!(localized[1], english[1]);
        assert!(
            Topic::from_iff_bytes(iff::write(&[]).unwrap(), 1)
                .unwrap()
                .is_empty()
        );
        assert!(Topic::from_iff_bytes(Vec::new(), 1).is_err());
    }

    #[test]
    fn lays_out_from_the_list_font_and_centres_on_the_screen() {
        let art = Art::clean_room_procedural();
        let dialog = dialog(3, &art);
        let font = art.font(LIST_FONT).unwrap();
        let list_width = font.box_width("Entry 0") + LIST_SLACK;
        let rows = (font.line_height + ROW_GAP) * ROWS;
        let layout = dialog.layout(SIZE);
        let (width, height) = (list_width + 400, rows + 86);
        assert_eq!(
            layout.panel,
            Rect::new((800 - width) / 2, (600 - height) / 2, width, height)
        );
        let Rect { x, y, .. } = layout.panel;
        assert_eq!(layout.topics, Rect::new(x + 20, y + 20, list_width, rows));
        assert_eq!(
            layout.article,
            Rect::new(x + 40 + list_width, y + 20, 340, rows)
        );
        assert_eq!(
            layout.close,
            Rect::new(x + (width - 100) / 2, y + 20 + rows + 16, 100, 33)
        );
    }

    #[test]
    fn wraps_articles_and_scrolls_each_pane_independently() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(50, &art);
        dialog.open();
        assert_eq!(dialog.selected(), Some(0));
        let layout = dialog.layout(SIZE);
        assert!(dialog.key(Key::PageDown, SIZE, &art));
        let page = HelpDialog::page(Pane::Article, &layout, dialog.metrics);
        assert_eq!(dialog.first_line, page);
        let font = art.font(ARTICLE_FONT).unwrap();
        assert!(
            dialog
                .lines
                .iter()
                .all(|line| font.width(line) <= text_width(true))
        );
        assert!(dialog.key(Key::PageUp, SIZE, &art));
        assert_eq!(dialog.first_line, 0);
        assert!(dialog.wheel(3, Some(point(layout.topics)), SIZE, &art));
        assert_eq!(dialog.first_topic, 3);
        assert_eq!(dialog.first_line, 0);
        assert_eq!(dialog.selected(), Some(0));
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        assert!(dialog.press(point(bar.down), SIZE, &art));
        assert_eq!(dialog.capture, Some(Capture::Arrow(Pane::Topics, 1)));
        assert!(!dialog.release(Some(point(bar.down)), SIZE));
        assert_eq!(dialog.first_topic, 4);
        assert!(dialog.press(point(bar.up), SIZE, &art));
        assert_eq!(dialog.first_topic, 3);
        assert!(dialog.press(
            [bar.track.x, bar.track.y + bar.track.height - 1],
            SIZE,
            &art
        ));
        assert_eq!(dialog.first_topic, 3 + ROWS);
        let thumb = dialog.bar(Pane::Topics, &layout).unwrap().thumb;
        assert!(dialog.press(point(thumb), SIZE, &art));
        assert!(dialog.drag([thumb.x, SIZE[1] + 80], SIZE, &art));
        assert_eq!(dialog.first_topic, dialog.max_scroll(Pane::Topics, &layout));
        assert!(!dialog.release(None, SIZE));
        assert!(!dialog.drag([thumb.x, -80], SIZE, &art));
        assert!(dialog.press([layout.topics.x + 6, layout.topics.y + 6], SIZE, &art));
        assert_eq!(dialog.selected(), Some(dialog.first_topic as usize));
        assert!(dialog.wheel(3, Some(point(layout.article)), SIZE, &art));
        assert_eq!(dialog.first_line, 3);
        assert!(dialog.key(Key::Down, SIZE, &art));
        assert_eq!(dialog.first_line, 0);
        let selected = dialog.selected();
        assert!(dialog.key(Key::Up, SIZE, &art));
        assert_eq!(dialog.selected(), selected.map(|i| i - 1));
        dialog.close();
        dialog.open();
        assert_eq!(dialog.selected(), selected.map(|i| i - 1));
        assert_eq!(dialog.first_line, 0);
        // Reopened, the list scrolls from its top only as far as the
        // selected row.
        assert_eq!(
            dialog.first_topic,
            dialog.selected().unwrap() as i32 - ROWS + 1
        );
        dialog.selected = 4;
        dialog.close();
        dialog.open();
        assert_eq!(dialog.first_topic, 0);
        // A press on the scrollbar column below the rows is not a row.
        dialog.first_topic = 0;
        let bar_x = layout.topics.x + layout.topics.width - 1;
        assert!(
            dialog
                .row_at([bar_x, layout.topics.y + 30], &layout)
                .is_none()
        );
    }

    #[test]
    fn the_thumb_follows_vertical_movement_only_and_long_articles_do_not_overflow() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(3, &art);
        dialog.topics[0].body = "word ".repeat(200_000);
        dialog.open();
        let layout = dialog.layout(SIZE);
        dialog.sync(&layout, &art);
        let max = dialog.max_scroll(Pane::Article, &layout);
        assert!(max > 10_000);
        // Offsets whose thumb lands on the same pixel stay put on a
        // sideways drag.
        for offset in [3, max / 2 + 1, max - 1] {
            dialog.first_line = offset;
            let thumb = dialog.bar(Pane::Article, &layout).unwrap().thumb;
            assert!(thumb.y >= layout.article.y + BAR_CELL);
            assert!(dialog.press(point(thumb), SIZE, &art));
            assert!(!dialog.drag([thumb.x - 30, point(thumb)[1]], SIZE, &art));
            assert_eq!(dialog.first_line, offset);
            dialog.drag([thumb.x, i32::MAX], SIZE, &art);
            assert_eq!(dialog.first_line, max);
            dialog.drag([thumb.x, i32::MIN], SIZE, &art);
            assert_eq!(dialog.first_line, 0);
            dialog.release(None, SIZE);
        }
        // Dragging the thumb exactly to the track's top reaches the top.
        dialog.first_line = max * 2 / 5;
        let bar = dialog.bar(Pane::Article, &layout).unwrap();
        assert!(dialog.press(point(bar.thumb), SIZE, &art));
        let up = bar.thumb.y - bar.track.y;
        assert!(dialog.drag([bar.thumb.x, point(bar.thumb)[1] - up], SIZE, &art));
        assert_eq!(dialog.first_line, 0);
        dialog.release(None, SIZE);
        // A page scroll while the thumb is held lets go of it, so a
        // sideways move afterwards keeps the page.
        let thumb = dialog.bar(Pane::Article, &layout).unwrap().thumb;
        assert!(dialog.press(point(thumb), SIZE, &art));
        assert!(dialog.key(Key::PageDown, SIZE, &art));
        let paged = dialog.first_line;
        assert!(paged > 0);
        assert_eq!(dialog.capture, None);
        dialog.drag([thumb.x - 30, point(thumb)[1]], SIZE, &art);
        assert_eq!(dialog.first_line, paged);
        // So does a change of topic.
        assert!(dialog.press(point(thumb), SIZE, &art));
        assert!(dialog.key(Key::Down, SIZE, &art));
        assert_eq!(dialog.capture, None);
    }

    #[test]
    fn leaving_unlights_the_dialog_and_keeps_the_capture() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(5, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        assert!(dialog.press(point(layout.close), SIZE, &art));
        assert!(dialog.leave());
        assert!(!dialog.leave());
        assert_eq!(dialog.hovered(&layout), None);
        assert_eq!(dialog.capture, Some(Capture::Close));
        assert!(dialog.release(Some(point(layout.close)), SIZE));

        // A held arrow shows pressed only while the pointer is on it.
        let mut dialog = self::dialog(30, &art);
        dialog.open();
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        assert!(dialog.press(point(bar.down), SIZE, &art));
        assert_eq!(dialog.held_arrow(Pane::Topics, &layout), Some(1));
        assert!(dialog.leave());
        assert_eq!(dialog.held_arrow(Pane::Topics, &layout), None);
        assert!(dialog.drag(point(bar.down), SIZE, &art));
        assert_eq!(dialog.held_arrow(Pane::Topics, &layout), Some(1));
        assert!(dialog.drag(point(bar.up), SIZE, &art));
        assert_eq!(dialog.held_arrow(Pane::Topics, &layout), None);
    }

    #[test]
    fn rows_and_ok_click_on_the_press_and_scrollbars_are_silent() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(30, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        for part in [bar.up, bar.down, bar.thumb] {
            dialog.press(point(part), SIZE, &art);
            dialog.release(None, SIZE);
            assert!(!dialog.take_click());
        }
        dialog.press(
            [bar.track.x, bar.track.y + bar.track.height - 1],
            SIZE,
            &art,
        );
        dialog.release(None, SIZE);
        assert!(!dialog.take_click());
        // The selected row clicks too: the press is the button's.
        let row = [layout.topics.x + 6, layout.topics.y + 6];
        dialog.press(row, SIZE, &art);
        assert!(dialog.take_click());
        assert!(!dialog.press(row, SIZE, &art));
        assert!(dialog.take_click());
        assert!(!dialog.take_click());
        dialog.press(point(layout.close), SIZE, &art);
        assert!(dialog.take_click());
        // The release says nothing more.
        assert!(dialog.release(Some(point(layout.close)), SIZE));
        assert!(!dialog.take_click());
    }

    #[test]
    fn held_arrows_and_tracks_step_again_after_more_than_200_ms_on_their_part() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(60, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        assert!(dialog.press(point(bar.down), SIZE, &art));
        assert_eq!(dialog.first_topic, 1);
        // The first frame after the press starts the stopwatch, however
        // long the dialog sat idle before it.
        assert_eq!(dialog.next_step_us(0, SIZE), Some(0));
        assert!(!dialog.tick(1_000_000, SIZE, &art));
        assert_eq!(dialog.next_step_us(1_000_000, SIZE), Some(REPEAT_US + 1));
        // Exactly 200 ms is not enough; the frame after it steps.
        assert!(!dialog.tick(1_000_000 + REPEAT_US, SIZE, &art));
        assert!(dialog.tick(1_000_000 + REPEAT_US + 1, SIZE, &art));
        assert_eq!(dialog.first_topic, 2);
        // The stopwatch restarts from that frame, not from the deadline.
        let stepped = 1_000_000 + REPEAT_US + 1;
        assert!(!dialog.tick(stepped + REPEAT_US, SIZE, &art));
        // Off the arrow it waits, still held...
        assert!(dialog.drag(point(bar.up), SIZE, &art));
        assert_eq!(
            dialog.next_step_us(stepped + REPEAT_US + 50_000, SIZE),
            None
        );
        assert!(!dialog.tick(stepped + REPEAT_US + 50_000, SIZE, &art));
        assert_eq!(dialog.first_topic, 2);
        // ...and steps on the first frame back on it.
        dialog.drag(point(bar.down), SIZE, &art);
        assert_eq!(
            dialog.next_step_us(stepped + REPEAT_US + 60_000, SIZE),
            Some(0)
        );
        assert!(dialog.tick(stepped + REPEAT_US + 60_000, SIZE, &art));
        assert_eq!(dialog.first_topic, 3);
        // The release ends it.
        assert!(!dialog.release(Some(point(bar.down)), SIZE));
        assert!(!dialog.tick(u64::MAX, SIZE, &art));
        assert_eq!(dialog.next_step_us(u64::MAX, SIZE), None);

        // The track pages while held below the thumb, and stops once the
        // thumb reaches the pointer.
        dialog.first_topic = 0;
        let bottom = [bar.track.x + 1, bar.track.y + bar.track.height - 1];
        let mut now = 2_000_000;
        assert!(dialog.press(bottom, SIZE, &art));
        assert!(!dialog.tick(now, SIZE, &art));
        assert_eq!(dialog.capture, Some(Capture::Page(Pane::Topics, 1)));
        assert_eq!(dialog.first_topic, ROWS);
        let mut pages = 1;
        while dialog.next_step_us(now, SIZE).is_some() {
            now += REPEAT_US + 1;
            assert!(dialog.tick(now, SIZE, &art));
            pages += 1;
            assert!(pages < 20);
        }
        let thumb = dialog.bar(Pane::Topics, &layout).unwrap().thumb;
        assert!(
            dialog.first_topic == dialog.max_scroll(Pane::Topics, &layout)
                || thumb.y + thumb.height > bottom[1]
        );
        assert!(!dialog.tick(now + 10 * REPEAT_US, SIZE, &art));
    }

    #[test]
    fn titles_clip_in_one_pass_and_scrollbars_draw_without_their_sheet() {
        let art = Art::clean_room_procedural();
        let font = art.font(LIST_FONT).unwrap();
        let mut frame = Frame::new(800, 600, [0; 3]);
        let title = "W\u{e9}".repeat(1 << 20);
        // A pass per dropped character would take hours here.
        draw_clipped(&mut frame, font, &title, [0, 0], 100, [255; 3]);
        assert!(frame.pixel(120, 8) == Some([0; 3]));

        let mut bare = Art::clean_room_procedural();
        bare.insert(
            SCROLLBAR,
            sims_formats::bitmap::Image {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            },
        );
        let mut dialog = dialog(30, &bare);
        dialog.open();
        dialog.draw(&mut frame, &bare);
        let bar = dialog.bar(Pane::Topics, &dialog.layout(SIZE)).unwrap();
        assert_eq!(frame.pixel(bar.up.x + 2, bar.up.y + 2), Some(FALLBACK_EDGE));
        assert_eq!(
            frame.pixel(bar.track.x + 2, bar.track.y + bar.track.height - 2),
            Some(FALLBACK_TRACK)
        );
    }

    #[test]
    fn hover_lights_rows_and_the_button() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(5, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        let row = dialog.metrics.row_height;
        assert!(dialog.drag([layout.topics.x + 4, layout.topics.y + row + 4], SIZE, &art));
        assert_eq!(dialog.hovered(&layout), Some(Some(1)));
        assert!(!dialog.drag([layout.topics.x + 5, layout.topics.y + row + 5], SIZE, &art));
        assert!(dialog.drag(point(layout.close), SIZE, &art));
        assert_eq!(dialog.hovered(&layout), Some(None));
        // Rows past the last topic light nothing.
        assert!(dialog.drag([layout.topics.x + 4, layout.topics.y + row * 8], SIZE, &art));
        assert_eq!(dialog.hovered(&layout), None);
    }

    #[test]
    fn empty_dialog_draws_and_confirmation_requires_a_matching_release() {
        let art = Art::clean_room_procedural();
        let mut dialog = HelpDialog::new(Vec::new(), Some("Fine"), &art);
        dialog.open();
        let mut frame = Frame::new(800, 600, [0; 3]);
        dialog.draw(&mut frame, &art);
        let layout = dialog.layout(SIZE);
        assert_eq!(layout.topics.width, LIST_SLACK);
        assert_ne!(frame.pixel(layout.panel.x, layout.panel.y), Some([0; 3]));
        // The game under the dialog is not dimmed.
        assert_eq!(frame.pixel(0, 0), Some([0; 3]));
        assert_eq!(dialog.ok, "Fine");
        assert!(!dialog.lines.is_empty());
        assert!(!dialog.key(Key::Down, SIZE, &art));
        assert!(!dialog.wheel(3, None, SIZE, &art));
        assert!(!dialog.release(Some(point(layout.close)), SIZE));
        assert!(dialog.press(point(layout.close), SIZE, &art));
        assert!(!dialog.release(None, SIZE));
        assert!(dialog.press(point(layout.close), SIZE, &art));
        assert!(dialog.release(Some(point(layout.close)), SIZE));
        dialog.close();
        assert!(!dialog.is_open());

        let mut tiny = Frame::new(1, 1, [0; 3]);
        dialog.open();
        dialog.draw(&mut tiny, &art);

        // Without any art the frame still draws, and nothing panics.
        let bare = Art::default();
        let mut dialog = HelpDialog::new(Vec::new(), None, &bare);
        dialog.open();
        let mut frame = Frame::new(800, 600, [0; 3]);
        dialog.draw(&mut frame, &bare);
        let layout = dialog.layout(SIZE);
        assert_eq!(
            frame.pixel(layout.panel.x + 10, layout.panel.y + 10),
            Some(FALLBACK_FILL)
        );
        // OK still shows where a press closes the dialog.
        assert_eq!(
            frame.pixel(layout.close.x, layout.close.y),
            Some(FALLBACK_EDGE)
        );
        assert_eq!(
            frame.pixel(layout.close.x + 5, layout.close.y + 5),
            Some(FALLBACK_TRACK)
        );
        assert_eq!(dialog.ok, OK);
    }

    /// A `WinScrol`-shaped sheet whose cell `n` is the colour `[n, 0, 0]`.
    fn numbered_sheet() -> sims_formats::bitmap::Image {
        let (width, height) = (17 * 12, 20);
        let mut rgba = Vec::with_capacity(width * height * 4);
        for _ in 0..height {
            for x in 0..width {
                rgba.extend([(x / 17) as u8, 0, 0, 255]);
            }
        }
        sims_formats::bitmap::Image {
            width: width as u32,
            height: height as u32,
            rgba,
        }
    }

    #[test]
    fn a_vertical_bar_draws_the_second_set_of_cells() {
        let mut art = Art::clean_room_procedural();
        art.insert(SCROLLBAR, numbered_sheet());
        let mut dialog = dialog(50, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        let cell_at = |dialog: &mut HelpDialog, rect: Rect, art: &Art| {
            let mut frame = Frame::new(800, 600, [0, 0, 255]);
            dialog.draw(&mut frame, art);
            frame.pixel(rect.x + 8, rect.y + rect.height - 1).unwrap()
        };
        // Up 6, thumb 8, track 9 and down 10; the thumb is drawn last.
        assert_eq!(cell_at(&mut dialog, bar.up, &art), [6, 0, 0]);
        assert_eq!(cell_at(&mut dialog, bar.thumb, &art), [8, 0, 0]);
        let below_thumb = Rect::new(bar.track.x, bar.track.y + BAR_CELL, 17, BAR_CELL);
        assert_eq!(cell_at(&mut dialog, below_thumb, &art), [9, 0, 0]);
        assert_eq!(cell_at(&mut dialog, bar.down, &art), [10, 0, 0]);
        // A held arrow draws its pressed cell.
        assert!(dialog.press(point(bar.down), SIZE, &art));
        assert_eq!(cell_at(&mut dialog, bar.down, &art), [11, 0, 0]);
        assert!(!dialog.release(Some(point(bar.down)), SIZE));
        assert!(dialog.press(point(bar.up), SIZE, &art));
        assert_eq!(cell_at(&mut dialog, bar.up, &art), [7, 0, 0]);
        assert!(!dialog.release(Some(point(bar.up)), SIZE));
        // Only 17 of the 20 pixels the bar is placed in are drawn.
        let mut frame = Frame::new(800, 600, [0, 0, 255]);
        dialog.draw(&mut frame, &art);
        let beyond = frame.pixel(bar.up.x + 17, bar.up.y + 5).unwrap();
        assert_ne!(beyond[0..2], [6, 0]);
        // A sheet that is not twelve 17-wide cells is drawn flat.
        let mut narrow = numbered_sheet();
        narrow.width = 17 * 6;
        narrow.rgba.truncate(17 * 6 * 20 * 4);
        art.insert(SCROLLBAR, narrow);
        assert_eq!(cell_at(&mut dialog, bar.down, &art), FALLBACK_EDGE);
    }

    #[test]
    fn the_list_hides_its_bar_with_twelve_topics_or_fewer() {
        let art = Art::clean_room_procedural();
        let mut dialog = dialog(12, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        assert!(dialog.bar(Pane::Topics, &layout).is_none());
        // Where the bar would be, a press neither scrolls nor selects.
        let x = layout.topics.x + layout.topics.width - 10;
        let y = layout.topics.y + layout.topics.height - 5;
        assert!(!dialog.press([x, y], SIZE, &art));
        assert_eq!((dialog.first_topic, dialog.selected()), (0, Some(0)));

        let mut dialog = super::tests::dialog(13, &art);
        dialog.open();
        let layout = dialog.layout(SIZE);
        let bar = dialog.bar(Pane::Topics, &layout).unwrap();
        assert_eq!(bar.down.width, 17);
        // The 3 pixels right of the bar take no press.
        let gap = [bar.down.x + 18, bar.down.y + 5];
        assert!(!dialog.press(gap, SIZE, &art));
        assert_eq!(dialog.first_topic, 0);
        assert!(dialog.press(point(bar.down), SIZE, &art));
        assert_eq!(dialog.first_topic, 1);
    }
}
