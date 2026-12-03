//! The original's live-mode control panel over the lot (`--hud`), from
//! `sims-ui`.
//!
//! The panel reads the world and turns presses into `sims_ui` commands.
//! The viewer carries out those that change only the view (the camera,
//! the open panel). The simulation has no command intake yet, so a
//! command for it (choosing a Sim, the speed, a mode) is printed and
//! dropped.
//!
//! A dialog the world is waiting on is drawn over the lot and takes every
//! press until it is answered, as the original's dialogs do. Its answer
//! is printed and dropped too, and the viewer stops showing that dialog.

use crate::view::{Command as ViewCommand, View};
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Install, Neighborhood};
use sims_render::{Assets, Canvas, Walls, Zoom};
use sims_ui::balloon::{Help, Texts};
use sims_ui::command::{Camera, Command, Mode, Panel, Walls as UiWalls};
use sims_ui::dialog::{self, Labels, Message};
use sims_ui::frame::Frame;
use sims_ui::house;
use sims_ui::household::{Acquaintances, Careers, Faces, Fame, Snapshot};
use sims_ui::hud::{self, Controls, Item, Selected};
use sims_ui::options::{self, OptionsTexts};
use sims_ui::thumbnail::{self, Thumbnails};
use std::collections::BTreeMap;
use std::path::Path;

pub struct Hud {
    art: sims_ui::art::Art,
    faces: Faces,
    thumbnails: Thumbnails,
    /// The careers of `work.iff`, for what the job panel shows the next
    /// level needs and Child Report Card grades.
    careers: Careers,
    /// Superstar fame progression data (`GameData/fame.iff`).
    fame: Fame,
    /// The curves and constants the house panel's ratings are worked out
    /// with.
    house: house::Tuning,
    /// Which of the lot's object types the Upkeep rating counts, read
    /// when the house panel first shows: the viewer's world does not
    /// change, so once.
    kinds: Option<house::Kinds>,
    /// The household's member GUIDs, in the neighborhood's order.
    members: Vec<u32>,
    /// Each lot's zoning from the neighborhood (`0x42b9e3`: 1 residential).
    zoning: BTreeMap<i16, i32>,
    /// What the relationship panel needs from outside the world.
    known: Acquaintances,
    /// Neighborhood family surnames (`0x4e9af8`), keyed by family ID.
    family_names: BTreeMap<i32, String>,
    /// The help balloons' texts.
    texts: Texts,
    /// The Options panel's coordinates and labels (`UIText.iff STR# 145`).
    options_texts: OptionsTexts,
    pub controls: Controls,
    items: Vec<Item>,
    /// The dialog the world waits on, until it is answered here.
    message: Option<Message>,
    dialog: Option<dialog::Layout>,
    /// The job as it stood when the open job gadget's balloon was
    /// pressed, which the balloon keeps showing (`0x530af1`).
    job_help: Option<hud::JobHelpPress>,
}

/// Whose a left press is ([`Hud::left_press`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftPress {
    /// The panel's or a dialog's: the view command to carry out, if any,
    /// and whether the panel changed.
    Panel {
        command: Option<ViewCommand>,
        changed: bool,
    },
    /// The lot's, for the drag; `changed` if an open help balloon shut.
    Lot { changed: bool },
}

