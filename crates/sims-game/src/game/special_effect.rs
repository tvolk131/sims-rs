//! What the lot view does with a Special Effect (opcode 35) the lot
//! noted ([`sims_vm::UiEffectEvent::SpecialEffect`]): the view's handler
//! 0x4d3816, reached through 0x4a6950.
//!
//! - **Flag 8 (centre).** With Auto-Center on (`0x4e6211`,
//!   `[0x6c2981]`) the camera jumps to the target (`0x434ced(0)`); off,
//!   the error cue plays (`0x4d3859..0x4d3885`) and no snapshot is taken.
//!   A snapshot the effect asks for (flag 0x10) with Auto-Snapshot on
//!   (`0x4e62ec`, options +3) is then taken of the view around the target
//!   (`0x4d38be..0x4d3b1b` → `0x4b15d6`), unless the target stands on the
//!   lot's outer ring (`0x433067`/`0x433087`). Nothing else happens.
//! - **Otherwise** the picture-in-picture window (`cWinPictureInPicture`,
//!   [`sims_ui::pip`]) shows the target (flag 1, `0x525132`) or is taken
//!   down when it shows it (`0x525390`).
//!
//! The window's picture is a second view of the lot drawn at the
//! effect's zoom around the target, again each frame while the Options
//! panel's Live PiP box is on (`0x5250be`), else once. It closes when its
//! timer runs out (`0x5254fd`), when its target is gone (`0x4d2de7`), on
//! its close button (`0x525103`), or on a click inside it, which first
//! slides the camera to the target (`0x52547b`). Every press on it is its
//! own (`0x525be1`).
//!
//! See `docs/decisions/20261201-special-effect-pip-autocenter-snapshot.md`.

use super::pointer::centred_origin;
use super::*;
use sims_render::Zoom;
use sims_ui::frame::{Frame, Rect};
use sims_ui::pip;
use sims_vm::SpecialEffect;

/// The sound the snapshot request plays (0x4b15d6 → 0x57a54c with the
/// name at 0x6c73cc).
pub const SNAPSHOT_SOUND: &str = "ui_camera_photo";

/// The centred snapshot's least width and height (`0x6f0f00`,
/// `0x6f0f04`: the first of the three snapshot sizes, which only the
/// static initialiser 0x4cfac9 writes).
const SNAPSHOT_SIZE: [i32; 2] = [200, 150];

/// What the view keeps for Special Effect's presentation.
#[derive(Debug, Default)]
pub(super) struct Effects {
    /// The picture-in-picture window, while it is shown.
    pip: Option<Pip>,
    /// Where the last frame drew the window, and which showing of it it
    /// drew: presses and the pointer go by what is on the screen.
    drawn: Option<(Rect, u64)>,
    /// How many times a window was shown: each showing's number.
    shown: u64,
    /// The system's millisecond count, in microseconds, as a replay of a
    /// capture last gave it ([`Game::interface_draw`]); 0 in play, whose
    /// clock is the game's.
    system_us: u64,
    /// The centred snapshot asked for and not yet taken (0x4b15d6 sets
    /// `[view+0x4dc]`; the lot view's next draw takes it).
    centre_snapshot: Option<CentreSnapshot>,
    /// Snapshots taken and not yet handed to the album.
    snapshots: Vec<AutoSnapshot>,
}

/// The shown window (`[view+0x11bc]`).
#[derive(Debug, Clone)]
struct Pip {
    /// Which showing this is ([`Effects::shown`]).
    showing: u64,
    /// `+0xd8`.
    target: u16,
    /// Where it is, fixed when it is shown (0x525234..0x525361).
    window: Rect,
    /// The picture's zoom (`+0xe0`, the effect's byte 3).
    zoom: Zoom,
    /// `+0xe6`: the effect did not force itself (flag 8 clear). With the
    /// Live PiP box on, the picture is drawn again each frame.
    unforced: bool,
    /// `+0xf8`: the next picture goes into the album.
    snapshot: bool,
    /// `+0xe8`.
    caption: Option<String>,
    /// The timer (0x5daf06): when it was set and for how long; none for
    /// a duration of 0, which keeps the window up until it is closed.
    timer: Option<(u64, u64)>,
    /// The last picture drawn, `side` by `side` packed pixels.
    picture: Option<Vec<u32>>,
}

