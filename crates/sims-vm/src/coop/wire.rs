//! Converting between the wire's commands and the lot's: special-panel answers, panel modes, pie-menu picks, cancel uids and build prices.

use super::*;

/// Encodes a [`SpecialPanelResponse`] into a [`DialogAnswer`] suitable for
/// lockstep [`Command::AnswerBlockingDialog`].
#[must_use]
pub fn special_panel_response_to_dialog_answer(response: &SpecialPanelResponse) -> DialogAnswer {
    match *response {
        SpecialPanelResponse::Lot(None) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_LOT_CANCEL,
            bitmap_id: None,
            text: None,
        },
        SpecialPanelResponse::Lot(Some(lot)) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_LOT_PICK,
            bitmap_id: Some(lot),
            text: None,
        },
        SpecialPanelResponse::Neighbor(None) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_NEIGHBOR_CANCEL,
            bitmap_id: None,
            text: None,
        },
        SpecialPanelResponse::Neighbor(Some(neighbor)) => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_NEIGHBOR_PICK,
            bitmap_id: Some(neighbor),
            text: None,
        },
        SpecialPanelResponse::Selection {
            accepted: false,
            index,
        } => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_SELECTION_CANCEL,
            bitmap_id: Some(index),
            text: None,
        },
        SpecialPanelResponse::Selection {
            accepted: true,
            index,
        } => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_SELECTION_ACCEPT,
            bitmap_id: Some(index),
            text: None,
        },
        SpecialPanelResponse::Dismissed => DialogAnswer {
            status: SPECIAL_PANEL_STATUS_DISMISSED,
            bitmap_id: None,
            text: None,
        },
    }
}

/// Decodes a [`DialogAnswer`] produced by [`special_panel_response_to_dialog_answer`]
/// back into a typed [`SpecialPanelResponse`].
pub fn dialog_answer_to_special_panel_response(
    answer: &DialogAnswer,
) -> Result<SpecialPanelResponse, String> {
    if answer.text.is_some() {
        return Err("special panel response must not carry text payload".into());
    }
    match (answer.status, answer.bitmap_id) {
        (SPECIAL_PANEL_STATUS_LOT_CANCEL, None) => Ok(SpecialPanelResponse::Lot(None)),
        (SPECIAL_PANEL_STATUS_LOT_PICK, Some(lot)) => Ok(SpecialPanelResponse::Lot(Some(lot))),
        (SPECIAL_PANEL_STATUS_NEIGHBOR_CANCEL, None) => Ok(SpecialPanelResponse::Neighbor(None)),
        (SPECIAL_PANEL_STATUS_NEIGHBOR_PICK, Some(neighbor)) => {
            Ok(SpecialPanelResponse::Neighbor(Some(neighbor)))
        }
        (SPECIAL_PANEL_STATUS_SELECTION_CANCEL, Some(index)) => {
            Ok(SpecialPanelResponse::Selection {
                accepted: false,
                index,
            })
        }
        (SPECIAL_PANEL_STATUS_SELECTION_ACCEPT, Some(index)) => {
            Ok(SpecialPanelResponse::Selection {
                accepted: true,
                index,
            })
        }
        (SPECIAL_PANEL_STATUS_DISMISSED, None) => Ok(SpecialPanelResponse::Dismissed),
        (status, bitmap_id) => Err(format!(
            "invalid special panel dialog answer (status={status:#x}, bitmap_id={bitmap_id:?})"
        )),
    }
}

/// Builds a lockstep [`Command::AnswerBlockingDialog`] answering an active
/// co-op special panel (`CoopBatchReport::opened_special_panel`).
#[must_use]
pub fn special_panel_answer_command(
    dialog_id: DialogId,
    response: &SpecialPanelResponse,
) -> Command {
    Command::AnswerBlockingDialog {
        dialog_id,
        answer: special_panel_response_to_dialog_answer(response),
    }
}

/// `GameData/Build.iff` `STR#` chunk IDs (`0x4cd453`, `0x4cd696`, `0x4cd71b`).
const STR_WALLS: u16 = 129;
const STR_FLOORS: u16 = 130;
const STR_WALLPAPERS: u16 = 131;
const STR_PLUGIN_FLOOR: u16 = 134;
const STR_PLUGIN_WALL: u16 = 135;

/// Built-in wall/fence style table matching `cWinArch` (`0x4cd464..0x4cd608`):
/// `(style_id, str_entry_1based, default_price)`.
const BUILTIN_WALL_STYLES: [(u16, usize, i32); 5] = [
    (1, 1, 70),
    (2, 2, 10),
    (12, 4, 35),
    (13, 3, 45),
    (14, 5, 45),
];

/// Maps [`sims_net::PlayerMode`] onto the simulator's [`PanelMode`].
///
/// Note: in `Sims.exe` 1.91, `0x4cea5d` uses UI panel enum values (`Build = 0`,
/// `Buy = 1`, `Live = 2`), whereas `0x4ce44f` writes Global 19 as `0` Live,
/// `1` Build, `2` Buy (`crate::buy::panel_mode`, `tick.rs:574`, `pick.rs:89`).
/// Mapping through [`PanelMode`] guarantees Global 19 uses the exact simulator
/// encoding.
pub const fn player_mode_to_panel_mode(mode: PlayerMode) -> PanelMode {
    match mode {
        PlayerMode::Live => PanelMode::Live,
        PlayerMode::Build => PanelMode::Build,
        PlayerMode::Buy => PanelMode::Buy,
    }
}

