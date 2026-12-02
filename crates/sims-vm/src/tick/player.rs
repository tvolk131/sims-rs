//! The player that answers dialogs, the scripted player, and the answers it gives.

use super::*;

/// What the player does when the game asks. A dialog that stops the game
/// (a modal one) is shown during the registry's pass, and the game waits
/// there for the answer (0x436da0).
pub trait Player {
    /// The answer to a dialog, or None to give none.
    fn answer(&mut self, shown: &Shown) -> Option<Answer>;

    /// The response to a special panel (`Dialog` kinds `5..=15`, `0x451552` /
    /// `0x4413e1..0x442320`), or `None` to wait for the player.
    ///
    /// Dismiss-only reference modals (kind 12 Spellbook and kind 15 Cookbook)
    /// auto-dismiss by default so existing headless `Player` implementations
    /// continue uninterrupted; interactive pickers wait (`None`).
    fn special_panel(&mut self, shown: &ShownSpecialPanel) -> Option<SpecialPanelResponse> {
        if shown.request.is_dismiss_only() {
            Some(SpecialPanelResponse::Dismissed)
        } else {
            None
        }
    }
}

/// A special panel (`Dialog` kinds `5..=15`) waiting for the player's response.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShownSpecialPanel {
    /// The tick count when it is shown.
    pub tick: u32,
    /// Which special panel was requested, with its decoded parameters.
    pub request: SpecialPanelRequest,
}

/// A [`Player`] pairing ordinary dialog [`Answers`] with a scripted queue of
/// [`SpecialPanelResponse`]s (for headless tests and replays).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptedPlayer {
    pub answers: Answers,
    pub special_panels: VecDeque<SpecialPanelResponse>,
    /// When `false`, dismiss-only reference books (kinds 12 & 15) auto-dismiss
    /// without consuming `special_panels`; when `true`, they pop from
    /// `special_panels` (waiting if empty).
    pub wait_for_books: bool,
}

impl ScriptedPlayer {
    pub fn new(answers: Answers, special_panels: &[SpecialPanelResponse]) -> Self {
        Self {
            answers,
            special_panels: special_panels.iter().cloned().collect(),
            wait_for_books: false,
        }
    }
}

impl Player for ScriptedPlayer {
    fn answer(&mut self, shown: &Shown) -> Option<Answer> {
        self.answers.answer(shown)
    }

    fn special_panel(&mut self, shown: &ShownSpecialPanel) -> Option<SpecialPanelResponse> {
        if shown.request.is_dismiss_only() && !self.wait_for_books {
            if matches!(
                self.special_panels.front(),
                Some(SpecialPanelResponse::Dismissed)
            ) {
                return self.special_panels.pop_front();
            }
            return Some(SpecialPanelResponse::Dismissed);
        }
        self.special_panels.pop_front()
    }
}

/// The result of a modal dialog and the UI sample taken while it was open.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Answer {
    /// The status the button gives (0x4370be): 2 for the first button,
    /// 3 for the second, 4 for the third.
    pub status: u8,
    /// What the wait check (0x476548) last published to global 12 while
    /// the dialog was open: the activated button's bitmap resource ID, or
    /// 0 from an idle poll (0x5dac77, 0x47653d) after an earlier button
    /// was destroyed (0x5e39cf). None means no poll changed it, so global
    /// 12 is left alone; it does not mean the dialog closed itself. The
    /// window supplies the ID and a headless replay records what was
    /// observed.
    pub bitmap_id: Option<i16>,
    /// The text entered into a kind 3 text-prompt dialog (`record + 0x44`,
    /// copied to global `[0x6e4ac0]` at `0x451a6b..0x451a85`), or `None` for
    /// non-text dialogs.
    pub text: Option<String>,
}

impl From<u8> for Answer {
    fn from(status: u8) -> Self {
        Self {
            status,
            bitmap_id: None,
            text: None,
        }
    }
}

