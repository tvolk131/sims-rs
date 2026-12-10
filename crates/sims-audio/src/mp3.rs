//! MPEG-1 Layer III (MP3): the radio stations' music.
//!
//! The install's 141 MP3 files are all 44,100 Hz MPEG-1 Layer III
//! streams (checked by the census test). Decoding uses the `symphonia`
//! MP3 decoder, a pure-Rust implementation. Its output is floating point
//! and converted to 16-bit with symphonia's own conversion, so a digest
//! of decoded MP3 PCM is only pinned on the machine that took it. Music is
//! presentation: nothing in the simulation reads it.

use crate::{Error, Pcm, Result};
use std::sync::Arc;
use symphonia_bundle_mp3::{MpaDecoder, MpaReader};
use symphonia_core::audio::SampleBuffer;
use symphonia_core::codecs::{CodecParameters, Decoder, DecoderOptions};
use symphonia_core::errors::Error as SymphoniaError;
use symphonia_core::formats::{FormatOptions, FormatReader};
use symphonia_core::io::{MediaSourceStream, MediaSourceStreamOptions};

fn error(error: SymphoniaError) -> Error {
    Error::format("MP3", 0, error.to_string())
}

/// What a frame scan finds without decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub rate: u32,
    pub channels: u16,
    /// MPEG frames in the stream.
    pub packets: u64,
    /// Decoded frames (one sample per channel) the stream holds, as the
    /// frame headers count them.
    pub frames: u64,
}

fn open<T: AsRef<[u8]> + Send + Sync + 'static>(bytes: T) -> Result<MpaReader> {
    let source = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes)),
        MediaSourceStreamOptions::default(),
    );
    MpaReader::try_new(source, &FormatOptions::default()).map_err(error)
}

fn is_end(error: &SymphoniaError) -> bool {
    matches!(error, SymphoniaError::IoError(e) if e.kind() == std::io::ErrorKind::UnexpectedEof)
}

fn params(reader: &MpaReader) -> Result<CodecParameters> {
    Ok(reader
        .default_track()
        .ok_or_else(|| Error::format("MP3", 0, "no audio track"))?
        .codec_params
        .clone())
}

/// Walks the stream's frame headers without decoding.
pub fn scan(bytes: &[u8]) -> Result<Info> {
    scan_reader(open(bytes.to_vec())?)
}

/// [`scan`] of a stream shared with its decoders, read in place.
pub(crate) fn scan_shared(bytes: &Arc<[u8]>) -> Result<Info> {
    scan_reader(open(Arc::clone(bytes))?)
}

fn scan_reader(mut reader: MpaReader) -> Result<Info> {
    let params = params(&reader)?;
    let mut info = Info {
        rate: params.sample_rate.unwrap_or(0),
        channels: params.channels.map_or(0, |c| c.count() as u16),
        packets: 0,
        frames: 0,
    };
    loop {
        match reader.next_packet() {
            Ok(packet) => {
                info.packets += 1;
                info.frames += packet.dur;
            }
            Err(e) if is_end(&e) => break,
            Err(e) => return Err(error(e)),
        }
    }
    Ok(info)
}

/// Decodes the whole stream into PCM.
pub fn decode(bytes: &[u8]) -> Result<Pcm> {
    decode_packets(bytes, u64::MAX)
}

/// Decodes at most the first `limit` MPEG frames.
pub fn decode_packets(bytes: &[u8], limit: u64) -> Result<Pcm> {
    let mut stream = Stream::new(bytes.to_vec())?;
    let mut pcm = Pcm {
        rate: stream.rate,
        channels: stream.channels,
        samples: Vec::new(),
    };
    let mut packets = 0;
    while packets < limit {
        let Some(frame) = stream.next_frame()? else {
            break;
        };
        packets += 1;
        pcm.rate = frame.rate;
        pcm.channels = frame.channels;
        pcm.samples.extend_from_slice(frame.samples);
    }
    Ok(pcm)
}

/// One decoded MPEG frame: its interleaved samples, with the rate and
/// channel count its header gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub rate: u32,
    pub channels: u16,
    pub samples: &'a [i16],
}

/// A stream decoded one MPEG frame at a time, as [`decode_packets`]
/// decodes it: the frames it yields, joined, are that function's
/// samples. The 16-bit buffer the decoder's output is converted into is
/// kept from frame to frame, and grown only when a frame does not fit.
pub struct Stream {
    reader: MpaReader,
    decoder: MpaDecoder,
    buffer: Option<SampleBuffer<i16>>,
    /// The rate and channel count of the stream's first frame header.
    pub rate: u32,
    pub channels: u16,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream")
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .finish_non_exhaustive()
    }
}

impl Stream {
    /// Opens a stream over `bytes` (a `Vec<u8>`, or an `Arc<[u8]>`
    /// shared with other streams).
    pub fn new<T: AsRef<[u8]> + Send + Sync + 'static>(bytes: T) -> Result<Self> {
        let reader = open(bytes)?;
        let params = params(&reader)?;
        let decoder = MpaDecoder::try_new(&params, &DecoderOptions::default()).map_err(error)?;
        Ok(Self {
            reader,
            decoder,
            buffer: None,
            rate: params.sample_rate.unwrap_or(0),
            channels: params.channels.map_or(0, |c| c.count() as u16),
        })
    }

    /// Decodes the next MPEG frame, or returns None at the end of the
    /// stream.
    pub fn next_frame(&mut self) -> Result<Option<Frame<'_>>> {
        let packet = match self.reader.next_packet() {
            Ok(packet) => packet,
            Err(e) if is_end(&e) => return Ok(None),
            Err(e) => return Err(error(e)),
        };
        let decoded = self.decoder.decode(&packet).map_err(error)?;
        let spec = *decoded.spec();
        let needed = decoded.capacity() * spec.channels.count();
        if self.buffer.as_ref().is_some_and(|b| b.capacity() < needed) {
            self.buffer = None;
        }
        let buffer = self
            .buffer
            .get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        buffer.copy_interleaved_ref(decoded);
        Ok(Some(Frame {
            rate: spec.rate,
            channels: spec.channels.count() as u16,
            samples: buffer.samples(),
        }))
    }
}
