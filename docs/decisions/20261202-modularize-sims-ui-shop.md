# Split `sims-ui`'s shop module into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-ui/src/shop.rs` and the new `shop/` modules.

This change only moves code. Nothing changed in:

- the shop picker's labels, fallbacks or the `STR#` lists it reads;
- the list or choice-dialog layout, hit testing, selection, scrolling or pointer handling;
- how the dialog, buttons, cards, icons or text are painted;
- the commands it emits.

It follows the earlier `sims-ui` splits ([thumbnail](20261202-modularize-sims-ui-thumbnail.md) and the ones before it).

## Context

`shop.rs` grew to 2,136 lines in #708. It had no inline tests. Its largest piece was one 1,122-line `impl ShopPickerDialog`.

## Decision

`shop.rs` is now a 139-line root plus seven private modules. The root keeps:

- the module docs;
- the `mod` lines and the `pub use` re-exports;
- the public constants (`CLOTHING_PREVIOUS`, `CLOTHING_NEXT`, `RESOURCES`, `CHOICE_VIEW`, the four `*_STR` IDs, `TITLE_FONT`) and `load_art`;
- the private constants (`BUTTON_FONT`, the text and fill colors, `CARD_HEIGHT`, `SCROLL_BTN_WIDTH`);
- the `ShopPickerDialog` struct. Its fields stay private, and the modules' `impl` blocks reach them as descendants of the module that defines it.

| Module | Lines | Contents |
| --- | --- | --- |
| `model` | 317 | `WardrobeCategory`, `ChoiceDialog`, `ShopKind`, `CurrencyKind`, `Wallet`, `ShopItem`, `ShopSnapshot`, `ShopCommand`, `ShopHit`, `ShopLayout`, `ChoiceMetrics`, with their impls |
| `strings` | 217 | `ShopStrings`: `Default`, `load`, `title_for`, `choice_title`, `choice_cancel`, `buy_label_for` |
| `state` | 236 | `new` through `escape`: open / close, selection, scrolling, `submit` |
| `layout` | 287 | `layout`, `layout_with`, `choice_layout` |
| `input` | 208 | `pointer_move` through `choose` |
| `draw` | 550 | `button_state`, `draw`, `draw_choice` |
| `paint` | 275 | `ButtonState` and the free paint helpers (`draw_dialog_frame` through `draw_wrapped_text`) |

The original `impl ShopPickerDialog` is cut into four blocks (in `state`, `layout`, `input` and `draw`) at method boundaries. Each method kept its old visibility unless another module calls it. `button_state` moved from just before `draw` into `draw`, its only caller, so it stays private.

Every public type moved whole and is re-exported from the root, so every `sims_ui::shop::X` path, method and field is unchanged. Each module imports what it uses by name; none uses `use super::*;`.

There are 13 `pub(super)` raises, all of private items that another module now calls:

- `effective_scroll` (`state`, called by `layout` and `draw`) and `selected_index` (`state`, called by `draw`);
- `layout_with` (`layout`, called by `input`);
- the `ButtonState` enum and its `cell` method;
- eight paint helpers that `draw` calls: `draw_dialog_frame`, `draw_detail_bar`, `draw_button`, `draw_button_in`, `draw_aspect_fit`, `draw_outline`, `draw_clipped_text`, `draw_wrapped_text`.

`model`'s docs link to `ShopPickerDialog`, which none of its code uses, so it imports it under `#[cfg(doc)]`. The links resolve as they did on `main`, and the doc comments are unchanged.

## How it was checked

- **Token check.** A Rust-aware lexer compared `main`'s `shop.rs` with the new files, both as multisets and as ordered sequences. No original token is missing: identifiers, punctuation, comments and docs all match, and all 53 string and char literals are byte-identical. The only additions are:
  - the 7 module docs, 7 `mod` lines and the `use` / `pub use` lines (one under `#[cfg(doc)]`);
  - the 3 new `impl ShopPickerDialog {` openers and their closing braces;
  - the 13 `pub(super)`s;
  - 2 trailing commas from rustfmt (see below).
- **Visibility.** Each of the 13 `pub(super)` raises was removed in turn, and each removal broke the build, so none is spare.
- **Formatting.** The `pub(super)` raises pushed the signatures of `draw_button` and `draw_wrapped_text` past the width limit. `rustfmt` wrapped them, which added the two trailing commas.
- **Docs.** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p sims-ui` is clean with and without `--document-private-items`.
- **Tests.** With `SIMS_INSTALL` unset, `cargo test --release -p sims-ui -p sims-game` passes: `sims-ui` has 321 unit and 121 integration tests passing, with 1 ignored. No files are left in `$TMPDIR`.
- **Release gate:** `cargo fmt --all -- --check`; `cargo clippy --release --workspace --all-targets -- -D warnings`; `scripts/check_repository.py --history HEAD` with 0 violations.

## What would reopen it

Nothing, unless a module grows past about 800 lines. `draw`, at 550 lines, is the largest; its `draw` method is about 400 lines on its own.
