# The pointer picks moving sprites by their own depth; the speed buttons play their sounds

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/`, plus one helper in
  `crates/sims-render/src/canvas/` (a reused shadow-depth buffer).
- **Fixes:** two bugs reported in play:
  - a ringing wall phone could not be clicked;
  - changing speed played no sound.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. The co-op wire
is unchanged. The ratchet's 28 scenes are byte-identical and
`ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from the image at base
0x400000. This is disassembly only, with no new live capture.

| Item | 1.91 | Port before | Result |
| --- | --- | --- | --- |
| The depth the sprite pick reads | the working buffer's (`0x4a97c3`): the lot's, with every moving 2D sprite's over it | the lot cache's alone | **Ported**: the lot's, with the moving pass's over it |
| A speed or pause button, or its key | plays one of 12 interface sounds first (`0x53b7ea`) | silent | **Ported** |

## (a) The pick reads the moving sprites' depth

An object counts as moving while its look or pointed state changed in
the last second (`FrameHighlights.moving`). The lot cache leaves it out,
and `draw_moving_pass_for_objects` draws it after the people. A ringing
phone is one: its ring changes its look each frame.

The pointer's sprite pick (`pick::sprite`, through `0x4aa1d7`,
`0x4a8de6` and `0x4b3489`) compares each candidate's own depth with the
depth at the pixel. 1.91 locks the working buffer for it (`0x4a97c3`).
That buffer holds every 2D sprite drawn this frame, moving ones
included. The 3D people's meshes do not write it: they are noted
instead (`0x4b0388`). The port's people do write `canvas.depth`, so
that buffer is not 1.91's.

The port read the lot cache's depth, which has no moving sprites. Under
a moving object it found the depth of what is behind it. The phone's
pixels picked object 119, the deeper object behind its wall.

The censor already keeps 1.91's buffer apart: its shadow depth
(`Canvas::censor_depth`) starts as the lot's depth and takes only the
depth the moving pass's sprites and headlines write, where they win.
People never reach it. The pick now uses the same shadow:

