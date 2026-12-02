use crate::common::install_dir as install;
use crate::common::intersects;
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_ui::art::Art;
use sims_ui::book::{
    BookBadge, BookCommand, BookEntry, BookPage, BookStrings, ReferenceBookDialog,
    ReferenceBookSnapshot, load_art, load_magic_book_entries,
};
use sims_ui::frame::{Frame, Rect};

fn center(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

fn sample_snapshot() -> ReferenceBookSnapshot {
    ReferenceBookSnapshot {
        title: "Reference Book".into(),
        subtitle: Some("Test Sim".into()),
        held_summary: vec![
            BookBadge {
                label: "Token A (x2)".into(),
                owned: true,
            },
            BookBadge {
                label: "Token B".into(),
                owned: false,
            },
        ],
        pages: vec![
            BookPage {
                heading: Some("Chapter 1".into()),
                category: None,
                entries: vec![BookEntry {
                    title: "Entry One".into(),
                    subtitle: Some("Adult".into()),
                    body: "First reference entry body text for pagination verification.".into(),
                    badges: vec![BookBadge {
                        label: "Token A".into(),
                        owned: true,
                    }],
                    highlight: true,
                }],
            },
            BookPage {
                heading: Some("Chapter 2".into()),
                category: None,
                entries: vec![BookEntry {
                    title: "Entry Two".into(),
                    subtitle: Some("Child".into()),
                    body: "Second reference entry body text for pagination verification.".into(),
                    badges: Vec::new(),
                    highlight: false,
                }],
            },
            BookPage {
                heading: Some("Chapter 3".into()),
                category: None,
                entries: vec![BookEntry {
                    title: "Entry Three".into(),
                    subtitle: None,
                    body: "Third reference entry body text.".into(),
                    badges: Vec::new(),
                    highlight: false,
                }],
            },
        ],
        use_magic_book_chrome: false,
    }
}

#[test]
fn reference_book_pagination_bounds_and_buttons() {
    let snap = sample_snapshot();
    let mut dlg = ReferenceBookDialog::new();
    let size = [800, 600];
    dlg.open();
    assert!(dlg.is_open());
    assert_eq!(dlg.page(), 0);
    assert!(!dlg.can_prev(&snap));
    assert!(dlg.can_next(&snap));

    let layout = dlg.layout(size, &snap);
    assert!(!intersects(layout.prev_btn, layout.next_btn));
    assert!(!intersects(layout.next_btn, layout.close_btn));
    assert!(!intersects(layout.title_bar, layout.content_area));
    assert!(!intersects(layout.content_area, layout.prev_btn));

    // Clicking disabled Prev on page 0 is a no-op.
    let (px, py) = center(layout.prev_btn);
    assert!(dlg.pointer_down(size, &snap, px, py));
    assert_eq!(dlg.pointer_up(size, &snap, px, py), None);
    assert_eq!(dlg.page(), 0);

    // Clicking Next advances page 0 -> 1 -> 2, then stops.
    let (nx, ny) = center(layout.next_btn);
    assert!(dlg.pointer_down(size, &snap, nx, ny));
    assert_eq!(
        dlg.pointer_up(size, &snap, nx, ny),
        Some(BookCommand::PageChanged(1))
    );
    assert_eq!(dlg.page(), 1);
    assert!(dlg.can_prev(&snap));
    assert!(dlg.can_next(&snap));

    assert_eq!(dlg.scroll(1, &snap), Some(BookCommand::PageChanged(2)));
    assert_eq!(dlg.page(), 2);
    assert!(!dlg.can_next(&snap));
    assert_eq!(dlg.next_page(&snap), None);

    // Prev returns to page 1.
    assert!(dlg.pointer_down(size, &snap, px, py));
    assert_eq!(
        dlg.pointer_up(size, &snap, px, py),
        Some(BookCommand::PageChanged(1))
    );

    // Close button emits Close request without prematurely closing the dialog
    // so hosts can answer backing VM panels before closing.
    let (cx, cy) = center(layout.close_btn);
    assert!(dlg.pointer_down(size, &snap, cx, cy));
    assert_eq!(
        dlg.pointer_up(size, &snap, cx, cy),
        Some(BookCommand::Close)
    );
    assert!(dlg.is_open());
    dlg.close();
    assert!(!dlg.is_open());
}

#[test]
fn reference_book_scrolls_long_wrapped_text_at_short_viewport() {
    let Some(root) = install() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let live_art = load_art(&ui, 1).expect("load book art");
    let live_strings = BookStrings::load(&install, 1).expect("load strings");
    let long_body = (1..=30)
        .map(|i| format!("Line {i}: long reference entry line for short viewport wrap check."))
        .collect::<Vec<_>>()
        .join("\n");
    let snap = ReferenceBookSnapshot {
        title: "Long Reference".into(),
        subtitle: None,
        held_summary: Vec::new(),
        pages: vec![BookPage {
            heading: Some("Tall Page".into()),
            category: None,
            entries: vec![BookEntry {
                title: "Tall Entry".into(),
                subtitle: None,
                body: long_body,
                badges: Vec::new(),
                highlight: false,
            }],
        }],
        use_magic_book_chrome: false,
    };
    let mut dlg = ReferenceBookDialog::new();
    dlg.open();
    let short_size = [320, 240];
    let max_scroll = dlg.max_scroll_lines(short_size, &snap, &live_art);
    assert!(
        max_scroll > 5,
        "tall wrapped entry at 320x240 must expose scrollable overflow, got {max_scroll}"
    );
    let layout = dlg.layout(short_size, &snap);
    assert!(!intersects(layout.content_area, layout.scroll_up_btn));
    assert!(!intersects(layout.scroll_up_btn, layout.scroll_down_btn));

    let (dx, dy) = center(layout.scroll_down_btn);
    assert!(dlg.pointer_down(short_size, &snap, dx, dy));
    assert_eq!(
        dlg.pointer_up(short_size, &snap, dx, dy),
        Some(BookCommand::ScrollLines(3))
    );
    let mut frame_top = Frame::new(short_size[0], short_size[1], [0, 0, 0]);
    dlg.draw(&mut frame_top, &snap, &live_strings, &live_art);
    assert!(dlg.scroll_vertical(3, short_size, &snap, &live_art));
    assert_eq!(dlg.scroll_lines(), 3);
    let mut frame_scrolled = Frame::new(short_size[0], short_size[1], [0, 0, 0]);
    dlg.draw(&mut frame_scrolled, &snap, &live_strings, &live_art);
    assert_ne!(
        frame_top.rgb(),
        frame_scrolled.rgb(),
        "scrolling down within a tall reference page must advance visible lines"
    );
    assert!(dlg.scroll_vertical(max_scroll as i32, short_size, &snap, &live_art));
    assert_eq!(dlg.scroll_lines(), max_scroll);
}

#[test]
fn reference_book_renders_across_viewports_and_live_install() {
    let snap = sample_snapshot();
    let mut dlg = ReferenceBookDialog::new();
    dlg.open();
    let strings = BookStrings::default();
    let art = Art::default();
    for size in [[320, 240], [800, 600], [1280, 720]] {
        let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
        dlg.draw(&mut frame, &snap, &strings, &art);
        assert!(frame.rgb().iter().any(|&px| px != [0, 0, 0]));
    }

    let Some(root) = install() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let live_art = load_art(&ui, 1).expect("load book art");
    assert!(live_art.missing.is_empty());
    // Verify all 6 native Makin' Magic book bitmaps (`82`, `90..=94`) loaded!
    for &id in &sims_ui::book::OPTIONAL_RESOURCES {
        assert!(
            live_art.image(id).is_some(),
            "Complete Collection must load native Magic Book bitmap ID {id}"
        );
    }

    let live_strings = BookStrings::load(&install, 1).expect("load magic.iff strings");
    assert!(!live_strings.back.is_empty());
    assert!(!live_strings.next.is_empty());
    assert!(!live_strings.close.is_empty());

    let spells = load_magic_book_entries(&install, false, 1).expect("load spellbook catalog");
    let recipes = load_magic_book_entries(&install, true, 1).expect("load cookbook catalog");
    assert!(
        spells.len() >= 15,
        "expected real spellbook catalog entries"
    );
    assert!(recipes.len() >= 6, "expected real cookbook catalog entries");
    let schema = sims_ui::book::load_magic_controller_schema(&install)
        .expect("Complete Collection must expose MagicMasterSpells controller schema");
    assert_ne!(schema.controller_guid, 0);
    assert_eq!(schema.spellbook_guids.len(), 2);
    assert_eq!(schema.cookbook_guids.len(), 1);
    // Render native 620x400 Magic Book chrome with category art (`90..=94`).
    let mut magic_snap = sample_snapshot();
    magic_snap.use_magic_book_chrome = true;
    magic_snap.pages[0].category = Some(spells[0].category);
    let magic_layout = dlg.layout([800, 600], &magic_snap);
    assert_eq!(
        magic_layout.dialog.width,
        sims_ui::book::MAGIC_BOOK_NATIVE_WIDTH
    );
    assert_eq!(
        magic_layout.dialog.height,
        sims_ui::book::MAGIC_BOOK_NATIVE_HEIGHT
    );
    let mut magic_frame = Frame::new(800, 600, [0, 0, 0]);
    dlg.draw(&mut magic_frame, &magic_snap, &live_strings, &live_art);
    assert!(
        magic_frame
            .rgb()
            .iter()
            .filter(|&&p| p != [0, 0, 0])
            .count()
            > 200_000
    );
}

fn synthetic_str_chunk(id: u16, entries: &[&str]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(-3i16).to_le_bytes());
    body.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for text in entries {
        body.push(1u8); // US English
        body.extend_from_slice(text.as_bytes());
        body.push(0);
        body.push(0); // empty comment
    }
    let total = 76 + body.len();
    let mut chunk = Vec::with_capacity(total);
    chunk.extend_from_slice(b"STR#");
    chunk.extend_from_slice(&(total as u32).to_be_bytes());
    chunk.extend_from_slice(&id.to_be_bytes());
    chunk.extend_from_slice(&0x0010u16.to_be_bytes());
    chunk.resize(76, 0);
    chunk.extend_from_slice(&body);
    chunk
}

