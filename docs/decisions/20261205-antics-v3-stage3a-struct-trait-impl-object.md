# `sims-antics`: `.antics` v3.0 Stage 3A: Objects as Structs, Traits, `impl Object for` and Interaction Attributes

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - The v3.0 item forms (§1–§4):
    - `src/v2/parser/v3.rs` (new) reads `struct`, `impl Default for`, `impl Object for`,
      `impl Trait for`, inherent `impl`, `trait Name: Object`, and the methods carrying
      `#[interaction(..)]` / `#[functional(..)]`. It assembles each object into the v2
      `ObjectDecl` it means and each trait into the v2 `TemplateDecl` it means.
    - The parser plumbing in `parser{,/items,/object,/interactions,/meta,/decls,/state_slots}.rs`.
    - `ast.rs`: `ObjectDecl::type_name`, `TreeDecl::interactions` (`TableEntryDecl`,
      `TableGuard`), `InteractionDecl::method`, `OBJECT_CONSTS`, `CATEGORIES`.
    - `attrs.rs`.
    - `lower/object/expand.rs`: table entries on `#[bhav] fn`s, and interactions that
      share one method's action tree.
    - `lower/{env,schema}.rs`.
    - `fmt.rs`.
  - The migration (§5): `src/v2/migrate.rs` (new), the `v3_items` rule
    (`lint.rs`, `lint/{entry,fixes,decls}.rs`), and `sims-antics lint --fix --v3`
    (`src/bin/sims-antics/{args,commands}.rs`).
  - The lift (§5, §6): `decompile/table.rs` (new; the interaction table as attributes),
    `decompile{,/polish,/ladder}.rs` (the finalize order).
  - Carry-in from Stage 2B §9: moving inline helpers in module signatures (§7). Files:
    `cursor.rs`, `parser.rs` (`parse_v2_for_loading`), `loader.rs`
    (`ResolvedModule::imported_moving_fns`), `lower/incremental/build.rs` and
    `lint/cursor_handle.rs`.
  - Tests:
    - new `tests/integration/v3_stage3a_struct_trait_impl.rs` (20 tests);
    - lift-output assertions whose text changed, in ten existing integration files and
      `decompile/tests/ladder.rs`.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md`](20261205-antics-v3-stage2b-cursor-multiret-extern-abi.md)
  (Stage 2B, whose §9 listed the module-signature carry-in). It keeps the #817 §1 rule:
  each surface cleanup lives once, as a byte-checked `--fix` lint in `v2/lint`, which the
  lifter applies.
- **Not touched:**
  - the verifier's soundness and strictness;
  - every other crate;
  - `docs/roadmap.md`;
  - `open-pack/`, which stays in its v2 spelling and builds SHA-identical files.

Stage 3A is non-breaking for sources. Each v3.0 form is parsed and then desugared into
the v2 declaration it means, so it builds exactly the bytes of that v2 spelling. Every
v2, Stage 1, Stage 2 and Stage 2B source still builds as before. What changes is the
lift's output: both lift modes now write every object in its v3.0 form, with no `object`,
`state`, `template`, `from` or `bitflags` keyword left. Every source, name, GUID and
string in the tests and in this document is synthetic.

## 1. Objects as structs

```rust
struct ProbeShelf {
    items: i16,
    _pad_1: [i16; 2],
    busy: bool,
}

impl Default for ProbeShelf {
    fn default() -> Self {
        Self {
            items: 1,
        }
    }
}

impl Object for ProbeShelf {
    const NAME: &str = "Probe Shelf";
    const GUID: u32 = 0x7E38_0401;
    const PRICE: u16 = 75;
    const CATEGORY: Category = Category::Decorative;
    const DESCRIPTION: &str = "A probe shelf.";

    fn init(&mut self) {
        self.items += 1;
    }
}

impl ProbeShelf {
    const MAX_ITEMS: i16 = 4;
    // trees, helpers, interaction methods, BCON modules, ..
}
```

**Fields and slots.**
- The struct's fields are the object's states, in slot order starting at 0.
- A field named `_..` reserves slots and names nothing. It has type `i16` (one slot) or
  `[i16; K]` (K slots). The lift writes these as `_pad_N`, where `N` is the first slot.
  Padding sits between fields: a trailing one is refused, since it would reserve nothing.
- A field's type is `bool`, `i16`, `ObjectId`, an `enum` or a `#[bitflags] enum`.

