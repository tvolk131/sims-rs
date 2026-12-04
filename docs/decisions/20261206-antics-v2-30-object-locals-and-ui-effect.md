# `sims-antics`: Handle Locals, a UI Effect Builder, and the Padded Idle Notice

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - Lifter:
    - A local that only ever holds a handle for a type test is declared `ObjectId`, so the
      test is spelled `slot_N.is_type(guid)` (`type_test_locals`,
      `src/v2/decompile/walk.rs`; `Translator::type_test_object`,
      `src/v2/decompile/exprs.rs`). A new ladder step, `Plan::keep_i16_locals`
      (`src/v2/decompile/plan.rs`), gives a tree back its `i16` locals when the `ObjectId`
      declaration is what fails.
    - The UI Effect node is spelled as the new `UiEffect` builder (`Translator::prim_stmt`).
    - The padded idle notice (`notify_idle() pad 0xff`) is spelled `notify_out_of_idle()`
      in a tree that has dropped its extras (`src/v2/decompile/builtin_calls.rs`).
  - Compiler: the `UiEffect` builder (`format_ui_effect_builder`,
    `src/v2/lower/builders/effects.rs`), registered as a builder noun that reads no temp
    implicitly. It is a statement only (`ui_effect_is_a_statement`,
    `src/v2/lower/builders/dispatch.rs`).
  - Tests: `tests/integration/v2_30_raw_reduction.rs`, and a unit test for the idle notice
    in a tree without its extras (`src/v2/decompile/tests/branches.rs`). One v2.6 test that held a local is
    never an `.is_type` receiver now holds the new spelling
    (`a_handle_local_is_an_is_type_receiver`, `tests/integration/v2_6_lift_finale.rs`).
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v2-29-restore-budget-and-raw-reduction.md`](20261205-antics-v2-29-restore-budget-and-raw-reduction.md)
  (v2.29, #771).
- **Not touched:** the lints, the verifier, every other crate, `open-pack/` and
  `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Profile of the v56 behavioral raw

v56 left 2,135 `raw { }` blocks (2,305 raw statements) in the 1,191 behavioral lifts. A
profiling build logged every lift-ladder step: the failure that caused it, the tree, and
the step taken. Its verdicts and output were the same as v56's. Each raw block was joined
to the first ladder event of its tree:

| First ladder event of the block's tree | Trees | Blocks |
| --- | --- | --- |
| `.air` build: "tree declares N locals but requires at least M" | 422 | 874 |
| none (the tree never stepped down) | | 958 |
| `check` failure: a loop the verifier cannot bound, or more than 4,096 paths | | 141 |
| `.air` build: the tree passes the 251-instruction limit | 5 | 66 |
| other | | 96 |

**The locals rung.** The 874 blocks come from one chain. The lift names a tree's locals
(`grow_locals`), the build is unproven for a verifier limit, and pass 1 then fixes the
locals and steps the tree down. The root is the verifier's cut-point bisimulation, which
matches a fault path only at the same node. That is a soundness design point, and this
change leaves it alone (§6).

**Trees that never stepped down.** These 958 blocks hold nodes that have no v2 spelling
in their shape. The largest groups, by the ladder profile:

| Node | Blocks |
| --- | --- |
| `ui_effect(mode, target, flags)` | 53 |
| `op 0x2c` / `op 0x0002` | 48 |
| `set_to_next` with a GUID | 31 |
| a flag test | 28 |
| `push_interaction` | 26 |

Most of the rest are `call`s of a tree in another context, in temps or args form.

**Nodes v2 could already build, or nearly.** Over all 2,135 blocks, whatever the ladder did:

| Block holds | Blocks |
| --- | --- |
| a `call` | 782 |
| `notify_idle() pad 0xff` | 68 |
| `ui_effect(..)` | 58 |
| a type test of a local, `test_object_type(guid, local[N])` | 43 |
| a headline with a local byte, `set_headline(.., local: N)` | 34 |

(A block can hold more than one.) The compiler refuses the cross-context `call` by design
(v2.29 §6). This change takes the next three. The headline's local is left for later (§6).

## 2. Handle locals

`.is_type` takes an object handle. v56 spelled the type test only on the stack object, the
running object's ID word, a Sim's container word and a slot, and kept a test of a local
raw, since an `i16` local is not a handle. Many trees keep a handle in a local, though:
they copy the stack object into a local, walk other objects, and test the kept one.

Now a local is declared `ObjectId` when a type test reads it and nothing in the tree uses
it as a number. A local is a number when any of these uses it:
- an assignment other than `=` (`+=`, `*=` and the rest);
- a flag test, or a counting compare (`IncLt`, `DecGt`);
- a padded expression with any operator but `=` and the plain compares;
- a primitive that names it by number in a field only an `i16` local fills
  (`prim_local_indices`), for instance an animation's event local or a headline's local.
  Relationship's and Set To Next's `local:` and Push Interaction's icon and object also take
  a handle, so they leave it a handle.

Each test is per local, so one numeric local leaves the tree's other handle locals handles.
v2 already builds an `ObjectId` local with the same bytes as an `i16` one: the declaration
only changes what the source may say about it. The tree's type tests of that local are then
`slot_N.is_type(guid)`, and the rest of the tree reads and writes it as before:

```rust
let slot_0: ObjectId = stack_obj;
...
if slot_0.is_type(GUID_7E300002) {
```

