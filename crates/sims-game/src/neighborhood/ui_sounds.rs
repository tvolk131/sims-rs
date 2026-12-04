//! The interface sounds of the neighborhood, the Family Bin and
//! Create-a-Family (the 1.91 sound audit's N1–N8), each from the interface
//! (object −4, `0x57a54c`).
//!
//! Every map screen sets the button defaults (`0x5e48c5`) on entry, with
//! `UI_Nhood_click` for the press (`0x54a237`, `0x55170b`, `0x5569a2`,
//! `0x55e901`, `0x564a0d`, `0x568b87`), and puts `UI_click` back on
//! leaving (`0x54aeb5`, `0x55225f`, `0x557d88`, `0x55f619`, `0x5653bb`,
//! `0x5698bb`). The Family Bin, Create-a-Family, Create-a-Sim, the
//! Credits and the message boxes run modally on top (`0x5dab4b`) and set
//! no defaults of their own, so their enabled buttons press
//! `UI_Nhood_click` too, and their disabled ones `UI_error` (mask 9,
//! `0x5e4478`). The per-button names (`0x5e4931` at `0x54aaf7` and ten
//! more sites) are the same `UI_Nhood_click`.
//!
//! The functions here decide a sound from what `sims_ui` reports; the
//! shell plays them (`NeighborhoodShell::play_ui`).

use super::*;
use crate::hud::{CLICK, ERROR};
use crate::text_field_sounds::{NHOOD_TEXT_ERROR, name_filter_refuses};
use sims_ui::caf::{
    CafCommand, CafController, CafLayout, CafScreen, ControlId, FocusField, MemberKind, TRAIT_MAX,
};
use sims_ui::family_bin::{FamilyBinLayout, MAX_PORTRAITS, ROW_HEIGHT, ROW_WIDTH};
use sims_ui::neighborhood::BarButton;
use sims_ui::travel::ControlPlacement;

/// The neighborhood's button press (`0x6cd93c`).
pub const NHOOD_CLICK: &str = "UI_Nhood_click";
/// A lot entered in browsing (`0x6cdc2c`, event 4 of the lot buttons).
pub const NHOOD_ROLLOVER: &str = "UI_Nhood_rollover";
/// Bulldoze mode armed (`0x6cda5c`).
pub const BDOZE: &str = "UI_Nhood_bdoze";
/// Bulldoze (or Rezone) mode left (`0x6cda6c`).
pub const BDOZE_CANCEL: &str = "UI_Nhood_bdoze_cancel";
/// A house demolished (`0x6cda44`).
pub const BDOZE_DEMOLISH: &str = "UI_Nhood_bdoze_demolish";
/// A household evicted (`0x6cdd70`).
pub const BDOZE_EVICT: &str = "UI_Nhood_bdoze_evict";
/// A personality point moved (`0x6ce1bc`).
pub const CAC_PERSONPTS: &str = "UI_CAC_personpts";
/// A personality point wanted with none left (`0x6ce1d0`).
pub const CAC_POINT_ERROR: &str = "UI_nhood_error";
/// The Create-a-Sim body arrows' press (`0x6cd6e8`).
pub const CAC_CYCLE_PARTS: &str = "UI_CAC_CycleParts";
/// The Create-a-Sim head arrows' press (`0x6cd6d4`).
pub const CAC_CYCLE_HEAD: &str = "UI_CAC_Cyclehead";

/// Every name the neighborhood plays, for the install check.
pub const ALL: [&str; 13] = [
    NHOOD_CLICK,
    NHOOD_ROLLOVER,
    BDOZE,
    BDOZE_CANCEL,
    BDOZE_DEMOLISH,
    BDOZE_EVICT,
    CAC_PERSONPTS,
    CAC_POINT_ERROR,
    CAC_CYCLE_PARTS,
    CAC_CYCLE_HEAD,
    NHOOD_TEXT_ERROR,
    CLICK,
    ERROR,
];

/// A mask-9 button's press (`0x5e4478`): the screen's click when it is
/// enabled, `UI_error` when it is not.
pub fn press(enabled: bool, click: &'static str) -> &'static str {
    if enabled { click } else { ERROR }
}

/// The press on the neighborhood bar's button `hit`, if one is hit.
pub fn bar_press(hit: Option<BarButton>, state: &NeighborhoodState) -> Option<&'static str> {
    hit.map(|button| press(button.is_enabled(state), NHOOD_CLICK))
}

