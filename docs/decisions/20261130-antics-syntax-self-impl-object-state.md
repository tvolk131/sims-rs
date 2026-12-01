# `.antics`: `impl Object` lifecycle hooks, explicit `&self`/`&mut self` receivers, and numbered `state attr_N`

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/{ast,parser,fmt,lint,decompile,mod}.rs`
  - `crates/sims-antics/src/v2/lower/{mod,tree,env,schema,object,trees,scope,callable,inline,ast_facts,lvalue,actions,builtins,stmt,expr,cond}.rs`
  - `open-pack/{templates,objects}/**/*.antics`
  - migrated unit & integration tests across `crates/sims-antics/` plus new
    `crates/sims-antics/tests/integration/v2_13_syntax_self_impl_object_state.rs`.
- **Track:** Track 8 breaking `.antics` v2 syntax modernization (PR C).
- **Builds on:**
  [`20261130-antics-syntax-mod-bcon-strings-bits.md`](20261130-antics-syntax-mod-bcon-strings-bits.md) (#589) and
  [`20261130-antics-syntax-sound-slot-const-for.md`](20261130-antics-syntax-sound-slot-const-for.md) (#593).

Every source, name, GUID, and string in the tests and this document is synthetic.

## 1. Context & Motivation

Following PR A (#589) and PR B (#593), three major ergonomic and Rust-idiomatic gaps remained in
`.antics` v2:

1. **Bare lifecycle blocks (`init { ... }`, `main { ... }`, `load { ... }`, `reset { ... }`, `cleanup { ... }`)**
   sat outside standard Rust item grammar, lacked explicit receivers, and used `main` for the
   object's `OBJf` slot 1 loop instead of a method name.
2. **Implicit `self` across methods, `#[bhav] fn`, and interaction/functional handlers** hid
   whether a method read or mutated `self`, allowed bare method calls without `self.`, and made
   it hard to distinguish object methods from pure associated helpers and free functions.
3. **Lifted objects declaring `attributes: 0;`** still receive 8 runtime attribute slots from the
   engine (`words[word::ATTRIBUTES].max(8)` in `sims-vm/src/factory.rs`), yet the lifter capped
   named `state attr_N: i16;` generation at `OBJD.num_attributes - 1`, leaving thousands of
   static `self.attr[0..=7]` accesses unlifted.

To keep one canonical grammar, formatter, linter, and lifter without split dialects, this PR
makes a clean breaking switch with **zero legacy parser compatibility aliases**, while emitting
crisp migration diagnostics for every removed form.

## 2. Syntax & Semantics

### 2.1 Single built-in `impl Object { ... }` lifecycle block (`fn run(&mut self)`)

```rust
object "Demo Lamp" {
    guid: 0x7F95_0001;
    state lit: bool = false;

    impl Object {
        fn init(&mut self) {
            self.lit = false;
        }

        fn run(&mut self) {
            loop {
                sleep(30);
            }
        }
    }
}
```

- All five lifecycle hooks (`init`, `run`, `load`, `reset`, `cleanup`) live inside a single
  `impl Object { ... }` block per `object` or `template`.
- `main` is renamed to `run` (still targeting `OBJf` slot 1 / BHAV label `"Main"`).
- Each hook takes an explicit `&self` or `&mut self` receiver (no other parameters) and accepts
  `#[id(...)]`, `#[bhav(...)]`, and `#[frame(...)]` directly on the hook `fn` (attributes on
  `impl Object` itself are rejected).
- Template inheritance preserves existing semantics: `init`, `load`, `reset`, and `cleanup`
  append the object's hook after the template's hook; `run` overrides the template's `run`.
- Calling lifecycle hooks uses `self.init()`, `self.run()`, `self.load()`, `self.reset()`, and
  `self.cleanup()`. User `fn` / `#[bhav] fn` declarations colliding with built-in `self.*` methods
  or declared `impl Object` hooks are rejected.
- **Removed:** standalone `init`/`main`/`load`/`reset`/`cleanup` blocks, `fn main` inside
  `impl Object`, duplicate `impl Object` blocks or duplicate hooks, bare `init()`/`main()`/`run()`
  calls, and `self.main()` are all rejected with crisp migration diagnostics.

### 2.2 Explicit `&self` / `&mut self` receivers and read-only enforcement

