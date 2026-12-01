//! Local biography editing. The committed text belongs to the character IFF.

use super::*;
use sims_formats::{
    behavior::ObjectDefinition,
    iff::Iff,
    iff_write::{ChunkWrite, write_chunk_removing},
    strings::{TextEntry, encode_western},
};
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_ui::{
    edit_bio::{Action, Editor, Key},
    frame::Frame,
};

pub(crate) enum BioStore {
    Direct(NeighborhoodStore, String),
    Shell,
}

pub(crate) struct BioEdit {
    pub guid: u32,
    file: String,
    definition: u16,
    text: String,
}

impl BioEdit {
    /// Uses the current file bytes from the snapshot it commits against.
    pub(crate) fn persist(
        &self,
        store: &NeighborhoodStore,
        neighborhood_id: &str,
        before: (u128, u64),
    ) -> Result<(u128, u64), String> {
        let snapshot = store
            .load_export_snapshot(neighborhood_id)
            .map_err(|e| e.to_string())?
            .ok_or("The neighborhood no longer exists.")?;
        let nh = snapshot.neighborhood;
        if (nh.instance_id, nh.revision) != before {
            return Err("The neighborhood changed while this lot was open.".into());
        }
        if !nh.neighbors.iter().flatten().any(|n| n.guid == self.guid)
            || nh.deleted_characters.contains(&self.guid)
        {
            return Err("The character is no longer in the neighborhood.".into());
        }
        let (name, bytes) = snapshot
            .character_files
            .iter()
            .find(|(name, _)| name.replace('\\', "/") == self.file)
            .ok_or("The character file is missing.")?;
        let edited = self.rewrite(bytes)?;
        if *bytes == edited {
            return Ok(before);
        }
        store
            .save_characters_and_neighborhood_checked(
                neighborhood_id,
                before.0,
                before.1,
                [(name.as_str(), edited.as_slice())],
                &nh,
            )
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("The neighborhood changed during the biography write ({e:?})."))
    }

    fn rewrite(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let iff = Iff::parse(bytes.to_vec()).map_err(|e| e.to_string())?;
        let chunk = iff
            .get(b"OBJD", self.definition)
            .ok_or("The character definition is missing.")?;
        let definition = ObjectDefinition::parse(iff.data(chunk)).map_err(|e| e.to_string())?;
        if definition.guid != self.guid || definition.object_type != 2 {
            return Err("The character definition changed.".into());
        }
        let id = definition.catalog;
        let (cats, ctss) = catalog_strings(&iff, id);
        let current = ctss.as_ref().and_then(|table| table.get(1, US_ENGLISH));
        if cats.is_none() && current == Some(&self.text) {
            return Ok(bytes.to_vec());
        }
        let legacy_name = (cats.is_some()
            || ctss.as_ref().and_then(|t| t.get(0, US_ENGLISH)).is_none())
        .then(|| definition_catalog_name(cats, ctss.as_ref(), true, &chunk.label))
        .map(|name| encode_western(&name).ok_or("The character name cannot be encoded."))
        .transpose()?;
        let text = encode_western(&self.text).ok_or("The biography cannot be encoded.")?;
        let mut entries = ctss.map_or_else(Vec::new, |table| table.entries);
        if !rewritable(&entries) {
            return Err("The catalog table has a layout this editor does not rewrite.".into());
        }
        if let Some(name) = legacy_name {
            set_english_row(&mut entries, 0, name);
        }
        set_english_row(&mut entries, 1, text);
        let count =
            i16::try_from(entries.len()).map_err(|_| "The catalog table has too many rows.")?;
        let mut payload = vec![0xfd, 0xff];
        payload.extend(count.to_le_bytes());
        for row in entries {
            payload.push(row.language);
            payload.extend(row.raw_text);
            payload.push(0);
            payload.extend(row.raw_comment);
            payload.push(0);
        }
        // The native writer leaves one spare byte per entry at the end.
        payload.resize(payload.len() + count as usize, 0);
        let label = iff
            .get(b"CTSS", id)
            .map_or(&[][..], |chunk| iff.label_bytes(chunk));
        const ZEROS: [u8; 76] = [0; 76];
        write_chunk_removing(
            bytes,
            ChunkWrite {
                tag: *b"CTSS",
                id,
                flags: 0x10,
                label,
                payload: &payload,
            },
            *b"CATS",
            |range| ZEROS.get(..range.len()),
        )
        .map_err(|e| e.to_string())
    }
}