/// The press on a destination bar's control `hit` (and the Magic Town
/// picker's filters), if one is hit.
pub fn travel_press(hit: Option<ControlPlacement>) -> Option<&'static str> {
    hit.map(|control| press(control.enabled, NHOOD_CLICK))
}

/// Whether the lot buttons roll over in `mode`. `0x54f14e` gives them
/// `UI_Nhood_rollover` and `UI_Nhood_click`, mask 5, in lot mode 0 (the
/// browsing and Move In modes, `0x54f16b`), and mask 1 in Bulldoze and
/// Rezone (lot mode 1, `0x54c263`, `0x55b2ab`): the press clicks either
/// way, and a disabled lot (bit 8 outside both masks) is silent.
pub fn lots_roll_over(mode: &NeighborhoodMode) -> bool {
    !matches!(mode, NeighborhoodMode::Bulldoze | NeighborhoodMode::Rezone)
}

/// What toggling Bulldoze plays (`0x54c221` and the other screens' mode
/// setters): `UI_Nhood_bdoze` when it arms (`0x54c3a4`, `0x554752`,
/// `0x55b815`, `0x5619dd`, `0x5666c2`, `0x56b321`) and
/// `UI_Nhood_bdoze_cancel` when it ends (`0x54c275`, `0x554582`,
/// `0x55b328`, `0x5617e3`, `0x566593`, `0x56b1f2`). A destination's bar
/// handler while bulldozing (`0x54c1c9`, `0x5544c0`, and Studio Town's
/// and Vacation's) plays the cancel once more after it calls the setter
/// for the Bulldoze button (`0x54c1ee`, `0x5544f7`, `0x56650c`,
/// `0x56b16b`).
pub fn bulldoze_toggle(destination: bool, was_on: bool) -> &'static [&'static str] {
    match (was_on, destination) {
        (false, _) => &[BDOZE],
        (true, false) => &[BDOZE_CANCEL],
        (true, true) => &[BDOZE_CANCEL, BDOZE_CANCEL],
    }
}

/// What toggling Rezone plays (`0x55b2ab`): nothing when it arms, the
/// cancel when it ends (`0x55b328`).
pub fn rezone_toggle(was_on: bool) -> &'static [&'static str] {
    if was_on { &[BDOZE_CANCEL] } else { &[] }
}

/// What Escape plays as it takes a map screen out of `mode`: the screens'
/// key handlers (Downtown `0x54c985`, Studio Town `0x566cb4`, Vacation
/// `0x56b934`, Magic Town `0x554de2`, the main map `0x55c5c2` and the
/// classic map `0x56220a`) call their mode setter with 0 and play nothing
/// themselves, never `UI_click`. The setter plays the cancel once when it
/// leaves Bulldoze, or the main map's Rezone (`0x54c275`, `0x56659b`,
/// `0x56b1fa`, `0x554582`, `0x55b328`, `0x5617e3`), unlike the bar's
/// second cancel ([`bulldoze_toggle`]).
pub fn escape_mode(mode: &NeighborhoodMode) -> Option<&'static str> {
    matches!(mode, NeighborhoodMode::Bulldoze | NeighborhoodMode::Rezone).then_some(BDOZE_CANCEL)
}

/// Bulldozing a lot with no house: the cancel at once and, after the
/// notice, the bulldoze again (`0x558876`/`0x5588a3`, `0x54b674`/`0x54b6a1`,
/// `0x552a66`/`0x552a93`, `0x56032a`/`0x560359`, `0x5659fe`/`0x565a2b`).
/// Vacation Island shows no notice and plays both at once (`0x56a1c1`,
/// `0x56a1d5`). Returns the sounds now and the one for the notice's close.
pub fn unbuilt_bulldoze(kind: NeighborhoodKind) -> (&'static [&'static str], Option<&'static str>) {
    if kind == NeighborhoodKind::Vacation {
        (&[BDOZE_CANCEL, BDOZE], None)
    } else {
        (&[BDOZE_CANCEL], Some(BDOZE))
    }
}

