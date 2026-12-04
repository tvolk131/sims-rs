//! Laying the panel out at a window size, fitting its text, and which help balloons it keeps open.

use super::*;

/// Lays the panel out in a window of `size`, in drawing order.
pub fn layout(size: [i32; 2], snapshot: &Snapshot, controls: &Controls) -> Vec<Item> {
    layout_with_options(size, snapshot, controls, &OptionsTexts::default(), None)
}

/// Lays the panel out in a window of `size`, in drawing order, using loaded
/// [`OptionsTexts`] and optional [`Art`] for font-measured Options subpanel
/// geometry (`0x51409b..0x515ef6`).
pub fn layout_with_options(
    size: [i32; 2],
    snapshot: &Snapshot,
    controls: &Controls,
    options_texts: &OptionsTexts,
    art: Option<&Art>,
) -> Vec<Item> {
    layout_with_options_lot(
        size,
        snapshot,
        controls,
        options_texts,
        options::LotVisibility::from_residential(snapshot.residential),
        art,
    )
}

/// Like [`layout_with_options`], using exact per-lot Options control
/// visibility ([`options::LotVisibility`], `0x4f2490..0x4f24e7`,
/// `0x5177aa..0x517833`).
pub fn layout_with_options_lot(
    size: [i32; 2],
    snapshot: &Snapshot,
    controls: &Controls,
    options_texts: &OptionsTexts,
    visibility: options::LotVisibility,
    art: Option<&Art>,
) -> Vec<Item> {
    // Sizes outside what a window can be are clamped, so no arithmetic
    // below can overflow.
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let mut items = Vec::new();
    // Native `Sims.exe` `0x509af5`, `0x509d41`, `0x509e6f..0x509e9d`, `0x509f3c`:
    // Live (residential), Buy (`cWinCatalog`), Build (`cWinArch`), and Options
    // (`cWinOptions`) all use `kUniversalCPBkg` (`4910`, `PanelBack.bmp`, 100 px).
    // `kTallSubpanel` (`4918`, `TallSubPanel.TGA`, 150 px) is the Live strip's
    // in the tall languages only (`0x509db8` asks `0x4cfde1`: 0xF, 0x11..=0x14;
    // `0x509dc1` takes the tall background),
    // never Buy Mode. Not ported: the port draws the 100-px strip in every
    // language (docs/decisions/20261203-sims-ui-latched-press-lang13-pet-dialog-job-layout.md).
    let strip_height = STRIP;
    let top = height - strip_height;
    let cluster = [0, height - CLUSTER[1]];
    let at = |x: i32, y: i32, w: i32, h: i32| Rect::new(cluster[0] + x, cluster[1] + y, w, h);
    let image = |rect: Rect, id: i32| Item {
        rect,
        kind: Kind::Image(id),
        command: None,
    };

    // The strip, behind the cluster.
    if controls.expanded {
        // Native `0x50a5e0..0x50a619`: `kBackPatch` (`BackPatch.bmp`, 52x100)
        // sits behind `UniversalBack.TGA` at `(168, height - STRIP)` so the
        // curved cluster edge next to the Camera/Options buttons joins
        // `PanelBack.bmp` seamlessly instead of exposing the unrendered band
        // below the shortened house viewport (`height - 100`).
        items.push(image(at(168, 83, 52, STRIP), id::BACK_PATCH));
        let strip = Rect::new(CLUSTER[0], top, width - CLUSTER[0], strip_height);
        items.push(Item {
            rect: strip,
            kind: Kind::Stretched(id::STRIP),
            command: None,
        });
        match controls.mode {
            Mode::Live => live_strip(&mut items, strip, snapshot, controls),
            Mode::Options => options::layout_strip_for_lot(
                &mut items,
                strip,
                visibility,
                &controls.options,
                options_texts,
                art,
                controls.pointer,
            ),
            Mode::Buy | Mode::Build => {}
        }
    }

    items.push(image(at(0, 0, CLUSTER[0], CLUSTER[1]), id::CLUSTER));
    // 0x53a0b6 draws one trim over the cluster while the strip is open.
    if controls.expanded {
        let (trim, x, y, w, h) = match controls.mode {
            Mode::Build => (id::BUILD_TRIM, 113, 51, 107, 132),
            Mode::Buy => (id::BUY_TRIM, 64, 35, 156, 148),
            Mode::Live => (id::LIVE_TRIM, 7, 30, 213, 153),
            Mode::Options => (id::OPTIONS_TRIM, 183, 83, 37, 100),
        };
        items.push(image(at(x, y, w, h), trim));
    }
    let button = |id: i32, cells: u32, rect: Rect, selected: bool, command: Command| Item {
        rect,
        kind: Kind::Button {
            id,
            cells,
            selected,
        },
        command: Some(command),
    };
    let mode = |m: Mode| {
        if controls.mode == m {
            // 0x53a2c3 -> 0x4cf3af: pressing Buy while already in Buy Mode
            // toggles the catalog sort (ByFunction <-> ByRoom) rather than
            // collapsing the strip.
            if m == Mode::Buy {
                Command::BuyToggleSort
            } else {
                Command::TogglePanel
            }
        } else {
            Command::SetMode(m)
        }
    };
    let can_edit = edit_modes_enabled(
        snapshot.residential,
        snapshot.show_money,
        snapshot.emergency_active,
    );
    let edit_button = |id: i32, rect: Rect, m: Mode| Item {
        command: can_edit.then(|| mode(m)),
        ..button(id, 4, rect, can_edit && controls.mode == m, mode(m))
    };
    let camera = controls.camera;
    let view = |id: i32, rect: Rect, selected: bool, enabled: bool, c: Camera| Item {
        command: enabled.then_some(Command::Camera(c)),
        ..button(id, 4, rect, selected, Command::Camera(c))
    };
    items.extend([
        // `0x4f2482..0x4f248b` -> `0x53b233..0x53b254`: edit mode
        // (`global[32] == 1`, `!snapshot.show_money`) disables the Live button.
        Item {
            command: snapshot.show_money.then(|| mode(Mode::Live)),
            ..button(
                id::LIVE,
                4,
                at(10, 6, 50, 50),
                controls.mode == Mode::Live,
                mode(Mode::Live),
            )
        },
        edit_button(id::BUY, at(69, 20, 45, 47), Mode::Buy),
        edit_button(id::BUILD, at(117, 45, 39, 39), Mode::Build),
        // 0x53a51b..0x53a53e -> 0x4cea68..0x4cea73: pressing Options always
        // passes toggle=0 (`SetMode(Options)`), expanding when collapsed and
        // keeping an expanded Options strip open.
        button(
            id::OPTIONS,
            4,
            at(193, 125, 23, 23),
            controls.mode == Mode::Options,
            Command::SetMode(Mode::Options),
        ),
        // The old prototype had the two rotations the other way round;
        // the original's screen has rotate-right (kRotRight) on the left.
        view(
            id::ROTATE_RIGHT,
            at(9, 127, 27, 27),
            false,
            true,
            Camera::RotateRight,
        ),
        view(
            id::ROTATE_LEFT,
            at(43, 127, 27, 27),
            false,
            true,
            Camera::RotateLeft,
        ),
        view(
            id::ZOOM_IN,
            at(26, 105, 27, 27),
            false,
            camera.zoom_in,
            Camera::ZoomIn,
        ),
        view(
            id::ZOOM_OUT,
            at(26, 149, 27, 27),
            false,
            camera.zoom_out,
            Camera::ZoomOut,
        ),
        view(
            id::FLOOR_UP,
            at(5, 77, 22, 15),
            camera.floor == 2,
            camera.floor_up,
            Camera::FloorUp,
        ),
        view(
            id::FLOOR_DOWN,
            at(5, 92, 21, 11),
            camera.floor == 1,
            true,
            Camera::FloorDown,
        ),
        // Native `Sims.exe` `0x53ad4f..0x53adb5` 4-way mutually exclusive radio
        // group (`[ui + 0x48]` = 8 Roof | 1 WallsUp | 4 Cutaway | 2 WallsDown):
        // exactly one of the four curved view buttons is lit at any time.
        view(
            id::ROOF,
            at(32, 78, 22, 19),
            camera.roof,
            true,
            Camera::Roof,
        ),
        view(
            id::WALLS_UP,
            at(56, 80, 21, 21),
            !camera.roof && camera.walls == Walls::Up,
            true,
            Camera::Walls(Walls::Up),
        ),
        view(
            id::CUTAWAY,
            at(80, 85, 21, 21),
            !camera.roof && camera.walls == Walls::Cutaway,
            true,
            Camera::Walls(Walls::Cutaway),
        ),
        view(
            id::WALLS_DOWN,
            at(103, 95, 22, 15),
            !camera.roof && camera.walls == Walls::Down,
            true,
            Camera::Walls(Walls::Down),
        ),
        view(id::PHOTO, at(175, 95, 29, 29), false, true, Camera::Photo),
    ]);
    // 0x53b536..0x53b74d:
    // - While paused (global 17 != 0), state 2 holds Pause selected and
    //   blinks row 0 (cyan) <-> row 1 (red) every 500 ms via
    //   `controls.pause_lit` (including outside Live mode,
    //   0x53b58a -> 0x53b5d5 -> 0x53b5e8).
    // - While unpaused outside Live mode, state 1 holds Pause steady
    //   selected on lit row 1 (red) without blinking (0x53b55c -> 0x53b690).
    // - While unpaused in Live mode, state 0 draws unselected row 0, unless
    //   a modal window holds the view (`[game + 0x119]`, 0x53b67b..0x53b690),
    //   which is state 1 too.
    let steady_red = !snapshot.paused && (controls.mode != Mode::Live || controls.modal_pause);
    items.push(Item {
        rect: at(85, 135, 15, 15),
        kind: Kind::Pause {
            paused: snapshot.paused || steady_red,
            lit: steady_red || (snapshot.paused && controls.pause_lit),
        },
        command: Some(Command::TogglePause),
    });
    let ultra_blinking = !steady_red
        && clock_blink_mode(
            snapshot.paused,
            controls.mode,
            snapshot.idle_speed,
            controls.speed,
        ) == ClockBlinkMode::Ultra;
    for (id, speed, x, w) in [
        (id::NORMAL, Speed::Normal, 105, 11),
        (id::FAST, Speed::Fast, 120, 20),
        (id::ULTRA, Speed::Ultra, 141, 32),
    ] {
        // 0x53b0d8..0x53b16b: highlights the button matching the active speed
        // (0x46d78b) or, while idle-speed is active (0x46d7cc), the saved
        // return speed (0x46d7d6). The pause flag (0x46d866) is not checked
        // here, so a paused lot keeps its speed button selected. While in
        // state 3 (`0x53b4c9..0x53b4fe`), `id::ULTRA` additionally blinks
        // selected every 500 ms via `controls.ultra_lit`.
        let selected = controls.speed == Some(speed)
            || (speed == Speed::Ultra && ultra_blinking && controls.ultra_lit);
        items.push(button(
            id,
            4,
            at(x, 135, w, 15),
            selected,
            Command::SetSpeed(speed),
        ));
    }
    // 0x538f41..0x538fe6, 0x6f4530: kHelpBtn (4993) at (5, 164), 40x15
    // four-cell strip (10x15 per cell), enabled; hover draws cell 2 and
    // click opens the Help System dialog (0x53aaad -> 0x50e8d3).
    items.push(button(
        id::HELP,
        4,
        at(5, 164, 10, 15),
        false,
        Command::OpenHelp,
    ));
    let text = |rect: Rect, text: String, size: u8, align: Align| Item {
        rect,
        kind: Kind::Text {
            text,
            size,
            rgb: GREEN,
            align,
        },
        command: None,
    };
    // Clock box: 0x539ede..0x539f43, 0x6f4578..0x6f4584 = (95, 118)..(151, 125),
    // font [0x6f2ae4] (8 pt), centered with `(56 - w) / 2`.
    items.push(text(
        at(95, 118, 56, 14),
        snapshot.clock(),
        8,
        Align::CenterTrunc,
    ));
    // 0x4f24fa -> 0x4cfe0a/0x4cfe18 -> 0x53b2a4..0x53b2e1: when global 32
    // (budget mode) is 1, both the funds box ([esi + 0x108]) and the
    // family-friends counter ([esi + 0x1d0]) are hidden.
    if snapshot.show_money {
        // Money box ([esi + 0x108], 0x539071..0x53908f): font [0x6f2aec] (10 pt),
        // right-aligned to 0x6f4590 = 178 at y = 0x6f459c = 158.
        // A change of the funds lights the box (`0x53aeb4..0x53b03b`).
        let (money, rgb) = match controls.funds {
            Some(FundsShown { amount, lit }) => (
                crate::household::money(amount),
                if lit { FUNDS_LIT } else { GREEN },
            ),
            None => (
                crate::household::money(snapshot.funds.min(FUNDS_SHOWN_MAX)),
                GREEN,
            ),
        };
        items.push(Item {
            rect: at(70, 158, 108, 16),
            kind: Kind::Text {
                text: money,
                size: 10,
                rgb,
                align: Align::Right,
            },
            command: None,
        });
        // The box is a button (`+0x19c`, font `0x5e418b`) whose click asks
        // the panel for the Budget dialog (command 1, `0x53a757`). Its
        // window is `$9,999,999` wide by the font's line, ending at x = 178
        // (`0x53903e..0x53908f`); [`fit`] measures it.
        items.push(Item {
            rect: at(70, 158, 108, 16),
            kind: Kind::Area,
            command: Some(Command::OpenBudget),
        });
        // Family friends count ([esi + 0x1d0], 0x539219..0x539346, 0x4cfcdb):
        // font [0x6f2aec] (10 pt), right-aligned immediately left of the
        // `$9,999,999`-wide money box ending at x = 178, y = 158.
        items.push(Item {
            rect: at(0, 158, 178, 16),
            kind: Kind::Friends(snapshot.cluster_friends),
            command: None,
        });
    }
    // The help balloon, over everything, while its owning subpanel shows.
    if let Some(help) = controls.help {
        let owner = items.iter().find_map(|i| match (help, &i.kind) {
            (
                Help::Sign(sign),
                Kind::Personality {
                    pet: false, zodiac, ..
                },
            ) if *zodiac == Some(sign) => Some(i.rect),
            (Help::Need { pet, .. }, Kind::Needs { pet: shown }) if *shown == pet => Some(i.rect),
            (Help::PetSkill { cat, .. }, Kind::PetSkills { kind, .. })
                if (*kind == PetKind::Cat) == cat =>
            {
                Some(i.rect)
            }
            (Help::ReportCard, Kind::ReportCard { .. }) => Some(i.rect),
            (Help::House(_), Kind::House { .. }) => Some(i.rect),
            (Help::JobSkill(_), Kind::Skills { .. }) => Some(i.rect),
            (Help::FameSkill(_) | Help::FameLevel(_) | Help::FameFriends, Kind::Fame { .. }) => {
                Some(i.rect)
            }
            _ => None,
        });
        // A job gadget's balloon is stored in `[live_panel + 0x158]` and
        // attached to the game window (`0x51a0a2..0x51a0b5`), not a child of
        // `cTSWinJobPanel` (`[balloon + 0x114]`, used only for positioning at
        // `0x51004b`). Neither selection changes (`0x51c5a6`, panel 3 at
        // `0x51cb81..0x51ccfc`) nor hiding the friends gadget (`0x531050`)
        // dismiss `cTSWinBalloon` (`0x50fb7f`): it keeps drawing over the Job
        // subpanel rect with its press-time text (`JobHelpPress::pin`) until
        // the panel changes (`0x51d375`), a press lands outside the live panel
        // (`0x51d2ee`, `0x51d32c`), or another help button is pressed.
        let strip_owner = || {
            items
                .iter()
                .find(|i| i.kind == Kind::Stretched(id::STRIP))
                .map(|i| i.rect)
        };
        let balloon = match help {
            Help::JobGadget(gadget) => items.iter().find_map(|i| match &i.kind {
                Kind::Work {
                    work, performance, ..
                } => Some((
                    i.rect,
                    Kind::JobHelp {
                        gadget,
                        owner: i.rect,
                        work: work.clone(),
                        performance: *performance,
                    },
                )),
                Kind::ReportCard { .. } | Kind::PetSkills { .. } | Kind::Fame { .. } => {
                    snapshot.selected_resident().map(|resident| {
                        (
                            i.rect,
                            Kind::JobHelp {
                                gadget,
                                owner: i.rect,
                                work: resident.work.clone(),
                                performance: resident.performance,
                            },
                        )
                    })
                }
                _ => None,
            }),
            Help::Relation(slot) => (controls.expanded
                && controls.mode == Mode::Live
                && controls.panel == Some(Panel::Relationships))
            .then(|| {
                let owner = strip_owner()?;
                let relation = items
                    .iter()
                    .filter_map(|i| match &i.kind {
                        Kind::Relation { relation, .. } => Some(relation),
                        _ => None,
                    })
                    .nth(usize::from(slot))?;
                Some((
                    owner,
                    Kind::RelationHelp {
                        relation: relation.clone(),
                        owner,
                    },
                ))
            })
            .flatten(),
            // 0x51bf4b..0x51bfb3: the row's balloon, over the subpanel,
            // with the row's text for the selected person (0x5215c2).
            Help::Trait(index) => items.iter().find_map(|i| match &i.kind {
                Kind::Personality { traits, pet, .. } => {
                    let resident = snapshot.selected_resident()?;
                    Some((
                        i.rect,
                        Kind::TraitHelp {
                            index,
                            value: *traits.get(usize::from(index))?,
                            pet: *pet,
                            guid: resident.guid,
                            owner: i.rect,
                        },
                    ))
                }
                _ => None,
            }),
            Help::Interest(_) => (controls.expanded
                && controls.mode == Mode::Live
                && controls.panel == Some(Panel::Interests)
                && snapshot.selected_resident().is_some_and(|r| !r.pet))
            .then(|| strip_owner().map(|owner| (owner, Kind::Help { help, owner })))
            .flatten(),
            _ => owner.map(|owner| (owner, Kind::Help { help, owner })),
        };
        if let Some((owner, kind)) = balloon {
            items.push(Item {
                rect: Rect::new(owner.x + owner.width, owner.y, 0, 0),
                kind,
                command: None,
            });
        }
    }
    // `0x514008..0x51401b`: Options help balloons and Quick Tips attach to the
    // root HUD above the cluster so narrow windows never draw the cluster over
    // them.
    items.sort_by_key(|i| matches!(i.kind, Kind::OptionsBalloon(_) | Kind::OptionsTooltip(_)));
    items
}