- **Required receiver (`&self` or `&mut self`):**
  - `impl Object` lifecycle hooks (`fn init(&mut self)`, `fn run(&self)`, etc.)
  - Non-inherit `#[bhav] fn` (`fn step(&mut self, sim: Sim)`)
  - `interaction` and `functional` `guard` / `run` handlers (`guard(&self, sim) => ...`,
    `run(&mut self, sim) { ... }`, and shorthand `functional prep(&mut self, ...) { ... }`)
- **Optional receiver:**
  - Object/template inline helper `fn`: pure associated helpers may omit a receiver
    (`fn double(x: i16) -> i16`), while any helper accessing `self` without `&self`/`&mut self`
    is rejected at declaration time (even if uncalled).
- **Forbidden receiver:**
  - `context = inherit` `#[bhav] fn` (which has no fixed `self`; calls use `tree(me, ...)` /
    `Self::tree(me, ...)`) and free module `fn` (where `self` is unavailable).
- **Method-call qualification & Sim cursor semantics:**
  - Calling a `&self`/`&mut self` object/template method, non-inherit `#[bhav] fn`, or lifecycle
    hook requires `self.method(...)`; bare calls are rejected with migration errors.
  - In a Sim-on-object tree:
    - Before `stack_obj` moves, `self.<sim_method>(sim, ...)` calls directly with zero extra
      cursor instructions (and `let _ = self.<sim_method>(sim, ...)` allocates zero locals).
    - After `stack_obj` moves in an explicit-cursor tree (`set_to_next`, `find_best_object`, or
      `create_object(..., dest: stack_obj)` — where `self.<field>` already routes through
      `__self_obj`), `self.<sim_method>(sim, ...)` wraps consistently around `__self_obj` and
      restores `stack_obj` on both true and false exits (with zero `__call_` locals on
      `let _ = ...`).
    - After `stack_obj` moves in a tree without an explicit cursor (where `self.<field>` follows
      `stack_obj`), `self.<sim_method>(sim, ...)` is rejected with a diagnostic directing the
      author to `stack_obj.<sim_method>(sim, ...)` or `stack_obj = self;` so `self` never splits
      between two targets.
    - `stack_obj.<sim_method>(sim, ...)` calls the Sim-on-object tree directly on the current
      `stack_obj` cursor with zero extra instructions and zero `stack_obj_clobber_after_self`
      warnings.
  - Calling a receiverless helper or free function with `self.f(...)` is rejected.
  - `let _ = self.method(...)` lowers through the zero-local discard path for `-> bool` / `-> Result`
    helpers and `#[bhav]` trees.
- **Read-only `&self` enforcement:**
  - Under `&self`, reads of `self` fields/attributes/data/flags and calls to `&self` methods are
    allowed; mutations are rejected, including assignments, compound/padded assignments,
    bitflag mutations (`insert`/`remove`/`set_bit`/`clear_bit`), `with lock(self.*)`, `raw { ... }`,
    `destroy_self()`, `set_graphic()`, `set_dynamic_sprite()`, `self.remove()`/`remove_object(self|me|stack_obj|alias)`,
    `self.refresh()`/`refresh([target: 0|1|me|stack_obj|self|alias])`, `self.run_functional()`,
    `random_into(self.*, ...)`, `relationship(..., value: self.*)`, `&mut self.*` borrows
    (`inc_lt`/`dec_gt`/helper args), implicit-target primitives (`snap`, `grab`, `drop`, `drop_onto`,
    `burn`, `find_location`, `change_suit`, `manage_inventory`, `gosub_found_action`,
    `run_tree_by_name`, `set_headline`, `notify_out_of_idle`), calling `&mut self` methods,
    mutating through static aliases (`obj: Object`, `ObjectId` / `Self` inline helper parameters,
    `let`, `temp[N]`, `local[N]`, `#[slot(N)]` bridged with `local[N]`, `me` in ObjectSelf,
    `stack_obj` in SimOnObject across branches, loop back-edges, `set_to_next`, and
    `find_best_object`, plus `objects_of::<Self>()`, `objects_by_guid(own_guid)`, and
    `find_best_object::<Self>(...)`), indirect mutations or `raw { ... }` inside receiverless
    associated/free helpers or `defer { ... }` blocks, and calling a `context = inherit` tree that
    mutates `me` (from ObjectSelf `&self`) or `stack_obj` / `&mut self` Sim callees (from
    SimOnObject `&self`).
  - *Static-alias scope boundary:* opaque cross-frame `ObjectId` parameters (passed from callers)
    and untyped `lot.objects()` handles cannot be statically proved disjoint from `self` and are
    outside compile-time alias tracking.