impl Hud {
    /// Reads the art, the household of `house` from its neighborhood,
    /// with the portraits from the people's files (everyone `world`'s
    /// neighborhood records hold, for the relationship panel), and the
    /// dialog `world` waits on. The viewer never runs the world, so the dialog
    /// is read once.
    pub fn open(
        install: &Path,
        house: &Path,
        assets: &Assets,
        world: &sims_sim::World,
    ) -> Result<Self, String> {
        let install = Install::detect(install).map_err(|e| e.to_string())?;
        let ui = UiGraphics::open(&install).map_err(|e| e.to_string())?;
        let resources: Vec<i32> = hud::RESOURCES
            .iter()
            .chain(&options::RESOURCES)
            .chain(&dialog::RESOURCES)
            .chain(&thumbnail::RESOURCES)
            .copied()
            .collect();
        let mut art =
            sims_ui::art::Art::load(&ui, US_ENGLISH, &resources).map_err(|e| e.to_string())?;
        for id in hud::OPTIONAL_RESOURCES
            .iter()
            .chain(&options::HELP_RESOURCES)
            .copied()
        {
            art.load_optional(&ui, US_ENGLISH, id);
        }
        let neighborhood = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file is not in a Houses folder")?;
        let (neighborhood, neighborhood_file) =
            Neighborhood::open_with_file(neighborhood).map_err(|e| e.to_string())?;
        let number = neighborhood
            .houses()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|(_, path)| path.file_name() == house.file_name())
            .map(|(n, _)| n);
        let members = number
            .and_then(|n| neighborhood.family_in(n))
            .map(|(_, f)| f.members.clone())
            .unwrap_or_default();
        let zoning = neighborhood
            .zoning(u16::from(install.expansions.0))
            .map_err(|e| e.to_string())?;
        let mut people = members.clone();
        for record in world.neighbors.slots.iter().flatten() {
            if !people.contains(&record.guid) {
                people.push(record.guid);
            }
        }
        let faces =
            Faces::load(assets.index(), assets.catalog(), &people).map_err(|e| e.to_string())?;
        let careers = Careers::load(assets.index()).map_err(|e| e.to_string())?;
        let house =
            house::Tuning::load(assets.index(), assets.catalog()).map_err(|e| e.to_string())?;
        let family_names: BTreeMap<i32, String> = neighborhood
            .family_surnames_from_file(&neighborhood_file)
            .into_iter()
            .map(|(id, name)| (i32::from(id), name))
            .collect();
        let known = Acquaintances::read(
            assets.index(),
            assets.catalog(),
            install.expansions,
            friendship(assets)?,
        );
        // Without the balloons' or options' strings the HUD still opens with defaults.
        let texts = Texts::load(&install).unwrap_or_default();
        let fame = Fame::load(&install).unwrap_or_default();
        let options_texts = OptionsTexts::load(&install).unwrap_or_default();
        let options_state = options::OptionsState::load_install(&install).unwrap_or_default();
        let mut thumbnails = Thumbnails::default();
        let message = match dialog::pending(world) {
            Some(pending) => {
                let labels = Labels::load(&install).map_err(|e| e.to_string())?;
                let mut ctx = dialog::DialogContext {
                    faces: Some(&faces),
                    character_names: None,
                    thumbnails: Some(&mut thumbnails),
                    art: Some(&art),
                    careers: Some(&careers),
                    fame: Some(&fame),
                    families: None,
                    ui: Some(&ui),
                    known: Some(&known),
                    members: &members,
                };
                Message::read_with_context(
                    world,
                    assets.index(),
                    assets.catalog(),
                    &labels,
                    pending,
                    &mut ctx,
                )
                .map_err(|e| e.to_string())?
            }
            None => None,
        };
        Ok(Self {
            art,
            faces,
            thumbnails,
            careers,
            fame,
            house,
            kinds: None,
            members,
            zoning,
            known,
            family_names,
            texts,
            options_texts,
            // The strip opens as if Live had been pressed, with preferences
            // loaded from `UserData/Options.iff` (`Optn` 128, `0x4e6505`).
            controls: Controls {
                expanded: true,
                options: options_state,
                ..Controls::default()
            },
            items: Vec::new(),
            message,
            dialog: None,
            job_help: None,
        })
    }

    /// The active household's live member roster (`0x4e97dc`): reads the
    /// family named by global 9 from `world.families` when families are
    /// loaded, falling back to the neighborhood roster opened from disk.
    fn members<'a>(&'a self, world: &'a sims_sim::World) -> &'a [u32] {
        if world.families.is_empty() {
            return &self.members;
        }
        let id = i32::from(world.globals.get(9).copied().unwrap_or(0));
        if id == 0 {
            return &[];
        }
        world
            .families
            .iter()
            .find(|f| f.id == id)
            .map_or(&[], |f| f.members.as_slice())
    }

    /// Draws the panel over the lot in `canvas`.
    pub fn draw(
        &mut self,
        world: &sims_sim::World,
        view: &View,
        assets: &Assets,
        canvas: &mut Canvas,
    ) {
        sync_controls(&mut self.controls, world, &view.camera);
        let residential = is_residential(world, &self.zoning);
        let mut snapshot = Snapshot::read(world, self.members(world))
            .with_zoning(world, residential, self.known.friendship)
            .with_careers(&self.careers)
            .with_fame(world, &self.known, &self.fame);
        // The viewer plays no sounds, so a balloon this closes closes
        // silently.
        self.controls.follow(Selected::of(&snapshot));
        // The lookup goes through every neighborhood record, so only
        // while the panel shows it (before `help_stays_open`, so a
        // Relationships card balloon sees the live relations list).
        if self.controls.panel == Some(Panel::Relationships) {
            snapshot = snapshot
                .with_relations(world, self.members(world), &self.known)
                .with_relation_surnames(|fam_id| {
                    self.family_names.get(&fam_id).map(String::as_str)
                });
        }
        hud::clamp_pages(&mut self.controls, &snapshot, view.size);
        let relation_slot_missing = matches!(
            self.controls.help,
            Some(Help::Relation(slot))
                if hud::visible_relations(&snapshot, &self.controls, view.size)
                    .2
                    .get(usize::from(slot))
                    .is_none()
        );
        if let Some(help) = self.controls.help
            && (!hud::help_stays_open(help, &snapshot, self.controls.panel)
                || relation_slot_missing)
        {
            self.controls.help = None;
            self.job_help = None;
        }
        // The house's ratings only while its panel shows.
        if self.controls.expanded && self.controls.panel == Some(Panel::House) {
            let kinds = self.kinds.get_or_insert_with(|| {
                let mut kinds = house::Kinds::default();
                kinds.learn(world, assets.index(), assets.catalog());
                kinds
            });
            snapshot = snapshot.with_house(world, &self.house, kinds);
        }
        let visibility = lot_visibility(world, &self.zoning);
        self.items = hud::layout_with_options_lot(
            view.size,
            &snapshot,
            &self.controls,
            &self.options_texts,
            visibility,
            Some(&self.art),
        );
        if let Some(press) = &self.job_help {
            press.pin(&mut self.items);
        }
        hud::fit(&mut self.items, &self.art, &self.texts, &self.faces);
        let balloon_guids: Vec<u32> = hud::balloon_objects(&self.items).collect();
        for guid in balloon_guids {
            let _ = self
                .thumbnails
                .read_balloon(assets.index(), assets.catalog(), guid);
        }
        let (width, height) = (
            u32::try_from(canvas.width).unwrap_or(u32::MAX),
            u32::try_from(canvas.height).unwrap_or(u32::MAX),
        );
        let mut frame = match Frame::from_packed(width, height, std::mem::take(&mut canvas.color)) {
            Ok(frame) => frame,
            // A canvas the frame cannot take: leave it as drawn.
            Err(pixels) => {
                canvas.color = pixels;
                return;
            }
        };
        hud::draw_with_thumbnails(
            &mut frame,
            &self.art,
            &self.faces,
            Some(&self.thumbnails),
            &self.items,
            &self.controls,
        );
        self.dialog = self
            .message
            .as_ref()
            .and_then(|m| dialog::layout(view.size, m, &self.art));
        if let (Some(message), Some(layout)) = (&self.message, &self.dialog) {
            dialog::draw(
                &mut frame,
                &self.art,
                message,
                layout,
                self.controls.pointer,
            );
        }
        canvas.color = frame.into_packed();
    }

    /// Whether the panel covers `point` (canvas pixels), or a dialog is
    /// shown and takes every press: whether a press there is the panel's
    /// and the pointer there is off the lot. See [`covers`].
    pub fn covers(&self, point: [i32; 2]) -> bool {
        covers(self.dialog.is_some(), &self.items, point)
    }

    /// Moves the pointer; true if what it hovers changed or an open help
    /// balloon was dismissed by moving outside the subpanel (including onto
    /// the balloon itself, `0x51a0a2..0x51a0b5`, `0x51f1f2..0x51f3e5`,
    /// `0x51d2ee..0x51d359`).
    pub fn hover(&mut self, point: [i32; 2]) -> bool {
        let button = |pointer: Option<[i32; 2]>| {
            let layout = self.dialog.as_ref()?;
            let [x, y] = pointer?;
            layout.buttons.iter().position(|b| b.contains(x, y))
        };
        let before = (
            hud::hovered(&self.items, self.controls.pointer),
            hud::lit_relation(&self.items, self.controls.pointer),
            button(self.controls.pointer),
        );
        self.controls.pointer = Some(point);
        let hovered_changed = (
            hud::hovered(&self.items, self.controls.pointer),
            hud::lit_relation(&self.items, self.controls.pointer),
            button(self.controls.pointer),
        ) != before;
        let dismissed_live = self.controls.help.is_some()
            && !hud::in_subpanel(&self.items, point)
            && self.controls.help.take().is_some();
        // `0x517957..0x5179cd`: Options help balloons also dismiss when the
        // pointer leaves the Options panel (`cWinOptions`).
        let dismissed_options = self.controls.options.help.is_some()
            && !hud::in_options_panel(&self.items, point)
            && self.controls.options.help.take().is_some();
        hovered_changed || dismissed_live || dismissed_options
    }

    /// The pointer left the window: no button is hovered and any open Live or
    /// Options help balloon is dismissed (`0x51d2ee..0x51d317`,
    /// `0x517995..0x5179bd`). True if the frame changes.
    pub fn leave(&mut self) -> bool {
        let left = self.controls.pointer.take().is_some();
        let dismissed = self.dismiss_help();
        left || dismissed
    }

    /// Dismisses any open Live or Options help balloon (`0x50fb7f`). Returns
    /// true if one was open.
    pub fn dismiss_help(&mut self) -> bool {
        let live = self.controls.help.take().is_some();
        let opts = self.controls.options.help.take().is_some();
        live || opts
    }

    /// A left press at `point`: the panel's, as [`Hud::press`] takes it,
    /// if the panel or a dialog covers it ([`Hud::covers`]); otherwise the
    /// lot's, which shuts an open help balloon before the viewer's drag
    /// starts. A balloon over the lot is the lot's.
    pub fn left_press(&mut self, point: [i32; 2], world: &sims_sim::World) -> LeftPress {
        if self.covers(point) {
            let (command, changed) = self.press(point, world);
            return LeftPress::Panel { command, changed };
        }
        LeftPress::Lot {
            changed: self.dismiss_help(),
        }
    }

    /// A press at `point`: the view command to carry out, if any, and
    /// whether the panel changed. A gadget button's press is checked
    /// against `world` and the neighborhood's zoning (`0x40745f`) as they
    /// are at the press ([`hud::check_press`]). A refusal is silent: the
    /// viewer plays no sounds.
    pub fn press(
        &mut self,
        point: [i32; 2],
        world: &sims_sim::World,
    ) -> (Option<ViewCommand>, bool) {
        if let Some(layout) = &self.dialog {
            let Some(command) = dialog::press(layout, point) else {
                return (None, false);
            };
            eprintln!("not carried out, the simulation takes no commands yet: {command:?}");
            self.message = None;
            self.dialog = None;
            return (None, true);
        }
        let command = match hud::press(&self.items, point) {
            Some(command) => command,
            None => {
                if let Some(panel) = hud::disabled_panel(&self.items, point) {
                    let snapshot = Snapshot::read(world, self.members(world));
                    if Selected::of(&snapshot) == Selected::Human {
                        Command::OpenPanel(panel)
                    } else {
                        return (None, false);
                    }
                } else {
                    // A press the panel takes outside the subpanel shuts
                    // an open balloon, where one lies over the panel too:
                    // the balloon takes no press ([`hud::covers`]).
                    let dismissed = !hud::in_subpanel(&self.items, point) && self.dismiss_help();
                    return (None, dismissed);
                }
            }
        };
        let residential = is_residential(world, &self.zoning);
        let mut snapshot = Snapshot::read(world, self.members(world))
            .with_zoning(world, residential, self.known.friendship)
            .with_careers(&self.careers)
            .with_fame(world, &self.known, &self.fame);
        if self.controls.panel == Some(Panel::Relationships) {
            snapshot = snapshot
                .with_relations(world, self.members(world), &self.known)
                .with_relation_surnames(|fam_id| {
                    self.family_names.get(&fam_id).map(String::as_str)
                });
        }
        let selected = Selected::of(&snapshot);
        let command = match command {
            Command::Help(help) => {
                if !takes_help(&self.controls, help, &snapshot) {
                    return (None, false);
                }
                if let Help::Relation(slot) = help {
                    let Some((hit_slot, hit_guid)) = hud::relation_at(&self.items, point) else {
                        return (None, false);
                    };
                    if hit_slot != slot {
                        return (None, false);
                    }
                    let size = self
                        .items
                        .iter()
                        .find(|i| i.kind == hud::Kind::Stretched(hud::id::STRIP))
                        .map_or([800, 600], |i| {
                            [
                                i.rect.x.saturating_add(i.rect.width),
                                i.rect.y.saturating_add(i.rect.height),
                            ]
                        });
                    if hud::visible_relations(&snapshot, &self.controls, size)
                        .2
                        .get(usize::from(slot))
                        .is_none_or(|r| r.guid != hit_guid)
                    {
                        return (None, false);
                    }
                }
                command
            }
            other => hud::check_press(other, selected, residential),
        };
        if let Command::SetMode(mode @ (Mode::Live | Mode::Options)) = command {
            let changed = self.controls.mode != mode
                || !self.controls.expanded
                || self.controls.help.is_some()
                || self.controls.options.help.is_some();
            if mode == Mode::Options
                && (self.controls.mode != Mode::Options || !self.controls.expanded)
            {
                self.controls.options.tab = None;
            }
            self.controls.mode = mode;
            self.controls.expanded = true;
            self.controls.help = None;
            self.controls.options.help = None;
            return (None, changed);
        }
        if command.changes_simulation() {
            eprintln!("not carried out, the simulation takes no commands yet: {command:?}");
            let before = self.controls.help;
            self.controls.apply(&command);
            return (None, self.controls.help != before);
        }
        let view = match command {
            Command::Camera(Camera::ZoomIn) => Some(ViewCommand::ZoomIn),
            Command::Camera(Camera::ZoomOut) => Some(ViewCommand::ZoomOut),
            // The control panel's handler (0x53a2c3) turns the view by the
            // button pressed. The button at [panel+0xd8] (x 9, y 127,
            // 0x537c3d; kRotRight) adds 1 to the rotation (0x53a369 →
            // 0x4cedac: inc, and 3). The one at [panel+0xdc] (x 43,
            // 0x537c52) takes 1 off (0x53a383 → 0x4ced90). `Rotate(true)`
            // is +1 here, as `sims_game`'s `Move::Rotate(true)` and
            // Shift+Right (0x4d1600..0x4d1634 → 0x4cedac) are.
            Command::Camera(Camera::RotateRight) => Some(ViewCommand::Rotate(true)),
            Command::Camera(Camera::RotateLeft) => Some(ViewCommand::Rotate(false)),
            Command::Camera(Camera::FloorUp) => Some(ViewCommand::LevelUp),
            Command::Camera(Camera::FloorDown) => Some(ViewCommand::LevelDown),
            Command::Camera(Camera::Walls(w)) => Some(ViewCommand::Walls(match w {
                UiWalls::Up => Walls::Up,
                UiWalls::Cutaway => Walls::Cutaway,
                UiWalls::Down => Walls::Down,
            })),
            Command::Camera(Camera::Photo) => Some(ViewCommand::Save),
            Command::Camera(Camera::Roof) => {
                eprintln!("the viewer draws no roofs yet");
                None
            }
            Command::OpenHelp => {
                eprintln!("the viewer shows no Help System dialog yet");
                None
            }
            _ => None,
        };
        let before = self.controls;
        self.controls.apply(&command);
        // A job gadget's balloon is filled once, at the press (`0x530af1`).
        if let Command::Help(_) = command {
            self.job_help = hud::JobHelpPress::take(self.controls.help, &snapshot);
        }
        (view, self.controls != before)
    }
}

