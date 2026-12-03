//! The panel's own state: the selection, the open sub-panel, the camera, the shown funds, and the clock and performance blinks.

use super::*;

/// Whether the job panel item `kind` blinks its performance: an adult's
/// panel with a job (`0x4ea722`) and performance below 0 (`0x4ea88c`).
pub fn performance_blinks(kind: &Kind) -> bool {
    matches!(kind, Kind::Work { work, performance, .. } if work.level.is_some() && *performance < 0)
}

/// Active 500 ms blink state of the clock controls (`[esi + 0x1e4]`,
/// `0x53b4b1..0x53b7e7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockBlinkMode {
    /// States 0 and 1: no 500 ms timer running.
    #[default]
    Off,
    /// State 2 (`0x53b500..0x53b528`): paused (in Live or non-Live mode);
    /// toggles `id::PAUSE` row 0 (cyan) <-> row 1 (red) every 500 ms.
    Pause,
    /// State 3 (`0x53b4c9..0x53b4fe`): unpaused in Live mode while idle
    /// speed is active (`[esi + 0x1ec] != 0`) and the saved return speed is
    /// not Ultra (`0x4b4513 != 0x46d26a`); toggles `id::ULTRA` selected
    /// state (`[ultra + 0xe0]`) every 500 ms.
    Ultra,
}

/// Which 500 ms blink mode (`0x53b536..0x53b7e7`) applies for the given
/// pause, mode, idle-speed flag (`world.return_speed() >= 0 && world.speed()
/// == sims_sim::speed::IDLE`), and highlighted speed (`speed_for(world)`).
pub fn clock_blink_mode(
    paused: bool,
    mode: Mode,
    idle_speed: bool,
    speed: Option<Speed>,
) -> ClockBlinkMode {
    if paused {
        ClockBlinkMode::Pause
    } else if mode == Mode::Live && idle_speed && speed != Some(Speed::Ultra) {
        ClockBlinkMode::Ultra
    } else {
        ClockBlinkMode::Off
    }
}

/// Who is selected on the lot, for [`Controls::follow`] and
/// [`check_press`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selected {
    /// Nobody is selected on the lot (`0x4e986d == -1`).
    None,
    /// Someone is selected on the lot (`0x4e986d != -1`), but is not one
    /// of the household's members (`+0xe8 == -1`, `0x51c5e7..0x51c619`).
    NonHousehold,
    /// A human household Sim (`person.data[65] <= 1`).
    Human,
    /// A pet household Sim (`person.data[65] > 1`, `0x51c61f`, `0x51ce13`).
    Pet,
}

impl Selected {
    /// Classifies the selection in `snapshot`.
    pub fn of(snapshot: &Snapshot) -> Self {
        match snapshot.selected_resident() {
            Some(r) if r.pet => Self::Pet,
            Some(_) => Self::Human,
            None if snapshot.selected.is_some() => Self::NonHousehold,
            None => Self::None,
        }
    }
}

