//! A dialog's strings: the string tables, formatting the text, catalog names, descriptions and entries.

use super::*;

impl Machine<'_, '_> {
    /// The strings a dialog's record loads, from STR# 301 of the running
    /// code's file (0x4360b8 then 0x416920, 0x47028b, then 0x4369de), in
    /// the order they are formatted (0x44bf1a, 0x436219 to 0x436265): the
    /// buttons' labels its kind (operand 5) loads (0x436175: kinds 0, 3
    /// and 4 operand 3, kind 1 operands 4 and 3, kind 2 operands 0, 4 and
    /// 3), formatted in the order operand 3, 4, 0; then the title
    /// (operand 6) and the message (operand 2). A string is named by its
    /// number from 1. In mode 4, operand 1's string comes last.
    ///
    /// A string that is number 0, that the file lacks or that is empty is
    /// left out: 0x4369de puts in its place the default the caller gives
    /// (0x436a21 to 0x436a35), a button's label from STR# 142 of
    /// `GameData/UIText.iff` (0x435fee, 0x43600a), or else "Missing
    /// string!!!" (0x6c29bc). The formatter reads them too, so they are
    /// left out only when the labels are known to hold no `$`
    /// ([`crate::Program::labels_hold_no_token`]); otherwise a dialog with
    /// one fails loudly.
    ///
    /// The table is read in the application's language: the table's
    /// language byte is the interface's +0x64 less one (0x4702b1 to
    /// 0x4702bb), and 0x4704fa reads that language's strings, with no
    /// other to fall back on. The port reads US English (language 1,
    /// [`crate::program::LibraryData::strings`]), the recorded install's (its
    /// registry has `SIMS_LANGUAGE` USEnglish, which 0x4f2ddc to 0x4f2df8
    /// read after `SIMS_OTHERLANGUAGE`). Verified in 1.91: `USEnglish`
    /// sets the interface's +0x64 to 1 (0x4f2e0a..0x4f2e2a), so the table's
    /// language byte (+0x5d) is 0, and the loader maps an entry's language
    /// code c to c - 1, code 0 to the table's own (0x46fff1..0x46fffc), so
    /// it reads the entries of codes 0 and 1, which the string parser
    /// files as language 1 alike ([`sims_formats::strings`]). An install in another
    /// language is not supported: its strings may hold other tokens.
    ///
    /// The table is the one the original's loader finds
    /// ([`crate::program::LibraryData::loaded_strings`]): the resource of the
    /// ID, its entries in the loader's order. The loader's other ways are
    /// not ported, and fail loudly when the dialog names a string: a
    /// table it reads otherwise, such as one whose entries have a language
    /// and none is US English, which it reads again for English (0x47006b
    /// to 0x4700d0; [`crate::program::LibraryData::unported_strings`]), and a
    /// file with no STR# 301 but a legacy CST 301, which it reads instead
    /// (0x4702c7; [`crate::program::LibraryData::legacy_strings`]).
    /// Loads string table `table` of the running code's file as `0x47028b`
    /// with argument 3 zero loads it (`loaded_strings`, falling back to
    /// `strings`), failing loudly when the table uses an unported loader
    /// path (`unported_strings`) or falls back to a legacy CST resource
    /// (`legacy_strings`).
    pub(crate) fn string_table(&self, table: u16, what: &str) -> Result<Option<&[String]>, Trap> {
        let owner = self.owner(self.frame()?)?;
        let Some(library) = self.program.libraries.get(&owner) else {
            return Ok(None);
        };
        let strings = match library.loaded_strings.get(&table) {
            Some(loaded) => loaded.as_deref(),
            None => library.strings.get(&table).map(Vec::as_slice),
        };
        if let Some(why) = library.unported_strings.get(&table) {
            return Err(Trap::unsupported(format!(
                "{what} STR# {table} {why}: not ported"
            )));
        }
        if strings.is_none() && library.legacy_strings.contains(&table) {
            return Err(Trap::unsupported(format!(
                "{what} file has no STR# {table} but a legacy CST {table}, which the \
                 original's loader reads instead (0x4702c7, 0x47018e to 0x4701e6): not ported"
            )));
        }
        Ok(strings)
    }

