//! The render cache: surface fingerprints, the cached base layer, cached
//! highlights and resolved surfaces.

use super::*;

pub(super) const MAX_HIGHLIGHT_CACHE_ENTRIES: usize = 128;
pub(super) const MAX_RENDER_CACHE_BYTES: usize = 32 * 1024 * 1024;
pub(super) const CANVAS_BYTES_PER_PIXEL: usize =
    std::mem::size_of::<u32>() + std::mem::size_of::<u16>() + std::mem::size_of::<u16>();

pub(super) fn surface_bytes(surface: &Surface565) -> usize {
    surface
        .pixels
        .len()
        .saturating_mul(std::mem::size_of::<u16>())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SurfaceFingerprint {
    width: usize,
    height: usize,
    len: usize,
    hash: u64,
}

pub(super) fn fingerprint_surface(surface: &Surface565) -> SurfaceFingerprint {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h0 = 0x9e37_79b9_7f4a_7c15u64 ^ (surface.width as u64);
    let mut h1 = 0xbf58_476d_1ce4_e5b9u64 ^ (surface.height as u64);
    let mut h2 = 0x94d0_49bb_1331_11ebu64 ^ (surface.pixels.len() as u64);
    let mut h3 = 0xd6e8_feb8_6659_fd93u64;
    let (chunks, rem) = surface.pixels.as_chunks::<16>();
    for chunk in chunks {
        let w0 = u64::from(chunk[0])
            | (u64::from(chunk[1]) << 16)
            | (u64::from(chunk[2]) << 32)
            | (u64::from(chunk[3]) << 48);
        let w1 = u64::from(chunk[4])
            | (u64::from(chunk[5]) << 16)
            | (u64::from(chunk[6]) << 32)
            | (u64::from(chunk[7]) << 48);
        let w2 = u64::from(chunk[8])
            | (u64::from(chunk[9]) << 16)
            | (u64::from(chunk[10]) << 32)
            | (u64::from(chunk[11]) << 48);
        let w3 = u64::from(chunk[12])
            | (u64::from(chunk[13]) << 16)
            | (u64::from(chunk[14]) << 32)
            | (u64::from(chunk[15]) << 48);
        h0 = (h0 ^ w0).wrapping_mul(K).rotate_left(27);
        h1 = (h1 ^ w1).wrapping_mul(K).rotate_left(27);
        h2 = (h2 ^ w2).wrapping_mul(K).rotate_left(27);
        h3 = (h3 ^ w3).wrapping_mul(K).rotate_left(27);
    }
    let mut hash = h0 ^ h1.rotate_left(13) ^ h2.rotate_left(29) ^ h3.rotate_left(47);
    for &p in rem {
        hash = (hash ^ u64::from(p)).wrapping_mul(K).rotate_left(11);
    }
    SurfaceFingerprint {
        width: surface.width,
        height: surface.height,
        len: surface.pixels.len(),
        hash,
    }
}

pub(super) struct CachedStaticLot {
    pub(super) index: usize,
    pub(super) id: u16,
    pub(super) cell_origin: [i32; 2],
    pub(super) highlight_565: Option<u16>,
    pub(super) normal: Surface565,
    pub(super) cutaway: Option<Surface565>,
}

pub(super) struct CachedBaseLayer {
    pub(super) viewport: [u32; 2],
    pub(super) kind: NeighborhoodKind,
    pub(super) opaque_overlays: bool,
    pub(super) large_frame: Option<Surface565>,
    pub(super) backdrop: Surface565,
    pub(super) pre_lot_wave: Option<Surface565>,
    pub(super) static_lots: Vec<CachedStaticLot>,
    pub(super) canvas: Canvas,
    pub(super) bytes: usize,
}

impl CachedBaseLayer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn matches(
        &self,
        viewport: [u32; 2],
        map: &NeighborhoodMap,
        options: &RenderOptions,
        active_large_frame: Option<&Surface565>,
        pre_lot_wave: Option<&Surface565>,
        excluded: &[bool],
        static_count: usize,
    ) -> bool {
        if self.viewport != viewport
            || self.kind != map.kind
            || self.opaque_overlays != map.opaque_overlays
            || self.static_lots.len() != static_count
            || self.large_frame.as_ref() != active_large_frame
            || self.pre_lot_wave.as_ref() != pre_lot_wave
            || self.backdrop != map.backdrop
        {
            return false;
        }
        let mut cached_iter = self.static_lots.iter();
        for (index, lot) in map.lots.iter().enumerate() {
            if excluded[index] {
                continue;
            }
            let Some(cached) = cached_iter.next() else {
                return false;
            };
            let highlight_565 = map.highlight_rgb_for(lot, options).map(pack_565);
            if cached.index != index
                || cached.id != lot.id
                || cached.cell_origin != lot.cell_origin
                || cached.highlight_565 != highlight_565
                || cached.normal != lot.normal
            {
                return false;
            }
            let cutaway_matches = match highlight_565 {
                Some(_) => cached.cutaway.as_ref() == lot.roofs_off.as_ref(),
                None => cached.cutaway.is_none(),
            };
            if !cutaway_matches {
                return false;
            }
        }
        cached_iter.next().is_none()
    }
}

type HighlightCacheKey = (
    u16,
    bool,
    u16,
    SurfaceFingerprint,
    Option<SurfaceFingerprint>,
);

pub(super) struct CachedHighlight {
    pub(super) normal: Surface565,
    pub(super) cutaway: Option<Surface565>,
    pub(super) surface: Arc<Surface565>,
    pub(super) bytes: usize,
}

#[derive(Default)]
pub(super) struct NeighborhoodRenderCache {
    pub(super) base: Option<CachedBaseLayer>,
    pub(super) highlights: BTreeMap<HighlightCacheKey, CachedHighlight>,
    pub(super) highlight_bytes: usize,
}

impl NeighborhoodRenderCache {
    pub(super) fn base_bytes(&self) -> usize {
        self.base.as_ref().map_or(0, |b| b.bytes)
    }

    pub(super) fn clear_highlights(&mut self) {
        self.highlights.clear();
        self.highlight_bytes = 0;
    }
}

static NEIGHBORHOOD_RENDER_CACHE: OnceLock<Mutex<NeighborhoodRenderCache>> = OnceLock::new();

pub(super) fn render_cache() -> &'static Mutex<NeighborhoodRenderCache> {
    NEIGHBORHOOD_RENDER_CACHE.get_or_init(|| Mutex::new(NeighborhoodRenderCache::default()))
}

pub(super) fn valid_drawable_size(surface: &Surface565) -> (usize, usize) {
    if surface.is_valid() && surface.width > 0 && surface.height > 0 {
        (surface.width, surface.height)
    } else {
        (0, 0)
    }
}

pub(super) enum ResolvedSurface<'a> {
    Borrowed(&'a Surface565),
    Cached(Arc<Surface565>),
}

impl Deref for ResolvedSurface<'_> {
    type Target = Surface565;

    #[inline]
    fn deref(&self) -> &Surface565 {
        match self {
            Self::Borrowed(s) => s,
            Self::Cached(s) => s,
        }
    }
}
