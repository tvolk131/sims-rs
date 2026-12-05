# `sims-antics`: `.antics` v3.0 Stage 2: Frame Allocators, Temp Promotion and the Raw-Register Quarantine

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - Allocators (D1):
    - the `packed` live-range local allocator: `.air` header `packed: true`
      (`src/ast.rs`, `src/parser/items.rs`, `src/lower/tree.rs`), v2 `#[bhav(packed)]`
      (`src/v2/{ast,attrs}.rs`, `src/v2/lower/{trees,tree,mod}.rs`,
      `src/v2/mir/{pipeline,frame}.rs`), packed by `verify::pack_locals`
      (`src/verify/rename.rs`);
    - verifier-checked `#[slot(N)]` pin drops in behavioral lifts
      (`src/v2/decompile/unpin.rs`, new; `compile.rs`: `rebuild_equivalent`; `idioms.rs`:
      `behavioral_fixes_in` with the relative proof; `ladder.rs`).
  - The raw-register quarantine (D3a): `unsafe { }` blocks (`src/v2/ast.rs`,
    `src/v2/parser/{stmts,loops}.rs`, `src/v2/lower/stmt/dispatch.rs`, the shape checks
    in `src/v2/lower/stack.rs` and `src/v2/lower/cond/last_result.rs`); lints
    `raw_register`, `unused_unsafe` and the lift's `quarantine_raw_registers`
    (`src/v2/lint/quarantine.rs`, new; `lint.rs`, `lint/{entry,linter,walk,unused,prefer_std}.rs`);
    `Model::quarantine_registers` (`src/v2/decompile/polish.rs`, `ladder.rs`);
    `sims-antics lint --deny-raw-registers` (`src/bin/sims-antics/`).
  - Stage 1 follow-ups: incremental trials for files with contexts (D3b,
    `src/v2/lower/incremental{,/trial,/tests}.rs`, `object/expand.rs`) and the exact
    raw-opcode capability check (D3c, `src/v2/lower/capabilities.rs`,
    `src/verify/{frames.rs,verify.rs}`).
  - Tests: new `tests/integration/v3_stage2_allocators_and_quarantine.rs` (23 tests) and
    `incremental/tests.rs`; updated: the purity-rule list and two lift tests that now read
    through `unsafe { }` (§7).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261204-antics-v3-stage1-explicit-contexts-and-range-match.md`](20261204-antics-v3-stage1-explicit-contexts-and-range-match.md)
  (Stage 1, #827). It keeps the #817 §1 rule: each surface cleanup lives once, as a
  byte-checked `--fix` lint in `v2/lint`, which the lifter applies.
- **Not touched:**
  - the verifier's soundness and strictness, and the lift's checks (pin drops and
    quarantine are kept only where those checks pass);
  - every other crate, `docs/roadmap.md` and `open-pack/`.

Stage 2 is non-breaking. It adds spellings (`unsafe { }`, `#[bhav(packed)]`) and lift
passes, and v2.37 and Stage 1 source builds the same bytes. The strict lift's output is
byte-identical to v65's. Every source, name, GUID and string in the tests and in this
document is synthetic.

## 1. The `unsafe { }` quarantine (D3a)

**Before.** A lifted tree named the engine's raw storage anywhere: `temp[N]`, `local[N]`,
`param[N]`, `stack_obj`, `.person[N]`, `.data[N]`. `direct_temp_access` and
`raw_stack_obj` reported some of them, outside `raw { }` only, and nothing marked which
statements depended on a register.

**Now.** A statement list may sit in an `unsafe { }` block, which says "this code names raw
registers on purpose":

```rust
#[bhav(id = 4310)]
fn tally(&self, lot: &Lot) -> bool {
    unsafe {
        temp[0] = 0;
    }
    for o in lot.objects() {
        if o.dust > 3 {
            unsafe {
                temp[0] += 1;
            }
        }
    }
    true
}
```

- **Semantics.** `unsafe { }` emits no node and has no label. Its statements lower as they
  do unwrapped, and a `let` inside it is scoped to it like any block. It is not `raw { }`:
  the statements in it are ordinary checked `.antics` (types, contexts, definite
  assignment), and only the purity lints are quiet in it.