/// The eviction's sound, `demolish` when the chained bulldoze question was
/// answered Yes: the main maps (`0x5589ee`/`0x5589ff`, `0x5604bc`/`0x5604cd`),
/// Magic Town (`0x552c17`/`0x552c28`) and Vacation's visitors
/// (`0x56a364`/`0x56a375`). Downtown's and Studio Town's eviction branches
/// play nothing (`0x54b75c`).
pub fn evict(kind: NeighborhoodKind, demolish: bool) -> Option<&'static str> {
    match kind {
        NeighborhoodKind::Downtown | NeighborhoodKind::StudioTown => None,
        _ if demolish => Some(BDOZE_DEMOLISH),
        _ => Some(BDOZE_EVICT),
    }
}

/// Whether `(x, y)` is on one of a Family Bin row's member portraits,
/// laid out as `sims_ui::family_bin` draws them (`0x5429a6`, `0x542ccd`).
fn on_member_portrait(row: Rect, members: usize, magic: bool, x: i32, y: i32) -> bool {
    let native = row.width >= ROW_WIDTH && row.height >= ROW_HEIGHT;
    let size = if native {
        45
    } else {
        (row.height - 18).clamp(18, 42)
    };
    let start_x = row.x
        + if native {
            110
        } else {
            ((i64::from(row.width) * 18) / 100) as i32
        };
    let top = row.y + if native { 16 } else { row.height - size - 3 };
    let funds_x = row.x
        + if native {
            if magic { 516 } else { 548 }
        } else {
            ((i64::from(row.width) * 70) / 100) as i32
        };
    (0..members.min(MAX_PORTRAITS))
        .map(|i| start_x + i as i32 * (size + 3))
        .take_while(|&px| px + size <= funds_x - 8)
        .any(|px| Rect::new(px, top, size, size).contains(x, y))
}

/// The press on the Family Bin at `(x, y)`, as `FamilyBin::press` sorts
/// it: an action button clicks, or errs when disabled (`0x563dae`); a
/// family row clicks (`0x542ba0`); the scrollbar (`0x5e9b3f`) and the
/// member portraits (mask 0, `0x5431e5`) are silent.
pub fn family_bin_press(
    bin: &FamilyBin,
    view: &FamilyBinView<'_>,
    frame_size: [u32; 2],
    x: i32,
    y: i32,
) -> Option<&'static str> {
    let layout = FamilyBinLayout::compute(
        frame_size[0],
        frame_size[1],
        view.families.len(),
        bin.scroll_offset(),
        view.mode,
    );
    let has_selection = bin.selected_family(view.families).is_some();
    if let Some(button) = layout.hit_button(x, y) {
        return Some(press(button.is_enabled(has_selection), NHOOD_CLICK));
    }
    if let Some(sb) = layout.scrollbar
        && sb.track.contains(x, y)
    {
        return None;
    }
    family_bin_row(&layout, bin, view, x, y)
}

/// The double-click on a Family Bin row: its second press.
pub fn family_bin_row_double_click(
    bin: &FamilyBin,
    view: &FamilyBinView<'_>,
    frame_size: [u32; 2],
    x: i32,
    y: i32,
) -> Option<&'static str> {
    let layout = FamilyBinLayout::compute(
        frame_size[0],
        frame_size[1],
        view.families.len(),
        bin.scroll_offset(),
        view.mode,
    );
    family_bin_row(&layout, bin, view, x, y)
}

fn family_bin_row(
    layout: &FamilyBinLayout,
    bin: &FamilyBin,
    view: &FamilyBinView<'_>,
    x: i32,
    y: i32,
) -> Option<&'static str> {
    let slot = layout.hit_row(x, y)?;
    let family = view.families.get(bin.scroll_offset() + slot)?;
    let magic = view.mode == FamilyBinMode::MagicTown;
    let row = layout.row_rects[slot];
    (!on_member_portrait(row, family.members.len(), magic, x, y)).then_some(NHOOD_CLICK)
}

/// What Create-a-Family's controls enable, read before a press changes
/// them (`sims_ui::caf`'s drawing rules).
struct CafEnables {
    add: bool,
    delete: bool,
    edit: bool,
    family_done: bool,
    sim_done: bool,
}

