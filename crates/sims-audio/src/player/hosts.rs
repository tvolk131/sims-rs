//! What a player reads from: its sample stores (`Samples`) and the simulation's
//! answers about objects (`Sources`).

use super::*;

/// Where the player gets a patch's samples.
pub trait Samples {
    /// The decoded sample file at an install-relative path, if any.
    fn load(&mut self, path: &str) -> Option<Pcm>;

    /// The sample file at an install-relative path as the player takes
    /// it: decoded, or an MP3 file's bytes, which the player decodes as
    /// it plays them ([`Loaded`]). [`Samples::load`]'s samples unless a
    /// store says otherwise; a store that can hand over MP3 files
    /// undecoded should, as decoding a song at once takes a long time.
    fn load_sample(&mut self, path: &str) -> Option<Loaded> {
        self.load(path).map(Loaded::Pcm)
    }

    /// The bytes of samples a player keeps before it lets those used
    /// longest ago go, to load them again when next played; None (unless
    /// a store says otherwise) keeps every sample it loads. Only a store
    /// that loads a path the same every time should give a budget, such
    /// as [`CACHE_BYTES`].
    fn cache_bytes(&self) -> Option<usize> {
        None
    }
}

/// A sound file's bytes as [`Samples::load_sample`] hands them over.
fn sample_of(bytes: Vec<u8>) -> Option<Loaded> {
    match crate::decode::Kind::sniff(&bytes)? {
        crate::decode::Kind::Mp3 => Some(Loaded::Mp3(bytes.into())),
        kind => kind.decode(&bytes).ok().map(Loaded::Pcm),
    }
}

impl Samples for SoundFiles {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        let bytes = self.get(path)?.read().ok()?;
        crate::decode::decode(&bytes)?.ok()
    }

    fn load_sample(&mut self, path: &str) -> Option<Loaded> {
        sample_of(self.get(path)?.read().ok()?)
    }

    fn cache_bytes(&self) -> Option<usize> {
        Some(CACHE_BYTES)
    }
}

impl Samples for Arc<SoundFiles> {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        let bytes = self.get(path)?.read().ok()?;
        crate::decode::decode(&bytes)?.ok()
    }

    fn load_sample(&mut self, path: &str) -> Option<Loaded> {
        sample_of(self.get(path)?.read().ok()?)
    }

    fn cache_bytes(&self) -> Option<usize> {
        Some(CACHE_BYTES)
    }
}

impl Samples for BTreeMap<String, Pcm> {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        self.get(path).cloned()
    }

    fn cache_bytes(&self) -> Option<usize> {
        Some(CACHE_BYTES)
    }
}

/// What the player asks the game about objects. [`crate::sources`]
/// has the original's answers.
pub trait Sources {
    /// What a script asks about an object (`getsrcdatafield`): the
    /// answer for an object ID and a field, as both source registers hold
    /// them, or None for a field the original refuses (the destination
    /// then keeps its value).
    fn field(&self, source: i32, field: i32) -> Option<i32>;

    /// Where an object is, for its sound's volume and pan
    /// ([`crate::placement`]): `sims_sim::Object::position` (the
    /// original's object +0xf8, +0xf4 and +0x110, 0x570dc9), or None for
    /// an ID that names no object.
    fn position(&self, object: i32) -> Option<[i32; 3]>;

    /// Where an object is on the screen, with the view: asked for a
    /// track whose `Spl` (register 57) is not 0, which is every track,
    /// since `Spl` starts at 20 and no script writes it. Without it the
    /// placement is a fault, and the track keeps its `extvol` and `pan`.
    fn projection(&self, object: i32) -> Option<Projection>;

    /// *(code)* The lot's house number (global 10, `0x571093`:
    /// `[[0x6e48bc]+0x1c]+0x24`, sign-extended to 32 bits; 0 when no
    /// game is loaded). The day and night loop (`0x57492a`) uses it to
    /// skip [`NITE_LOOP`] on lots 20 to 29.
    fn lot(&self) -> i32 {
        0
    }
}

/// Answers 0 to every field, and has every object on the lot, at 1, 1
/// on the ground floor, in the middle of an 800 by 600 screen at the
/// near zoom: where the placement gives full volume in the centre.
pub struct NoSources;

/// Where [`NoSources`] has every object on the screen.
pub const MIDDLE: Projection = Projection {
    at: [400, 300],
    screen: [800, 600],
    zoom: 3,
    shown_level: 1,
};

impl Sources for NoSources {
    fn field(&self, _: i32, _: i32) -> Option<i32> {
        Some(0)
    }

    fn position(&self, _: i32) -> Option<[i32; 3]> {
        Some([1, 1, 1])
    }

    fn projection(&self, _: i32) -> Option<Projection> {
        Some(MIDDLE)
    }
}