/// Whether `entries` can be rewritten row for row: the US English rows
/// are one run (the native loader, 0x46ffcc, puts a later run of a
/// language in front of an earlier one, so a split table's rows are not
/// where [`set_english_row`] counts them), and no row holds a NUL, which
/// the rewritten NUL-terminated table could not keep (a length-prefixed
/// table can carry one).
fn rewritable(entries: &[TextEntry]) -> bool {
    let english: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.language == US_ENGLISH)
        .map(|(index, _)| index)
        .collect();
    english.windows(2).all(|pair| pair[1] == pair[0] + 1)
        && entries
            .iter()
            .all(|entry| !entry.raw_text.contains(&0) && !entry.raw_comment.contains(&0))
}

fn set_english_row(entries: &mut Vec<TextEntry>, row: usize, text: Vec<u8>) {
    let mut english = entries
        .iter_mut()
        .enumerate()
        .filter(|(_, entry)| entry.language == US_ENGLISH);
    let mut insert_at = 0;
    for i in 0..=row {
        let Some((index, entry)) = english.next() else {
            break;
        };
        if i == row {
            entry.raw_text = text;
            return;
        }
        insert_at = index + 1;
    }
    entries.insert(
        insert_at,
        TextEntry {
            language: US_ENGLISH,
            text: String::new(),
            comment: String::new(),
            raw_text: text,
            raw_comment: Vec::new(),
        },
    );
}

impl Game {
    pub fn edit_bio_dialog(&self) -> Option<(u32, &Editor)> {
        self.edit_bio_dialog
            .as_ref()
            .map(|(guid, editor)| (*guid, editor))
    }

    pub fn portrait_bio(&self, guid: u32) -> Option<&str> {
        self.hud.portrait_bio(guid)
    }

    pub(crate) fn delegate_bio_to_shell(&mut self) {
        self.bio_store = Some(BioStore::Shell);
    }

    pub(crate) fn take_bio_edit(&mut self) -> Option<BioEdit> {
        self.pending_bio_edit.take()
    }

    pub(crate) fn persist_staged_bio(
        &mut self,
        store: &NeighborhoodStore,
        id: &str,
        edit: &BioEdit,
    ) -> Result<(), String> {
        let before = self
            .lot
            .neighborhood_version_in(store, id)
            .ok_or("The staged lot has no current neighborhood revision.")?;
        let after = edit.persist(store, id, before)?;
        self.lot
            .follow_character_file_commit(store, id, before, after);
        Ok(())
    }

    pub(crate) fn accept_bio_edit(&mut self, edit: &BioEdit) {
        self.hud.set_portrait_bio(edit.guid, &edit.text);
    }

