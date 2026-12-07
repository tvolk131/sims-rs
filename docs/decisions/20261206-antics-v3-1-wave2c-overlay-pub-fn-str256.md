# `sims-antics`: `.antics` v3.1 Wave 2C: Asset Overlay, Library Actions, `pub fn` Visibility and Attribute Field Names

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - **Asset overlay** (§1): `overlay.rs` (new), `v2/mod.rs` (`OverlayLoweringGuard`),
    `v2/lower/object/expand.rs` (no stub `Init`/`Main`), `v2/decompile/{model,table,gaps,
    ladder}.rs`, the CLI (`build --overlay`, `lift --v2 --overlay`:
    `bin/sims-antics/{dispatch,lift,lift_v2,batch}.rs`).
  - **Library actions** (§2): `v2/{ast,parser,parser/v3,parser/items}.rs`,
    `v2/lower/object/expand.rs`, `v2/decompile/table.rs`.
  - **`pub fn`** (§3): `v2/visibility.rs` (new), `v2/decompile/public.rs` (new),
    `v2/lint/{decls,linter}.rs` (`dead_code`), `compile.rs` and `v2/mod.rs` (the pack
    check), `arity_catalog.rs` (the install index),
    `v2/parser/{decls,object,v3}.rs`, `v2/lower/{mod,object/resolve,incremental/build}.rs`.
  - **Field names** (§4): `v2/decompile/fields.rs` (new).
- **Tests:** `tests/integration/v3_1_wave2c.rs` (new). §3 moves the expectations of
  `v2_2_lift_polish.rs`, `v2_34_behavioral_polish.rs` and `v2_lift_pilot.rs`: a standalone
  lift writes an uncalled private tree `pub fn`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-1-wave2b-honesty-behavioral-cleanups.md`](20261205-antics-v3-1-wave2b-honesty-behavioral-cleanups.md)
  (Wave 2B).
- **Not touched:**
  - `open-pack/` (the built pack is 73/73 files SHA-identical to `main`'s build after #840; its 300 tests pass);
  - every crate but `sims-antics`;
  - `Cargo.toml`, CI;
  - the verifier's strict and behavioral rules (the overlay changes what a tree is
    compared *against*, not how). One environment check widens (§1): a Run Tree By Name
    node's name is read from whichever text table its operand names.

## 1. Asset overlay

**Problem.** A whole-file proof needs the rebuilt file to give every tree the same
environment as the original: the same definitions, texts, sounds, slots, callback tables
and semi-global link. `.antics` writes behavior. It does not write every word of an object
definition, every language of a text table, or sprites and draw groups. Through v72 most
inconclusive trees (18,525 of 26,206) were inconclusive for this reason alone: the code
matched, the envelope did not.

**Decision.** An *overlay build* (`build <file.antics> --overlay <base.iff> --out
<file.iff>`) compiles the source and places it inside the base IFF's asset envelope.
`lift --v2 --overlay` checks each tree inside the same envelope, so its verdicts hold for
what `build --overlay` writes. The lifted source says so in its header. Each resource has
an owner (`overlay::owner`):

| Owner | Resources | Rule |
|---|---|---|
| Source | private `BHAV`/`TPRP` (4096..=8191), private `BCON` (4096..=4159), `GLOB` | The source's; the base's copies are dropped, because the source decides which trees, tables and link exist. |
| Definition | `TTAB`, `OBJf` | Each source definition is matched to the base's by GUID. The source's table replaces that base definition's table. |
| BaseById | `STR#`, `FWAV`, non-private code | The base's copy of each ID; the source's other IDs are kept. |
| Base | everything else (`OBJD`, `CTSS`, `TTAs`, `SLOT`, art, …) | The base's, in its resource order, with its labels and flags. |

Refinements, each found by the relift:

- **No stub entry points.** Under `OverlayLoweringGuard` the compiler writes no `Init`
  that would only zero attributes and no idle `Main`. The base definition's entry points
  stand.
- **A table that reads the same keeps the base's bytes.** The compiler writes `TTAB`
  version 10 with trailing zero motives trimmed; originals are versions 8/9 with 16
  zero-padded motives. When the source's table *reads* the same as the base's
  (`table_reading`: the clamped version plus each entry with trailing zero motives
  trimmed), the base chunk is kept. Without this, a re-encoded table counted as a changed
  environment and moved proven trees to inconclusive.
- **Callback tables merge** (`merge_callbacks`): the source's nonzero slots over the
  base's table.
- **A source table that declares nothing keeps the base's.** A lift that cannot write a
  table as attributes leaves it to the base.
- **Parameter labels.** A private tree the source builds without a `TPRP` keeps the base's
  `TPRP`. The lift writes no labels that are only the defaults (`param 0`…). A person
  file's labels are part of what character import compares with its template
  (`sims-vm` `caf/`), so dropping them changed the environment of every tree that runs
  shared code.
