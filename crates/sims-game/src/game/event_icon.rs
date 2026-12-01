//! The event owner's icon (`cTutorialIcon`) over the lot's top right:
//! shown while an object owns interface events, swallowing presses.

use super::*;
use sims_ui::frame::{Frame, Rect};
use sims_ui::tutorial_icon::{self, Grid, Picture};

/// What the icon last loaded, and the grid it keeps (0x4ff88f).
#[derive(Debug, Default)]
pub(super) struct EventIcon {
    /// The owner (object ID, type) whose `BMP_` 300 `picture` is.
    owner: Option<(u16, u32)>,
    picture: Option<Picture>,
    grid: Grid,
    /// Where the last frame drew it; None when it drew none. Presses are
    /// tested against what is on the screen.
    drawn: Option<Rect>,
}

impl Game {
    /// Where the event owner's icon is, while it is shown.
    ///
    /// The refresh (0x4ffd1d) shows it whenever the lot has an event owner
    /// (0x444bb6), whatever the mode. An anchored dialog hides it while
    /// the dialog is up (0x436d71 hands the icon to the dialog; 0x4370fb
    /// brings it back when the dialog is answered).
    pub fn event_icon_rect(&self) -> Option<Rect> {
        if self.lot.world().event_owner == 0 || self.hud.shows_anchored_dialog() {
            return None;
        }
        let (width, height) = self.house_viewport_size();
        let size = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        Some(tutorial_icon::home(Rect::new(
            0,
            0,
            size(width),
            size(height),
        )))
    }

    /// The picture the icon shows, while it is shown with one (no picture
    /// is the three frames).
    pub fn event_icon_picture(&self) -> Option<&Picture> {
        self.event_icon_rect()?;
        self.event_icon.picture.as_ref()
    }

    /// Reloads the owner's `BMP_` 300 when the owner, or its type, is not
    /// the one loaded: the refresh on 0x107 (a new owner) and 0xf6 (a house
    /// load) reloads it, and nothing else changes it.
    pub(super) fn sync_event_icon(&mut self) {
        let world = self.lot.world();
        let owner = match world.event_owner {
            0 => None,
            id => Some((id, world.objects.get(&id).map_or(0, |o| o.guid))),
        };
        if owner == self.event_icon.owner {
            return;
        }
        self.event_icon.owner = owner;
        let image = owner.and_then(|(_, guid)| {
            tutorial_icon::load(guid, self.assets.index(), self.assets.catalog())
        });
        let grid = &mut self.event_icon.grid;
        self.event_icon.picture = image.map(|image| Picture {
            cell: grid.cell(image.width, image.height),
            image,
        });
    }

    /// Draws the icon over the lot, under the panel and the dialogs, and
    /// returns where it drew.
    pub(super) fn draw_event_icon(&mut self) -> Option<Rect> {
        self.sync_event_icon();
        self.event_icon.drawn = self.event_icon_rect();
        let rect = self.event_icon.drawn?;
        let width = self.canvas.width as u32;
        let height = self.canvas.height as u32;
        let picture = self.event_icon.picture.as_ref();
        self.canvas.color =
            match Frame::from_packed(width, height, std::mem::take(&mut self.canvas.color)) {
                Ok(mut frame) => {
                    tutorial_icon::draw(&mut frame, rect, picture);
                    frame.into_packed()
                }
                Err(pixels) => pixels,
            };
        Some(rect)
    }

    /// Whether the icon takes a press at `point`: both its mouse handlers
    /// return 1 (0x4ffefa, 0x525be1), so it never reaches the lot.
    ///
    /// - It is tested where the last frame drew it, so a press goes by what
    ///   is on the screen.
    /// - A pie menu or a dialog that holds the lot gets the press first:
    ///   the original runs those modally (`DoModal`, 0x4f6b95), so the
    ///   icon gets nothing while one is up.
    pub fn event_icon_takes(&self, point: [i32; 2]) -> bool {
        self.hud.menu.is_none() && !self.modal_reader_open() && self.event_icon_covers(point)
    }

    /// Whether the icon the last frame drew covers `point`.
    pub(super) fn event_icon_covers(&self, point: [i32; 2]) -> bool {
        self.event_icon
            .drawn
            .is_some_and(|rect| rect.contains(point[0], point[1]))
    }

    /// Forgets where the icon was drawn, when the lot it was drawn over is
    /// replaced: the next frame draws it again if it is shown.
    pub(super) fn forget_event_icon(&mut self) {
        self.event_icon.drawn = None;
        self.forget_lot_view_effects();
    }
}
