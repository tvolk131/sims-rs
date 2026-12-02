# Split `sims-audio`'s `player.rs` and its integration tests into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-audio/src/player.rs` and the new `player/` modules;
  - `crates/sims-audio/tests/integration/player.rs` and the new `player/` test modules.

This change only moves code. Nothing changed in:

- the mixing math or dB curves;
- HIT instructions or sound-event routing;
- focus gating or ambience;
- error messages or test assertions.

## Context

`sims-audio`'s HIT player lived in one 4,434-line `player.rs`, and its tests in one 6,980-line `tests/integration/player.rs`. Reviews and merges of unrelated work touched the same file.

## Decision

`src/player.rs` is now a 695-line root that keeps:

- the module docs and imports;
- the constants;
- the inline `pub mod music` and `pub mod kind`;
- the types whose private fields many modules read: `Started`, `Thread`, `Target`, `Destination`, `Note`, `AmbientVoice`, `Flow` and `Player`;
- the re-exports.

The code lives in these modules:

| Module | Contents |
| --- | --- |
| `hosts` | `Samples`, `Sources`, `NoSources`, `MIDDLE` |
| `registration` | the registry, track and patch owners, entry points, hit lists |
| `control` | `Player::new`, volumes, `frame`, `handle` |
| `ambient` | ambience scores, camera and placement, `AmbientHost` |
| `music_modes` | music modes |
| `tracks` | starting tracks from events, turning on televisions and radios, owners, instances, fades |
| `lifecycle` | pause and unpause, focus, the day and night loops, killing and ending tracks |
| `threads` | the piano, sequences, thread starts and restarts, `splitmix` and `xorshift` |
| `render` | the 20 ms timer, mixing, levels, ducking, `resample` |
| `vm` | running a thread's instructions |

`impl<S: Samples> Player<S>` is split at method boundaries across `control`, `ambient`, `music_modes`, `tracks`, `lifecycle`, `threads`, `render` and `vm`. The largest module is `vm.rs`, at 879 lines.

Each module starts with `use super::*;`. Child modules see the root's private items and fields directly; items and methods that one child defines and another uses are `pub(super)`. The ambience module is named `ambient` because the root already imports `crate::ambience`.

The root publicly re-exports every moved public item, so every `sims_audio::player::X` path is unchanged: `Samples`, `Sources`, `NoSources`, `MIDDLE` and `resample`. The private helpers shared between modules are imported into the root with plain `use`.

`tests/integration/player.rs` keeps the shared fixtures and helpers (433 lines). Its 168 tests moved, unchanged and in order, into nine files under `tests/integration/player/`, the largest of which has 1,081 lines:

- `basics`
- `levels`
- `piano_music`
- `placement`
- `registration`
- `modes`
- `ends`
- `sliders`
- `timing`

Each test gains one path segment (`player::<file>::<name>`). The release test list for `sims-audio` and `sims-game` otherwise matches name for name, 706 tests in both.

## How it was checked

- **Token check.** Every original range was found again, token for token, in the new files. The comparison ignores whitespace, `pub(super)` and trailing commas before a closing bracket. The only added tokens are:
  - the module headers;
  - the `mod` lines, the re-exports and the root's private imports of shared helpers;
  - the impl-block wrappers.

  Two doc comments changed:
  - `load_patch`'s "see the module notes" now links to the `player` module docs, which it means;
  - the two lines that describe `splitmix` sat above `registry`'s doc comment on `main`, so rustdoc showed them on `registry`. They now sit on `splitmix`.
- **Paths.** The `pub` and `pub(crate)` names at the `player` and `lib.rs` roots are the same before and after.
- **Docs.** `cargo doc`, with and without `--document-private-items`, gives the same warnings as on `main`.
- **Release gate:**
  - fmt;
  - `clippy --release --workspace --all-targets -D warnings`;
  - `sims-audio` and `sims-game` tests with and without the private captures, including the ratchet scenes;
  - `scripts/check_repository.py --history HEAD`.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