- **Lift tables come from the source's own build.** `try_table_id`, `try_table_entries`
  and `try_callback_entries` read the source's build (not the overlaid file, which already
  holds the base's tables). Under overlay they also require the overlaid tables to equal
  the original's.
- **A shared table goes to every definition that holds it.** When several source
  definitions name one table ID, each matched base definition gets a copy under its own
  table ID.
- **A base the overlay cannot reproduce is refused** (`check_base`). The overlay writes
  the base's resources as its resource map lists them. The VM (and the lift, which picks a
  tree's last physical chunk) also reads chunks the map leaves out (deleted ones), and of
  two chunks with one ID it keeps the last in file order. A base with either would give the
  overlaid file other code or tables than the original, for example a deleted tree brought
  back to life, or a second definition or slot table dropped. `build --overlay` refuses
  such a base. `lift --overlay` checks that file against a plain build instead, and its
  header says so: "Not checked inside the original's asset envelope".
  Two cases are not refused, because the overlay reproduces them. `XXXX` chunks are free
  space that nothing looks up. A base-owned resource is written by its resource-map key
  (tag, ID and the flags' high byte), so two portraits with one ID that the map keys
  apart are both kept. The first relift with the refusal hit only these two cases, in
  15 files (158 trees), so neither is refused. Code, text, sound, tables and definitions
  are matched by ID, so for them a second variant of an ID is still refused.
- **By-name runs read any table.** The VM reads a Run Tree By Name node's name from the
  text table its operands name, not only `STR#` 303. The environment check that a rebuilt
  file gives each by-name run the same name, and the same tree for that name, now does the
  same.

## 2. Library actions: `#[interaction(.., action = ..)]` on `impl Name`

An interaction whose action is a global or semi-global tree has no `#[bhav] fn` in the
object to carry its attribute. v3.1 puts it on the inherent `impl Name` block:

```rust
extern mod globals {
    #[id(290)] fn greet();
}

#[interaction("Greet", action = globals::greet, guard = Self::can_greet)]
#[interaction("Wave", action = 300)]
impl Thing { /* .. */ }
```

- `action` is an `extern mod` path or a library ID: 256..=4095 (global and semi-global
  trees) or ≥ 8192. A private ID is refused ("is not a library tree"): the tree's own
  `#[interaction]` is the spelling for that.
- `action` on a `#[bhav] fn`'s `#[interaction]` is refused (the tree is the action), as is
  an `#[interaction]` without `action` on an `impl` block, and `#[interaction]` on an
  `impl Object for` block.
- An `extern mod` path is checked against the object's semi-global link as a call is
  ("declares trees of semi-global library … but this object links no library"): a
  semi-global ID names another library's tree in an object linked to another library.
- Entries follow the tree-hosted entries in table order; `index` orders them as before.
- The lift writes such entries on the `impl` line, naming the `extern mod` function when
  the file declares one (`library_path`), else the number. 35 files use it (157 entries).

## 3. `pub fn`

**Language.**

- `pub fn` is allowed on an inherent `impl Name` method and changes no byte.
- `pub` on a method of `impl Object for` is a compile error: hooks are the engine's to run.
- An interaction's, functional's or callback's tree needs no `pub`; its table runs it.

**`dead_code` (warning).** A private `#[bhav] fn` that nothing in the file runs: no call,
guard, variant `init`, `raw` word naming its name or ID (in any integer spelling: `4200`,
`0x1068`), string literal naming its label (a by-name run), or table entry. String
literals are read as the lexer reads them, so a comment that quotes the label runs
nothing. A `label = "…"` value (the tree's own, or a resource's) does not count either.
`#[bcon]` entries are never warned on or pruned. `_name` opts out. There is no fix, since
removing a tree changes the built file.

The rule applies only to an object that declares at least one `pub fn`. A file written
before visibility marks nothing `pub`, and any of its trees may be an entry point that a
test harness or another object runs. Warning on all of them would flag correct legacy
code, including every `open-pack/` object. Declaring one `pub fn` opts the object in. A
standalone lift that marks anything `pub` opts in by construction.

**Pack check.** A pack build (both `compile_pack_dir` and `compile_v2_pack_dir`) refuses
an object whose reachable Run Tree By Name node finds, by the VM's lookup (exact, then
ASCII case-insensitive; `sims-vm` `Program::named_tree`), a tree of *another* pack object
that is not `pub fn`:

> object 'caller' runs tree 4200 ('run_helper') by name "Helper", which finds object
> 'owner''s tree 4200: declare that tree 'pub fn' (a tree another object runs by name is
> part of its interface)

A name no pack object holds (another file's tree, a global's) is not checked.

Two limits, both on the side of more `pub` and fewer errors, never a missed run:

- A node that reads its name from the global file's table (operand bit 0) is not
  checked by the pack: a pack holds no global file. The install index reads the
  install's global file.
- The VM's lookup takes an exact match in the semi-global file before a case-insensitive
  match in the owner file. The index does not model that shadowing. A name that both
  match marks the owner's tree `pub`, which only keeps a tree public that the VM would
  not run.