impl CafEnables {
    fn of(ctrl: &CafController) -> Self {
        let family = ctrl.family();
        let selected = ctrl.selected_member().and_then(|i| family.members.get(i));
        Self {
            add: ctrl.can_click_add_sim(),
            delete: selected.is_some(),
            edit: selected.is_some_and(|m| m.kind == MemberKind::Sim),
            family_done: family.can_finish(),
            sim_done: ctrl.editing_sim().is_some_and(|sim| {
                !sim.first_name.trim().is_empty()
                    && sim.appearance.head_count > 0
                    && sim.appearance.body_count > 0
            }),
        }
    }
}

/// Whether `(x, y)` lands in the focused screen's text fields, which take
/// the press before any control (`handle_family_click`,
/// `handle_sim_click`).
fn in_text_field(ctrl: &CafController, layout: &CafLayout, x: i32, y: i32) -> bool {
    if ctrl.confirm().is_some() {
        return false;
    }
    match ctrl.screen() {
        CafScreen::Family => {
            layout.family_name_field.contains(x, y) || layout.family_bio_field.contains(x, y)
        }
        CafScreen::EditSim => {
            layout.sim_name_field.contains(x, y) || layout.sim_bio_field.contains(x, y)
        }
    }
}

/// The personality bar's level a press at `x` asks for, as
/// `CafController` reads it.
fn trait_target(layout: &CafLayout, index: usize, x: i32) -> u8 {
    let rect = layout.trait_sliders[index];
    if rect.width <= 0 {
        return 0;
    }
    let rel = x - rect.x;
    if rel <= 0 {
        0
    } else {
        let pip = ((i64::from(rel) * i64::from(TRAIT_MAX)) / i64::from(rect.width)) + 1;
        pip.clamp(1, i64::from(TRAIT_MAX)) as u8
    }
}

/// Presses Create-a-Family (or Create-a-Sim) at `(x, y)`, returning its
/// command and its sound (`double` for the second press of a
/// double-click).
///
/// - The head arrows press `UI_CAC_Cyclehead` and the body arrows
///   `UI_CAC_CycleParts` (`0x546427..0x546448`, `0x546401..0x546422`).
/// - A personality bar (`0x5631c8`, mask cleared at `0x562c83`) plays
///   `UI_CAC_personpts` when its level moves (`0x563246`) and
///   `UI_nhood_error` when it wants a point and none is left
///   (`0x563221`); at its end it is silent.
/// - The turntable preview is silent (mask 0, `0x5464dd`), as are the
///   text fields.
/// - The rotate buttons and the zodiac badge have no verified 1.91
///   button and stay silent.
/// - Every other control is a mask-9 button: `UI_Nhood_click`, or
///   `UI_error` while it is disabled.
pub fn caf_press(
    ctrl: &mut CafController,
    x: i32,
    y: i32,
    frame_size: [u32; 2],
    double: bool,
) -> (Option<CafCommand>, Option<&'static str>) {
    let layout = CafLayout::compute(frame_size[0], frame_size[1]);
    let enables = CafEnables::of(ctrl);
    let field = in_text_field(ctrl, &layout, x, y);
    let before = ctrl.editing_sim().map(|sim| sim.personality.values());
    let cmd = if double {
        ctrl.pointer_double_click(x, y, frame_size)
    } else {
        ctrl.pointer_down(x, y, frame_size)
    };
    if field {
        return (cmd, None);
    }
    let sound = match ctrl.hovered() {
        None | Some(ControlId::RotateLeft | ControlId::RotateRight | ControlId::ZodiacBadge) => {
            None
        }
        Some(ControlId::HeadPrev | ControlId::HeadNext) => Some(CAC_CYCLE_HEAD),
        Some(ControlId::BodyPrev | ControlId::BodyNext) => Some(CAC_CYCLE_PARTS),
        Some(ControlId::TraitSlider(trait_)) => {
            let i = trait_.index();
            let after = ctrl.editing_sim().map(|sim| sim.personality.values());
            match (before, after) {
                (Some(b), Some(a)) if a[i] != b[i] => Some(CAC_PERSONPTS),
                (Some(b), Some(_)) if trait_target(&layout, i, x) > b[i] => Some(CAC_POINT_ERROR),
                _ => None,
            }
        }
        Some(ControlId::FamilyAdd) => Some(press(enables.add, NHOOD_CLICK)),
        Some(ControlId::FamilyDelete) => Some(press(enables.delete, NHOOD_CLICK)),
        Some(ControlId::FamilyEdit) => Some(press(enables.edit, NHOOD_CLICK)),
        Some(ControlId::FamilyDone) => Some(press(enables.family_done, NHOOD_CLICK)),
        Some(ControlId::SimDone) => Some(press(enables.sim_done, NHOOD_CLICK)),
        Some(
            ControlId::FamilyCancel
            | ControlId::MemberSlot(_)
            | ControlId::SimAdult
            | ControlId::SimChild
            | ControlId::SimLight
            | ControlId::SimMedium
            | ControlId::SimDark
            | ControlId::SimMale
            | ControlId::SimFemale
            | ControlId::SimCancel
            | ControlId::DialogPrimary
            | ControlId::DialogSecondary,
        ) => Some(NHOOD_CLICK),
    };
    (cmd, sound)
}