/// A dialog the registry shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The tick count when it is shown.
    pub tick: u32,
    /// The object that asked for it.
    pub object: u16,
    /// The answers it offers.
    pub answers: &'static [u8],
    /// Whether this is a kind 3 text-prompt dialog (`cTSWinTextEdit2`,
    /// `0x451a6b..0x451a85`), which requires an explicit player answer rather
    /// than auto-accepting as a single-button notice.
    pub text_entry: bool,
}

/// A player who answers from a list, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Answers {
    pub(crate) queue: VecDeque<Answer>,
    include_single_button: bool,
    /// Choice-only answers (`include_single_button = false`) that take over
    /// once `queue` is drained (for example when reopening a saved
    /// [`Answers::replay`] lot with caller-supplied choices).
    pub(crate) choices_after: Option<VecDeque<Answer>>,
}

impl Answers {
    /// A list of statuses for dialogs that offer a choice. A one-button
    /// dialog gives its only answer without consuming a list entry.
    pub fn choices(list: &[u8]) -> Self {
        Self {
            queue: list.iter().copied().map(Answer::from).collect(),
            include_single_button: false,
            choices_after: None,
        }
    }

    /// One answer for each dialog shown, including one-button notices.
    pub fn replay(list: &[Answer]) -> Self {
        Self {
            queue: list.iter().cloned().collect(),
            include_single_button: true,
            choices_after: None,
        }
    }

    /// Appends choice-only answers to take over once any existing queued
    /// answers have been consumed, switching `include_single_button` to `false`
    /// at the boundary so later one-button notices never consume a choice.
    pub(crate) fn extend_choices_after(&mut self, list: &[u8]) {
        if list.is_empty() {
            return;
        }
        let extra = self.choices_after.get_or_insert_with(VecDeque::new);
        extra.extend(list.iter().copied().map(Answer::from));
    }

    /// Appends an interactive answer at the end of the pending answer stream
    /// (onto `choices_after` when choice-only follow-up answers are staged
    /// behind an explicit replay prefix, otherwise onto `queue`).
    pub(crate) fn push_back_answer(&mut self, answer: Answer) {
        if let Some(extra) = self.choices_after.as_mut() {
            extra.push_back(answer);
        } else {
            self.queue.push_back(answer);
        }
    }

    /// Total number of queued answers across `queue` and `choices_after`.
    pub(crate) fn len(&self) -> usize {
        self.queue.len() + self.choices_after.as_ref().map_or(0, VecDeque::len)
    }

    /// Returns a clone retaining only the first `count` queued answers in FIFO
    /// order while preserving `include_single_button` transitions across the
    /// `queue` -> `choices_after` boundary.
    pub(crate) fn prefix(&self, count: usize) -> Self {
        if self.queue.is_empty()
            && let Some(extra) = self.choices_after.as_ref()
        {
            return Self {
                queue: extra.iter().take(count).cloned().collect(),
                include_single_button: false,
                choices_after: None,
            };
        }
        let queue_take = count.min(self.queue.len());
        let extra_take = count.saturating_sub(self.queue.len());
        let choices_after = (count >= self.queue.len())
            .then(|| {
                self.choices_after
                    .as_ref()
                    .map(|extra| extra.iter().take(extra_take).cloned().collect())
            })
            .flatten();
        Self {
            queue: self.queue.iter().take(queue_take).cloned().collect(),
            include_single_button: self.include_single_button,
            choices_after,
        }
    }
}

impl Player for Answers {
    fn answer(&mut self, shown: &Shown) -> Option<Answer> {
        if self.queue.is_empty()
            && let Some(next) = self.choices_after.take()
        {
            self.queue = next;
            self.include_single_button = false;
        }
        match shown.answers {
            [only] if !self.include_single_button && !shown.text_entry => Some((*only).into()),
            _ => self.queue.pop_front(),
        }
    }
}
