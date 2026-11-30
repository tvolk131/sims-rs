# `.antics`: Twin-branch and multi-arm `const` branch-specialization anti-unification

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/decompile.rs` (`const_branch_spellings`, `keep_joint_tracked`,
    and helpers wired into `Model::polish`, plus unit tests);
  - `crates/sims-antics/src/v2/lower/{mod,object,lvalue}.rs` & `crates/sims-antics/src/v2/lint.rs`
    (diagnostic-only `ExpandedV2Object::self_attr_indices` recorded at the compiler's two
    owning-object `self.attr[..]` / object-tree `me.attr[..]` lowering sites and consumed
    per-object by `FileLinter` so `unused_decl` reflects exact module resolution, template
    aliases/overrides, receiver shadowing, expression guards, constant casts, and helper
    reachability with zero changes to compiler output);
  - new `crates/sims-antics/tests/integration/v2_10_const_branch_specialization.rs`.
- **Track:** Track 8 / Track 9 (lifter readability polish + lint soundness).
- **Builds on:**
  [`20261130-antics-readability-guards-and-engine-words.md`](20261130-antics-readability-guards-and-engine-words.md)
  (#580).

Every source, name, GUID, and string in the tests is synthetic.

## 1. Corpus census & audit of `specialize.rs`

### Existing language support (`specialize.rs`, `parser.rs`, `fmt.rs`, `lint.rs`)

The v2 compiler already implements a sound, zero-overhead compile-time branch specialization
engine (`crates/sims-antics/src/v2/specialize.rs`) expanded at block close in `parser.rs`:

- Single and correlated tuple bindings:
  `const NAME = <selector>;` and `const (A, B, ..) = <selector>;`.
- Both `if` / `else if` / `else` and `match ... { .., _ => .. }` selectors, including mixed
  yielding arms and diverging arms (`return`, `break`, `continue`, `panic!()`).
- Compile-time constant operands (`is_const_operand`): `Int`, `-Int`, `Bool`, `Str`,
  `Path` (`Enum::Variant`, bitflags), capitalized `Table.entry` fields, and compile-time
  `Ident` constants (`const`, `sound`, `strings`, `extern bcon`).
- Substitution (`subst_stmts` / `subst_expr` / `subst_pattern`) already substitutes inside
  expressions, calls, `animate` arguments, match patterns, and `V2Expr::Index { index }`
  (allowing `stack_obj.attr[IDX]`, `bcon[IDX]`, `me.person[IDX]`, `temp[IDX]`, etc.).
- `fmt.rs` already canonically formats both one-line `const K = if c { a } else { b };`
  (`Frame::InlineBlock`) and multi-line `if`/`else if`/`else` and `match` selectors.

One small lint soundness gap was found in `lint.rs`: `Symbols` previously only recorded
literal `attr[Int]` indices from the unexpanded token stream, so accessing a `#[slot(N)] state`
via `const IDX = ...; self.attr[IDX]` (with integer literals, imported/template-overridden
constants, enum casts, or expression guards) could emit a false `unused_decl` warning.
Recording diagnostic-only `self_attr_indices` on `ExpandedV2Object` at the compiler's two
owning-object `self.attr[..]` / object-tree `me.attr[..]` lowering sites in `lower/lvalue.rs`
(never read by lowering or compilation) and consulting it per object in `FileLinter` closes
that gap with exact compiler resolution (module imports, template aliases/overrides, `me`
parameter shadowing, expression guards, constant-index evaluation, and called-helper
reachability) while keeping generated `.air` and IFF bytes 100% untouched.

### Pre-change corpus census (1,191 objects, behavioral + strict)

Before this change, `decompile.rs` had only `constant_ladder` during initial statement
emission (`write_stmt`), which ran *only* when `!merge_arms(...)`, handled *only* 2-arm
`if`/`else`, *only* bare same-length integer literals, *only* up to 4 raw occurrences (no
hole deduplication), and ran *before* `Model::polish` (before `polish_raw_builtins`,
`collapse_else_if`, `match_spellings`, `cell_spellings`, `flag_methods`, and frame naming).
Of its 1,557 firings in behavioral mode (1,022 in strict), 1,446 (93%) were 1-line regions.

Scanning the post-PR-#580 1,191-object lifted corpus for remaining structurally isomorphic
multi-line (`>= 2` lines) branch structures differing only in compile-time constant operands
showed:

- **Behavioral (1,191 objects):** 1,028 two-arm `if`/`else` blocks (~7,169 net lines), 225
  multi-arm `if`/`else if`/`else` blocks (~2,377 net lines), and 53 `match` blocks (~4,861
  net lines) — over 1,300 multi-line branch structures representing ~14,360 potential lines
  of duplicated arm bodies across `Int`/`-Int` (including mixed signs), `Path`,
  declared `const`/`sound`, `Bool`, `CapField`, and `[index]` positions.
- **Strict (1,191 objects):** 816 two-arm `if`/`else` blocks (~4,933 net lines), 84
  multi-arm `if`/`else if`/`else` blocks (~697 net lines), and 15 `match` blocks (~564 net
  lines) — ~915 multi-line branch structures (~6,182 potential lines).

## 2. Design & profitability rules (`const_branch_spellings`)

