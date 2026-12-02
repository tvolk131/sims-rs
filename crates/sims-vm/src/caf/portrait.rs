//! A Sim's portrait bitmaps and the 24-bit BMP encoder.

use super::*;

/// Complete set of six encoded 24-bit Windows BMP portraits (`BMP_ 2002..=2007`)
/// to embed into a synthesized `User%05d.iff` character file.
///
/// Hosts that render 3D Sim portraits via `sims_people::caf_preview::render_portrait`
/// pass the six resulting RGBA canvases through [`PortraitBitmaps::from_images`].
/// Fields are private so every instance is guaranteed to hold canonical
/// uncompressed 24-bit bottom-up BMPs at exact native dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortraitBitmaps {
    faces_2002: Vec<u8>,
    relationship_2003: Vec<u8>,
    pub(super) new_image_2004: Vec<u8>,
    speech_med_2005: Vec<u8>,
    speech_large_2006: Vec<u8>,
    web_image_2007: Vec<u8>,
}

impl PortraitBitmaps {
    /// Encodes all six RGBA portrait images (e.g. from `sims_people::caf_preview`)
    /// into uncompressed 24-bit bottom-up Windows BMP payloads matching
    /// `User00172.iff`, validating every image's dimensions.
    pub fn from_images(
        faces_2002: &Image,
        relationship_2003: &Image,
        new_image_2004: &Image,
        speech_med_2005: &Image,
        speech_large_2006: &Image,
        web_image_2007: &Image,
    ) -> Result<Self, CafError> {
        let encode_checked = |kind: PortraitKind, image: &Image| -> Result<Vec<u8>, CafError> {
            let [w, h] = kind.expected_size();
            if image.width != w || image.height != h {
                return Err(CafError::InvalidPortrait(format!(
                    "BMP_ {} ({}) expected {}x{}, got {}x{}",
                    kind.chunk_id(),
                    kind.label(),
                    w,
                    h,
                    image.width,
                    image.height
                )));
            }
            encode_bmp24(image)
        };
        Ok(Self {
            faces_2002: encode_checked(PortraitKind::Faces2002, faces_2002)?,
            relationship_2003: encode_checked(PortraitKind::Relationship2003, relationship_2003)?,
            new_image_2004: encode_checked(PortraitKind::NewImage2004, new_image_2004)?,
            speech_med_2005: encode_checked(PortraitKind::SpeechMed2005, speech_med_2005)?,
            speech_large_2006: encode_checked(PortraitKind::SpeechLarge2006, speech_large_2006)?,
            web_image_2007: encode_checked(PortraitKind::WebImage2007, web_image_2007)?,
        })
    }

    /// Validates six already-encoded Windows BMP payloads (confirming each
    /// decodes cleanly via [`sims_formats::bitmap::bmp`] and matches its native
    /// dimensions) and normalizes every payload to Complete Collection's
    /// uncompressed 24-bit bottom-up BMP layout via [`encode_bmp24`].
    pub fn from_raw_bmps(
        faces_2002: Vec<u8>,
        relationship_2003: Vec<u8>,
        new_image_2004: Vec<u8>,
        speech_med_2005: Vec<u8>,
        speech_large_2006: Vec<u8>,
        web_image_2007: Vec<u8>,
    ) -> Result<Self, CafError> {
        let normalize = |kind: PortraitKind, bytes: &[u8]| -> Result<Vec<u8>, CafError> {
            let decoded = bmp(bytes).map_err(|e| {
                CafError::InvalidPortrait(format!("BMP_ {} invalid BMP: {e}", kind.chunk_id()))
            })?;
            let [w, h] = kind.expected_size();
            if decoded.width != w || decoded.height != h {
                return Err(CafError::InvalidPortrait(format!(
                    "BMP_ {} expected {}x{}, got {}x{}",
                    kind.chunk_id(),
                    w,
                    h,
                    decoded.width,
                    decoded.height
                )));
            }
            encode_bmp24(&decoded)
        };
        Ok(Self {
            faces_2002: normalize(PortraitKind::Faces2002, &faces_2002)?,
            relationship_2003: normalize(PortraitKind::Relationship2003, &relationship_2003)?,
            new_image_2004: normalize(PortraitKind::NewImage2004, &new_image_2004)?,
            speech_med_2005: normalize(PortraitKind::SpeechMed2005, &speech_med_2005)?,
            speech_large_2006: normalize(PortraitKind::SpeechLarge2006, &speech_large_2006)?,
            web_image_2007: normalize(PortraitKind::WebImage2007, &web_image_2007)?,
        })
    }

