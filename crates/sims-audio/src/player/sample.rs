//! A patch's samples as the player keeps them: decoded and shared, or,
//! for an MP3, decoded by each voice as it plays; and the cache that
//! keeps them within the store's budget ([`Samples::cache_bytes`]).
//!
//! None of this changes what is heard: an MP3 voice yields, frame for
//! frame, the samples [`resample`] of the whole decoded file gives (see
//! [`Mp3`]), and a sample the cache lets go is loaded again, the same, when
//! next played.

use super::*;
use crate::mp3;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};

/// The bytes of samples a player keeps (the HIT patches' and the
/// ambience's each) with a store that loads a file the same every time,
/// as the install's does ([`Samples::cache_bytes`]): decoded 16-bit
/// samples, and an MP3's file. When a load takes a cache past its budget,
/// the samples used longest ago go, as many as it takes; the samples just
/// loaded stay, even alone past the budget. A note keeps its own samples,
/// so letting them go stops no sound. Samples that did not load cost
/// nothing and stay, so their fault is reported once.
pub const CACHE_BYTES: usize = 64 << 20;

/// A sample file as a [`Samples`] store hands it to a player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loaded {
    /// Decoded samples.
    Pcm(Pcm),
    /// An MP3 file, not decoded: a patch whose path ends in `.mp3`
    /// decodes it as its voices play it.
    Mp3(Arc<[u8]>),
}

/// Why a patch has no samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unloaded {
    /// The file is missing or does not decode.
    Missing,
    /// Resampled to [`RATE`], it would hold more than [`RESAMPLE_LIMIT`]
    /// frames.
    TooLong,
}

/// A patch's samples, shared by the cache and every note playing them.
#[derive(Debug, Clone)]
pub(super) enum Sample {
    Pcm(Arc<Pcm>),
    Mp3(Arc<Mp3>),
}

impl Sample {
    /// Prepares a loaded file for playing. A file at a path ending in
    /// `.mp3` plays at [`RATE`]: decoded samples are resampled, and an
    /// MP3 is decoded and resampled as it plays (or at once, when its
    /// frame headers give no rate, channels or frames). An MP3 at any
    /// other path is decoded at once and plays at its own rate.
    pub(super) fn prepare(loaded: Option<Loaded>, path: &str) -> Result<Self, Unloaded> {
        let to_rate = path.to_ascii_lowercase().ends_with(".mp3");
        let pcm = match loaded {
            None => return Err(Unloaded::Missing),
            Some(Loaded::Pcm(pcm)) => pcm,
            Some(Loaded::Mp3(bytes)) if to_rate => match Mp3::open(&bytes)? {
                Some(mp3) => return Ok(Self::Mp3(Arc::new(mp3))),
                None => mp3::decode(&bytes).map_err(|_| Unloaded::Missing)?,
            },
            Some(Loaded::Mp3(bytes)) => mp3::decode(&bytes).map_err(|_| Unloaded::Missing)?,
        };
        if to_rate {
            let pcm = resample(&pcm, RATE).ok_or(Unloaded::TooLong)?;
            return Ok(Self::Pcm(Arc::new(pcm)));
        }
        Ok(Self::Pcm(Arc::new(pcm)))
    }

    /// The rate it plays at.
    pub(super) fn rate(&self) -> u32 {
        match self {
            Self::Pcm(pcm) => pcm.rate,
            Self::Mp3(_) => RATE,
        }
    }

    /// Its frames at [`Sample::rate`].
    pub(super) fn frames(&self) -> u64 {
        match self {
            Self::Pcm(pcm) => pcm.frames() as u64,
            Self::Mp3(mp3) => mp3.length,
        }
    }

    /// The bytes it holds, as [`CACHE_BYTES`] counts them.
    fn bytes(&self) -> usize {
        match self {
            Self::Pcm(pcm) => pcm.samples.len() * 2,
            Self::Mp3(mp3) => mp3.bytes.len(),
        }
    }
}