**Initial values** say which states `init` writes:
- `impl Default for X { fn default() -> Self { Self { f: v, .. } } }` lists the fields `init`
  writes, with their values. A listed field is a v2 `state f: T = v;`.
- A field not listed is not written, so it starts at zero. It is a v2
  `#[slot(N)] state f: T;`.
- `#[derive(Default)]` writes none. A field of an `enum` type therefore needs an
  `impl Default` value: v2 refuses an enum state at an explicit slot with no initializer,
  because `init` leaves that slot untouched and it may hold a value the enum does not
  declare.
- An object has exactly one of the two.
- The initializers run in the struct's field order, which is slot order.

**`impl Object for X`** holds the catalog metadata and the lifecycle hooks:
- The metadata are associated consts:
  - `NAME` (required), `GUID`, `PRICE`, `DESCRIPTION`;
  - `CATEGORY: Category = Category::Lighting`;
  - `OBJECT_TYPE`, `OBJD_ID`, `TTAB_ID`, `SLOT_ID`, `CTSS_ID`, `DGRP_ID`, `SPR2_ID`,
    `PALT_ID`;
  - `MASTER_ID`, `INTERACTION_GROUP`, `DATA_58`, `ATTRIBUTES`;
  - `SPRITE`, `GRAPHICS: &[Sprite]`, `TILES: &[Tile]`, `SEMI_GLOBAL`;
  - `VARIANTS: &[Variant] = &[Variant { name: "..", guid: .., .. }, ..]`.
  Each const is the v2 meta field of the same name, checked against the type it is
  written with.
- The hooks are `init`, `main`, `load` and the other v2 `impl Object` hooks.
- `#[bhav]` attributes, including `revision`, carry over unchanged.

The struct's name is the object's type identifier, so `Self` and `ProbeShelf::Tuning`
resolve as they did when the type identifier came from the display name. Its other
members go in an inherent `impl X`, and one `impl Trait for X` (§2) may add more. Members
keep their source order across the blocks.

## 2. Traits

```rust
pub trait Toggle: Object {
    const INITIAL_POWER: bool = false;

    fn apply(&mut self, sim: Sim, on: bool) {
        self.power = on;
    }

    #[interaction("Turn On", autonomy = 30, guard = Self::can_turn_on)]
    fn turn_on(&mut self, sim: Sim) {
        self.apply(sim, true);
    }

    fn can_turn_on(&self, sim: Sim) -> bool {
        !self.power
    }
}

impl Toggle for ProbeLamp {
    const INITIAL_POWER: bool = true;
}
```

- `trait T: Object { .. }` is a v2 `template T`, and `impl T for X` replaces `from T`.
- An object implements at most one trait besides `Object`.
- The trait's members are inherited, and the impl may override its consts.
- The template's states are fields of the struct like any other, so the struct names
  every slot the object has.
- A trait holds no catalog metadata, `multi_tile` or `variant`: those belong to the
  object's `impl Object for`.

## 3. Interaction and functional attributes

```rust
impl ProbeBell {
    #[interaction("Ring", id = 4500, guard = Self::can_ring)]
    #[interaction("Ring Loudly", autonomy = 10, guard = Self::can_ring)]
    fn ring(&mut self, sim: Sim) {
        self.rung += 1;
    }

    fn can_ring(&self, sim: Sim) -> bool {
        self.rung < 3
    }

    #[functional(cook, score = 5, guard = Self::can_cook)]
    fn cook(&mut self, sim: Sim) {
        self.heat -= 1;
    }
}
```

**On a plain method.** A plain method with `#[interaction("Label", ..)]` is a v2
`interaction` whose `run` is the method:
- `guard = Self::name` names its guard. The guard is a method of the object returning
  `bool`, read as a guard and not as a helper.
- The keys are the v2 interaction fields: `autonomy`, `attenuation_code`, `attenuation`,
  `flags`, `flags2`, `joining_index`, `advertises = [..]`, `lock = self.field`,
  `id`, `guard_id`.