/// Converts a [`MenuEntry`] listed by [`Lot::coop_pie_menu`] into the exact
/// lockstep [`Command::SimActionPick`] payload (preserving dynamic arguments
/// and join actions).
pub fn menu_entry_to_pick_command(entry: &MenuEntry) -> Command {
    Command::SimActionPick {
        sim_id: entry.action.caller as u16,
        target_id: entry.action.target as u16,
        menu_index: entry.action.table_index as i16,
        joining: entry.action.join != 0,
        args: entry.action.args,
    }
}

/// Encodes a 32-bit interaction UID returned by [`CoopCommandStatus::QueuedInteraction`]
/// into the `i16` wire field of [`Command::SimActionCancel`].
///
/// [`Lot::apply_coop_batch`] resolves the wire `i16` back to the exact `i32`
/// UID on the target Sim's active/queued interaction list (at most 9 entries),
/// supporting serials beyond `32767` cleanly while deterministically refusing
/// any ambiguous 16-bit wrap collision.
pub const fn cancel_uid_to_wire(uid: i32) -> i16 {
    uid as i16
}

/// Builds the full catalog [`BuildPrices`] table (wall style overrides,
/// built-in floors/wallpapers from `GameData/Build.iff`, and plug-in
/// `.flr`/`.wll` prices from `surfaces`) matching `cArchCatalog`
/// (`0x4cd149..0x4cd9a5`).
pub fn build_prices_from_install(install: &Install, surfaces: &Surfaces) -> BuildPrices {
    let build_iff = install
        .file("GameData/Build.iff")
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| Iff::parse(bytes).ok());

    let str_price = |chunk_id: u16, entry_1based: usize| -> Option<i32> {
        let iff = build_iff.as_ref()?;
        let chunk = iff.get(b"STR#", chunk_id)?;
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk)).ok()?;
        let base = entry_1based.checked_sub(1)? * 3;
        let name = table.entry(base, US_ENGLISH)?.text.as_str();
        if name.is_empty() {
            return None;
        }
        let price_entry = table.entry(base + 1, US_ENGLISH)?;
        Some(atoi(&price_entry.raw_text))
    };

    let mut prices = BuildPrices::default();

    // 1. Wall & fence styles (`STR# 129`).
    for (style_id, entry_1based, fallback_price) in BUILTIN_WALL_STYLES {
        let price = str_price(STR_WALLS, entry_1based).unwrap_or(fallback_price);
        prices.styles.insert(style_id, price);
    }
    let std_price = prices.styles.get(&1).copied().unwrap_or(70);
    prices.styles.insert(22, std_price);
    prices.styles.insert(23, std_price);

    // 2. Built-in & plug-in floors (`STR# 130` & `STR# 134`).
    let def_floor_price = str_price(STR_PLUGIN_FLOOR, 1).unwrap_or(20);
    for key in 1u16..=29 {
        if (9..=13).contains(&key) {
            continue;
        }
        if let Some(price) = str_price(STR_FLOORS, usize::from(key)) {
            prices.floors.insert(key, price);
        }
    }
    for file in &surfaces.floors.files {
        let price = file.price.unwrap_or(def_floor_price);
        for &key in file.keys.values() {
            prices.floors.insert(key, price);
        }
    }

    // 3. Built-in & plug-in wallpapers (`STR# 131` & `STR# 135`).
    let def_wall_price = str_price(STR_PLUGIN_WALL, 1).unwrap_or(5);
    for key in 1u16..=30 {
        if let Some(price) = str_price(STR_WALLPAPERS, usize::from(key)) {
            prices.walls.insert(key, price);
        }
    }
    for file in &surfaces.walls.files {
        let price = file.price.unwrap_or(def_wall_price);
        for &key in file.keys.values() {
            if (248..=255).contains(&key) {
                continue;
            }
            prices.walls.insert(key, price);
        }
    }

    prices
}

/// Builds a fallback [`BuildPrices`] from `surfaces` alone when no `Install`
/// handle is available (e.g. synthetic unit tests or default attach).
pub(super) fn default_build_prices_from_surfaces(surfaces: &Surfaces) -> BuildPrices {
    let mut prices = BuildPrices::default();
    for (style_id, _, fallback_price) in BUILTIN_WALL_STYLES {
        prices.styles.insert(style_id, fallback_price);
    }
    prices.styles.insert(22, 70);
    prices.styles.insert(23, 70);
    for file in &surfaces.floors.files {
        let price = file.price.unwrap_or(20);
        for &key in file.keys.values() {
            prices.floors.insert(key, price);
        }
    }
    for file in &surfaces.walls.files {
        let price = file.price.unwrap_or(5);
        for &key in file.keys.values() {
            if (248..=255).contains(&key) {
                continue;
            }
            prices.walls.insert(key, price);
        }
    }
    prices
}