/// Types `ch` into Create-a-Family's focused field, returning whether it
/// went in and the field's error sound. The family name's filter refuses
/// `0x675574`'s characters with `+0x1a8` (`0x5f298d`, on at `0x548930`);
/// a character with no room left plays `+0x19c` (`0x5f29c3`). All three
/// 1.91 fields hold `UI_NHood_error` (`0x546636`, `0x546783`, `0x548894`,
/// `0x5488aa`). The family bio has no 1.91 field and stays silent.
pub fn caf_key_char(ctrl: &mut CafController, ch: char) -> (bool, Option<&'static str>) {
    if ctrl.confirm().is_some() {
        return (ctrl.key_char(ch), None);
    }
    let field = (ctrl.screen(), ctrl.focus());
    if field == (CafScreen::Family, FocusField::FamilyLastName) && name_filter_refuses(ch) {
        return (false, Some(NHOOD_TEXT_ERROR));
    }
    let typed = ctrl.key_char(ch);
    let full = !typed && !ch.is_control();
    let sound = match field {
        (CafScreen::Family, FocusField::FamilyLastName)
        | (CafScreen::EditSim, FocusField::SimFirstName | FocusField::SimBio)
            if full =>
        {
            Some(NHOOD_TEXT_ERROR)
        }
        _ => None,
    };
    (typed, sound)
}

impl NeighborhoodShell {
    /// Plays the interface sound `name` (object −4, `0x57a54c`).
    pub(super) fn play_ui(&mut self, name: &str) {
        self.audio_queue.push(Input::Events(vec![sound::event(
            sims_vm::SoundEvent::Play {
                object: crate::hud::INTERFACE,
                name: name.into(),
            },
        )]));
    }

    /// Plays each of `names`, in order.
    pub(super) fn play_ui_all(&mut self, names: &[&str]) {
        for name in names {
            self.play_ui(name);
        }
    }

    /// The press of a modal's button: `UI_Nhood_click` over the map
    /// screens, `UI_click` once a lot has put the defaults back.
    pub(super) fn modal_click(&self) -> &'static str {
        if matches!(self.screen, ActiveScreen::Lot(_)) {
            CLICK
        } else {
            NHOOD_CLICK
        }
    }

    /// Has the open shell dialog play `name` when it closes, whichever
    /// button closes it: the bulldoze after an empty lot's notice.
    pub(super) fn play_when_dialog_closes(&mut self, name: &'static str) {
        if let Some(dlg) = &mut self.dialog {
            dlg.close_sound = Some(name);
        }
    }

    /// The press on a lot (`0x54f14e`): `UI_Nhood_rollover` first when it
    /// enters a lot that rolls over, then `UI_Nhood_click`.
    pub(super) fn play_lot_press(&mut self, entered: bool) {
        if entered && lots_roll_over(&self.nbhd_state.mode) {
            self.play_ui(NHOOD_ROLLOVER);
        }
        self.play_ui(NHOOD_CLICK);
    }
}