/// An MP3 file played at [`RATE`], decoded as it plays: frame `i` is
/// frame `i` of [`resample`]`(&`[`mp3::decode`]`(file), RATE)`, the same
/// integer interpolation between the same two decoded frames. Its length
/// is that of the resampled file, from the frame count its headers give
/// ([`mp3::scan`]), which is the count it decodes to for every file the
/// install holds (the `every_mp3_decodes_in_full` census test).
///
/// **Kept:** two things are only known once a voice has decoded the whole
/// file. A file that fails to decode partway plays up to the failure (it
/// would have had no samples); its "no sample" fault is reported when a
/// voice first reaches the failure, once for the loaded file. One whose
/// frames change rate or channels partway ends there (it would have been
/// resampled at its last frame's rate). No file in the install does
/// either.
#[derive(Debug)]
pub(super) struct Mp3 {
    bytes: Arc<[u8]>,
    /// The rate and channels of its frame headers.
    rate: u32,
    channels: u16,
    /// Decoded frames at `rate`.
    frames: u64,
    /// Source frames per output frame, 32.32 fixed point, as
    /// [`resample`] steps.
    step: u128,
    /// Frames at [`RATE`].
    length: u64,
    /// Whether a voice has found that the file fails to decode partway,
    /// so its fault is reported once.
    failed: AtomicBool,
}

impl Mp3 {
    /// The file to stream, or None to decode it at once (a header with
    /// no rate, channels or frames, which [`resample`] passes through).
    fn open(bytes: &Arc<[u8]>) -> Result<Option<Self>, Unloaded> {
        let info = mp3::scan_shared(bytes).map_err(|_| Unloaded::Missing)?;
        if info.rate == 0 || info.channels == 0 || info.frames == 0 {
            return Ok(None);
        }
        let (step, length) = resampled(info.rate, info.frames).ok_or(Unloaded::TooLong)?;
        Ok(Some(Self {
            bytes: Arc::clone(bytes),
            rate: info.rate,
            channels: info.channels,
            frames: info.frames,
            step,
            length,
            failed: AtomicBool::new(false),
        }))
    }

    /// Where output frame `frame` falls in the decoded file: the frame
    /// before it and the fraction past it, 32.32 fixed point.
    fn at(&self, frame: u64) -> (u64, i64) {
        let position = self.step * u128::from(frame);
        ((position >> 32) as u64, (position & 0xffff_ffff) as i64)
    }
}

/// The step (source frames per output frame, 32.32 fixed point) and the
/// length at [`RATE`] of `frames` frames at `rate`, as [`resample`] gives
/// them: a file at [`RATE`] passes through, whatever its length; any other
/// is None past [`RESAMPLE_LIMIT`] frames.
fn resampled(rate: u32, frames: u64) -> Option<(u128, u64)> {
    let step = (u128::from(rate) << 32) / u128::from(RATE);
    if rate == RATE {
        return Some((step, frames));
    }
    let length = (u128::from(frames) << 32).div_ceil(step.max(1));
    let length = u64::try_from(length)
        .ok()
        .filter(|&f| usize::try_from(f).is_ok_and(|f| f <= RESAMPLE_LIMIT))?;
    Some((step, length))
}

/// Output frames a [`Cursor`] resamples at a time beyond those asked
/// for (about 46 ms), so it decodes and resamples in runs.
const RUN: u64 = 1024;

/// A voice's place in an [`Mp3`]: its decoder, the decoded frames it
/// still needs, and the frames it has resampled from them, each resampled
/// once, as [`resample`] does. Positions only move forward while it
/// plays; one that moves back (a loop) decodes from the start again.
pub(super) struct Cursor {
    /// The decoder, until the file ends or fails. Its reader holds a
    /// `dyn` source, which is not unwind safe; a panic mid-decode at worst
    /// leaves this voice's stream in a bad state, never the player's
    /// memory, so the player stays unwind safe as before.
    stream: Option<AssertUnwindSafe<mp3::Stream>>,
    /// Whether this voice found the file fails to decode partway, first
    /// of its voices, and has not said so yet.
    failed: bool,
    /// Decoded samples, interleaved, from decoded frame `decoded` on.
    source: Vec<i16>,
    decoded: u64,
    /// Resampled samples, interleaved, from output frame `base` on.
    samples: Vec<i16>,
    base: u64,
}

