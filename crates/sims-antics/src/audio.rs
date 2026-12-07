//! Deterministic clean-room PCM WAV synthesizer.
//!
//! Uses `libm` transcendental math and a deterministic xorshift32 noise
//! generator so output bytes are bit-identical across all platforms.

use crate::error::{Error, Result};
use std::f64::consts::TAU;

/// Default sample rate for synthesized open-pack audio effects (22.05 kHz mono 16-bit).
pub const SAMPLE_RATE: u32 = 22_050;
/// Minimum accepted custom sample rate (Hz).
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum accepted custom sample rate (Hz).
pub const MAX_SAMPLE_RATE: u32 = 192_000;
/// Maximum samples permitted in one synthesized WAV (60 seconds at 48 kHz = 2.88M samples).
pub const MAX_WAV_SAMPLES: usize = 60 * 48_000;

/// Built-in procedural sound effect presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundPreset {
    UiClick,
    Chime,
    WoodCreak,
    WaterFlush,
    SoftThud,
    PhoneRing,
    PhoneDial,
    Sizzle,
    ShowerSpray,
    WrenchClank,
    /// A bar of music for a stereo: a plucked melody over a bass line and a soft beat
    /// ([`synthesize_stereo_music`]).
    StereoMusic,
}

impl SoundPreset {
    /// Every preset's name in `.antics` (`Sound::preset("name", ..)`) and in an `object.toml`
    /// (`preset = "name"`).
    pub const NAMES: &[(&str, SoundPreset)] = &[
        ("ui_click", SoundPreset::UiClick),
        ("chime", SoundPreset::Chime),
        ("wood_creak", SoundPreset::WoodCreak),
        ("water_flush", SoundPreset::WaterFlush),
        ("soft_thud", SoundPreset::SoftThud),
        ("phone_ring", SoundPreset::PhoneRing),
        ("phone_dial", SoundPreset::PhoneDial),
        ("sizzle", SoundPreset::Sizzle),
        ("shower_spray", SoundPreset::ShowerSpray),
        ("wrench_clank", SoundPreset::WrenchClank),
        ("stereo_music", SoundPreset::StereoMusic),
    ];

    /// The preset a name in [`SoundPreset::NAMES`] stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<SoundPreset> {
        Self::NAMES
            .iter()
            .find(|(candidate, _)| *candidate == name)
            .map(|&(_, preset)| preset)
    }

    /// The preset's name in [`SoundPreset::NAMES`].
    #[must_use]
    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, preset)| *preset == self)
            .map_or("", |&(name, _)| name)
    }

    /// Every name in [`SoundPreset::NAMES`], comma-separated, for an error naming the choices.
    #[must_use]
    pub fn valid_names() -> String {
        crate::art::join_names(Self::NAMES)
    }
}

/// Custom parametric tone/noise synthesizer specification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthSpec {
    pub sample_rate: u32,
    pub duration_ms: u32,
    pub start_hz: f64,
    pub end_hz: f64,
    pub harmonic_mix: f64,
    pub noise_mix: f64,
    pub attack_ms: u32,
    pub decay_rate: f64,
    pub amplitude: f64,
    pub seed: u32,
}