/// A centred snapshot's rectangle, less the scroll origin when it was
/// asked for (0x4b15d6 stores it so), and its caption.
#[derive(Debug, Clone)]
struct CentreSnapshot {
    rect: [i32; 4],
    caption: Option<String>,
}

/// A snapshot a Special Effect took, for the household's Family Album
/// (0x4ed79c), with its caption (0x4ed8b0; empty for none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoSnapshot {
    pub image: Canvas,
    pub caption: String,
}

/// The zoom the effect's byte 3 names (`[0x6f00d8]`'s numbers, 1 far to 3
/// near). The original takes any byte; the renderer has these three, so
/// the others are taken as the nearest.
fn zoom_of(style: u8) -> Zoom {
    match style {
        0 | 1 => Zoom::Far,
        2 => Zoom::Medium,
        _ => Zoom::Near,
    }
}

impl Game {
    /// The clock the window's timer runs on (0x5daf06 counts the system's
    /// milliseconds): the game's, or the one a replay of a capture gives
    /// its interface ([`Game::interface_draw`]), whichever is further on.
    fn system_clock_us(&self) -> u64 {
        self.clock_us.max(self.effects.system_us)
    }

    /// Sets the system's millisecond count, for a replay of a capture
    /// whose clock is not the game's ([`Game::interface_draw`] sets it
    /// too). The picture-in-picture window's timer runs on it.
    pub fn set_system_clock_ms(&mut self, clock_ms: u64) {
        self.effects.system_us = clock_ms.saturating_mul(1000);
    }

    /// The system's millisecond count a replay last set.
    pub fn system_clock_ms(&self) -> u64 {
        self.effects.system_us / 1000
    }

    /// Presents a Special Effect the lot noted (0x4d3816).
    pub(super) fn special_effect(&mut self, effect: &SpecialEffect) {
        let play = self.hud.controls.options.play;
        // 0x4d3823..0x4d3835: a snapshot only with Auto-Snapshot on.
        let mut snapshot = effect.snapshot && play.auto_snapshot;
        if effect.centre {
            if play.auto_centering {
                self.centre_on_with_pan(effect.target, false);
            } else {
                snapshot = false;
                self.hud.play(crate::hud::ERROR);
            }
            if snapshot && self.inside_lot_ring(effect.target) {
                self.ask_centre_snapshot(effect.target, effect.caption.clone());
            }
            self.flush_hud_sounds();
            return;
        }
        if effect.show {
            self.show_pip(effect, snapshot);
        } else {
            self.close_pip(effect.target);
        }
    }

    /// Whether `id` stands inside the lot's outer ring of tiles: its tile
    /// is 1 to size - 2 both ways (0x433087, 0x422632).
    fn inside_lot_ring(&self, id: u16) -> bool {
        let Some(object) = self.lot.world().objects.get(&id) else {
            return false;
        };
        let size = i32::try_from(self.lot_shape.size).unwrap_or(i32::MAX);
        let inside = |fine: i32| (1..size - 1).contains(&(fine >> 4));
        inside(object.position[0]) && inside(object.position[1])
    }