impl std::fmt::Debug for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cursor")
            .field("decoded", &self.decoded)
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Cursor {
    pub(super) fn new(mp3: &Mp3) -> Self {
        Self {
            stream: mp3::Stream::new(Arc::clone(&mp3.bytes))
                .ok()
                .map(AssertUnwindSafe),
            failed: false,
            source: Vec::new(),
            decoded: 0,
            samples: Vec::new(),
            base: 0,
        }
    }

    /// Makes output frames `first` to `last` readable, dropping those
    /// before them. False when the file does not decode that far.
    fn fill(&mut self, mp3: &Mp3, first: u64, last: u64) -> bool {
        let channels = usize::from(mp3.channels);
        if first < self.base {
            let failed = self.failed;
            *self = Self::new(mp3);
            self.failed = failed;
        }
        let end = self.base + (self.samples.len() / channels) as u64;
        if last < end {
            return true;
        }
        let drop = (first - self.base).min(end - self.base);
        self.samples.drain(..drop as usize * channels);
        self.base += drop;
        let until = (last + RUN).min(mp3.length - 1);
        // The decoded frames the run reads: from the one before its first
        // frame to the one after its last.
        let from = mp3.at(end).0;
        let to = (mp3.at(until).0 + 1).min(mp3.frames - 1);
        let decoded = self.decode(mp3, from, to);
        for frame in end..=until {
            let (at, fraction) = mp3.at(frame);
            let after = (at + 1).min(mp3.frames - 1);
            if after >= decoded {
                break;
            }
            let first = (at - self.decoded) as usize * channels;
            let second = (after - self.decoded) as usize * channels;
            for channel in 0..channels {
                let first = i64::from(self.source[first + channel]);
                let second = i64::from(self.source[second + channel]);
                self.samples
                    .push((first + (((second - first) * fraction) >> 32)) as i16);
            }
        }
        last < self.base + (self.samples.len() / channels) as u64
    }

    /// Decodes frames `from` to `to`, dropping those before `from`.
    /// Returns the end of the frames decoded: past `to`, unless the file
    /// fails to decode before then.
    fn decode(&mut self, mp3: &Mp3, from: u64, to: u64) -> u64 {
        let channels = usize::from(mp3.channels);
        let mut end = self.decoded + (self.source.len() / channels) as u64;
        let drop = from.saturating_sub(self.decoded).min(end - self.decoded);
        self.source.drain(..drop as usize * channels);
        self.decoded += drop;
        while to >= end {
            let Some(stream) = &mut self.stream else {
                break;
            };
            match stream.next_frame() {
                Ok(Some(frame)) if frame.rate == mp3.rate && frame.channels == mp3.channels => {
                    self.source.extend_from_slice(frame.samples);
                    end += (frame.samples.len() / channels) as u64;
                }
                Err(_) => {
                    self.failed |= !mp3.failed.swap(true, Ordering::Relaxed);
                    self.stream = None;
                }
                Ok(_) => self.stream = None,
            }
        }
        end
    }

    /// Whether this voice is the first to find that the file fails to
    /// decode partway; true once.
    pub(super) fn take_failure(&mut self) -> bool {
        std::mem::take(&mut self.failed)
    }

    /// One sample of output frame `frame`, which [`Cursor::fill`] made
    /// readable.
    fn sample(&self, mp3: &Mp3, frame: u64, channel: usize) -> i64 {
        let at = (frame - self.base) as usize * usize::from(mp3.channels) + channel;
        i64::from(self.samples[at])
    }
}

/// What a note reads its frames from.
pub(super) enum Frames<'a> {
    Pcm(&'a Pcm),
    Mp3(&'a Mp3, &'a mut Cursor),
}

