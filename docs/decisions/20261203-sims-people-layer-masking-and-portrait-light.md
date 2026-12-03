# sims-people masks layers as 1.91's skin does; the portrait light is verified

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-people/src/animation.rs`: new `Mask`, `Playback`,
    `UNCLAIMED`, `WITHHELD`, `order`, `bone_priorities` and
    `Clip::apply_masked`; `Clip::apply_with_interpolation` now goes
    through `apply_masked`
  - `crates/sims-people/src/person.rs`: `Player::pose` sorts its layers
    and masks them
  - `crates/sims-people/src/lot/keys.rs`: the pose cache key holds each
    layer's priority and `Animator::carry_first`
  - `crates/sims-people/src/caf_preview.rs`: `PORTRAIT_AMBIENT`, the
    portrait's flat shade
  - tests in `animation.rs` (masking) and `caf_preview.rs` (portrait light)
- **Closes:** items 5 ("layer masking when posing") and 17 ("portrait
  light direction") of `docs/legacy-mining-audit.md`

Everything here was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`), from the disassembly only.
This ADR claims no new live-capture coverage. Every strict pin and the
ratchet are unchanged (see Verification).

## Context

A person's skin (`cSkin`) keeps a list of animation layers (skin
`+0x7c..+0x80`) and a list of bones (`+0x64..+0x68`). Before posing, it
sorts its layers by priority and works out each bone's priority
(`0x5991fd`). It then updates the layers in that order (`0x5992b3`), and
each layer (`cAnimLayer::Update`, `0x597c4c`) samples the motion bound to
each bone. `sims-people`'s `Player::pose` applied the base, foreground
and carry layers in a fixed order. It did not mask by bone priority,
and it did not gate translations or rotations by the layer's policies.
Its doc comment said "that blending is not modeled further".

## Layer masking in 1.91

### The sort and the bone priorities (`0x5991fd`, `0x597c1d`)

It runs only while the skin's dirty flag (`+0x94`) is set, and clears it
at the end (`0x5992a7`). Every change to the layers sets it.

1. **Sort** (`0x59922f..0x599277`). This is a bubble sort over the layer
   list, repeated until a pass makes no swap. Two neighbours swap only
   when the first one's priority (layer `+0x14`) is greater
   (`0x599251`, `jle` past the swap). The result is lowest first, with
   layers of the same priority kept in list order. This is a stable
   sort, and the port's `order` uses `sort_by_key`, which is also stable.
2. **Bones unclaimed** (`0x59927f..0x59928f`). Every bone's priority
   (bone `+0x68`) becomes `0xffffd8f0` (−10000): the port's `UNCLAIMED`.
3. **Claims** (`0x599291..0x5992a5`, calling `0x597c1d` per layer in
   sorted order). A layer whose `+0x58` is non-zero writes its priority
   into every bone it binds (bindings at layer `+8..+0xc`, 12 bytes each,
   the bone first). A later layer overwrites an earlier one's claim.

### The update's gates (`0x597c4c`)

Each binding's bone is loaded at `0x597fba`.

- **Bone priority** (`0x597fc6..0x597fcc`): `cmp [bone+0x68],
  [layer+0x14]; jg 0x59860f`. If the bone's priority is above the
  layer's, the binding is skipped entirely: no sample and no events. If
  the two are equal, the binding is not skipped.
- **Translation** (`0x598226..0x598238`, and `0x598450..0x59845e` on the
  path that does not interpolate). If the motion has translations, they
  are written unless the bone has no blend marker (bone `+0x74 == 0`)
  and the layer's translation policy (`+0x78`) is −1.
- **Rotation** (`0x598337..0x598349`, and the same on the other path).
  This is gated in the same way by the rotation policy (`+0x7c`).
- The weight blend (`0x5982b0`) already ported is unchanged. It applies
  only to bones with the blend marker.

### The blend marker (`0x595947`)

The skeleton reader reads each bone's three flag words into bone
`+0x6c`, `+0x70` and `+0x74`, one after the other (`0x595a94..0x595ab8`,
`0x5b91d4` each). The marker is therefore the third, `flags[2]` of
`sims_formats::avatar::Bone`, which `apply_with_interpolation` already
read as `bone_blends`.

### What sets the claim flag and the policies

- **Constructor** `0x5978ef` sets `+0x14 = 1`, `+0x58 = 0` (`0x59794b`),
  `+0x78 = 1` (`0x59795d`) and `+0x7c = 1`. `Mask::new` is this layer.
