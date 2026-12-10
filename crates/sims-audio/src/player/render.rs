//! Rendering: the 20 ms timer, mixing notes, levels and ducking, and
//! resampling.

use super::*;

impl<S: Samples> Player<S> {
    /// Runs the 20 ms HIT timer ticks, ambience updates, and mixes `frames`
    /// frames into mono 16-bit PCM.
    pub fn render(&mut self, frames: usize, sources: &dyn Sources) -> Vec<i16> {
        let stereo = self.render_stereo(frames, sources);
        stereo
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[left, right]| ((i32::from(*left) + i32::from(*right)) / 2) as i16)
            .collect()
    }

    /// Renders `frames` frames of interleaved stereo (left, then right):
    /// the player's own output. [`Player::render`] is its mono mix.
    pub fn render_stereo(&mut self, frames: usize, sources: &dyn Sources) -> Vec<i16> {
        let mut out = Vec::new();
        self.render_stereo_into(frames, sources, &mut out);
        out
    }

    /// Renders `frames` frames of interleaved stereo (left, then right) into
    /// `out`, clearing any previous contents and reusing `out`'s allocation.
    /// Produces bit-for-bit identical PCM samples to [`Player::render_stereo`].
    pub fn render_stereo_into(&mut self, frames: usize, sources: &dyn Sources, out: &mut Vec<i16>) {
        out.clear();
        let Some(samples) = frames.checked_mul(2).filter(|_| frames <= RENDER_LIMIT) else {
            self.report(format!("cannot render {frames} frames at once"));
            return;
        };
        let target_cap = samples.min(2 * RATE as usize);
        if out.capacity() < target_cap {
            out.reserve(target_cap - out.len());
        }
        while out.len() < samples {
            self.step_timer(sources);
            self.step_ambience();
            let until_timer = TIMER_FRAMES - (self.frame % TIMER_FRAMES as u64) as usize;
            let until_block = BLOCK - (self.frame % BLOCK as u64) as usize;
            let count = until_timer.min(until_block).min(frames - out.len() / 2);
            self.mix(count, out);
            self.frame += count as u64;
        }
    }

    /// Renders until nothing runs or plays, at most `limit` frames (and
    /// at most [`RENDER_LIMIT`]). Stops at the first [`BLOCK`] or
    /// [`TIMER_FRAMES`] boundary where the player is idle.
    pub fn render_until_idle(&mut self, limit: usize, sources: &dyn Sources) -> Vec<i16> {
        let limit = limit.min(RENDER_LIMIT);
        let mut out = Vec::new();
        while out.len() < limit {
            self.step_timer(sources);
            self.step_ambience();
            if self.is_idle() {
                break;
            }
            let until_timer = TIMER_FRAMES - (self.frame % TIMER_FRAMES as u64) as usize;
            let until_block = BLOCK - (self.frame % BLOCK as u64) as usize;
            let step = until_timer.min(until_block).min(limit - out.len());
            out.extend(self.render(step, sources));
        }
        out
    }

    /// *(code)* `0x572fc3` (`push 0x14` = 20 ms) → `0x572fd6`: unified 50 Hz
    /// periodic timer callback (every [`TIMER_FRAMES`] = 441 frames at 22,050
    /// Hz). Both phases run atomically under one `ticked_at` guard in native
    /// order:
    /// 1. (`0x573019`) while `+0x114` (`self.nudge`) is nonzero, places every
    ///    track nudged then normal and decrements the countdown;
    /// 2. (`0x573046` → `0x57cf37`) increments `[hit + 0x58]` (`self.hit_clock`)
    ///    and runs every unheld running track once (`0x57d7cd`).
    ///
    /// A freshly constructed [`Player`] aligns its initial periodic tick to
    /// phase `frame == 0` so queued events begin immediately without 20 ms of
    /// startup silence (whereas 1.91 arms `0x572fc3` → `0x607461` at app boot
    /// before gameplay events arrive).
    fn step_timer(&mut self, sources: &dyn Sources) {
        if !self.frame.is_multiple_of(TIMER_FRAMES as u64) || self.ticked_at == Some(self.frame) {
            return;
        }
        self.ticked_at = Some(self.frame);
        if self.nudge != 0 {
            let remaining = self.nudge;
            self.place_all(sources);
            self.nudge = 0;
            self.place_all(sources);
            self.nudge = remaining - 1;
        }
        self.hit_clock = self.hit_clock.wrapping_add(1);
        self.run(sources);
    }

    /// Updates every started ambience player once per [`BLOCK`] (64 frames,
    /// ~2.9 ms).
    fn step_ambience(&mut self) {
        if self.frame.is_multiple_of(BLOCK as u64) && self.ambience_at != Some(self.frame) {
            self.ambience_at = Some(self.frame);
            self.update_ambience();
        }
    }

    /// Mixes `frames` stereo frames of the notes and the ambience
    /// voices onto `out` (see [`mix_note`]).
    fn mix(&mut self, frames: usize, out: &mut Vec<i16>) {
        let start = out.len();
        let mut stack_sums = [0i64; 2 * BLOCK];
        let mut heap_sums;
        let sums: &mut [i64] = if frames <= BLOCK {
            &mut stack_sums[..2 * frames]
        } else {
            heap_sums = vec![0i64; 2 * frames];
            &mut heap_sums
        };
        let held = &self.held;
        let mut failed = Vec::new();
        // A held track's running-thread notes keep their place and are not
        // heard; idle kind-53 voices (thread == 0) are never held (0x57dc3d).
        self.notes.retain_mut(|note| {
            (note.thread != 0 && held.contains(&note.track)) || mix_note(note, &mut failed, sums)
        });
        let notes = &self.notes;
        self.idle.retain(|track, _| {
            notes
                .iter()
                .any(|note| note.thread == 0 && note.track == *track)
        });
        let mut ambient_failed = Vec::new();
        self.voices
            .retain_mut(|voice| mix_note(&mut voice.note, &mut ambient_failed, sums));
        out.extend(sums.iter().map(|&s| s.clamp(-32768, 32767) as i16));
        debug_assert_eq!(out.len(), start + 2 * frames);
        // An MP3 found to fail partway has no samples, as it would have
        // had decoded at once: the same fault, where a voice reached it.
        for patch in failed {
            if let Some(path) = self.patches.get(&patch).map(|p| p.path.clone()) {
                self.report(format!("patch {patch}: no sample at {path}"));
            }
        }
        for patch in ambient_failed {
            let path = self.ambient_patches.iter().find(|(_, id)| **id == patch);
            if let Some(path) = path.map(|(path, _)| path.clone()) {
                self.report(format!("ambience: no sample at {path}"));
            }
        }
    }

    /// *(code)* A thread's levels from its registers and the player's
    /// settings (`0x57f759` for volume/pan/ducking and `0x57f71d` for
    /// pitch): `vol`, `extvol`, `duckpri`, and `Is3d` are read through
    /// `target` (`vtable[+0x88]` → `0x57de16`), while `pan` (`[esi + 0x44]`,
    /// `0x57f85f`), `pitch` (`[esi + 0x48]`, `0x57f734`), and the track's
    /// HOT group (`[esi + 0xc4]`, `0x57f867`) come from the thread itself.
    pub(super) fn levels(&self, thread: &Thread) -> Levels {
        levels::levels(&Inputs {
            vol: self.read(thread, i64::from(VOL)),
            extvol: self.read(thread, i64::from(EXTVOL)),
            pan: thread.registers[usize::from(PAN)],
            pitch: thread.registers[usize::from(PITCH)],
            duck_priority: self.read(thread, i64::from(DUCKPRI)),
            three_d: self.read(thread, i64::from(THREE_D)) != 0,
            group_volume: self
                .group_volumes
                .get(&thread.group)
                .copied()
                .unwrap_or(1024),
            main_duck_priority: self.globals[usize::from(MAIN_DUCKPRI - GLOBALS)],
            master: self.master,
        })
    }

    /// *(code)* Refreshes gains (only, not pitch) on unheld running tracks'
    /// notes (`0x57c0ea` → `0x57f759`, `0x57cc74` → `0x57f759`), skipping
    /// held tracks (`0x57dc5a` removes held tracks from the running list)
    /// and idle kind-53 voices (`thread == 0`). When `group` is `Some(g)`,
    /// only unheld running tracks in group `g` are refreshed
    /// (`0x57c18b..0x57c197`).
    pub(super) fn apply_running_gains(&mut self, group: Option<i64>) {
        let gains: BTreeMap<u32, [i32; 2]> = self
            .threads
            .iter()
            .filter(|t| !self.held.contains(&t.track))
            .filter(|t| group.is_none_or(|g| t.group == g))
            .map(|t| (t.id, self.levels(t).gains))
            .collect();
        for thread in &mut self.threads {
            if let Some(&gains) = gains.get(&thread.id) {
                thread.latched_gains = gains;
            }
        }
        for note in &mut self.notes {
            if let Some(&gains) = gains.get(&note.thread) {
                note.gains = gains;
            }
        }
    }

    /// Recomputes `main_duckpri` after tracks end (each killed track's
    /// request is dropped in [`Player::save_stopped`], matching `0x57d2cb`,
    /// while routed requests on stopped tracks remain until cleared).
    pub(super) fn forget_ended(&mut self) {
        self.update_main_duckpri(false);
    }

    /// *(code)* Recomputes `main_duckpri` (global 123, `0x57d2cb`). When
    /// `refresh_always` is true (every `MAIN_DUCKPRI` write or kill,
    /// `0x57d31e` → `0x57cc74`), refreshes all unheld running voices even
    /// when the maximum stays the same.
    pub(super) fn update_main_duckpri(&mut self, refresh_always: bool) {
        let largest = self.duck.values().copied().fold(0, i32::max);
        let slot = &mut self.globals[usize::from(MAIN_DUCKPRI - GLOBALS)];
        let changed = *slot != largest;
        *slot = largest;
        if refresh_always || changed {
            self.apply_running_gains(None);
        }
    }

    /// Runs every track once, in the order of the list of running tracks
    /// when the block began ([`Thread::order`]). The original goes through
    /// a copy of that list, calling each track object (0x57cf8f to
    /// 0x57cfda), so a track that ends or is ended on the way does not
    /// make it skip another, and a track ended and started again before
    /// its turn still runs in it, as its new thread. A track started on
    /// the way first runs in the next block. A held track is not in the
    /// list (a hold takes it out, 0x57dc53 to 0x57dc5a), so one let go on
    /// the way first runs in the next block too.
    fn run(&mut self, sources: &dyn Sources) {
        self.threads.sort_by_key(|t| t.order);
        let schedule: Vec<u32> = self
            .threads
            .iter()
            .map(|t| t.track)
            .filter(|t| !self.held.contains(t))
            .collect();
        for &track in &schedule {
            // A track runs one thread at most.
            let Some(mut thread) = self.threads.iter().find(|t| t.track == track).cloned() else {
                continue;
            };
            // A held track's threads wait, without fading (0x57d7f3).
            if self.held.contains(&track) {
                continue;
            }
            let alive = self.step(&mut thread, sources);
            // A thread may have stopped others (kill_trk) or started some
            // (play_trk); find this one again by ID.
            let id = thread.id;
            if alive {
                if let Some(slot) = self.threads.iter_mut().find(|t| t.id == id) {
                    *slot = thread;
                }
                continue;
            }
            if !self.threads.iter().any(|t| t.id == id) {
                continue;
            }
            // *(code)* 0x57dd87..0x57dda5 clears `target` and removes the
            // track from the running list before 0x57ddd8 refreshes voices.
            self.threads.retain(|t| t.id != id);
            self.save_stopped(&thread);
            // Its ducking request goes now, before the threads after it
            // run.
            self.forget_ended();
        }
        self.forget_ended();
    }
}

