# `sims-antics`: `.antics` v3.4 Wave 11A-2: `me`'s Person Words in an Object's Own Tree, the ID Word, `facing` as an Integer, and Two Compiler Footguns

*Decided 2026-12-12.*

- **Status:** Accepted
- **Scope:**
  - **Compiler (`sims-antics`) only:**
    - `v2/lower/tree/receivers.rs`: `TreeLowerer::is_runner_me`.
    - `v2/lower/lvalue.rs`: `me.<person word>` resolves to `my.person[N]` in an object's own
      tree.
    - `v2/lower/cond/operands.rs`: such a word is a cell a comparison reads in place.
    - `v2/opt.rs`: a store that may change the ID word forgets that `stack_obj` is `my.id`.
    - `analysis/rename.rs`: `pack_locals` pins `local[0]` in a frame with no parameters.
  - **Tests:**
    - `tests/integration/v3_4_wave11a2_me_words_facing_id_footguns.rs` (new).
    - A unit test in `v2/opt.rs`.
    - `v3_2_wave6d2b_prep.rs`: one test now states the new rule (section 2.1).
- **Not in scope:** the lift, lint, verify and VM crates, `docs/roadmap.md`, and the corpus.
  Open-pack and both corpus modes (`v115-10d2`) build byte-identical to `main` (`e773b6bf0`).
  `format_v2_source` output on existing code does not change and stays idempotent.
- **Builds on:**
  - `20261211-antics-v3-4-wave10d2-harvest-compiler-unlocks.md` section 3.3: the sites.
  - `20261211-antics-v3-4-wave10e1-engine-words-and-frame-uses.md`: section 2.1 covers
    person word 74, and section 3.2 the Create seed of `local[0]`.
  - `20261125-antics-v2-typed-std.md`: object data words 2, 3 and 11 are read-only.

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `me.<person word>` in an object's own tree | **Kept** (section 2.1). 156 `beh` and 85 `strict` sites build byte-identical. The other 17 per mode are refused: 16 sit in a lifecycle hook, where `self.<word>` is the spelling, and 1 is a bit edit on a strict enum. |
| A writable `id` (object data word 11) | **Dud** (section 3.1). The port's VM refuses a store that changes the word. A latent optimiser bug found on the way is fixed (section 2.2). |
| `facing` (data word 1) as integer `match` patterns and arithmetic | **Dud** for the compiler (section 3.2). Every `match` site already builds byte-identical with `Direction` patterns, so this is lift work. |
| `RunTreeByName` mode 1 with `.args([..])` as a compile error | **Not done** (section 3.3). One corpus file per mode uses it, as the original does. |
| `pack_locals` keeps `local[0]` free across a yield where the tree may be `Main` | **Done** (section 2.3). Byte-neutral: nothing in the corpus or open-pack is packed. |

## 2. Kept

### 2.1 `me`'s person words in an object's own tree

In an object's own tree (no Sim binding, no `context = inherit`, no lifecycle hook), `me` is
whichever object runs the tree's frame. That is the object itself, or a Sim running the tree
as an interaction the lift writes without a `sim` binding. The raw spelling `me.person[N]`
already builds `my.person[N]` there. Until now the named words did not, so 21 `visitor_kind`
and 80 `gender_kind` sites, among others, kept the number.

`me.visitor_kind`, `me.gender_kind`, `me.effect_flags`, `me.age`, `me.priority` and every
other named person word now build the same `my.person[N]` cell. Every rule keeps holding:

- **Trees a lifecycle hook calls:** the capability check (`capabilities.rs`,
  `is_person_field`) already counted a named `me` word as a person cell of the runner. A tree
  a lifecycle hook calls is refused for either spelling. A test covers both.
- **The hooks themselves:** a hook runs on the object, never a Sim. The check exempts a hook's
  own accesses (a residual of the Wave 6C-Types-1 ADR), so the names stay unknown in a hook,
  as before, and a lint test pins this. A person object's hook reads its own words as
  `self.<word>` (Wave 7B-1). The 6 `beh` hook sites tried that way (`effect_flags`,
  `visitor_kind`, an interest) build byte-identical.
