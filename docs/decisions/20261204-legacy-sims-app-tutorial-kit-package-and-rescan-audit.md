# Legacy sims-app audit: the tutorial lesson table, the kit-package collection table and a full address rescan

*Decided 2026-12-04.*

- **Status:** Accepted (read-only audit; no code changes)
- **Scope:** `legacy-final:crates/sims-app` only. Nothing in `crates/`, `legacy/`,
  `docs/legacy-mining-audit.md` or `docs/roadmap.md` is changed here.
- **Follows:** `docs/legacy-mining-audit.md`, the `sims-app — stays`
  section, backlog items 3 (tutorial lesson table) and 4 (kit-package
  collection table), and its address-scan row.

Every claim below was checked in one of two places:

- **The 1.91 image** (`cache/harness-runtime/sims-image-00400000.bin`, base
  `0x400000`), by static disassembly only.
- **The installed Complete Collection content** (`cache/installs/cd-complete-collection`).
  Its chunks were parsed directly: FAR v1a, then the IFF, BHAV `0x8002`,
  BCON, OBJD (GUID at byte 28), and TTAB v9 field-compressed through the
  same decoder as `sims_formats::behavior`.

No live capture was taken. This document names no content: it uses numeric
IDs, GUIDs, addresses and generic descriptions only. The legacy code's own
names for the lessons and items are not repeated.

Notation:

- A Dialog (opcode `0x24`, `0x451552`) is written as its eight operand
  bytes `[op0..op7]`.
- An Expression (opcode `0x2`) is written as `lhs := rhs`, using the scope
  numbers of `crates/sims-vm/src/memory.rs`:

  | Scope | Meaning |
  |---|---|
  | 0 | my attribute |
  | 1 | stack object's attribute |
  | 4 | stack object's data |
  | 6 | global |
  | 7 | literal |
  | 8 | temp |
  | 9 | parameter |
  | 10 | stack-object ID |
  | 18 | my person word |
  | 25 | local |
  | 26 | tuning constant (BCON) |

- A call operand of all `0xff` passes the caller's temps.

## 1. Item 3 — the tutorial lesson table

### 1.1 Where it lives

Legacy: `startup_play/host_journey/tutorial_camera.rs` and
`startup_play/host_journey/tutorial_camera/go_here.rs`, under
`legacy-final:crates/sims-app/src/original_viewer/exploration/`.

Content: the tutorial controller object (OBJD 16807, GUID `0xc3249a1d`)
in `GameData/Objects/Objects.far`. Its dialog strings are `STR# 301`, and
its dialog icons are `BMP_ 5000..5024`.

The image tests the controller's GUID at three sites:

- `0x42844b` (`push`, for the instance lookup);
- `0x42845e` (`push`, for the definition lookup at `0x428466`);
- `0x436061` (`cmp eax, 0xc3249a1d`). This is the hidden-title test,
  already ported as `sims_ui::dialog::TUTORIAL_CONTROLLER`
  (`crates/sims-ui/src/dialog.rs:126`).

### 1.2 How 1.91 decodes a lesson dialog (`0x43601c`)

Setup reads the operands at `0x436085..0x4360ad` and `0x436279`:

| Field | Decode | Record | Port |
|---|---|---|---|
| kind | `op5 & 0x7f` | `+0x50` | `crates/sims-vm/src/primitives/dialog.rs` |
| large | `op5 >> 7` | `+0x6e` | `sims_ui::dialog::message::Presentation` |
| informs only | `op7 & 1` | `+0x68` | `primitives/dialog.rs` |
| modal | `(~op7) >> 7` | `+0x69` | `Presentation::from_operands` |
| icon mode | `(op7 >> 1) & 7` | — | `crates/sims-ui/src/dialog/load.rs` |
| message | `STR# 301` entry `op2` (1-based) | — | `load.rs` |

The icon mode selects the icon:

- **Mode 3** (`0x4362ca..0x4362ef`) uses `BMP_` `0x1388 + op1`, that is
  `5000 + op1`, from the caller's own file, through `0x43bfd8`.
- **Mode 2** (`0x4362f4`) uses the stack object's neighbor record
  (`0x425afe`).

Two flags come from the caller rather than the operands:

- **Anchored:** the caller is the interface-event owner (opcode 10,
  `0x44d906`).
- **Title hidden:** the caller's GUID is `0xc3249a1d` (`0x436061`).

The lesson dialogs use two operand-7 values:

- `op7 = 0x87` (135): informs, non-modal, icon mode 3.
- `op7 = 0x85` (133): informs, non-modal, icon mode 2.

All eight lessons have kind 4, a single button (`primitives/dialog.rs`:
"Kinds 0, 3, and 4 have one button").

### 1.3 The lessons, verified

Every row below was read from the controller's BHAVs. Rows marked *new*
fill the two lessons the legacy table left unpinned.