`Model::polish` now runs `const_branch_spellings` right after `match_spellings` (after
`polish_raw_builtins`, `collapse_else_if`, guard-chain/nested-`if` collapse, and `match`
reconstruction, and before `group_imports`), over up to `CONST_BRANCH_PASSES = 3` rounds
gated by `keep_joint_tracked` (`POLISH_CONST_BRANCH_BUILDS = 24`) against exact
`recompiled.iff_bytes` (only confirmed standalone failing singletons, keyed by enclosing
scope + per-scope occurrence + snippet, are recorded in `const_refused`, so budget-deferred
candidates and combination failures still compete on a later pass):

1. **Constructs covered:**
   - `if cond { ... } [else if ... { ... }] else { ... }` (2+ arms, no `if let`), and
   - `match scrutinee { ... _ => ... }` (2+ arms ending in wildcard `_`), gated on parsed
     `V2Stmt::If` / `V2Stmt::Match` start lines so commented-out blocks (`/* ... */`) are
     never touched.
   - Both all-yielding arms and mixed yielding (`>= 2` isomorphic arms) + diverging arms
     (`return`, `break`, `continue`, `panic!()`), ranking all-diverging subsets by rendered
     line savings before breaking ties by hole count.
2. **Operand anti-unification & hole deduplication:**
   - Each arm line is lexed into UTF-8 byte spans grouped into atomic compile-time operands
     (`-Int`, `A::B(::C)*`, `Upper.field`, `Int`, `Bool`, `Str`, and non-local declared
     `const`/`sound`/`strings`/`extern bcon` or `ALL_CAPS` identifiers).
   - Identical differing value tuples across multiple sites in the shared body are
     deduplicated into a single `const` binding.
   - Index positions (`obj.attr[IDX]`, `bcon[IDX]`, etc.) are permitted; callee names,
     named-argument keys, field names, and assignment LHS targets are rejected.
3. **Crisp profitability & readability gates:**
   - **Specialized region size `>= 2` non-empty lines:** measured up to the end of the last
     top-level statement mentioning a bound constant (trailing hole-free statements such as
     `break;` or `return true;` sit after `specialize::region_end` and do not inflate a
     1-line assignment into a 2-line region). Trivial 1-line `if c { x = a; } else { x = b; }`
     and `if c { return true; } else { return false; }` are never rewritten.
   - **Hole count & density cap:** `1 <= unique_holes <= region_non_empty_lines.min(6)`.
   - **Strict net line reduction:** `orig_lines >= rewritten_lines + 2`.
   - **Hygiene:** skips arms with comments, `raw { }`, `defer`, attributes (`#[...]`), nested
     `const`, or top-level `let` (preventing `region_end` from swallowing following statements
     or colliding with `$Local:N` text formatting).
4. **Canonical naming & formatting:**
   - Unanimous named-argument keys (`adult:`, `child:`, `sound:`, `flags:`, etc.) yield
     readable uppercase names (`ADULT`, `CHILD`, ...), falling back to `ARM_<n>` /
     `ARM_<n>_A` for positional or reserved keys; every allocated name is checked against all
     identifiers in the file (including inside `raw { }`) so it can never shadow an outer
     constant or collide with later code.
   - Two-arm all-yielding `if`/`else` bindings `<= 100` chars stay on one line; 3+ arms,
     long bindings, diverging arms, and `match` selectors emit canonical multi-line layout
     that passes `sims-antics fmt --check` verbatim.
5. **Why lifter polish rather than a new lint rule:**
   - In hand-authored code (including `open-pack/`), keeping a short 2-branch `if`/`else`
     explicit vs factoring into `const` specialization is a stylistic choice; adding a new
     warning would risk noisy diagnostics on hand-written packs. Keeping anti-unification in
     lifter polish (byte-verified) alongside the `lint.rs` `attr[Int]` soundness fix keeps
     scope tight and leaves `sims-antics lint --deny-warnings open-pack` 100% clean.

## 3. Verification & full-corpus measurements

- **Backwards compatibility (`522c60a7a` baseline):**
  - `open-pack/`: 100% byte-identical FAR/IFF/WAV output, `sims-antics lint --deny-warnings open-pack` = `0` warnings.
  - All 2,382 existing v2.8 lifts (`lift-v2-8-final-{beh,strict}`): `0` diffs across all 2,382 files.
- **Full 1,191-object relift (before vs after, across all 26,206 trees):**

| Metric | Behavioral (before -> after) | Strict (before -> after) |
| --- | --- | --- |
| Objects lifted / errors | 1,191 / 0 | 1,191 / 0 |
| `Identical` / `Equivalent` / `Inconclusive` / `Omitted` / `Different` | 1,153 / 6,393 / 18,659 / 1 / **0** (0 per-file verdict diffs) | 4,808 / 2,738 / 18,659 / 1 / **0** (0 per-file verdict diffs) |
| `raw { }` blocks | 2,716 -> 2,716 (0 regressions) | 13,243 -> 13,243 (0 regressions) |
| Total lines | 872,937 -> 858,182 (**-14,755**, -1.69%) | 930,209 -> 925,766 (**-4,443**, -0.48%) |
| Objects improved | 402 | 308 |
| `const ... = if` bindings | 1,557 -> 2,427 (**+870**) | 1,022 -> 1,554 (**+532**) |
| `const ... = match` bindings | 0 -> 212 (**+212**) | 0 -> 46 (**+46**) |
| `sims-antics fmt --check` on changed objects | 402 / 402 canonical (0 failures) | 308 / 308 canonical (0 failures) |
| `sims-antics lint` delta on changed objects | **0** regressions, 3 improvements | **0** regressions |
