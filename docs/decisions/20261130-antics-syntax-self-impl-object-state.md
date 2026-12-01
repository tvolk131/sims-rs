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
- Calling lifecycle hooks uses `self.init()` and `self.run()`.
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
    is rejected.
- **Forbidden receiver:**
  - `context = inherit` `#[bhav] fn` (which has no fixed `self`; calls use `tree(me, ...)` /
    `Self::tree(me, ...)`) and free module `fn` (where `self` is unavailable).
- **Method-call qualification:**
  - Calling a `&self`/`&mut self` object/template method, non-inherit `#[bhav] fn`, or `init`/`run`
    lifecycle hook requires `self.method(...)`; bare calls are rejected with migration errors.
  - Calling a receiverless helper or free function with `self.f(...)` is rejected.
  - `let _ = self.method(...)` lowers through the zero-local discard path for `-> bool` / `-> Result`
    helpers and `#[bhav]` trees.
- **Read-only `&self` enforcement:**
  - Under `&self`, reads of `self` fields/attributes/data/flags and calls to `&self` methods are
    allowed; mutations are rejected, including assignments, compound/padded assignments,
    bitflag mutations (`insert`/`remove`/`set_bit`/`clear_bit`), `with lock(self.*)`, `raw { ... }`,
    `destroy_self()`, `set_graphic()`, `set_dynamic_sprite()`, `self.remove()`/`remove_object(self)`,
    `self.refresh()`/`refresh(target: self)`, `self.run_functional()`, `random_into(self.*, ...)`,
    `relationship(..., value: self.*)`, `&mut self.*` borrows (`inc_lt`/`dec_gt`/helper args),
    calling `&mut self` methods, and indirect `me` mutation / `raw` inside free helpers called
    from an `&self` method.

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
  same-file template + object hooks), credits unslotted `state` slots, handles `self.method(...)`
  in `dropped_bool_call` / `prefer_question_mark` / `prefer_if_let`, and refines
  `stack_obj_clobber_after_self` via `mentions_self_value` so non-builtin `self.<user_method>(...)`
  calls do not false-positive after `stack_obj` moves while `self.<field>` and builtin methods
  (`self.remove()`, `self.refresh()`, `self.run_functional()`, `self.play_sound()`, etc.) still
  warn.
- **Lifter (`decompile.rs`):** emits a single `impl Object { ... }` block (`fn init` / `fn run`),
  runs exact emitted-body mutation analysis with call-graph fixed-point propagation to pick
  `&self` vs `&mut self` per tree, qualifies calls to `&self`/`&mut self` trees as `self.<callee>(...)`
  (and lifecycle calls as `self.init()` / `self.run()`), updates `token_trees` and `named_params`
  for `impl Object` depth and explicit receivers, and splices only actually-used
  `#[slot(N)] state attr_N: i16;` declarations.

## 4. Verification

*(Pending final pre-PR verification and two independent review rounds.)*