| # | Lesson (generic) | Tree, instr | Operands | Icon | Message | Legacy pin |
|---|---|---|---|---|---|---|
| L1 | first zoom-in | 4116, 1 | `[0,19,39,0,0,4,0,135]` | `BMP_` 5019 | 39 | (4116, 1) ✓ |
| L2 | second zoom-in | 4116, 4 | `[0,19,4,0,0,4,0,135]` | 5019 | 4 | *new* (legacy: unpinned) |
| L3 | edge pan | 4116, 9 | `[0,20,6,0,0,4,0,135]` | 5020 | 6 | (4116, 9) ✓ |
| L4 | right-drag pan | 4116, 10 | `[0,20,7,0,0,4,0,135]` | 5020 | 7 | *new* (legacy: unpinned) |
| L5 | rotate | 4116, 11 | `[0,15,8,0,0,4,0,135]` | 5015 | 8 | (4116, 11) ✓ |
| L6 | mode button | 4116, 20 | `[0,7,11,0,0,4,0,135]` | 5007 | 11 | (4116, 20) ✓ |
| L7 | person select | 4125, 1 | `[0,5,13,0,0,4,0,133]` | neighbor record (mode 2) | 13 | (4125, 1) ✓ |
| L8 | walk to a point | 4125, 3 | `[0,1,14,0,0,4,0,135]` | 5001 | 14 | (4125, 3) ✓ |
| M | mode-button explanation (modal) | 4097, 3 | `[0,7,12,0,0,4,0,6]` | 5007 | 12 | (4097, 3) ✓ |

Row M has `op7 = 6`: icon mode 3, modal, and not informs-only. It waits
for the player.

Row L7 differs only in the icon source. Its `op1 = 5` is not read in icon
mode 2.

Legacy `tutorial_camera.rs` pins seven origins (L1, L3, L5..L8 and M) and
six operand arrays (L1, L5..L8 and M). L3 has an origin but no operands, and
L2 and L4 have neither. Their operands above come from the installed
file. Its body digests are hashes of the text and are not repeated here.

### 1.4 Order, control targets and conditions (tree 4116)

Tree 4116 runs straight through, apart from wait loops. The control IDs
are interface button IDs:

| ID | Control |
|---|---|
| 2013 | zoom in |
| 2012, 2011 | the two rotate buttons |
| 2010 | mode switch |

UI Effect is opcode 34 (`0x44acff`). Its mode 0 highlights the control
whose ID is in the variable. Operand byte 4 bit 0 turns the highlight on,
and clear turns it off. Mode 0 then falls through into mode 1's portrait
path (`0x44ad61`), as `crates/sims-vm/src/primitives/ui_effect.rs` ports.

Each step's instruction branches to the next step's on true. A wait's
false branch returns to the lesson dialog it follows.

| Step | Instructions | What happens |
|---|---|---|
| 1 | 0 | local 0 := 2013 |
| 2 | 2 | highlight local 0 |
| 3 | 1 | L1 |
| 4 | 3 | call 4100(2); false → instruction 1 |
| 5 | 6 | clear local 0 |
| 6 | 25 | local 0 := 2013 |
| 7 | 5 | highlight local 0 |
| 8 | 4 | L2 |
| 9 | 8 | call 4100(3); false → instruction 4 |
| 10 | 7 | clear local 0 |
| 11 | 9 | L3 |
| 12 | 27 | call 4140(2); false → instruction 9 |
| 13 | 10 | L4 |
| 14 | 28 | call 4140(2); false → instruction 10 |
| 15 | 13 | local 0 := 2012 |
| 16 | 15 | local 1 := 2011 |
| 17 | 12, 16 | highlight local 0, then local 1 |
| 18 | 11 | L5 |
| 19 | 29 | call 4141; false → instruction 11 |
| 20 | 14, 17 | clear local 0, then local 1 |
| 21 | 18 | call 4104 |
| 22 | 30 | call 4147: true returns true; false → instruction 19 |
| 23 | 19 | local 0 := 2010 |
| 24 | 21 | highlight local 0 |
| 25 | 20 | L6 |
| 26 | 24 | temp 0 := BCON idx 128 (= 1) |
| 27 | 23 | call 4105 with the temps, so wait mode 1; false → instruction 19 |
| 28 | 22 | clear local 0 |
| 29 | 26 | call 4102(1); false → instruction 30 |
| 30 | 31 | call 4147: true returns true; false → instruction 26 |

Notes on the table:

- L1 and L2 wait on global 2 (4100), L3 and L4 on mode 7 (scroll), L5 on
  mode 6 (rotation), and L6 on mode 1.
- Tree 4097 runs 4139 and 4117 (instructions 0, 1), shows its own dialog
  at instruction 2, calls 4116 (instruction 10, true → 3) and then shows M
  at instruction 3.
  Legacy pins M as shown once control 2010 has been activated; that
  condition comes from legacy and was not re-derived here.
- Tree 4125 does the following:
  1. Copies attribute 6 into the stack-object ID (instruction 0).
  2. Highlights that person's portrait (UI Effect mode 1 on scope 10,
     instruction 2).
  3. Shows L7.
  4. Calls 4123, clears the highlight (instruction 20) and calls 4102(1).
  5. Shows L8 (instruction 3) with the same caller and stack object. This
     matches legacy's "handoff keeps the same caller and stack object".

The waits:

- **4100(n)** loops until `param 0 == global 2`. It calls 4138 between
  checks, then calls 4102(1). It returns false if 4138 or 4102 fails
  (instruction 2 or 1, false → 255).
  - Legacy and the controller agree that global 2 starts at 1 and steps
    to 2 and then 3 as zoom-in is pressed.
  - **The native writer of global 2 was not found** (see §4).
- **4140(n)** sets temp 0 := BCON idx 134 (= 7) and temp 1 := n, then
  calls 4142.
- **4141** sets temp 0 := BCON idx 133 (= 6) and temp 1 := 1, then calls
  4142.
- **4142(mode, n)** runs in three phases:
  1. It waits for a first match through 4105(mode) (instructions 0, 2).
  2. It re-arms (attribute 2 := mode) and sets local 0 := n × 20
     (instructions 1, 4, 11).
  3. It sleeps on global tree 280 (instruction 6) and counts local 0 down
     with operator 17 (instruction 5). Each further match (attribute 2
     back at 0, instruction 3) re-enters phase 2 and restarts the count.

  It ends in one of two ways:
  - **True:** when the count runs out, it clears attribute 2 and returns
    true. So it returns once n × 20 sleeps pass with no new match.
  - **False:** when attribute 1 is non-zero, it clears attributes 1 and 2
    and returns false (instructions 8, 10, 9).

  This is read from the instructions; no run was observed.
- **4105** first calls 4124 (instruction 0). It then sets attribute 2 :=
  the parameter and attribute 3 := 0, and loops on 4138 until attribute 2
  is 0. It returns false if 4138 fails (instruction 4), and 4142 passes
  that failure on before the first match (instruction 2).
- **4147** arms wait mode 1 on its own, so the calls at 4116 instructions
  30 and 31 also wait through the native protocol of §1.5.

`BCON 4097` = `[1,15,4,5,2,6,7,8,9,10,11,12,13,14]`. Scope-26 indices
128..141 therefore name wait modes 1, 15, 4, 5, 2, 6, 7, 8, 9, 10, 11,
12, 13, 14.

### 1.5 The native half: the interface wait check (`0x4764fe`)

The script half above talks to a native poll at `0x4764fe`.

`0x4d1901` (the lot-update pass) calls it before the idle loop
`0x46d9d6`. Legacy `original_viewer.rs:2058` records that order, and
`docs/decisions/20261130-pet-need-bars-pass-order-meter-rounding-and-object-column.md`
cites it.

Each poll does the following:

1. It reads the event owner (`0x444bb6`, registry `+0xa8`).
2. It publishes global 12 through setter `0x46d9c4` at `0x476548`.
   - The value is the resource ID of the last released button's bitmap
     (`[0x6fe9a4]+0xd8` → `+0x30`), or 0.
   - **Partly ported:** `sims_vm::selection::publish_waited_for`
     (`crates/sims-vm/src/selection.rs:80`) clears global 12 each step
     (`crates/sims-vm/src/boot/step.rs:260`) and publishes a
     replay-supplied bitmap ID (`crates/sims-vm/src/tick/end_of_update.rs:221-222`).
     The native poll instead samples the current button on every
     application pass, before an idle call that can run several updates.
     That sampling is not reproduced.
3. With an owner, it runs the owner's tree whose name is the string at
   `0x6c4e00` (the *wait-query* tree, looked up by name via `0x452bed`).
   - In the controller that is tree 4121. It counts attribute 7 up and
     returns false when attribute 2 is 0. Otherwise it returns true with
     temp 0 := attribute 2 and temp 1 := attribute 3.
   - A false result resets the baseline `[0x6c4db8]` to −1 (`0x47684a`).
4. On true, the mode is the owner's temp 0 (`+0x3a`) and the argument its
   temp 1 (`+0x3c`). Modes 1..15 dispatch through the jump table at
   `0x476860`:

| Mode | Handler | Matches when |
|---|---|---|
| 1 | `0x476594` | `[0x6f2a58]+0xb0` is non-null and `0x4cfc6e()` == 0 |
| 2 | `0x4765b3` → `0x4766c1` | the open panel's name (`+0x10c`) is the motives panel (`0x6c4de8`) |
| 4 | `0x47673c` | the last released button's image ID == the argument |
| 5 | `0x476765` | the argument's portrait (`0x4256f4`, `0x5ed65e`, `0x4e9753`, `0x4e92a8`) is the last released button's image (`[0x6fe9a4]+0xd8`, the same button as mode 4) |
| 6 | `0x4767d7` | the camera's rotation index `[[0x6e5528]+0x84]` (written modulo 4 at `0x4791c9`) differs from the baseline |
| 7 | `0x4767e4` | the scroll-attempt counter `[0x6e54f8]` (incremented at `0x4a81d2`) differs from the baseline |
| 8 | `0x476800` | the button from `0x47648c` / `0x47649e` has bitmap `+0x30` == the argument and `+0xe0` != 0 |
| 9, 11, 13, 15 | via `0x4765b3` | the open panel is the relationships (`0x6c29a4`), job (`0x6c29a0`), skills (`0x6c4df0`) or personality (`0x6c4df8`) panel |
| 14 | `0x47670e` | no panel is visible, or the visible panel's name pointer is null |
| 3, 10, 12 | `0x476851` | never |

Notes on the table:

- The open panel is `[0x6f3b2c]+0x158` with byte `+0xe0` != 0.
- For modes 6 and 7, a baseline of −1 is first set to the current counter
  and that poll fails. After that, the mode matches when the counter
  differs from the baseline.
- These panel names are interface identifiers in the executable, not
  content.

On a match, the poll runs the owner's tree whose name is the string at
`0x6c4dd8` (the *wait-hit* tree), which is tree 4122 in the controller. 4122 sets attribute 2 := 0 and notifies
(opcode `0x31`). The poll then resets the baseline to −1.

**Only step 2 is (partly) ported.** The wait-query / wait-hit protocol
is **not ported** in `crates/`: modes 1..15, the panel names, the
baseline and the two callback trees. The last ports of it were in
`legacy-final:crates/sims-vm/src/ui_owner/wait.rs` and
`legacy-final:crates/sims-sim/src/ui_wait.rs`, plus
`crates/sims-runtime/src/original_session/ui_wait.rs` on the
`legacy-final` branch.

### 1.6 What else the controller holds (still to mine)

The controller file has 49 Dialog instructions. The legacy lesson table
pins 9 of them (L1..L8 and M), which leaves 40. Legacy private-asset tests
also check the origin of a few of these (4125 instructions 7, 10, 12, 17
and 18). None of the 40 is decoded in `crates/`:

| Tree | Instructions |
|---|---|
| 4097 | 2 |
| 4098 | 5 |
| 4104 | 1, 6 |
| 4109 | 5 |
| 4113 | 2 |
| 4125 | 5, 7, 10, 12, 17, 18 |
| 4126 | 1, 4, 5, 6, 8, 10 |
| 4128 | 7 |
| 4130 | 1 |
| 4133 | 5 |
| 4135 | 1, 3, 9, 13, 14, 19, 22, 25, 27, 29, 30, 39, 43 (13 dialogs) |
| 4136 | 1, 5, 11, 13 |
| 4137 | 1, 5 |

These are content script run by the ported VM (opcodes 34, 36 and 10 are
ported). They need no table of their own. Not all of them depend on
§1.5. For example, 4097 instruction 2 is shown before 4097 calls 4116,
and L1/L2 wait on global 2 through 4100 and 4138. But every wait through
4105, 4142 or 4147 (modes 1..15) needs the wait-query / wait-hit
protocol.

## 2. Item 4 — the kit-package collection table

### 2.1 Where it lives

Legacy: the kit module under the same `startup_play/` directory. It has
three files: the module root (the package, delivery actor and content
GUIDs, and the first offer's flow), `collection.rs` (`ITEMS`, `EFFECT`) and
`opening_restore.rs`.

Content: the FAR of the seventh numbered expansion directory in the
install. Every GUID legacy names was found there as an OBJD:

| GUID | Role (generic) | OBJD chunk |
|---|---|---|
| `0x197cdb3c` | the kit package | 16808 |
| `0x44a86a6c` | the delivery actor (a person object) | 128 |
| `0x0a87e8cf` | content object 1 | 16807 |
| `0x552a8297` | content object 2 | 16808 |
| `0x8ec5750d` | content object 3 | 16808 |
| `0x2baa0029` | content object 4 | 16807 |
| `0x99e81bec` | inventory token, kind 7 (the currency token) | 16907 |
| `0x1fec6005` | inventory token, kind 7 | 16906 |
| `0x7ac1442e` | inventory token, kind 8 | 16831 |
| `0x7aa53f96` | inventory token, kind 8 | 16830 |
| `0x7bcb0f36` | inventory token, kind 8 | 16835 |
| `0xa79366fd` | the effect object | 16808 |

The delivery actor's file creates the package (BHAV 4101, instruction 1:
opcode `0x2a` with GUID `0x197cdb3c`).

### 2.2 The package's offers (TTAB 129, version 9)

| Entry | Action tree | Test tree | Flags | Menu string | Autonomy |
|---|---|---|---|---|---|
| 0 | 4097 (first offer) | 4098 | 0 | 0 | 100 |
| 1 | 4104 | 4106 | 0 | 4 | 50 |
| 2 | 4112 | 4127 | `0x10` | 5 | 100 |
| 3 | 4124 | 4128 | `0x10` | 6 | 100 |
| 4 | 4125 | 4130 | 0 | 7 | 100 |
| 5 | 4126 | 4129 | `0x10` | 8 | 100 |
| 6 | 4105 (removal) | 265 (global) | `0x80` | 9 | 50 |

Flag meanings:

- `0x10` rules the entry out for a child (`0x458443`, ported as
  `entry::NOT_CHILD`, `crates/sims-vm/src/autonomy.rs:163`).
- `0x80` means the entry is never autonomous (`entry::NOT_AUTONOMOUS`).
- Legacy's requirement that entry 0's flags & 16 be 0 holds: its flags are 0.

### 2.3 The package's attributes and the collection routines

**Init (4114).** Sets attribute 7 := 0 and attributes 0..4 := 1.

**First offer (4097).** It returns false if attribute 7 == 1 (instruction 0),
and also when walking to the package (4099, instruction 2) fails
(false → 12). Otherwise it creates one instance of each content object
with opcode `0x2a`:

| Instruction | GUID |
|---|---|
| 15 | `0x0a87e8cf` |
| 17 | `0x552a8297` |
| 9 | `0x8ec5750d` |
| 8 | `0x2baa0029` |

A failed create skips ahead rather than retrying: instruction 15 false →
9, which skips 17. Then attribute 7 := 1 (instruction 7). Attributes 0..4 are not touched,
which matches legacy's check that attributes 0..4 stay 1 during this offer.

**Each collection routine:**

1. Returns false if stack-object data 8 has flag 6 set (instruction 0).
2. Walks to the package (4099).
3. Clears its attribute.
4. Adds tokens with Manage Inventory (opcode 51, `0x4552f8`). The port is
   `crates/sims-vm/src/primitives/inventory.rs`. Every add here uses
   operation 0, and the owner is the caller.
5. Calls 4096 ("is empty": attribute 7 == 1 and attributes 0..4 all 0). If
   the package is empty, it calls 4105.

| Tree | Attribute cleared | Inventory operands | Kind | GUID | Count |
|---|---|---|---|---|---|
| 4104 | 4 | `[0,7,0x03,0x09, ec 1b e8 99]` | 7 | `0x99e81bec` | 35 (flag `0x2`: temp `(0x0903>>2)&3` = temp 0 := BCON idx 640 = `BCON 4101[0]` = 35) |
| 4112 | 0 | `[0,7,0x01,0x09, 05 60 ec 1f]` | 7 | `0x1fec6005` | 1 |
| 4124 | 1 | `[0,8,0x01,0x09, 2e 44 c1 7a]` | 8 | `0x7ac1442e` | 1 |
| 4125 | 2 | `[0,8,0x01,0x09, 96 3f a5 7a]` | 8 | `0x7aa53f96` | 1 |
| 4126 | 3 | `[0,8,0x01,0x09, 36 0f cb 7b]` | 8 | `0x7bcb0f36` | 1 |

This matches legacy `collection.rs` `ITEMS` row for row.

Additional facts the legacy table did not carry:

- **Overhead number.** 4104 also sets my person word 1 :=
  −(35 + 20000) = −20035 (instructions 14 → 15 → 16 → 12). That is the
  overhead number kind "below −20000" (`0x4a69aa`, ported in
  `crates/sims-ui/src/overhead.rs:10`), showing 35.
- **Sound.** 4104 plays sound event 300 (opcode `0x17`).
- **Dead instruction.** 4104 instruction 7 (a kind-8 add of `0x7ac1442e`)
  is unreachable: no other instruction branches to it, and both its own
  branches target itself.
- **Removal (4105).** It creates the effect object `0xa79366fd`
  (instruction 16, opcode `0x2a`). Legacy describes this as "after the
  last item the effect object … the package's removal is checked".
- **Tag handler (4100).**
  - Parameter 301 runs instructions 0 → 2 → 1 → 7 → 6: temp 0 :=
    `BCON 4100[1]` (= 1), call 4123, temp 0 := 1, call 4101, and return
    true. No dialog is shown.
  - Parameter 302 runs 0 → 3 → 5 → 9 → 4 → 8: temp 0 := `BCON 4100[2]`
    (= 2), sound 312, call 4123, then Dialog instruction 8,
    `[0,0,2,0,0,0,1,0]`. That is kind 0, message 2, operand 6 = 1, operand
    7 = 0 (modal, not informs-only, icon mode 0). This is legacy's "the
    owned-package modal from tree 4100, instruction 8".
  - Any other parameter returns true.

### 2.4 What the executable knows

Of the twelve GUIDs, only the two kind-7 tokens appear in the image, and
only as immediates:

| GUID | Site | Function | Status |
|---|---|---|---|
| `0x99e81bec` | `0x4102e3` | `0x410282`, a family's token total | ported: `crates/sims-vm/src/lifecycle/move_in.rs:72`, `crates/sims-vm/src/travel/tokens.rs` |
| `0x99e81bec` | `0x5564ab` | `0x556467`, deducting tokens across a family | ported: `crates/sims-vm/src/lifecycle/move_in.rs:154`; also cited at `crates/sims-vm/src/lifecycle.rs:137` |
| `0x99e81bec` | `0x4fa6d2` | case 98 of the switch at `0x4f8815`: jump table `0x4fa8d0`, entry at `0x4faa58` → `0x4fa672` | **still to mine** (see below) |
| `0x1fec6005` | `0x4eb09d` | `0x4eb072` | **still to mine** (see below) |

The `0x4f8815` case checks a count of 0..10000 (`cmp edi, 0x2710`) and the
selected person (`0x4e986d`). It then adds that many kind-7 `0x99e81bec`
tokens to the person's inventory (`0x42571f` → `0x42a8a1` → `0x41f38d`).
No crate cites `0x4fa672` or `0x4fa6d2`.

`0x4eb072` returns whether a person holds any kind-7 token of
`0x1fec6005` or `0xc522329f`. It sums both `0x41f660` counts and tests
the sum for non-zero. Its only caller is `0x4d94b0`. No crate cites
`0x4eb072`.