/// Synthesizes a built-in sound preset into complete RIFF/WAVE bytes.
#[must_use]
pub fn synthesize_preset(preset: SoundPreset) -> Vec<u8> {
    let spec = match preset {
        SoundPreset::StereoMusic => return synthesize_stereo_music(),
        SoundPreset::UiClick => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 45,
            start_hz: 1100.0,
            end_hz: 620.0,
            harmonic_mix: 0.25,
            noise_mix: 0.15,
            attack_ms: 2,
            decay_rate: 48.0,
            amplitude: 0.65,
            seed: 0x1A2B_3C4D,
        },
        SoundPreset::Chime => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 360,
            start_hz: 660.0,
            end_hz: 880.0,
            harmonic_mix: 0.45,
            noise_mix: 0.0,
            attack_ms: 8,
            decay_rate: 7.5,
            amplitude: 0.60,
            seed: 0x2B3C_4D5E,
        },
        SoundPreset::WoodCreak => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 220,
            start_hz: 240.0,
            end_hz: 165.0,
            harmonic_mix: 0.55,
            noise_mix: 0.22,
            attack_ms: 15,
            decay_rate: 12.0,
            amplitude: 0.55,
            seed: 0x3C4D_5E6F,
        },
        SoundPreset::WaterFlush => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 420,
            start_hz: 320.0,
            end_hz: 120.0,
            harmonic_mix: 0.15,
            noise_mix: 0.78,
            attack_ms: 30,
            decay_rate: 5.0,
            amplitude: 0.58,
            seed: 0x4D5E_6F70,
        },
        SoundPreset::SoftThud => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 140,
            start_hz: 150.0,
            end_hz: 62.0,
            harmonic_mix: 0.20,
            noise_mix: 0.30,
            attack_ms: 4,
            decay_rate: 24.0,
            amplitude: 0.70,
            seed: 0x5E6F_7081,
        },
        SoundPreset::PhoneRing => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 480,
            start_hz: 840.0,
            end_hz: 920.0,
            harmonic_mix: 0.62,
            noise_mix: 0.04,
            attack_ms: 6,
            decay_rate: 3.2,
            amplitude: 0.58,
            seed: 0x6F70_8192,
        },
        SoundPreset::PhoneDial => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 180,
            start_hz: 770.0,
            end_hz: 770.0,
            harmonic_mix: 0.55,
            noise_mix: 0.02,
            attack_ms: 5,
            decay_rate: 6.5,
            amplitude: 0.52,
            seed: 0x7081_92A3,
        },
        SoundPreset::Sizzle => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 380,
            start_hz: 460.0,
            end_hz: 290.0,
            harmonic_mix: 0.18,
            noise_mix: 0.86,
            attack_ms: 18,
            decay_rate: 4.5,
            amplitude: 0.54,
            seed: 0x8192_A3B4,
        },
        SoundPreset::ShowerSpray => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 450,
            start_hz: 260.0,
            end_hz: 220.0,
            harmonic_mix: 0.10,
            noise_mix: 0.90,
            attack_ms: 40,
            decay_rate: 2.8,
            amplitude: 0.48,
            seed: 0x92A3_B4C5,
        },
        SoundPreset::WrenchClank => SynthSpec {
            sample_rate: SAMPLE_RATE,
            duration_ms: 160,
            start_hz: 1280.0,
            end_hz: 420.0,
            harmonic_mix: 0.72,
            noise_mix: 0.25,
            attack_ms: 2,
            decay_rate: 22.0,
            amplitude: 0.64,
            seed: 0xA3B4_C5D6,
        },
    };
    synthesize_wav(&spec).expect("built-in audio preset satisfies all bounds")
}

/// One note of [`STEREO_MELODY`] or [`STEREO_BASS`]: its start and length in sixteenths of a
/// bar, and its pitch in Hz.
type Note = (u32, u32, f64);

/// The stereo's bar: 120 beats a minute, four to the bar, in sixteenths of 125 ms.
const STEREO_SIXTEENTH_MS: u32 = 125;
/// A rising and falling C major figure (C5 E5 G5 C6 G5 E5 D5 G4 ...), plucked.
const STEREO_MELODY: [Note; 10] = [
    (0, 2, 523.25),
    (2, 2, 659.25),
    (4, 2, 783.99),
    (6, 2, 1046.50),
    (8, 1, 783.99),
    (9, 1, 659.25),
    (10, 2, 587.33),
    (12, 1, 392.00),
    (13, 1, 493.88),
    (14, 2, 523.25),
];
/// The bass under it: C2 for half the bar, then G2, then back to C2 for the last beat.
const STEREO_BASS: [Note; 3] = [(0, 8, 65.41), (8, 4, 98.00), (12, 4, 65.41)];