- **Strict types:** `gender_kind` stays a `PersonKind`. A bit edit on it is refused as on any
  receiver.
- **A `BCON` table named `me`:** it keeps its meaning (`is_runner_me` excludes it).
- **Comparisons:** a comparison reads the word where it is, as it reads `me.person[N]`.
  Without that, `obj.person[56] == me.job_type` first copied its left side into a local, and
  built other bytes.

**Measurement.** One site per copy of the file was rewritten from `me.person[N]` to the name,
then built and hashed against the unchanged file. "Hook" counts sites in a lifecycle hook,
which are refused:

| Word | `beh` same / hook / other | `strict` same / hook / other |
| --- | --- | --- |
| `gender_kind` | 38 / 2 / 1 bit edit | 36 / 2 / 1 bit edit |
| `effect_flags` | 20 / 4 / 0 | 21 / 4 / 0 |
| `visitor_kind` | 14 / 1 / 0 | 5 / 1 / 0 |
| `pets_outside` | 14 / 1 / 0 | 13 / 1 / 0 |
| 8 interests | 0 / 8 / 0 | 0 / 8 / 0 |
| `job_performance` | 12 / 0 / 0 | 0 / 0 / 0 |
| `tick_count`, `job_level` | 11 + 11 / 0 / 0 | 2 + 0 / 0 / 0 |
| `family` | 7 / 0 / 0 | 2 / 0 / 0 |
| `show_request`, `job_type`, `away_badge`, `suit` | 5 + 4 + 4 + 3 / 0 / 0 | 0 + 0 + 0 + 2 / 0 / 0 |
| 8 others (`censor`, `neighbor_id`, ..) | 13 in all / 0 / 0 | 4 in all / 0 / 0 |
| **Total** | **156 / 16 / 1** | **85 / 16 / 1** |

No site builds other bytes. Before this wave, every `visitor_kind` and `gender_kind` site was
an error in these trees.

**The lint.** The lint trial-builds the names it suggests and keeps a name only when the bytes
match. A compiler that accepts more names could therefore change what `lint --fix` writes. On
the 528 files that hold a `me.person[N]`, `check-corpus` gives the same report before and after
(`beh`: 1,962 warnings in 156 files; `strict`: 1,937 in 179; 0 files `--fix` would change).
The lift does not write the names yet. Words without a name (35, 28, 9, 59, 33 and 4) are
out of scope.

### 2.2 The optimiser forgets `stack_obj == my.id` across a store into the ID word

`drop_dead_stack_obj_stores` drops a `stack_obj := my.id` when `stack_obj` already holds
`my.id`. A store into object data word 11 did not end that fact. Yet scripts do store a
different ID there: they swap their ID around a relationship call and put it back (section
3.1). A later `stack_obj := my.id` then reads the new ID and must stay.

The fact now ends at a store into `<handle>.id`, or into a `<handle>.data[i]` whose index is
11 in any spelling (`11`, `0x0b`) or is no literal. The handle may be the stack object's,
which may be the running object. A raw `scope(..)` store already ended the fact. This is
byte-neutral on the corpus and open-pack, and a unit test covers the spellings, as well as
words 10 and `0x0c`, which keep it.

### 2.3 `#[bhav(packed)]` keeps `local[0]` free across a yield with no parameters

Create New Object Instance with flag 0x02 or 0x10 writes word 0 of the new object's `Main`
frame while the tree waits at its first yield: `param[0]` or, with no parameters, `local[0]`
(`sims-vm` `create.rs`). With neither, the flag faults. The verifier models this
(`Explorer::yield_word`). `pack_locals` runs with no context, so it cannot tell whether a tree
may be `Main`.

It could therefore move a local that is live across a yield into word 0, where Create
overwrites it. It could also shrink a frame with one unnamed local to no word at all. In a
frame with no parameters, `pack_locals` now:

- moves no slot that is live across a node that may yield into word 0;
- keeps slot 0 in place when it is so live, since it may read what Create wrote;
- keeps at least one word when the tree may yield and its frame had one.

"May yield" follows the verifier: a call, or any primitive except Expression and those the
verifier lists as returning their result directly. A frame with a parameter is unchanged, and
so is a tree with no such node. The `sims-antics-lift` packing tests (expression-only trees)
pack as before.