/// Whether `world`'s lot (global 10) is residential (`0x40745f`): lot 0
/// counts as residential, otherwise its zoning in `zoning` (`0x42b9e3`) is 1.
fn is_residential(world: &sims_sim::World, zoning: &BTreeMap<i16, i32>) -> bool {
    let lot = world.globals.get(10).copied().unwrap_or(0);
    lot == 0 || zoning.get(&lot) == Some(&1)
}

/// Computes per-lot Options visibility (`0x4f2490..0x4f24e7`,
/// `0x5177aa..0x517833`) from `world`'s lot number (global 10), family ID
/// (global 9), and neighborhood zoning table.
fn lot_visibility(world: &sims_sim::World, zoning: &BTreeMap<i16, i32>) -> options::LotVisibility {
    let lot_id = world.globals.get(10).copied().unwrap_or(0);
    let lot_zoning = if lot_id == 0 {
        Some(1)
    } else {
        zoning.get(&lot_id).copied()
    };
    let has_family = world.globals.get(9).copied().unwrap_or(0) != 0;
    // `0x4f1b5f..0x4f1b76`, `0x4f24b5..0x4f24cd`: edit mode is active when
    // global 32 is 1 or on any vacant zoned / special-neighborhood lot.
    let edit_mode = world.globals.get(32).copied().unwrap_or(0) == 1
        || (!has_family
            && (lot_zoning.unwrap_or(0) != 0 || matches!(lot_id, 21..=30 | 40..=48 | 81..=99)));
    options::LotVisibility::for_lot(lot_id, lot_zoning, has_family, edit_mode)
}