    pub(crate) fn dialog_strings(&self, operands: &[u8; 8]) -> Result<Vec<String>, Trap> {
        const TABLE: u16 = 301;
        // Mode 4 formats operand 1's string too, after the others
        // (0x436297 to 0x4362c0, through 0x4369de as they are).
        let mode_4: &[usize] = if (operands[7] >> 1) & 7 == 4 {
            &[1]
        } else {
            &[]
        };
        let buttons: &[usize] = match operands[5] & 0x7f {
            0 | 3 | 4 => &[3],
            1 => &[3, 4],
            2 => &[3, 4, 0],
            _ => &[],
        };
        let named = buttons
            .iter()
            .chain(&[6, 2])
            .chain(mode_4)
            .any(|&operand| operands[operand] != 0);
        let strings = if named {
            self.string_table(TABLE, "a dialog's")?
        } else {
            None
        };
        let mut texts = Vec::new();
        for &operand in buttons.iter().chain(&[6, 2]).chain(mode_4) {
            let text = usize::from(operands[operand])
                .checked_sub(1)
                .and_then(|index| strings?.get(index))
                .filter(|text| !text.is_empty());
            match text {
                Some(text) => texts.push(text.clone()),
                None if !self.program.labels_hold_no_token => {
                    return Err(Trap::unsupported(
                        "a dialog's string is its default (0x4369de, 0x436a21 to 0x436a35), \
                         a button's label from STR# 142 of `GameData/UIText.iff` (0x435fee, \
                         0x43600a), and the labels are not known to hold no token: not ported"
                            .into(),
                    ));
                }
                None => {}
            }
        }
        Ok(texts)
    }

    /// Formats `text` through the original's string formatter (0x44bf1a),
    /// returning the formatted text and the portrait type (`[ebp+0x14]`)
    /// that `$Object` or `$Neighbor` wrote. The passes run in this order,
    /// each over the text the one before left:
    ///
    /// 1. `$FamilyAssets:N` (0x6e5080; 0x44bf66 to 0x44c031): local N
    ///    names a family (0x425d69), whose assets (0x410271) replace the
    ///    token; otherwise it stays ([`Machine::family_assets`]);
    /// 2. `$Family` (0x6e5070; 0x44c034 to 0x44c0f7): the family of the
    ///    neighbor record the stack object names (record word 61,
    ///    0x4256f4, 0x425d69) replaces it with its name (0x410241);
    ///    otherwise it stays ([`Machine::family_name`]);
    /// 3. `$Me` (0x6e5060; 0x44c0fc): the running object's name (the
    ///    formatter's `this` is the record's object, 0x436200);
    /// 4. `$Object` (0x6e5050, from 0x6c407c; 0x44c155 to 0x44c1af): the
    ///    name and type of the object the stack object names (frame +4),
    ///    when there is one; otherwise the token stays (0x44c183 to
    ///    0x44c1a6);
    /// 5. `$Local` ([`Machine::locals_written`]);
    /// 6. `$Attrib`, `$NameAttrib`, `$NameLocal` and `$TokenNameLocal`
    ///    ([`Machine::object_passes`], 0x44c280 to 0x44c590);
    /// 7. `$NeighborLocal` ([`Machine::neighbor_locals`]);
    /// 8. `$Neighbor` (0x6e5090, from 0x6c4054; 0x44c65f to 0x44c6e8): the
    ///    name and type of the neighbor record the stack object names
    ///    (0x425afe), when there is one; otherwise the token stays. It
    ///    comes after `$Object`'s, so it wins in a string that holds both;
    /// 9. `$CatalogLocal`, `$FameTitleLocal` and `$Grade`
    ///    ([`Machine::table_passes`], 0x44c6ea to 0x44c8c4);
    /// 10. `$TimeLocal` ([`Machine::time_locals`]);
    /// 11. the career's: `$JobOffer`, `$JobDesc` and `$Job` ([`CAREER`];
    ///     [`Machine::career_passes`], 0x44c966).
    ///
    /// Every pass but `$Family`'s, `$Me`'s, `$Object`'s and `$Neighbor`'s
    /// reads its token with numbers ([`local_token`]), and each searches
    /// again from one past the place it last found (`inc` before each
    /// 0x44caf6 or 0x4558a0). The passes write text and read the running
    /// object, the locals, the lot's objects, inventories, families and
    /// the career and fame tables, and are taken to change nothing else;
    /// the one that would, `$TokenNameLocal`'s adding an inventory, fails
    /// loudly. Kept as a scope boundary, not verified transitively: of the
    /// 1.91 formatter's callees (0x44bf1a..0x44caf3) the searches and
    /// string edits (0x44caf6, 0x4558a0, 0x455750, 0x4557c0) and the reads
    /// this ports are known; the rest (among them 0x4a6ab1, 0x4e9c46,
    /// 0x43ac10, 0x42a8a1, 0x410241, 0x410271 and 0x41f6fb) have not been
    /// audited for writes.
    ///
    /// The names are the type's catalog name (0x4573d9, 0x4061e3,
    /// [`Machine::catalog_name`]), replaced as [`name_pass`] does it.
    ///
    /// When `exact_text` is true (as for an Add/Change Action String entry
    /// added to a pie menu, whose formatted label is kept), a career token
    /// whose text is not known fails loudly instead of being left for the
    /// interface to present.
    pub(crate) fn format_text(
        &self,
        mut text: String,
        what: &str,
        exact_text: bool,
    ) -> Result<Formatted, Trap> {
        let stack_object = self.frame()?.stack_object;
        let object = u16::try_from(stack_object)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .map(|object| object.guid);
        let neighbor = self.world.neighbors.get(stack_object).map(|r| r.guid);
        text = self.family_assets(text, what)?;
        self.family_name(&text, what)?;
        if text.contains("$Me") {
            let name = self.catalog_name(self.me()?.guid)?;
            text = name_pass(text, "$Me", name.as_deref(), what, "0x44c13e")?;
        }
        let mut portrait = None;
        if let Some(guid) = object.filter(|_| text.contains("$Object")) {
            portrait = Some(guid);
            let name = self.catalog_name(guid)?;
            text = name_pass(text, "$Object", name.as_deref(), what, "0x44c1ca")?;
        }
        text = self.locals_written(text, what)?;
        text = self.object_passes(text, what)?;
        self.neighbor_locals(&text, what)?;
        if let Some(guid) = neighbor.filter(|_| text.contains("$Neighbor")) {
            portrait = Some(guid);
            let name = self.catalog_name(guid)?;
            text = name_pass(text, "$Neighbor", name.as_deref(), what, "0x44c6ba")?;
        }
        text = self.table_passes(text, what)?;
        text = self.time_locals(text, what)?;
        text = self.career_passes(text, what, exact_text)?;
        Ok(Formatted { text, portrait })
    }