- Several attributes on one method share its action tree, which the first one builds.
  The table gets one entry per attribute. Repeating the same `id` / `guard_id` on them
  names that one tree, with or without a `lock`. Two methods never share a tree, and a
  method name (interaction, functional or helper) is declared once across all of the
  object's `impl` blocks.
- `#[functional(kind, score = .., guard = Self::..)]` is a v2 `functional`.
- Helper bodies get the same checks as v2 ones, such as a void call as a body's tail
  needing its `;`.

**On a `#[bhav] fn`.** An `#[interaction]` attribute on a `#[bhav] fn` is a table entry
whose action is that tree. This is the form the lift writes:

```rust
#[bhav(id = 4600)]
#[interaction("Write", guard = Self::can_use, index = 1, flags = 0x4)]
fn write(&mut self, sim: Sim) -> bool { .. }

#[bhav(id = 4601)]
#[interaction("Read", guard = 265, index = 0, advertises = [fun +20])]
fn read(&mut self, sim: Sim) -> bool { .. }
```

- The guard is either a `#[bhav] fn` of the object (`guard = Self::name`) or a tree
  outside its private range, by number (`guard = N`).
- `index = N` gives the entry's place in the table. Either every entry has an index (each
  number once) or none does, in which case the entries keep source order.
- `id` and `guard_id` are refused here, because the tree's own id is the action.
- A numeric guard in the object's private range (4096–8191) is refused: a tree of the
  object is named by its method.
- An object writes its table in one form: interaction methods or entries on `#[bhav] fn`s,
  not both (their places in the table would interleave unpredictably).

**Misuse** is refused with the v3 spelling in the message. Examples:
- `'#[functional]' goes on a plain method, not a '#[bhav] fn'`;
- `'guard = Self::x' names no method of 'X'`;
- `a guard method returns 'bool': '-> bool'`;
- `'struct X' needs its initial values: '#[derive(Default)]' (every field starts at zero) or 'impl Default for X'`.

## 4. Naming

- **Bit flags.** `#[bitflags] enum Mode { Lit = 1, Warm = 2 }` is a v2
  `bitflags Mode { .. }`: the same item, with the same `Mode::Lit | Mode::Warm` values.
- **Constants** are SCREAMING_SNAKE. The migration renames each const, together with its
  uses in code and in `raw { }` blocks (a BCON table's `Table.NAME`), wherever the name
  surely means the const. Two cases keep the old name:
  - a const whose name is also spelled as a field, method, binding, key or attribute
    argument;
  - a const whose new name is already taken;
  - two consts whose new names coincide (`fooBar` and `foo_bar`).

  Inside `raw { }` blocks, comments and strings are left as written. A const also keeps its
  name when a raw block already spells the new name (its own `const TUNE`, which the
  renamed reference would then mean), or reads the old one as a table field
  (`values.limit`, where `values` is no const table the rename sees).

  A single-file migration also keeps the names of the file's `pub` consts, including
  those in a `pub mod` or `pub extern mod`, which other files may use. The lifted output has no lowercase const left (§8).
- **Kept as they are:** `defer { }`, `with lock`, and `?` on a `-> bool` call.

## 5. The migration: `v3_items` and `lint --fix --v3`

Per the #817 §1 rule, the rewrite lives once, as the `v3_items` rule's fix in
`src/v2/migrate.rs`:
- `sims-antics lint --fix --v3` applies it to hand-written sources.
- The lift applies it as its last pass, after `quarantine_registers` and the table pass
  (§6), before the final compile.

**How it rewrites:**
- The rewrite is textual over a token range. Each `object` becomes struct + Default +
  `impl Object for` + `impl [T for] X`, and each `template` becomes a `trait`.
- Each `bitflags` becomes a `#[bitflags] enum`.
- Each `interaction` / `functional` becomes a method, and its guard becomes a guard
  method. Method names are snake_case labels, made fresh against the object's own names
  (`stock`, then `stock_2`, ..).
- `variant` blocks become `VARIANTS`, and `multi_tile` becomes `MASTER_ID` / `TILES`.
- An object's nested `enum` / `bitflags` become file items when nothing else in the file
  could see another type of that name.

**Comments** move with the member they lead. A trailing comment stays on its field's line,
and the comments after the last member stay at the end of the body. If any comment would
be lost or moved to another file, the migration refuses: it compares the multiset of each
file's comments before and after.

**Offered only where the bytes match.** The migration runs only where every file builds
the same bytes.

**What it refuses.** In each case it says why and leaves the file in its v2 form:
- a template's `multi_tile` or `variant`;
- a state of an `enum` or `bitflags` type with no `#[slot]` and no initial value
  (v2 writes zero there, and the struct form has no zero spelling of a named type);
- states initialized out of slot order;
- a `pub template` in a single-file migration (other files' objects hold its states;
  `migrate_v3_pack` migrates a pack together);
- a template state from another file whose type, or initial value other than a literal or
  one of the template's own consts, is named in that file (the importer's struct would
  name its own);
