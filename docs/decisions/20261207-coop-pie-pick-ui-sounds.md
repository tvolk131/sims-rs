# Co-op pie picks play `UI_queued` and `UI_error` for the player who picked

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** `crates/sims-game/src/game/pointer/pie_menu.rs`,
  `crates/sims-game/src/game/coop_shell.rs`, and their tests.
- **Follows:** `20261203-ui-sound-events-191-xref-audit.md` (L2 and L4)
  and `#765`, which wired both sounds for offline picks only.

## What was decided

In 1.91 the pick routine `0x48dd67` plays `UI_queued` (`0x48de12` →
`0x4d2cb7`) when the simulation takes the pick and `UI_error` (`0x48de48`
→ `0x492a72`, at most once in 400 ms) when it refuses it. Offline,
`Game::order` plays them straight after `Lot::pick`. In co-op, a pick is a
lockstep `SimActionPick` command that only the batch running it can take
or refuse, so `Game::order` played nothing.

Now:

1. **Taken or refused in the batch.** `apply_coop_batch_side_effects`
   calls `Game::sound_local_coop_picks` once per batch, after the
   commands' own sounds and before the tick's. Each `SimActionPick` result
   whose issuer is the local player plays:
   - `UI_queued` for `QueuedInteraction { uid: Some(_) }`;
   - `UI_error` through the Live tool's 400 ms limiter for any other
     status: a full queue or refused at-once check
     (`QueuedInteraction { uid: None }`), `Refused`, `RejectedBySession`,
     `IgnoredBySession` and `IgnoredWhileDialogPending`. Each of these
     means the pick did not queue.
2. **Never sent.** `Game::order` sends the pick through
   `submit_command_batch`, which first checks for room in the queue. For
   the host that is its own queue. For a guest it is its outbound queue
   and the host's ingress, as far as the guest can see from its own
   in-flight commands. When there is no room, or the send fails,
   `Game::order` plays `UI_error` at once through the same limiter. No
   batch will run that pick.
3. **Only the player who picked hears L2 and L4.** A result from another
   player's pick plays nothing. The host runs peers' picks too, so it
   checks the issuer as well. This covers L2 and L4 only. L3, the
   `UI_queued` a new queue icon plays when it first shows, comes from the
   queue the frame draws for each machine's selected Sim. If another
   player has the same Sim selected, it plays there too, as the audit
   asks.

## Why

- Taken or refused is decided in the lockstep batch, which is the only
  place every peer agrees on it. Playing `UI_queued` when the command is
  sent would sound for a pick that the batch then refuses.
- The sounds are per-machine interface output, like the 400 ms limiter's
  clock. They read the batch report and change nothing in the lot, the
  session or the wire. Lockstep bytes and `PROTOCOL_VERSION` are
  unchanged. The tests check that both lots still encode to the same
  bytes and the same co-op world hash.

## What would reopen it

- The feedback arrives one lockstep delay after the press. Before the
  batch runs, the player hears nothing. If play testing shows the delay
  is noticeable, a local "sent" sound could fill the gap, but 1.91 has
  no such sound.
- Some co-op picks are sent but never run, so they stay silent:
  - the session ends before the pick's batch;
  - the host drops the pick from its ingress after the guest sent it
    (`NodeEvent::CommandDropped`). The guest's room check makes this
    rare. The drop event gives only the command's seq, and nothing in
    `Game` maps that seq back to a pick. Sounding these drops would mean
    tracking the seq of each pick sent, in `crates/sims-game/src/coop/`.