    /// The type a dialog of icon mode 0 shows (None for the other modes):
    /// the type the formatter ([`Machine::format_text`]) finds in the
    /// record's strings ([`Machine::dialog_strings`]), each formatted in
    /// turn with the same place for it (`[ebp-0x24]`, cleared at
    /// 0x43620d), so the last one found is kept; or, with none found, the
    /// type the stack object's definition stands for
    /// ([`Machine::master_type`], 0x436308 to 0x43634d). The strings are
    /// formatted in every mode, before the mode is read, so a pass that
    /// fails, fails in every mode.
    pub(crate) fn dialog_text_type(
        &self,
        operands: &[u8; 8],
        mode: u8,
    ) -> Result<Option<u32>, Trap> {
        let stack_object = self.frame()?.stack_object;
        let object = u16::try_from(stack_object)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .map(|object| object.guid);
        // Mode 4's last string is formatted with no place for a type
        // (0x4362ba pushes 0), but only mode 0 reads the place.
        let mut found = None;
        for text in self.dialog_strings(operands)? {
            let formatted = self.format_text(text, "a dialog's", false)?;
            if formatted.portrait.is_some() {
                found = formatted.portrait;
            }
        }
        if mode != 0 {
            return Ok(None);
        }
        if found.is_some() {
            return Ok(found);
        }
        // Mode 0 shows, when nothing was found, the type the stack object's
        // definition stands for (0x436308 to 0x43634d).
        match object {
            Some(guid) => self.master_type(guid),
            None => Ok(None),
        }
    }

    /// The type of the definition type `guid`'s definition stands for
    /// ([`crate::Program::master_definition`], 0x45728d through 0x43ae0a):
    /// its own for a definition alone, its group's master's for a tile.
    /// None for a tile whose group has no master: mode 0 then has no type
    /// and shows no portrait (0x436345 to 0x43634d leave the place null).
    fn master_type(&self, guid: u32) -> Result<Option<u32>, Trap> {
        // A runtime-made character is a standalone person definition whose own
        // OBJD carries `guid` (not its template's GUID).
        if self.world.characters.made.contains_key(&guid) {
            return Ok(Some(guid));
        }
        let definition = self.definition(guid)?;
        let master = self
            .program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?;
        Ok(master.map(|words| {
            u32::from(words[crate::factory::word::GUID] as u16)
                | u32::from(words[crate::factory::word::GUID + 1] as u16) << 16
        }))
    }