/// Source frames per output frame, 16.16 fixed point, at a playback rate.
pub(super) fn step(rate: u32) -> u64 {
    (u64::from(rate) << 16) / u64::from(RATE)
}

/// A sound at another rate, by linear interpolation in integers, so every
/// platform gets the same samples. `None` when the result would hold more
/// than [`RESAMPLE_LIMIT`] frames.
pub fn resample(pcm: &Pcm, rate: u32) -> Option<Pcm> {
    let channels = usize::from(pcm.channels);
    let length = pcm.frames() as u64;
    if pcm.rate == rate || pcm.rate == 0 || rate == 0 || channels == 0 || length == 0 {
        return Some(Pcm {
            rate,
            ..pcm.clone()
        });
    }
    // Source frames per output frame, 32.32 fixed point; at least 1 / 2^32,
    // as the rates are below 2^32.
    let step = (u128::from(pcm.rate) << 32) / u128::from(rate);
    let frames = usize::try_from((u128::from(length) << 32).div_ceil(step.max(1)))
        .ok()
        .filter(|&f| f <= RESAMPLE_LIMIT)?;
    let mut samples = Vec::with_capacity(frames * channels);
    for frame in 0..frames {
        let position = step * frame as u128;
        let at = (position >> 32) as usize;
        let after = (at + 1).min(length as usize - 1);
        let fraction = (position & 0xffff_ffff) as i64;
        for channel in 0..channels {
            let first = i64::from(pcm.samples[at * channels + channel]);
            let second = i64::from(pcm.samples[after * channels + channel]);
            samples.push((first + (((second - first) * fraction) >> 32)) as i16);
        }
    }
    Some(Pcm {
        rate,
        channels: pcm.channels,
        samples,
    })
}

