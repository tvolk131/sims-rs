# Cutaway, wall rows, draw order, level fade, pet clips and the head slot

*Decided 2026-11-28.*

Follow-ups of #301 (cutaway), #486 (night walls and glide), #502 and #506
(slot 1 and pets). Every item was read in `Sims.exe` Complete Collection
1.91 before it was written. The changes are in `sims-render` and
`sims-people`, with the ratchet's hashes and floors re-pinned in
`sims-game`'s `tests/ratchet.txt`. The public API only grows, but `Focus`
and `Definition` each gain a public field (`tool`, `animated`), so a
literal that names every field has to name the new one. None in this
workspace does.

## The cutaway mask

**Who sends `0x85`.** The house's handler `0x41637f` routes it at
`0x416488` to `0x466f0c(0)`, which builds every room's part of the mask on
every level. There are five senders, and none is in live play:

| sender | what it is |
|---|---|
| `0x485035` | a terrain tool's release (vtable `0x667c4c`) |
| `0x491f59` (in `0x491d47`) | a terrain edit being applied (vtable `0x667ad4`) |
| `0x4921ff` (in `0x4920f5`) | terrain undo (`0x492217`) and redo (`0x492241`) |
| `0x47b281` (in `0x47b22a`) | the terrain, on messages `0xbd` and `0xbe` |
| `0x4a54cb` | a debug cheat |

So a terrain edit, its undo and its redo build the parts at the zoom shown:
`Focus::masks_built_at` becomes None. That is the game's to do (below).
The object manager also takes the message (`0x443045`): it runs every
object's virtual function `0x74` (`0x443499`), which refreshes each person
(`20261201-signal-parity-0x87-0x106-0x85.md`).

**Rooms whose `+0x34` is 0.** The field says the room number is in use. It
is cleared for all rooms when they are numbered again (`0x4678c6`) and set
for those found (`0x467077`, `0x4681f4`, `0x466d0a`). `0x466f0c`,
`0x466c3c` and `0x466ba3` skip a room with 0, so a retired number keeps the
part it last had. The combiner does not test the field, so such a part can
still be put in the mask by the pointer's list (`0x4aba2f`) or the selected
Sim's room (`0x4abaef`) until the list moves on. **Not modeled:** we build
a room's part from the lot as it is, and a retired number has no tiles.
Keeping it needs the history of each room's part, which neither the lot
nor `Focus` holds.

**The tool in hand changes the mask** (new: `Focus::tool`, `Tool`). Before
the combiner reads the pointer it calls the tool's (`0x6e54fc`) `+0x44` on
it (`0x4abd55`), and last, with the pointer's tile on the lot, its `+0x40`
(`0x4abf79` to `0x4abfae`). The base method `0x492c14` acts only if the
tool's `+0x28` is set and the tile is an inner one: it marks the tile, and
clears the tile behind each of its two far walls where it has one, so those
walls stand and can be worked on.

- The wallpaper tool (vtable `0x667dfc`, flag set at `0x489eb6`) acts at
  the pointer's tile. Its `+0x44` (`0x48adc4`) moves the pointer down by
  `100 >> (3 - zoom level)` pixels first, for the pointer's square too.
- The object tool (vtable `0x667cd0`) sets the flag for a type whose
  definition word at `+0x8a` is 1, a door (`0x48595a`, `0x48796c`,
  `0x487b4e`). Its `+0x40` (`0x487fa3`) picks among the held object's parts
  on inner tiles: a part further on either view axis than the one kept
  takes its place, with its level (`0x48810c`). The walls stood are those
  of that level (the tile's third byte reaches the wall read at
  `0x492c7d`), not the level shown, so `Tool::Door` names each part's
  level too.

The tile passed is the far end of the pointer's square, four tiles back
from the tile under the lowered pointer and moved onto the lot along the
view's diagonal (`0x4abe2d` to `0x4abe85`, passed at `0x4abfa8`). It is not
a pick of the terrain under the pointer, so on a slope, or with the
pointer just off the lot, it is another tile than a pick gives.

**Unverified:** no capture of the original with either tool was compared.

## What a wall draws where its pattern is empty

