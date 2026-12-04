//! The live strip beside the cluster: the portraits, the mood gauge, the needs and the open sub-panel's gadgets.

use super::*;

/// The live-mode strip: portraits at the left, the gadget and the subpanel
/// to its right. At width 800 the gadget sits at `x = 413` with a 280 px
/// subpanel from 520; at width 1024 (`0x518f40..0x518f48`, `0x51f258..0x51f260`,
/// `0x51f527..0x51f52f`) the gadget stays at `x = 413` and the subpanel
/// widens by 224 px (`0xe0`). Any wider viewport keeps the gadget anchored
/// beside the 4-column portrait block at `x = 413` and gives the extra width
/// to the active subpanel so the gadget never teleports away from the portraits.
pub(super) fn live_strip(
    items: &mut Vec<Item>,
    strip: Rect,
    snapshot: &Snapshot,
    controls: &Controls,
) {
    let extra = strip
        .x
        .saturating_add(strip.width)
        .saturating_sub(800)
        .max(0);
    let gadget = Rect::new(
        strip.x + strip.width - (NEEDS_WIDTH + extra),
        strip.y,
        108,
        STRIP,
    );
    // The subpanel (0x517d9e, 0x517e3d): (0, 50, 280, 150) in a holder at
    // (300, 0) of the 150-high live panel at the strip's left, so 280 by
    // 100 from 300 into the strip, a pixel under the gadget's right edge,
    // and 224 wider at 1024 (0x51f258..0x51f260). Held to the gadget, as
    // the hit test is, so a window narrower than 800 keeps them together.
    let subpanel = Rect::new(
        gadget.x.saturating_add(SUBPANEL_FROM_GADGET),
        strip.y,
        SUBPANEL_WIDTH + extra,
        STRIP,
    );
    // The portraits: eight buttons made with the panel (0x5189ca..0x518a70),
    // 45 by 45, laid out once (0x518ca6, 0x4ebdfa) from (9, 55) of the
    // live panel (0x6f3a60, 0x6f3a64), a strip's (9, 5), 45 apart and
    // wrapping past 189 (0x6f3a68): four columns and two rows at both of
    // its window sizes, the wider panel at 1024 moving only the subpanel.
    // Member n of the family takes button n, the first eight only
    // (0x51cf14..0x51cf1f); no more show and nothing scrolls. A window
    // narrower than 800, which the original does not have, gets as many
    // columns as fit before the gadget, and two rows of them.
    let columns = ((gadget.x - strip.x - 9) / 45).clamp(1, PORTRAIT_COLUMNS);
    let shown = usize::try_from(columns * 2)
        .unwrap_or(PORTRAITS)
        .min(PORTRAITS);
    let selected = snapshot.selected_resident();
    for (n, resident) in snapshot.residents.iter().enumerate().take(shown) {
        let n = i32::try_from(n).unwrap_or(i32::MAX);
        let x = strip.x + 9 + 45 * (n % columns);
        let y = strip.y + 5 + 45 * (n / columns);
        // 0x51ca97: highlights the roster slot matching `+0xe8` (matched by
        // neighbor/GUID at 0x51c5ef -> 0x4e97dc).
        let is_selected = selected.is_some_and(|s| s.object == resident.object);
        let rect = Rect::new(x, y, 45, 45);
        // 0x51eecc: with no other badge, the person the camera follows
        // gets the follow marker.
        let badge = match resident.portrait_badge() {
            PortraitBadge::None if controls.followed == Some(resident.object) => {
                PortraitBadge::Followed
            }
            badge => badge,
        };
        items.push(Item {
            rect,
            kind: Kind::Portrait {
                guid: resident.guid,
                selected: is_selected,
                badge,
            },
            command: Some(Command::Select {
                sim: resident.object,
            }),
        });
    }
    items.push(Item {
        rect: gadget,
        kind: Kind::Image(id::GAUGE),
        command: None,
    });
    if let Some(resident) = selected {
        mood_bars(items, gadget, resident.motives[sims_sim::motives::MOOD]);
    }
    // Measured on the original's screen; the old prototype had the needs
    // button at (4, 33) and the first two rows two and one pixels higher.
    let g = |x: i32, y: i32, w: i32, h: i32| gadget.offset(x, y).with_size(w, h);
    let ig_disabled = !controls.interests_gifts_enabled
        || matches!(
            Selected::of(snapshot),
            Selected::Pet | Selected::NonHousehold
        );
    let open_panel = controls
        .panel
        .filter(|&panel| panel != Panel::House || snapshot.residential);
    for (id, panel, x, y, w, h) in [
        (id::NEEDS, Panel::Needs, 9, 31, 32, 39),
        (id::INTERESTS, Panel::Interests, 44, 4, 27, 30),
        (id::RELATIONSHIPS, Panel::Relationships, 76, 4, 27, 30),
        (id::PERSONALITY, Panel::Personality, 44, 35, 27, 30),
        (id::JOB, Panel::Job, 76, 35, 27, 30),
        (id::GIFTS, Panel::Gifts, 44, 66, 27, 30),
        (id::HOUSE, Panel::House, 76, 66, 27, 30),
    ] {
        // 0x51c5a6..0x51c9e5: selecting a pet (`person.data[65] > 1`) or
        // non-household Sim disables Interests ([esi + 0x170]) and Gifts
        // ([esi + 0x174]), and clearing selection (`0x51c5e1 -> 0x51c775`)
        // preserves their previous enabled state via
        // `controls.interests_gifts_enabled`. Whether another panel opens is
        // for the host to check at the press ([`check_press`]).
        let disabled = ig_disabled && matches!(panel, Panel::Interests | Panel::Gifts);
        items.push(Item {
            rect: g(x, y, w, h),
            kind: Kind::Button {
                id,
                cells: 4,
                selected: !disabled && open_panel == Some(panel),
            },
            command: (!disabled).then_some(Command::OpenPanel(panel)),
        });
    }
    // The original shows no needs without a selected Sim.
    if let (Some(resident), Some(Panel::Needs)) = (selected, open_panel) {
        let panel = subpanel;
        items.push(Item {
            rect: panel,
            kind: Kind::Needs { pet: resident.pet },
            command: None,
        });
        // The title, labels and meters, measured on the original's
        // screen: meters 60 by 5 in two columns 100 apart, rows 19 apart,
        // each label centered 15 above its meter.
        items.push(Item {
            rect: panel.offset(7, 2).with_size(100, 20),
            kind: Kind::Text {
                text: "Needs".into(),
                size: 11,
                rgb: LABEL,
                align: Align::Left,
            },
            command: None,
        });
        for (n, (name, motive)) in NEEDS.iter().enumerate() {
            let (column, row) = ((n % 2) as i32, (n / 2) as i32);
            let x = panel.x + 20 + 100 * column;
            let y = panel.y + 33 + 19 * row;
            items.push(Item {
                rect: Rect::new(x, y - 15, 60, 14),
                kind: Kind::Text {
                    text: (*name).into(),
                    size: 8,
                    rgb: LABEL,
                    align: Align::Center,
                },
                command: None,
            });
            let meter_val = controls
                .meters
                .map_or(resident.motives[*motive], |m| m[n] as f32);
            items.push(Item {
                rect: Rect::new(x, y, 60, 5),
                kind: Kind::Meter(meter_val),
                command: None,
            });
            // The bar draws its arrows after its meter (0x50c2fa), at its
            // anchors in the need control.
            if let Some(arrows) = controls.trends[n] {
                items.push(Item {
                    rect: Rect::new(panel.x + 100 * column, panel.y + 21 + 19 * row, 100, 20),
                    kind: Kind::Trend(arrows),
                    command: None,
                });
            }
            // Clickable NeedMeter control (`0x513330`, `0x519a34..0x519a9e`:
            // 100x20 controls placed at 19px vertical stride from (0, 21)).
            items.push(Item {
                rect: Rect::new(panel.x + 100 * column, panel.y + 21 + 19 * row, 100, 20),
                kind: Kind::Area,
                command: Some(Command::Help(Help::Need {
                    pet: resident.pet,
                    index: n as u8,
                })),
            });
        }
    }
    if let (Some(resident), Some(Panel::Personality)) = (selected, open_panel) {
        let panel = subpanel;
        // 0x51d650..0x51d663, 0x51d1cc..0x51d1ee: pets (`person.data[65] > 1`)
        // hide the zodiac sign control `[esi + 0x1c4]`.
        let zodiac = (!resident.pet).then_some(resident.zodiac).flatten();
        items.push(Item {
            rect: panel.offset(7, 2).with_size(100, 20),
            kind: Kind::Text {
                text: "Personality".into(),
                size: 11,
                rgb: LABEL,
                align: Align::Left,
            },
            command: None,
        });
        items.push(Item {
            rect: panel,
            kind: Kind::Personality {
                traits: resident.personality,
                zodiac,
                pet: resident.pet,
            },
            command: None,
        });
        if let Some(sign) = zodiac {
            items.push(Item {
                rect: Rect::new(panel.x + 5, panel.y + panel.height - 5, 0, 0),
                kind: Kind::Sign { sign, panel },
                command: Some(Command::Help(Help::Sign(sign))),
            });
        }
        // The rows' labels (0x51bf4b..0x51bfb3), human or pet.
        for index in 0..5 {
            items.push(Item {
                rect: Rect::new(panel.x, panel.y, 0, 0),
                kind: Kind::TraitLabel {
                    index,
                    panel,
                    language: controls.language,
                },
                command: Some(Command::Help(Help::Trait(index))),
            });
        }
    }
    if let (Some(resident), Some(Panel::Job)) = (selected, open_panel) {
        let panel = subpanel;
        // 0x51d598..0x51d624, 0x51cbf8..0x51ccf4: Job-tab subpanel priority:
        // 1) school-age child -> Report Card ([esi + 0x124]),
        // 2) dog/cat pet -> Pet Skills ([esi + 0x114]/[esi + 0x118]),
        // 3) Superstar fame (0x4cfe2c) -> Fame ([esi + 0x11c]),
        // 4) otherwise -> Adult Job ([esi + 0x110]).
        match resident.job_panel(snapshot.superstar) {
            JobPanel::ReportCard => {
                items.push(Item {
                    rect: panel,
                    kind: Kind::ReportCard {
                        grade: resident.school_grade.clone(),
                    },
                    command: None,
                });
                items.push(Item {
                    rect: Rect::new(panel.x, panel.y + panel.height / 2, 0, 0),
                    kind: Kind::ReportCardButton { panel },
                    command: Some(Command::Help(Help::ReportCard)),
                });
            }
            JobPanel::PetSkills(kind) => {
                items.push(Item {
                    rect: panel
                        .offset(PET_SKILLS_TITLE[0], PET_SKILLS_TITLE[1])
                        .with_size(100, 20),
                    kind: Kind::Text {
                        text: "Pet Skills".into(),
                        size: 11,
                        rgb: LABEL,
                        align: Align::Left,
                    },
                    command: None,
                });
                items.push(Item {
                    rect: panel,
                    kind: Kind::PetSkills {
                        kind,
                        skills: [resident.skills[0], resident.skills[1], resident.skills[2]],
                    },
                    command: None,
                });
                let [lx, ly, lw, lh] = PET_SKILL_LABEL;
                for n in 0..3i32 {
                    items.push(Item {
                        rect: Rect::new(panel.x + lx, panel.y + ly + SKILL_PITCH * n, lw, lh),
                        kind: Kind::Area,
                        command: Some(Command::Help(Help::PetSkill {
                            cat: kind == PetKind::Cat,
                            index: n as u8,
                        })),
                    });
                }
            }
            JobPanel::Fame => {
                items.push(Item {
                    rect: panel,
                    kind: Kind::Fame {
                        fame_level: resident.fame_level,
                        fame_title: resident.fame_title.clone(),
                        skills: resident.skills,
                        needs: resident.fame_needs,
                        friends_text: resident.fame_friends_text.clone(),
                    },
                    command: None,
                });
                // Six skill label buttons (0x6f3eb0[0..6], 62x16).
                let [lx, ly, lw, lh] = FAME_SKILL_LABEL;
                for n in 0..6i32 {
                    items.push(Item {
                        rect: Rect::new(panel.x + lx, panel.y + ly + SKILL_PITCH * n, lw, lh),
                        kind: Kind::Area,
                        command: Some(Command::Help(Help::FameSkill(n as u8))),
                    });
                }
                // Fame level title button (0x6f3eb0[6] = (3, 45), 102x16;
                // 0x52c2ba / 0x52d462 keep level 1 if fame_level is outside 0..=10).
                let [tx, ty, tw, th] = FAME_LEVEL_BUTTON;
                let fame_balloon_level = if (0..=10).contains(&resident.fame_level) {
                    resident.fame_level as u8
                } else {
                    1
                };
                items.push(Item {
                    rect: Rect::new(panel.x + tx, panel.y + ty, tw, th),
                    kind: Kind::Area,
                    command: Some(Command::Help(Help::FameLevel(fame_balloon_level))),
                });
                // Friends total starpower button (0x6f3c58 = (3, 75), 120x15).
                let [fx, fy, fw, fh] = FAME_FRIENDS_BUTTON;
                items.push(Item {
                    rect: Rect::new(panel.x + fx, panel.y + fy, fw, fh),
                    kind: Kind::Area,
                    command: Some(Command::Help(Help::FameFriends)),
                });
            }
            JobPanel::Adult => {
                // The title where the job panel's draw puts it
                // (0x530340, 0x53034b).
                let [tx, ty] = job_title(panel, controls.language);
                let layout = job_layout(panel, controls.language);
                items.push(Item {
                    rect: panel.offset(tx, ty).with_size(100, 20),
                    kind: Kind::Text {
                        text: "Job".into(),
                        size: 11,
                        rgb: LABEL,
                        align: Align::Left,
                    },
                    command: None,
                });
                items.push(Item {
                    rect: panel,
                    kind: Kind::Skills {
                        skills: resident.skills,
                        needs: resident.needs,
                    },
                    command: None,
                });
                items.push(Item {
                    rect: panel,
                    kind: Kind::Work {
                        work: resident.work.clone(),
                        performance: resident.performance,
                        family_friends: snapshot.family_friends,
                    },
                    command: None,
                });
                // The six skill labels open their help balloons (`0x53074c`
                // code 1), as the Superstar panel's do.
                for n in 0..6 {
                    items.push(Item {
                        rect: job_skill_button(&layout, panel, n),
                        kind: Kind::Area,
                        command: Some(Command::Help(Help::JobSkill(n as u8))),
                    });
                }
                // The left column's gadgets open their help balloons
                // through the same handler (`0x53074c` code 1); the
                // friends gadget only while it shows (`0x531050`). They
                // are pushed after the skill labels, so they are on top
                // where the two overlap (x 93 to 97): the panel adds the
                // labels first (`0x52f68b`) and the gadgets after
                // (`0x52ff02`), each child goes to the front of the list
                // (`0x5dc33c`), and a press goes to the first visible
                // child from the front that holds it (`0x5dccee..0x5dcd2d`).
                for gadget in JobGadget::ALL {
                    if gadget == JobGadget::Friends
                        && !job_friends_shown(&resident.work, snapshot.family_friends)
                    {
                        continue;
                    }
                    items.push(Item {
                        rect: Rect::default(),
                        kind: Kind::JobGadget {
                            gadget,
                            panel,
                            language: controls.language,
                        },
                        command: Some(Command::Help(Help::JobGadget(gadget))),
                    });
                }
            }
        }
    }
    if let (Some(resident), Some(Panel::Interests)) = (selected, open_panel) {
        let panel = subpanel;
        interests(items, panel, resident, controls);
    }
    if let (Some(_), Some(Panel::Relationships)) = (selected, open_panel) {
        let panel = subpanel;
        relationships(items, panel, snapshot, controls);
    }
    if let (Some(_), Some(Panel::Gifts)) = (selected, open_panel) {
        let panel = subpanel;
        gifts(items, panel, snapshot, controls);
    }
    // The house panel's draw needs no selected Sim (0x52e49e), but with
    // nobody selected no panel is open ([`Controls::follow`]), and
    // `0x51d3f9..0x51d40f` closes panel 4 on non-residential lots.
    if open_panel == Some(Panel::House) {
        let panel = subpanel;
        items.push(Item {
            rect: panel
                .offset(HOUSE_TITLE[0], HOUSE_TITLE[1])
                .with_size(100, 20),
            kind: Kind::Text {
                text: "House".into(),
                size: 11,
                rgb: LABEL,
                align: Align::Left,
            },
            command: None,
        });
        items.push(Item {
            rect: panel,
            kind: Kind::House {
                house: snapshot.house.clone(),
            },
            command: None,
        });
        // The ratings' and facts' labels (0x52e857..0x52e9ab).
        for index in 0..9 {
            items.push(Item {
                rect: Rect::new(panel.x, panel.y, 0, 0),
                kind: Kind::HouseLabel { index, panel },
                command: Some(Command::Help(Help::House(index))),
            });
        }
    }
    // A portrait's balloon (0x51b9dd..0x51ba00): its owner is the live
    // panel itself, 150 high, which the balloon takes as 50 lower
    // (0x50fc30), so the strip's top. [`fit`] lays it out.
    if let Some(help @ Help::Portrait { object, guid, .. }) = controls.help
        && snapshot
            .residents
            .iter()
            .any(|r| r.object == object && r.guid == guid)
    {
        items.push(Item {
            rect: Rect::new(strip.x + strip.width, strip.y, 0, 0),
            kind: Kind::Help { help, owner: strip },
            command: None,
        });
    }
}