/// Mixes a note onto `sums` (stereo frames): a mono sample plays on both
/// channels; a stereo one keeps its own. A note that reaches its end goes
/// on with the patch queued on it, or from its start when it
/// loops, from where its position passed the end, so nothing is left out
/// between them. False when it has ended. An MP3 patch found to fail to
/// decode partway, first by this note, goes on `failed`.
fn mix_note(note: &mut Note, failed: &mut Vec<u32>, sums: &mut [i64]) -> bool {
    let mut slots = sums.as_chunks_mut::<2>().0.iter_mut();
    loop {
        let length = note.sample.frames();
        if note.position >> 16 >= length {
            if note.looping && length > 0 {
                note.position %= length << 16;
                continue;
            }
            // A patch queued without samples gets them if it is loaded
            // again before then (destroyed and registered anew; see
            // `load_patch`).
            let Some((next_patch, Some(next))) = note.queued.take() else {
                return false;
            };
            note.position -= length << 16;
            note.patch = next_patch;
            note.sample = next;
            note.stream = None;
            continue;
        }
        let mut frames = match &note.sample {
            Sample::Pcm(pcm) => Frames::Pcm(pcm),
            Sample::Mp3(mp3) => Frames::Mp3(
                mp3,
                note.stream
                    .get_or_insert_with(|| Box::new(Cursor::new(mp3))),
            ),
        };
        let mut ended = false;
        for slot in slots.by_ref() {
            let index = note.position >> 16;
            let after = if index + 1 < length { index + 1 } else { index };
            if !frames.fill(index, after) {
                if note.stream.as_mut().is_some_and(|s| s.take_failure()) {
                    failed.push(note.patch);
                }
                return false;
            }
            // A difference of two samples times a 16-bit fraction needs
            // more than 32 bits.
            let fraction = i64::from((note.position & 0xffff) as u32);
            for (channel, sum) in slot.iter_mut().enumerate() {
                let (first, second) =
                    (frames.sample(index, channel), frames.sample(after, channel));
                let value = first + (((second - first) * fraction) >> 16);
                *sum += (value * i64::from(note.gains[channel])) >> 16;
            }
            note.position += note.step;
            if note.position >> 16 >= length {
                ended = true;
                break;
            }
        }
        if !ended {
            return true;
        }
    }
}