/// Whether `help`'s control is currently visible and pressable for `snapshot`
/// and `panel`. Used to guard stale presses before redraw so a hidden control
/// cannot open a balloon.
pub fn help_matches_snapshot(help: Help, snapshot: &Snapshot, panel: Option<Panel>) -> bool {
    if !help.is_valid() {
        return false;
    }
    // A portrait's balloon stays while its person is in the family,
    // whoever is selected and whatever panel is open.
    if let Help::Portrait { object, guid, .. } = help {
        return snapshot
            .residents
            .iter()
            .any(|r| r.object == object && r.guid == guid);
    }
    // The house panel shows the lot, not the selected person, so its
    // labels take a press whoever is selected. The panel closes on a lot
    // that is not residential (0x51d3f9).
    if let Help::House(_) = help {
        return panel == Some(Panel::House) && snapshot.residential;
    }
    let Some(resident) = snapshot.selected_resident() else {
        return false;
    };
    match help {
        Help::Sign(sign) => {
            panel == Some(Panel::Personality) && !resident.pet && resident.zodiac == Some(sign)
        }
        Help::Need { pet, .. } => panel == Some(Panel::Needs) && resident.pet == pet,
        Help::PetSkill { cat, .. } => {
            panel == Some(Panel::Job)
                && resident.job_panel(snapshot.superstar)
                    == JobPanel::PetSkills(if cat { PetKind::Cat } else { PetKind::Dog })
        }
        Help::ReportCard => {
            panel == Some(Panel::Job)
                && resident.job_panel(snapshot.superstar) == JobPanel::ReportCard
        }
        Help::FameSkill(_) | Help::FameLevel(_) | Help::FameFriends => {
            panel == Some(Panel::Job) && resident.job_panel(snapshot.superstar) == JobPanel::Fame
        }
        Help::JobSkill(_) => {
            panel == Some(Panel::Job) && resident.job_panel(snapshot.superstar) == JobPanel::Adult
        }
        // The friends gadget is hidden while the family has enough
        // (`0x531050`), and takes no press then.
        Help::JobGadget(gadget) => {
            panel == Some(Panel::Job)
                && resident.job_panel(snapshot.superstar) == JobPanel::Adult
                && (gadget != JobGadget::Friends
                    || job_friends_shown(&resident.work, snapshot.family_friends))
        }
        Help::Interest(index) => {
            panel == Some(Panel::Interests)
                && !resident.pet
                && if resident.school_age {
                    CHILD_INTERESTS.contains(&usize::from(index))
                } else {
                    ADULT_INTERESTS.contains(&usize::from(index))
                }
        }
        Help::Relation(_) => panel == Some(Panel::Relationships) && !snapshot.relations.is_empty(),
        Help::Portrait { .. } => false,
        Help::Trait(_) => panel == Some(Panel::Personality),
        Help::House(_) => false,
    }
}

