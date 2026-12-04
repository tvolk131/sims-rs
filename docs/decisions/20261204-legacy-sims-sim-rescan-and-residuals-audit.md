# Legacy sims-sim: address rescan and residual audit

*Decided 2026-12-04.*

- **Status:** Accepted (audit only; no code changes)
- **Scope:** `legacy-final:crates/sims-sim/` (read only; 619 files, identical
  to tag `legacy-final`). Checked against `crates/` at `f9c9fddfb` and the
  1.91 runtime image `cache/harness-runtime/sims-image-00400000.bin`. This
  ADR is the only file the change adds or edits.
- **Follows:** `docs/legacy-mining-audit.md`, section "sims-sim — stays" (since
  renamed "sims-sim — removed")
  (backlog items 1–20 and "Checks, not ports"), written at `36fdb157`.
  Same method as `20261204-legacy-sims-vm-rescan-and-item8-audit.md`.

## Decision

1. **Rescan.** The crate holds 1,520 distinct address-shaped tokens.
   766 of them are cited nowhere in `crates/` or `docs/`: 548 were seen
   with a `0x` prefix at least once, and 218 only bare or glued to a word
   (`actual4b5746`, `by4a7b22`). By section that is 689 `.text`, 52
   `.rdata` and 25 `.data`. Three more tokens are pieces of longer
   constants. The regex also finds them inside those constants in
   `docs/`, so they count as cited, and they are listed as group G only
   to settle them. Every token is classified in the appendix:

   | Group | Tokens | Ported | Deliberately dropped | Still to mine |
   |---|---:|---:|---:|---:|
   | A: Win32 bootstrap (`native_application*`, `native_system*`, display init) | 232 | 1 | 231 | 0 |
   | B: native constructors and globals (`native_game*`, `native_world/{arrays,resources,lighting}*`) | 160 | 5 | 155 | 0 |
   | C: world arrays (`native_world/{resize,geometry}`, `native_wall_*`) | 97 | 54 | 0 | 43 |
   | D: lot simulation and catalog | 91 | 35 | 54 | 2 |
   | E: pose and people | 72 | 32 | 39 | 1 |
   | F: lot presenter | 114 | 22 | 90 | 2 |
   | **Total uncited** | **766** | **149** | **569** | **48** |
   | G: not addresses (pieces of longer constants) | 3 | 0 | 3 | 0 |

   The 48 still-to-mine tokens are four rules: S1 (43 tokens), S2 (2),
   S3 (2) and S4 (1).
2. **Four new open rules** came out of the rescan and its review. None
   is ported or documented as a choice anywhere in `crates/` or `docs/`:
   - **S1.** The architecture resize `0x4778fc`. For a shrink it clears
     the cells along the two cut edges. For any size change it then
     regrows the lawn, rebuilds the coordinate tables and sets new
     corners and bounds. The audit's item 20 called the shrink path
     "unread". Legacy models it (`native_world/resize.rs`), and this
     audit checked it against the disassembly.
   - **S2.** In Build Mode, with the Door or Window tool active, the
     cutaway does not hide objects that hide with the walls
     (`0x4cea33`, called before both hide tests).
   - **S3.** Buy Mode's subcategory buttons are enabled only where the
     availability matrices (`0x6f2c68..0x6f2e27`) hold an item. A
     definition marks the first match in each sort that applies to it,
     so it can mark cells in several matrices. Function-sort column 7
     skips the lookup (`0x506d79..0x506da2`).
   - **S4.** The base graphic of a 3D object reloads its appearance
     (`0x585555`) when forced or when its data word 68 changes, and
     reapplies the graphic's cached tint bytes on that reload.
3. **The 20 audit items were re-checked at `f9c9fddfb`.** The open
   residuals are in the open list. Three items changed:
   - **Item 5.** Its `sims-sim` half needs nothing. The fade branches it
     was waiting for are dead in 1.91.
   - **Item 6(b).** It now has exact addresses. It needs no save field:
     1.91 saves none.
   - **Item 20.** Its shrink path is now read (S1).
4. **Spot-check.** I compared 12 rules in high-risk modules with their
   live ports. Their addresses were already cited. The modules were
   routing, animator and walk, pose and appearance, buy and build tools,
   the object catalog, lot and world arrays, and the presenter. The
   differences found are S2 and S3, which the rescan also reached, and
   one fallback that is documented at its site (table E1). Table E2 lists the rules found
   equivalent. It includes both of the audit's "Checks, not ports".
5. **What is left** to mine from the crate (`legacy-final:crates/sims-sim`) is the open
   list below and nothing else this audit found. (S1–S4 and R1/R2 were closed, and the crate
   was removed on 2026-12-04; the hooks and residuals still open are workspace work, tracked
   in `docs/legacy-mining-audit.md`.) The crate can move
   toward retirement under the crate-by-crate rule in
   `20261123-legacy-crate-by-crate-cleanup.md` once S1–S4 are ported or
   each written up as a deliberate choice.

## Open list (still to mine), with owners