/// What the player has open: state of the presentation, not of the
/// simulation. The host keeps it and applies the presentation-only
/// commands to it ([`Controls::apply`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    pub mode: Mode,
    /// Whether the strip beside the cluster is open. After a house loads
    /// the original shows it closed until Live is pressed.
    pub expanded: bool,
    /// The live-mode panel open, if any. The original opens the needs
    /// when it builds the panel (0x51a0bc); with nobody selected none is
    /// open ([`Controls::follow`]).
    pub panel: Option<Panel>,
    /// Which speed button is selected (`0x53b0d8..0x53b16b`), or `None` when
    /// the simulation holds an unrecognized speed.
    pub speed: Option<Speed>,
    /// Whether the Live-mode paused blink is currently on its lit red row
    /// (row 1 of `id::PAUSE`, toggled every [`PAUSE_BLINK_US`] at
    /// `0x53b500..0x53b528`; starts `false` on entry at `0x53b707..0x53b74d`).
    pub pause_lit: bool,
    /// Whether the idle-speed ultra blink (state 3, `0x53b4c9..0x53b4fe`)
    /// currently highlights `id::ULTRA` (toggled every [`PAUSE_BLINK_US`];
    /// starts `false` on entry at `0x53b6e0..0x53b705`).
    pub ultra_lit: bool,
    /// Whether the job panel's performance is on the green half of its
    /// blink (`[gadget + 0x1a4]`, flipped every [`PERFORMANCE_BLINK_US`] by
    /// `0x52c659` while the Sim has a job and performance is below 0,
    /// `0x5306df`; off when that stops, `0x53070d`).
    pub performance_lit: bool,
    /// Whether the Interests (`[esi + 0x170]`) and Gifts (`[esi + 0x174]`)
    /// gadget buttons are enabled (`byte [btn + 0x168]`, `0x51c5a6..0x51c9e5`).
    /// Enabled for human household Sims, disabled for pets and non-household
    /// selections, and preserved when selection clears (`0x51c5e1 -> 0x51c775`).
    pub interests_gifts_enabled: bool,
    pub camera: CameraState,
    /// The pointer's position, for the buttons' hover cells.
    pub pointer: Option<[i32; 2]>,
    /// Where the pointer's button went down, while it is held: the
    /// gadget under it has the mouse (0x5e4478 -> 0x5d9a03) and shows
    /// pressed while the pointer is over it, and no other gadget shows
    /// hovered meanwhile. The panel's text gadgets read it (personality
    /// rows, the zodiac sign, the house labels; 0x5e3b40). `None` when no
    /// button is held, or when the host does not track it.
    pub pointer_down: Option<[i32; 2]>,
    /// Whom the relationship panel lists, and its page, from 0. A page
    /// past the list's end shows its last page, as the original steps
    /// back to it (0x51db4b).
    pub relations: Relations,
    pub relations_page: u32,
    /// Current page of the Interests panel (`Panel::Interests`, from 0).
    pub interests_page: u32,
    /// Active category tab, page, and selected token GUID in the Gifts /
    /// Inventory panel (`Panel::Gifts`).
    pub inventory_tab: InventoryTab,
    pub inventory_page: u32,
    pub inventory_selected: Option<u32>,
    /// The help balloon open, if any. It shows while the panel that
    /// opened it does.
    pub help: Option<Help>,
    /// The Options panel's tab, graphics, sound, and play state (`cWinOptions`).
    pub options: OptionsState,
    /// Options action button currently held down (`0x5e44dd..0x5e44e1`), drawn
    /// in its pressed cell while the pointer remains over its rectangle.
    pub pressed_options_action: Option<crate::command::OptionsAction>,
    /// What each need bar's trend arrows show this frame, in the panel's
    /// order ([`NEEDS`]), from the host's
    /// [`crate::needs_history::NeedsTrend::draw_for`] (0x50c2fa); none while a
    /// bar does not draw.
    pub trends: [Option<needs_history::Arrows>; 8],
    /// Each need bar's latched integer value (`[esi + 0x194]`, set by
    /// `0x513b41` → `0x513c39` → `0x5138a2`), in [`NEEDS`] order. `None`
    /// falls back to the selected resident's live motives.
    pub meters: Option<[i32; 8]>,
    /// Whether a modal window holds the view (`[game + 0x119]`, set by
    /// `0x4d3d98` around the Help Topics dialog at 0x53ab01..0x53ab2e):
    /// unpaused in Live mode, the pause button then shows state 1.
    pub modal_pause: bool,
    /// The person the camera follows (`[0x6f6bac]`), whose portrait shows
    /// the follow marker ([`PortraitBadge::Followed`]).
    pub followed: Option<u16>,
    /// What the funds box shows while it flashes a change of the funds
    /// (`0x53aeb4..0x53b03b`), or `None` to show the funds as they stand.
    pub funds: Option<FundsShown>,
    /// The game's language byte (`[[0x6e48bc]+0x64]`), which the panel's
    /// language-dependent pieces read. Only the personality rows take it
    /// so far ([`personality_lift`], 0x5213aa). Defaults to US English,
    /// the only language the port loads.
    pub language: u8,
}

/// The funds box during its change flash: the amount it shows, which
/// stays the old one for the flash's first part, and whether it is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FundsShown {
    pub amount: i32,
    pub lit: bool,
}

/// What the camera buttons show. The host's camera owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraState {
    /// The floor shown: 1 or 2.
    pub floor: u8,
    /// Whether the upper floor can be shown: the floor-up button is
    /// enabled (`0x53acaf..0x53ad0c`, the button's byte `+0x168`). The host
    /// decides it from the lot and the mode.
    pub floor_up: bool,
    pub walls: Walls,
    pub roof: bool,
    /// Whether the camera can zoom in, or out, any further.
    pub zoom_in: bool,
    pub zoom_out: bool,
}