    /// Asks for the centred snapshot around `target` (0x4d38be..0x4d3b1b):
    /// a box half a tile each way around each part's tile, their union's
    /// middle, and a rectangle at least 200 by 150 (by 300 at the near
    /// zoom) centred across it, its bottom the union's height below the
    /// middle. It is kept less the scroll origin and taken on the next
    /// draw (0x4b15d6), with the request's sound.
    fn ask_centre_snapshot(&mut self, target: u16, caption: Option<String>) {
        let world = self.lot.world();
        let camera = self.view.camera;
        let z = camera.zoom.level();
        let (hw, hh) = ((16 << z) / 2, (8 << z) / 2);
        let mut parts = vec![target];
        if world
            .objects
            .get(&target)
            .is_some_and(|o| o.multipart.is_some())
        {
            parts = multipart_chain(world, target);
        }
        let mut union: Option<[i32; 4]> = None;
        for id in parts {
            let Some(object) = world.objects.get(&id) else {
                continue;
            };
            let [x, y] = tile_vertex_point(&camera, &self.lot_shape, object.position);
            let b = [x - hw, y - hh, x + hw, y + hh];
            union = Some(union.map_or(b, |u| {
                [
                    u[0].min(b[0]),
                    u[1].min(b[1]),
                    u[2].max(b[2]),
                    u[3].max(b[3]),
                ]
            }));
        }
        let Some(r) = union else {
            return;
        };
        let d = 1 << (3 - z.min(3));
        let width = (200 / d).max(SNAPSHOT_SIZE[0]);
        let height = (300 / d).max(SNAPSHOT_SIZE[1]);
        let (cx, cy) = ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2);
        let left = cx + (-width) / 2;
        let bottom = cy + (r[3] - r[1]);
        let rect = [left, bottom - height, left + width, bottom];
        let origin = camera.origin;
        self.effects.centre_snapshot = Some(CentreSnapshot {
            rect: [
                rect[0] - origin[0],
                rect[1] - origin[1],
                rect[2] - origin[0],
                rect[3] - origin[1],
            ],
            caption,
        });
        self.hud.play(SNAPSHOT_SOUND);
    }

    /// Takes a centred snapshot asked for: the house view drawn alone, the
    /// rectangle at the scroll origin now, slid into the view (left, top,
    /// right, bottom in turn), copied as it is.
    pub(super) fn take_centre_snapshot(&mut self) {
        let Some(asked) = self.effects.centre_snapshot.take() else {
            return;
        };
        // The view as the request left it: a follow does not move it
        // away before the picture is taken.
        let followed = self.followed.take();
        self.draw_frame(true);
        self.followed = followed;
        let origin = self.view.camera.origin;
        let (vw, vh) = self.house_viewport_size();
        let [vw, vh] = [
            i32::try_from(vw).unwrap_or(0).min(self.canvas.width as i32),
            i32::try_from(vh)
                .unwrap_or(0)
                .min(self.canvas.height as i32),
        ];
        let mut r = [
            asked.rect[0] + origin[0],
            asked.rect[1] + origin[1],
            asked.rect[2] + origin[0],
            asked.rect[3] + origin[1],
        ];
        let shift_x = |r: &mut [i32; 4], dx: i32| {
            r[0] += dx;
            r[2] += dx;
        };
        let shift_y = |r: &mut [i32; 4], dy: i32| {
            r[1] += dy;
            r[3] += dy;
        };
        if r[0] < 0 {
            let dx = -r[0];
            shift_x(&mut r, dx);
        }
        if r[1] < 0 {
            let dy = -r[1];
            shift_y(&mut r, dy);
        }
        if r[2] > vw {
            let dx = vw - r[2];
            shift_x(&mut r, dx);
        }
        if r[3] > vh {
            let dy = vh - r[3];
            shift_y(&mut r, dy);
        }
        let image = crop(&self.canvas, r);
        if image.width > 0 && image.height > 0 {
            self.effects.snapshots.push(AutoSnapshot {
                image,
                caption: asked.caption.unwrap_or_default(),
            });
        }
    }

    /// Whether a centred snapshot waits for the next draw.
    pub(super) fn centre_snapshot_asked(&self) -> bool {
        self.effects.centre_snapshot.is_some()
    }

    /// The snapshots Special Effects took since the last call, oldest
    /// first, for the household's Family Album. A centred snapshot still
    /// waiting for the next draw is taken first, so that a trip or a
    /// restage that replaces the lot before then does not lose it.
    pub fn take_auto_snapshots(&mut self) -> Vec<AutoSnapshot> {
        if self.centre_snapshot_asked() {
            self.take_centre_snapshot();
        }
        // So is the window's first picture, when it is to be one.
        if self.effects.pip.as_ref().is_some_and(|pip| pip.snapshot) {
            self.expire_pip();
            self.draw_pip_picture(false);
        }
        std::mem::take(&mut self.effects.snapshots)
    }

    /// Shows the window on the effect's target (0x525132).
    fn show_pip(&mut self, effect: &SpecialEffect, snapshot: bool) {
        // A window whose timer has run out is gone, drawn or not.
        self.expire_pip();
        // A timed window keeps its target: another is refused, the same
        // one starts again (0x52513b..0x52515c).
        if let Some(pip) = &self.effects.pip
            && pip.timer.is_some()
            && pip.target != effect.target
        {
            return;
        }
        if !self.inside_lot_ring(effect.target) {
            return;
        }
        let (vw, vh) = self.house_viewport_size();
        let view = Rect::new(
            0,
            0,
            i32::try_from(vw).unwrap_or(0),
            i32::try_from(vh).unwrap_or(0),
        );
        // 0x5251dd..0x52522b: only for a target not seen whole in the view.
        // The target's drawn bounds are the last frame's.
        if effect.only_unseen
            && let Some(drawn) = self.drawn_bounds(effect.target)
            && drawn[0] >= view.x
            && drawn[1] >= view.y
            && drawn[2] <= view.x + view.width
            && drawn[3] <= view.y + view.height
        {
            return;
        }
        let side = pip::side(effect.size);
        // 0x525366..0x525379: any duration but 0 sets the timer, its
        // milliseconds taken unsigned (0x5daf06), so a negative one is all
        // but never.
        let timer = (effect.duration_ms != 0).then(|| {
            let ms = u64::from(effect.duration_ms as u32);
            (self.system_clock_us(), ms * 1000)
        });
        self.effects.shown += 1;
        self.effects.pip = Some(Pip {
            showing: self.effects.shown,
            target: effect.target,
            window: pip::place(view, side),
            zoom: zoom_of(effect.style),
            unforced: !effect.centre,
            snapshot,
            caption: effect.caption.clone(),
            timer,
            picture: None,
        });
    }

    /// Takes the window down if it shows `target` (0x525390).
    pub(super) fn close_pip(&mut self, target: u16) {
        if self
            .effects
            .pip
            .as_ref()
            .is_some_and(|pip| pip.target == target)
        {
            self.effects.pip = None;
        }
    }

    /// The window's rectangle and target, while it is shown.
    pub fn pip_window(&self) -> Option<(Rect, u16)> {
        self.effects.pip.as_ref().map(|p| (p.window, p.target))
    }

    /// The caption the window shows, while it shows one.
    pub fn pip_caption(&self) -> Option<&str> {
        let pip = self.effects.pip.as_ref()?;
        pip.caption.as_deref().filter(|_| !pip.snapshot)
    }

    /// Whether the window is to go: its timer has run out (0x5254fd) or
    /// its target is gone (0x4d2de7).
    fn pip_over(&self) -> bool {
        self.effects.pip.as_ref().is_some_and(|pip| {
            !self.lot.world().objects.contains_key(&pip.target)
                || pip
                    .timer
                    .is_some_and(|(set, us)| self.system_clock_us().saturating_sub(set) >= us)
        })
    }

    /// Takes the window down when it is to go.
    fn expire_pip(&mut self) {
        if self.pip_over() {
            self.effects.pip = None;
        }
    }

    /// Whether a frame is due to take the window down, though no tick ran.
    pub fn pip_due(&self) -> bool {
        self.pip_over() && self.effects.drawn.is_some()
    }

    /// How long until the window's timer runs out, while it is drawn with
    /// one, for the event loop's wake.
    pub(super) fn pip_remaining_us(&self) -> Option<u64> {
        self.effects.drawn?;
        let (set, us) = self.effects.pip.as_ref()?.timer?;
        Some(
            set.saturating_add(us)
                .saturating_sub(self.system_clock_us()),
        )
    }

    /// Draws the window over the lot view, under the panel and the
    /// dialogs, and returns where.
    pub(super) fn draw_pip(&mut self) -> Option<Rect> {
        self.effects.drawn = None;
        self.expire_pip();
        self.draw_pip_picture(true);
        let pip = self.effects.pip.as_ref()?;
        let window = pip.window;
        let picture = pip.picture.clone()?;
        // The chrome is drawn on the window's own surface, so nothing of
        // it (a caption too long for a small window) falls outside it.
        let side = u32::try_from(window.width).unwrap_or(0);
        let local = Rect::new(0, 0, window.width, window.height);
        let surface = match Frame::from_packed(side, side, picture) {
            Ok(mut frame) => {
                pip::draw_chrome(&mut frame, local, pip.caption.as_deref(), 0, &self.hud.art);
                frame.into_packed()
            }
            Err(pixels) => pixels,
        };
        let showing = pip.showing;
        put(&mut self.canvas, window, &surface);
        self.effects.drawn = Some((window, showing));
        Some(window)
    }

    /// Draws the window's picture when it has none, or, for a frame
    /// (`frame`), when it is live; the first picture of a window that
    /// takes a snapshot goes into the album with the caption, which the
    /// window then drops (0x5256b0..0x5256fb).
    pub(super) fn draw_pip_picture(&mut self, frame: bool) {
        let live = self.hud.controls.options.play.live_pip;
        let Some(pip) = self.effects.pip.as_ref() else {
            return;
        };
        if pip.picture.is_some() && !(frame && pip.unforced && live) {
            return;
        }
        let (target, window, zoom) = (pip.target, pip.window, pip.zoom);
        let picture = self.pip_picture(target, zoom, window.width);
        let Some(pip) = self.effects.pip.as_mut() else {
            return;
        };
        if pip.snapshot {
            pip.snapshot = false;
            let side = usize::try_from(window.width).unwrap_or(0);
            let mut image = Canvas::new(side, side, [0, 0, 0]);
            image.color.clone_from(&picture);
            self.effects.snapshots.push(AutoSnapshot {
                image,
                caption: pip.caption.take().unwrap_or_default(),
            });
        }
        pip.picture = Some(picture);
    }

    /// The bounds of what `id` drew in the last frame: its sprites', and a
    /// person's mesh pixels.
    pub(super) fn drawn_bounds(&self, id: u16) -> Option<[i32; 4]> {
        let sprites = self.canvas.drawn(id);
        let mesh = self.people_ids.bounds_of(id);
        match (sprites, mesh) {
            (Some(a), Some(b)) => Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]),
            (a, b) => a.or(b),
        }
    }

    /// Takes the window down and drops a snapshot not yet taken when the
    /// lot the view showed is replaced (a restore, a co-op snapshot): the
    /// view's children go with the objects they showed. Snapshots taken
    /// stay for the album.
    pub(super) fn forget_lot_view_effects(&mut self) {
        self.effects.pip = None;
        self.effects.drawn = None;
        self.effects.centre_snapshot = None;
    }

    /// Draws the window's picture (0x525540 → 0x4b30da): the lot, its
    /// people and what holds them, `side` square, at `zoom` and the view's
    /// rotation, on the target's floor, centred on its point (0x525756),
    /// raised for a person by the main view's rise (0x525931).
    fn pip_picture(&mut self, target: u16, zoom: Zoom, side: i32) -> Vec<u32> {
        self.follow_character_detail();
        let size = usize::try_from(side).unwrap_or(0);
        let mut canvas = Canvas::new(size, size, [0, 0, 0]);
        let world = self.lot.world();
        let Some(object) = world.objects.get(&target) else {
            return canvas.color;
        };
        let Some(position) = centre_position(world, target) else {
            return canvas.color;
        };
        let level = object.position[2];
        let main_zoom = self.view.camera.zoom;
        let mut camera = Camera {
            zoom,
            level,
            origin: [0, 0],
            ..self.view.camera
        };
        camera.focus.pointer = None;
        let at = lot_point(&camera, &self.lot_shape, [position[0], position[1], level]);
        let rise = if object.person.is_some() {
            person_rise(main_zoom.level())
        } else {
            self.canvas.drawn(target).map_or(0, |r| {
                let shift = i64::from(main_zoom.level()) - i64::from(zoom.level()) + 3;
                let h = (r[3] - r[1]).max(0);
                if shift >= 0 {
                    h >> shift.min(31)
                } else {
                    h << (-shift).min(31)
                }
            })
        };
        let mut origin = centred_origin(&self.lot_shape, &camera, at, [side, side]);
        origin[1] += rise;
        camera.origin = origin;
        let viewport = (side as u32, side as u32);
        // The picture-in-picture draws the lot with the house view's own
        // terrain (one grass renderer, `[[0x6e48bc]+0x20]`), so at the
        // Options panel's Terrain Detail too.
        let options = self.render_options();
        sims_render::draw_lot_in_viewport_with_options(
            world,
            &self.lot_shape,
            &mut self.assets,
            &camera,
            viewport,
            options,
            &mut canvas,
        );
        if self.open_pack_mode {
            crate::open_pack::draw_open_pack_sims(
                world,
                &self.lot_shape,
                &camera,
                viewport,
                &mut canvas,
                &mut Vec::new(),
            );
        } else {
            self.people.draw_in_second_viewport(
                world,
                &self.lot_shape,
                &camera,
                viewport,
                self.restore_generation,
                &mut canvas,
            );
        }
        sims_render::draw_held_with_options(
            world,
            &self.lot_shape,
            &mut self.assets,
            &camera,
            options,
            &mut canvas,
        );
        canvas.color
    }

    /// Whether the window takes a press at `point`: every press on it is
    /// its own (0x52547b, 0x525be1). As for the event owner's icon, a pie
    /// menu or a dialog that holds the lot gets the press first.
    pub fn pip_takes(&self, point: [i32; 2]) -> bool {
        self.hud.menu.is_none() && !self.modal_reader_open() && self.pip_covers(point)
    }

    /// Whether the window the last frame drew covers `point`.
    pub(super) fn pip_covers(&self, point: [i32; 2]) -> bool {
        self.effects
            .drawn
            .is_some_and(|(rect, _)| rect.contains(point[0], point[1]))
    }

    /// A press on the window: its close button takes it down (0x525103 →
    /// 0x525128 → 0x525390); anywhere else ends the camera's follow and
    /// slides the camera to the target before it closes (0x52547b).
    ///
    /// The press goes by the window on the screen: when the one it lands
    /// on has since been replaced or taken down, it is swallowed and acts
    /// on nothing.
    pub(super) fn pip_press(&mut self, point: [i32; 2]) -> Outcome {
        self.pointer = Some(point);
        let Some((_, showing)) = self.effects.drawn else {
            return Outcome::default();
        };
        let Some(pip) = self
            .effects
            .pip
            .clone()
            .filter(|pip| pip.showing == showing)
        else {
            return Outcome::redraw();
        };
        let close = pip::close_rect(pip.window, &self.hud.art);
        if !close.contains(point[0], point[1]) {
            self.set_followed(None);
            let world = self.lot.world();
            if let Some(position) = centre_position(world, pip.target)
                && let Some(object) = world.objects.get(&pip.target)
            {
                let level = object.position[2];
                self.centre_position_with_pan([position[0], position[1], level], true);
            }
        }
        self.effects.pip = None;
        Outcome::redraw()
    }

    /// Whether a window of the lot view (the event owner's icon, the
    /// picture-in-picture) takes a press at `point`, so no camera drag
    /// starts there.
    pub fn lot_window_takes(&self, point: [i32; 2]) -> bool {
        self.event_icon_takes(point) || self.pip_takes(point)
    }
}

