//! Building a message: host notices and prompts, and reading a dialog's strings, icon and buttons from its caller.

use super::*;

/// Loads `STR# 301` in 1.91 US English loader order (`0x47028b`, `0x46ffcc`),
/// falling back to legacy `\0CST 301` (`^...^`-delimited strings at
/// `0x4702c7`, `0x470178..0x470209`) when `STR# 301` is absent.
fn load_dialog_strings(iff: &Iff) -> Result<Option<Vec<String>>> {
    if let Some(chunk) = iff.get(b"STR#", STRINGS) {
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .map_err(Error::Format)?;
        return Ok(Some(loaded_us_english(&table.entries)));
    }
    if let Some(chunk) = iff.get(b"\0CST", STRINGS) {
        let data = iff.data(chunk);
        let mut entries = Vec::new();
        let mut start: Option<usize> = None;
        for (i, &b) in data.iter().enumerate() {
            if b == b'^' {
                if let Some(s) = start.take() {
                    let raw = &data[s..i];
                    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                    entries.push(sims_formats::strings::decode(&raw[..end], US_ENGLISH));
                } else {
                    start = Some(i + 1);
                }
            }
        }
        return Ok(Some(entries));
    }
    Ok(None)
}

impl Message {
    /// Builds a modal notice dialog with one button (for UI/host dialogs
    /// outside the simulation, with `caller == 0`).
    pub fn notice(
        title: impl Into<String>,
        text: impl Into<String>,
        ok: impl Into<String>,
    ) -> Self {
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons: vec![ok.into()],
            icon: None,
            entry: None,
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal confirmation dialog with two or three buttons (e.g.
    /// Yes/No or Yes/No/Cancel, as `cTSWinGenDlg` creates at `0x4f290d`,
    /// `0x4f1a11`, and `0x4f25b4`).
    pub fn confirm(
        title: impl Into<String>,
        text: impl Into<String>,
        buttons: Vec<String>,
    ) -> Self {
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons,
            icon: None,
            entry: None,
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal text-input dialog (`cTSWinTextEdit2` at `0x523820..0x5238f3`).
    pub fn prompt(
        title: impl Into<String>,
        text: impl Into<String>,
        initial: impl Into<String>,
        buttons: Vec<String>,
    ) -> Self {
        let mut initial = initial.into();
        if initial.chars().count() > ENTRY_MOST {
            initial = initial.chars().take(ENTRY_MOST).collect();
        }
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons,
            icon: None,
            entry: Some(initial),
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds the edit-mode Save Card dialog (`cWinEditLotInfo`,
    /// `0x50d68a..0x50de10`, `PopupInfoTiles.bmp` 3008 + `SAVE_CARD` 4994)
    /// with editable Lot Name (max 49 chars), multiline Lot Description (max
    /// 254 chars), and optional confirmation prompt (`STR# 153[5]` at
    /// `0x50dcc8..0x50dcec` on 3-button cards).
    pub fn save_card(
        lot_name: impl Into<String>,
        lot_description: impl Into<String>,
        prompt: Option<String>,
        buttons: Vec<String>,
        card_art: Option<Image>,
    ) -> Self {
        let mut name = lot_name.into();
        if name.chars().count() > SAVE_CARD_NAME_MOST {
            name = name.chars().take(SAVE_CARD_NAME_MOST).collect();
        }
        let mut desc = lot_description.into();
        if desc.chars().count() > SAVE_CARD_DESC_MOST {
            desc = desc.chars().take(SAVE_CARD_DESC_MOST).collect();
        }
        Self {
            caller: 0,
            title: String::new(),
            text: prompt.unwrap_or_default(),
            buttons,
            icon: card_art,
            entry: Some(name),
            secondary_entry: Some(desc),
            frame: FrameStyle::Popup,
            save_card: true,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal radio dialog (`cWinRadioDialogBox`, made by
    /// `cSimsApp` slot `0x3c` at `0x4f6a71`): `text` over one radio row per
    /// entry of `choices`, then `ok` and `cancel`. Answering with the first
    /// button gives the checked row; the second gives none (`0x5278b0`).
    /// It lays out as the generic confirmation does (the same text calls
    /// as `0x5e542f`), framed by slot 5 ([`BACKGROUND`], `0x52700e`).
    pub fn radio(
        title: impl Into<String>,
        text: impl Into<String>,
        choices: Vec<String>,
        ok: impl Into<String>,
        cancel: impl Into<String>,
    ) -> Self {
        Self {
            choices,
            ..Self::confirm(title, text, vec![ok.into(), cancel.into()])
                .with_frame(FrameStyle::Generic)
        }
    }

    /// Attaches an icon or 45×45 portrait to this dialog.
    pub fn with_icon(mut self, icon: Option<Image>) -> Self {
        self.icon = icon;
        self
    }

    /// Selects the 9-slice frame style (`PopupInfoTiles.bmp` 3008 or
    /// `GenDlg.bmp` 22) for this dialog.
    pub fn with_frame(mut self, frame: FrameStyle) -> Self {
        self.frame = frame;
        self
    }

    /// Reads what `dialog` shows, running `0x44bf1a` string formatting,
    /// caller display-name title fallback (`0x457d3b`), and icon modes
    /// `0, 1, 2, 3, 4` (`0x436279..0x4363b5`). Returns `None` when the caller,
    /// its code owner, or its file is gone, or the dialog is a special panel.
    pub fn read(
        world: &World,
        index: &Index,
        catalog: &Catalog,
        labels: &Labels,
        dialog: &Dialog,
    ) -> Result<Option<Self>> {
        Self::read_with_context(
            world,
            index,
            catalog,
            labels,
            dialog,
            &mut DialogContext::default(),
        )
    }

    /// Like [`Message::read`], using cached HUD faces, thumbnails, art,
    /// careers, and fame tables when available.
    pub fn read_with_context(
        world: &World,
        index: &Index,
        catalog: &Catalog,
        labels: &Labels,
        dialog: &Dialog,
        ctx: &mut DialogContext<'_>,
    ) -> Result<Option<Self>> {
        let Some(caller_obj) = world.objects.get(&dialog.caller) else {
            return Ok(None);
        };
        let Some(owner) = caller_obj
            .stack
            .last()
            .and_then(|f| u16::try_from(f.code_owner_type).ok())
            .and_then(|t| world.types.get(&t))
            .map(|&guid| world.characters.definition(guid))
            .and_then(|guid| catalog.object(guid))
            .and_then(|o| index.resources.get(o.resource))
        else {
            return Ok(None);
        };
        let iff = Iff::parse(owner.read().map_err(Error::Content)?).map_err(Error::Format)?;
        let Some(mut msg) = Self::from_file(&iff, labels, dialog.caller, &dialog.operands)? else {
            return Ok(None);
        };
        msg.presentation = Presentation::capture(dialog, world);

        // 0x457d3b: when operand 6 is 0 (or yields an empty title), fall back
        // to the caller object's localized catalog display name (`CTSS[0]`).
        if msg.title.is_empty()
            && let Some(caller_name) = catalog_display_name(
                caller_obj.guid,
                world,
                index,
                catalog,
                ctx.faces,
                ctx.character_names,
            )
        {
            msg.title = caller_name;
        }

        // 0x436219..0x436265: format buttons, title, and body through `0x44bf1a`,
        // tracking `[ebp+0x14]` portrait GUID written by `$Object` / `$Neighbor`.
        let mut portrait_guid = None;
        for btn in &mut msg.buttons {
            *btn = format_dialog_text(
                btn,
                dialog.caller,
                world,
                index,
                catalog,
                ctx.faces,
                ctx.character_names,
                ctx.careers,
                ctx.fame,
                ctx.families,
                &mut portrait_guid,
            );
        }
        msg.title = format_dialog_text(
            &msg.title,
            dialog.caller,
            world,
            index,
            catalog,
            ctx.faces,
            ctx.character_names,
            ctx.careers,
            ctx.fame,
            ctx.families,
            &mut portrait_guid,
        );
        msg.text = format_dialog_text(
            &msg.text,
            dialog.caller,
            world,
            index,
            catalog,
            ctx.faces,
            ctx.character_names,
            ctx.careers,
            ctx.fame,
            ctx.families,
            &mut portrait_guid,
        );

        // 0x436279..0x4363b5: exact native icon-mode dispatch alongside mode 3:
        // - mode 0: portrait GUID written by `$Object`/`$Neighbor`, else the
        //   stack object's master definition GUID (`0x436308..0x43634d`), else None.
        //   A person shows its 45×45 portrait (the atlas's first cell,
        //   `0x4363d1..0x4363e8`), anything else its 120×120 picture
        //   (`0x436408..0x436533`).
        // - mode 1: None (`0x436279`).
        // - mode 2: `world.neighbors.get(stack_object)` directly (`0x4362f4`),
        //   never checking `world.objects` first, else None; its type then
        //   takes mode 0's path from `0x436399`.
        // - mode 3: custom `BMP_` (`5000 + operands[1]`, `ICONS`,
        //   `0x4362ca..0x4362ef`; loaded in `from_file`).
        // - mode 4: formats `operands[1]` text (`0x436297..0x4362c0`, discarding
        //   portrait out-param) and reads it as a named icon
        //   (`0x436536..0x436933`, [`named_icon`]).
        let icon_mode = (dialog.operands[7] >> 1) & 7;
        let stack_object = caller_obj.stack.last().map_or(0, |f| f.stack_object);
        let stack_obj_guid = u16::try_from(stack_object)
            .ok()
            .and_then(|id| world.objects.get(&id))
            .map(|o| o.guid);
        let stack_neighbor_guid = world.neighbors.get(stack_object).map(|n| n.guid);
        if msg.icon.is_none() {
            match icon_mode {
                0 => {
                    let target = portrait_guid.or_else(|| {
                        stack_obj_guid.and_then(|g| master_guid_opt(g, world, index, catalog))
                    });
                    msg.icon = target.and_then(|g| {
                        resolve_guid_icon(
                            g,
                            world,
                            index,
                            catalog,
                            ctx.faces,
                            ctx.thumbnails.as_deref_mut(),
                            ctx.art,
                        )
                    });
                }
                2 => {
                    msg.icon = stack_neighbor_guid.and_then(|g| {
                        resolve_guid_icon(
                            g,
                            world,
                            index,
                            catalog,
                            ctx.faces,
                            ctx.thumbnails.as_deref_mut(),
                            ctx.art,
                        )
                    });
                }
                4 => {
                    if let Ok(Some(entries)) = load_dialog_strings(&iff)
                        && let Some(op1_str) = usize::from(dialog.operands[1])
                            .checked_sub(1)
                            .and_then(|i| entries.get(i))
                            .filter(|s| !s.is_empty())
                    {
                        let mut ignored = None;
                        let named = format_dialog_text(
                            op1_str,
                            dialog.caller,
                            world,
                            index,
                            catalog,
                            ctx.faces,
                            ctx.character_names,
                            ctx.careers,
                            ctx.fame,
                            ctx.families,
                            &mut ignored,
                        );
                        msg.icon = named_icon(&named).and_then(|named| {
                            resolve_named_icon(
                                named,
                                caller_obj.guid,
                                world,
                                index,
                                catalog,
                                &mut *ctx,
                            )
                        });
                    }
                }
                _ => {}
            }
        }

        Ok(Some(msg))
    }

    /// Reads what a Dialog instruction with `operands` shows, from the
    /// code owner's file `iff`.
    ///
    /// The operands, as the old prototype read them
    /// (legacy-final:crates/sims-vm/src/dialog.rs, `describe_using`): 0 the
    /// third button's string, 1 the icon, 2 the message, 3 the first
    /// button's, 4 the second's, 5 the kind, 6 the title, 7 flags (bits 1
    /// to 3 the icon mode). String numbers count from 1; 0 or an empty
    /// string takes the default.
    pub fn from_file(
        iff: &Iff,
        labels: &Labels,
        caller: u16,
        operands: &[u8; 8],
    ) -> Result<Option<Self>> {
        let entries = load_dialog_strings(iff)?;
        // The original fetches each string (0x4369de) through `strlen` (0x436a3d), so
        // it ends at a zero byte, and one that is then empty takes the
        // default (0x436a26..0x436a37).
        let entry = |n: u8| {
            usize::from(n)
                .checked_sub(1)
                .and_then(|i| entries.as_ref()?.get(i).map(String::as_str))
                .and_then(|s| s.split('\0').next())
                .filter(|s| !s.is_empty())
        };
        let text = |n: u8, default: &str| entry(n).unwrap_or(default).to_owned();
        // From the original's button setup (0x43601c), as the old
        // prototype read it (legacy-final:crates/sims-vm/src/dialog/presentation.rs).
        let kind = operands[5] & 0x7f;
        let buttons = match kind {
            // Kind 3 asks for text: the first button and an entry field
            // under the text (0x436a52).
            0 | 3 | 4 => vec![text(operands[3], labels.get(1))],
            1 => vec![
                text(operands[3], labels.get(3)),
                text(operands[4], labels.get(4)),
            ],
            2 => vec![
                text(operands[3], labels.get(3)),
                text(operands[4], labels.get(4)),
                text(operands[0], labels.get(2)),
            ],
            _ => return Ok(None),
        };
        let icon = if (operands[7] >> 1) & 7 == 3 {
            match iff.get(b"BMP_", ICONS + u16::from(operands[1])) {
                Some(chunk) => {
                    let mut image = bitmap::bmp(iff.data(chunk)).map_err(Error::Format)?;
                    image.key(KEY);
                    Some(image)
                }
                None => None,
            }
        } else {
            None
        };
        Ok(Some(Self {
            caller,
            // The original falls back to the caller's catalog name
            // (the old prototype's `display_name`); not done here.
            title: text(operands[6], ""),
            text: text(operands[2], MISSING),
            buttons,
            icon,
            entry: (kind == 3).then(|| ENTRY_START.to_owned()),
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::from_operands(operands),
        }))
    }
}