    pub(super) fn open_edit_bio(&mut self, sim: u16) -> Outcome {
        let Some(guid) = self.lot.world().objects.get(&sim).map(|object| object.guid) else {
            return Outcome::default();
        };
        if self.edit_bio_art.is_none() {
            let art = if self.open_pack_mode {
                None
            } else {
                UiGraphics::open(self.hud.install())
                    .ok()
                    .and_then(|ui| sims_ui::edit_bio::load_art(&ui, US_ENGLISH).ok())
            };
            self.edit_bio_art = Some(art.unwrap_or_else(sims_ui::art::Art::clean_room_procedural));
        }
        let Some(art) = self.edit_bio_art.as_ref() else {
            return Outcome::default();
        };
        let text = self.hud.portrait_bio(guid).unwrap_or_default().to_owned();
        // OK is standard label 3, Cancel standard label 1 (`0x50d181..0x50d1c6`).
        let labels = self.hud.labels();
        let labels = [labels.get(1).to_owned(), labels.get(2).to_owned()];
        self.edit_bio_dialog = Some((guid, Editor::new(text, labels, art)));
        let _ = self.release_background_captures();
        self.hud.cancel_portrait_tip();
        self.camera_pan = None;
        self.edge_scroll_rem = None;
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    pub(super) fn close_edit_bio(&mut self) -> Outcome {
        if self.edit_bio_dialog.take().is_none() {
            return Outcome::default();
        }
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    /// Whether a biography may be edited and written here. Not in co-op,
    /// nor while this lot holds a host's world (its saves stay blocked
    /// after a disconnect), nor on a visit, whose trip fences the store
    /// writes of its own.
    pub(super) fn bio_editable(&self) -> bool {
        !self.coop.is_active_or_starting()
            && !self.coop_blocks_local_save()
            && !matches!(self.outfit_store, Some((_, OutfitSaveLocation::Visit(_))))
    }

    pub(super) fn close_edit_bio_for_coop(&mut self) {
        if self.coop.is_active_or_starting() {
            self.close_edit_bio();
        }
    }

    pub(super) fn edit_bio_key(&mut self, key: Key, extend: bool) -> bool {
        self.edit_bio_dialog
            .as_mut()
            .zip(self.edit_bio_art.as_ref())
            .is_some_and(|((_, editor), art)| editor.key(key, extend, self.view.size, art))
    }

    pub fn edit_bio_page(&mut self, down: bool, extend: bool) -> bool {
        self.edit_bio_key(Key::Vertical { down, page: true }, extend)
    }

    /// Scrolls the open Edit Bio field by mouse wheel (`delta > 0` scrolls up,
    /// `delta < 0` scrolls down, matching `help_wheel` and `book_wheel`).
    pub fn edit_bio_wheel(&mut self, delta: f64) -> bool {
        if delta == 0.0 {
            return false;
        }
        let lines = if delta > 0.0 { -3 } else { 3 };
        self.edit_bio_dialog
            .as_mut()
            .zip(self.edit_bio_art.as_ref())
            .is_some_and(|((_, editor), art)| editor.wheel(lines, self.view.size, art))
    }

    pub fn dialog_select_all(&mut self) -> bool {
        self.edit_bio_key(Key::SelectAll, false)
    }

    pub(super) fn draw_edit_bio(&mut self) {
        let Some(((_, editor), art)) = self
            .edit_bio_dialog
            .as_ref()
            .zip(self.edit_bio_art.as_ref())
        else {
            return;
        };
        let width = self.canvas.width as u32;
        let height = self.canvas.height as u32;
        self.canvas.color =
            match Frame::from_packed(width, height, std::mem::take(&mut self.canvas.color)) {
                Ok(mut frame) => {
                    editor.draw(&mut frame, self.view.size, art);
                    frame.into_packed()
                }
                Err(pixels) => pixels,
            };
    }

    pub(super) fn edit_bio_press(&mut self, point: [i32; 2]) -> Outcome {
        self.pointer = Some(point);
        if let Some(((_, editor), art)) = self
            .edit_bio_dialog
            .as_mut()
            .zip(self.edit_bio_art.as_ref())
            && editor.press(point, self.shift_held, self.view.size, art)
        {
            self.hud.play(crate::hud::CLICK);
            self.flush_hud_sounds();
        }
        Outcome::redraw()
    }

    pub(super) fn edit_bio_hover(&mut self, point: Option<[i32; 2]>) -> bool {
        self.edit_bio_dialog
            .as_mut()
            .zip(self.edit_bio_art.as_ref())
            .is_some_and(|((_, editor), art)| editor.hover(point, self.view.size, art))
    }

    pub(super) fn edit_bio_release(&mut self, point: Option<[i32; 2]>) -> Outcome {
        let Some((guid, editor)) = &mut self.edit_bio_dialog else {
            return Outcome::default();
        };
        match editor.release(point, self.view.size) {
            Some(Action::Cancel) => self.close_edit_bio(),
            Some(Action::Ok) => {
                let (guid, text) = (*guid, editor.text().to_owned());
                let out = self.close_edit_bio();
                if self.bio_editable()
                    && let Err(error) = self.commit_bio(guid, text)
                {
                    self.set_note(format!("Biography could not be saved. {error}"));
                }
                out
            }
            None => Outcome::redraw(),
        }
    }

    fn commit_bio(&mut self, guid: u32, text: String) -> Result<(), String> {
        let world = self.lot.world();
        if !world
            .neighbors
            .slots
            .iter()
            .flatten()
            .any(|neighbor| neighbor.guid == guid)
        {
            return Ok(());
        }
        let index = self.assets.index();
        let Some(definition) = self.assets.catalog().object(guid) else {
            return Ok(());
        };
        let resource = &index.resources[definition.resource];
        // 0x4e9a4b: bits 2–3 of the registration flags must encode kind 1,
        // the neighborhood's Characters mount.
        if index.mounts[resource.mount].path != Index::CHARACTERS || resource.member.is_some() {
            return Ok(());
        }
        let relative = resource
            .path
            .strip_prefix(Index::CHARACTERS)
            .ok()
            .or_else(|| resource.path.file_name().map(Path::new))
            .and_then(Path::to_str)
            .ok_or("The character file has no usable path.")?;
        let edit = BioEdit {
            guid,
            file: relative.replace('\\', "/"),
            definition: definition.chunk,
            text,
        };
        match &self.bio_store {
            Some(BioStore::Direct(store, id)) => {
                let before = self
                    .lot
                    .neighborhood_version_in(store, id)
                    .ok_or("The lot has no current neighborhood revision.")?;
                let after = edit.persist(store, id, before)?;
                self.lot
                    .follow_character_file_commit(store, id, before, after);
                self.accept_bio_edit(&edit);
            }
            Some(BioStore::Shell) => self.pending_bio_edit = Some(edit),
            None => {
                return Err(
                    "Open the household from the neighborhood store to save the biography.".into(),
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_formats::{
        iff::{ChunkData, write},
        strings::StringTable,
    };

    #[test]
    fn rewrite_preserves_other_resources_and_languages_and_retires_cats() {
        let guid = 7u32;
        let id = 11;
        let mut definition = vec![0; 84];
        definition[..4].copy_from_slice(&142u32.to_le_bytes());
        definition[0x12..0x14].copy_from_slice(&2u16.to_le_bytes());
        definition[0x1c..0x20].copy_from_slice(&guid.to_le_bytes());
        definition[0x52..0x54].copy_from_slice(&11u16.to_le_bytes());
        let chunk = |tag, id, data| ChunkData {
            tag,
            id,
            flags: 0x10,
            label: String::new(),
            data,
        };
        let original = write(&[
            chunk(*b"OBJD", 1, definition.clone()),
            chunk(*b"CATS", id, b"Unused\0Catalog name\0".to_vec()),
            chunk(*b"CTSS", id, b"\xfd\xff\x04\x00\x01Older name\0\0\x01Older bio\0\0\x02Other name\0\0\x02Other bio\0Note\0".to_vec()),
            chunk(*b"STR#", 1, b"Unrelated".to_vec()),
        ])
        .unwrap();

        let edit = BioEdit {
            guid,
            file: "example.iff".into(),
            definition: 1,
            text: "Bio one.".into(),
        };
        let bytes = edit.rewrite(&original).unwrap();
        let iff = Iff::parse(bytes.clone()).unwrap();
        assert!(iff.get(b"CATS", id).is_none());
        let table = StringTable::parse(iff.data(iff.get(b"CTSS", id).unwrap())).unwrap();
        assert_eq!(table.get(0, US_ENGLISH), Some("Catalog name"));
        assert_eq!(table.get(1, US_ENGLISH), Some("Bio one."));
        assert_eq!(table.get(0, 2), Some("Other name"));
        assert_eq!(table.get(1, 2), Some("Other bio"));
        assert_eq!(table.entry(1, 2).unwrap().comment, "Note");
        assert_eq!(iff.data(iff.get(b"OBJD", 1).unwrap()), definition);
        assert_eq!(iff.data(iff.get(b"STR#", 1).unwrap()), b"Unrelated");
        assert_eq!(edit.rewrite(&bytes).unwrap(), bytes);

        // Split English runs and rows holding a NUL are refused, not mangled.
        let split = write(&[
            chunk(*b"OBJD", 1, definition.clone()),
            chunk(
                *b"CTSS",
                id,
                b"\xfd\xff\x03\x00\x01Name\0\0\x02Other\0\0\x01Bio\0\0".to_vec(),
            ),
        ])
        .unwrap();
        assert!(edit.rewrite(&split).is_err());
        let pascal = write(&[
            chunk(*b"OBJD", 1, definition.clone()),
            chunk(*b"CTSS", id, b"\x02\x00\x04Na\0e\x03Bio".to_vec()),
        ])
        .unwrap();
        assert!(edit.rewrite(&pascal).is_err());
        // The same length-prefixed table without the NUL is rewritten.
        let pascal = write(&[
            chunk(*b"OBJD", 1, definition.clone()),
            chunk(*b"CTSS", id, b"\x02\x00\x04Name\x03Bio".to_vec()),
        ])
        .unwrap();
        let bytes = edit.rewrite(&pascal).unwrap();
        let iff = Iff::parse(bytes).unwrap();
        let table = StringTable::parse(iff.data(iff.get(b"CTSS", id).unwrap())).unwrap();
        assert_eq!(table.get(0, US_ENGLISH), Some("Name"));
        assert_eq!(table.get(1, US_ENGLISH), Some("Bio one."));
    }
}
