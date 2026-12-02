# Live Sub-Panels, Budget, Phonebook, Spellbook/Book & Cheat Console 1.91 Parity

- **Status:** Accepted
- **Date:** 2026-12-01

## Context

An audit of the live sub-panels, reference books (`cWinMagicBookDlg`), Phonebook (`cWinPhoneBook`), Budget dialog (`cWinBudgetDlg`), Help Topics (`cWinHelpTopics`), Loading screens (`cWinLoading`), Needs History (`cAverageHistory`), Help Balloons, Tutorial markers/icons, and Cheat Console (`cTSWinCheat` / `0x5e65ba`) against Complete Collection 1.91 disassembly identified several state, filtering, ordering, and keyboard-focus divergences.

## Decisions

### 1. Magic Spellbook, Kid Charm Book & Cookbook (`cWinMagicBookDlg`)

Verified from `0x510870..0x511f20`, `0x4ec57b..0x4ecf60`, and `MagicMasterSpells.iff` BHAV `#0x1005`/`#0x1006`:

1. **Three book modes (`0x5109a1..0x5109dd`, `0x510e21..0x510e99`):**
   - `MagicBookMode::Cookbook` (mode `2`, 9 slots): `is_cookbook == true`; reads `STR# 14` (titles) and `STR# 10` (descriptions) from `GameData/magic.iff`; `entry_id <= 4` uses `BookArtCategory::NectarPress` (`94`), `entry_id > 4` uses `BookArtCategory::BakerOven` (`90`) (`0x511d68`).
   - `MagicBookMode::KidCharmBook` (mode `0`, 9 slots): `!is_cookbook` and caller's age word `person.data[58]` is nonzero and `< 18`; reads `STR# 13` / `STR# 9` only, with `BookArtCategory::KidCharm` (`93`) (`0x511e8e`).
   - `MagicBookMode::AdultSpellBook` (mode `1`, 22 slots skipping slot `12`): `!is_cookbook` otherwise; reads `STR# 12` / `STR# 8` only; `entry_id <= 11` uses `BookArtCategory::AdultCharm` (`91`), `entry_id > 11` uses `BookArtCategory::AdultSpell` (`92`) (`0x511df9`).
2. **Authentic page ordering (`0x4ec70f..0x4ec732`, `0x4ecf28..0x4ecfac`):**
   - Adult Spellbook maps 1-based page slot `1..=22` through `MagicMasterSpells.iff` `STR# 15`, and Kid Charm Book maps `1..=9` through `STR# 16` (read from loose `ExpansionPack7/` or `ExpansionPack7/ExpansionPack7.far`, falling back to identity slot order when absent in synthetic installs).
3. **Expansion & secret-recipe filtering (`0x4ec76a..0x4ec7c3`, `0x510f71..0x510fa0`):**
   - Adult mode skips slot `12`, skips `entry_id == 22` when Unleashed (`0x20`) is absent, and skips `entry_id == 10` when Superstar (`0x40`) is absent.
   - Cookbook mode skips `entry_id == 7` when Unleashed (`0x20`) is absent, skips `entry_id == 9` unless `magic_history_has_made(words, 3, 5)` is true, and skips `entry_id == 4` unless `magic_history_has_made(words, 4, 4)` is true.
4. **Locked vs. unlocked display & live controller checks (`0x511775..0x511b40`, Global `#0x01f0`, `MagicMasterSpells.iff` BHAV `#0x1005`):**
   - `MagicControllerSchema` parses the Magic Controller's `OBJD` GUID and BHAV `#0x1005`'s `Set to Next` (`0x001f`) spellbook/cookbook object-presence GUIDs directly from `MagicMasterSpells.iff` at runtime (zero hardcoded content GUIDs).
   - `build_reference_book_snapshot` evaluates unlocks from the live Magic Controller's current `attributes[0..6]` in the asking tick's `World` and enforces BHAV `#0x1005`'s lot object-presence checks (categories `0..=2` require a spellbook object on the lot; categories `3..=4` require a cookbook object on the lot; missing controller returns all locked). Falls back to `World::magic_history` only when `MagicMasterSpells.iff` is absent.
   - `magic_history_has_made` evaluates the 6-word bitfield matching BHAV `#0x1005`: category `0` (`1..=15` in `word[0]`, `16..=31` in `word[1]`), category `1` in `word[2]`, category `2` in `word[3]`, category `3` in `word[5]`, category `4` in `word[4]`.
   - Locked Adult charms (`entry_id <= 11`) substitute 0-based index `0` of `STR# 12`/`8`; locked Adult spells (`entry_id >= 12`) substitute 0-based index `24` (`0x511867`, 1-based `0x19`); locked Kid charms substitute 0-based index `0` of `STR# 13`/`9`. Held-token badge matching is suppressed on locked placeholder text.
5. **Modal lifecycle:** `open_reference_book` and `book_close` call `sync_do_modal()` and release background captures; co-op close failures use `reopen_preserving_state()` so the player does not lose their current page or scroll offset. `BookStrings::load` and `collect_magic_book_entries` use `StringTable::parse_chunk` with chunk resource flags.