- a state whose name starts with `_` (a struct field so named is padding);
- a template helper named like a lifecycle hook (`fn load`, ..), which a trait would read
  as its hook;
- a template with states that no object in the migrated files derives from (a trait has
  no fields to keep them);
- a comment it would lose.

The lint and the lift check the migrated pack's bytes; `migrate_v3_pack` itself relies on
these refusals.

`lint --fix --v3` reports the reason as a `v3_items` warning, including when another
fix rewrote the same file in that run. Under `--dry-run`, the warning points at the file
on disk, not at the text the other fixes would write. A migration whose bytes differ is
reported the same way (`its v3.0 form builds other bytes`), with no fix payload under
`--json`. A file with no object has nothing of its own to build, so its byte check cannot
run, and the warning says so (`it holds no object`).

A comment trailing an interaction's or functional's block stays on its method's last
line.

## 6. The lift's interaction table as attributes

Before Stage 3A, the lift listed the interaction table in a comment
(`// Interactions (TTAB), kept by ID:`). The table pass (`decompile/table.rs`) writes it as
`#[interaction(..)]` attributes on the action trees instead:
- Each entry goes on its action tree's line. Fields at their defaults are left out.
- Motives are spelled by name (`advertises = [comfort +40]`).
- Each label is its US English text. Most objects' label tables are localized (866 of the
  1,191 hold other languages too). The attributes carry one label each, so the file says
  what it leaves out in a header comment:
  `// The interaction labels are US English: the original table also holds N other language(s).`
  The TTAB comment the attributes replace kept less: its file built no table at all, and
  the comment listed only the US English labels.
- The guard is `Self::name` for a member tree, or `guard = N` for a tree outside the
  object's range.
- `index = N` is written only when the file's order of the trees is not the table's
  order.
- An object with several tables (catalog entries that share one) is written when every
  table reads the same. The pass tries each table ID in turn, and `TTAB_ID` names the one
  it keeps.

**Acceptance.** An attempt is kept only where:
- every tree, sound, callback, string and other resource builds as before;
- a definition changes only toward the original's, which is typically its table ID;
- the table the file builds reads as the original's: each entry's action, guard, flags,
  autonomy, attenuation, joining index, motives, US English label and string index. The
  string index is also the entry's menu ID, which other entries' joining index names.

