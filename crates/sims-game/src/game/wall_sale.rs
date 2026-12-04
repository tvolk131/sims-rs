//! Control-click sells a door or window from its wall: the object tool's
//! door/window drag (`0x485a43`).
//!
//! The tool reads Control on each of its handlers (`VK_CONTROL`). With it
//! held while the tool holds a door or a window class (mode 3 or 4, with
//! `+0x77`), it sets `+0x79`, and then:
//!
//! - **the pointer's move** (`0x485a8b..0x485b0d`) takes the held object
//!   off the lot when it is on it (`0x485a98`: its `+0x50(1)`), picks the
//!   wall object under the pointer (`0x4a68a5` → `0x4aa713` with 2 for a
//!   door, 3 for a window) and marks it pointed (`0x486d95(id, 1)`: bit 0,
//!   the pointer's light, and bit 4, which nothing in the image reads but
//!   that setter). It returns there: the held object does not follow the
//!   pointer.
//! - **the press** (`0x485f98`) runs the move first, takes the held object
//!   off the lot again when it is on it (`0x486055..0x486077`) and returns
//!   (`0x4862d5`): no drag, no sound.
//! - **the release** (`0x4864d0`) runs the move first, then
//!   (`0x48654d..0x4866e2`) picks again and sells what it finds
//!   ([`sims_vm::boot::Lot::buy_sell_wall_object`]), playing
//!   `UI_archtool_delete` (`0x492b05`) for a refund of 0, else
//!   `UI_moneyback` (`0x492ad4`). It places nothing, and ends with the
//!   move at the release point (`0x4868ec` → `0x4868fc`).
//!
//! In co-op the door or window in hand is only a preview: it stays placed
//! in the shared world. The pick takes it off a copy
//! ([`sims_vm::boot::Lot::coop_wall_sale_pick`]) and the sale goes out as
//! the existing `BuyBuildEdit::SellObject`, so the wire is unchanged.

use super::tool_sounds::{Limited, Tool};
use super::*;
use sims_vm::PickFor;

impl Game {
    /// What the door/window drag picks for now: Control held in Buy or
    /// Build Mode with a door or window picked up from its wall in hand
    /// (`0x485a43..0x485a7c`). Offline the class is the cursor's
    /// ([`sims_vm::boot::Lot::buy_wall_drag`]); in co-op the preview's
    /// object's build list (1, doors, or 2, windows, `0x487b33`) gives it.
    pub(super) fn wall_sale_kind(&self) -> Option<PickFor> {
        if !self.ctrl_held || !matches!(self.hud.controls.mode, Mode::Buy | Mode::Build) {
            return None;
        }
        if self.coop.is_active() {
            let held = self.coop_buy_preview?.existing_object_id?;
            return match self.lot.build_list(held) {
                Ok(Some(list @ (1 | 2))) => PickFor::wall_drag(list as u8 + 2),
                _ => None,
            };
        }
        let cursor = self.buy_cursor.as_ref()?;
        self.lot.buy_wall_drag(cursor).ok().flatten()
    }

    /// The object the door/window drag's mark is tied to: the cursor's
    /// held object, or the co-op preview's.
    fn wall_sale_holder(&self) -> Option<u16> {
        if self.coop.is_active() {
            self.coop_buy_preview?.existing_object_id
        } else {
            self.buy_cursor.as_ref().map(|c| c.held)
        }
    }

    /// The wall object the door/window drag finds at canvas pixel `point`
    /// in the frame last drawn, with the held object off the lot (offline,
    /// it has been taken off; in co-op, the pick takes it off a copy).
    fn wall_sale_pick(&self, kind: PickFor, point: [i32; 2]) -> Option<u16> {
        if !self.wall_sale_on_lot(point) {
            return None;
        }
        let at = pick::pick_point(
            self.drawn_shape(),
            &self.drawn_camera,
            &self.canvas,
            self.lot_depth_slice(),
            &self.moving_depth,
            point,
        )?;
        let rect = pick::drawn_rect(&self.canvas, &self.drawn_camera);
        if self.coop.is_active() {
            let held = self.coop_buy_preview?.existing_object_id?;
            self.lot.coop_wall_sale_pick(held, &at, rect).ok().flatten()
        } else {
            self.lot.sprite_pick_for(kind, &at, rect)
        }
    }

    /// Whether the pick may look at canvas pixel `point`: not under the
    /// panel or a dialog (1.91's lot view ends at the panel, and a drag
    /// released over it picks nothing there), not under the
    /// picture-in-picture window (0x525be1), and with the frame's pick
    /// buffers current.
    fn wall_sale_on_lot(&self, point: [i32; 2]) -> bool {
        !self.over_panel(point) && !self.pip_covers(point) && !self.pick_buffers_stale()
    }

    /// Takes the held door or window off the lot when its Tile Cursor is on
    /// it (`0x485a91..0x485aa8`, `0x48655f..0x486576`), as
    /// [`sims_vm::boot::Lot::buy_sell_wall_object`] tests it: a held object
    /// that does not fit leaves the Tile Cursor on the lot alone. A co-op
    /// preview is never on the shared lot.
    fn hide_wall_sale_held(&mut self) {
        if self.coop.is_active() {
            return;
        }
        let Some(mut cursor) = self.buy_cursor.take() else {
            return;
        };
        let on_lot = self
            .lot
            .world()
            .objects
            .get(&cursor.cursor)
            .is_some_and(|o| on_lot([o.position[0], o.position[1]]));
        if on_lot {
            if let Err(e) = self.lot.buy_hide(&mut cursor) {
                self.note = Some(format!("Could not take the held object off: {e}"));
            }
            self.buy_cursor = Some(cursor);
            self.refresh_world();
        } else {
            self.buy_cursor = Some(cursor);
        }
    }