impl Default for CameraState {
    /// The original after loading the Goths' house: the first floor, walls
    /// cut away, zoomed fully out.
    fn default() -> Self {
        Self {
            floor: 1,
            floor_up: true,
            walls: Walls::Cutaway,
            roof: false,
            zoom_in: true,
            zoom_out: false,
        }
    }
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            mode: Mode::Live,
            expanded: false,
            panel: Some(Panel::Needs),
            speed: Some(Speed::Normal),
            pause_lit: false,
            ultra_lit: false,
            performance_lit: false,
            interests_gifts_enabled: true,
            camera: CameraState::default(),
            pointer: None,
            pointer_down: None,
            relations: Relations::default(),
            relations_page: 0,
            interests_page: 0,
            inventory_tab: InventoryTab::default(),
            inventory_page: 0,
            inventory_selected: None,
            help: None,
            options: OptionsState::default(),
            pressed_options_action: None,
            trends: [None; 8],
            meters: None,
            modal_pause: false,
            followed: None,
            funds: None,
            language: US_ENGLISH,
        }
    }
}

impl Controls {
    /// Whether a [`Command::Help`] press may open its balloon: only while
    /// the strip is expanded in Live mode, where every help control lives.
    /// A press laid out before the strip collapsed or the mode changed,
    /// and routed before the next redraw, would open a hidden balloon.
    pub fn takes_help_press(&self) -> bool {
        self.expanded && self.mode == Mode::Live
    }

    /// Applies a command that changes only what is shown. Commands for
    /// the simulation and the camera are left to the host.
    ///
    /// A control's balloon closes when the control is pressed again, even
    /// if it would now show other text (`0x51c025` compares the balloon,
    /// not the text), when another panel opens (`0x51d375`), when the strip
    /// closes, or when a control outside the live panel takes a press
    /// (`0x51d312`, `0x51d354`: cluster, speed, camera, mode, help dialog, or
    /// action queue). Direct portrait presses (`Command::Select`, `0x51bd8f`
    /// -> `0x51c5a6`) preserve open balloons refreshed by selection switches
    /// (`Help::Relation`, `Help::Interest`, `Help::JobGadget`) and close
    /// others (such as `Help::Sign` and `Help::Portrait`), while pointer
    /// motion/exits outside the subpanel (including onto a portrait or the
    /// balloon itself, `0x51a0a2..0x51a0b5`, `0x51d2ee`, `0x51d312`) and
    /// presses outside the subpanel, a press on the balloon too (which the
    /// balloon hands to the lot view), are dismissed by the host via
    /// [`in_subpanel`] and [`press_covers`].
    pub fn apply(&mut self, command: &Command) {
        match command {
            Command::TogglePanel => {
                self.expanded = !self.expanded;
                self.help = None;
                self.options.help = None;
            }
            Command::OpenPanel(panel) => self.open(Some(*panel)),
            // Out-of-range help indices have no balloon and do nothing.
            Command::Help(help) if !help.is_valid() => {}
            Command::Help(help) => {
                self.help = match self.help {
                    Some(open) if open.same_balloon(*help) => None,
                    _ => Some(*help),
                };
            }
            Command::ShowRelations(list) => {
                self.relations = *list;
                self.relations_page = 0;
                self.help = None;
            }
            Command::RelationsPage(page) => {
                self.relations_page = *page;
                self.help = None;
            }
            Command::InterestsPage(page) => self.interests_page = *page,
            Command::ShowInventory(tab) => {
                if self.inventory_tab != *tab {
                    self.inventory_tab = *tab;
                    self.inventory_page = 0;
                    self.inventory_selected = None;
                }
            }
            Command::InventoryPage(page) => self.inventory_page = *page,
            Command::SelectInventoryItem(guid) => {
                self.inventory_selected = if self.inventory_selected == *guid {
                    None
                } else {
                    *guid
                };
            }
            Command::SetMode(mode) => {
                // 0x5179eb..0x5179f6: cWinOptions::Show resets its open subpanel
                // tab to 0 (`None`) whenever Options becomes visible.
                if *mode == Mode::Options && (self.mode != Mode::Options || !self.expanded) {
                    self.options.tab = None;
                }
                self.help = None;
                self.options.help = None;
            }
            // `0x51bd8f` -> `0x51c5a6`: a direct portrait press preserves
            // balloons refreshed across selection changes (`0x51cb04`
            // Relationships, `0x51cb76` Interests, `0x51cb81..0x51ccfc` Job
            // gadgets) and clears others (such as a previous Sim's zodiac sign
            // or portrait tooltip); pointer motion off the subpanel dismisses
            // any open balloon independently (`0x51d2ee`).
            Command::Select { .. } => {
                if !matches!(
                    self.help,
                    Some(Help::Relation(_) | Help::Interest(_) | Help::JobGadget(_))
                ) {
                    self.help = None;
                }
                self.options.help = None;
            }
            Command::SetSpeed(_)
            | Command::TogglePause
            | Command::Camera(_)
            | Command::OpenHelp
            | Command::OpenBudget
            | Command::CancelAction { .. } => {
                self.help = None;
                self.options.help = None;
            }
            Command::OpenOptionsTab(_)
            | Command::ToggleOption(_)
            | Command::SetDetail { .. }
            | Command::SetVolume { .. }
            | Command::OptionsHelp(_) => {
                self.options.apply(command);
            }
            _ => {}
        }
    }