/// Whether an already-open `help` balloon stays visible for `snapshot` and
/// `panel`.
///
/// For `Help::JobGadget(_)`, `cTSWinBalloon` is stored in `[live_panel + 0x158]`
/// and attached to the game window (`0x51a0a2..0x51a0b5`), not a child of
/// `cTSWinJobPanel` (`+0x110`). Neither a selection change on panel 3
/// (`0x51c5a6`, `0x51cb81..0x51ccfc`) nor hiding the friends gadget (`0x531050`)
/// dismisses it (`0x50fb7f`): it stays open with its press-time text
/// ([`JobHelpPress`]) while `Panel::Job` remains open for any selected resident.
///
/// For `Help::Interest(_)`, `0x51cb37..0x51cb81` refreshes an open interest
/// balloon across human selection switches (including adult <-> child) and
/// `0x51c2b0..0x51c2f5` keeps it open across Interests page changes; switching
/// to a pet switches away from panel 6 (`0x51ce13`) and dismisses it.
pub fn help_stays_open(help: Help, snapshot: &Snapshot, panel: Option<Panel>) -> bool {
    if !help.is_valid() {
        return false;
    }
    match help {
        Help::JobGadget(_) => panel == Some(Panel::Job) && snapshot.selected_resident().is_some(),
        Help::Interest(_) => {
            panel == Some(Panel::Interests) && snapshot.selected_resident().is_some_and(|r| !r.pet)
        }
        _ => help_matches_snapshot(help, snapshot, panel),
    }
}

