//! The formatter's passes over objects, locals, families, tables, neighbors and the time.

use super::*;

impl Machine<'_, '_> {
    /// The catalog name of the lot object `id` names, as the formatter
    /// finds it (0x44c3a8 to 0x44c3cb, 0x44c43f to 0x44c468): an ID above
    /// 0 of an object there; None otherwise, and the token stays. A name
    /// that is not known fails loudly.
    fn object_name(
        &self,
        id: i16,
        what: &str,
        token: &str,
        at: &str,
    ) -> Result<Option<String>, Trap> {
        let Some(object) = u16::try_from(id)
            .ok()
            .filter(|&id| id > 0)
            .and_then(|id| self.world.objects.get(&id))
        else {
            return Ok(None);
        };
        match self.catalog_name(object.guid)? {
            Some(name) => Ok(Some(name)),
            None => Err(Trap::unsupported(format!(
                "{what} `{token}` is replaced by the name of type 0x{:08X}, which is not known \
                 (0x44bf1a, {at}, 0x4573d9): not ported",
                object.guid
            ))),
        }
    }

    /// `text` after the formatter's `$Local` pass (0x44c1f2 to 0x44c27d).
    /// Each token (0x6e5030), searched for from one past the last
    /// (0x44c25f), is read with its `:` and number, and an optional second
    /// `:` and number ([`local_token`], 0x44caf6). When the number is one
    /// of the running tree's locals (from 0, below the count the tree has,
    /// frame +6, compared signed), the token and what was read with it are
    /// replaced (0x4557c0) by the local's value in decimal (0x46f941,
    /// `%d` of the word sign-extended). Otherwise the token stays.
    pub(super) fn locals_written(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        local_pass(text, "$Local", what, "0x44c1f2", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let value = self.formatter_local(n, what, "$Local", "0x44c240")?;
            Ok(Some(value.to_string()))
        })
    }

    /// `text` after the formatter's `$FamilyAssets` pass (0x44bf66 to
    /// 0x44c031). For each token (0x6e5080) whose number is one of the
    /// locals, the family the local names (0x425d69, by +0x10c) has its
    /// assets written in decimal (0x410271, 0x46f941, 0x4557c0): the funds
    /// and the lot's value for the family of the lot being played, its
    /// saved budget and architecture value for another (0x4272c5). Neither
    /// is ported (the port's families keep no budget, and the lot does not
    /// know its house number, neighborhood +0x164), so a token that names
    /// a family fails loudly. One that names none stays.
    pub(super) fn family_assets(&self, text: String, what: &str) -> Result<String, Trap> {
        const TOKEN: &str = "$FamilyAssets";
        let count = self.frame()?.locals.len();
        local_pass(text, TOKEN, what, "0x44bf66", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, TOKEN, "0x44bfb2")?;
            if self.world.families.iter().any(|f| f.id == i32::from(id)) {
                return Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` names family {id}, whose assets (0x44bf1a, 0x410271, \
                     0x4272c5) are not ported"
                )));
            }
            Ok(None)
        })
    }

    /// The formatter's `$Family` pass (0x44c034 to 0x44c0f7) on `text`.
    /// Each token (0x6e5070, found with no numbers, 0x4558a0) is replaced
    /// by the name (0x410241, 0x4557c0) of the family of the neighbor
    /// record the stack object names (0x4256f4; its word 61, +0xee,
    /// 0x425d69), which is also written to the formatter's out place +2
    /// (0x44c0e3). The port's families keep no name, so a text that holds
    /// the token fails loudly when there is such a family. Otherwise the
    /// token stays. It also finds what is left of `$FamilyAssets`.
    pub(super) fn family_name(&self, text: &str, what: &str) -> Result<(), Trap> {
        if !text.contains("$Family") {
            return Ok(());
        }
        let stack_object = self.frame()?.stack_object;
        let Some(record) = self.world.neighbors.get(stack_object) else {
            return Ok(());
        };
        // A word the file did not save is 0 ([`sims_sim::neighbors::Neighbor::data`]).
        let id = record.data.get(PERSON_FAMILY).copied().unwrap_or(0);
        if self.world.families.iter().any(|f| f.id == i32::from(id)) {
            return Err(Trap::unsupported(format!(
                "{what} `$Family` is replaced by the name of family {id} (0x44bf1a, 0x410241, \
                 0x44c0cf), which the port does not keep: not ported"
            )));
        }
        Ok(())
    }

    /// `text` after the formatter's passes of the stack object's
    /// attributes and the running tree's locals (0x44c280 to 0x44c590),
    /// in their order. Each reads its token with a number ([`local_token`])
    /// and searches again from one past the place it found:
    ///
    /// 1. `$Attrib:N` (0x6e4fb0; 0x44c280): for N of 0 and up, the stack
    ///    object's attribute N (`+0x2c`, below the count `+0x30`, compared
    ///    signed) in decimal (0x46f941, 0x4557c0). The object is the one
    ///    the stack object names (above 0 and in the lot's list,
    ///    0x44c2a8 to 0x44c2ca), and with none the count is read through a
    ///    null (0x44c2dd): that faults;
    /// 2. `$NameAttrib:N` (0x6e4fd0; 0x44c330): the same attribute, which
    ///    faults the same way (0x44c381), names an object (0x44c3a8 to
    ///    0x44c3c3) whose type's name replaces the token (0x4573d9,
    ///    0x455750);
    /// 3. `$NameLocal:N` (0x6e4fe0; 0x44c3ff): local N names the object
    ///    (0x44c42d to 0x44c460) whose name replaces it;
    /// 4. `$TokenNameLocal:N` (0x6e4f80; 0x44c490): for local N, the
    ///    running object, cast to a person (0x44c4f6), or thrown error
    ///    0x1c when it is not one (0x44c57b to 0x44c58b), has the inventory
    ///    of its neighbor ID (data word 31, +0x5ca) looked up, and added
    ///    empty when there is none (0x42a8a1): that is not ported and
    ///    fails loudly. The token at the local's place (0x41f6fb: a word
    ///    from 0 below the count) names a type by its GUID (the token's
    ///    second dword, 0x43ac10), whose name replaces the token.
    ///
    /// Otherwise each token stays.
    pub(super) fn object_passes(&self, text: String, what: &str) -> Result<String, Trap> {
        let frame = self.frame()?;
        let count = frame.locals.len();
        let stack = u16::try_from(frame.stack_object)
            .ok()
            .filter(|&id| id > 0)
            .and_then(|id| self.world.objects.get(&id));
        let attribute = |n: i32, token: &str, at: &str| -> Result<Option<i16>, Trap> {
            let Ok(n) = usize::try_from(n) else {
                return Ok(None);
            };
            let Some(object) = stack else {
                return Err(Trap::invalid(format!(
                    "{what} `{token}:{n}` reads the attribute count of the stack object, and \
                     there is none, so the original reads through a null (0x44bf1a, {at})"
                )));
            };
            Ok(object.attributes.get(n).copied())
        };
        let text = local_pass(text, "$Attrib", what, "0x44c280", |n, _| {
            Ok(attribute(n, "$Attrib", "0x44c2dd")?.map(|value| value.to_string()))
        })?;
        let text = local_pass(
            text,
            "$NameAttrib",
            what,
            "0x44c330",
            |n, _| match attribute(n, "$NameAttrib", "0x44c381")? {
                Some(id) => self.object_name(id, what, "$NameAttrib", "0x44c3cb"),
                None => Ok(None),
            },
        )?;
        let text = local_pass(text, "$NameLocal", what, "0x44c3ff", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, "$NameLocal", "0x44c438")?;
            self.object_name(id, what, "$NameLocal", "0x44c468")
        })?;
        local_pass(text, "$TokenNameLocal", what, "0x44c490", |n, _| {
            const TOKEN: &str = "$TokenNameLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let Some(person) = self.me()?.person.as_ref() else {
                return Err(Trap::native(0x1c, "object is not a person"));
            };
            let neighbor = person.data.get(PERSON_NEIGHBOR).copied().unwrap_or(0);
            let Some(inventory) = self
                .world
                .neighbors
                .inventories
                .iter()
                .find(|inventory| inventory.neighbor == neighbor)
            else {
                return Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` looks up the inventory of neighbor {neighbor}, and \
                     there is none, so the original adds one (0x44bf1a, 0x42a8a1): not ported"
                )));
            };
            let index = self.formatter_local(n, what, TOKEN, "0x44c529")?;
            let guid = usize::try_from(index)
                .ok()
                .and_then(|index| inventory.items.get(index))
                .map_or(0, |item| item.guid);
            if crate::interpreter::object_definition(self.catalog, self.world, guid).is_none() {
                return Ok(None);
            }
            match self.catalog_name(guid)? {
                Some(name) => Ok(Some(name)),
                None => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` is replaced by the name of type 0x{guid:08X}, which \
                     is not known (0x44bf1a, 0x44c552, 0x4573d9): not ported"
                ))),
            }
        })
    }

    /// `text` after the formatter's passes of the catalog, fame and grade
    /// tables (0x44c6ea to 0x44c8c4), in their order. Each reads its token
    /// with a number N that must be one of the running tree's locals, and
    /// searches again from one past the place it found:
    ///
    /// 1. `$CatalogLocal:N` (0x6e4fa0; 0x44c6ea): local N names an object
    ///    (0x44c72a to 0x44c75c) whose type's catalog description replaces
    ///    the token (0x4573de, 0x455750;
    ///    [`Machine::catalog_description`]);
    /// 2. `$FameTitleLocal:N` (0x6e4f90; 0x44c797): the fame object
    ///    (\[0x6de854\], which startup always makes, 0x40535e) gives the
    ///    title of local N's value (0x405241): from 0 to 10, entry N + 1
    ///    of the fame table ([`crate::Careers::fame`]); otherwise empty;
    /// 3. `$Grade:N` (0x6e5000; 0x44c861): N itself, not the local's
    ///    value, picks the grade name (0x4034ce): entry N of the grade
    ///    table ([`crate::Careers::grades`]) when it has one, else empty.
    ///
    /// Otherwise each token stays. A table that is not known fails loudly
    /// when a token needs it.
    pub(super) fn table_passes(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        let text = local_pass(text, "$CatalogLocal", what, "0x44c6ea", |n, _| {
            const TOKEN: &str = "$CatalogLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, TOKEN, "0x44c734")?;
            let Some(object) = u16::try_from(id)
                .ok()
                .filter(|&id| id > 0)
                .and_then(|id| self.world.objects.get(&id))
            else {
                return Ok(None);
            };
            match self.catalog_description(object.guid)? {
                Ok(description) => Ok(Some(description)),
                Err(why) => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}`: {why} (0x44bf1a, 0x4573de): not ported"
                ))),
            }
        })?;
        let text = local_pass(text, "$FameTitleLocal", what, "0x44c797", |n, _| {
            const TOKEN: &str = "$FameTitleLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let value = self.formatter_local(n, what, TOKEN, "0x44c7e6")?;
            let Ok(place) = usize::try_from(value) else {
                return Ok(Some(String::new()));
            };
            if place > 10 {
                return Ok(Some(String::new()));
            }
            let fame = self.program.careers.as_ref().map(|careers| &careers.fame);
            match fame {
                Some(LoadedStrings::Loaded(titles)) if titles.len() > 11 => {
                    Ok(Some(titles[place + 1].clone()))
                }
                _ => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` writes fame title {value}, and the fame table \
                     (0x404e74, STR# 1 of the fame file, entries 1 to 11) is not known to hold \
                     it (0x44bf1a, 0x405241): not ported"
                ))),
            }
        })?;
        local_pass(text, "$Grade", what, "0x44c861", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            match self.program.careers.as_ref().map(|careers| &careers.grades) {
                Some(LoadedStrings::Loaded(grades)) => {
                    Ok(Some(grades.get(n).cloned().unwrap_or_default()))
                }
                Some(LoadedStrings::Missing) => Ok(Some(String::new())),
                _ => Err(Trap::unsupported(format!(
                    "{what} `$Grade:{n}` writes a grade name, and the grade table (0x403f43, \
                     STR# 4097 of the Work set) is not known (0x44bf1a, 0x4034ce): not ported"
                ))),
            }
        })
    }

    /// The formatter's `$NeighborLocal` pass (0x44c590 to 0x44c65a) on
    /// `text`. Each token (0x6e4fc0), searched for from one past the last
    /// (0x44c643), is read with its `:` and number, and an optional second
    /// `:` and number ([`local_token`]). When the number is one of the
    /// running tree's locals (from 0, below the count the tree has, frame
    /// +6, compared signed), the local names a neighbor record (0x44c5f4,
    /// 0x4256f4) and the record's type is in the interface's table of
    /// person types (0x4572af, 0x4e9753), the token is replaced by the
    /// type's name from the interface's table (0x4e9c46, 0x4e893e, 0x455750),
    /// which is not ported, and fails loudly; a record whose type is not
    /// in the table ends the pass (0x44c616 to 0x44c653). Otherwise the
    /// token stays, and the `$Neighbor` pass finds it.
    pub(crate) fn neighbor_locals(&self, text: &str, what: &str) -> Result<(), Trap> {
        const TOKEN: &str = "$NeighborLocal";
        let locals = &self.frame()?.locals;
        let mut from = 0;
        while let Some(at) = text
            .get(from..)
            .and_then(|t| t.find(TOKEN))
            .map(|i| i + from)
        {
            let (number, _, _) = local_token(text.as_bytes(), at + TOKEN.len(), what, TOKEN)?;
            if let Ok(n) = usize::try_from(number)
                && n < locals.len()
            {
                self.check_local(n).map_err(|trap| {
                    Trap::unsupported(format!(
                        "{what} `$NeighborLocal:{n}` (0x44bf1a, 0x44c5f4): {trap}"
                    ))
                })?;
                if let Some(record) = self.world.neighbors.get(locals[n]) {
                    if !self.listed_person_type(record.guid)? {
                        break;
                    }
                    return Err(Trap::unsupported(format!(
                        "{what} `$NeighborLocal:{n}` is replaced by the name of type \
                         0x{:08X} from the interface's table (0x44bf1a, 0x4e9c46, 0x4e893e): \
                         not ported",
                        record.guid
                    )));
                }
            }
            from = at + 1;
        }
        Ok(())
    }

    /// `text` after the formatter's `$TimeLocal` pass (`0x44c8c4` to
    /// `0x44c965`). Each in-range local is read (`0x44c90b`); when its hour
    /// is in `[0, 24)` (`0x44c918`), the matched token (including any
    /// optional second `:digits`, `0x44caf6`) is replaced (`0x44c93e`) by
    /// the US English time string (`0x4a6ab1`, `0x5fe51e`) before the
    /// career pass runs, so `$Job*` sees the substituted text. Out-of-range
    /// indices and hours stay literal.
    pub(super) fn time_locals(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        local_pass(text, "$TimeLocal", what, "0x44c8c4", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let hour = self.formatter_local(n, what, "$TimeLocal", "0x44c90b")?;
            Ok((0..24).contains(&hour).then(|| format_hour(hour)))
        })
    }
}