- **Lints.**
  - `raw_register` (new) reports `local[N]` / `param[N]` (unless bound by name),
    `<base>.person[N]` / `<base>.data[N]` and a `#[pad4(..)]` byte outside `unsafe { }` and
    `raw { }`. `direct_temp_access` and `raw_stack_obj` are quiet inside `unsafe { }` too. The
    three are `PURITY_RULES`, so the lift's gates do not count them.
  - `unused_unsafe` (new) reports a block that names no register, or sits inside another
    one. Its fix unwraps the block when the block declares nothing and runs no `defer`, and
    `--fix` keeps it only where the bytes match.
  - `quarantine_raw_registers` is the lift's own rule. It wraps each run of statements that
    name a temp, a frame word or an indexed `.person` / `.data` word, one proposal per body.
- **The hard-error switch.** `sims-antics lint --deny-raw-registers` makes the three purity
  findings errors. Stage 3 turns it on by default; Stage 2 only reports.
- **The lift.** In behavioral mode, `Model::quarantine_registers` runs last and applies the
  quarantine proposals, keeping a proposal only where the object builds the same bytes. A
  run never takes a `let` (the block would end its scope) or a tail value. The cursor
  `stack_obj` is reported but not wrapped: §4's compiler-managed cursor is what retires it.
  Two shapes needed care:
  - an `if` with an `else if` whose test reads a register is wrapped whole, because
    `else unsafe { if .. }` does not parse;
  - an `if` that ends a body with values in its branches is not wrapped; its branches'
    statements are wrapped instead.
- **Shape checks look through it.** Two lowering choices read a statement's shape. The `for`
  loop that runs on `stack_obj` itself takes a body only from a whitelist, and the
  last-result analysis lets a node skip resetting the result. Both now see through
  `unsafe { }`. Without this, a quarantined loop body built a different (equivalent) cursor
  save and restore, and the byte check refused it.

**Lifted census (behavioral, 1,191 objects).** Register mentions by where they stand:

| Register | outside (v65) | outside (v66) | in `unsafe { }` | in `raw { }` |
| --- | ---: | ---: | ---: | ---: |
| `temp[N]` | 32,702 | 359 | 32,343 | 1,362 |
| `local[N]` | 2,486 | 367 | 2,119 | 4,821 |
| `.person[N]` | 4,275 | 168 | 4,107 | 638 |
| `.data[N]` | 1,697 | 54 | 1,643 | 1,206 |
| `stack_obj` | 101,709 | 91,853 | 9,856 | 2,670 |
| `param[N]` | 0 | 0 | 0 | 805 |