/// What a job gadget's balloon is made from: the person's job as it
/// stood at the press. The original fills the balloon once, in the press
/// handler (`0x53074c` calls `0x530af1`, which has no other caller), and
/// never again while it is open, so a promotion or a new performance band
/// leaves an open balloon as it was. Hosts take it with
/// [`JobHelpPress::take`] when they apply a [`Command::Help`], and
/// [`JobHelpPress::pin`] it to each layout before [`fit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobHelpPress {
    gadget: JobGadget,
    work: Work,
    performance: i16,
}

impl JobHelpPress {
    /// The job behind `help`'s balloon, from `snapshot`'s selected person,
    /// if `help` is a job gadget's. Hosts call it with the help open after
    /// the press, so a press that closed the balloon takes nothing.
    pub fn take(help: Option<Help>, snapshot: &Snapshot) -> Option<Self> {
        let Some(Help::JobGadget(gadget)) = help else {
            return None;
        };
        let resident = snapshot.selected_resident()?;
        Some(Self {
            gadget,
            work: resident.work.clone(),
            performance: resident.performance,
        })
    }

    /// Makes the laid-out balloon of the same gadget, if any, show the job
    /// as it stood at the press. In `Sims.exe` 1.91, `cTSWinBalloon` stays
    /// open across both friends-gadget hides (`0x531050`) and selection
    /// switches on the Job tab (`0x51cb81..0x51ccfc`).
    pub fn pin(&self, items: &mut [Item]) {
        for item in items {
            if let Kind::JobHelp {
                gadget,
                work,
                performance,
                ..
            } = &mut item.kind
                && *gadget == self.gadget
            {
                work.clone_from(&self.work);
                *performance = self.performance;
            }
        }
    }
}