    /// The catalog name the formatter writes for type `guid` (0x4573d9,
    /// 0x457d3b, 0x4061e3), or `None` when it is not known.
    ///
    /// `0x4061e3` checks for a legacy `CATS` resource of definition word 41's
    /// ID first, then loads the `CTSS` table in the app's language (US English,
    /// language 1, via `0x470ca7(0, 0)` and `0x471343`, matching
    /// [`crate::program::loaded_order`]) and reads slot 1 (`0x471411(1, -1)`)
    /// as the name (slot 2 is the description). When slot 1 is empty or absent,
    /// `0x4061e3` tries every language for a person (`0x470ca7(1, 0)`,
    /// `0x47145f(1, 0)`) and `0x457d3b` falls back to the definition's own
    /// name (`0x457db4`): none of those fallbacks nor `CATS` are ported, so
    /// they return `None` and fail loudly when a token needs the name.
    pub(super) fn catalog_name(&self, guid: u32) -> Result<Option<String>, Trap> {
        // `0x44b0a8..0x44b0fc`: characters created by Make New Character take
        // their name from global `[0x6e4ac0]` (the last kind 3 text dialog).
        if let Some(names) = self.character_names
            && let Some(name) = names.borrow().get(&guid)
            && !name.is_empty()
        {
            return Ok(Some(name.clone()));
        }
        Ok(self
            .catalog_entries(guid)?
            .and_then(|loaded| loaded.into_iter().next())
            .filter(|name| !name.is_empty()))
    }

    /// The catalog description `$CatalogLocal` writes for type `guid`
    /// (0x4573de: 0x457d3b's string at +0xc, slot 2 of the table
    /// 0x4061e3 loads, `0x471411(2, -1)`), or why it is not known: a
    /// character Make New Character made, whose strings are not ported; a
    /// table whose name ([`Machine::catalog_name`]) is not known, as the
    /// fallbacks that would load it again are not ported; or a table with
    /// no second entry. An empty description is written as it is.
    pub(super) fn catalog_description(&self, guid: u32) -> Result<Result<String, String>, Trap> {
        if self.world.characters.made.contains_key(&guid)
            || self
                .character_names
                .is_some_and(|names| names.borrow().contains_key(&guid))
        {
            return Ok(Err(format!(
                "type 0x{guid:08X} is a character Make New Character made, whose catalog \
                 strings are not ported"
            )));
        }
        let Some(loaded) = self.catalog_entries(guid)? else {
            return Ok(Err(format!(
                "type 0x{guid:08X} has no catalog strings read as ported (a legacy CATS \
                 table, or none, 0x4061e3)"
            )));
        };
        if loaded.first().is_none_or(String::is_empty) {
            return Ok(Err(format!(
                "type 0x{guid:08X} has no catalog name, so the strings are loaded again in a \
                 way not ported (0x4061e3, 0x470ca7)"
            )));
        }
        Ok(loaded.into_iter().nth(1).ok_or_else(|| {
            format!("type 0x{guid:08X}'s catalog strings have no description (0x471411)")
        }))
    }

    /// The US English entries of type `guid`'s catalog string table, in
    /// the loader's order (see [`Machine::catalog_name`]), or None for a
    /// legacy `CATS` table or none.
    fn catalog_entries(&self, guid: u32) -> Result<Option<Vec<String>>, Trap> {
        let table = self.definition_words(guid)?[CATALOG_STRINGS] as u16;
        let definition = self.definition(guid)?;
        let Some(library) = self.program.libraries.get(&definition.resource) else {
            return Ok(None);
        };
        if library.legacy_catalog_strings.contains(&table) {
            return Ok(None);
        }
        if let Some(why) = library.unported_catalog_strings.get(&table) {
            return Err(Trap::unsupported(format!(
                "catalog string table {table} {why} (0x4061e3, 0x470ca7): not ported"
            )));
        }
        let Some(entries) = library.catalog_strings.get(&table) else {
            return Ok(None);
        };
        let mut loaded: Vec<String> = Vec::new();
        let mut run = None;
        let mut place = 0;
        for (language, text) in entries {
            let lang = (*language).max(1);
            if run != Some(lang) {
                run = Some(lang);
                place = 0;
            }
            if lang == 1 {
                loaded.insert(place.min(loaded.len()), text.clone());
                place += 1;
            }
        }
        Ok(Some(loaded))
    }

    /// Local `n` of the running tree, read by the formatter at `at` for
    /// `token`: fails loudly when it was never written
    /// ([`Machine::check_local`]).
    pub(super) fn formatter_local(
        &self,
        n: usize,
        what: &str,
        token: &str,
        at: &str,
    ) -> Result<i16, Trap> {
        self.check_local(n).map_err(|trap| {
            Trap::unsupported(format!("{what} `{token}:{n}` (0x44bf1a, {at}): {trap}"))
        })?;
        Ok(self.frame()?.locals[n])
    }
}