21,919 `unsafe { }` blocks; `raw { }` blocks are unchanged (1,343). The registers left outside
are in tail values (a `PushInteraction..run()` that ends a body, a tail `if`'s test) and in
`let` initializers (`let slot_0 = temp[0];`), which a block cannot hold without ending
their scope. They are reported, not hidden. `stack_obj` is mostly outside by design: the
quarantine pass does not target the cursor. `raw_stack_obj` reports it, and the
compiler-managed cursor of §4 retires it. A cursor mention sits in `unsafe { }` only when its
statement also names a register.

## 2. Pin drops in behavioral lifts (D1b)

**Before.** A behavioral lift pinned every local the strict lift pinned:
`#[slot(N)] let x: i16`, and a bare `#[slot(N)] let slot_N: i16;` for a frame word the tree
never names, held only for the layout.

**Now.** The behavioral relation does not compare frame storage. So a pinned `let` whose word
only the tree's own reads see (a clean slot, `verify/rename.rs`) may take any word the
allocator gives it. `Model::unpin_slots` drops what each tree is proven not to need, in two
passes:

1. **Bare declarations.** A pinned `let` that nothing but its pin names goes whole. The
   test is that, with every pin dropped, `unused_decl` reports it.
2. **Pins.** The remaining pins drop. One stays where dropping it would add a gated lint
   finding: a local only its pin used (`unused_decl`) keeps its pin, and a tree with any
   other new finding keeps all of its pins.

The declarations go first because a pin above a layout word is often redundant only while
that word holds its slot: unpinned locals are placed after the last pin. Dropping that pin
first would leave the word needed.

Each pass's edits are kept per tree by `behavioral_fixes_in`, only where the tree is proven
as before:
- an `Identical` tree stays `Identical`, so a pin whose drop changes its bytes stays;
- an `Equivalent` tree stays proven against the original;
- an `Inconclusive` tree (most often one that runs a callee the checker cannot prove) is
  proven against the build before the pins went (`rebuild_equivalent`, the relative proof),
  so its verdict cannot get worse.

A dirty slot (one a read may see before the tree writes it), a slot a primitive names that
renaming cannot follow, and a frame word read by a string keep their numbers, so their pins
stay.

| | v65 | v66 |
| --- | ---: | ---: |
| `#[slot(N)] let` pins | 12,764 | 7,290 |
| `locals = N` headers | 7,198 | 5,015 |

## 3. The `packed` allocator (D1a)

`.air` `packed: true` and v2 `#[bhav(packed)]` ask the compiler to pack the tree's named
locals by live range:

- **Liveness and interference.** `verify::pack_locals` runs backward liveness over the
  built tree. Only an `Expression` `:=` and Animate's event store end a live range. Random
  Number's destination does not: when the range resolves as a word pointer, the engine
  stores the draw in the range's cell and leaves the destination as it was, so the value
  before the draw stays live across it. Two slots interfere when a node names one on a
  branch after which the other is live.
- **Coloring.** Slots are colored greedily onto the lowest word that no fixed slot names.
  Words that may be reused:
  - a word another movable slot frees;
  - a gap below the pins, i.e. a word no node names. Such a gap holds nothing the tree
    sees.
- **Words that stay put:**
  - a pinned slot (`#[slot(N)]`, raw `local[N]`);
  - a dirty slot (read before written on some path);
  - a Random Number destination: before the draw its word may hold another tree's residue
    or a Create Object seed, and the draw may leave it there;
  - a slot named where renaming cannot follow.
- **Checking.** The result goes through `renamed`, which rechecks every frame use. The
  packed tree therefore reads, at each read, the value the unpacked tree wrote.
- **Frame size.** A declared `locals = N` stays, and must hold the packed words (it is
  checked after packing, not against the unpacked numbering, even when nothing moves);
  otherwise the frame shrinks to the words a node names.
- **Frame residue.** The engine does not clear a new frame, so a tree that reads a word
  before writing it reads what an earlier frame left there. Such a slot is dirty and keeps
  its number. What a packed tree leaves in the words it shares, for a later frame to find,
  is frame storage. The behavioral relation does not observe it, just as with any local
  numbering the compiler picks (§2).
- **Conflicts.** `packed` with `share_tails`, `node_order`, `dead_nodes`, `dead_false` or
  `no_trailing_return` is an error: those keep the tree's nodes as written, and packing
  rewrites them.
- **MIR.** In v2, a packed tree with pins hands only the pinned locals to MIR's slot
  placement; the rest stay named for the packer.
- **No spill target.** A tree's frame is its only private storage. Temps are shared with
  callers and callees, and the behavioral relation observes them, so a spill would change
  what the tree computes. Packing never needs more words than the unpacked layout, which
  is always a valid coloring, so it never has to spill.
- **Not in lifts.** The lifts do not write `packed` (0 in both modes). A lifted tree keeps
  its words either as pinned (strict) or as the allocator's default (behavioral, §2), and
  the behavioral relation gains nothing from a smaller frame. `packed` is for hand-written
  trees that want the smallest frame.

## 4. Deferred to Stage 3, with designs (D1c, D2)

Each of these touches the same dozen sites: the ABI table (`AbiParamSlot`), call lowering
(`callable.rs`), `zero_temp`, the domains and loader, and the lints. They are designed here
and land with Stage 3's cutover, where the v2 forms they replace retire at the same time.

- **Compiler-managed `stack_obj` (D1c).** The cursor is the most-named raw register left
  (91,853 mentions outside `unsafe { }`, §1). Design:
  - every `stack_obj = h;` / `stack_obj.f(..)` becomes an operation on a typed handle
    (`let h: Object`, `for o in ..`, `h.f(..)`);
  - the compiler then owns the word: it saves and restores it around calls, as the cursor
    loop already does;
  - the lift rewrites a cursor run where the cursor's value on exit is dead, by the same
    interprocedural liveness as temps.
- **`#[stack_obj]` value parameters and returns.** `#[temp(N)]` value parameters (1,388 in
  the behavioral lift) and `#[ret(temp = N)]` returns already ship. The `#[stack_obj]`
  analogue passes a handle in the cursor (`fn f(#[stack_obj] o: Object)`) and depends on
  the compiler-managed cursor above.
- **Multi-value returns: decided.** A tree that returns two words returns them in temps:
  `#[ret(temp = [0, 1])] fn f(..) -> Option<(i16, i16)>`. The two alternatives fail:
  - **`(bool, i16)` tuples** would claim a value on the false exit. A tree's false exit
    leaves its temps as they were, so the value there is whatever the caller last wrote.
    `Option` makes the caller unable to read it.
  - **Out-parameters (`&mut i16`)** would alias. The words are the shared temps, so two
    out-parameters of one call, or one passed on to a callee, would name the same word.
  - The tuple form also keeps the one-temp case as it is (`#[ret(temp = 0)] -> Option<i16>`).
- **Typed `extern mod` ABIs with contexts.** The 1,424 `extern mod` declarations take no
  contexts: a global tree is trusted to need whatever it does. Design:
  - an `extern` signature declares contexts like a tree (`fn chime(me: &mut Actor, lot: &Lot)`);
  - the library analysis cache supplies them for the catalogued globals;
  - the Stage 1 check then follows calls into the library.
- **Object-wide interprocedural promotion.** The per-tree passes already fold temp
  arguments and returns. Object-wide promotion would turn a word that a tree hands its
  callees (staged temps, a cursor) into a parameter of every caller at once, proven by the
  fixed point the live-out analysis already computes.

## 5. Dead-on-exit temps and the litmus tree (D1d)

A `temp[N]` dead when its tree exits becomes a `let` (the existing behavioral promotion).
Liveness on exit comes from the interprocedural fixed point. A tree that the engine runs
directly is taken to leave every temp live, because the caller is not in the object. The
examples are an interaction's action, a check tree, or a hook.

**The litmus**, a bed's "try dream" tree (sanitized and renamed here), keeps its temp:

```rust
#[bhav(id = 4320, label = "Try Doze")]
fn try_doze(me: &mut Actor, lot: &Lot) -> bool {
    if me.motive.energy > 90 {
        return true;
    }
    unsafe {
        temp[0] = random(100)?;
        match temp[0] {
            ..5 => {
                doze_topic(me)?;
            }
            5..10 => {
                let _ = doze_person(me, lot);
            }
            _ => {}
        }
    }
    true
}
```

- **`temp[0]` does not disappear.** The tree is an interaction's action, so its live-out
  mask is `0xFF`. On the `_` arm, `temp[0]` still holds the draw when the tree returns, and
  the engine's caller may read it. Promoting it to a `let` would change what that caller
  sees, so the promotion is refused, as it must be.
- **What changed is the spelling.** The draw and the `match` on it now sit in one
  `unsafe { }` block. Stage 1 range patterns write the ladder as a `match`.
- **An `Identical` tree keeps its temps.** A promotion changes the tree's bytes, and an
  `Identical` tree stays `Identical`. So a temp promotes only in an `Equivalent` tree, and
  in an `Inconclusive` one under the relative proof.
- **The relative arm promoted nothing, and is not shipped.** Stage 2 tried the relative
  proof for `Inconclusive` trees in the zero-temp pass too. The r1 relift promoted no temp
  that v65 did not: the corpus has 34,064 temp mentions in both. Where the checker cannot
  prove a tree, the tree runs a callee outside the file, and that callee's temps are live.
  The relative proof is kept where it pays, in §2's pin drops.

| Temp spellings (behavioral) | v65 | v66 |
| --- | ---: | ---: |
| `temp[N]` mentions, total | 34,064 | 34,064 |
| `#[temp(N)]` value parameters | 1,388 | 1,388 |
| `#[ret(temp = N)]` returns | 234 | 234 |

## 6. Stage 1 follow-ups (D3b, D3c)

- **Incremental trials with contexts (D3b).** Stage 1 sent every trial build of a file that
  declares contexts to the full build, because the incremental path skipped the capability
  check. Now:
  - the incremental base captures the object's lowered units (trees, interactions,
    functionals, hooks);
  - a trial reruns `check_object` with the dirty trees swapped in by name. A file that
    passes builds incrementally, with the same bytes as the full build;
  - a refusal still falls back, and the full build reports the error with current spans,
    since the clean units' spans may be stale.
  - **Wall clock.** On the 21-object sample the lift time stayed within noise (3.3–3.8 s).
    The context rewrite is one of the last passes, so few trials see a file with contexts.
    The fallback's removal matters for `lint --fix` on hand-written v3 source.