/// Synthesizes [`SoundPreset::StereoMusic`]: one bar (two seconds, to the whole sample) of a plucked melody with its
/// octave, a round bass and a soft noise beat on each quarter, mixed and normalized to 0.6 of
/// full scale. Deterministic like every preset ([`libm`] and a fixed xorshift32 seed), and the
/// bar ends on silence so a stereo that plays it again and again does not click between bars.
#[must_use]
pub fn synthesize_stereo_music() -> Vec<u8> {
    let rate = f64::from(SAMPLE_RATE);
    let sixteenth = (SAMPLE_RATE * STEREO_SIXTEENTH_MS / 1000) as usize;
    let len = sixteenth * 16;
    let mut mix = vec![0.0f64; len];

    // A plucked tone: a sine and its octave, a fast attack and an exponential decay, faded out
    // over its last tenth so it ends at zero.
    let mut add_note = |(start, steps, hz): Note, level: f64, decay: f64, octave: f64| {
        let begin = start as usize * sixteenth;
        let count = steps as usize * sixteenth;
        let attack = (rate * 0.004) as usize;
        for i in 0..count {
            let t = i as f64 / rate;
            let phase = TAU * hz * t;
            let tone = libm::sin(phase) + octave * libm::sin(phase * 2.0);
            let env_attack = (i as f64 / attack as f64).min(1.0);
            let frac = i as f64 / count as f64;
            let tail = if frac > 0.9 { (1.0 - frac) * 10.0 } else { 1.0 };
            mix[begin + i] += tone * level * env_attack * libm::exp(-decay * t) * tail;
        }
    };
    for note in STEREO_MELODY {
        add_note(note, 0.55, 5.5, 0.35);
    }
    for note in STEREO_BASS {
        add_note(note, 0.65, 1.2, 0.15);
    }

    // The beat: a short burst of smoothed noise on every quarter, the downbeat louder. Each
    // burst rises over 2 ms, so the bar starts (and comes round again) on silence, with no
    // click where it ends and starts over.
    let mut rng = 0x5EED_B0A7u32;
    let mut lp = 0.0f64;
    let hit = (rate * 0.06) as usize;
    let rise = (rate * 0.002) as usize;
    for beat in 0..4 {
        let begin = beat * 4 * sixteenth;
        let level = if beat == 0 { 0.35 } else { 0.22 };
        for i in 0..hit {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let white = (f64::from(rng) / f64::from(u32::MAX)) * 2.0 - 1.0;
            lp = lp * 0.55 + white * 0.45;
            let env = (i as f64 / rise as f64).min(1.0) * libm::exp(-60.0 * (i as f64 / rate));
            mix[begin + i] += lp * level * env;
        }
    }

    let peak = mix.iter().fold(0.0f64, |peak, s| peak.max(s.abs()));
    let gain = if peak > 0.0 { 0.6 / peak } else { 0.0 };
    let samples: Vec<i16> = mix
        .iter()
        .map(|s| ((s * gain).clamp(-1.0, 1.0) * f64::from(i16::MAX)) as i16)
        .collect();
    encode_pcm16_wav(SAMPLE_RATE, &samples).expect("the stereo's bar fits a WAV")
}

