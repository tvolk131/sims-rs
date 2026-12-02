//! Editing a text entry: selection, word moves, paste, overwrite and the caret.

use super::*;

#[test]
fn shift_moves_grow_and_shrink_the_selection_from_its_anchor() {
    // `0x5f2ec7`: the end of the selection at the caret moves; the
    // other end stays, and the selection flips when the caret crosses it.
    let (m, mut state) = field("abcdef");
    state.caret = Some(2);
    assert!(state.move_right(&m, true));
    assert!(state.move_right(&m, true));
    assert_eq!((state.caret, state.selection), (Some(4), Some((2, 4))));
    assert!(state.move_left(&m, true));
    assert_eq!(state.selection, Some((2, 3)));
    for _ in 0..3 {
        state.move_left(&m, true);
    }
    assert_eq!((state.caret, state.selection), (Some(0), Some((0, 2))));
    // Shift+End from there runs to the end from the same anchor.
    assert!(state.end_in_layout(&m, None, None, true));
    assert_eq!((state.caret, state.selection), (Some(6), Some((2, 6))));
    // Without Shift the selection goes and the caret steps from where
    // it is, not from the selection's edge.
    assert!(state.move_left(&m, false));
    assert_eq!((state.caret, state.selection), (Some(5), None));
    // Back onto the anchor selects nothing.
    state.caret = Some(3);
    state.move_right(&m, true);
    state.move_left(&m, true);
    assert_eq!((state.caret, state.selection), (Some(3), None));
}

#[test]
fn word_moves_stop_where_the_original_stops() {
    // `0x5f3188`: right ends at the next word's start, left at the
    // start of the word before (spaces and line feeds separate).
    let chars: Vec<char> = "ab  cd".chars().collect();
    assert_eq!(word_target(&chars, 0, 1), 4);
    assert_eq!(word_target(&chars, 4, 1), 6);
    assert_eq!(word_target(&chars, 6, 1), 6);
    assert_eq!(word_target(&chars, 6, -1), 4);
    assert_eq!(word_target(&chars, 4, -1), 0);
    assert_eq!(word_target(&chars, 3, -1), 0);
    assert_eq!(word_target(&chars, 0, -1), 0);
    let lines: Vec<char> = "ab\ncd ef".chars().collect();
    assert_eq!(word_target(&lines, 0, 1), 3);
    assert_eq!(word_target(&lines, 5, -1), 3);

    // A double-click (`0x5f2c21`) takes the word and the spaces after it.
    let (m, mut state) = field("ab cd  ef");
    state.caret = Some(4);
    assert!(state.select_word(&m));
    assert_eq!((state.caret, state.selection), (Some(7), Some((3, 7))));
    assert_eq!(state.selected_text(&m).as_deref(), Some("cd  "));
    // On a word's first letter it takes that word, not the one before;
    // on its last, the same word; at the very end, the last word.
    for (caret, word) in [(3, "cd  "), (0, "ab "), (4, "cd  "), (9, "ef")] {
        let (m, mut state) = field("ab cd  ef");
        state.caret = Some(caret);
        state.select_word(&m);
        assert_eq!(state.selected_text(&m).as_deref(), Some(word), "{caret}");
    }
}

#[test]
fn a_huge_paste_reads_only_what_fits() {
    let clipboard = "\t".repeat(2_000_000);
    let (mut m, mut state) = field("");
    assert!(state.paste(&mut m, &clipboard));
    assert_eq!(m.entry.as_deref(), Some(" ".repeat(ENTRY_MOST).as_str()));
    // The one-pass cleaners give what the original's in-place loops give.
    assert_eq!(clipboard_text("\r\t\t\u{1}"), "\t    ");
    assert_eq!(single_line_text("\u{1}\u{2}\u{3}x\n"), "\u{2}x");
}

#[test]
fn each_save_card_field_keeps_its_own_overwrite_mode() {
    let mut m = Message::save_card("Name", "Desc", None, vec!["OK".into()], None);
    let mut state = DialogState::for_message(&m);
    assert!(state.switch_field(&m));
    assert!(state.toggle_overwrite());
    assert!(state.overwrite());
    assert!(state.switch_field(&m));
    assert!(!state.overwrite(), "Lot Name inserts still");
    state.selection = None;
    state.caret = Some(0);
    assert!(state.insert(&mut m, 'X'));
    assert_eq!(m.entry.as_deref(), Some("XName"));
}