A use the scan does not see can still refuse an `ObjectId` local. When a build fails on
such a line, or a tree fails for a reason the ladder cannot pin, `keep_i16_locals` gives that tree back its
`i16` locals before any other step. A tree that keeps them stays exactly as it was in v56.
Pass 1 tries the same step last, after every other way of fixing a tree's locals.

Only named locals qualify (`slot_N` below the tree's named count), and only outside a
`for` loop over the stack object, as before (v2.29 §3). A tree that went back to `i16`
locals counts as stepped down when an `inherit` tree weighs its callers
(`caller_degraded`), as every other per-tree step does.

## 3. The `UiEffect` builder

The UI Effect node (opcode 34) highlights a part of the interface. Its operands are a mode,
a target cell and a flag byte:

- mode 0 is a button, and reads the target twice;
- mode 1 is a portrait;
- mode 2 is a relationship;
- a mode of 3 or more does nothing;
- flag bit 0 is the highlight; bytes 5 to 7 are unread;
- the node always takes its true exit.

v2 had no form for it. The builder is:

```rust
UiEffect::button(slot_0).run();
UiEffect::portrait(stack_obj).highlight().run();
UiEffect::relationship(self.attr_6).run();
```

- The constructor is the mode: `button` (0), `portrait` (1) or `relationship` (2). Each
  takes one target.
- `.highlight()` sets flag bit 0. It also takes a constant `bool`.
- `.run()` ends the chain and takes no argument. The node always takes its true exit, so
  the builder is a statement only: as a condition or a value it is an error.
- The target is any cell an `i16` or an object handle can be read from. It is lowered as a
  value, so the node reads it through its own operand, as the original does.

The builder lowers to the same `ui_effect(mode, target, flags)` node the raw form writes.
The lift spells a node only with mode 0 to 2 and flags 0 or 1, from wave 3 on, and only
with a target in the running object's or the stack object's attributes or data, a literal,
a temp, a parameter, a local or the stack object, outside a `for` loop over the stack
object. Any other node stays raw.

## 4. The padded idle notice

`notify_out_of_idle()` builds `notify_idle() pad 0xff`. v56 spelled the padded node only
while the tree kept its extras, so a tree that dropped them kept it raw. It is now spelled
in any tree, since the statement builds those bytes on its own.

## 5. Results: v57 relift (1,191 objects, `cache/track8/v57`)

Both modes were relifted from the final binary into `beh` and `strict` and compared with
v56 (`cache/track8/v56/{beh,strict}`). The final relift is byte-identical to the relifts
made before each review round's fixes (`e_beh`/`e_strict` before round 1, `f_beh`/`f_strict`
before round 2):

| | Behavioral | Strict |
| --- | --- | --- |
| `raw { }` blocks | 2,135 → **1,990** | 12,599 → 12,474 |
| raw statements | 2,305 → 2,147 | 15,881 → 15,717 |
| objects with fewer / more raw statements | 66 / **0** | 66 / **0** |
| verdict changes | 0 | 0 |
| `Different` verdicts | 0 | 0 |
| gated lints / `lint --fix --dry-run` fixes | 0 / 0 | 0 / 0 |
| `fmt --check` and `check` | 1,191 / 1,191 | 1,191 / 1,191 |

**Lift time.** Each mode was lifted with 12 jobs on the same machine. CPU time is the
steadier measure, since wall-clock time depends on what else the machine runs:

| | v56 CPU (user) | v57 CPU (user), 3 runs | v57 wall-clock, 3 runs |
| --- | --- | --- | --- |
| Behavioral | 1,922–2,039 s over 4 runs | 1,941 s, 2,042 s, 2,037 s | 6:11, 3:53, 5:33 (v56 6:11–8:22) |
| Strict | 1,955–2,003 s over 3 runs | 1,939 s, 1,940 s, 1,983 s | 4:17, 6:38, 5:35 (v56 3:47–9:12) |

Both are within v56's spread, but for one behavioral run 3 s over v56's highest, which is
within run-to-run variation.

**Compatibility**
- **Bytes.** The only compiler change is the new `UiEffect` builder, so every existing source
  builds as before. The open pack builds 65/65 files SHA-identical to v56
  (`cache/track8/v56/pack.sha`). Its `check`, `fmt --check`, `lint --deny-warnings`,
  `lint --fix --dry-run` and `verify` gates are clean, and its tests pass 156/156.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged.

## 6. Later

- **Fault paths in the verifier.** 874 blocks sit in trees whose locals rung steps down
  because a fault path matches only at the same node. Matching a fault at an equivalent
  node would let those trees keep their names.
- **The instruction limit.** 5 trees pass 251 instructions once spelled. Splitting such a
  tree needs a helper tree, which the lift does not make.
- **Cross-context `call`** (v2.29 §6), **`op N`**, **`set_to_next` with a GUID** and the
  remaining flag tests need compiler or language work.
- **A headline's local byte.** The `Headline` builder's `.local(x)` builds it, and a draft
  of this change spelled it (about 25 behavioral blocks). In one strict lift, though,
  spelling both headlines of a Sim tree let the tree merge them into a `const` select and
  lose its last raw block. The build of that tree then saves the stack object on entry,
  needs one more local than it declares, and steps down to wave 1, so the object gained
  4 raw statements. The draft was dropped. Spelling the byte again needs the locals rung
  to try keeping the headline raw before it drops a wave.
- **`stop_all_sounds(true) pad 0xff`** has no v2 form that builds its padding.
- **`manual_raw_has_builtin`** does not suggest `UiEffect`: its operand check reads only
  literals, and the UI Effect target is a cell.