    /// The door/window drag's half of the pointer's move
    /// (`0x485a8b..0x485b0d`): with its gate open, takes the held object
    /// off the lot and marks the wall object under the pointer. True when
    /// the gate was open, and the move is done; false (the mark cleared)
    /// for the ordinary move.
    pub(super) fn hover_wall_sale(&mut self, point: [i32; 2]) -> bool {
        let Some(kind) = self.wall_sale_kind() else {
            self.wall_sale_mark = None;
            return false;
        };
        self.hide_wall_sale_held();
        let found = self.wall_sale_pick(kind, point);
        self.wall_sale_mark = self.wall_sale_holder().map(|held| (held, found));
        true
    }

    /// The object the door/window drag marked at the last move, while the
    /// object it was marked for is still in hand: `Some(None)` when it
    /// found nothing, or when the pointer is now over the panel (a move
    /// there does not reach the tool). None when the last move was an
    /// ordinary one.
    pub(super) fn wall_sale_marked(&self) -> Option<Option<u16>> {
        let (held, found) = self.wall_sale_mark?;
        let point = self.pointer?;
        (self.wall_sale_holder() == Some(held)).then(|| found.filter(|_| !self.over_panel(point)))
    }

    /// The press with the door/window drag's gate open (`0x485f98`): the
    /// move at the press point, which takes the held object off, and
    /// nothing else, silently. The button is down (`+0x74`), so the release
    /// follows from the press point (`+0x5c`, `+0x60`). Every press clears
    /// the commit flag (`+0x81`, `0x486021`), and this one never sets it,
    /// nor the release's anchor (`+0x64`, `+0x68`, which only the ordinary
    /// press writes, `0x486233`). So a release with Control let go is the
    /// ordinary one, measured from the last ordinary press: it places when
    /// the pointer is 2 pixels or more from there. With no earlier press,
    /// the anchor is this press's point. False with the gate shut.
    pub(super) fn press_wall_sale(&mut self, point: [i32; 2]) -> bool {
        if self.wall_sale_kind().is_none() {
            return false;
        }
        self.pointer = Some(point);
        let _ = self.hover_wall_sale(point);
        self.buy_dragging = Some(point);
        self.wall_sale_press = Some(point);
        self.buy_commit_on_release = false;
        true
    }

    /// The release with the door/window drag's gate open
    /// (`0x48654d..0x4866e2`), after its move: sells the wall object the
    /// pick finds, with its sound, and places nothing. Ends with the move
    /// at the release point (`0x4868fc`). None with the gate shut.
    pub(super) fn release_wall_sale(&mut self, point: [i32; 2]) -> Option<Outcome> {
        let kind = self.wall_sale_kind()?;
        self.hide_wall_sale_held();
        if self.coop.is_active() {
            if let Some(object_id) = self.wall_sale_pick(kind, point) {
                self.coop_sell_wall_object(object_id);
            }
        } else if let Some(mut cursor) = self.buy_cursor.take() {
            // The sale picks itself, on the lot with the held object off.
            let at = self
                .wall_sale_on_lot(point)
                .then(|| {
                    pick::pick_point(
                        self.drawn_shape(),
                        &self.drawn_camera,
                        &self.canvas,
                        self.lot_depth_slice(),
                        &self.moving_depth,
                        point,
                    )
                })
                .flatten();
            let sold = match at {
                Some(at) => {
                    let rect = pick::drawn_rect(&self.canvas, &self.drawn_camera);
                    self.lot.buy_sell_wall_object(&mut cursor, &at, rect)
                }
                None => Ok(None),
            };
            self.buy_cursor = Some(cursor);
            match sold {
                Ok(Some(sale)) => {
                    self.dirty = true;
                    self.play_limited(
                        Tool::Move,
                        if sale.refund == 0 {
                            Limited::Delete
                        } else {
                            Limited::Moneyback
                        },
                    );
                }
                Ok(None) => {}
                Err(e) => self.note = Some(format!("The wall object was not sold: {e}")),
            }
            // The sale may have taken the Tile Cursor off even when it
            // found nothing to sell.
            self.refresh_world();
        }
        self.pointer = Some(point);
        self.hover_buy(point);
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Some(Outcome::redraw())
    }

    /// A co-op peer's door/window sale: `BuyBuildEdit::SellObject` for the
    /// wall object the pick found, when the sale's own checks pass (its
    /// list, 1 or 2, and `CanDelete`, as
    /// `Interpreter::sell_wall_object` checks them), with the sound the
    /// refund calls for. A refused one is silent, as the offline one is.
    fn coop_sell_wall_object(&mut self, object_id: u16) {
        let listed = matches!(self.lot.build_list(object_id), Ok(Some(1 | 2)));
        if !listed || !self.lot.can_delete(object_id).unwrap_or(false) {
            return;
        }
        let refund = self
            .lot
            .sell_refund(object_id)
            .map_or(0, |(value, mode)| mode.refund(value));
        if let Err(e) = self
            .coop
            .submit_command(NetCommand::BuyBuild(BuyBuildEdit::SellObject { object_id }))
        {
            self.note = Some(format!("Could not send Sell command: {e}"));
            return;
        }
        self.play_limited(
            Tool::Move,
            if refund == 0 {
                Limited::Delete
            } else {
                Limited::Moneyback
            },
        );
    }
}

/// Whether a lot position (sixteenths of a tile) is on the lot's inner
/// tiles, as the held object's on-lot test (`0x432595`) takes it.
fn on_lot(position: [i32; 2]) -> bool {
    let inside = |n: i32| {
        let tile = i32::from((n >> 4) as i8);
        tile > 0 && tile < sims_render::lot::FULL as i32 - 1
    };
    inside(position[0]) && inside(position[1])
}