    /// Follows the selection, as the panel's household notification and
    /// selection refresh do (`0x51ce79`, `0x51c5a6`):
    /// - with nobody selected on the lot (`Selected::None`, `0x4cf9a4 == -1`),
    ///   no panel is open (`0x51d06e`) and the Interests/Gifts enabled state
    ///   is preserved (`0x51c5e1 -> 0x51c775`);
    /// - with a non-household Sim selected (`Selected::NonHousehold`,
    ///   `0x4cf9a4 != -1` but `+0xe8 == -1`), the open panel stays (opening
    ///   Needs if none, `0x51d082`) while Interests and Gifts are disabled
    ///   (`0x51c609..0x51c619 -> 0x51c8c2`);
    /// - with a human household Sim selected (`Selected::Human`), Interests
    ///   and Gifts are enabled (`0x51c6f1..0x51c8b3`) and Needs opens if no
    ///   panel is open;
    /// - with a pet household Sim selected (`Selected::Pet`,
    ///   `person.data[65] > 1`), Interests and Gifts are disabled
    ///   (`0x51c61f -> 0x51c8c2`) and an open Interests or Gifts panel
    ///   switches to Needs (`0x51ce13..0x51ce36 -> 0x51d375(1)`).
    ///
    /// True if that closed the help balloon, which the original plays
    /// `UI_whoosh` for (`0x50fb7f`).
    ///
    /// The original follows the notification, which carries flag 8 and
    /// reads a selection the notifier keeps (`[notifier+0x1ec]`, read at
    /// `0x4cf9a4`). Not every change of the lot's selection sends it:
    /// clicking a Sim (`0x4d4ddf`) or a portrait (`0x51bd7e`) through
    /// `0x4cf9c4`, and the full refresh (`0x4ce41b`), which entering a
    /// lot runs (`0x4f254a`; the branch at `0x4f2510` skips it) after
    /// selecting the family's first Sim when none of it is selected
    /// (`0x4f2400`, `0x4f2409`) do; the next Sim
    /// (`0x445501`: Space in the pie or on the panel, the lot's own
    /// pick), letting go of the selection (`0x445449`) and the scripts'
    /// select (`0x4513f7`) do not, so the panel's state stays with the
    /// Sim before while the needs, mood and job it draws follow the new
    /// one (`0x4e986d`). A mode change with flag 8 selects the Sim the
    /// notifier keeps on the lot again (`0x4ce689`). The host calls this
    /// before each layout, so the port follows every change.
    pub fn follow(&mut self, selected: Selected) -> bool {
        let help = self.help.is_some();
        match selected {
            Selected::None => self.open(None),
            Selected::NonHousehold => {
                self.interests_gifts_enabled = false;
                if self.panel.is_none() {
                    self.open(Some(Panel::Needs));
                }
            }
            Selected::Human => {
                self.interests_gifts_enabled = true;
                if self.panel.is_none() {
                    self.open(Some(Panel::Needs));
                }
            }
            Selected::Pet => {
                self.interests_gifts_enabled = false;
                if self.panel.is_none()
                    || matches!(self.panel, Some(Panel::Interests | Panel::Gifts))
                {
                    self.open(Some(Panel::Needs));
                }
            }
        }
        help && self.help.is_none()
    }

    /// Opens `panel` (0x51d375): another panel closes the help balloon
    /// (0x51d383).
    fn open(&mut self, panel: Option<Panel>) {
        if panel != self.panel {
            self.help = None;
        }
        self.panel = panel;
    }
}