/// Syncs the viewer's HUD camera and speed controls from `world` and `camera`.
fn sync_controls(controls: &mut Controls, world: &sims_sim::World, camera: &sims_render::Camera) {
    controls.camera = hud::CameraState {
        floor: u8::try_from(camera.level).unwrap_or(1),
        // The viewer leaves the floor moves alone.
        floor_up: true,
        walls: match camera.walls {
            Walls::Up => UiWalls::Up,
            Walls::Cutaway => UiWalls::Cutaway,
            Walls::Down => UiWalls::Down,
        },
        roof: false,
        zoom_in: camera.zoom != Zoom::Near,
        zoom_out: camera.zoom != Zoom::Far,
    };
    controls.speed = hud::speed_for(world);
}

/// The autonomy tuning's friendship threshold, which the relationship
/// panel's smileys need. The viewer may show a snapshot or a house file
/// it did not boot, so it links the global file alone, which holds the
/// tuning, and reads it as the lot does
/// (`sims_vm::Program::autonomy_constants`).
fn friendship(assets: &Assets) -> Result<i32, String> {
    let program =
        sims_vm::Program::link(assets.index(), assets.catalog(), []).map_err(|e| e.to_string())?;
    Ok(program.autonomy_constants().friendship_threshold)
}

/// Whether the panel laid out as `items`, or a dialog shown (`dialog`,
/// which takes every press), covers `point`. A help balloon does not: in
/// 1.91 it hands every press, release and move of the pointer to the lot
/// view, its parent ([`hud::covers`]). So a press on a balloon over the
/// lot is the lot's (the viewer's drag, which shuts the balloon), and the
/// cutaway follows the pointer over it, as `sims-game` does.
fn covers(dialog: bool, items: &[Item], point: [i32; 2]) -> bool {
    dialog || hud::covers(items, point)
}

