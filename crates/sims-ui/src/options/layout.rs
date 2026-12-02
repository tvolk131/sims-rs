//! Laying out the Options panel strip: the action buttons, the subpanel
//! tabs, and each subpanel's controls, labels and dividers.

use super::*;

/// Default label font size (`[0x6f2ae8]`, 9 pt, `0x5145b0`, `0x51509e`).
pub(super) const LABEL_FONT: u8 = 9;
/// Radio column header font size (`[0x6f2ae4]`, 8 pt, `0x514e12`).
const HEADER_FONT: u8 = 8;

/// Divider positions relative to the options strip (`cWinOptions::OnDraw`,
/// `0x516160..0x5161bd`).
const HORIZ_DIVIDER_POS: [i32; 2] = [16, 51];
const VERT_DIVIDER_POS: [i32; 2] = [222, 6];

/// Checkbox and radio cell dimensions (`optcheckbox.bmp` 120×21 / 6,
/// `optradio.bmp` 120×20 / 6, `0x5e4dbb`, `0x5376cd`).
const CHECKBOX_SIZE: [i32; 2] = [20, 21];
const RADIO_CELL_SIZE: [i32; 2] = [20, 20];
/// Play subpanel checkbox x-offset from label (`120 / -4 = -30`, `0x515de7`).
const PLAY_CHECKBOX_OFFSET_X: i32 = 30;

/// Lays out the Options panel strip (`cWinOptions`, `0x51409b..0x515ef6`) inside
/// `strip` (`(220, height - 100, width - 220, 100)`), using default English
/// coordinates and labels. Use [`layout_strip_with`] when `OptionsTexts` was
/// loaded from `GameData/UIText.iff`.
pub fn layout_strip(items: &mut Vec<Item>, strip: Rect, residential: bool, state: &OptionsState) {
    layout_strip_with(
        items,
        strip,
        residential,
        state,
        &OptionsTexts::default(),
        None,
    );
}

/// Lays out the Options panel strip with loaded [`OptionsTexts`] and optional
/// [`Art`] (for exact 9 pt / 8 pt font measurements matching `0x514636`,
/// `0x514a8a`, `0x5152d7`, `0x515b38`).
pub fn layout_strip_with(
    items: &mut Vec<Item>,
    strip: Rect,
    residential: bool,
    state: &OptionsState,
    texts: &OptionsTexts,
    art: Option<&Art>,
) {
    layout_strip_for_lot(
        items,
        strip,
        LotVisibility::from_residential(residential),
        state,
        texts,
        art,
        None,
    );
}