**Tests.** A packed tree holds its second local across a call to a tree that sleeps:

- With no parameters, it keeps 2 locals and the held value in `local[1]`.
- With a parameter, or with no yield between, both locals share `local[0]`.
- A yielding tree whose one local no node names keeps its frame word.

Without the change, the held value moves into `local[0]` and the frame word goes.

## 3. Duds and residuals

### 3.1 A writable `id`

Ten store sites per mode write object data word 11 in the source, and 31 (`beh`) and 28
(`strict`) more read a handle's word 11. The stores genuinely store a different ID: an
identity swap around a relationship call, then a restore, and some set their own ID to the
stack object's.

The original stores into the word like any other (0x452e8b). The port's VM, `memory.rs`
`store`, accepts only an unchanged value in words 2, 3 and 11, and otherwise returns
`Trap::unsupported`: "writing object data word 11 has a native side effect". The typed-std
ADR made `container` (word 2) read-only for this reason, and it names 11 alike. A store
through the name would build code the port refuses at run time, so:

- `id` stays read-only (`self.id` reads the word);
- the raw `unsafe { <handle>.data[11] = .. }` stays the spelling of these stores.

The tests pin both.

### 3.2 `facing` as an integer

- **Patterns:** all 115 `beh` and 54 `strict` `match <handle>.data[1] {` sites already build
  byte-identical as `match <handle>.facing { Direction::<Variant> => .. }`, before and after
  this wave. Integer patterns on `facing` would add a weaker spelling of a form that already
  exists. Writing the typed form is lift work.
- **Relaxing the strict rule:** this would also change the lint's trial fixes, and fail the
  lint's own test that `facing` is a strict enum word.
- **Arithmetic:** the arithmetic sites pass through values that are no `Direction`.
  - `/= 2; *= 2` pairs (39 per mode) snap to a cardinal direction through a quarter-turn
    count.
  - `+= K; %= 8` pairs (14 `beh`, 11 `strict`) turn through values above 7.

  Typing the intermediate as a `Direction` would be unsound. Typed helpers (a turn by `n`
  eighths, a cardinal snap) are a possible follow-up, not done here.

### 3.3 `RunTreeByName` mode 1 with `.args([..])`

Mode 1 (`NamedTreeMode::StackThread`) runs the named tree on the stack object's thread with
the stack object's temps (`sims-vm` `primitives/named_tree.rs`). `.args([..])` stages the
caller's own temps. When the stack object is another object, the callee does not see those
values, so the combination looks like a footgun.

The brief asked to make it a compile error if no corpus file used it. One file per mode does,
in a shared social tree:

```text
RunTreeByName::new(303, 8).on(slot_2).mode(NamedTreeMode::StackThread).args([1]).run();
```

The original writes `temp[0] := 1` before a mode 1 call on another object, so the source is
faithful. Its honest rewrite builds other bytes:

```text
unsafe { temp[0] = 1; }
RunTreeByName::new(303, 8).on(slot_2).mode(NamedTreeMode::StackThread).run();
```

`.args` stages the temp after the cursor switch (`stack_obj := local[2]`), and the explicit
store comes before it. An error would break the byte gate, so the combination still compiles.
Open-pack has no such site. A warning belongs in the lint, which this wave does not touch.

## 4. Gates

- **Byte parity:** `v115-10d2` (`beh` and `strict`) and open-pack build byte-identical to
  `e773b6bf0`: 0 of 38,038 dump lines differ.
- **Formatter:** `format_v2_source` is idempotent on every file, as before.
- **File size:** the largest file is still `v2/lower/mod.rs` at 1,502 lines.
- **Commands:**
  - `cargo +1.99.0 fmt --check`;
  - workspace `clippy --all-targets -D warnings`;
  - both `sims-antics` doc builds;
  - the four `.antics` test suites;
  - open-pack specs (604), verify, and `check-corpus` (its objects clean; the six template
    modules declare no object, as on `main`);
  - `check-corpus` on the 528 corpus files that hold a `me.person[N]`, the same report as on
    `main`;
  - `scripts/check_repository.py --history HEAD`.