**Install reachability index** (`v2::visibility::external_trees`, behind
`install-catalog`). This walks the install's global, semi-global and object files. Only
nodes reachable from a tree's entry count (`reachable_nodes`), so an orphaned Run Tree By
Name never makes a tree public. An indexed tree (kind 4) is entered at any node, so all
of its nodes count. Text tables are read in the VM's load order (the language runs, with
the English entry in its place). For each object file it collects the private trees that
code in another file runs, by name or (from a global or semi-global tree running as the
object) by ID. A private tree's by-name run of its own file counts only from another file.
With `--install`, the lift writes exactly those trees `pub fn` (`mark_public`, the last
text pass, kept only when it builds the same bytes). Every other tree stays private, so
`dead_code` reports what the install never runs.

**Standalone lift.** Without `--install` the lift cannot see other files. Each private
tree that nothing in the object runs is written `pub fn`, because another object may run
it. On the 1,191-object relift (`--install`), 2,150 trees in 578 files are `pub fn`.

**Not done: `--prune-dead`.** Removing trees changes the built file, and the overlay
envelope (and `GLOB` callers in other files) would need to agree. It is deferred. `dead_code`
reports the candidates.

## 4. Attribute field names (`STR#` 256)

The lift names each object attribute `attr_N`. Objects that label their attributes in
`STR#` 256 (one entry per slot) now get those names (`fields.rs`):

- strip trailing `[..]` / `(..)` hints and `?`, then snake_case;
- a blank or "unused" label, one starting with a digit, and one longer than
  `MAX_FIELD_NAME` keep `attr_N`;
- a keyword or reserved word, or a name the text already holds, becomes
  `{name}_{slot}` (and `attr_N` if that is taken too);
- the renamed text is kept only when it builds the same bytes. A field name is never in
  the file, so bytecode cannot change.

On the relift, 30 fields in 8 files take label names. Few install objects carry the
table; the service-person files do.

## 5. Results: v72 → v73, 1,191 objects, `--install --overlay`

| Mode | Identical | Equivalent | Inconclusive | Omitted | Different | Proven |
|---|---|---|---|---|---|---|
| v72 strict | 7,299 | 381 | 18,525 | 1 | 0 | 29.3% |
| **v73 strict** | **24,201** | **1,909** | **95** | 1 | **0** | **99.6%** |
| v72 behavioral | 1,128 | 6,552 | 18,525 | 1 | 0 | 29.3% |
| **v73 behavioral** | **2,797** | **23,313** | **95** | 1 | **0** | **99.6%** |

0 failed objects, 0 counterexamples, 0 trees newly unproven (proven → inconclusive), 0
files with fewer identical trees, 0 originals refused as overlay bases, and raw
trees/statements unchanged (strict 1,162 / 14,376; behavioral 4 / 1,329). The three
objects Wave 2B left with behavioral raw statements are now fully proven in both modes.

### 5a. Remaining inconclusive trees (final head)

95 trees in two files, the same in both modes. Both predate this wave.

| Trees | File | Cause |
|---|---|---|
| 85 | a catalog controller object | Its v2 catalog variant shares the primary definition's `OBJf`. The base variant definition has its own `load` callback (slot 2), which the source cannot give a definition that shares the table. 48 trees may run code outside the file, 25 may run callbacks, and 12 call one of those. |
| 10 (+1 omitted) | a service-person file | One tree is a format-0x8001 `BHAV` with 224 arguments, which v2 cannot spell, so it is omitted. Without it, the rebuilt file's tree-name lookup differs, and the 10 trees that run code by name or run callbacks stay unproven. |

Per-file gates on both relifts (1,191 files each): `check`, `fmt --check`, `lint` and
`lint --fix --dry-run` all pass. `lint` warns in 889 (strict) and 793 (behavioral)
files. The new warnings are `dead_code` (1,848 in strict): private trees nothing in the
install runs, which an `--install` lift leaves private (§3). The other warning counts
equal v72's.

Review fixes from one Sol round:

- With regression tests in `v3_1_wave2c.rs`:
  - base refusal (`check_base`), with its two exceptions (§1);
  - the library-action link check (§2);
  - indexed trees in the install index (§3);
  - `dead_code` reading integer spellings and ignoring comments (§3).
- Covered by the relift (no change to its numbers):
  - shared tables;
  - by-name runs from any table;
  - the `TTAs` check reading the source's own build;
  - the VM's text load order in the install index.

## 6. Consequences

- The proof claim now covers what `build --overlay <original>` writes. A plain `build`
  still writes the whole object from the source, as before; the source header says which
  claim it carries.
- `pub fn` is part of an object's interface: a pack refuses a by-name run into a private
  tree, and the install index decides what a lift marks `pub`.
- The `dead_code` opt-in (§3) means legacy files stay warning-free until they declare
  visibility.