/// Lays out the Options panel strip with exact per-lot [`LotVisibility`]
/// (`0x4f2490..0x4f24e7`, `0x5177aa..0x517833`), clickable setting help labels
/// (`0x516719..0x51679a`), open Options help balloon, and Quick Tips hover
/// tooltips (`0x5164ef..0x5164ff -> 0x517a6f`).
pub fn layout_strip_for_lot(
    items: &mut Vec<Item>,
    strip: Rect,
    visibility: LotVisibility,
    state: &OptionsState,
    texts: &OptionsTexts,
    art: Option<&Art>,
    pointer: Option<[i32; 2]>,
) {
    let at = |x: i32, y: i32, w: i32, h: i32| Rect::new(strip.x + x, strip.y + y, w, h);
    let label_font = art.and_then(|a| a.font(LABEL_FONT));
    let header_font = art.and_then(|a| a.font(HEADER_FONT));
    let measure = |text: &str| {
        label_font.map_or_else(
            || i32::try_from(text.len()).unwrap_or(0) * 6,
            |font| font.width(text),
        )
    };
    let fit_label = |text: &str, max_w: i32| -> String {
        if max_w <= 0 {
            return String::new();
        }
        if measure(text) <= max_w {
            return text.to_owned();
        }
        let fit_prefix = |budget: i32| -> &str {
            let mut end = 0usize;
            for (idx, ch) in text.char_indices() {
                let next = idx + ch.len_utf8();
                if measure(&text[..next]) <= budget {
                    end = next;
                } else {
                    break;
                }
            }
            text[..end].trim_end()
        };
        let ellipsis = "...";
        let ell_w = measure(ellipsis);
        if ell_w < max_w {
            let prefix = fit_prefix(max_w - ell_w);
            if !prefix.is_empty() {
                return format!("{prefix}{ellipsis}");
            }
        }
        fit_prefix(max_w).to_owned()
    };
    let label_h = label_font.map_or(14, |f| f.line_height.max(1));
    let header_h = header_font.map_or(12, |f| f.line_height.max(1));

    // Compact left action/tab column on very narrow strips (< 360 px, e.g.
    // 500x480) so the subpanel still has room for disjoint controls and all
    // setting labels, while keeping native 1.91 action/tab coordinates at >= 600 px wide.
    let compact_left = strip.width < 360;
    let (horiz_x, horiz_w, vert_x, nbhd_pos, save_pos, quit_pos, gfx_pos, snd_pos, play_pos) =
        if compact_left {
            (
                2,
                142,
                146,
                [2, texts.nbhd_pos[1]],
                [52, texts.save_pos[1]],
                [92, texts.quit_pos[1]],
                [2, texts.graphics_pos[1]],
                [41, texts.sound_pos[1]],
                [89, texts.play_pos[1]],
            )
        } else {
            (
                HORIZ_DIVIDER_POS[0],
                201,
                VERT_DIVIDER_POS[0],
                texts.nbhd_pos,
                texts.save_pos,
                texts.quit_pos,
                texts.graphics_pos,
                texts.sound_pos,
                texts.play_pos,
            )
        };
    let subpanel_left = vert_x + 4;

    // Dividers (cWinOptions::OnDraw, 0x516153..0x5161fa). `Kind::Stretched`
    // clips the 201 px horizontal divider cleanly to `horiz_w` on very narrow strips.
    items.push(Item {
        rect: at(horiz_x, HORIZ_DIVIDER_POS[1], horiz_w, 2),
        kind: Kind::Stretched(id::TOOTHPICK_HORIZ),
        command: None,
    });
    items.push(Item {
        rect: at(vert_x, VERT_DIVIDER_POS[1], 2, 89),
        kind: Kind::Image(id::TOOTHPICK_VERT),
        command: None,
    });

    // Track hovered action/tab/Reset Tutorial button for Quick Tips (`0x517a6f`).
    let mut hovered_tip: Option<(Rect, &str)> = None;
    let mut check_tip = |rect: Rect, tip_idx: usize| {
        if state.play.quick_tips
            && pointer.is_some_and(|[px, py]| rect.contains(px, py))
            && !texts.action_tooltips[tip_idx].is_empty()
        {
            hovered_tip = Some((rect, texts.action_tooltips[tip_idx].as_str()));
        }
    };

    // Top row: Neighborhood, Save (`!no_save`, `0x5174ac..0x5174c5`), Quit.
    let nbhd_rect = at(nbhd_pos[0], nbhd_pos[1], 49, 37);
    check_tip(nbhd_rect, 0);
    items.push(Item {
        rect: nbhd_rect,
        kind: Kind::Button {
            id: id::NEIGHBORHOOD,
            cells: 4,
            selected: false,
        },
        command: Some(Command::OptionsAction(OptionsAction::Neighborhood)),
    });
    if visibility.can_save {
        let save_rect = at(save_pos[0], save_pos[1], 39, 39);
        check_tip(save_rect, 1);
        items.push(Item {
            rect: save_rect,
            kind: Kind::Button {
                id: id::SAVE,
                cells: 4,
                selected: false,
            },
            command: Some(Command::OptionsAction(OptionsAction::Save)),
        });
    }
    let quit_rect = at(quit_pos[0], quit_pos[1], 50, 40);
    check_tip(quit_rect, 2);
    items.push(Item {
        rect: quit_rect,
        kind: Kind::Button {
            id: id::QUIT,
            cells: 4,
            selected: false,
        },
        command: Some(Command::OptionsAction(OptionsAction::Quit)),
    });

    // Bottom row: Graphics, Sound, Play tab buttons (0x514236..0x514374).
    for (tip_idx, (bmp, pos, size, tab)) in [
        (id::GRAPHICS, gfx_pos, [38, 40], OptionsTab::Graphics),
        (id::SOUND, snd_pos, [47, 40], OptionsTab::Sound),
        (id::PLAY, play_pos, [55, 40], OptionsTab::Play),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = at(pos[0], pos[1], size[0], size[1]);
        check_tip(rect, 3 + tip_idx);
        items.push(Item {
            rect,
            kind: Kind::Button {
                id: bmp,
                cells: 4,
                selected: state.tab == Some(tab),
            },
            command: Some(Command::OpenOptionsTab(tab)),
        });
    }

    let push_label = |items: &mut Vec<Item>,
                      rect: Rect,
                      text: &str,
                      size: u8,
                      align: Align,
                      help: Option<OptionsHelp>| {
        items.push(Item {
            rect,
            kind: Kind::Text {
                text: text.to_owned(),
                size,
                rgb: LABEL,
                align,
            },
            command: help.map(Command::OptionsHelp),
        });
    };

    match state.tab {
        None => {}
        Some(OptionsTab::Graphics) => {
            // Left column: 4 rows laid out at (275, 9) step (200, 20) and checkboxes at
            // (245, 7) step (200, 20); row 0 (Anti-alias) is hidden after layout
            // (0x517485..0x51749b), so visible rows occupy indices 1, 2, 3.
            // On narrow windows (< 800 px wide), split the subpanel into
            // disjoint left/right bands and fit label strings to their column
            // width so no hit rects or rendered glyphs overlap, while preserving
            // exact 1.91 coordinates at >= 800 px.
            let right_limit = if compact_left {
                strip.width - 2
            } else {
                strip.width - 6
            };
            let native_fits = strip.width >= 580
                && texts.detail_radio_origin[0] + texts.detail_radio_size[0] + 5 <= strip.width;
            let (gfx_cb_x, gfx_label_x, radio_x, radio_w, left_label_max, right_label_max) =
                if native_fits {
                    (
                        texts.graphics_checkbox_origin[0],
                        texts.graphics_label_origin[0],
                        texts.detail_radio_origin[0],
                        texts.detail_radio_size[0],
                        i32::MAX,
                        i32::MAX,
                    )
                } else {
                    let compact_w = RADIO_CELL_SIZE[0] * 3;
                    let compact_radio_x =
                        (right_limit - compact_w).max(subpanel_left + CHECKBOX_SIZE[0] + 4);
                    let l_label_x = subpanel_left + CHECKBOX_SIZE[0] + 2;
                    let avail_labels = (compact_radio_x - 2 - l_label_x).max(0);
                    let l_max = (avail_labels - 2).max(0) / 2;
                    let r_max = (avail_labels - 2 - l_max).max(0);
                    (
                        subpanel_left,
                        l_label_x,
                        compact_radio_x,
                        compact_w,
                        l_max,
                        r_max,
                    )
                };
            let gfx_cb_step_y = if native_fits {
                texts.graphics_checkbox_step[1]
            } else {
                texts.graphics_checkbox_step[1].max(CHECKBOX_SIZE[1])
            };
            let gfx_lb_step_y = if native_fits {
                texts.graphics_label_step[1]
            } else {
                texts.graphics_label_step[1].max(CHECKBOX_SIZE[1])
            };
            let toggles = [
                (1, OptionsToggle::Shadows, OptionsHelp::Shadows),
                (2, OptionsToggle::Lighting, OptionsHelp::Lighting),
                (
                    3,
                    OptionsToggle::InterfaceEffects,
                    OptionsHelp::InterfaceEffects,
                ),
            ];
            for (row, toggle, help) in toggles {
                let cb_y = texts.graphics_checkbox_origin[1] + gfx_cb_step_y * row as i32;
                let lb_y = texts.graphics_label_origin[1] + gfx_lb_step_y * row as i32;
                items.push(Item {
                    rect: at(gfx_cb_x, cb_y, CHECKBOX_SIZE[0], CHECKBOX_SIZE[1]),
                    kind: Kind::Toggle {
                        id: id::CHECKBOX,
                        checked: state.is_checked(toggle),
                    },
                    command: Some(Command::ToggleOption(toggle)),
                });
                let fitted = if native_fits {
                    texts.graphics_labels[row].clone()
                } else {
                    fit_label(&texts.graphics_labels[row], left_label_max)
                };
                if !fitted.is_empty() {
                    let w = measure(&fitted);
                    push_label(
                        items,
                        at(gfx_label_x, lb_y, w, label_h),
                        &fitted,
                        LABEL_FONT,
                        Align::Left,
                        Some(help),
                    );
                }
            }

            // Right column labels: right-aligned to `detail_label_origin[0]` (480, 0x514a77..0x514af0).
            let max_detail_w = texts
                .detail_labels
                .iter()
                .map(|s| measure(s))
                .max()
                .unwrap_or(0);
            for (row, (text, help)) in texts
                .detail_labels
                .iter()
                .zip([OptionsHelp::TerrainDetail, OptionsHelp::CharacterDetail])
                .enumerate()
            {
                let y = texts.detail_label_origin[1] + texts.detail_label_step[1] * row as i32;
                if native_fits {
                    let detail_label_x = texts.detail_label_origin[0] - max_detail_w;
                    push_label(
                        items,
                        at(detail_label_x, y, max_detail_w, label_h),
                        text,
                        LABEL_FONT,
                        Align::Right,
                        Some(help),
                    );
                } else {
                    let fitted = fit_label(text, right_label_max);
                    if !fitted.is_empty() {
                        let w = measure(&fitted);
                        let x = (radio_x - 2 - w).max(gfx_label_x + left_label_max + 2);
                        push_label(
                            items,
                            at(x, y, w, label_h),
                            &fitted,
                            LABEL_FONT,
                            Align::Right,
                            Some(help),
                        );
                    }
                }
            }

            // Column headers "Low", "Med", "High" above the radio groups (`0x514efa..0x514f0a`:
            // span `[radio_x - 8, radio_x + radio_w + 5)`, divided into exact thirds at
            // `0x537b3c..0x537b96`).
            let radio_y = texts.detail_radio_origin[1];
            let header_y = radio_y - 7 - header_h;
            let cell_offsets = [
                0,
                (radio_w - RADIO_CELL_SIZE[0]) / 2,
                radio_w - RADIO_CELL_SIZE[0],
            ];
            let max_hdr_w = texts
                .detail_headers
                .iter()
                .map(|h| header_font.map_or(24, |f| f.width(h)))
                .max()
                .unwrap_or(24);
            let min_hdr_total = max_hdr_w * 3;
            let hdr_right = (radio_x + radio_w + 5).min(strip.width);
            let hdr_left = (radio_x - 8).min(hdr_right - min_hdr_total).max(0);
            let hdr_total = (hdr_right - hdr_left).max(0);
            let third = hdr_total / 3;
            for (col, hdr) in texts.detail_headers.iter().enumerate() {
                let align = match col {
                    0 => Align::Left,
                    1 => Align::Center,
                    _ => Align::Right,
                };
                let (hx, hw) = match col {
                    0 => (hdr_left, third),
                    1 => (hdr_left + third, third),
                    _ => (hdr_left + third * 2, hdr_total - third * 2),
                };
                push_label(
                    items,
                    at(hx, header_y, hw, header_h),
                    hdr,
                    HEADER_FONT,
                    align,
                    None,
                );
            }

            // 3-way radio groups for Terrain Detail and Character Detail (0x53774d..0x5377ac).
            for (row, radio) in [OptionsRadio::TerrainDetail, OptionsRadio::CharacterDetail]
                .into_iter()
                .enumerate()
            {
                let y = radio_y + texts.detail_radio_step[1] * row as i32;
                let current = state.detail(radio);
                for (level, ox) in [
                    (DetailLevel::Low, cell_offsets[0]),
                    (DetailLevel::Med, cell_offsets[1]),
                    (DetailLevel::High, cell_offsets[2]),
                ] {
                    items.push(Item {
                        rect: at(radio_x + ox, y, RADIO_CELL_SIZE[0], RADIO_CELL_SIZE[1]),
                        kind: Kind::Toggle {
                            id: id::RADIO,
                            checked: current == level,
                        },
                        command: Some(Command::SetDetail { radio, level }),
                    });
                }
            }
        }
        Some(OptionsTab::Sound) => {
            // 3 volume labels (F/X, Music, Vox) + 3 horizontal 0..=10 sliders
            // (0x514fa3..0x515416). On narrow windows (< 800 px wide), compact
            // the label margin and slider width so all 3 sliders fit inside `strip`.
            let max_label_w = texts
                .sound_labels
                .iter()
                .map(|s| measure(s))
                .max()
                .unwrap_or(0);
            let native_slider_x = texts.sound_origin[0] + max_label_w + 15;
            let right_limit = strip.width - 4;
            let (sound_label_x, slider_x, slider_w) =
                if strip.width >= 580 && native_slider_x + texts.slider_width <= right_limit {
                    (texts.sound_origin[0], native_slider_x, texts.slider_width)
                } else {
                    let lx = subpanel_left.min(texts.sound_origin[0]);
                    let sx = (lx + max_label_w + 6).min((right_limit - SLIDER_CELL_WIDTH).max(lx));
                    let sw = (right_limit - sx).clamp(SLIDER_CELL_WIDTH, texts.slider_width);
                    (lx, sx, sw)
                };
            let slider_y_offset = (label_h - SLIDER_HEIGHT) / 2;
            for (row, ((label, channel), help)) in texts
                .sound_labels
                .iter()
                .zip([VolumeChannel::Fx, VolumeChannel::Music, VolumeChannel::Vox])
                .zip([OptionsHelp::Fx, OptionsHelp::Music, OptionsHelp::Vox])
                .enumerate()
            {
                let y = texts.sound_origin[1] + texts.sound_step[1] * row as i32;
                let w = measure(label);
                push_label(
                    items,
                    at(sound_label_x, y, w, label_h),
                    label,
                    LABEL_FONT,
                    Align::Left,
                    Some(help),
                );
                let step = state.sound.get(channel);
                items.push(Item {
                    rect: at(slider_x, y + slider_y_offset, slider_w, SLIDER_HEIGHT),
                    kind: Kind::Slider {
                        channel,
                        value: step,
                    },
                    command: Some(Command::SetVolume { channel, step }),
                });
            }
        }
        Some(OptionsTab::Play) => {
            // Left column: Auto-Centering, Free Will (hidden on Downtown/Vacation/
            // Magic Town at `0x5177aa..0x517822`), Edge Scrolling, Sim In Background
            // (0x51542e..0x515935).
            let cb_y_offset = (label_h - CHECKBOX_SIZE[1]) / 2;
            let native_left_cb_x = texts.play_origin[0] - PLAY_CHECKBOX_OFFSET_X;
            let max_left_w = texts
                .play_left_labels
                .iter()
                .map(|s| measure(s))
                .max()
                .unwrap_or(0);
            let max_right_w = texts
                .play_right_labels
                .iter()
                .map(|s| measure(s))
                .max()
                .unwrap_or(0);
            let play_right_limit = if visibility.show_reset_tutorial {
                strip.width - 28
            } else {
                strip.width - 4
            };
            let native_right_label_x = native_left_cb_x + max_left_w + 70;
            let native_fits =
                strip.width >= 580 && native_right_label_x + max_right_w <= play_right_limit;
            let (
                left_cb_x,
                left_label_x,
                left_label_max,
                right_cb_x,
                right_label_x,
                right_label_max,
            ) = if native_fits {
                (
                    native_left_cb_x,
                    texts.play_origin[0],
                    i32::MAX,
                    native_right_label_x - PLAY_CHECKBOX_OFFSET_X,
                    native_right_label_x,
                    i32::MAX,
                )
            } else {
                let col_w = ((play_right_limit - subpanel_left - 4) / 2).max(CHECKBOX_SIZE[0]);
                let lcb = subpanel_left;
                let llx = lcb + CHECKBOX_SIZE[0] + 3;
                let l_max = (subpanel_left + col_w - llx).max(0);
                let rcb = subpanel_left + col_w + 4;
                let rlx = rcb + CHECKBOX_SIZE[0] + 3;
                let r_max = (play_right_limit - rlx).max(0);
                (lcb, llx, l_max, rcb, rlx, r_max)
            };
            let play_step_y = if native_fits {
                texts.play_step[1]
            } else {
                texts.play_step[1].max(CHECKBOX_SIZE[1])
            };
            for (row, ((label, toggle), help)) in texts
                .play_left_labels
                .iter()
                .zip([
                    OptionsToggle::AutoCentering,
                    OptionsToggle::FreeWill,
                    OptionsToggle::EdgeScrolling,
                    OptionsToggle::SimInBackground,
                ])
                .zip([
                    OptionsHelp::AutoCentering,
                    OptionsHelp::FreeWill,
                    OptionsHelp::EdgeScrolling,
                    OptionsHelp::SimInBackground,
                ])
                .enumerate()
            {
                if toggle == OptionsToggle::FreeWill && !visibility.show_free_will {
                    continue;
                }
                let y = texts.play_origin[1] + play_step_y * row as i32;
                items.push(Item {
                    rect: at(
                        left_cb_x,
                        y + cb_y_offset,
                        CHECKBOX_SIZE[0],
                        CHECKBOX_SIZE[1],
                    ),
                    kind: Kind::Toggle {
                        id: id::CHECKBOX,
                        checked: state.is_checked(toggle),
                    },
                    command: Some(Command::ToggleOption(toggle)),
                });
                let fitted = if native_fits {
                    label.clone()
                } else {
                    fit_label(label, left_label_max)
                };
                if !fitted.is_empty() {
                    push_label(
                        items,
                        at(left_label_x, y, measure(&fitted), label_h),
                        &fitted,
                        LABEL_FONT,
                        Align::Left,
                        Some(help),
                    );
                }
            }

            // Right column: Quick Tips, Auto Snapshot, Live PIP, Export HTML.
            // Native `0x51584c..0x515852` mutates the running Y by `cb_y_offset`,
            // then `0x515b44..0x515b4a` adds +4 in English (`[ebp - 0x25] == 0`),
            // placing right-column labels at `play_origin[1] + cb_y_offset + 4`
            // (2 px below the left column with the installed 17 px 9 pt font)
            // and checkboxes at `right_label_y + cb_y_offset` (`0x515e14..0x515e17`).
            let right_label_y0 = texts.play_origin[1] + cb_y_offset + 4;
            for (row, ((label, toggle), help)) in texts
                .play_right_labels
                .iter()
                .zip([
                    OptionsToggle::QuickTips,
                    OptionsToggle::AutoSnapshot,
                    OptionsToggle::LivePip,
                    OptionsToggle::ExportHtml,
                ])
                .zip([
                    OptionsHelp::QuickTips,
                    OptionsHelp::AutoSnapshot,
                    OptionsHelp::LivePip,
                    OptionsHelp::ExportHtml,
                ])
                .enumerate()
            {
                let y = right_label_y0 + play_step_y * row as i32;
                items.push(Item {
                    rect: at(
                        right_cb_x,
                        y + cb_y_offset,
                        CHECKBOX_SIZE[0],
                        CHECKBOX_SIZE[1],
                    ),
                    kind: Kind::Toggle {
                        id: id::CHECKBOX,
                        checked: state.is_checked(toggle),
                    },
                    command: Some(Command::ToggleOption(toggle)),
                });
                let fitted = if native_fits {
                    label.clone()
                } else {
                    fit_label(label, right_label_max)
                };
                if !fitted.is_empty() {
                    push_label(
                        items,
                        at(right_label_x, y, measure(&fitted), label_h),
                        &fitted,
                        LABEL_FONT,
                        Align::Left,
                        Some(help),
                    );
                }
            }

            // Reset Tutorial button at top-right of strip (`strip.width - 22 - 3`, y = 7,
            // `0x515a33..0x515a52`), shown only on residential lots (`0x5175d5..0x5175f4`).
            if visibility.show_reset_tutorial {
                let reset_x = (strip.width - 22 - 3).max(0);
                let reset_rect = at(reset_x, 7, 22, 30);
                check_tip(reset_rect, 6);
                items.push(Item {
                    rect: reset_rect,
                    kind: Kind::Button {
                        id: id::TUTORIAL_RESET,
                        cells: 4,
                        selected: false,
                    },
                    command: Some(Command::OptionsAction(OptionsAction::TutorialReset)),
                });
            }
        }
    }

    if let Some(help) = state.help {
        let balloon = layout_balloon(strip, help, texts, art);
        items.push(Item {
            rect: balloon.rect,
            kind: Kind::OptionsBalloon(balloon),
            command: None,
        });
    }
    if let Some((anchor, tip)) = hovered_tip {
        items.push(Item {
            rect: anchor,
            kind: Kind::OptionsTooltip(tip.to_owned()),
            command: None,
        });
    }
}