The other ten GUIDs, the package's attributes and the collection order
are content-side facts. They are verified against the installed files
above, not against the executable. The ported VM runs them as script.

## 3. Full bare-address rescan of `legacy-final:crates/sims-app`

The scan covers all of `legacy-final:crates/sims-app` and cross-checks against
`crates/` and `docs/` at `7d356576b`. It matches every 6-hex-digit token
`[4-6][0-9a-f]{5}`, whether it carries a `0x` or `0x00` prefix or none,
with no digit before it and no hex digit after it.

Two kinds of match are handled specially:

- **Kept: addresses glued to a word.** Legacy comments often write an
  address straight after a word, as in "native60b793" or "suspended44123f".
  The letters before such an address may be hex letters, so they are not
  treated as part of the token.
- **Reviewed by hand: tokens after three or more hex characters.** There
  are five such tokens.
  - Four are digest tails in test data, and are dropped.
  - One is the address glued after "suspended" (`0x44123f`), whose ending
    is itself hex. It is kept.

Earlier passes missed some addresses for two reasons:

- the audit's `\b` boundary skips `0x`-prefixed addresses;
- a strict no-hex-letter-before rule skips glued ones, because words like
  "native" end in a hex letter.

The scan finds **45 distinct addresses**. Every one is accounted for
below:

- §3.1: 28 cited in `crates/`.
- §3.2: 9 cited only in `docs/`.
- §3.3: 8 that neither the audit's list nor the first pass of this scan
  caught.

Several in §3.1 and §3.2 also appear glued to a word somewhere. The
grouping follows citation status, not how the token was written.

### 3.1 Cited in `crates/` (28): ported (one partly)

The first non-test hit of each is listed:

| Address | Live path |
|---|---|
| `0x45d20b` | `crates/sims-vm/src/orders.rs:19` |
| `0x46d553` | `crates/sims-game/src/app/ticking.rs:178` |
| `0x4764fe` | `crates/sims-vm/src/boot/state.rs:9`. **Partial:** global 12 only; see §1.5. |
| `0x485a2e` | `crates/sims-game/src/game/mod.rs:370` |
| `0x487d3d` | `crates/sims-game/src/game/mod.rs:357` |
| `0x4933dc` | `crates/sims-game/src/game/buy_mode.rs:562` |
| `0x4ce390` | `crates/sims-game/src/game/drawing.rs:65` |
| `0x4ce41b` | `crates/sims-ui/src/hud/controls.rs:370` |
| `0x4ce81c` | `crates/sims-game/src/hud/household.rs:112` |
| `0x4e9753` | `crates/sims-ui/src/dialog/icons.rs:82` |
| `0x4e986d` | `crates/sims-game/src/game/commands.rs:1196` |
| `0x4ea6a6` | `crates/sims-ui/src/needs_history.rs:10` |
| `0x50a8ec` | `crates/sims-ui/src/needs_history.rs:47` |
| `0x51376e` | `crates/sims-ui/src/hud/draw.rs:386` |
| `0x5137e2` | `crates/sims-ui/src/hud/draw.rs:58` |
| `0x51b366` | `crates/sims-ui/src/hud/draw.rs:19` |
| `0x523fe3` | `crates/sims-ui/src/dialog.rs:10` |
| `0x524257` | `crates/sims-ui/src/dialog.rs:10` |
| `0x534fe5` | `crates/sims-ui/src/dialog/layout.rs:104` |
| `0x5351cc` | `crates/sims-ui/src/dialog/layout.rs:256` |
| `0x535266` | `crates/sims-ui/src/dialog.rs:10` |
| `0x53a0b6` | `crates/sims-ui/src/hud/layout.rs:93` |
| `0x58a178` | `crates/sims-sim/src/world/person_state.rs:155` |
| `0x590cb8` | `crates/sims-vm/src/outfits/dress.rs:69` |
| `0x599427` | `crates/sims-sim/src/world/person_state.rs:96` |
| `0x59db2f` | `crates/sims-vm/src/animator/base.rs:382` |
| `0x5de13f` | `crates/sims-ui/src/tutorial.rs:11`; `crates/sims-game/src/game/ticking.rs:1283` |
| `0x60b97f` | `crates/sims-ui/src/font.rs:4` |

### 3.2 Cited only in `docs/` (9): classified