- **Claim flag** (`+0x58`). Every `mov`/`or`/`and` to `[reg + 0x58]` in
  `0x58c000..0x5a4000` was listed. The constructor is the only writer on a
  layer. The others (`0x59e511`, `0x59ec21`, `0x59ef88`, `0x59f423`) are on
  objects of other classes, made by `0x59ef34` and the registry, not by
  `0x5978ef`. No layer in 1.91 as shipped claims its bones.
- **Policy −1** (`+0x78` and `+0x7c` together):
  - `0x58e06f`/`0x58e078` (the end of a turn) and `0x58e2c2`/`0x58e2c9`
    (the end of a stop). The layer is removed from the skin immediately
    afterwards (`0x586b63` → `0x592878`), as the port's
    `sims-vm::animator::turns::end_turn` already notes.
  - `0x5928a3`/`0x5928a7` and `0x586cce`/`0x586cd2`. These are the
    fade-out branches of the two slot clears, `0x592878` and `0x586c9f`.
    Virtual function `0x104`, called from `0x586b63`, reaches either one.
    Both need byte `0x6f6bd0`, which holds 0 in a running game
    (`20261118-animator-reset-removes-the-playing-clip.md`), so the layer
    is removed at once instead (`0x5928f2`, `0x586d26`).
  - The load's restore (`0x592069`, `0x592072`) writes back what was saved.
    Under the above, that is never −1 for a layer still in the skin.

  The other writers set 0 (`0x59285c`, `0x592860` and more). A layer can
  therefore pose with policies 0 rather than the constructor's 1. Any
  value other than −1 writes, so 0 gates nothing, and `Mask::new`'s 1
  stands in for it.

## Decision

1. **Port the three rules exactly.** In `sims-people::animation`:
   - `Mask { priority, claims, translation, rotation }` is the layer's
     `+0x14`, `+0x58`, `+0x78` and `+0x7c`. `Mask::new(priority)` is the
     constructor's.
   - `order` is the stable sort.
   - `bone_priorities` is the unclaim followed by the claims, in update
     order.
   - `Clip::apply_masked` applies the bone-priority skip and the two
     policy gates before the existing sampling.

   `Clip::apply_with_interpolation` (and so `Clip::apply`) is now
   `apply_masked` with `Mask::new(0)` on unclaimed bones, which writes
   exactly what it wrote before.
2. **`Player::pose` runs the skin's order.**
   - It lists the layers as the skin's list holds them before a sort:
     the foreground and the carry layer in the order
     `Animator::carry_first` gives, then the base. Only ties matter here.
     A live base layer is at −10, which no other layer has. A restored
     base keeps its saved priority and goes in last. The load reads the
     foreground, carry and base slots in turn (`0x591c57`, `0x591c77`,
     `0x591c94`), and `0x599128` puts a new layer after those of its own
     priority. The clips still load base, foreground, carry, as before,
     so which clip fails first is unchanged.
   - It sorts them with `order`, works out `bone_priorities` and applies
     each layer with `apply_masked`.
   - Each layer is masked as `Mask::new(layer.priority)`. The fallback
     base clip, used when the simulation keeps no base layer, takes
     priority −10 (`0x59867f`).

   `sims_sim::animator::Layer` has no claim or policy fields, and
   `crates/sims-sim/` is outside this change. Every layer the simulation
   keeps is in the state above anyway: no claim, and policies not −1.