impl Frames<'_> {
    /// Samples per frame, at least 1.
    pub(super) fn channels(&self) -> usize {
        match self {
            Self::Pcm(pcm) => usize::from(pcm.channels).max(1),
            Self::Mp3(mp3, _) => usize::from(mp3.channels),
        }
    }

    /// Makes frames `first` to `last` readable. False when they cannot
    /// be: the note ends.
    pub(super) fn fill(&mut self, first: u64, last: u64) -> bool {
        match self {
            Self::Pcm(_) => true,
            Self::Mp3(mp3, cursor) => cursor.fill(mp3, first, last),
        }
    }

    /// One sample of a frame [`Frames::fill`] made readable; a mono
    /// sound's one sample for either channel.
    pub(super) fn sample(&self, frame: u64, channel: usize) -> i64 {
        let channel = channel.min(self.channels() - 1);
        match self {
            Self::Pcm(pcm) => i64::from(pcm.samples[frame as usize * self.channels() + channel]),
            Self::Mp3(mp3, cursor) => cursor.sample(mp3, frame, channel),
        }
    }
}

/// Loaded samples by number, within a budget of bytes (see
/// [`CACHE_BYTES`]): the samples used longest ago go first. A number whose
/// samples did not load is kept, costing nothing.
#[derive(Debug)]
pub(super) struct SampleCache {
    /// Samples (or why there are none) and when they were last used.
    entries: BTreeMap<u32, (Result<Sample, Unloaded>, u64)>,
    /// Loaded entries by when they were last used, oldest first.
    order: BTreeMap<u64, u32>,
    clock: u64,
    bytes: usize,
    /// The budget: [`usize::MAX`] keeps every sample loaded.
    limit: usize,
}

impl SampleCache {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            order: BTreeMap::new(),
            clock: 0,
            bytes: 0,
            limit,
        }
    }

    pub(super) fn contains(&self, id: u32) -> bool {
        self.entries.contains_key(&id)
    }

    /// The samples of `id`, if they are here, marked as just used.
    pub(super) fn get(&mut self, id: u32) -> Option<Result<Sample, Unloaded>> {
        let (sample, used) = self.entries.get_mut(&id)?;
        if sample.is_ok() {
            self.order.remove(used);
            self.clock += 1;
            *used = self.clock;
            self.order.insert(self.clock, id);
        }
        Some(sample.clone())
    }

    /// Keeps samples for `id`, letting the oldest others go while the
    /// cache holds more than its budget.
    pub(super) fn insert(&mut self, id: u32, sample: Result<Sample, Unloaded>) {
        self.remove(id);
        self.clock += 1;
        if let Ok(sample) = &sample {
            self.bytes += sample.bytes();
            self.order.insert(self.clock, id);
        }
        self.entries.insert(id, (sample, self.clock));
        while self.bytes > self.limit {
            match self.order.first_key_value() {
                Some((_, &oldest)) if oldest != id => {
                    self.remove(oldest);
                }
                _ => break,
            }
        }
    }

    pub(super) fn remove(&mut self, id: u32) -> Option<Result<Sample, Unloaded>> {
        let (sample, used) = self.entries.remove(&id)?;
        if let Ok(loaded) = &sample {
            self.bytes -= loaded.bytes();
            self.order.remove(&used);
        }
        Some(sample)
    }

    /// The bytes of the samples it holds.
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_at_the_output_rate_passes_through_at_any_length() {
        let long = RESAMPLE_LIMIT as u64 + 432;
        assert_eq!(resampled(RATE, long), Some((1 << 32, long)));
        let limit = RESAMPLE_LIMIT as u64;
        assert_eq!(resampled(44_100, 2 * limit).map(|r| r.1), Some(limit));
        assert_eq!(resampled(44_100, 2 * limit + 1), None);
        let (step, length) = resampled(44_100, 1001).unwrap();
        assert_eq!((step, length), (2 << 32, 501));
        let pcm = Pcm {
            rate: 44_100,
            channels: 1,
            samples: vec![0; 1001],
        };
        assert_eq!(resample(&pcm, RATE).unwrap().frames() as u64, length);
    }
}
