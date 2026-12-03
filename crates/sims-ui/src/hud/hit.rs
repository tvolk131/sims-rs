//! Hit-testing the laid-out panel: presses, sliders, balloons and what the pointer is over.

use super::*;

impl Item {
    /// Whether the item stops a press from reaching what is under it.
    /// Text, mood bars and meters are drawn over the art and let presses
    /// through; art and buttons, disabled ones too, stop them.
    fn takes_presses(&self) -> bool {
        self.command.is_some()
            || !matches!(
                self.kind,
                Kind::Text { .. }
                    | Kind::Friends(_)
                    | Kind::Bars { .. }
                    | Kind::Meter(_)
                    | Kind::Trend(_)
                    | Kind::Needs { .. }
                    | Kind::Personality { .. }
                    | Kind::Skills { .. }
                    | Kind::PetSkills { .. }
                    | Kind::ReportCard { .. }
                    | Kind::ReportCardButton { .. }
                    | Kind::Fame { .. }
                    | Kind::Area
                    | Kind::Work { .. }
                    | Kind::Relation { .. }
                    | Kind::Help { .. }
                    | Kind::JobHelp { .. }
                    | Kind::RelationHelp { .. }
                    | Kind::OptionsTooltip(_)
            )
    }
}

/// The topmost item at `point` that takes presses.
fn topmost(items: &[Item], [x, y]: [i32; 2]) -> Option<usize> {
    items
        .iter()
        .rposition(|i| i.takes_presses() && i.rect.contains(x, y))
}

/// What a press at `point` asks for: the command of the topmost item
/// there, if it has one. An item drawn over a button hides it. Pressing
/// a [`Kind::Slider`] maps `point[0]` to its volume step `0..=10`
/// (`0x5f633d..0x5f640b`).
pub fn press(items: &[Item], point: [i32; 2]) -> Option<Command> {
    let item = items.get(topmost(items, point)?)?;
    if let Kind::Slider { channel, .. } = item.kind {
        let step = options::slider_value_at(item.rect, point[0]);
        return Some(Command::SetVolume { channel, step });
    }
    item.command.clone()
}

/// What a right press at `point` asks for. Only a Relationships card
/// answers it: the card's right-press handler (`0x528bbf`, reached for
/// `WM_RBUTTONDOWN` through the window's `+0xe8` slot) centres the view on
/// its person when that person is on the lot. Any other item, or none,
/// leaves the press to the host.
pub fn right_press(items: &[Item], point: [i32; 2]) -> Option<Command> {
    let item = items.get(topmost(items, point)?)?;
    match (&item.kind, &item.command) {
        (Kind::Relation { relation, .. }, Some(Command::Help(Help::Relation(slot)))) => {
            Some(Command::CentreOnRelation {
                slot: *slot,
                guid: relation.guid,
            })
        }
        _ => None,
    }
}

/// If the topmost press-taking item at `point` is an Options volume slider,
/// returns its channel and bounding rectangle (for click-and-drag capture,
/// `0x5f6245..0x5f6336`).
pub fn slider_at(items: &[Item], point: [i32; 2]) -> Option<(VolumeChannel, Rect)> {
    let item = items.get(topmost(items, point)?)?;
    match item.kind {
        Kind::Slider { channel, .. } => Some((channel, item.rect)),
        _ => None,
    }
}

/// Returns the bounding rectangle of `channel`'s slider in `items`, if laid out.
pub fn slider_rect(items: &[Item], channel: VolumeChannel) -> Option<Rect> {
    items.iter().find_map(|item| match item.kind {
        Kind::Slider { channel: ch, .. } if ch == channel => Some(item.rect),
        _ => None,
    })
}

/// If the topmost press-taking item at `point` is an Interests or Gifts
/// gadget button that was laid out disabled (`command: None`), returns the
/// panel it opens. Hosts check this against the live selection so a press
/// after switching from a pet to a human before redraw still opens the panel
/// (`0x51c5a6` re-enables the button synchronously on selection).
pub fn disabled_panel(items: &[Item], point: [i32; 2]) -> Option<Panel> {
    let item = items.get(topmost(items, point)?)?;
    if item.command.is_some() {
        return None;
    }
    match item.kind {
        Kind::Button {
            id: id::INTERESTS, ..
        } => Some(Panel::Interests),
        Kind::Button { id: id::GIFTS, .. } => Some(Panel::Gifts),
        _ => None,
    }
}