- **Exact raw-opcode capability check (D3c).** A raw `op N(..)` for a primitive (N < 256,
  not 2) is now decoded by `verify::primitive_frame_uses`, the operand table the verifier
  uses:
  - each scope it reads or writes counts as that context's use;
  - a node the table does not model (or malformed bytes) counts as a use of every context;
  - the lot primitives still count by opcode, and `op N` with N ≥ 256 is a call.

  This closed an unsoundness. Before, `op 8(..)` writing a global through its destination
  scope needed no `world` context.

  A raw call follows the callee by number or by `.air` label (`call 4301()`,
  `call "Label"()`, `subroutine("Label")`), for a standalone tree or a lifecycle hook
  (`call "Init"()`). The check cannot follow some nodes, and those reach every context:
  - a raw call of any other private tree, i.e. one the object generates (an
    interaction's, a functional's, a default hook's);
  - a raw node whose opcode or bytes a name spells (a raw block's `const`).

  A library tree still runs on the runner. A primitive's engine state that no operand
  names, such as Alter Budget's household funds, is the runner's effect, raw or spelled by
  name (`sim.debit_funds(..)` needs `&mut Sim`, not `world`). The world context is what a
  `global[N]` names, in both spellings.

## 7. Verification

**v66 relift** (`--release`, 1,191 objects, `cache/track8/v66/r5_{beh,strict}` against
`cache/track8/v65/r5_{beh,strict}`):

| | v65 behavioral | v66 behavioral | v65 strict | v66 strict |
| --- | --- | --- | --- | --- |
| identical / equivalent / inconclusive | 1,153 / 6,393 / 18,659 | 1,153 / 6,393 / 18,659 | 4,814 / 2,732 / 18,659 | 4,814 / 2,732 / 18,659 |
| omitted / different | 1 / 0 | 1 / 0 | 1 / 0 | 1 / 0 |
| wall time | 3:39 | 4:14 | 4:12 | 4:05 |

- **Verdicts.** 0 per-tree verdict changes in either mode, and 0 different. `raw {`
  regressions: 0 (`raw_up == 0` in both modes).
- **Wall time.** The behavioral lift is about 16% slower (3:39 → 4:14), almost all of it
  the quarantine pass's byte-checked trials and the two unpin passes. Strict is unchanged
  within noise.
- **Strict** output is byte-identical to v65's for every file: every Stage 2 lift pass is
  behavioral-only.
- **Gates.** `fmt --check` and `check` pass 1,191/1,191 in each mode; 0 gated lint findings,
  0 `lint --fix --dry-run` changes.
- **Open pack.** 65/65 files SHA-identical to v58 (`cache/track8/v58/pack_g.sha`), the 7 gates
  clean, tests 156/156.
- **Invariants.** `Saved::FORMAT` (18), `PROTOCOL_VERSION` (12) and `ALBUM_FORMAT` (2) are
  unchanged, and `crates/sims-game/tests/ratchet.txt` is untouched.
- **Tests.** The purity-rule list gains `raw_register`. Two lift tests compare their expected
  statements line by line, ignoring indentation, since quarantine indents the statements it
  wraps. No assertion was dropped. `cargo test --release -p sims-antics`: 236 unit, 7 binary
  and 1,897 integration tests pass.

## 8. Review fixes

Round 1 (GPT-6.2 Sol, high effort) raised four important findings and two nits. Each fix has
a test in `tests/integration/v3_stage2_allocators_and_quarantine.rs` or the incremental unit
tests.

- **Random Number's destination ended a live range in `packed`.** Fixed: it no longer
  does (§3). Test: `packed_keeps_a_random_number_destination_live_across_the_draw`. The
  lifts never write `packed`, so no lift output changes.
- **Implicit engine-global writes of raw primitives (Alter Budget).** Not a gap: the typed
  path counts the same effect as the runner's, and a raw block always writes the runner.
  The contract is now stated in the module docs and §6. Test:
  `a_raw_budget_primitive_needs_what_the_typed_call_needs` (typed, named raw and `op 25`
  forms agree).
- **A raw `call <label>` was not followed by the capability walk.** Fixed: labels resolve
  through the object's tree labels, and `subroutine(..)` is read too. Test:
  `a_raw_call_by_label_needs_what_its_callee_declares`.
- **An incremental trial could accept a renamed tree that the full build refuses** (a name
  colliding with a built-in `self.f()` method or a hook). Fixed: a renamed tree falls back
  to the full build. Test: `incremental_trials_fall_back_when_a_tree_is_renamed`.
- **Nit: quarantine cut an assignment at a `}` inside its value** (`x = if .. { } else { }
  + 3;`). Fixed: only a block statement ends at its `}`. Test:
  `quarantine_wraps_a_value_block_statement_through_its_semicolon`.
- **Nit: a packed tree's declared `locals = N` was checked against the unpacked frame.**
  Fixed (§3). Test: `packed_checks_a_declared_frame_against_the_packed_locals`.

Round 2 (fresh GPT-6.2 Sol, high effort, on the fixed snapshot) raised four important
findings and two nits:

- **A Random Number destination could still move.** `local_use` counts the draw as a
  definite write, so a slot it names first was not dirty. Fixed: the destination keeps its
  word (§3). Test: `packed_keeps_a_random_number_destination_on_its_word`.
- **Packing changes the residue later frames read.** Not fixed, documented (§3, and the
  `pack_locals` docs). Frame storage is outside the behavioral relation, as for every local
  numbering the compiler chooses. A tree reading a word before writing it reads residue in
  either layout, and that slot keeps its number. `packed` is opt-in, and no lift writes it.
- **A raw opcode spelled by a `const` skipped the check.** Fixed: a name in the opcode or
  bytes reaches every context. Test: `a_raw_primitive_spelled_by_a_name_reaches_every_context`.
- **Raw calls missed hooks and generated trees.** Fixed: hooks resolve by number and engine
  label, and any other private tree reaches every context. Test:
  `a_raw_call_of_a_hook_or_generated_tree_needs_what_it_reaches`.
- **Nit: the packed frame check ran against the unpacked size when nothing moved.** Fixed:
  the frame is sized either way. Test: `packed_sizes_the_frame_when_nothing_moves`.
- **Nit: quarantine cut a loop label off its loop.** Fixed: the label is part of the
  statement's range. Test: `quarantine_wraps_a_labelled_loop_with_its_label`.

## 9. Stage 3

- `--deny-raw-registers` becomes the default: a register outside `unsafe { }` / `raw { }`
  is an error, with `quarantine_raw_registers` as the migration fix.
- The §4 designs land: the compiler-managed cursor, `#[stack_obj]` parameters,
  multi-value returns, typed `extern mod` contexts and object-wide promotion.
- Stage 1's v2 forms retire (ambient contexts, `context = inherit`, `sim: Sim`), and the
  open pack migrates, building the same bytes.