3. **Nothing visible changes for layers the simulation makes.**
   - The priorities it makes are the base −10, the foreground 1, 5 or 6,
     and the carry 10. These are distinct and already in the old fixed
     order, so the sort keeps it.
   - A layer restored from a save keeps its saved priority
     (`sims-vm::restore`, `Layer::make` with the descriptor's priority),
     as 1.91's restore does (`0x591eec` → `0x5a0a5b` → `0x599128`). 1.91's skin sorts
     by those priorities, and so does the port now. For example, a saved
     foreground at 12 over a carry at 10 ends with the foreground's
     motion. The old fixed order would have ended with the carry's. A
     saved priority below −10000 leaves the layer off every unclaimed
     bone (`jg` is signed), as in 1.91. This is the faithful behaviour; no
     scene in the ratchet has such a save.
   - The pose cache (`lot/keys.rs`) now keys on each layer's priority and
     on `carry_first`, since both decide the order.
   - With no claims, every bone stays at −10000, and no priority ports a
     layer below it.
   - No policy is −1.

   The mechanism is there for a caller that keeps a claim or a policy.
   An example is a future port of the fade branch, whose fading layer
   withholds both policies.

### A difference that is kept

In 1.91 a bone that no layer writes in an update keeps what it held from
its last update: `0x5992b3` does not put the bones back at rest, as
`HeldPose` already documents. `Player::pose` starts every pose from rest,
so a bone a mask skips shows what the layers below wrote this pose, or
rest. With no layer masking a bone in reach, the two agree. `apply_masked`
documents this difference.

## Portrait light (`0x4e7b24..0x4e7bb0`)

The 3D portrait renderer (`0x4e77c6`, `crates/sims-people/src/caf_preview.rs`
`render_portrait_frame`) does the following:

1. It saves the ambient state, then sets all four ambient channels to 1.0
   (`0x4e7ad6..0x4e7b02`, through `0x5cef14`).
2. It takes the view's light (`0x6e48bc` → `+0x30`, `0x5cff0f`). If there
   is one, it does the rest of this list (`0x4e7b1b`, else `0x4e7bb5`).
3. It reads the view's light vector (`0x4b4517` → `+0x30`, then `+0x184`,
   three floats).
4. It computes the angle `[0x673438] × [0x669424]`: π as f32
   (`0x40490fdb`) times 1/9 as f32 (`0x3de38e39`). The product is taken
   on the x87 stack and stored as f32 (`0x4e7b5f`).
5. It builds the rotation about axis 1, Y (`0x5c3a20(out, 1, &angle)`,
   `fcos`/`fsin`), and turns the vector by it (`0x5c39a0`).
6. It sets the light's direction to the result (`0x5d0beb`, which
   normalizes) and adds the light to the device (`0x5ceded`).

The legacy prototype's `View::portrait_light` (legacy
`pose/portrait/view.rs:193-200`) computes the same angle,
`(f64(PI_f32) × f64(0.11111111_f32)) as f32`, and the same Y rotation.

**Verdict: already exact, given a white material; nothing to change.**
Direct3D 6 lights a vertex as ambient plus diffuse × max(0, n · l),
clamped to 1. The material is taken to be white, as the port takes it for
every person (decision "A person is lit by the original's standard light,
at their room's level"; `raster::Lighting::standard`). The native
material colours are not verified beyond that decision, and this ADR adds
no evidence for them.
With ambient 1.0, the sum is at least 1 for every normal and every light
direction and strength, so every vertex's shade is exactly 1. The
direction the light is turned to cannot move a pixel. The port's flat
`Shade::Grey(PORTRAIT_AMBIENT)` for every portrait vertex is therefore the
1.91 result under that assumption.

The test `the_portrait_light_cannot_move_a_pixel_under_full_ambient`
pins this. It turns sample light directions by the f32 angle above, and
checks that `Lighting { ambient: PORTRAIT_AMBIENT, held: true, .. }`
gives `Shade::Grey(PORTRAIT_AMBIENT)` for every strength from 0 to 1 and
every sampled normal. `render_portrait_frame` draws with the same
constant, so lowering it below 1 fails the test. A port of the light itself would draw nothing new, so none is
added.

## Verification

- New install-free tests in `animation.rs`:
  - `a_bone_of_a_higher_priority_is_left_alone`
  - `claiming_layers_give_their_bones_their_priority_in_update_order`
  - `a_claiming_layer_masks_the_layers_below_it`
  - `a_withheld_policy_keeps_motions_off_bones_without_the_blend_marker`
  - `layers_update_by_priority_keeping_ties_in_order`

  The portrait test is in `caf_preview.rs`. The existing
  `apply_with_interpolation` tests are unchanged and pass.
- `cargo test --release -p sims-people` with `SIMS_INSTALL` unset passes.
- The ratchet (`SIMS_RATCHET`, 28 scenes) reports `ratchet: ok`, and
  `ratchet.txt` is unchanged.

## Residuals

- **Claims and policies on the simulation's layers.**
  `sims_sim::animator::Layer` would need `+0x58`, `+0x78` and `+0x7c`
  before `Player::pose` could take them from the simulation rather than
  from `Mask::new`. Nothing in 1.91 as shipped claims bones or sets a
  policy to −1 on a layer that poses. Policies of 0 (`0x59285c`,
  `0x592860`) write as 1 does. So this waits for a port of the fade
  branches of `0x592878` and `0x586c9f`.
- **Bones held across poses.** The difference noted above. It needs a
  pose kept per person between frames, which `HeldPose` covers only
  after a load.