### 2. Phonebook (`cWinPhoneBook`)

1. **Keyboard & mouse-wheel modal capture (`0x522cf0`, `0x5f5bf7`):**
   - Added `phonebook_open` to `KeyboardFocus` in `sims-game/src/main.rs`, blocking lot hotkeys, `F6`/`Ctrl+M`, and `Ctrl+Shift+C` while Phonebook is open.
   - Wired `ArrowUp`/`ArrowDown` (single-row selection), `PageUp`/`PageDown` (relative native page step `10` per `0x522679` / `0x522755`, clamping at ends per `0x5f5cb4` / `0x5f5cfc`), `Home`/`End` (`0x5f5c70` / `0x5f5c92`), `Enter` (call selected neighbor), and `Escape` (cancel) in both standalone and shell sessions.
   - Swallows `MouseWheel` events while Phonebook is open without altering selection or zooming the lot camera underneath.
2. **Friendship threshold & string parsing:**
   - `build_phonebook_snapshot` computes `PhoneBookEntry::is_friend` using `sims_sim::neighbors::mutual_friends` and `autonomy_constants().friendship_threshold` (matching the Relationships panel instead of a one-way hardcoded `50`).
   - `PhoneBookStrings::load` uses `StringTable::parse_chunk` with resource flags.
   - `execute_phonebook_command` uses `PhoneBookDialog::reopen_preserving_state()` on transient co-op failure and calls `sync_do_modal()`.

### 3. Cheat Console (`cTSWinCheat`, `0x5e65ba..0x5e695a`)

1. **Repeat with replacement arguments (`0x5e6706..0x5e672a`):**
   - Bare `!` repeats the previous command verbatim; `! <args>` substitutes the previous command's canonical verb (`CheatCommand::verb()`) and parses `<args>`.
2. **Sequential `;` execution, native delimiter walk & per-command commit (`0x5e65ba..0x5e695a`):**
   - Added `parse_cheat_line_partial`, `CheatConsole::prepare_submit`, and `CheatConsole::commit_submit`. Delimiter splitting replicates `0x5e65f2..0x5e666f` (`strtok(buf, ";")` + NUL-delimited buffer walk): `rosebud;` terminates cleanly, `rosebud;;rosebud` leaves `;rosebud` as the second segment, and whitespace-only segments (`rosebud; ;rosebud`, `rosebud; `) stop at `0x5e66b3`.
   - `Game::execute_cheat_commands_checked` executes every command individually in order (including per-command `AddFunds` clamping at `0x5e67f4` and propagating errors from `Autonomy` / `SimSpeed` / `AddFunds` / `SetHour`), stopping on the first execution error.
   - `last_command` advances only to the last command whose execution succeeded (`0x5e6805`); any runtime execution error or trailing parse error preserves the input line for editing/re-submission, and an earlier execution error is never overwritten by a later parse error.
3. **Co-op fencing & clipboard paste:**
   - `toggle_cheat_console` refuses to open during active or starting co-op sessions; `close_cheat_console_for_coop` closes any open cheat console in `coop_poll` and `advance_while` (matching `close_budget_for_coop`).
   - `cheat_console_submit` rejects co-op sessions before calling `submit_partial()`, preventing mutations to command history, `last_command`, or the input buffer.
   - Added `cheat_console_paste` and `Ctrl+V`/`Cmd+V` support in `main.rs`.

### 4. Help Dialog & Loading Screens

1. **Help Topics (`crates/sims-game/src/game/help_dialog.rs`):**
   - `open_help` guards against active `buy_dragging` / `build_drag` captures, releases background captures, and closes pie menus / the camera strip (matching `open_budget`).
   - `close_help` calls `self.pace.restart()` before `sync_do_modal()` (matching `close_budget`) so closing after a long modal pause never produces a large pacing jump.
2. **Loading Screens (`crates/sims-ui/src/loading.rs`):**
   - `LoadingStrings::from_iff_bytes` parses `STR# 155` and `STR# 271` with `StringTable::parse_chunk` and chunk resource flags in a single language-filtered pass.

### 5. Audited Unchanged Areas

- **Budget Dialog (`budget.rs`, `currency.rs`, `budget_dialog.rs`), Needs History (`needs_history.rs`), Help Balloons (`balloon.rs`), Tutorial Markers & Event Icons (`tutorial.rs`, `tutorial_icon.rs`, `event_icon.rs`):** Audited against 1.91 disassembly and existing integration suites; no behavioral parity gaps remained beyond the Help/Budget/Special-panel alignment above.

## Verification

- Clean-room unit and integration tests cover all new 1.91 behaviors without external install dependencies.
- Release-mode Gate 1 (UNSET) and Gate 2 (private Complete Collection + captures + UI oracle) verification suites, `cargo fmt --all -- --check`, `cargo clippy --release --workspace --all-targets -- -D warnings`, and `python3 scripts/check_repository.py --history HEAD` all pass with zero warnings and zero violations.