/// What the funds box is sized by (`0x6cd39c`, measured at 0x539062).
const FUNDS_BOX_TEXT: &str = "$9,999,999";

/// Finishes what [`layout()`] cannot without the fonts and the install's
/// texts: sizes the sign of the zodiac's press area to its name, as the
/// personality panel sizes its control (0x51cd7f..0x51cdfe), sizes the
/// Report Card grade button (`0x532c20..0x532c4a`), and lays out the help
/// balloon, a portrait's from `faces`' bio of the person. Hosts call it
/// after [`layout()`]; without it the sign and grade button cannot be
/// pressed and no balloon shows.
pub fn fit(items: &mut [Item], art: &Art, texts: &Texts, faces: &Faces) {
    for item in items {
        match &item.kind {
            Kind::Area if item.command == Some(Command::OpenBudget) => {
                if let Some(font) = art.font(10) {
                    let width = font.box_width(FUNDS_BOX_TEXT);
                    let right = item.rect.x.saturating_add(item.rect.width);
                    item.rect = Rect::new(
                        right.saturating_sub(width),
                        item.rect.y,
                        width,
                        font.line_height,
                    );
                }
            }
            Kind::Sign { sign, panel } => {
                if let Some(font) = art.font(ZODIAC_FONT) {
                    let name = ZODIAC_NAMES[usize::from((*sign).clamp(1, 12) - 1)];
                    let line = font.line_height;
                    item.rect = Rect::new(
                        panel.x.saturating_add(5),
                        panel.y.saturating_add(panel.height - line - 5),
                        // The font's box measure (`+0x68`, 0x51cdb7).
                        font.box_width(name),
                        line,
                    );
                }
            }
            Kind::ReportCardButton { panel } => {
                if let Some(font) = art.font(REPORT_CARD_GRADE_FONT) {
                    let line = font.line_height;
                    item.rect = Rect::new(
                        panel.x,
                        panel.y.saturating_add((panel.height - line) / 2),
                        panel.width,
                        line,
                    );
                }
            }
            Kind::Help {
                help: Help::Portrait { guid, sign, .. },
                owner,
            } => {
                let text = texts.portrait(*sign, faces.bio(*guid).unwrap_or_default());
                let laid = balloon::lay_out(art, &text, *owner);
                item.rect = laid.rect;
                item.kind = Kind::Balloon(laid);
            }
            Kind::TraitLabel {
                index,
                panel,
                language,
            } => {
                if let Some(rows) = trait_rows(art, *panel, *language) {
                    item.rect = rows[usize::from(*index).min(4)].label;
                }
            }
            Kind::HouseLabel { index, panel } => {
                if let Some(labels) = house_labels(art, *panel) {
                    item.rect = labels[usize::from(*index).min(8)];
                }
            }
            Kind::TraitHelp {
                index,
                value,
                pet,
                guid,
                owner,
            } => {
                // The picture is the portrait atlas's first cell: 0x4e92a8
                // hands back the atlas 0x4e7082 builds from the template
                // and the face (0x4e9362..0x4e937e), and 0x521707..
                // 0x52172a shows its (0, 0, 45, 45). Without the face, or
                // without the template (0x4e9360), there is no atlas and
                // the slot stays empty.
                let picture = faces.portrait(art, *guid, 0);
                if let Some(text) =
                    texts.personality(*index, *pet, *value, picture.as_ref().map(|_| *guid))
                {
                    let mut laid = balloon::lay_out(art, &text, *owner);
                    laid.face = picture;
                    item.rect = laid.rect;
                    item.kind = Kind::Balloon(laid);
                }
            }
            Kind::JobGadget {
                gadget,
                panel,
                language,
            } => {
                let layout = job_layout(*panel, *language);
                if let Some(rect) = job_gadget_rect_in(art, *panel, *gadget, &layout) {
                    item.rect = rect;
                }
            }
            Kind::JobHelp {
                gadget,
                owner,
                work,
                performance,
            } => {
                if let Some(text) = texts.job(*gadget, work, *performance) {
                    let laid = balloon::lay_out(art, &text, *owner);
                    item.rect = laid.rect;
                    item.kind = Kind::Balloon(laid);
                }
            }
            Kind::RelationHelp { relation, owner } => {
                let full_name = balloon::format_relation_full_name(
                    faces.name(relation.guid).unwrap_or_default(),
                    &relation.surname,
                );
                if let Some(text) = texts.relation(
                    relation,
                    &full_name,
                    relation.sign,
                    faces.bio(relation.guid).unwrap_or_default(),
                ) {
                    let mut laid = balloon::lay_out(art, &text, *owner);
                    laid.relation = Some(relation.guid);
                    item.rect = laid.rect;
                    item.kind = Kind::Balloon(laid);
                }
            }
            Kind::Help { help, owner } => {
                if let Some(text) = texts.get(*help) {
                    let laid = balloon::lay_out(art, text, *owner);
                    item.rect = laid.rect;
                    item.kind = Kind::Balloon(laid);
                }
            }
            _ => {}
        }
    }
}

/// Object GUIDs referenced by any laid-out help balloon in `items`, so
/// hosts can pre-load their catalog thumbnails via [`Thumbnails::read`].
pub fn balloon_objects(items: &[Item]) -> impl Iterator<Item = u32> + '_ {
    items
        .iter()
        .flat_map(|item| match &item.kind {
            Kind::Balloon(balloon) => Some(balloon.objects()),
            _ => None,
        })
        .flatten()
}