| Address | What it is (checked in the image) | Disposition |
|---|---|---|
| `0x48bce9` | An undo-record method. It tests `[this+0x38] == 3`, the sell kind, then works through `+0x40`, `+0x64` and the child list `+0x2c..+0x30`. | **Ported** through its siblings. `BuyActionKind::Sell` (kind 3) is in `crates/sims-vm/src/buy/types.rs:24-33`, which cites `0x48ba19`, `0x48bcc2`, `0x48bd21` and `0x48bdfe`. The sale's detached-object behaviour is in `crates/sims-vm/src/buy/commit.rs:144-148`. Legacy mentions it in a private-asset test and in `original_viewer/exploration/buy_edit_cycle.rs:1254`. |
| `0x4d1901` | The lot-update pass, with an SEH prologue. It calls `0x4764fe` at `0x4d1a8b`, then the idle loop `0x46d9d6` at `0x4d1ab3`. | **Partly ported.** The idle loop is cited in `crates/sims-game/src/game/ticking.rs:773` and `crates/sims-sim/src/speed.rs:16`. The wait check before it is only partly ported (global 12, §1.5). |
| `0x4efabc` | A large SEH-framed interface builder that pushes resource 3008 (`push 0xbc0` at `0x4efe3b`); legacy says it binds 3008 as the dialog frame style. | **Ported**: `crates/sims-ui/src/dialog.rs:86` (`BACKGROUND = 3008`) and `crates/sims-ui/src/dialog/message.rs:89-137`. |
| `0x5134bf` | Legacy calls it the motive meter's extent (`push ebp`, `this+0x1a4`). | **Ported** as the meter width `min(60, round((v+100)·0.3))`: `crates/sims-ui/src/hud/draw.rs:58-77`, which cites the meter chain `0x513c39` → `0x5138a2` → `0x5137e2`. |
| `0x5160f0` | The options panel's draw, which draws its dividers (`0x516153..0x5161fa`). | **Ported**: `crates/sims-ui/src/options/layout.rs:146`. |
| `0x590ca9` | The guarded appearance refresh in the person's draw routine: `and byte [eax], 0` clears the stale byte (`+0xd8`), then the virtual call `+0x14`. The dressing call at `0x590cb8` follows it. | **Ported**: `crates/sims-vm/src/frame.rs:224-225` (`read_appearance_if_stale`). The following `0x590cb8` path is at `frame.rs:227` and `crates/sims-vm/src/outfits/dress.rs:69`. |
| `0x599469` | Attachment lifetime, the sibling of `0x599427`. | **Ported**: `crates/sims-people/src/appearance.rs:82`; `crates/sims-sim/src/world/person_state.rs:96`. `docs/decisions/20261202-sims-vm-batch-4-final-191-parity.md` row 4 cites it. |
| `0x607d9e` | The general font lookup and loader (SEH prologue, `ebp+0x14`). Legacy uses it for the dialog body's font. | **Ported** as font loading by size in `crates/sims-ui/src/art.rs:14`, `:98`. The dialog's size choice is `BODY_FONT = 12` (`crates/sims-ui/src/dialog/layout.rs:5-7`), and the metrics (`0x60b97f`) are in `crates/sims-ui/src/font.rs:1-17`. |
| `0x677180` | **Not an address of code.** It is the font class's vtable, stored as the object's first word in the constructor at `0x60b06a` and the destructor at `0x60b121`. | **Deliberately dropped.** Legacy `tutorial_font.rs:246` only uses it to recognise a captured native font object; there is no behaviour. **Correction:** the audit row calls it "CPython ABI in `native/window_owned_child_python.c`", but that file does not contain it. |

### 3.3 Missed by earlier scans (8): classified

| Address | Legacy site | Disposition |
|---|---|---|
| `0x4256f4` | `original_viewer.rs:1857` | **Ported**: neighbor record by 1-based slot, `crates/sims-sim/src/neighbors.rs:164`. |
| `0x46d9d6` | `original_viewer.rs:2058` | **Ported**: the idle loop, `crates/sims-game/src/game/ticking.rs:773`; `crates/sims-sim/src/speed.rs:16`. |
| `0x5139dc` | `original_motives.rs:1` | **Ported, uncited.** The meter palette function pushes `0xd10000`, the red end `[209,0,0]`. That palette is in `crates/sims-ui/src/hud/draw.rs:58-77` (`meter`), which cites the chain beside it but not `0x5139dc`. |
| `0x589d47` | `original_viewer_ground_tests.rs:243` | **Ported**: the animator's route result, `crates/sims-vm/src/animator/walk.rs:394`; `crates/sims-vm/src/primitives/look_towards.rs:22`. |
| `0x58dc72` | `original_viewer_ground_tests.rs:242` | **Ported**: the animator tick (virtual `+0x50`), `crates/sims-sim/src/animator.rs:4`; `crates/sims-render/src/scene/held.rs:33`. |
| `0x60b620` | `tutorial_dialog.rs:144` | **Ported**: line fitting, `crates/sims-ui/src/font.rs:154`, `:230`, `:260`. |
| `0x60b793` | `tutorial_dialog.rs:194` | **Still to mine** (owner `sims-ui`, `font.rs`). See below. |
| `0x44123f` | `original_viewer_sale_tests.rs:531` | **Ported**: immediate removal, `crates/sims-vm/src/removal.rs:12`; `crates/sims-vm/src/boot/interactions.rs:239`. |

`0x60b793` is the font class's line count, at vtable slot `+0x64`
(pointer at `0x6771e4`, in the vtable `0x677180`).

- With a width of 0 it returns 1 (`0x60b7a5..0x60b7b6`).
- Otherwise it counts lines by calling slot `+0x60` (fit) until the text
  is used up.