/// Synthesizes PCM 16-bit mono RIFF/WAVE bytes from a [`SynthSpec`], validating
/// sample rate, duration, finiteness, and maximum sample budget before allocating.
pub fn synthesize_wav(spec: &SynthSpec) -> Result<Vec<u8>> {
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&spec.sample_rate) {
        return Err(Error::new(format!(
            "WAV sample_rate {} outside supported {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} Hz range",
            spec.sample_rate
        )));
    }
    if spec.duration_ms == 0 {
        return Err(Error::new("WAV duration_ms must be > 0"));
    }
    if !spec.start_hz.is_finite()
        || !spec.end_hz.is_finite()
        || !spec.harmonic_mix.is_finite()
        || !spec.noise_mix.is_finite()
        || !spec.decay_rate.is_finite()
        || !spec.amplitude.is_finite()
    {
        return Err(Error::new("SynthSpec contains non-finite float parameters"));
    }
    let sample_count_u64 = (u64::from(spec.sample_rate) * u64::from(spec.duration_ms)) / 1000;
    let sample_count = usize::try_from(sample_count_u64)
        .ok()
        .filter(|&n| n > 0 && n <= MAX_WAV_SAMPLES)
        .ok_or_else(|| {
            Error::new(format!(
                "synthesized WAV sample count {sample_count_u64} outside 1..={MAX_WAV_SAMPLES}"
            ))
        })?;
    let attack_samples =
        usize::try_from(((u64::from(spec.sample_rate) * u64::from(spec.attack_ms)) / 1000).max(1))
            .unwrap_or(usize::MAX);

    let mut samples = Vec::with_capacity(sample_count);
    let mut phase = 0.0f64;
    let mut rng = spec.seed.max(1);
    let mut lp_noise = 0.0f64;
    let total_f = sample_count as f64;
    let dt = 1.0 / f64::from(spec.sample_rate);

    for i in 0..sample_count {
        let frac = i as f64 / total_f;
        let t = i as f64 * dt;
        let freq = spec.start_hz + (spec.end_hz - spec.start_hz) * frac;
        phase += TAU * freq * dt;

        let tone = libm::sin(phase) + spec.harmonic_mix * libm::sin(phase * 2.0);
        // Deterministic xorshift32 noise with gentle single-pole lowpass smoothing.
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        let white = (rng as f64 / f64::from(u32::MAX)) * 2.0 - 1.0;
        lp_noise = lp_noise * 0.65 + white * 0.35;

        let env_attack = if i < attack_samples {
            i as f64 / attack_samples as f64
        } else {
            1.0
        };
        let env_decay = libm::exp(-spec.decay_rate * t);
        let tail_fade = if frac > 0.9 { (1.0 - frac) * 10.0 } else { 1.0 };
        let mixed = (tone * (1.0 - spec.noise_mix) + lp_noise * spec.noise_mix)
            * env_attack
            * env_decay
            * tail_fade;
        let clamped = (mixed * spec.amplitude).clamp(-1.0, 1.0);
        samples.push((clamped * f64::from(i16::MAX)) as i16);
    }

    encode_pcm16_wav(spec.sample_rate, &samples)
}