/// The lead part of `id`'s multi-tile object and each part after it
/// (`[+0x190]`, then `[+0x18c]`).
fn multipart_chain(world: &sims_sim::World, id: u16) -> Vec<u16> {
    let lead = world
        .objects
        .get(&id)
        .and_then(|o| o.multipart.as_ref())
        .and_then(|part| u16::try_from(part.parent).ok())
        .filter(|&p| p != 0 && world.objects.contains_key(&p))
        .unwrap_or(id);
    let mut chain = Vec::new();
    let mut current = Some(lead);
    while let Some(part) = current {
        if chain.contains(&part) || !world.objects.contains_key(&part) {
            break;
        }
        chain.push(part);
        current = world.next_parts.get(&part).copied();
    }
    chain
}

/// Copies `rect` of `canvas` (left, top, right, bottom) into a new
/// canvas; what lies off the canvas stays black.
fn crop(canvas: &Canvas, rect: [i32; 4]) -> Canvas {
    let w = usize::try_from(rect[2] - rect[0]).unwrap_or(0);
    let h = usize::try_from(rect[3] - rect[1]).unwrap_or(0);
    let mut out = Canvas::new(w, h, [0, 0, 0]);
    for y in 0..h {
        let sy = rect[1] + y as i32;
        if sy < 0 || sy as usize >= canvas.height {
            continue;
        }
        for x in 0..w {
            let sx = rect[0] + x as i32;
            if sx < 0 || sx as usize >= canvas.width {
                continue;
            }
            out.color[y * w + x] = canvas.color[sy as usize * canvas.width + sx as usize];
        }
    }
    out
}

/// Puts `picture`, `window`'s size, at `window` on `canvas`, clipped.
fn put(canvas: &mut Canvas, window: Rect, picture: &[u32]) {
    let side = usize::try_from(window.width).unwrap_or(0);
    for y in 0..usize::try_from(window.height).unwrap_or(0) {
        let dy = window.y + y as i32;
        if dy < 0 || dy as usize >= canvas.height {
            continue;
        }
        for x in 0..side {
            let dx = window.x + x as i32;
            if dx < 0 || dx as usize >= canvas.width {
                continue;
            }
            if let Some(&pixel) = picture.get(y * side + x) {
                canvas.color[dy as usize * canvas.width + dx as usize] = pixel;
            }
        }
    }
}