- When the moving pass will draw something (a deferred moving object,
  an object in a slot a person's draw draws, or a headline), tracking
  starts before the
  pass on both redraw paths, as it already did for the censor on the
  full-view path. The dirty-rect path censors before the pass, so there
  tracking starts after its censor.
- The buffer is reused frame to frame (`Canvas::begin_censor_depth_tracking_in`),
  so a frame that tracks copies the lot's depth into it but allocates
  nothing. The full-view path with a censored Sim copied it already.
- A frame whose pass draws nothing tracks and keeps nothing, and costs
  nothing more than before.

Copying the whole shadow each frame would cost 1.8 MB per frame at
1024×768. Instead, `pick::MovingDepth` keeps the shadow only over the
rects the moving pass drew:

- the deferred moving objects;
- the objects people hold, and the held objects' own rects;
- the headline rects.

It is taken right after the pass, on full and dirty-rect redraws alike. `Game::under` now calls
`pick::at_over`, which reads `MovingDepth` where it has a pixel and the
lot depth elsewhere. `pick::at` keeps its signature and uses the lot
depth alone.

Unchanged:

- people are still found by the note (`pick::noted`) before the sprite
  pick, so a Sim behind the bench they sit on is still picked;
- the censor order;
- what is drawn.

## (b) The speed buttons' sounds

The control panel's handler (`0x53a56b..0x53a752`) plays a sound first,
through `0x53b7ea(from, to)`. Only then does it set the pause
(`0x4cee4a`) or the speed (`0x4cee89`). `0x53b7ea` turns each argument
into a state, 0 to 3: Pause, then the normal, fast and ultra buttons. It
plays the name at `from × 4 + to` (`0x6cd3a8..0x6cd458`) for the
interface (`0x57a54c(name, -4)`). The diagonal is empty, so a move to the
state the game is already in plays nothing.

The two arguments are turned into states in different ways:

| Speed | as `from` (`0x53b7fb..0x53b830`) | as `to` (`0x53b833..0x53b862`) |
| --- | --- | --- |
| 0 | Pause | Pause |
| 760, 924 | 1, 2 | 1, 2 |
| 994 | 3 | 3 |
| any other (the idle loop's 1000) | 1 | 3 |

What each button passes:

- **Pause** (`0x53a573..0x53a5a2`). Paused (`0x4939c0`, the panel's
  `+0x40`), it passes (Pause, the panel's speed). Running, it passes
  (the panel's speed, Pause).
- **Normal and fast** (`0x53a5d1..0x53a698`). Paused, they pass (Pause,
  the button's speed). Running, they pass (the panel's speed, the
  button's speed).
- **Ultra** (`0x53a6cf..0x53a748`). It does the same, then calls
  `0x53b7ea` again with (the panel's speed, ultra). That is after it
  unpauses and before it sets the speed, paused or not. So from normal it
  plays `1to3` twice; paused at normal, it plays `Pto3` then `1to3`; at
  ultra it plays nothing.

The panel's speed is its `+0x44`. Its update (`0x4ce926..0x4ce936`)
reads that back from global 16 whenever the game's speed changes. So it
is the world's speed, the idle loop's 1000 included.

The keys press the same buttons. `1`, `2` and `3` (`0x4d0f54..0x4d0f5b`)
and `` ` ``, `p` and `~` (`0x4d1280`, only when no travel picture is up)
go through `0x53b92b`, which calls the panel's `+0x12c` with that
button's id.

The port:

- `pace::speed_sound(from, to)` is `0x53b7ea`'s table and mappings.
- `Game::set_speed` and `Game::toggle_pause` play the sound through
  `Hud::play` (object −4) before they change anything. Both are the
  panel's command and the hotkeys' only way in. The cheat that sets the
  speed calls `try_set_speed` and plays nothing.
- *Paused* is the panel's flag: global 17 in single-player, and in co-op
  `expected_explicit_pause`, the pause this player expects once the
  commands it sent commit. The speed is `world.speed()`.

**Feed order.** The sounds are kept before the pause boundary that the
unpause or the pause marks (`mark_audio_pause_boundary`). So `Feed::update`
sends them before `SoundEvent::Pause` or `Unpause`, as 1.91 plays them
before its next update sends kind 21 or 22 (`0x4ce5b0..0x4ce5d9`):

- A move to the pause starts, then the pause comes. `sims-audio` spares
  the three `*toP` tracks from a pause (`PAUSE_SPARES`), so they play on.
- A move from the pause starts while the sound is paused. A sound started
  after a pause plays, so it is not held.

**Outside Live Mode.** In Buy, Build, Options or Camera Mode
(`[+8] != 2`), a speed button does not unpause (`0x53a620`). So a press
while paused plays `Pto…` again each time.

The pause button still pauses and unpauses there. 1.91's update sends
the pause or unpause to the sound (kind 21 or 22) only in Live Mode
(`0x4ce5a5`). The sound is already paused for the mode. The port's
`set_paused` marked a pause boundary in every mode, so `Feed::update`
sent another `Pause` after the `Pto…` sound and held it. It now marks
the boundary only in Live Mode, and not while Camera Mode is up.

**Co-op.** Only the local player hears the sounds. They follow the
commands the player sends, not their commit, as 1.91's follow the
panel's flag. A session that starts at speed 0 is a pause to `0x53b7ea`,
so its first pause press is silent, as 1.91's would be.

## Tests

Install-free (`SIMS_INSTALL` unset):

- `drag_and_hover::an_object_drawn_in_the_moving_pass_is_picked_as_when_it_is_still`.
  On the open pack, each non-person object is hovered, so it is drawn in
  the moving pass. For two frames, one full and one dirty-rect, every one
  of its pixels picks what it picked still. People's pixels still pick
  the person. On each redraw path, over 500 pixels are checked and over
  50 pick something else with the lot depth alone. Then, zoomed out at
  rotation 1, where people stand over some objects' rects, the kept
  depth differs from the person's where a person drew over a kept rect.
  - With the kept depth taken from `canvas.depth`, the test fails.
  - With `MovingDepth::default()` in `Game::under`, the test fails.
- `speed_sounds::the_speed_table_has_twelve_moves_and_an_empty_diagonal`:
  the table, plus the idle loop's speed as `from` and as `to`.
- `speed_sounds::the_panels_speed_and_pause_buttons_play_every_move_once_and_ultra_twice`.
  Every button is pressed through the panel at each speed, paused and
  running. That covers all 12 names, the silent diagonal, and ultra's
  second sound.
- `speed_sounds::outside_live_mode_the_speed_buttons_play_from_the_pause_and_leave_it`
  covers Buy, Build and Options.
- `speed_sounds::at_the_idle_loops_speed_the_panel_plays_from_normal_and_unpauses_to_ultra`.
- `speed_sounds::the_speed_sounds_reach_the_mixer_before_the_pause_and_unpause`
  checks the order `Feed::update` sends.
  - With the sounds played after `try_set_speed`, the test fails.
- `speed_sounds::outside_live_mode_the_pause_button_sends_no_pause_after_its_sound`:
  in Buy Mode, `Feed::update` sends `2toP`, `Pto2` and `Pto1` with no
  `Pause` or `Unpause` after them.
  - With the boundary marked in every mode, the test fails.
- `app::tests::hotkeys::the_speed_and_pause_keys_play_the_panels_speed_sounds`
  drives `1`, `2`, `3`, `p`, `P`, `` ` ``, `~` and the physical
  Backquote through `App::key`. A held key's repeat plays nothing.
- `hotkeys::coop_blocks_local_shop_and_preserves_pause_and_speed_queue_order`
  now checks the co-op host's `1toP`, then `Pto2` from the pending pause.
  The peer hears neither, and a speed already committed is silent.

Install-gated:

- `goth::pointer::the_ringing_wall_phone_is_picked_on_every_pixel_it_draws`.
  Lot 5's wall phone (object 10) rings naturally after 9,001 ticks. At
  rotation 0 with walls down and cutaway, and at rotations 1 and 2 with
  walls up, every pixel it draws picks it. A press opens its pie menu,
  which offers "Answer".
  - With the lot depth alone, 970 of its 991 pixels pick object 119.
- `sound::the_speed_buttons_sounds_play`. Each of the 12 names, played
  for the interface through the install's `Mixer`, makes sound with no
  fault. A `*toP` sound is followed by a `Pause`.

## Residuals

- At rotation 0 with walls up, the phone's wall hides it, so nothing
  there is checked.
- `pick::at` (the lot depth alone) stays for tools and tests that build
  their own canvas.
- The open pack has no `UI_speed_*` sounds, so there the buttons stay
  silent. Adding clean-room sounds is the pack's work, not this one's.
- In Camera Mode, 1.91 consumes the pause flag without telling the
  sound (`0x4ce5a5`: `[+8]` is 4). The port's sound pause there follows
  the game's (`Game::audio_paused`), so `Feed::update` still sends
  `Pause` or `Unpause` before the button's sound. The sound still plays,
  as a sound started after a pause does. Matching 1.91 would need the
  sound's pause kept apart from the game's across Camera Mode.
- In co-op, the `from` side is the committed speed. Two speed presses
  before the first commits both play from it, where 1.91's panel would
  play the second from the first's speed. The pause side already
  follows the pending commands (`expected_explicit_pause`).