The plain masked wall blits (`0x4c4907`, `0x4c4a77`) decode the shape's row
into `0x6c76b8` and the pattern's into `0x6f0ae8`, test the shape only, and
never clear the colour buffer. The pattern's decoder steps over transparent
runs (`0x4ba6bf`). So a pixel the shape holds and the pattern leaves empty
takes what an earlier row left in that column, of this wall or of the last
plainly lit wall before it. A row whose shape is empty decodes nothing
(`0x4c4996`). Blits a lamp's pool lights use other buffers (`0x4b7630`,
`0x4b7420`, `0x4b780d`). Ported in `sims_render::wall_rows`, with the
mid-run caps passed through in the original's place (`0x53e3c0` to
`0x53e770`). **Not modeled:** what the buffer holds when a level's walls
start (it starts empty), and the corner records' blits, which follow every
run (`0x53c227`).

## The order objects are drawn in

This replaces the far-to-near order of
`20261126-render-held-attachments-censor-walls-glide.md` and earlier
entries between objects in no slot.

- An object is in a slot only while its container word names an object
  there is (`0x4325b5`, which stops where `0x432719` finds no holder). One
  whose holder is gone stands on its tile like any other.
- What stands still is drawn first, by the walk of the tiles (`0x4ad4bd`,
  `0x4ad8ac`): by `x + y`, then `x - y`, in the view. A tile's objects come
  in the order the lot links them, by word 26 (`0x4ae9fe` to `0x4aebe8`,
  `0x432656`). The 6 pixels the presenter's tile key lost before were this
  chain.
- What moves is drawn after (`0x4aa1d7`): an object whose definition word
  101 has bit 0 set, or whose own slot list names one (`0x4aacb9`,
  `0x4aad93` to `0x4aae01`; what the held object's words say is not
  read). Same tile key (`0x44054c`).

**Not modeled:** an object also counts as moving for a second of real time
after any change to it or to what it holds (`0x434101`, `0x434657`, back at
`0x4aaedd`). That is the 78 px column at x 486 and 487 of
`near-r3-down-0816`, the near-zoom walls-down counter: the stool and the
counter swap order when the stool counts as moving. People and bobs are
drawn before the moving sprites (`0x4a9443`, then `0x4a94ab`); ours come
after the lot's objects, with depth deciding nearly all of it.

## Light

- **The level's fade** (`LevelFade`): a person's level goes to a new one
  over 250 ms from the level drawn at that moment, if it differs by more
  than 0.001 (`0x590ddb` to `0x590e13`, `0x5929ff`, `0x586dce`,
  `0x592a5d`, `0x671ec0`), by the game's clock `0x6e54e0`. With the clock
  at 0, a still frame, it is taken at once. The original keeps the fade
  in the animator whether or not it is drawn; ours ends when a person
  leaves the lot's animators.
- **The full-light flag:** object `+0x114` bit 0, set at `0x48c8cf` for the
  object under the pointer or with its menu open. A person with it goes to
  level 1 by the same fade (`People::set_pointed`). An object's sprite is
  drawn with the palette at `+0x620` by it (`0x437a9c`): **not ported.**