### 2.3 Numbered `#[slot(N)] state attr_N: i16;` lifting & `OBJD.num_attributes` preservation

- Because the VM always allocates `words[word::ATTRIBUTES].max(8)` attribute slots per object,
  lowering preserves an explicit `attributes: N;` word in `OBJD` whenever `state_count <= N.max(8)`
  instead of bumping `attributes: 0;` to 8.
- The lifter widens its named-attribute limit to `attributes.max(8) - 1`, lifts static
  `self.attr[0..=7]` accesses to `self.attr_N`, and splices `#[slot(N)] state attr_N: i16;`
  declarations **only for slots actually referenced** by the lifted object (leaving unused slots
  undeclared so `unused_decl` stays 0, and retaining `#[slot(N)]` so `skip_zero_init` leaves
  original `Init` trees byte-identical without synthesizing zero-init stores).

## 3. Formatter, Linter, and Lifter Details

- **Formatter (`fmt.rs`):** adds `"impl"` member kind grouping and recurses into `impl Object { ... }`
  blocks when spacing members.
- **Linter (`lint.rs`):** walks `ObjectMember::ImplObject`, updates `pin_sites` to recognize
  `fn init/run/load/reset/cleanup` hooks (and resolves composed `keep_layout` pin sites across
  same-file template + object hooks), credits unslotted `state` slots across merged template +
  object declarations, handles `self.method(...)` in `dropped_bool_call` / `prefer_question_mark` /
  `prefer_if_let`, and flags `self.<method>(...)` after `stack_obj` moves under
  `stack_obj_clobber_after_self` while keeping direct cursor calls `stack_obj.<method>(sim, ...)`
  lint-clean.
- **Lifter (`decompile.rs`):** emits a single `impl Object { ... }` block covering all five
  lifecycle hooks (`fn init`, `fn run`, `fn load`, `fn reset`, `fn cleanup`), runs exact
  emitted-body mutation analysis with call-graph fixed-point propagation (including `context = inherit`
  `me`/`stack_obj` effects, implicit-target primitives, and tracked `stack_obj` aliases) to pick
  `&self` vs `&mut self` per tree, qualifies calls to `&self`/`&mut self` trees as `self.<callee>(...)`
  (or `stack_obj.<callee>(sim, ...)` in Sim trees that move `stack_obj`), updates `token_trees` and
  `named_params` for `impl Object` depth and explicit receivers, and splices only actually-used
  `#[slot(N)] state attr_N: i16;` declarations.

## 4. Verification

- **Unit, CLI, & integration tests:**
  - `cargo test --release -p sims-antics`: 218 unit + 2 bin + 1,516 integration = 1,736/1,736
    passing (including new `v2_13_syntax_self_impl_object_state` covering `impl Object` hooks,
    template inheritance, explicit `&self`/`&mut self` enforcement across aliases and implicit-target
    primitives, `context = inherit` effect propagation, Sim `stack_obj` cursor dispatch and
    `stack_obj_clobber_after_self`, numbered `#[slot(N)] state attr_N: i16;` lifting preserving
    `OBJD.num_attributes`, crisp migration diagnostics for every removed form, plus Round 1 &
    Round 2 review regressions).
  - `cargo test --workspace --exclude sims-antics`: 0 failures across all other workspace crates.
  - `cargo fmt --all -- --check`, `cargo check -p sims-antics --no-default-features`,
    `cargo clippy --workspace --all-targets -- -D warnings`: all pass with 0 warnings.