| # | 1.91 rule (address) | Owner | Live anchor | Observable |
|---|---|---|---|---|
| S1 | **Architecture resize** `0x4778fc(n)`. Callers are `0x415e36` and `0x477867`. Returns 1 when `n` equals the size (`+0x10`). Otherwise it stores `n` (`0x477926`). It goes to `0x477c08` when `+0x14` is null or `n > [+0x14]+8`, and to `0x477f6d` when `n` is not smaller (growing). **Shrink** (`0x477940..0x477c03`). Let `e = n − 1`. "Cell (c, r) of array A" is the byte, word or record at row `r` of column `c`'s pointer, which `0x47c278` takes from `[A+0xc][c]`. Edge 0 sets c = e and r = 0..n−1 (`0x47797c`…; the bound at `0x477a90..0x477a93` excludes `n`). Edge 1 sets r = e and c = 0..n−1 (`0x477aa1`…; bound `0x477bfb..0x477bfd`). The two edges share the corner (e, e) and write it twice with the same values. Both edges write the same cells: the edge-0 store at `0x477a4b` adds row `[ebp-0x18]` to the column pointer, and `ecx` (`4*(64c+r)`) feeds only the light stores after it. For each cell: the byte arrays at world `+0x60` and `+0x64` get `0xff` (`or byte [eax],0xff`). Then, for each of the two levels (L = 0, 1; `esi = world+0x2c+4L`): words at `+0x24+4L` and `+0x2c+4L` = 0 (`0x4779cb`, `0x4779e2`); the 14-byte record at `+0x44+4L` is cleared (`memset 0x6362c0`); the word at `+0x3c+4L` = 0 (`0x477a22`); the byte at `+0x4c+4L` = 0 (`0x477a4b`, `0x477bb6`); the four light bytes at `[+0x68+4L] + 4*(64c+r)` = `0x7f` (the base pointer is loaded with a second dereference at `0x477a4d..0x477a50`) (`0x477a52..0x477a61`, `0x477bbd..0x477bcc`); and the byte at `+0x58+4L`'s column pointer + `2r` = 0 (`0x477a7e`, `0x477bed`). **Then, for any size change:** the grass regrows with seed 0 (`0x477f70` → `0x47b55c`), the coordinate tables are rebuilt (`0x407704`, writes `0x40775e`/`0x407764`), and `n` is stored again (`0x477f7d`). When `[0x6e5528]` is not null (`0x477f88`), the four corners (0,0), (e,0), (e,e), (0,e) go through `0x434f58`; `0x477fcd`, `0x477fe0`, `0x477ff3` and `0x478006` are those calls' return pcs. The world bounds min/max at `+112`… follow (`0x478029..0x478114`). | `sims-sim` (array edits and the grass call); caller `sims-vm` | `crates/sims-vm/src/load.rs:121-170` (`Interpreter::resize`: bare lots only). The house load shrinks its bare lot separately before reading the saved arrays (`crates/sims-vm/src/boot/loading.rs:709-740`), so a plain house load is not affected. `World::generate_grass` (`crates/sims-sim/src/grass.rs:108`) has no caller. | A resize of a populated world fails: "growing a lot is not ported", the object-deletion and "with objects on it" refusals, or "rebuilding the rooms of a lot with arrays is not ported". 1.91 clears the edge cells and regrows the lawn. |
| S2 | **Cutaway door/window tool exemption** `0x4cea33`. It is called with `ecx = [[0x6f2a58]+0xb0]` (the control panel) at `0x4aeaa8` (tile walk, `0x4aea88..0x4aebc6`) and at `0x4aa48d` (moving pass, `0x4aa446`). It returns 1 when `[ecx+8] == 0` (Build Mode, `0x4cf0f6`) and the tool `+0x68` is 8 or 9. Tool 8 is the Door Tool and tool 9 the Window Tool: `0x4cf12a` stores the button index, and the jump table at `0x4cf290` sends 5, 8 and 9 to the catalog handler `0x4cf24d`. When it returns 1, the temporary cutaway hide is skipped for every object in that pass; the other draw gates still apply. | `sims-render` (the hide test), fed by `sims-game` (Build Mode's active tool) | `crates/sims-render/src/scene/objects.rs:156-170` and the moving pass, both through `cutaway::hides_with_walls` / `Mask::hides` (`crates/sims-render/src/cutaway.rs:712-742`), which have no tool input | In Build Mode with the Door or Window tool, walls cut or down: 1.91 still draws doors and windows; the port hides them. |
| S3 | **Buy subcategory availability.** `0x5050e4` builds seven 8×8 availability matrices (`0x6f2c68..0x6f2e27`, in reverse catalog order). One definition can mark cells in several matrices in the same pass (writes at `0x50592d`, `0x50597f`, `0x5059f3`, `0x505d61`): the first match in each sort that applies. The function-sort catalog uses the first matching function bit and the subsort column from `0x5071e5` (`0x505d5b`, then the mark at `0x505d61`). The room catalog uses the first matching room bit. The community catalogs mark rows 0–3 and 7 of each sort byte, so one definition can mark several rows there. The first-bit helpers return −1 for no supported bit, and the byte write then lands in the neighbouring row or matrix. Legacy keeps those writes (`object_catalog/products/categories.rs:15-56`). The button layout `0x506765` reads the matrices (`0x506a1c`, `0x506cff`) and disables the subcategory buttons with no mark. Function-sort column 7 is the exception: it skips the matrix lookup (`0x506d79..0x506da2`). | `sims-ui` | `crates/sims-ui/src/buy/panel_layout.rs:200-225`: every subcategory button is `enabled: true`. The filter (`crates/sims-ui/src/buy/catalog.rs:318`) accepts a subsort-0x11 item in both columns 0 and 6. 1.91 marks only column 0 for it, though its filter also matches both. | A subcategory with nothing to buy is enabled in the port and disabled in 1.91. |
| S4 | **Base graphic appearance reload** `0x585555` (3D objects and indicators). It reloads when forced or when the object's data word 68 (`+0xd2`) differs from the cached value (`+0x9c`, −1 at construction by `0x58464f`). It decodes the descriptor (`0x5874ca`), rebinds the record (`0x58566d`) and reapplies the tint from the graphic's cached bytes `+0xf4..+0xf6` (`0x5857b0..0x5857c6`, applied at `0x5857d1` through `0x5a1a8f`). | `sims-people` | `crates/sims-people/src/house.rs:364-374` (`animated_suit`: the suit comes from the type's body strings, with the rows the simulation wrote); `crates/sims-people/src/lot/drawing.rs:375-390` (head-slot graphic only). No word-68 reload, so no tint reapplication on that reload. The indicator path tints separately (`crates/sims-people/src/lot/drawing.rs:436`) | A 3D object whose word 68 changes at run time, or whose graphic carries nonzero cached tint bytes. Whether a shipped object does either was not checked. |
| 4 | **Go Here press hook** (audit item 4). `sims-vm` is done (#751). | `sims-game` (press path and its protocol message) | `crates/sims-vm/src/boot/interactions.rs:202` `Lot::place_floor_marker`: no caller outside `sims-vm` | A floor press with a person selected makes no marker or menu. |
| 5 | **Bones held across poses** (audit item 5). The skin keeps a bone's last pose until a layer writes it again. | `sims-people` | `crates/sims-people/src/person.rs:306-390` (`pose_with_layer_interpolation` starts from `Pose::rest`) | A bone that no current layer moves snaps to rest. |
| 6b | **Body-scale sampling** (audit item 6(b)). The person tick (`0x45cc8c`, vtable `0x66738c`) applies a scale when two tests pass. The first is word 34 (`+0x8e`) equal to 0 (`cmp word [esi+0x8e],0` at `0x45cca8`). The second is the tick argument `[ebp+8]` divisible by 10 (`idiv` at `0x45ccb7`, `0x45ccb9..0x45ccbb`). It then reads word 85 (`+0x636`) × 0.01 (`[0x667420]`). If the product lies strictly between 0.4 (`[0x667418]`) and 10 (`[0x667410]`), it passes it to `0x5a0932` (`0x45cd0b`). Otherwise the node keeps its last scale. A new node starts at the identity (`0x5a0646`, from `0x584a78` and `0x588367`, calls `0x5a0932(1,1,1)` at `0x5a06bf`). **No save field:** the saved person record holds word 85 and the head's state (`crates/sims-formats/src/saved_objects.rs:168`), but not the applied matrix. That matrix is runtime state of the graphic node, so a native-format load starts at the identity until the first sampled tick. The port needs the same runtime state beside the animator, starting at the identity on load and creation. In-process snapshots must carry it. Also open from the audit, carried without re-checking: the censor's depth position. | `sims-vm` (the state and its update); readers `sims-people` (`drawn_body_scale`) and `sims-vm` (`node_scale`) | `crates/sims-vm/src/head.rs:815-845` (reads the word at every use); `crates/sims-people/src/person.rs:126-145` | Only once word 85 has held a value that applies: 41–999 under the single-precision control the port assumes, which was not measured at the person tick (`crates/sims-vm/src/head.rs:799-812`). No installed person has one. After that, 1.91 keeps the applied scale until another sample applies one. A word changed to an out-of-range value, such as 0, leaves the old scale in place indefinitely. So the head's measurement (its angles are saved) and the drawn body differ from the port's between samples, while the person is hidden, after a load, and after such a change. |
| 14 | Audit item 14 residuals, carried. `0x487241`'s door and window held-sprite offsets (`0x6e57c0..0x6e57cc`, documented as presentation in `crates/sims-vm/src/buy/tool.rs:47-55`). An index past every list. A GUID registered more than once. Co-op build-list arming (a `PROTOCOL_VERSION` bump). | `sims-game` / `sims-render` (offsets); `sims-game` (co-op) | `crates/sims-vm/src/buy/tool.rs:47` | As in the audit. |
| 15 | Audit item 15 residual, carried: the door/window drag (`+0x79`, Control, `0x485a43`) and its pointer bit 4. | `sims-game` + `sims-vm` | `crates/sims-game/src/game/pointer/hover.rs:149` | As in the audit. |
| 16, 19 | Audit items 16 and 19 residuals, carried. Download providers and `splice_character_catalog` bypass the cache. `0x43ba52`'s OBJD `+0x20` filter. `<name>.iff.iff`. `0x5c2f41`'s callers outside `sims-content`. `Assets` does not split at `;`. | `sims-content`, `sims-render` (`Assets`) | `crates/sims-content/src/catalog.rs:65`, `crates/sims-content/src/search_paths.rs` | As in the audit. |
| R2 | *Precision.* The gradient light byte `0x4c8450..0x4c8461` runs `fmul`/`fadd` on the x87 stack, then `__ftol`. Under single-precision control each step rounds to f32. The live `drawn_fraction` computes in f64 (`crates/sims-render/src/light.rs:117`). For example, brightness `f32::from_bits(0x3f080808)` gives 136 under PC24 and 135 live, which fall on two sides of a palette level (`>> 3`). The control word at this call and the reachable inputs were not measured. | `sims-render` | `crates/sims-render/src/light.rs:117` | A room light whose fraction × 255 lands within an f32 ulp of `k + 0.5`. |
| R1 | *Optional.* The `.iff` test `0x43a4df` (vtable `0x667024`) searches case-insensitively (A–Z, `0x46fa19`) from `len − 4`. For a 3-byte name the start is −1, which equals not-found (−1), so the name registers (`0x43b89c`). | `sims-content` | `crates/sims-content/src/index.rs:343` requires `len >= 4` | A file named with 3 bytes in an object folder. No install has one. |

Audit item 3's remaining case, the lot shift `0x444991`, stays dropped.
Only a developer cheat reaches it, as documented at
`crates/sims-vm/src/routing.rs:15-30`.

## Items 1–20 at `f9c9fddfb`

| Item | Audit said | Now |
|---|---|---|
| 1, 2 | Walk states and footsteps ported (#485) | Unchanged |
| 3 | Route invalidation ported, but for the lot shift `0x444991` | Unchanged: the shift is reached only by a developer cheat, and it stays dropped (`crates/sims-vm/src/routing.rs:15-30`) |
| 4 | Done in `sims-vm` (#751); press hook open | Unchanged: `Lot::place_floor_marker` still has no caller outside `sims-vm` (open 4) |
| 5 | Draw side ported (#738). Open: `sims_sim::animator::Layer` lacks `+0x58`/`+0x78`/`+0x7c` "waiting for the fade branches of `0x592878`/`0x586c9f`", and bones held across poses | **The `sims-sim` half is settled.** The fade branches are gated by byte `0x6f6bd0` (compares at `0x586cb2` and `0x592887`). It holds 0 in the image, and its only references are those two absolute reads. No writer turned up among the nearby references or the alias candidates. An earlier ADR (`docs/decisions/20261118-animator-reset-removes-the-playing-clip.md`, "Fade gate") found the same: the byte lies in the zero-filled tail of the data section. The conclusion rests on the image and that ADR, not on a write watch. The claim flag is written only by the constructor (`0x59794b`). The policies are 1 from the constructor, 0 on the active-layer path (`0x59285c`, `0x592860`), and −1 only on a layer leaving the skin. Only −1 withholds a motion, so every layer the stock game creates behaves as `sims_people::animation::Mask::new` assumes: no claim, both policies passing (`crates/sims-people/src/animation.rs:194-240`). `Layer` needs no field for stock layers. Exception: the save-load restore (`0x592069`, `0x592072`) writes the policies parsed from a saved descriptor into a bound layer, so an edited save could supply −1 without any fade branch (see `docs/decisions/20261203-sims-people-layer-masking-and-portrait-light.md`). Bones held across poses stays open (open 5) |
| 6(a) | Architecture value ported (#443) | Unchanged |
| 6(b) | Drawn (#733), head measure (#756). Open: sampling, the word-34 gate, the last applied scale, and the censor's depth | Addresses pinned. No save field is needed, but in-process snapshots need the applied scale (open 6b) |
| 7, 8, 10, 11 | Ported (#486, #484) | Unchanged |
| 9 | Closed (#751, #757) | Unchanged |
| 12, 13 | Closed (#740, #736) | Unchanged |
| 14, 15, 16 | Closed with residuals (#747, #749, #748) | Residuals carried (open 14, 15, 16) |
| 17, 18 | Verified (#738), closed (#743) | Unchanged |
| 19 | Closed with residuals (#739, #748) | Residuals carried (open 19) |
| 20 | Grass generator ported (#742), no caller, shrink path "unread" | Shrink path read and verified (S1). The generator's caller is S1 |
| Checks, not ports | Floor halves (`floor_prep.rs:80-100`); the stale comment at `crates/sims-sim/src/world.rs:703` | Both closed. The halves are equivalent (E2 row 1). `world.rs` is now 450 lines and has no "not ported" comment |

## Method

- **Scan.** Every file under `legacy-final:crates/sims-sim/` was scanned with
  `(?<![0-9_])(?:0x(?:00)?)?([4-6][0-9a-fA-F]{5})(?![0-9a-fA-F_])`. A
  letter before the token does not stop a match, so glued spellings such
  as `native60b793` are found. A token counts as cited when the same
  pattern finds it anywhere in `crates/` or `docs/`. Bare all-decimal
  tokens were checked one by one, and all are real addresses.
- **Sections.** Each token was placed in the image's sections. `.text`
  runs `0x401000–0x664c79`, `.rdata` `0x666000–0x6bf417` and `.data`
  `0x6c0000–0x705404`. The 766 uncited addresses split into 689
  text, 52 rdata and 25 data. Two sections are patched: `stxt774` at `0x70e000` and
  `stxt371` at `0x711000`.
- **Functions.** For text tokens I swept the image linearly with
  capstone, restarting after invalid bytes. Function entries came from
  call targets plus vtable pointers: 20,399 entries and 827,604
  instruction starts. For each token I recorded its function, whether it
  is an instruction boundary, and every address in `crates/` cited
  inside that same function. A dropped token in a function that the live
  crates cite was checked by hand. Those cases are constructor write
  tapes, capture cursors, or the FPU word, which is reclassified as
  ported.
- **Non-boundary text tokens.** There are four among the addresses.
  `0x434b3c` is a range end inside a `lea` at `0x434b3a`. `0x45b76a` is
  inside `call 0x589e2d` at `0x45b767`. `0x463f4e` is inside the next
  function's prologue at `0x463f4d`, after `leave; ret` at
  `0x463f4a..0x463f4b`. `0x53e8c2` lies in bytes patched after
  `jmp 0x70f658` at `0x53e8bc`.
- **Reason codes** in the appendix:
  - **D1** Win32 application bootstrap (COM, mutex, imports, provider
    factories, display init 640x480x16).
  - **D2** Native continuation and capture cursors (stage→pc tables,
    return pcs, test eip and instruction write tapes). The rules they
    trace are ported where the evidence column says.
  - **D3** Constructor and memory-layout writes, vtables and RTTI
    constants, global pointers, registry links, static initializers.
  - **D4** Win32 file and resource plumbing (streams, resolver files,
    IFF writeback, composite files, sprite wrappers, string caches).
  - **D5** Generic undo-engine internals. The commands themselves are
    ported.
  - **D6** Graphics object lifetimes (meshes, materials, textures,
    skeleton and pose stamps, bounds caches, intermediate matrices).
  - **D7** Dirty rectangles, viewport surfaces, redraw invalidation,
    blitter internals.
  - **D8** Debug-only display: the animation-name overlay `0x593825`
    with "None" at `0x6d06a8`, and the draw-enable bytes
    `0x6c724b`/`0x6c7250` (value 1).
  - **D9** Not an address.
- **Spot-check.** For each high-risk module I read the 1.91 code at an
  already-cited address and compared it with the live port: order,
  gating and rounding. The modules were routing, animator and walk,
  pose, buy and build tools, the object catalog, lot and world arrays,
  presenter cutaway and floors, and notifications.

## Corrections to legacy claims and to earlier text

- **`0x6e5428` is a pointer.** Legacy `lot_environment/lighting.rs`
  calls it `rooms_enabled`. In the image it holds `0x0a4fe948`. It has
  16 direct references, including the writes at `0x4668f1` and
  `0x466a01`.
- **`0x45b76a` is not an instruction.** The call at `0x45b767` returns
  to `0x45b76c`. That instruction compares `[ebp-0x10]` with 7 and
  ignores `eax`. So legacy's claim that completion ignores the stop's
  return value holds; only its address is off.
- **Range ends.** `0x434b3c` is inside an instruction, and `0x463f4e`
  is inside the next function's prologue. Neither starts an
  instruction.
- **Patched bytes.** The image has `jmp 0x70f658` at `0x53e8bc`, into
  a patch stub. `0x53e8c2` cannot be decoded as an instruction there.
  The overlap sequence the legacy source gives for it is the legacy
  source's account and was not checked here.
- **Audit item 20 called the shrink path "unread".** Legacy models it in
  `native_world/resize.rs:240-400`, and it matches the disassembly (S1).
- **Audit item 5 said the `Layer` fields "wait for the fade branches".**
  Those branches never run in 1.91 (byte `0x6f6bd0` is never written).
- **Hide test name.** Legacy `object_cutaway.rs` calls `0x4cea33`
  "wall_tool". It exempts the Door and Window tools (indices 8 and 9),
  not the Wall tool (index 2).

## What would reopen this

- A change to `0x4778fc`'s callers (`0x415e36`, `0x477867`) that the
  port reaches without going through S1.
- A shipped or user layer that claims bones or sets a policy to −1,
  including one restored from an edited save (`0x592069`/`0x592072`).
  The stock game creates none.
- A person whose word 85 is 41–999.
- A token in `legacy-final:crates/sims-sim` that the scan pattern misses. For
  example, an address written in decimal or split across lines.

## Housekeeping when the crate is deleted

- Port S1–S4, or record each as a deliberate choice in its own ADR.
- Update `docs/legacy-mining-audit.md`'s sims-sim section and item 20's
  note. Point items 5 and 6(b) at this ADR.
- Legacy sources cited in this ADR (`native_world/resize.rs`,
  `lot_presenter/object_cutaway.rs`) remain readable at tag
  `legacy-final`.

## Spot-check tables

### E1: differences found

| # | Rule | Live | Verdict |
|---|---|---|---|
| 1 | Cutaway hide of objects with data word 8 bit `0x400` (`0x4aea88..0x4aebc6`, `0x4aa446`) | `crates/sims-render/src/scene/objects.rs:161`, `cutaway.rs:722` | Same neighbour test and level rule. The tool exemption `0x4cea33` is missing (S2) |
| 2 | The same hide, for which objects | `crates/sims-render/src/scene/objects.rs:156-161` | 1.91 tests only word 8 bit `0x400`. The port also hides a definition that shapes a wall when the bit is clear. That fallback is documented there, for houses read without running the scripts that set the bit |
| 3 | Buy subcategory buttons (`0x506765` reading `0x6f2c68..0x6f2e27`) | `crates/sims-ui/src/buy/panel_layout.rs:200-225` | Every button is enabled (S3) |

### E2: rules found equivalent

| # | Rule (1.91) | Live | Note |
|---|---|---|---|
| 1 | Diagonal floor halves: both halves 0 takes the tile's floor (`0x4af4e7..0x4af529`) | `crates/sims-render/src/scene/floors.rs:86-98` | Audit "Checks, not ports" |
| 2 | Hide neighbour: the bit from placement `& 5` (1→2, 4→8), turned by facing/2 + rotation (`0x4358c3`, table `0x6f4670`) | `crates/sims-render/src/cutaway.rs:728-741` | Same formula as legacy `object_cutaway::normal` |
| 3 | Walls down hides without the neighbour test; the level must be the view's | `Cut::All`; levels below the top get `Cut::None` (`crates/sims-render/src/scene/painting.rs:278-296`) | |
| 4 | Buy category column map for filtering: 0x10 and 0x80 → column 6 (`0x5071e5`) | `crates/sims-ui/src/buy.rs:273-275` (`FUNCTION_SUB_MASKS` slot 6 = 0x90) | Availability differs (S3) |
| 5 | Body-scale range: word × f32 0.01, strictly between 0.4 and 10 (`0x45ccbd..0x45cce7`) | `crates/sims-vm/src/head.rs:815-821` | Only the sampling differs (open 6b) |
| 6 | Room map fill −1 (`0x47c5c0`, `rep stosd` `0x47c5e4`) and the `& 0x28` flag keep (`0x47c91b`) | `crates/sims-sim/src/rooms.rs:391,587` | |
| 7 | Wall write-back loop (`0x4797e2`) | `crates/sims-sim/src/load.rs:292,388` | |
| 8 | Layer masks: claim only in the constructor (`0x59794b`); policies 1 or 0 while live (`0x59285c`, `0x592860`), −1 only on leave (`0x58e06f`, `0x58e2c2`) | `crates/sims-people/src/animation.rs:194-240` | Behaviourally equal: only −1 withholds. See item 5 |
| 9 | Route stop at completion ignores its return value (`0x45b767` → `0x45b76c`) | `crates/sims-vm/src/primitives/go_to_slot.rs` | |
| 10 | Object-folder `.iff` test (`0x43a4df`) for names of 4 or more bytes | `crates/sims-content/src/index.rs:343` | 3-byte names: R1 |
| 11 | Resource cache key (`0x411b1b`; `0x411c0f`, `0x411c94`, `0x43e4da`) | `crates/sims-content/src/catalog.rs:65` | |

## Appendix: every address

Each uncited token, grouped. Line numbers are in the legacy file, under
`legacy-final:crates/sims-sim/src/` (or `tests/`). "S1"–"S4" point to the open
list. Group G is not part of the 766.

### A: Win32 bootstrap (232)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x4eeb82`, `0x4eeb88`, `0x4eed19`, `0x4eed67`, `0x5d9509`, `0x5d950f`, `0x666124`, `0x66629c` | `native_application/platform.rs:28,29,30,101,103,148…` | Process start: COM, mutex, FPU control, imports, provider factories | deliberately dropped (D1) | Win32 host; the port starts as a Rust binary (`crates/sims-game`) |
| `0x4eebb1`, `0x4eecfc`, `0x4eed08`, `0x4eed1f`, `0x4eed24`, `0x4eed33`, `0x4eed38`, `0x4eed43`, `0x4eed54`, `0x4eed59`, `0x4eed6d`, `0x4eed72`, `0x4eed81`, `0x4eed86`, `0x4eed91`, `0x4eeda2`, `0x4eeda7`, `0x4eedb8`, `0x4eedca`, `0x4eedf1`, `0x4eedff`, `0x4eee02`, `0x4eee29`, `0x55e371`, `0x5d94f9`, `0x5d94fd`, `0x5d9511`, `0x5d9516`, `0x6f2a5c` | `native_application.rs:83,124,527,529,689,815…` | Process start: COM, mutex, FPU control, imports, provider factories | deliberately dropped (D1) | Win32 host; the port starts as a Rust binary (`crates/sims-game`) |
| `0x4eebb4`, `0x4eebbf`, `0x4eebc9`, `0x4eebcf`, `0x4eebd5`, `0x4eebdb`, `0x4eebe1`, `0x4eebe7`, `0x4eebed`, `0x4eebf3`, `0x4eebf9`, `0x4eec05`, `0x4eec09`, `0x4eec0f`, `0x4eec1e`, `0x4eec2d`, `0x4eec3c`, `0x4eec4b`, `0x4eec5a`, `0x4eec5f`, `0x4eec65`, `0x4eec6c`, `0x4eec72`, `0x4eec78`, `0x4eec7e`, `0x4eec84`, `0x4eec8a`, `0x4eec90`, `0x4eec96`, `0x4eec9c`, `0x4eeca2`, `0x4eeca8`, `0x4eecb0`, `0x4eecb6`, `0x4eecbc`, `0x4eecc4`, `0x4eecc8`, `0x4eecce`, `0x4eecd4`, `0x4eece0`, `0x4eece7`, `0x4eecee`, `0x4eecf5`, `0x4eee08`, `0x4eee0e`, `0x4eee1b`, `0x55e376`, `0x55e37e`, `0x55e387`, `0x55e38b`, `0x55e38e`, `0x55e393`, `0x55e399`, `0x55e39e`, `0x5d5a20`, `0x5d5a32`, `0x5d5a38`, `0x5d5a3c`, `0x5d5a43`, `0x5d5a4a`, `0x5d5a62`, `0x5d5a69`, `0x5d5a6d`, `0x5d5a70`, `0x5d5a76`, `0x5d5a7c`, `0x5d5a83`, `0x5d919a`, `0x5d91a7`, `0x5d91aa`, `0x5d91ad`, `0x5d91b3`, `0x5d91c2`, `0x5d91f2`, `0x5d9461`, `0x5d9485`, `0x5d9492`, `0x5edd4d`, `0x5edd6f`, `0x5edd85`, `0x5edd8d`, `0x5edd93`, `0x5edd9a`, `0x5edda1`, `0x5edda8`, `0x602ee2`, `0x669858`, `0x669860`, `0x669878`, `0x6736fc`, `0x673714`, `0x673720`, `0x6737fc`, `0x673814`, `0x673820`, `0x673838`, `0x673840`, `0x673858`, `0x673ab8`, `0x675174`, `0x6751bc`, `0x6751c4`, `0x6751dc`, `0x6751e8`, `0x675218`, `0x676a6c` | `native_application/program.rs:1,78,90,91,92,93…` | Process start: COM, mutex, FPU control, imports, provider factories | deliberately dropped (D1) | Win32 host; the port starts as a Rust binary (`crates/sims-game`) |
| `0x4eec1a`, `0x4eec29`, `0x4eec38`, `0x4eec47`, `0x4eec56`, `0x667123`, `0x673b18` | `native_application/tests.rs:36,570,945,946` | Process start: COM, mutex, FPU control, imports, provider factories | deliberately dropped (D1) | Win32 host; the port starts as a Rust binary (`crates/sims-game`) |
| `0x4eed02`, `0x66641c` | `native_application/com.rs:38,39` | Process start: COM, mutex, FPU control, imports, provider factories | deliberately dropped (D1) | Win32 host; the port starts as a Rust binary (`crates/sims-game`) |
| `0x4eedc6` | `native_application/fpu.rs:39` | FPU control word set by the game constructor (`0x4eedc7..0x4eedf5`) | ported | precision modelled: `crates/sims-people/src/skin.rs:26-30`, `crates/sims-core/src/float.rs` |
| `0x55e379`, `0x5d5822`, `0x5d5834`, `0x5d583a`, `0x5d583d`, `0x5d5844`, `0x5d5847`, `0x5d584e`, `0x5d5858`, `0x5d585b`, `0x5d5866`, `0x5d59c6`, `0x5d59c8`, `0x5d59d0`, `0x5d59db`, `0x5d59e2`, `0x5d59f2`, `0x5d59f8`, `0x5d59ff`, `0x5d5a06`, `0x5d5a0d`, `0x5d5cf6`, `0x604850`, `0x604860`, `0x604868`, `0x60486f`, `0x6048a5`, `0x673738`, `0x673768`, `0x673790`, `0x673798`, `0x6737b0`, `0x6737bc`, `0x6737d4` | `native_system/factory.rs:1,124,212,213,214,215…` | System collections, events, base-72 names, provider factories | deliberately dropped (D1) | Win32/runtime plumbing; no game rule |
| `0x5d5879`, `0x5d5d05`, `0x5d5d0b`, `0x5d5d16`, `0x5d9310`, `0x5d9321`, `0x5d9329`, `0x5d9333`, `0x5d9336`, `0x5d9339`, `0x5d9470`, `0x5d947f`, `0x5d948b`, `0x5d948e`, `0x5d949b`, `0x6017bf`, `0x6017c2`, `0x6017cd`, `0x6017d0`, `0x6017d6`, `0x6017d9`, `0x6017e5`, `0x6017ea`, `0x666238`, `0x673884`, `0x673adc`, `0x673af8`, `0x673b00`, `0x676a00` | `native_system/collection.rs:1,365,366,417,420,427…` | System collections, events, base-72 names, provider factories | deliberately dropped (D1) | Win32/runtime plumbing; no game rule |
| `0x5d59b7`, `0x5d5a2f`, `0x5d5a51`, `0x5d5a8a`, `0x5d5a99` | `native_system/base72.rs:2,3,232,238` | System collections, events, base-72 names, provider factories | deliberately dropped (D1) | Win32/runtime plumbing; no game rule |
| `0x5d9341`, `0x5d9346`, `0x6017f6`, `0x6017fc`, `0x676990`, `0x6fedec` | `native_system/collection/event.rs:3,138,139,140` | System collections, events, base-72 names, provider factories | deliberately dropped (D1) | Win32/runtime plumbing; no game rule |
| `0x60791e`, `0x607928`, `0x607932`, `0x6ff0d8` | `native_game/display_initialization.rs:84,85,86,98` | Display init (640x480x16) and its globals | deliberately dropped (D1) | Win32 host display; the port's window is `crates/sims-game` |
| `0x6ff0dc` | `native_game/display_initialization/tests.rs:69` | Display init (640x480x16) and its globals | deliberately dropped (D1) | Win32 host display; the port's window is `crates/sims-game` |

### B: Native constructors and globals (160)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x40163d`, `0x401a82`, `0x401a84`, `0x401a89`, `0x415bbb`, `0x415bbd`, `0x415bcc`, `0x415bcf`, `0x415bd5`, `0x415bd8`, `0x415bdb`, `0x415bde`, `0x415be1`, `0x415be4`, `0x415be7`, `0x415bea`, `0x415bed`, `0x5b87c3`, `0x5b87c6`, `0x5b87ca` | `native_game.rs:305,306,307,315,316,317…` | Game object constructor writes (`0x415b91`) and their instruction tapes | deliberately dropped (D3) | memory layout |
| `0x407579`, `0x40757d`, `0x407589`, `0x407592`, `0x407595`, `0x40759b` | `native_application.rs:791,792,793,794,802,805` | Listener-list constructor `0x407577` | deliberately dropped (D3) | memory layout; the list's use is `crates/sims-vm/src/primitives/special_effect.rs:43` |
| `0x415ca4`, `0x415ca7` | `native_game/publication.rs:32,33` | Global publication of the simulator pointer (`0x415c65`) | deliberately dropped (D3) | global pointer write |
| `0x415cd1`, `0x43f40e`, `0x43f421`, `0x43f427`, `0x43f42e`, `0x43f445`, `0x43f44b`, `0x43f452`, `0x43f469`, `0x43f46f`, `0x43f476`, `0x43f48d`, `0x43f493`, `0x43f49a`, `0x43f4b1`, `0x43f4b7`, `0x43f4be`, `0x43f4d5`, `0x43f4db`, `0x43f4e2`, `0x43f51b`, `0x43f521`, `0x43f528`, `0x43f541`, `0x43f547`, `0x43f54e`, `0x43f567`, `0x43f56d`, `0x43f574`, `0x43f58d`, `0x43f593`, `0x43f59a`, `0x43f5b3`, `0x43f5b9`, `0x43f5c0`, `0x43f5ce`, `0x43f5db`, `0x43f5f3`, `0x43f5f9`, `0x43f600`, `0x43f636`, `0x43f644`, `0x43f652`, `0x43f660`, `0x43f66d`, `0x43f67a`, `0x43f687`, `0x43f694`, `0x43f6a0`, `0x43f6aa`, `0x43f6b4`, `0x43f6be`, `0x43f6cf`, `0x43f6d8`, `0x43f6e2`, `0x43f6ec`, `0x43f6f9`, `0x43f707`, `0x43f715`, `0x43f723`, `0x448984`, `0x44898a`, `0x448991`, `0x448a0c`, `0x448a32`, `0x448a37`, `0x448a3e`, `0x448a43`, `0x448a51`, `0x448a59`, `0x448a67`, `0x448a74` | `native_game/object_registry.rs:49,297,299,300,301,302…` | Object-registry constructor writes (`0x43f3e6`/`0x43f5de`/`0x448a00`) | deliberately dropped (D3) | memory layout; the port's registry is `crates/sims-vm/src/selection.rs` |
| `0x46cdf9`, `0x46ce08`, `0x46ce17`, `0x46ce19`, `0x46ce29`, `0x46ce2f`, `0x46ce35`, `0x46ce3b`, `0x46ce41`, `0x46ce4d`, `0x46ce53`, `0x46ce59`, `0x46ce5f`, `0x46ce65`, `0x46ce7b`, `0x46ce85` | `native_game/simulator.rs:158,161,169,170,186,187…` | Simulator constructor writes (`0x46cdc6`: 1, 15, 6, 1997, 2, -1, 0; +0xd8=60, +0xdc=90) | deliberately dropped (D3) | documented and kept as zeros, superseded by the SIMI read, `crates/sims-sim/src/world/construction.rs:20-56` |
| `0x46cec7`, `0x46ced4`, `0x46ced8`, `0x46cede`, `0x46cee4`, `0x46ceea`, `0x46cef0`, `0x46cef6`, `0x46cf00`, `0x46cf05`, `0x46cf0b`, `0x46cf0f`, `0x46cf15`, `0x46cf20`, `0x46cf25` | `native_game/simulator_binding.rs:118,120,122,124,125,126…` | Simulator setup writes (`0x46ceb9`) | deliberately dropped (D3) | superseded by the SIMI read, `crates/sims-sim/src/world/construction.rs:20-56` |
| `0x4732c4`, `0x4732c6`, `0x4732cd`, `0x4732d0` | `native_game/simulator.rs:152,153,154,155` | Period accumulator `0x4732c0` | ported | `crates/sims-ui/src/needs_history.rs:455` |
| `0x47332f` | `native_game/simulator.rs:219` | Pace (`0x473325`) | ported | `crates/sims-game/src/pace.rs:29` |
| `0x49f0d5` | `native_world/lighting.rs:242` | Light resource construction entry | deliberately dropped (D6) | graphics lifetime |
| `0x4b5746` | `native_world/resources.rs:363` | Resource container continuation and path vtables (`0x4b56fb`) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x4b5783`, `0x6664e8`, `0x667858` | `native_world/resources/path.rs:500,589,862` | Resource container continuation and path vtables (`0x4b56fb`) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x667438`, `0x667940`, `0x6714d8` | `native_world/arrays.rs:869,870,1077` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |
| `0x667a94` | `native_world/arrays/tests/resource_paths/names/files/opening/handles/population/returned.rs:83` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |
| `0x667ec0`, `0x6c66fc`, `0x6f01a0`, `0x6f01a4`, `0x6f4620`, `0x6f4a70` | `native_world/arrays/tests.rs:180,553,554,781,870,955` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |
| `0x66933c`, `0x672b9c`, `0x672c24` | `native_world/resources/file.rs:71,87,282` | Resource container continuation and path vtables (`0x4b56fb`) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x66f3d8` | `native_world_children.rs:269` | Child-list vtable constant | deliberately dropped (D3) | vtable |
| `0x6d28a8`, `0x6fe5d8` | `native_world/arrays/tests/resource_paths/names/files/opening.rs:160,164` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |
| `0x6de850`, `0x6e5520` | `native_world/arrays/tests/resource_paths/names/files/opening/handles/population/returned/game_publication/simulator.rs:179,215` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |
| `0x6fe548` | `native_world/arrays/tests/resource_paths/names.rs:84` | Array-kind vtables / global pointers / runtime table addresses | deliberately dropped (D3) | memory layout; arrays are `crates/sims-sim/src/world.rs` |

### C: World arrays (97)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x40775e`, `0x407764` | `native_world/resize.rs:407` | Coordinate tables regenerated by the resize (`0x407704`) | still to mine (S1) | S1 |
| `0x47797c`, `0x47799f`, `0x4779cb`, `0x4779e2`, `0x477a22`, `0x477a52`, `0x477a59`, `0x477a5d`, `0x477a61`, `0x477a7e`, `0x477ad4`, `0x477afb`, `0x477b2b`, `0x477b43`, `0x477b88`, `0x477bbd`, `0x477bc4`, `0x477bc8`, `0x477bcc`, `0x477bed`, `0x477fcd`, `0x477fe0`, `0x477ff3`, `0x478006`, `0x478029`, `0x47803b`, `0x478051`, `0x478066`, `0x478078`, `0x478094`, `0x4780b1`, `0x4780c3`, `0x4780d9`, `0x4780ee`, `0x478100`, `0x478114`, `0x6362e3`, `0x636301`, `0x636307` | `native_world/resize.rs:244,248,251,266,267,270…` | Architecture resize `0x4778fc` (shrink edge clear `0x477940..0x477c03`, coordinate table `0x407704`, corners/bounds `0x477fcd..0x478114`) | still to mine (S1) | S1 |
| `0x477a4b` | `native_wall_vertices.rs:170` | Resize shrink: level byte cleared (edge 0) | still to mine (S1) | S1 |
| `0x477bb6` | `native_wall_vertices.rs:171` | Resize shrink: level byte cleared (edge 1) | still to mine (S1) | S1 |
| `0x47984f`, `0x47985f`, `0x479871`, `0x47987f`, `0x47988a`, `0x479892`, `0x479898`, `0x4798a9`, `0x4798b9`, `0x4798cb`, `0x4798d9`, `0x4798e4`, `0x4798ec`, `0x4798f2`, `0x4798ff`, `0x479913`, `0x479927`, `0x479932`, `0x47994f`, `0x47995e`, `0x479978`, `0x47997b`, `0x47998a`, `0x47999e`, `0x4799b2`, `0x4799c0`, `0x4799da`, `0x4799f1`, `0x479a06`, `0x479a0b`, `0x479a1f`, `0x479a2f`, `0x479a58`, `0x479a66`, `0x479a75`, `0x479a82`, `0x479aa3`, `0x479aa6`, `0x479ab7`, `0x479ac6`, `0x479af5`, `0x479b03`, `0x479b14`, `0x479b21`, `0x479b47`, `0x479b4a`, `0x479b8d`, `0x479bcd`, `0x479c0b`, `0x479c45` | `native_wall_io.rs:449,455,472,477,478,479…` | Wall write-back loop in `0x4797e2` | ported | `crates/sims-sim/src/load.rs:292,388` |
| `0x479f72` | `native_wall_vertices.rs:277` | Room rebuild `0x479d9a` | ported | `crates/sims-sim/src/rooms.rs` |
| `0x47c5e4`, `0x47c5e8`, `0x47c945` | `native_world/geometry.rs:91,128` | Room map fill `0x47c5c0` / flag keep `0x47c91b` (from rooms `0x479d9a`) | ported | `crates/sims-sim/src/rooms.rs:391,587` |

### D: Lot simulation and catalog (91)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x406763`, `0x406db0`, `0x406e7e`, `0x465918`, `0x46b152`, `0x46b1ca`, `0x46b577` | `object_catalog/composite.rs:108,134,180,222,370,371…` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x411c0f`, `0x411c94`, `0x43e4da` | `object_catalog/resources.rs:1` | Resource cache key (`0x411b1b`) | ported | `crates/sims-content/src/catalog.rs:65` `cache_key` |
| `0x411d93` | `object_catalog/resources.rs:110` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x412196`, `0x412227`, `0x4127b2` | `object_scan.rs:1,70` | Object folder scan (`0x41211a`) | ported | `crates/sims-content/src/index.rs:638` |
| `0x413105` | `object_catalog/access.rs:1` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x416013` | `saved_geometry.rs:1` | End of the geometry read `0x415fdf..0x416013` (calls the saved-type read `0x43fc02`) | ported | `crates/sims-vm/src/boot/loading.rs:762` (arrays), `:764` (surface remap), `:793` (type import) |
| `0x41bc7b`, `0x41c698`, `0x41d192` | `object_catalog/iff/write.rs:140,202` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x41c5fd`, `0x41ce00` | `object_catalog/iff.rs:433,611` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x42191c` | `lot_cursor/cleanup.rs:1` | Buy cursor cleanup (Buy commands) | ported | `crates/sims-vm/src/buy` |
| `0x421e21` | `lot_cursor.rs:476` | Buy cursor (Buy commands) | ported | `crates/sims-vm/src/buy` |
| `0x43138b` | `saved_matrix.rs:1` | Array read helper of `0x431005` (from `0x4310d8`, `0x431233`) | ported | `crates/sims-sim/src/load.rs:636-670` `read_arrays`; documented differences: stops at the first bad array, 64x64 only |
| `0x43254a`, `0x48c144`, `0x48c296`, `0x6c5fac` | `edit_history/snapshot.rs:46,99,141,273` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x434b3c` | `placement.rs:58` | Placement search (`0x4347f0`; range end in `lea` at `0x434b3a`) | ported | `crates/sims-vm/src/placement/find.rs:12,583` |
| `0x43a4df` | `object_scan.rs:84` | Case-insensitive `.iff` find from len-4 (method of vtable `0x667024`) | ported | `crates/sims-content/src/index.rs:343` (3-byte names: residual R1) |
| `0x43dd2c` | `saved_types.rs:1` | Destroys the saved type declarations in vector order | deliberately dropped (D3) | object lifetime; the type table itself is `crates/sims-vm/src/load.rs:330` (`0x43dd76`) |
| `0x44de2e` | `burn.rs:457` | Fire spread step in `0x44d96f` | ported | `crates/sims-vm/src/primitives/burn.rs:40` |
| `0x45b186` | `lot_route/portal.rs:46` | Portal step | ported | `crates/sims-vm/src/primitives/go_to_slot.rs:575` |
| `0x45b76a` | `lot_route/completion.rs:331` | Inside `call 0x589e2d` at `0x45b767` (route stop) | ported | `crates/sims-vm/src/primitives/go_to_slot.rs` |
| `0x45bf03` | `lot_snap/shoo.rs:29` | Shoo/in-way snap (`0x45bec1`) | ported | `crates/sims-vm/src/primitives/in_way.rs:28` |
| `0x45c3ea` | `lot_route/path.rs:202` | Slot path (`0x45c38e`) | ported | `crates/sims-vm/src/routing/slot.rs` |
| `0x463f4e` | `portals.rs:1` | Portal list (range end after `leave` at `0x463f4a`) | ported | `crates/sims-vm/src/routing/portals.rs:231` |
| `0x465b4e`, `0x465caa`, `0x465cd4`, `0x465d1b`, `0x5c305e` | `object_catalog/directory.rs:1,2` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x467574`, `0x467679`, `0x46768d` | `lot_environment/lighting/point.rs:11,28` | Point-light room scan (`0x467586`) | ported | `crates/sims-people/src/lot/view.rs:231` |
| `0x467ef7`, `0x467f6e` | `lot_environment/objects.rs:84` | Room lamp sums | ported | `crates/sims-people/src/lot/room_lamps.rs:11-14` |
| `0x47893a` | `saved_matrix.rs:7` | Start of the byte-swap routine the array reader passes (the light reset is the call at `0x478864`) | deliberately dropped (D4) | file plumbing; the light reset is not modelled (`crates/sims-sim/src/load.rs:658-659`) |
| `0x47c5c0` | `lot_rooms.rs:140` | Room map fill `0x47c5c0` | ported | `crates/sims-sim/src/rooms.rs:391` |
| `0x4815a8` | `lot_route/live.rs:274` | Live slot route | ported | `crates/sims-vm/src/routing/slot.rs:500` |
| `0x4821c4` | `lot_route.rs:3` | Room/planner region (`0x4818af`) | ported | `crates/sims-vm/src/routing/planner.rs:387` |
| `0x4827a5`, `0x4827b3` | `lot_route/geometry.rs:22` | Planner geometry (`0x4823fa`) | ported | `crates/sims-vm/src/routing/planner.rs:1` |
| `0x482802` | `lot_route/path.rs:274` | Planner path (`0x4823fa`) | ported | `crates/sims-vm/src/routing/planner.rs:1` |
| `0x482f3e` | `lot_route/search.rs:118` | Route search | ported | `crates/sims-vm/src/routing/search.rs` |
| `0x485684` | `object_catalog/move_tool.rs:51` | Move-tool constructor writes | deliberately dropped (D3) | memory layout |
| `0x486cee`, `0x487df3` | `object_catalog/move_tool/cleanup.rs:92,93` | Tool teardown (`0x487191`/`0x487105`) | deliberately dropped (D3) | object lifetime |
| `0x48bbf7` | `edit_history/snapshot/lifecycle.rs:2` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x48bc14` | `edit_history/object.rs:1` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x4929f1` | `edit_history/object/budget.rs:1` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x492d63`, `0x493069`, `0x493090`, `0x4931bf`, `0x4b5ea2` | `edit_history.rs:50,81,143,201` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x492e37`, `0x492e86`, `0x492ed6` | `edit_history/dependencies.rs:1` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x493004`, `0x493022`, `0x49304b` | `edit_history/command.rs:1` | Undo engine internals (command lists, dependencies, snapshots) | deliberately dropped (D5) | commands ported in `crates/sims-vm/src/buy` / `build` undo |
| `0x49399d`, `0x4939a8`, `0x4a1074`, `0x4a1146`, `0x4a114c`, `0x4a1150` | `surface_remap/tests.rs:335,354,355` | Test eip/instruction tapes | deliberately dropped (D2) | capture cursors |
| `0x4c6f01`, `0x4c6f95` | `object_catalog/sprite_pool.rs:1` | Catalog file plumbing (IFF access, composite files, directory, writeback, sprite wrappers) | deliberately dropped (D4) | file plumbing; content is `crates/sims-content` |
| `0x4cbade` | `object_catalog/products.rs:2` | Zone predicate: catalog entry (`+0x24 == 1`) with OBJD `+0xd0` sort word nonzero (from `0x505c70`, `0x5077fa`) | ported | `crates/sims-ui/src/buy/catalog.rs` (the OBJD `+0xd0` sort-word constant, `items_for_zone`) |
| `0x4cf966` | `object_catalog/move_tool/cleanup.rs:69` | Tool teardown | deliberately dropped (D3) | object lifetime |
| `0x5071e5` | `object_catalog/products/categories.rs:34` | Subsort → column, first match (0x10, 0x80 → 6), used by the filter and by availability (`0x505d5b`) | ported | filter: `crates/sims-ui/src/buy.rs:273-275` (`FUNCTION_SUB_MASKS` slot 6 = 0x90); availability: S3 |
| `0x589ea1` | `lot_route/completion.rs:308` | Animator route status | ported | `crates/sims-sim/src/animator.rs` (route result +0x188) |
| `0x58eeb5`, `0x58eee8` | `lot_route/movement.rs:25` | Walk movement | ported | `crates/sims-sim/src/animator.rs:348` |
| `0x593825` | `character_runtime.rs:728` | Animation-name debug overlay `0x593825` ("None" at `0x6d06a8`) | deliberately dropped (D8) | gated by display_animation_names; debug only |
| `0x6d06a8` | `character_runtime.rs:729` | "None" string for the debug animation-name overlay | deliberately dropped (D8) | debug only |
| `0x6e5428` | `lot_environment/lighting.rs:99` | Global pointer `0x6e5428` (runtime value 0x0a4fe948, 16 readers) | deliberately dropped (D3) | pointer, not a flag (correction) |
| `0x6f2c68` | `object_catalog/products/categories.rs:45` | Buy availability matrices (`0x6f2c68..0x6f2e27`, read at `0x506a1c`/`0x506cff`) | still to mine (S3) | S3 |
| `0x6f2e27` | `object_catalog/products/categories.rs:45` | Buy availability matrices, end | still to mine (S3) | S3 |

### E: Pose and people (72)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x457eec` | `pose/graphic_profile.rs:1` | Definition string-set cache (`0x43771b`, `0x584bc0`) | deliberately dropped (D4) | cache plumbing; strings are read from the IFF by `crates/sims-content` |
| `0x45ee21`, `0x45ee2e`, `0x45ee30` | `pose/transform.rs:249,259` | Off-lot height (`0x45ee1d`) | ported | `crates/sims-render/src/lot.rs:426`, `crates/sims-vm/src/head.rs:621` |
| `0x46f818` | `pose/clothing/catalog_providers.rs:37` | String copy/truncate (sibling of `0x46f748`) | ported | `crates/sims-content/src/catalog.rs:66` |
| `0x49b853`, `0x5c4050` | `pose/portrait/view.rs:37` | Pivoted Gauss-Jordan inverse of the portrait camera (`0x49b853` → `0x5c4050`) | deliberately dropped (D6) | intermediate; the port builds the camera basis directly and #738 verified the portrait light exact |
| `0x4c362e`, `0x4c3738` | `pose/portrait/border.rs:1` | Margin helpers of the bounding-box scan `0x4c357c` (called from `0x4c35bf`/`0x4c35d9`) | ported | `crates/sims-people/src/caf_preview.rs:924,1333` |
| `0x4e7905`, `0x4e7ad1`, `0x4e7e63` | `pose/portrait.rs:58,145` | Portrait capture | ported | `crates/sims-people/src/caf_preview.rs:41,109` |
| `0x4e7c99` | `pose/portrait/draw.rs:1` | Portrait draw | ported | `crates/sims-people/src/caf_preview.rs:41,109` |
| `0x5834ff`, `0x584b35`, `0x584c47` | `pose/graphic_records.rs:1,21` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x584978`, `0x584bee` | `pose/graphic_destruction.rs:1` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x584ba6` | `pose/graphic_initialize.rs:1` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x585555` | `pose/graphic_appearance.rs:1` | Base graphic appearance reload for 3D objects (force or word 68 changed; rebind `0x58566d`; tint `0x5857d1`) | still to mine (S4) | S4 |
| `0x5867d3` | `pose/graphic_transform.rs:1` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x5868d9` | `pose/transform.rs:365` | Object graphic's own place `0x5867d3` (vtable `0x671dcc`) | deliberately dropped (D6) | nothing the simulation keeps reads it (`crates/sims-vm/src/placement/redraw.rs:25`); held 3D objects are placed by the bone (`crates/sims-people/src/attach.rs`) |
| `0x586a35` | `pose/transform.rs:399` | PC24 angle store in `0x5867d3` | deliberately dropped (D6) | as `0x5868d9` |
| `0x5881fe` | `pose/destruction.rs:1` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x58e5db`, `0x58e620` | `pose/movement/path/projection.rs:1` | Follow projection | ported | `crates/sims-vm/src/animator/follow.rs:91` |
| `0x58e6e5`, `0x58e6f3`, `0x58ee78` | `pose/movement/path.rs:84,155` | Base walk path | ported | `crates/sims-vm/src/animator/base.rs:489` |
| `0x58ece9` | `pose/movement/path/steering.rs:1` | Walk steering | ported | `crates/sims-vm/src/animator/walk.rs:153` |
| `0x58f86a` | `pose/refresh.rs:135` | Animator tick | ported | `crates/sims-vm/src/animator.rs:223` |
| `0x590aab`, `0x590b18` | `pose.rs:171` | Head measure | ported | `crates/sims-sim/src/head.rs:556` |
| `0x5954be` | `pose/clothing/catalog_record.rs:39` | C-string lowercase in the catalog record (`0x5a23c6`) | deliberately dropped (D4) | string plumbing |
| `0x5956f8`, `0x599c8c`, `0x59e23c` | `pose/geometry.rs:90,119` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x596254`, `0x59a1c1`, `0x59a45d`, `0x5a69c0`, `0x5c7610` | `pose/mesh.rs:1,7,8,72` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x597785` | `pose/initialize.rs:234` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x597ca8` | `pose/events.rs:76` | +40 ms event window (`0x66d738` = 40.0) | ported | `crates/sims-sim/src/animator.rs:56` |
| `0x597e9d`, `0x597ea3` | `pose/clock.rs:140` | Layer clock (`0x597c96`) | ported | `crates/sims-people/src/animation.rs:321` |
| `0x598601`, `0x598609` | `pose/update.rs:176` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x598c71`, `0x599508`, `0x5995ed` | `pose/animator.rs:155,199,205` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x598f20` | `pose/skeleton.rs:1` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x5995e6` | `pose/animator.rs:247` | Model-matrix publish without sampling | deliberately dropped (D6) | graphics lifetime |
| `0x599634`, `0x5a0fcf` | `pose/refresh.rs:18,127` | Graphic refresh stamps | deliberately dropped (D6) | graphics lifetime |
| `0x5a1439` | `pose/geometry.rs:202` | Geometry after the HEAD hierarchy (`0x5a15f9` → `0x5a15de`) | ported | `crates/sims-vm/src/head.rs:589` |
| `0x5a1dc0`, `0x5d487b`, `0x5d4882` | `pose/model_material.rs:50,59,241` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x5a1eaa` | `pose/clothing/name_map.rs:2` | Name-map order (#739, `0x5a1ded..1ef4`) | ported | `crates/sims-content` (#739) |
| `0x5bb473` | `pose/clothing/name_map.rs:3` | Directory file map | ported | `crates/sims-content/src/index.rs:1231` |
| `0x5bbe3d` | `pose/clothing/name_map.rs:3` | Name-map/file-map order (#739, `0x5a1ded..1ef4`; file table `0x5bae22`/`0x5bb5f4`) | ported | `crates/sims-content/src/file_table.rs:12,112` |
| `0x5c39aa` | `pose/transform.rs:377` | Projection `0x5c39a0` | ported | `crates/sims-people/src/bob.rs:325` |
| `0x5c3a36` | `pose/transform.rs:304` | Float helper `0x5c3a20` | ported | `crates/sims-core/src/float.rs:582` |
| `0x5c4532`, `0x5c4584` | `pose/transform.rs:384` | Snap matrix | ported | `crates/sims-vm/src/primitives/snap.rs:197` |
| `0x5cf799`, `0x667458`, `0x66745c` | `pose/model.rs:6,49` | Graphic object lifetimes (meshes, materials, skeletons, bounds, stamps) | deliberately dropped (D6) | graphics lifetime |
| `0x5d480c` | `pose/material_texture.rs:96` | Material texture choice | ported | `crates/sims-people/src/appearance.rs:266` |
| `0x6d07a8` | `pose/movement/path.rs:10` | Walk table (`0x6d079c` range) | ported | `crates/sims-vm/src/animator.rs:152` |
| `0x6f76bc` | `pose/clothing/catalog_record.rs:100` | Global set around catalog loading | deliberately dropped (D3) | memory layout |

### F: Lot presenter (114)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x407441`, `0x407450`, `0x407455`, `0x407458`, `0x40745c`, `0x432658`, `0x43265d`, `0x43283b`, `0x432841`, `0x4aebe3` | `lot_presenter/physical_next.rs:46,48,50,51,52,53…` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x407650` | `lot_presenter/walls.rs:10` | Eight-direction table init | ported | `crates/sims-render/src/caps.rs:16` |
| `0x437cc2`, `0x438008`, `0x43800d`, `0x4380e1`, `0x4380e9`, `0x4380f0` | `lot_presenter/contained_slot.rs:39,41,42,43,44,45` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x461706`, `0x53f2bd` | `lot_presenter/level_geometry.rs:17` | Level geometry rebuild / invalidation | deliberately dropped (D7) | redraw plumbing; geometry is `crates/sims-render/src/scene/order.rs` |
| `0x461808`, `0x461857`, `0x461879` | `lot_presenter/visibility.rs:200` | Half-open rectangle enumeration for invalidation | deliberately dropped (D7) | redraw plumbing |
| `0x4686f7` | `lot_presenter/room_masks.rs:179` | Room mask bit by inverse rotation | ported | `crates/sims-render/src/cutaway.rs` |
| `0x484a6e`, `0x4ab789` | `lot_presenter/hover.rs:1,71` | Hover/interior cutaway test | ported | `crates/sims-render/src/cutaway.rs:137,287` |
| `0x49b0d6`, `0x4a7b22` | `lot_presenter/camera.rs:28` | Renderer +4 test | deliberately dropped (D7) | viewport |
| `0x49d24c`, `0x4c4388`, `0x4c4622` | `lot_presenter/terrain_clip.rs:1,185,186` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x49d7d1`, `0x49d880`, `0x49d887`, `0x49df77` | `lot_presenter/terrain_raster.rs:544,545,546,549` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x49e99b` | `lot_presenter/open.rs:86` | Cutaway set history clear | deliberately dropped (D7) | redraw plumbing |
| `0x49f628` | `lot_presenter/sprite_full.rs:1` | Blitter internals (SPR#/SPR2 streams, alignment, gradient packing) | deliberately dropped (D7) | the port draws with `crates/sims-render/src/canvas` |
| `0x49f949` | `lot_presenter/sprite_clipped.rs:1` | Blitter internals (SPR#/SPR2 streams, alignment, gradient packing) | deliberately dropped (D7) | the port draws with `crates/sims-render/src/canvas` |
| `0x4a7518` | `lot_presenter/room_masks.rs:337` | Dirty rectangles / view publication | deliberately dropped (D7) | redraw invalidation |
| `0x4a8d25` | `lot_presenter/motion/frame/displacement.rs:1` | Pending scroll in frame `0x4a8935`: the surface scroll (dropped, D7) and the camera-moved audio notice `0x4a8d38` (ported) | ported | `crates/sims-audio/src/player/ambient.rs:67-69`, `crates/sims-game/src/sound/feed.rs:627` |
| `0x4a8ddc` | `lot_presenter/motion/frame/displacement.rs:1` | Join in frame `0x4a8935`: reached from `0x4a8d12`/`0x4a8d20` (bypassing the audio call `0x4a8d38`) and after it; sets up the full-view redraw call `0x4a8de6` | ported | `crates/sims-game/src/game/drawing.rs:540` (full-view redraw) |
| `0x4ad4df`, `0x4ad548`, `0x4ad55b`, `0x4ad680`, `0x4ad6b2`, `0x4ad702`, `0x4ad715`, `0x4ad88f`, `0x4ad89b` | `lot_presenter/tile_scan.rs:318,319,320,321,322,323…` | Tile walk stage/pc table | deliberately dropped (D2) | capture cursors; the walk is `crates/sims-render/src/scene/order.rs:219` |
| `0x4aebc1`, `0x4cea33` | `lot_presenter/object_cutaway.rs:2,13` | Cutaway temporary hide of wall-hugging objects (`0x4aea88..0x4aebc6`) and its tool exemption `0x4cea33` | still to mine (S2) | S2 |
| `0x4aeebc`, `0x4af3a7` | `tests/native_row_tail.rs:51,54` | Test instruction tapes | deliberately dropped (D2) | capture cursors |
| `0x4af1c5`, `0x4af453`, `0x4af9cf`, `0x4b000b`, `0x4b0111`, `0x4b011a`, `0x4b012c`, `0x4b012f`, `0x4b0135`, `0x4b0138`, `0x4b0147`, `0x4b0155` | `lot_presenter/row_tail.rs:1,127,246,248,249,250…` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x4af529`, `0x4afb25` | `lot_presenter/floor_prep.rs:80` | Diagonal floor halves: both zero takes the tile's floor (`0x4af4e7..0x4af529`) | ported | `crates/sims-render/src/scene/floors.rs:86-98` |
| `0x4afa2a`, `0x4b004d` | `tests/native_row_contents.rs:43,44` | Test instruction tapes | deliberately dropped (D2) | capture cursors |
| `0x4b0333` | `lot_presenter/motion/cancel.rs:1` | Glide cancellation (`0x4b0355` clears the glide state) | ported | `crates/sims-game/src/game/pointer/camera.rs:55` (manual movement cancels a pan) |
| `0x4b6dad`, `0x4b71b5`, `0x6ef028` | `lot_presenter/sprite_gradient.rs:1,42` | Blitter internals (SPR#/SPR2 streams, alignment, gradient packing) | deliberately dropped (D7) | the port draws with `crates/sims-render/src/canvas` |
| `0x4b9564`, `0x4b9566`, `0x4b956e`, `0x4b9577`, `0x4b9582`, `0x4b9587`, `0x4b959b`, `0x4b95a7`, `0x4b95ac`, `0x4b95b2`, `0x4b95b6`, `0x4c1bc7` | `lot_presenter/palette_select.rs:132,133,134,135,136,137…` | Presenter stage/pc tables and capture cursors | deliberately dropped (D2) | capture cursors |
| `0x4bbd87` | `lot_presenter/sprite2_clipped.rs:2` | Blitter internals (SPR#/SPR2 streams, alignment, gradient packing) | deliberately dropped (D7) | the port draws with `crates/sims-render/src/canvas` |
| `0x4c451c` | `tests/native_terrain_clip.rs:35` | Test instruction tapes | deliberately dropped (D2) | capture cursors |
| `0x4c8450` | `lot_presenter/sprite_gradient.rs:4` | Gradient light byte: x87 × 255, + 0.5, `__ftol` (`0x4c8450..0x4c8461`) | ported | `crates/sims-render/src/light.rs:117` (`drawn_fraction`, f64 intermediates: residual R2) |
| `0x4c8461` | `lot_presenter/sprite_gradient.rs:4` | Gradient light byte (as `0x4c8450`) | ported | `crates/sims-render/src/light.rs:117` (R2) |
| `0x4c9b49`, `0x4c9bc4`, `0x4c9be7` | `lot_presenter/motion.rs:135,151` | Camera glide setters/getters (`0x4c9a27`) | ported | `crates/sims-game/src/game/mod.rs:162` |
| `0x4c9c0b`, `0x4c9c15` | `lot_presenter/centering.rs:1` | Camera glide setters/getters (`0x4c9a27`) | ported | `crates/sims-game/src/game/mod.rs:162` |
| `0x4c9edd` | `lot_presenter/room_masks.rs:24` | View height publication | deliberately dropped (D3) | memory layout |
| `0x4ced2e`, `0x4ced60` | `lot_presenter/camera_command.rs:1` | UI camera setters (`0x4ced58` floor change) | ported | `crates/sims-game/src/game/commands.rs:1343`, `crates/sims-audio/src/player/ambient.rs:69` |
| `0x53be48` | `lot_presenter/terrain_walls.rs:41` | Terrain under walls | ported | `crates/sims-render/src/lot.rs:59-68` |
| `0x53d76a` | `tests/native_wall_presentation.rs:181` | Test instruction tapes | deliberately dropped (D2) | capture cursors |
| `0x53e8c2` | `lot_presenter/level_geometry.rs:59` | OffsetRect overlap (patched bytes after `jmp 0x70f658` at `0x53e8bc`) | deliberately dropped (D7) | redraw plumbing |
| `0x53e8f2` | `lot_presenter/level_geometry.rs:59` | OffsetRect overlap | deliberately dropped (D7) | redraw plumbing |
| `0x53edd1`, `0x53edde`, `0x540d38` | `lot_presenter/walls/cutaway.rs:1,30` | Cutaway tile invalidations | deliberately dropped (D7) | redraw invalidation; the mask is `crates/sims-render/src/cutaway.rs` |
| `0x53f351` | `lot_presenter/walls/construction.rs:211` | Wall caps corner conversion | ported | `crates/sims-render/src/caps.rs:16,52,170` |
| `0x540480`, `0x5404a7` | `lot_presenter/level_geometry.rs:93,94` | Level geometry stage pc | deliberately dropped (D2) | capture cursors |
| `0x54051c` | `lot_presenter/open.rs:117` | Separate wall pass | ported | `crates/sims-render/src/scene/order.rs:6,24` |
| `0x5a98c0`, `0x5a9dd0` | `lot_presenter/sprite2_clipped/batch.rs:67` | Blitter internals (SPR#/SPR2 streams, alignment, gradient packing) | deliberately dropped (D7) | the port draws with `crates/sims-render/src/canvas` |
| `0x5cb029` | `lot_presenter/viewport.rs:35` | Surface dimensions | deliberately dropped (D7) | viewport |
| `0x6c724b`, `0x6c7250` | `lot_presenter/tile_scan.rs:14` | Draw-enable byte (value 1) | deliberately dropped (D8) | debug only |
| `0x6e4872` | `lot_presenter/walls.rs:58` | Eight-direction wall basis | ported | `crates/sims-render/src/scene/order.rs:6,24`, `crates/sims-render/src/caps.rs:16` |

### G: Not addresses (3)

| Addresses | Legacy file | What 1.91 does there (verified) | Disposition | Evidence |
|---|---|---|---|---|
| `0x4ccccd` | `object_catalog/move_tool/sell.rs:210` | Not an address: inside f32 0x3f4ccccd = 0.8 (the sell refund) | deliberately dropped (D9) | the regex also matches it in `docs/decisions/20261201-buy-mode-catalog-and-refund-parity.md` |
| `0x62f653` | `pose/properties/surface.rs:30` | Not an address: inside GUID 0xbf62f653 | deliberately dropped (D9) | matched inside that GUID in `docs/` |
| `0x67fc8f` | `create.rs:295` | Not an address: inside GUID 0x5c67fc8f | deliberately dropped (D9) | matched inside that GUID in `docs/` |
