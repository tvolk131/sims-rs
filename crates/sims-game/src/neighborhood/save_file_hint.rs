//! Naming the save file when it holds a record this build cannot read.
//!
//! The stores read only their current format and refuse any other version,
//! never migrating it. A refusal reaches the shell as text, so the shell adds
//! the `--saves` file's path and how to start fresh, so the player knows
//! which file to move aside.

use std::path::Path;

/// The text the hint starts with, so it is added once.
const HINT_START: &str = " (save file: ";

/// Whether `err` reads as a refused record format or version, as the stores
/// word it:
///
/// - `"{record}: format {found}, expected {expected}"` (versioned records,
///   snapshots);
/// - `"save format {found} with world format {world}, expected ..."`
///   (a saved lot);
/// - `"unsupported save format {found} in {slot} ... (expected ...)"`
///   (autosaves), `"unsupported travel envelope version {found}
///   (expected ...)"`, `"... unsupported version {found}"`, and the other
///   `unsupported ... format` refusals;
/// - `"Manual upgrade required. Expected file format version ..."` (the
///   database file itself, from an older build);
/// - `"store layout {found}, expected {expected}: ..."` (a store whose
///   tables an older build laid out).
///
/// A corrupt payload, a stale neighborhood instance and a missing record do
/// not match: they are not about the format version.
fn is_incompatible_format(err: &str) -> bool {
    let err = err.to_ascii_lowercase();
    let names_format =
        err.contains("format") || err.contains("version") || err.contains("store layout ");
    names_format
        && (err.contains("unsupported")
            || err.contains("upgrade required")
            || (err.contains(", expected ") && !err.contains("corrupt")))
}

/// `err`, with the save file `saves_path` and how to start fresh added when
/// `err` is a refused record format ([`is_incompatible_format`]). The words
/// of `err` stay as they are. Any other error, or one that already has the
/// hint, comes back unchanged.
pub(super) fn with_save_file_hint(err: String, saves_path: &Path) -> String {
    if err.contains(HINT_START) || !is_incompatible_format(&err) {
        return err;
    }
    format!(
        "{err}{HINT_START}{}; it was written in a format this build does not read. \
         Move it aside, or start fresh with --saves <new file>.)",
        saves_path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVES: &str = "/home/player/sims-game-saves.redb";

    fn hinted(err: &str) -> String {
        with_save_file_hint(err.to_owned(), Path::new(SAVES))
    }

    #[test]
    fn a_refused_format_names_the_save_file_and_how_to_start_fresh() {
        let err = "saved-lot: format 17, expected 18";
        assert_eq!(
            hinted(err),
            "saved-lot: format 17, expected 18 (save file: \
             /home/player/sims-game-saves.redb; it was written in a format this \
             build does not read. Move it aside, or start fresh with \
             --saves <new file>.)"
        );
    }

    #[test]
    fn every_stores_refused_format_wording_takes_the_hint() {
        for err in [
            "neighborhood/1: format 3, expected 4",
            "snapshot: lot/12: format 31, expected 32",
            "save format 17 with world format 3, expected 18 with 4",
            "unsupported save format 17 in autosave-1 for neighborhood \"1\" lot 12 (expected 18)",
            "unsupported travel envelope version 3 (expected 4)",
            "save inputs: unsupported version 2",
            "lot/12: unsupported lot thumbnail format 1 (expected 2)",
            "snapshot store: Manual upgrade required. Expected file format version 3, but file is version 2",
            "snapshot store: store layout none, expected 1: stores an older build wrote are refused",
            "snapshot store: store layout 0, expected 1: stores an older build wrote are refused",
        ] {
            let out = hinted(err);
            assert!(out.starts_with(err), "{err}: the words stay: {out}");
            assert!(out.contains(SAVES), "{err}: names the file: {out}");
            assert!(out.contains("--saves"), "{err}: says how: {out}");
        }
    }

    #[test]
    fn other_errors_and_a_hinted_error_stay_as_they_are() {
        for err in [
            "neighborhood \"1\" not found",
            "saved-lot: corrupt format 18 payload: unexpected end of input",
            "stale neighborhood instance for \"1\": expected 0x1, current 0x2",
            "neighborhood \"1\" changed while opening lot 12; please try again",
            "snapshot store: Database already open",
            "corrupt travel envelope: Hit the end of buffer, expected more data",
            "snapshot store: corrupt store layout record, expected 4 bytes",
        ] {
            assert_eq!(hinted(err), err);
        }
        let once = hinted("saved-lot: format 17, expected 18");
        assert_eq!(
            with_save_file_hint(once.clone(), Path::new("/other.redb")),
            once
        );
    }
}