- **`open-pack/` parity:**
  - 100% byte-identical FAR/IFF/WAV output vs `dcd0356eb` (#593) (65/65 files SHA-256 identical).
  - `sims-antics fmt --check open-pack`: exit 0.
  - `sims-antics lint --deny-warnings open-pack`: 0 warnings.
  - `sims-antics test open-pack`: 156/156 passing.
  - Exercises 4 `impl Object` blocks, 34 `&self` receivers, and 67 `&mut self` receivers across
    all 25 `.antics` files in `open-pack/`.
- **Independent review rounds:**
  - **Round 1 (`gpt-6.2-sol`, `reasoningEffort: "high"` — 5 High, 4 Medium, 2 Low; fixed in
    `8117d3757`):** eliminated compiler panic when a free helper calls an object method in
    condition/value position; closed `&self` escape paths through `obj: Object` params,
    `let id = self|self.id`, `me`, `stack_obj` in Sim trees before unconditional move,
    `refresh(target: 0|1|me|stack_obj)`, implicit-target primitives, receiverless associated
    helpers, `defer { ... }`, and `context = inherit` `me`/`stack_obj` effects; added
    `stack_obj.<method>(sim, ...)` direct cursor dispatch; lifted all 5 `impl Object` hooks
    (`init`/`run`/`load`/`reset`/`cleanup`) and supported `self.load()`/`self.reset()`/`self.cleanup()`;
    added declaration-time checks for collisions with built-in `self.*` / `impl Object` hooks and
    unused receiverless helpers referencing `self`; fixed inherited `state` slot crediting in
    `unused_decl` and composed template+object `pin_sites`; updated stale `"init/main"` wording.
  - **Round 2 (`claude-opus-5-5`, high effort — 2 High, 4 Medium, 4 Low; fixed in final commit):**
    propagated `self` aliasing into `ObjectId` and typed `Self` inline helper parameters;
    unified Sim cursor semantics (`self.<sim_method>(sim, ...)` emits zero extra nodes before the
    first cursor move, wraps uniformly via `__self_obj` in explicit-cursor trees, and errors in
    non-explicit-cursor trees once `stack_obj` moves); added loop back-edge fixpoint checking in
    both compiler and lifter; stopped `set_to_next` / `find_best_object` from clearing
    `stack_obj_may_be_self`; extended self-alias tracking to `temp[N]`, `local[N]`,
    `#[slot(N)] <-> local[N]`, `objects_of::<Self>()`, `objects_by_guid(own_guid)`, and
    `find_best_object::<Self>(...)`; extended zero-local `let _ = self.<sim_method>(...)` discard
    to wrapped explicit-cursor calls; unified `"declares none"` diagnostics across all 5 lifecycle
    hooks; filled in this ADR verification section and documented the static-alias scope boundary.
- **Full 1,191-object relift (behavioral + strict, 26,206 trees each, vs `dcd0356eb` baseline):**

| Metric | Behavioral (baseline -> new) | Strict (baseline -> new) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 diffs) | 4,808 / 2,738 / 18,659 / 1 / **0** -> 4,807 / 2,739 / 18,659 / 1 / **0** (1 `Identical -> Equivalent`, 0 `Different`) |
| `raw { }` blocks / lines | 2,716 -> **2,705** (-11) / 49,416 -> **49,294** (-122) | 13,243 -> **13,190** (-53) / 230,140 -> **229,266** (-874) |
| Legacy syntax outside `raw { }` | **0** | **0** |
| `sims-antics fmt --check` | 1,191 / 1,191 canonical (exit 0) | 1,191 / 1,191 canonical (exit 0) |
| Standalone `sims-antics check` | 1,191 / 1,191 ok (0 failures) | 1,191 / 1,191 ok (0 failures) |
| `sims-antics lint --json` delta | 1,087 -> 1,087 (**0** per-file diffs) | 1,077 -> **1,071** (-6 `manual_raw_has_builtin`, 0 regressions) |

  Across the 1,191 behavioral lifted objects, the new syntax exercises 725 `impl Object` blocks
  (278 `fn init`, 310 `fn run`, 552 `fn load`, 43 `fn reset`, 26 `fn cleanup`), 7,341 `&self` and
  13,339 `&mut self` receivers, 11,652 `stack_obj.<method>(...)` cursor calls, 3,915
  `#[slot(N)] state attr_N: i16;` declarations, and 21,459 `self.attr_N` accesses.
- **Repository hygiene & temp cleanliness:**
  - `python3 scripts/check_repository.py --history HEAD`: 0 violations.
  - `$TMPDIR`: 0 leaked `sims-antics` temporary files.