It has a caller. Dialog layout calls slot `+0x64` at `0x5352e0`, with the
width left beside the icon (`[esi+0x50]` minus the icon's width).

The port counts fitted lines there instead (`text_box`,
`crates/sims-ui/src/dialog/layout.rs:87`, through `Font::break_lines`,
`crates/sims-ui/src/font.rs:247`). It has no zero-width rule. At width 0,
`break_lines` gives:
- 0 lines for empty text;
- 1 for a single word;
- several for longer text.

1.91 gives 1 in every case. That residual is recorded here, not fixed.

### 3.4 Corrections to the audit's `sims-app` address row

These are recorded here and not applied, because this ADR must not edit
`docs/legacy-mining-audit.md`:

1. The `0x677180` origin is wrong, as in §3.2.
2. "5de13f … its behavior is unported (backlog 1)" is stale. The marker
   was ported by #516 and re-read by #754
   (`crates/sims-ui/src/tutorial.rs`). The audit's own backlog item 1 is
   marked closed.
3. The audit's bare-hex list misses `0x5139dc`, `0x589d47`, `0x58dc72`,
   `0x60b620`, `0x44123f`, `0x4256f4` and `0x46d9d6`, all ported (§3.3).
4. It calls `0x60b793` "a trivial edge case". It is the font's line-count
   method, and its zero-width rule is unported (§3.3).

## 4. Unported knowledge found

| # | What | Owner | Addresses |
|---|---|---|---|
| 1 | **The interface wait protocol.** The wait-query / wait-hit trees (names at `0x6c4e00` / `0x6c4dd8`), modes 1..15, the baseline and the panel-name matches (§1.5). Every 4105/4142 wait (L3..L6 and later lessons) goes through it. Global 12 sampling is only partly ported. | `sims-vm` (owner trees, temps, baseline) with `sims-ui` / `sims-game` (panel, button and counter state) | `0x4764fe`, `0x476860`, `0x6c4db8`, `0x6c4e00`, `0x6c4dd8`, `0x47648c`, `0x47649e`, `0x4cfc6e` |
| 2 | **The writer of global 2.** It is the zoom step the lessons wait on (1 → 2 → 3). Neither setter `0x46d9c4` nor a direct `+0x14` store into the global block was found writing it. | `sims-vm` / `sims-game` (camera) | to find |
| 3 | **The two counters wait modes 6 and 7 read.** The rotation index `[[0x6e5528]+0x84]` is written modulo 4 at `0x4791c9`. The scroll-attempt counter `[0x6e54f8]` is incremented at `0x4a81d2`. Neither is ported as a wait input. | `sims-game` (camera input) | `0x4791c9`, `0x4a81d2`, `0x6e5528`, `0x6e54f8` |
| 4 | **The 40 other controller dialogs** (§1.6). They are content; most sit behind waits that need #1. | `sims-vm` (runs them) | — |
| 5 | **The token-holding predicate `0x4eb072`** (§2.4). Its caller `0x4d94b0` is uncited. | `sims-ui` / `sims-vm` | `0x4eb072`, `0x4eb09d`, `0x4d94b0` |
| 6 | **Case 98 of `0x4f8815`**, which adds up to 10000 currency tokens to the selected person (§2.4). | `sims-game` (command input) / `sims-vm` | `0x4fa672`, `0x4fa6d2`, `0x4faa58` |
| 7 | **The font's line count, `0x60b793`.** A width of 0 gives 1, and dialog layout reaches it at `0x5352e0` (§3.3). | `sims-ui` (`font.rs`, `dialog/layout.rs`) | `0x60b793`, `0x6771e4`, `0x5352e0` |
| 8 | **A stale comment.** `crates/sims-ui/src/dialog/load.rs:294` says icon mode 3 loads `BMP_` `1000 + operands[1]`. The image (`0x4362ca..0x4362ef`, `0x1388 + op1`) and the code beside it (`ICONS = 5000`, `crates/sims-ui/src/dialog.rs:76-78`) both use **5000**. | `sims-ui` (comment only) | `0x4362ca` |

Two things legacy holds are **deliberately dropped**:

- **Harness-only data:**
  - frame budgets (256 per transition, 2048 in total);
  - the house-7 fixture's person 105 and neighbor 48;
  - the right-drag `+32,+16`;
  - the edge-pan recovery choice.

  These are fixture facts about the old harness, not the original's rules.
- **Two incidental dialogs from another object's file** that legacy pinned
  alongside the kit flow.

## Consequences

- **Items 3 and 4 close as specification.** The lesson and collection
  tables above are the 1.91-verified record. Nothing needs to be copied
  out of `legacy-final:crates/sims-app` for them, because both are content
  script that the ported VM runs.
- **The tutorial will not progress past L1 in the port until §4 #2
  lands, nor past L3 until #1 does.** Both are now recorded with addresses
  and owners.
- **Address bookkeeping.** All 45 `sims-app` addresses are accounted for:

  | Count | Disposition | Where |
  |---|---|---|
  | 27 | ported, cited in `crates/` | §3.1 |
  | 1 | partly ported (`0x4764fe`: global 12 only) | §3.1 |
  | 7 | ported, through their siblings or callers | §3.2 |
  | 1 | partly ported (`0x4d1901`: its wait-check half) | §3.2 |
  | 1 | dropped as not code (`0x677180`) | §3.2 |
  | 7 | ported (one, `0x5139dc`, uncited) | §3.3 |
  | 1 | still to mine (`0x60b793`) | §3.3 |