/// Where the portraits' balloon stays open: the portraits' block, from
/// (9, 55) to (189, 150) in the 150-high live panel (`0x517f64..0x517f82`,
/// read at `0x51f29d..0x51f2ca`), so from the first portrait's corner, 180
/// across and 95 down. The pointer leaving it closes the balloon.
const PORTRAIT_BLOCK: [i32; 2] = [180, 95];

/// The live panel's portrait buttons (0x5189ca..0x518a70).
const PORTRAITS: usize = 8;

/// The portrait buttons' columns: from 9, 45 apart, up to 189
/// (0x6f3a60, 0x6f3a68; 0x4ebdfa).
const PORTRAIT_COLUMNS: i32 = 4;

/// The portraits' block (`PORTRAIT_BLOCK`) in the laid-out `items`; none
/// without portraits.
pub fn portrait_block(items: &[Item]) -> Option<Rect> {
    let first = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Portrait { .. }))?;
    Some(Rect::new(
        first.rect.x,
        first.rect.y,
        PORTRAIT_BLOCK[0],
        PORTRAIT_BLOCK[1],
    ))
}

/// The person whose portrait is at `point`, and the portrait's place.
pub fn portrait_at(items: &[Item], [x, y]: [i32; 2]) -> Option<(u16, Rect)> {
    items.iter().find_map(|i| match (&i.kind, &i.command) {
        (Kind::Portrait { .. }, Some(Command::Select { sim })) if i.rect.contains(x, y) => {
            Some((*sim, i.rect))
        }
        _ => None,
    })
}

/// The Relationships card `(slot, guid)` at `point` in the laid-out `items`,
/// matching [`press`]'s top-down hit order so hosts can reject stale presses
/// after page, filter, selection, or score changes before redraw.
pub fn relation_at(items: &[Item], [x, y]: [i32; 2]) -> Option<(u16, u32)> {
    items
        .iter()
        .rev()
        .find_map(|i| match (&i.kind, &i.command) {
            (Kind::Relation { relation, .. }, Some(Command::Help(Help::Relation(slot))))
                if i.rect.contains(x, y) =>
            {
                Some((*slot, relation.guid))
            }
            _ => None,
        })
}