fn synthetic_iff(chunks: &[Vec<u8>]) -> sims_formats::iff::Iff {
    let mut bytes =
        Vec::from(&b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1"[..]);
    bytes.resize(64, 0);
    for c in chunks {
        bytes.extend_from_slice(c);
    }
    sims_formats::iff::Iff::parse(bytes).expect("parse synthetic iff")
}

#[test]
fn magic_book_modes_ordering_filtering_and_locked_masking_match_191() {
    use sims_ui::book::{
        BookArtCategory, MagicBookMode, MagicBookOptions, collect_magic_book_entries,
        magic_history_has_made,
    };

    // Mode selection from caller age (`0x5109a1..0x5109dd`).
    assert_eq!(
        MagicBookMode::for_caller(true, Some(10)),
        MagicBookMode::Cookbook
    );
    assert_eq!(
        MagicBookMode::for_caller(false, Some(10)),
        MagicBookMode::KidCharmBook
    );
    assert_eq!(
        MagicBookMode::for_caller(false, Some(17)),
        MagicBookMode::KidCharmBook
    );
    assert_eq!(
        MagicBookMode::for_caller(false, Some(18)),
        MagicBookMode::AdultSpellBook
    );
    assert_eq!(
        MagicBookMode::for_caller(false, Some(0)),
        MagicBookMode::AdultSpellBook
    );
    assert_eq!(
        MagicBookMode::for_caller(false, None),
        MagicBookMode::AdultSpellBook
    );

    // Magic history bit mapping (`0x511775` -> BHAV `#0x1005`).
    let words = [
        (1u16 << 0) | (1u16 << 14), // adult #1 and #15
        (1u16 << 0) | (1u16 << 6),  // adult #16 and #22
        (1u16 << 0) | (1u16 << 8),  // kid #1 and #9
        (1u16 << 2),                // cat 2 #3
        (1u16 << 3),                // nectar #4 (secret recipe)
        (1u16 << 4),                // baker #5 (secret recipe)
    ]
    .map(|w| w as i16);
    assert!(magic_history_has_made(words, 0, 1));
    assert!(magic_history_has_made(words, 0, 15));
    assert!(magic_history_has_made(words, 0, 16));
    assert!(magic_history_has_made(words, 0, 22));
    assert!(!magic_history_has_made(words, 0, 2));
    assert!(!magic_history_has_made(words, 0, 17));
    assert!(magic_history_has_made(words, 1, 1));
    assert!(magic_history_has_made(words, 1, 9));
    assert!(!magic_history_has_made(words, 1, 2));
    assert!(magic_history_has_made(words, 2, 3));
    assert!(magic_history_has_made(words, 4, 4));
    assert!(magic_history_has_made(words, 3, 5));
    assert!(!magic_history_has_made(words, 0, 0));

    // Build synthetic clean-room magic.iff (`STR# 8, 9, 10, 12, 13, 14`) and order iff (`STR# 15, 16`).
    let adult_titles: Vec<String> = (0..25)
        .map(|i| match i {
            0 => "Locked Charm".into(),
            24 => "Locked Spell".into(),
            n => format!("Adult Entry {n}"),
        })
        .collect();
    let adult_descs: Vec<String> = (0..25)
        .map(|i| match i {
            0 => "Undiscovered charm.".into(),
            24 => "Undiscovered spell.".into(),
            n => format!("Adult Desc {n}"),
        })
        .collect();
    let kid_titles: Vec<String> = (0..10)
        .map(|i| {
            if i == 0 {
                "Locked Kid".into()
            } else {
                format!("Kid Entry {i}")
            }
        })
        .collect();
    let kid_descs: Vec<String> = (0..10)
        .map(|i| {
            if i == 0 {
                "Undiscovered kid.".into()
            } else {
                format!("Kid Desc {i}")
            }
        })
        .collect();
    let cook_titles: Vec<String> = (0..10)
        .map(|i| {
            if i == 0 {
                "Default Recipe".into()
            } else {
                format!("Recipe {i}")
            }
        })
        .collect();
    let cook_descs: Vec<String> = (0..10)
        .map(|i| {
            if i == 0 {
                "Default Desc".into()
            } else {
                format!("Recipe Desc {i}")
            }
        })
        .collect();

    fn as_refs(v: &[String]) -> Vec<&str> {
        v.iter().map(String::as_str).collect()
    }
    let magic_iff = synthetic_iff(&[
        synthetic_str_chunk(12, &as_refs(&adult_titles)),
        synthetic_str_chunk(8, &as_refs(&adult_descs)),
        synthetic_str_chunk(13, &as_refs(&kid_titles)),
        synthetic_str_chunk(9, &as_refs(&kid_descs)),
        synthetic_str_chunk(14, &as_refs(&cook_titles)),
        synthetic_str_chunk(10, &as_refs(&cook_descs)),
    ]);
    // Custom order: adult puts 22 first, 10 second, 12 at slot 12 (skipped), 1 third.
    let mut adult_order: Vec<String> = (0..=22).map(|i| i.to_string()).collect();
    adult_order[0] = "unused".into();
    adult_order[1] = "22".into();
    adult_order[2] = "10".into();
    adult_order[3] = "1".into();
    adult_order[10] = "2".into();
    adult_order[22] = "3".into();
    let kid_order = ["unused", "9", "2", "3", "4", "5", "6", "7", "8", "1"];
    let order_iff = synthetic_iff(&[
        synthetic_str_chunk(15, &as_refs(&adult_order)),
        synthetic_str_chunk(16, &kid_order),
    ]);

    // Adult Spellbook with all expansions and only #1 and #22 unlocked:
    let adult = collect_magic_book_entries(
        &magic_iff,
        Some(&order_iff),
        MagicBookMode::AdultSpellBook,
        MagicBookOptions {
            expansions_mask: 0xff,
            magic_history: words,
            mask_locked: true,
        },
        1,
    );
    // 22 slots minus skipped slot 12 = 21 pages.
    assert_eq!(adult.len(), 21);
    assert_eq!(adult[0].index, 22);
    assert!(!adult[0].locked);
    assert_eq!(adult[0].title, "Adult Entry 22");
    assert_eq!(adult[0].category, BookArtCategory::AdultSpell);
    // Slot 2 is entry 10 (locked charm -> index 0 placeholder).
    assert_eq!(adult[1].index, 10);
    assert!(adult[1].locked);
    assert_eq!(adult[1].title, "Locked Charm");
    assert_eq!(adult[1].description, "Undiscovered charm.");
    assert_eq!(adult[1].category, BookArtCategory::AdultCharm);
    // Locked adult spell (>= 12, e.g. entry 13) uses index 24 placeholder.
    let spell13 = adult.iter().find(|e| e.index == 13).expect("entry 13");
    assert!(spell13.locked);
    assert_eq!(spell13.title, "Locked Spell");
    assert_eq!(spell13.description, "Undiscovered spell.");
    assert_eq!(spell13.category, BookArtCategory::AdultSpell);
    // Slot 12 is omitted.
    assert!(!adult.iter().any(|e| e.index == 12));

    // Without Unleashed (0x20) and Superstar (0x40), adult entries 22 and 10 are skipped.
    let adult_no_eps = collect_magic_book_entries(
        &magic_iff,
        Some(&order_iff),
        MagicBookMode::AdultSpellBook,
        MagicBookOptions {
            expansions_mask: 0,
            magic_history: [0; 6],
            mask_locked: true,
        },
        1,
    );
    assert_eq!(adult_no_eps.len(), 19);
    assert!(!adult_no_eps.iter().any(|e| e.index == 22 || e.index == 10));

    // Kid Charm Book uses STR# 16 order (`9` first) and KidCharm art.
    let kid = collect_magic_book_entries(
        &magic_iff,
        Some(&order_iff),
        MagicBookMode::KidCharmBook,
        MagicBookOptions {
            expansions_mask: 0xff,
            magic_history: words,
            mask_locked: true,
        },
        1,
    );
    assert_eq!(kid.len(), 9);
    assert_eq!(kid[0].index, 9);
    assert!(!kid[0].locked);
    assert_eq!(kid[0].title, "Kid Entry 9");
    assert_eq!(kid[0].category, BookArtCategory::KidCharm);
    assert_eq!(kid[1].index, 2);
    assert!(kid[1].locked);
    assert_eq!(kid[1].title, "Locked Kid");

    // Cookbook hides secret recipes 4 and 9 until crafted, and hides 7 without Unleashed.
    let cook_locked = collect_magic_book_entries(
        &magic_iff,
        Some(&order_iff),
        MagicBookMode::Cookbook,
        MagicBookOptions {
            expansions_mask: 0,
            magic_history: [0; 6],
            mask_locked: true,
        },
        1,
    );
    assert_eq!(
        cook_locked.iter().map(|e| e.index).collect::<Vec<_>>(),
        vec![1, 2, 3, 5, 6, 8]
    );
    let cook_unlocked = collect_magic_book_entries(
        &magic_iff,
        Some(&order_iff),
        MagicBookMode::Cookbook,
        MagicBookOptions {
            expansions_mask: 0x20,
            magic_history: words,
            mask_locked: true,
        },
        1,
    );
    assert_eq!(
        cook_unlocked.iter().map(|e| e.index).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(cook_unlocked[3].category, BookArtCategory::NectarPress);
    assert_eq!(cook_unlocked[4].category, BookArtCategory::BakerOven);

    // State-preserving reopen keeps current page & scroll offset.
    let snap = sample_snapshot();
    let mut dlg = ReferenceBookDialog::new();
    dlg.open();
    assert!(dlg.next_page(&snap).is_some());
    assert_eq!(dlg.page(), 1);
    dlg.reopen_preserving_state();
    assert!(dlg.is_open());
    assert_eq!(dlg.page(), 1);

    // Live controller schema & BHAV #0x1005 object-presence gating (`0x511775` -> `#0x01f0`).
    let mut objd_body = vec![0u8; 0x40];
    let ctrl_guid = 0x1111_0001u32;
    let spell_guid_a = 0x2222_0001u32;
    let spell_guid_b = 0x2222_0002u32;
    let cook_guid = 0x3333_0001u32;
    objd_body[0x1c..0x20].copy_from_slice(&ctrl_guid.to_le_bytes());
    let mut objd_chunk = Vec::with_capacity(76 + objd_body.len());
    objd_chunk.extend_from_slice(b"OBJD");
    objd_chunk.extend_from_slice(&((76 + objd_body.len()) as u32).to_be_bytes());
    objd_chunk.extend_from_slice(&0x41a7u16.to_be_bytes());
    objd_chunk.extend_from_slice(&0x0010u16.to_be_bytes());
    objd_chunk.resize(76, 0);
    objd_chunk.extend_from_slice(&objd_body);

    let mut bhav_body = Vec::new();
    bhav_body.extend_from_slice(&0x8002u16.to_le_bytes());
    bhav_body.extend_from_slice(&4u16.to_le_bytes());
    bhav_body.resize(12, 0);
    let push_inst = |buf: &mut Vec<u8>, op: u16, tt: u8, ft: u8, data: [u8; 8]| {
        buf.extend_from_slice(&op.to_le_bytes());
        buf.push(tt);
        buf.push(ft);
        buf.extend_from_slice(&data);
    };
    let set_next_data = |guid: u32| -> [u8; 8] {
        let g = guid.to_le_bytes();
        [g[0], g[1], g[2], g[3], 0x84, 0x0a, 0x00, 0x00]
    };
    // 0: Local 0 <= 2 -> true: 1 (spellbook chain), false: 3 (cookbook chain)
    push_inst(
        &mut bhav_body,
        0x0002,
        1,
        3,
        [0x00, 0x00, 0x02, 0x00, 0x00, 0x0f, 0x19, 0x07],
    );
    push_inst(&mut bhav_body, 0x001f, 254, 2, set_next_data(spell_guid_a));
    push_inst(
        &mut bhav_body,
        0x001f,
        254,
        255,
        set_next_data(spell_guid_b),
    );
    push_inst(&mut bhav_body, 0x001f, 254, 255, set_next_data(cook_guid));
    let mut bhav_chunk = Vec::with_capacity(76 + bhav_body.len());
    bhav_chunk.extend_from_slice(b"BHAV");
    bhav_chunk.extend_from_slice(&((76 + bhav_body.len()) as u32).to_be_bytes());
    bhav_chunk.extend_from_slice(&0x1005u16.to_be_bytes());
    bhav_chunk.extend_from_slice(&0x0010u16.to_be_bytes());
    bhav_chunk.resize(76, 0);
    bhav_chunk.extend_from_slice(&bhav_body);

    let schema_iff = synthetic_iff(&[objd_chunk.clone(), bhav_chunk]);
    let schema = sims_ui::book::parse_magic_controller_schema(&schema_iff).expect("parse schema");
    assert_eq!(schema.controller_guid, ctrl_guid);
    assert_eq!(schema.spellbook_guids, vec![spell_guid_a, spell_guid_b]);
    assert_eq!(schema.cookbook_guids, vec![cook_guid]);

    let live_attrs = [0x0001i16, 0x0002, 0x0004, 0x0008, 0x0010, 0x0020];
    // No controller on lot -> all words 0.
    assert_eq!(
        schema.effective_magic_history([(spell_guid_a, &[][..]), (cook_guid, &[][..])]),
        [0; 6]
    );
    // Controller without book objects -> gated to 0.
    assert_eq!(
        schema.effective_magic_history([(ctrl_guid, live_attrs.as_slice())]),
        [0; 6]
    );
    // Controller + second spellbook object -> words 0..4 active, 4..6 zeroed.
    assert_eq!(
        schema
            .effective_magic_history(
                [(ctrl_guid, live_attrs.as_slice()), (spell_guid_b, &[][..]),]
            ),
        [0x0001, 0x0002, 0x0004, 0x0008, 0, 0]
    );
    // Controller + cookbook object -> words 4..6 active, 0..4 zeroed.
    assert_eq!(
        schema.effective_magic_history([(ctrl_guid, live_attrs.as_slice()), (cook_guid, &[][..])]),
        [0, 0, 0, 0, 0x0010, 0x0020]
    );
    // Incomplete IFF (OBJD without valid BHAV #0x1005) returns None and never
    // silently bypasses presence checks; empty GUID lists stay gated.
    let incomplete_iff = synthetic_iff(&[objd_chunk]);
    assert_eq!(
        sims_ui::book::parse_magic_controller_schema(&incomplete_iff),
        None
    );
    let empty_schema = sims_ui::book::MagicControllerSchema {
        controller_guid: ctrl_guid,
        spellbook_guids: Vec::new(),
        cookbook_guids: Vec::new(),
    };
    assert_eq!(
        empty_schema.effective_magic_history([(ctrl_guid, live_attrs.as_slice())]),
        [0; 6]
    );
}