/// Whether a help press is taken: on the strip expanded in Live mode
/// ([`Controls::takes_help_press`], as the game's HUD checks it), for a
/// balloon that still fits what the panel shows. A press laid out before
/// the strip collapsed or the mode changed is refused.
fn takes_help(controls: &Controls, help: Help, snapshot: &Snapshot) -> bool {
    controls.takes_help_press() && hud::help_matches_snapshot(help, snapshot, controls.panel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_ui::command::Speed;
    use sims_ui::hud::{Kind, id};

    #[test]
    fn paused_viewer_snapshot_highlights_its_own_speed() {
        let mut world = sims_sim::World::empty();
        world.globals.resize(19, 0);
        world.globals[16] = sims_sim::speed::FAST;
        world.globals[17] = 1; // paused
        world.globals[18] = -1;

        let camera = View::new([800, 600], [0, 0], 0).camera;
        let mut controls = Controls::default();
        sync_controls(&mut controls, &world, &camera);
        assert_eq!(controls.speed, Some(Speed::Fast));

        let snapshot = Snapshot::read(&world, &[]);
        assert!(snapshot.paused);
        let items = hud::layout([800, 600], &snapshot, &controls);
        let selected_ids: Vec<i32> = items
            .iter()
            .filter_map(|i| match i.kind {
                Kind::Button {
                    id, selected: true, ..
                } if matches!(id, id::NORMAL | id::FAST | id::ULTRA) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(selected_ids, [id::FAST]);

        // While idle-speed is active (global 18 >= 0), highlights the saved
        // return speed (0x46d7cc / 0x46d7d6).
        world.globals[16] = sims_sim::speed::IDLE;
        world.globals[18] = sims_sim::speed::ULTRA;
        sync_controls(&mut controls, &world, &camera);
        assert_eq!(controls.speed, Some(Speed::Ultra));

        // An unrecognized speed highlights none (0x53b156).
        world.globals[16] = 0;
        world.globals[18] = -1;
        sync_controls(&mut controls, &world, &camera);
        assert_eq!(controls.speed, None);
    }

    /// A viewer HUD with `items` laid out and nothing read from an
    /// install.
    fn bare_hud(items: Vec<Item>) -> Hud {
        Hud {
            art: sims_ui::art::Art::default(),
            faces: Faces::default(),
            thumbnails: Thumbnails::default(),
            careers: Careers::default(),
            fame: Fame::default(),
            house: house::Tuning::default(),
            kinds: None,
            members: Vec::new(),
            zoning: BTreeMap::new(),
            known: Acquaintances::default(),
            family_names: BTreeMap::new(),
            texts: Texts::default(),
            options_texts: OptionsTexts::default(),
            controls: Controls::default(),
            items,
            message: None,
            dialog: None,
            job_help: None,
        }
    }

    /// The viewer routes presses and the cutaway's pointer as `sims-game`
    /// does: a help balloon over the lot is the lot's (a press there shuts
    /// it and the drag starts), a balloon over the panel is the panel's (a
    /// press there shuts it too, outside the subpanel), and a dialog takes
    /// every press.
    #[test]
    fn a_balloon_over_the_lot_is_the_lots_and_a_dialog_takes_every_press() {
        use sims_ui::frame::Rect;
        let back = Rect::new(0, 450, 800, 150);
        let laid = sims_ui::balloon::lay_out(
            &sims_ui::art::Art::default(),
            &sims_ui::balloon::Text::default(),
            Rect::new(400, 500, 400, 100),
        );
        let balloon = laid.rect;
        let items = [
            Item {
                rect: back,
                kind: Kind::Image(1),
                command: None,
            },
            Item {
                rect: balloon,
                kind: Kind::Balloon(laid),
                command: None,
            },
        ];
        assert!(balloon.y < back.y && balloon.y + balloon.height > back.y);
        let above = [balloon.x + 5, balloon.y + 1];
        let over_panel = [balloon.x + 5, back.y + 1];
        assert!(hud::on_balloon(&items, above));
        assert!(!covers(false, &items, above));
        assert!(covers(false, &items, over_panel));
        assert!(!covers(false, &items, [5, 5]));
        assert!(covers(true, &items, above) && covers(true, &items, [5, 5]));

        let world = sims_sim::World::empty();
        let mut hud = bare_hud(items.to_vec());
        let open = Some(Help::Sign(1));
        // On the balloon over the lot: the lot's, and the balloon shuts.
        hud.controls.help = open;
        assert_eq!(
            hud.left_press(above, &world),
            LeftPress::Lot { changed: true }
        );
        assert_eq!(hud.controls.help, None);
        assert_eq!(
            hud.left_press(above, &world),
            LeftPress::Lot { changed: false }
        );
        // On the balloon where the panel lies under it: the panel's, which
        // shuts it as any press on the panel outside the subpanel does.
        hud.controls.help = open;
        assert_eq!(
            hud.left_press(over_panel, &world),
            LeftPress::Panel {
                command: None,
                changed: true
            }
        );
        assert_eq!(hud.controls.help, None);
    }

    #[test]
    fn viewer_zoning_distinguishes_residential_and_community_lots() {
        let zoning = BTreeMap::from([(5, 1), (7, 2)]);
        let mut world = sims_sim::World::empty();
        world.globals.resize(11, 0);
        // Lot 0 counts as residential (0x40745f).
        assert!(is_residential(&world, &zoning));
        world.globals[10] = 5;
        assert!(is_residential(&world, &zoning));
        // Community lot 7 and unzoned lot 99 are non-residential.
        world.globals[10] = 7;
        assert!(!is_residential(&world, &zoning));
        world.globals[10] = 99;
        assert!(!is_residential(&world, &zoning));
    }

    #[test]
    fn viewer_lot_visibility_hides_free_will_on_downtown_vacation_and_magic_lots() {
        let zoning = BTreeMap::from([(5, 1), (25, 2), (42, 2), (85, 2), (95, 2)]);
        let mut world = sims_sim::World::empty();
        world.globals.resize(11, 0);
        world.globals[9] = 1; // visiting family present

        world.globals[10] = 5;
        let res = lot_visibility(&world, &zoning);
        assert!(res.can_save && res.show_free_will && res.show_reset_tutorial);

        for lot in [25, 85, 95] {
            world.globals[10] = lot;
            let vis = lot_visibility(&world, &zoning);
            assert!(!vis.can_save && !vis.show_free_will && !vis.show_reset_tutorial);
        }

        // Community lot 42 hides Save (when visiting) and Reset Tutorial, but shows Free Will.
        world.globals[10] = 42;
        let comm = lot_visibility(&world, &zoning);
        assert!(!comm.can_save && comm.show_free_will && !comm.show_reset_tutorial);

        // Opening Downtown 25 without a family enters edit mode (`can_save = true`, Free Will hidden).
        world.globals[9] = 0;
        world.globals[10] = 25;
        let dt_edit = lot_visibility(&world, &zoning);
        assert!(dt_edit.can_save && !dt_edit.show_free_will && !dt_edit.show_reset_tutorial);
    }

    #[test]
    fn viewer_takes_help_presses_only_on_the_expanded_live_strip() {
        let mut snapshot = Snapshot::read(&sims_sim::World::empty(), &[]);
        snapshot.residents.push(sims_ui::household::Resident {
            object: 21,
            guid: 21,
            motives: [50.; 16],
            personality: [0; 5],
            zodiac: None,
            skills: [0; 6],
            job: [0; 2],
            has_career: false,
            needs: [0; 6],
            child: false,
            school_age: false,
            female: false,
            pet: false,
            pet_kind: None,
            performance: 0,
            school_grade: String::new(),
            fame_score: 0,
            fame_level: 0,
            fame_title: String::new(),
            fame_needs: [0; 6],
            fame_friends_text: String::new(),
            work: sims_ui::household::Work::default(),
            interests: [0; 19],
            portrait_words: [0; 2],
            sign_word: 0,
        });
        // A portrait's balloon fits while its person is in the family.
        let help = Help::Portrait {
            object: 21,
            guid: 21,
            sign: 0,
        };
        let mut controls = Controls {
            expanded: true,
            mode: Mode::Live,
            ..Controls::default()
        };
        assert!(takes_help(&controls, help, &snapshot));
        controls.expanded = false;
        assert!(!takes_help(&controls, help, &snapshot));
        controls.expanded = true;
        for mode in [Mode::Buy, Mode::Build, Mode::Options] {
            controls.mode = mode;
            assert!(!takes_help(&controls, help, &snapshot), "{mode:?}");
        }
        controls.mode = Mode::Live;
        snapshot.residents.clear();
        assert!(!takes_help(&controls, help, &snapshot));
    }
}