- **Lamp pools and room lamps on people** were read again and are as
  ported (`pools.rs`, #241). Nothing was missing.
- **The cut-wall trims near the stairs in the night shot:** no longer
  differ. The night scene leaves the house out because the live run had a
  fire ours has not. With the cutaway looking at the room the screenshot
  shows (a probe, not kept), 7,092 of the box's 83,460 pixels differ,
  against 17,232, and every one seen is an object or a Sim one run has and
  the other has not, or what shows through a window behind it. The walls,
  the trims on their tops and the rooms' light are alike. The two spots on
  the grass at (795, 472) and (764, 490) are small animals we do not draw.

## Pets' clips

The animator's base update (`+0x58`, `0x590430`) starts clip 3, 1 or 2 for
postures 0, 1 and 2 (`0x59048c` to `0x5904a1`), and nothing when the clip
has no name (`0x5904af`). The name comes from (`0x592625`, `0x59db2f`):

1. the person type's own STR# 150 (`0x457b84`), or, for a person in a pool
   (word 64), the global 158 plus sex, or 160 for a child;
2. the global 151 up to age 17 (word 58), else 152 plus bit 0 of word 65;
3. the global 150.

An empty name counts as none. The tables are read as the original's
loader reads them (`0x46feac`, `StringTable::parse_chunk` in the
resource's byte order), with the first language's entries in its order:
each run of one language counts from its start again, and an entry goes
in at its place in its run, so a later run goes in front (`0x46ffcc` to
`0x470069`, `0x470482`). A pet's type brings its own table, so a pet
with no saved clip takes its own kind's and not the adult's
(`Cast::base_clip`). When no table names one, an adult or a child keeps the
standing loop used before, and any other skeleton gets no layer.

## The head slot and what shows

- **The bone is `HEAD`.** The person constructor (`0x45962b`) gives the
  third slot entry (scripts' slot 1) `+0x1c |= 2` and the name at
  `0x6c4528` (`0x459677`), for pets too. The slots' save and load
  (`0x4344e0` to `0x434582`) leave it alone, and no other writer was found.
  The tick reads it at `0x58f930` and finds the bone by its bytes
  (`0x5990e0`, `0x59875c`, `0x431726`), so case matters. Only the bone's
  position is used. **Not modeled:** with no such bone the matrix stays the
  identity (`0x58f9f6`); we draw no bob.
- **What has a 3D graphic** is drawn on the lot's inner tiles up to the top
  level shown, by its own tile and level (`0x4ab581` to `0x4ab5f2`): the
  bob by the bob's, not its holder's. A person one level higher is
  drawn all the same while person word 40 is set (`0x4ab611` to
  `0x4ab62b`). `People::posed`, which draws nothing, still gives everyone
  on the lot up to the level asked for.
- **A hidden person** (data word 34) is in no list (`0x4aad39`), and the
  sprite draw that draws what they hold ends at once (`0x459dbb`,
  `0x459dc2`), so nothing they hold is drawn, in a slot or not. The standard bob is an object of its own and stays. The date
  and star bobs are not drawn over a hidden holder or one with bit 0 of
  person word 74 (`0x5862b2` to `0x58630c`, `0x586418`).
- **Not ported:** the material tints `0x5a1a8f(a, b, c)` from person words
  84, 68 and 74 (`0x590c20` to `0x590f14`; the bob's at `0x58634d`).

## The pie menu's head

`0x462078` to `0x462a50` was read again against `sims_people::pie_head`.
The constants (`0x6c4700` to `0x6c4710`, `0x667440` to `0x667454`,
`0x666a38` to `0x666a44`, `0x667370`), the direction table, the rotations,
the 14 px offset, the 1.75 scale, the 400 ms ramps and the ambient levels
are as `20261121-pie-menu-3d-head-parity.md` says and as ported in #334 and
#356. Nothing changed. Two things the port leaves out have no effect:
`+0x54` and `+0x58` only feed each other (`0x462a1c` to `0x462a3a`), and
the look straight ahead after a refused choice (`0x587cba`, `0x462f28`)
lasts `0x6e52c8` milliseconds, which is 0 in the file; whether anything
sets it at run time was not traced.

## Measured

Mismatched pixels of the whole frame, in 16-bit colour, against the
ratchet's screenshots. No pixel that matched stopped matching.

| scene | before | after | floors raised |
|---|---|---|---|
| `near-r2-0805` | 6,763 | 6,682 | frame 99.49 to 99.51, objects 99.94 to 99.99 |
| `far-r0-cut-0816` | 4,857 | 4,856 | |
| `far-r1-cut-0816` | 4,614 | 4,613 | |
| `near-r0-up-0816` | 5,098 | 5,097 | surface 99.99 to 100.00 |
| `near-r2-0712-bench` | 4,249 | 4,249 | |
| `medium-r1-cut-0816` | 6,241 | 6,241 | |
| `near-r3-down-0816` | 5,997 | 5,997 | |
| `night-far-r0-cut-2153` | 22,060 | 22,060 | |

## For `sims-game`

- `People::set_pointed` from the pointer and the open pie menu, and a
  redraw while `People::level_fading`.
- `Focus::tool` from the Build tool in hand: the wallpaper tool, or a door
  being placed with each part's tile and level.
- `masks_built_at` to None on a terrain edit, undo and redo.