#[test]
fn a_paste_is_cleaned_and_cut_to_the_fields_limit() {
    // `0x5d7cf1`: CR goes, a tab is four spaces, other control
    // characters go but the line feed, and the character after a
    // removed one is not looked at.
    assert_eq!(clipboard_text("a\tb\r\nc"), "a    b\nc");
    assert_eq!(clipboard_text("a\u{1}\u{2}b"), "a\u{2}b");
    // `0x5f477b`: a single-line field drops the control characters left.
    assert_eq!(single_line_text("a\nb"), "ab");

    let (mut m, mut state) = field("Abc");
    state.caret = Some(1);
    assert!(state.paste(&mut m, "x\ty\r\nz"));
    assert_eq!(m.entry.as_deref(), Some("Ax    yzbc"));
    assert_eq!(state.caret, Some(8));

    // It replaces the selection, and what passes the 64 characters
    // (`0x5f32bc`) is cut off.
    let (mut m, mut state) = field("Abc");
    assert!(state.select_all(&m));
    assert!(state.paste(&mut m, &"z".repeat(70)));
    assert_eq!(m.entry.as_deref().map(str::len), Some(ENTRY_MOST));
    assert_eq!(state.caret, Some(ENTRY_MOST));
    assert!(!state.paste(&mut m, "more"), "a full field takes nothing");
    assert!(!state.paste(&mut m, "\u{1}"));

    // Cut takes the selection out.
    let (mut m, mut state) = field("Hello world");
    state.caret = Some(5);
    state.move_word(&m, -1, true);
    assert_eq!(state.cut(&mut m).as_deref(), Some("Hello"));
    assert_eq!(m.entry.as_deref(), Some(" world"));
    assert_eq!(state.cut(&mut m), None);
}

#[test]
fn overwrite_replaces_the_character_at_the_caret_even_at_the_limit() {
    let (mut m, mut state) = field("abc");
    assert!(state.toggle_overwrite());
    state.caret = Some(1);
    assert!(state.insert(&mut m, 'X'));
    assert_eq!((m.entry.as_deref(), state.caret), (Some("aXc"), Some(2)));
    // At the end it inserts.
    state.caret = Some(3);
    assert!(state.insert(&mut m, 'd'));
    assert_eq!(m.entry.as_deref(), Some("aXcd"));
    // A full field still takes an overwrite.
    let full = "q".repeat(ENTRY_MOST);
    let (mut m, mut state) = field(&full);
    state.toggle_overwrite();
    state.caret = Some(0);
    assert!(state.insert(&mut m, 'Z'));
    assert!(m.entry.as_deref().unwrap().starts_with('Z'));
    state.toggle_overwrite();
    assert!(
        !state.insert(&mut m, 'Z'),
        "inserting into a full field fails"
    );
}

#[test]
fn dialog_state_edits_caret_blinks_and_handles_disabled_buttons() {
    let mut m = Message::prompt("Name", "Enter name:", "Abc", vec!["OK".into(), "No".into()]);
    let mut state = DialogState::default();
    assert_eq!(state.caret_in(m.entry.as_deref().unwrap()), 3);
    assert!(state.move_left(&m, false));
    assert!(state.insert(&mut m, 'X'));
    assert_eq!(m.entry.as_deref(), Some("AbXc"));
    assert!(state.backspace(&mut m));
    assert_eq!(m.entry.as_deref(), Some("Abc"));
    assert!(state.home(&m));
    assert!(state.delete(&mut m));
    assert_eq!(m.entry.as_deref(), Some("bc"));
    assert!(state.end(&m));
    assert_eq!(state.caret, Some(2));

    // 500 ms caret blink timer (`0x5f203e`).
    assert!(!state.sync_blink(0));
    assert!(state.caret_visible);
    assert!(!state.sync_blink(CARET_BLINK_US - 1));
    assert!(state.sync_blink(CARET_BLINK_US));
    assert!(!state.caret_visible);

    // Disabled button refuses press (`0x5e3b40`).
    let laid = layout([800, 600], &m, &art()).unwrap();
    state.set_disabled(0, true);
    let b0 = laid.buttons[0];
    let b1 = laid.buttons[1];
    assert_eq!(press_with_state(&laid, [b0.x + 5, b0.y + 5], &state), None);
    assert_eq!(
        press_with_state(&laid, [b1.x + 5, b1.y + 5], &state),
        Some(Command::AnswerDialog {
            caller: 0,
            button: 1,
        })
    );
}