    /// Builds a valid set of six 24-bit BMP portraits at exact native
    /// dimensions using the native per-resource background colors, for headless
    /// callers or tests without a 3D renderer.
    #[must_use]
    pub fn placeholder() -> Self {
        let make = |kind: PortraitKind| {
            let [w, h] = kind.expected_size();
            let [r, g, b] = kind.default_bg();
            let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
            for _ in 0..(w * h) {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
            encode_bmp24(&Image {
                width: w,
                height: h,
                rgba,
            })
            .expect("native placeholder dimensions are valid")
        };
        Self {
            faces_2002: make(PortraitKind::Faces2002),
            relationship_2003: make(PortraitKind::Relationship2003),
            new_image_2004: make(PortraitKind::NewImage2004),
            speech_med_2005: make(PortraitKind::SpeechMed2005),
            speech_large_2006: make(PortraitKind::SpeechLarge2006),
            web_image_2007: make(PortraitKind::WebImage2007),
        }
    }

    /// Returns the encoded BMP bytes for `kind`.
    #[must_use]
    pub fn chunk_bytes(&self, kind: PortraitKind) -> &[u8] {
        match kind {
            PortraitKind::Faces2002 => &self.faces_2002,
            PortraitKind::Relationship2003 => &self.relationship_2003,
            PortraitKind::NewImage2004 => &self.new_image_2004,
            PortraitKind::SpeechMed2005 => &self.speech_med_2005,
            PortraitKind::SpeechLarge2006 => &self.speech_large_2006,
            PortraitKind::WebImage2007 => &self.web_image_2007,
        }
    }
}

/// Encodes a top-down RGBA [`Image`] into an uncompressed 24-bit bottom-up
/// Windows BMP matching Complete Collection 1.91's `BMP_ 2002..=2007` chunks
/// (`bfSize = 0`, `bfOffBits = 54`, `biSize = 40`, `biBitCount = 24`,
/// `biCompression = 0`, `biSizeImage = 0`, BGR rows padded to 4 bytes).
pub fn encode_bmp24(image: &Image) -> Result<Vec<u8>, CafError> {
    if image.width == 0 || image.height == 0 {
        return Err(CafError::InvalidPortrait(
            "portrait image dimensions must be non-zero".into(),
        ));
    }
    let w = image.width as usize;
    let h = image.height as usize;
    let expected_rgba = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| CafError::InvalidPortrait("portrait image size overflows".into()))?;
    if image.rgba.len() != expected_rgba {
        return Err(CafError::InvalidPortrait(format!(
            "portrait RGBA buffer len {} does not match {}x{}x4 ({expected_rgba})",
            image.rgba.len(),
            image.width,
            image.height
        )));
    }
    let width_i32 = i32::try_from(image.width)
        .map_err(|_| CafError::InvalidPortrait("portrait width exceeds i32::MAX".into()))?;
    let height_i32 = i32::try_from(image.height)
        .map_err(|_| CafError::InvalidPortrait("portrait height exceeds i32::MAX".into()))?;
    let row_bytes = w
        .checked_mul(3)
        .ok_or_else(|| CafError::InvalidPortrait("portrait row overflows".into()))?;
    let stride = row_bytes.div_ceil(4) * 4;
    let pad = stride - row_bytes;
    let total_len = 54usize
        .checked_add(
            stride
                .checked_mul(h)
                .ok_or_else(|| CafError::InvalidPortrait("portrait BMP size overflows".into()))?,
        )
        .ok_or_else(|| CafError::InvalidPortrait("portrait BMP size overflows".into()))?;

    let mut out = Vec::with_capacity(total_len);
    // 14-byte BITMAPFILEHEADER (native Sims.exe leaves bfSize = 0).
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&0u32.to_le_bytes()); // bfSize
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved1
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved2
    out.extend_from_slice(&54u32.to_le_bytes()); // bfOffBits
    // 40-byte BITMAPINFOHEADER.
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&width_i32.to_le_bytes()); // biWidth
    out.extend_from_slice(&height_i32.to_le_bytes()); // biHeight (positive = bottom-up)
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    out.extend_from_slice(&0u32.to_le_bytes()); // biSizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    // Bottom-up BGR rows with 4-byte alignment padding.
    for stored_row in 0..h {
        let src_y = h - 1 - stored_row;
        let row_start = src_y * w * 4;
        for x in 0..w {
            let p = row_start + x * 4;
            out.push(image.rgba[p + 2]);
            out.push(image.rgba[p + 1]);
            out.push(image.rgba[p]);
        }
        out.resize(out.len() + pad, 0);
    }
    Ok(out)
}
