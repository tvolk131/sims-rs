//! Dialogs: the queue, their texts and each dialog.

use super::*;

/// The registry's list of dialogs (registry words 0x64 to 0x68), and the
/// one registry word the ordinary dialogs write.
///
/// The Dialog primitive (0x451552) adds a record and later reads back how
/// it was answered. The registry's pass at the end of a lot update
/// (0x4412d1) shows each new record and destroys the ones that are done.
/// What a dialog says and shows is presentation and is not kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialogs {
    /// The records in the order they were made.
    pub records: Vec<Dialog>,
    /// Registry word 0x100. `cObjectRegistry` initializes it to -1 (0x43f72d),
    /// an ordinary dialog sets it to -1 when its second button is pressed
    /// (0x451a49), a pet-picker dialog writes the chosen pet body index
    /// (0x441d95), and Make New Character's pet branch reads it and resets it
    /// to -1 (0x44b064, 0x44b09b).
    pub declined: i16,
    /// The text typed into each text-entry dialog (kind 3) answered with
    /// its first button and not yet read ([`Dialog::holds_text`]), by
    /// caller, in the order of that caller's records. The original keeps
    /// it in the record (`+0x44`), and the caller's next `Dialog` copies
    /// the text of the caller's first record to the global the game reads
    /// it from (`[0x6e4ac0]`, 0x451a6b..0x451a85), so each answer gives
    /// its own text. Kept beside the records, not on [`Dialog`], whose
    /// literals other crates build: entry `n` of a caller's list is the
    /// text of its `n`th record that holds one ([`Dialogs::keep_text`],
    /// [`Dialogs::take_text`], [`Dialogs::prune_texts`]).
    ///
    /// Left out of [`World::encode`] (snapshot format 32 is unchanged): a
    /// lot's save keeps it beside the world.
    #[serde(skip)]
    pub texts: BTreeMap<u16, Vec<String>>,
}

impl Default for Dialogs {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            declined: -1,
            texts: BTreeMap::new(),
        }
    }
}

impl Dialogs {
    /// Keeps `text` for `records[index]`, a text-entry dialog its first
    /// button has just answered (status 2).
    pub fn keep_text(&mut self, index: usize, text: String) {
        let record = &self.records[index];
        let caller = record.caller;
        if !record.holds_text() {
            self.align_texts(caller);
            return;
        }
        let holding =
            |r: &(usize, &Dialog)| r.0 != index && r.1.caller == caller && r.1.holds_text();
        let others = self.records.iter().enumerate().filter(holding).count();
        let at = self.records[..index]
            .iter()
            .enumerate()
            .filter(holding)
            .count();
        self.align_texts_to(caller, others);
        self.texts.entry(caller).or_default().insert(at, text);
    }

    /// Takes the text of `caller`'s first record, which its `Dialog` is
    /// reading, if that record holds one.
    pub fn take_text(&mut self, caller: u16) -> Option<String> {
        self.align_texts(caller);
        let first = self.records.iter().find(|r| r.caller == caller)?;
        if !first.holds_text() {
            return None;
        }
        let texts = self.texts.get_mut(&caller)?;
        let text = texts.remove(0);
        if texts.is_empty() {
            self.texts.remove(&caller);
        }
        Some(text)
    }

    /// Makes each caller's texts one per record of its that holds one: a
    /// record read, closed or removed with its caller takes its text with
    /// it. Records go in the order they were made and the oldest is read
    /// first, so texts past the records are dropped from the front, and a
    /// record with none (one kept from before texts were) reads as empty.
    pub fn prune_texts(&mut self) {
        self.texts = self.aligned_texts();
    }

    /// [`Dialogs::texts`] as [`Dialogs::prune_texts`] leaves it, without
    /// changing it.
    pub fn aligned_texts(&self) -> BTreeMap<u16, Vec<String>> {
        self.texts
            .iter()
            .filter_map(|(&caller, texts)| {
                let mut texts = texts.clone();
                align(&mut texts, self.holding(caller));
                (!texts.is_empty()).then_some((caller, texts))
            })
            .collect()
    }

    /// How many of `caller`'s records hold a text.
    fn holding(&self, caller: u16) -> usize {
        self.records
            .iter()
            .filter(|r| r.caller == caller && r.holds_text())
            .count()
    }

    fn align_texts(&mut self, caller: u16) {
        self.align_texts_to(caller, self.holding(caller));
    }

    fn align_texts_to(&mut self, caller: u16, holding: usize) {
        let texts = self.texts.entry(caller).or_default();
        align(texts, holding);
        if texts.is_empty() {
            self.texts.remove(&caller);
        }
    }
}

/// Makes `texts` `holding` long: extra texts go from the front (the
/// oldest, whose records were read first), and missing ones are empty at
/// the front (records kept from before texts were).
fn align(texts: &mut Vec<String>, holding: usize) {
    if texts.len() > holding {
        texts.drain(..texts.len() - holding);
    }
    while texts.len() < holding {
        texts.insert(0, String::new());
    }
}

/// One dialog record (0x4443ab makes it; the original's record is far
/// larger, the rest being its text and pictures).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialog {
    /// The object that asked for it.
    pub caller: u16,
    /// The Dialog instruction's operands, which say what kind of dialog it
    /// is and how it is answered.
    pub operands: [u8; 8],
    /// Record word 0x74: 0 new, 1 shown, 2 to 4 answered with the first,
    /// second or third button, 5 done.
    pub status: u8,
}

impl Dialog {
    /// Whether the record holds a text its caller has not read: a
    /// text-entry dialog (kind 3) answered with its first button (status
    /// 2) ([`Dialogs::texts`]).
    pub fn holds_text(&self) -> bool {
        self.status == 2 && self.operands[5] & 0x7f == 3
    }
}