The comment stays where the pass cannot write the table:
- an action tree that is no member of the object (a global's or semi-global's);
- an entry whose label index has no string (the comment's `#N`);
- an attenuation that is not a finite float;
- an entry whose guard is an unnamed tree in the object's private range;
- several tables that differ in any field or label (the comment groups tables by label,
  action, guard and autonomy only);
- an attempt that does not build the same.

## 7. Carry-in: moving helpers in module signatures (Stage 2B §9)

Stage 2B's cursor desugar looked through only the file's own inline helpers. Now:
- **Exported facts.** Each loaded module records its `pub` inline helpers that may move
  the cursor (`LoadedModuleData::moving_fns`, computed after its own desugar), and, for
  each `pub` template or trait, its helpers that may (`template_moving_fns`).
- **Imports.** An importer seeds `CursorParams::moving_fns` with them, through `use`
  names, aliases and globs, and with the moving helpers of each template or trait it
  imports. A name is bound once, in Rust's order: a local item or an explicit `use` name
  first, then globs in order, each glob binding only names nothing earlier bound.
- **Desugar order.** The loader loads a module's imports before it desugars the module's
  handles (`parse_v2_for_loading`, then `cursor::desugar_file(file, &imported)`), so a
  handle used across a call of an imported moving helper is saved around it.
- **Incremental trials** reuse the base's imported set
  (`ResolvedModule::imported_moving_fns`). A trial whose tree carries an `#[interaction]`
  attribute (found by token, however it is spaced) falls back to the full build, because
  the attribute builds the table, not the tree.
- **Single-file lints** (`cursor_handle`) cannot resolve imports, so they are
  conservative (`params_in_unresolved_source`):
  - every name a file imports from a module other than `std` counts as a helper that may
    move the cursor;
  - a glob import from such a module makes the lint propose nothing in that file.
- **`std`** has no moving helper, and a test pins that.

## 8. Verification

**v68 relift** (`--release`, 1,191 objects, `cache/track8/v68/r5_{beh,strict}`, compared
against `cache/track8/v67/r3_{beh,strict}`):

| | v67 behavioral | v68 behavioral | v67 strict | v68 strict |
| --- | --- | --- | --- | --- |
| identical / equivalent / inconclusive | 1,153 / 6,393 / 18,659 | 1,153 / 6,393 / 18,659 | 4,814 / 2,732 / 18,659 | 4,814 / 2,732 / 18,659 |
| omitted / different | 1 / 0 | 1 / 0 | 1 / 0 | 1 / 0 |
| wall time | 4:30 | 4:34 | 4:09 | 4:17 |

- **Verdicts.** 0 per-tree verdict changes in either mode and 0 different.
- **`raw {` regressions:** 0 (`raw_up == 0` in both modes).
- **Wall time.** Within a few percent of v67 (4:30 → 4:34 behavioral, 4:09 → 4:17 strict),
  which pays for the table pass's attempts and the migration's whole-file build check.

**Census** (1,191 objects per mode):

| | v67 behavioral | v68 behavioral | v68 strict |
| --- | ---: | ---: | ---: |
| files with a legacy `object` / `state` / `template` / `from` / `bitflags` | 1,191 | 0 | 0 |
| `state` declarations | 3,906 | 0 | 0 |
| `struct` + `impl Object for` | 0 | 1,191 | 1,191 |
| `#[derive(Default)]` / `impl Default` | 0 / 0 | 1,191 / 0 | 1,191 / 0 |
| padding fields (`_pad_N`) | — | 678 | 675 |
| lowercase consts | 45,127 | 0 | 0 |
| SCREAMING_SNAKE consts | 1,059 | 50,857 | 50,981 |
| files with `#[interaction]` attributes | 0 | 272 | 272 |
| `#[interaction]` attributes (of which several on one tree) | 0 | 1,010 (21) | 1,010 (21) |
| files keeping the TTAB comment | 744 | 472 | 472 |
| `#[functional]` / `#[bitflags] enum` / `trait` | 0 | 0 | 0 |

- **Menu IDs.** Before round 2's fix (§9), 363 files carried 2,236 attributes. The 91
  files whose tables give entries menu IDs out of entry order now keep the comment
  (§10).
- **Gaps.** No lifted object has a functional, bit-flag type or template: the lift writes
  each object on its own with its states as `i16` / `bool` fields. Those forms are
  exercised by the tests and by the open pack's migration (below).
- **Every lifted struct uses `#[derive(Default)]`.** The lift pins every state to its
  slot and writes initial values in `init`, so no field has an initializer.
- **Gates.** `fmt --check` and `check` pass 1,191/1,191 in each mode, with 0 gated lint
  findings and 0 `lint --fix --dry-run` changes in either mode.
- **Open pack.**
  - 65/65 files are SHA-identical to v58 (`cache/track8/v58/pack_g.sha`), the 7 gates
    are clean, and its tests pass 156/156.
  - `open_pack_migrates_to_the_same_bytes` migrates the whole pack with `migrate_v3_pack`
    into a scratch copy. It checks four things:
    - no migrated source keeps a legacy item;
    - every migrated source is already formatted;
    - migrating again changes nothing;
    - the migrated pack builds every object's IFF, the FAR and the sound bank byte for
      byte.

    The pack on disk keeps its v2 spelling.
- **Invariants.** `Saved::FORMAT`, `PROTOCOL_VERSION` and `ALBUM_FORMAT` are unchanged, and
  `crates/sims-game/tests/ratchet.txt` is untouched (no crate but `sims-antics` changes).
- **Toolchain.**
  - `cargo fmt --all -- --check`;
  - `cargo clippy --release --workspace --all-targets -- -D warnings`;
  - `sims-antics` `--no-default-features` check and clippy;
  - the five CI rustdoc builds with `RUSTDOCFLAGS="-D warnings"`;
  - `cargo test --release -p sims-antics`;
  - `scripts/check_repository.py --history HEAD`: 0 violations.

**Before and after** (synthetic). The v2 source:

```rust
bitflags Mode {
    Lit = 1,
    Busy = 2,
}

object "Probe Shelf" {
    guid: 0x7E38_0401;
    price: 75;
    category: decorative;
    description: "A probe shelf.";

    const max_items: i16 = 4;
    state items: i16 = 1;
    #[slot(3)] state busy: bool;

    #[bhav(id = 4096)]
    fn stock(&mut self, sim: Sim) -> bool {
        if self.items < max_items {
            self.items += 1;
        }
        true
    }

    interaction "Stock" {
        autonomy: 40,
        advertises: [fun +20],
        guard(&self, sim) => self.items < max_items,
        run(&mut self, sim) {
            self.stock(sim);
        }
    }
}
```

`sims-antics lint --fix --v3` writes the following, and it builds the same bytes:

```rust
#[bitflags]
enum Mode {
    Lit = 1,
    Busy = 2,
}

struct ProbeShelf {
    items: i16,
    _pad_1: [i16; 2],
    busy: bool,
}

impl Default for ProbeShelf {
    fn default() -> Self {
        Self {
            items: 1,
        }
    }
}

impl Object for ProbeShelf {
    const NAME: &str = "Probe Shelf";
    const GUID: u32 = 0x7E38_0401;
    const PRICE: u16 = 75;
    const CATEGORY: Category = Category::Decorative;
    const DESCRIPTION: &str = "A probe shelf.";
}

impl ProbeShelf {
    const MAX_ITEMS: i16 = 4;

    #[bhav(id = 4096)]
    fn stock(&mut self, sim: Sim) {
        if self.items < MAX_ITEMS {
            self.items += 1;
        }
    }

    #[interaction("Stock", autonomy = 40, advertises = [fun +20], guard = Self::can_stock)]
    fn stock_2(&mut self, sim: Sim) {
        self.stock(sim);
    }

    fn can_stock(&self, sim: Sim) -> bool {
        self.items < MAX_ITEMS
    }
}
```

In this example, `prefer_void_fn` also applied its fix (`stock` returned `true` on every
exit). A lifted object has the same shape: a `#[derive(Default)]` struct of `attr_N` /
`_pad_N` fields, the catalog consts in `impl Object for` with its `#[bhav]` hooks, and
its trees in `impl X`, each action tree carrying its table entries.

## 9. Review fixes

**Round 1** (independent review, 12 bugs and 1 risk, each reproduced). Every fix has a
regression test.

1. **Two methods sharing an action.** Interactions were grouped by method name, so two
   `impl` blocks' methods of one name shared a tree. Grouping is now by the method's
   declaration, and a method name is refused when it is declared twice.
2. **Cross-file template states.** `migrate_v3_pack` spelled an imported template's
   `state mode: Mode = Mode::Idle` in the importer, where `Mode` could name the
   importer's own enum. Such a state is now refused (§5).
3. **Incremental table edits.** A trial saw an `#[interaction]` edit on a `#[bhav] fn` as
   the base. Such a trial now falls back.
4. **Localized labels.** The table pass compared only the US English labels, and the
   other languages went unmentioned. Declining such tables was tried (r3) and dropped:
   866 of the 1,191 objects have one, attribute files fell from 363 to 10, and the
   comment form they fell back to builds no table and keeps only US English labels. The
   lift now writes the attributes and a header comment counting the languages left out
   (§6).
5. **Refused fixes under `--json`.** A migration the byte check refused still carried its
   fix payload. It is now reported with no fix and the reason (§5).
6. **Shadowed globs.** A glob's moving helper was counted even when another `use` bound
   the name explicitly to a calm helper (§7).
7. **Padding.** A v2 state named `_x` became padding, and a trailing padding field was
   accepted and ignored. Both are now refused (§1, §5).
8. **Comments in `raw { }`.** Const renames reached comments inside raw blocks. Comments
   and strings there are now skipped (§4).
9. **Hook-named helpers.** A template helper `fn load` became the trait's hook. It is now
   refused (§5).
10. **Colliding consts.** `fooBar` and `foo_bar` were both renamed `FOO_BAR`. Both now
    keep their names (§4).
11. **Mixed table forms.** Interaction methods and entries on `#[bhav] fn`s in one object
    interleaved unpredictably. Mixing them is now refused (§3).
12. **Pins.** The same `id` / `guard_id` repeated on one method's attributes was refused
    as a duplicate; it now names the one tree. A numeric guard in the private range was
    accepted; it is now refused (§3), and the table pass no longer writes one (§6).
13. **Risk: an enum field under `#[derive(Default)]`** is refused by v2's explicit-slot
    check. This is documented (§1) rather than changed: the check keeps undeclared values
    out of enum states.

**Round 2** (a fresh independent review, 14 findings, each reproduced on a synthetic
fixture). Every fix has a regression test.

1. **Menu IDs.** The table pass's acceptance ignored each entry's string index, which is
   also its menu ID. It is now compared (§6). The 91 lifted files whose menu IDs are out
   of entry order keep the TTAB comment (§8, §10).
2. **Raw capture.** A renamed const could become a name a raw block declares itself. Such
   a const keeps its name (§4).
3. **Trait helpers.** An imported trait's helper that moves the cursor was not counted
   for the objects implementing it. Modules now export them (§7).
4. **Exported tables.** A single-file migration renamed a `pub extern mod`'s consts,
   which importers name. They keep their names (§4).
5. **Spaced attributes.** `#[ interaction(..)]` slipped past the incremental check. The
   check now reads tokens (§7).
6. **Glob order.** A later glob's moving helper stood for an earlier glob's calm one. The
   first binding wins (§7).
7. **Pins with a lock.** Repeated pins on one method with a `lock` were refused as
   duplicates. They now name its one guard tree (§3).
8. **Functional names.** Two functional methods of one name were accepted. They are now
   refused like any duplicate method (§3).
9. **Helper tails.** Deferred v3 helper bodies skipped the missing-`;` check. It now runs
   after them (§3).
10. **Raw table fields.** A raw block's lowercase `values.limit` broke when `limit` was
    renamed. Such a const keeps its name (§4).
11. **Underived templates.** A template's states were dropped when no object derived from
    it. Such a template is now refused (§5).
12. **Trailing comments.** A comment after an interaction's block moved to the next
    method. It stays on its own (§5).
13. **Dry-run lines.** Under `--dry-run`, a `v3_items` refusal pointed at a line of the
    fixed text. It now points at the file on disk (§5).
14. **Libraries.** A file with no object was refused as building other bytes. The warning
    now says its byte check cannot run (§5).

## 10. Limits and Stage 3B

- **TTAB comments.** 472 lifted files keep the TTAB comment (§6):
  - In 167, an entry runs a tree that is not a member of the object, which a member
    attribute cannot carry.
  - Most of 214 more hold several tables that differ. In 151 of them the comment
    shows the difference; the rest differ only in fields the comment leaves out.
  - The remainder have an entry whose label index has no string, or a non-finite
    attenuation.
  - In 91, the table gives entries menu IDs (string indices) out of entry order. The
    compiler numbers an entry's menu ID by its place, so neither v2 nor v3 can spell
    these tables.

  A file-level spelling for these tables, and a key for an entry's menu ID, are left for
  Stage 3B.
- **Attenuation floats** are written as their shortest round-tripping decimal. The lexer
  has no exponent form, so a junk word that reads as a huge float is spelled out in full.
- **Named-type states with no initial value** keep their v2 form (§5). No lifted object
  has one.
- **Error order.** A module's imports now load before its own cursor desugar (§7), so a
  file with both a bad `use` and a bad handle reports the `use` first.
- **Single-file `cursor_handle`** proposes nothing in a file whose imports it cannot
  resolve (§7). The lift's files import only `std`, whose moving set is empty.
- **Stage 3B** follows the roadmap: typed primitive signatures and object loops for the
  remaining cursor spellings, and `--deny-raw-registers` by default.
