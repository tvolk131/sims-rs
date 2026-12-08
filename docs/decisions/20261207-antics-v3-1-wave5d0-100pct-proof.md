# `sims-antics-lift`: `.antics` v3.1 Wave 5D-0: Every Tree of the Install Proven

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `sims-antics-lift/src/decompile/{model,resources,emit,generate,plan,nouns}.rs`
  and `decompile.rs` (imports). The compiler (`sims-antics/src/v2/`), the overlay
  (`sims-antics/src/overlay.rs`) and the verifier (`sims-antics-verify`) are unchanged.
- **Tests:** `sims-antics-lift/tests/integration/v3_1_wave5d0.rs` (new, 5 tests) and
  `a_variant_table_matches_where_its_build_fills_a_slot` in `decompile/tests.rs`;
  `decompile/tests/ladder.rs` follows the `write_frame_allow` signature.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:** [`20261123-verifier-behavioral-mode.md`](20261123-verifier-behavioral-mode.md)
  (what a behavioral proof holds for) and
  [`20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md`](20261206-antics-v3-1-wave2c-overlay-pub-fn-str256.md)
  (the overlay build the lift's verdicts are for).

## 1. Result

The behavioral lift of the whole install (`lift --v2 --batch --behavioral --overlay`, 1,191
objects, 26,206 private trees) before and after this wave:

| | identical | equivalent | proven | inconclusive | omitted | different |
|---|---:|---:|---:|---:|---:|---:|
| `origin/main` | 2,797 | 23,313 | 26,110 | 95 | 1 | 0 |
| this wave | 2,802 | 23,404 | **26,206** | **0** | **0** | 0 |

That is 100.00% of the install's private trees proven. Only the two files below changed, and
no object lost a proven tree. The strict lift went from 26,110 proven (24,201 identical, 1,909
equivalent; 95 inconclusive, 1 omitted) to 26,195 (24,278 identical, 1,917 equivalent;
10 inconclusive, 1 omitted). The fix in §3 holds there too; the tree in §2 and its 10 callers
stay unproven, since a strict lift cannot rebuild that header's bytes. The unproven trees were in two files: an NPC
file (1 omitted tree, which left 10 of its callers inconclusive) and a multi-definition
controller (85 inconclusive). The two causes and fixes follow.

No verifier code changed, and neither did what a proof assumes: each tree is still
checked against the original's own bytes.

## 2. A format-`0x8001` header with more than four arguments

One tree's header has format `0x8001` with argument byte 224 and local count 225, the mark
of a damaged or padded chunk. The VM builds a `0x8001` frame with `args.min(4)` arguments and
`(locals as u8).min(4)` locals (`Behavior::frame_dimensions`; the verifier's
`bhav_param_limit` and `bhav_local_limit` agree). v2 refuses more than four of either for that
format, so the lift left the tree out, and every tree that may run it was inconclusive.

A behavioral lift compares no frame storage. So it now writes such a tree with the frame the
VM builds: `TreeModel::frame_clamped` is set, and the header gets `frame_args()` and
`frame_locals()` (here `args = 4, locals = 4`). `TreeModel::original` keeps the real header,
so `check_tree` never calls the rebuilt tree Identical; the checker proves it Equivalent
against the original's 224/225 header. A strict lift still leaves the tree out ("has no v2
spelling"): it cannot rebuild the bytes. The clamp applies only to `0x8001` headers with more
than four of either. A scan of the install finds this one tree; no other header changes.

## 3. A variant whose own `load` callback differs from the primary's

v2 writes an object's extra definitions as catalog variants
(`Variant { name, guid, price, init, main }`). The compiler gives a variant the primary's
callback table with only slot 0 (init) and slot 1 (main) replaced (`append_variants`). The
overlay merges that table over the original variant's table entry by entry: a non-empty entry
wins, an empty one keeps the original's (`overlay::merge_callbacks`).

The controller's variants share the primary's tables except in their own slots. One
variant registers its own tree in slot 2 (`load`) where the primary registers another. The lift
still wrote it as a variant, so the rebuilt variant registered the primary's `load` there. The
callback tables differed, so every tree that runs callbacks or shared code was inconclusive,
and so were their callers.

`Model::build` now accepts an extra definition as a variant only when
`variant_callbacks_match` holds. For each slot the build fills, the original variant's table
must already hold that entry, as the VM reads it (`definition_callbacks`: its `OBJf`, else
the definition's own callback words, trailing empty entries dropped). The build fills:

- slots 0 and 1 with `(0, init)` and `(0, main)`. v2 writes these hooks unguarded, so a
  guarded init or main on the variant fails;
- slots 2 to 4 with the primary's entry when it is an unguarded private tree. The lift writes
  that as a lifecycle hook whatever the other definitions hold.

The lift writes any other entry only when every definition's table holds it alike
(`callback_entries`). A variant that differs there leaves the slot empty in the build, and the
overlay keeps each original's entry. A slot the build leaves empty is fine. So a variant whose
definition words name no main, while its table names its own, is still written; the
controller's other variant is one of these. A definition that fails stays one of the
"additional OBJD chunks that v2 cannot write", and the overlay keeps its tables from the
original. The overlay build of the lifted controller now has the original's `OBJD`, `OBJf`
and `TTAB` chunks byte for byte.

`callback_slots` now reads each table through `definition_callbacks`. It reads the same
entries as before.

## 4. Verification

- The two files, lifted alone: 120 trees, 8 identical + 112 equivalent. Their rebuilt
  trees, spliced into a copy of each original, give `verify-equiv --behavioral --all`
  EQUIVALENT with the global and semi-global files given: NPC file 70 resources
  (55 identical, 15 equivalent), controller 176 (79 identical, 97 equivalent).
- The whole install, before and after (§1), both modes, run with `--jobs 4`: per object, no
  tree went from proven to unproven, no object reports a different tree, and only the two
  files changed.
- Synthetic tests (no game data):
  - an object whose `0x8001` tree is patched to 224 arguments, to 200 or 225 locals, or to a
    `0x0102` local-count word (a frame of two) lifts behaviorally with the VM frame,
    Equivalent;
  - a strict lift still leaves it out;
  - a header of four or fewer of each keeps its bytes;
  - an object with a variant whose `OBJf` slot 2 is patched to its own tree lifts with
    every tree proven, the variant left to the base. `build --overlay` writes the original
    callback tables;
  - an unpatched variant stays a variant, and so does one whose table differs from the
    primary's only past the lifecycle slots (its slot 6), with each original entry kept;
  - unit cases for `variant_callbacks_match`, among them a guarded init, which the build
    would overwrite.