/// What a press that asks for `command` does, by the state at the press,
/// as the original's press handler checks it then (`0x51bbe6..0x51be75`,
/// `0x51c61f..0x51c9e5`). Each gadget button needs a selected Sim
/// (`selected`: one of the household's, the panel's `+0xe8`), the House
/// button needs a residential lot too (`residential`, `0x40745f`), and
/// Interests/Gifts are disabled while a pet is selected (`0x51c982`,
/// `0x51c9da`). A refused House press sounds (`0x51be1a`); another refused
/// press does nothing (`0x51be6e`). Other commands pass through.
pub fn check_press(command: Command, selected: Selected, residential: bool) -> Command {
    match command {
        Command::OpenPanel(Panel::House)
            if matches!(selected, Selected::None | Selected::NonHousehold) || !residential =>
        {
            Command::Refused { error: true }
        }
        Command::OpenPanel(_) if matches!(selected, Selected::None | Selected::NonHousehold) => {
            Command::Refused { error: false }
        }
        Command::OpenPanel(Panel::Interests | Panel::Gifts) if selected == Selected::Pet => {
            Command::Refused { error: false }
        }
        other => other,
    }
}

/// Whether the panel covers `point`, so a press there is the panel's and
/// not the lot's.
pub fn covers(items: &[Item], point: [i32; 2]) -> bool {
    // Floating name/tooltip boxes let presses pass through to the lot.
    // `4918` (`kTallSubpanel`, 150 px) extends 50 px transparently above the
    // 100 px Buy strip; only its bottom `STRIP` pixels belong to the panel.
    items.iter().any(|i| match i.kind {
        Kind::OptionsTooltip(_) => false,
        Kind::Stretched(4918) => {
            let strip = Rect::new(
                i.rect.x,
                i.rect.y + i.rect.height - STRIP,
                i.rect.width,
                STRIP,
            );
            strip.contains(point[0], point[1])
        }
        _ => i.rect.contains(point[0], point[1]),
    })
}

/// Whether `point` lies inside the live-mode subpanel (`[gadget.x + 107..,
/// gadget.y..]`, the subpanel's own rect, `0x51f22b..0x51f3e5`). Moving the pointer outside this area
/// (including onto an open help balloon, which attaches outside `LivePanel` at
/// `0x51a0a2..0x51a0b5`, onto the lot, cluster, portraits, gadget buttons, or
/// out of the window) dismisses an open help balloon with `UI_whoosh`
/// (`0x51f1f2..0x51f3e5`, `0x51d2ee..0x51d359`).
pub fn in_subpanel(items: &[Item], [x, y]: [i32; 2]) -> bool {
    let find = |kind: Kind| items.iter().find(|i| i.kind == kind).map(|i| i.rect);
    let (Some(gadget), Some(strip)) = (
        find(Kind::Image(id::GAUGE)),
        find(Kind::Stretched(id::STRIP)),
    ) else {
        return false;
    };
    // The subpanel as `live_strip` lays it out: from the gadget to the
    // strip's right end, as high as the gadget.
    let left = gadget.x.saturating_add(SUBPANEL_FROM_GADGET);
    let right = strip.x.saturating_add(strip.width);
    Rect::new(left, gadget.y, right.saturating_sub(left), gadget.height).contains(x, y)
}

/// Whether `point` lies inside the expanded Options panel (`cWinOptions`,
/// `0x517957..0x5179cd`). Moving outside the Options panel (including onto the
/// help balloon itself, which attaches outside `cWinOptions`) dismisses an open
/// Options help balloon with `UI_whoosh`.
pub fn in_options_panel(items: &[Item], [x, y]: [i32; 2]) -> bool {
    items
        .iter()
        .any(|i| matches!(i.kind, Kind::Stretched(id::STRIP | 4918)) && i.rect.contains(x, y))
}

/// Whether `point` lies inside an open help balloon (`Kind::Balloon` or
/// `Kind::OptionsBalloon`). A direct left press on the balloon
/// (`0x66bd68 -> 0x5dd85f`) is absorbed without dismissing it.
pub fn on_balloon(items: &[Item], [x, y]: [i32; 2]) -> bool {
    items.iter().any(|i| {
        matches!(i.kind, Kind::Balloon(_) | Kind::OptionsBalloon(_)) && i.rect.contains(x, y)
    })
}

/// The item under `point` that a press would act on, for hover changes.
pub fn hovered(items: &[Item], point: Option<[i32; 2]>) -> Option<usize> {
    let n = topmost(items, point?)?;
    items[n].command.is_some().then_some(n)
}

/// The relationship entry under `point`, which is drawn lit while the
/// pointer is on it, so that moving onto, off or between entries changes
/// the frame although the entries take no presses.
pub fn lit_relation(items: &[Item], point: Option<[i32; 2]>) -> Option<usize> {
    let [x, y] = point?;
    items
        .iter()
        .rposition(|i| matches!(i.kind, Kind::Relation { .. }) && i.rect.contains(x, y))
}