/// Encodes mono 16-bit little-endian PCM samples into a valid RIFF/WAVE buffer,
/// checking sample rate, byte rate, and RIFF chunk size limits before allocating.
pub fn encode_pcm16_wav(sample_rate: u32, samples: &[i16]) -> Result<Vec<u8>> {
    if sample_rate == 0 {
        return Err(Error::new("WAV sample_rate must be non-zero"));
    }
    let byte_rate = sample_rate
        .checked_mul(2)
        .ok_or_else(|| Error::new("WAV byte_rate overflows u32"))?;
    let data_bytes_usize = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| Error::new("WAV PCM data byte length overflows usize"))?;
    let data_bytes = u32::try_from(data_bytes_usize)
        .map_err(|_| Error::new("WAV PCM data exceeds 32-bit RIFF limit"))?;
    let riff_size = 36u32
        .checked_add(data_bytes)
        .ok_or_else(|| Error::new("WAV RIFF chunk size overflows u32"))?;
    let total_len = 44usize
        .checked_add(data_bytes_usize)
        .ok_or_else(|| Error::new("WAV total output length overflows usize"))?;

    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    // fmt chunk
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt length
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format tag
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every preset, in declaration order.
    const ALL_PRESETS: [SoundPreset; 11] = [
        SoundPreset::UiClick,
        SoundPreset::Chime,
        SoundPreset::WoodCreak,
        SoundPreset::WaterFlush,
        SoundPreset::SoftThud,
        SoundPreset::PhoneRing,
        SoundPreset::PhoneDial,
        SoundPreset::Sizzle,
        SoundPreset::ShowerSpray,
        SoundPreset::WrenchClank,
        SoundPreset::StereoMusic,
    ];

    /// A preset's place in [`ALL_PRESETS`]: a new preset fails to compile here until it is
    /// listed.
    fn preset_index(preset: SoundPreset) -> usize {
        match preset {
            SoundPreset::UiClick => 0,
            SoundPreset::Chime => 1,
            SoundPreset::WoodCreak => 2,
            SoundPreset::WaterFlush => 3,
            SoundPreset::SoftThud => 4,
            SoundPreset::PhoneRing => 5,
            SoundPreset::PhoneDial => 6,
            SoundPreset::Sizzle => 7,
            SoundPreset::ShowerSpray => 8,
            SoundPreset::WrenchClank => 9,
            SoundPreset::StereoMusic => 10,
        }
    }

    #[test]
    fn every_preset_has_a_name_that_names_it() {
        assert_eq!(SoundPreset::NAMES.len(), ALL_PRESETS.len(), "one name each");
        for (i, &preset) in ALL_PRESETS.iter().enumerate() {
            assert_eq!(preset_index(preset), i, "{preset:?}");
            let name = preset.name();
            assert!(!name.is_empty(), "{preset:?} has a name");
            assert_eq!(SoundPreset::from_name(name), Some(preset), "{name}");
        }
        assert_eq!(
            SoundPreset::from_name("stereo_music"),
            Some(SoundPreset::StereoMusic)
        );
        assert_eq!(SoundPreset::from_name("stereo_jazz"), None);
    }

    /// The 16-bit samples of a synthesized WAV.
    fn samples(wav: &[u8]) -> Vec<i16> {
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[36..40], b"data");
        wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect()
    }

    #[test]
    fn the_stereo_music_is_a_two_second_bar_that_ends_on_silence() {
        let wav = synthesize_preset(SoundPreset::StereoMusic);
        assert_eq!(wav, synthesize_stereo_music(), "the preset is the bar");
        assert_eq!(wav, synthesize_stereo_music(), "and deterministic");
        let pcm = samples(&wav);
        // Sixteen whole sixteenths of 2,756 samples: two seconds, less four samples.
        assert_eq!(pcm.len(), 16 * 2_756, "two seconds");
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert_eq!(
            peak,
            (0.6 * f64::from(i16::MAX)) as u16,
            "normalized to 0.6"
        );
        // It starts and ends on silence, and each beat's burst rises into its first samples,
        // so played again from the top there is no click at the seam.
        let (first, last) = (pcm[0], *pcm.last().unwrap());
        assert!(last.unsigned_abs() < 64, "it ends on silence ({last})");
        assert!(first.unsigned_abs() < 64, "it starts on silence ({first})");
        assert!(
            (i32::from(last) - i32::from(first)).abs() < 64,
            "the seam is smooth ({last} to {first})"
        );
        for beat in 0..4 {
            let at = beat * pcm.len() / 4;
            let step = (i32::from(pcm[at + 1]) - i32::from(pcm[at])).abs();
            assert!(step < 1_000, "beat {beat} rises in ({step})");
        }
        // Every beat of the bar sounds: no quarter is silent.
        let quarter = pcm.len() / 4;
        for (beat, part) in pcm.chunks(quarter).enumerate() {
            let loud = part.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!(loud > 4_000, "beat {beat} sounds ({loud})");
        }
    }

    #[test]
    fn the_stereo_music_is_longer_and_richer_than_a_one_note_preset() {
        let music = samples(&synthesize_preset(SoundPreset::StereoMusic));
        let thud = samples(&synthesize_preset(SoundPreset::SoftThud));
        assert!(music.len() > thud.len() * 4);
        // A melody changes pitch: count the sign changes in each eighth of the bar, which
        // follow the pitch of the loudest note sounding.
        let eighth = music.len() / 8;
        let crossings: Vec<usize> = music
            .chunks(eighth)
            .map(|part| part.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count())
            .collect();
        let (low, high) = (
            crossings.iter().min().unwrap(),
            crossings.iter().max().unwrap(),
        );
        assert!(high > low, "the pitch moves through the bar: {crossings:?}");
    }
}
