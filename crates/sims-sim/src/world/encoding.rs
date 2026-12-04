//! Encoding, decoding and snapshots, and hashing a world.

use super::*;

impl World {
    /// The canonical encoding: postcard, which writes fields in declaration
    /// order, integers as little-endian varints, floats as their raw bits,
    /// and maps in key order. It is the same on every platform, and it is
    /// what snapshots store and what [`World::hash`] digests.
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("encoding to memory cannot fail")
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut world: Self =
            postcard::from_bytes(bytes).map_err(|e| Error::Snapshot(e.to_string()))?;
        world.mark_all_frame_storage_dirty();
        Ok(world)
    }

    /// A world snapshot's save payload
    /// ([`crate::autosave::SavePayloadKind::WorldSnapshot`]): the canonical
    /// encoding ([`World::encode`]), then the pending indicator refreshes
    /// ([`World::indicator_queues`]), then non-zero stored animator placement
    /// offsets (`+0x8c..+0x94`, [`crate::animator::Animator::offset`]), both
    /// omitted from the canonical encoding, and, only when some person's body
    /// node holds a scale other than the identity, the body scales
    /// ([`World::body_scales`]). The canonical encoding comes first
    /// and unchanged, so [`World::decode`], which reads it and stops, still
    /// reads the payload, as an older build does. A world with every body at
    /// the identity encodes as it did before the scales were kept.
    pub fn encode_snapshot(&self) -> Vec<u8> {
        let mut bytes = self.encode();
        let queues =
            postcard::to_allocvec(&self.indicator_queues).expect("encoding to memory cannot fail");
        bytes.extend_from_slice(&queues);
        let offsets: BTreeMap<u16, [sims_core::F32; 3]> = self
            .animators
            .iter()
            .filter(|(_, a)| a.offset != [sims_core::F32::ZERO; 3])
            .map(|(&id, a)| (id, a.offset))
            .collect();
        let offsets = postcard::to_allocvec(&offsets).expect("encoding to memory cannot fail");
        bytes.extend_from_slice(&offsets);
        if !self.body_scales.is_empty() {
            let scales =
                postcard::to_allocvec(&self.body_scales).expect("encoding to memory cannot fail");
            bytes.extend_from_slice(&scales);
        }
        bytes
    }

    /// Reads [`World::encode_snapshot`]'s payload. A payload with nothing
    /// after the world (one saved before the refreshes were kept) has none
    /// pending and empty star pools: a caller that plays the world on
    /// takes its pools from where its stars stand, through
    /// [`World::decode_snapshot_parts`].
    pub fn decode_snapshot(bytes: &[u8]) -> Result<Self> {
        let (mut world, queues, _) = Self::decode_snapshot_parts(bytes)?;
        world.indicator_queues = queues.unwrap_or_default();
        Ok(world)
    }

    /// [`World::decode_snapshot`]'s parts: the world (with any decoded
    /// animator placement offsets already applied to matching animators, any
    /// body scales ([`World::body_scales`]) of its people, and
    /// no pending indicator refreshes), the payload's own refreshes and star
    /// pools (`None` for a payload saved before they were kept), and the
    /// payload's stored animator offsets (`None` for an older payload saved
    /// before offsets were persisted, `Some(map)` for a current snapshot where
    /// an empty map means explicitly all-zero offsets).
    #[allow(clippy::type_complexity)]
    pub fn decode_snapshot_parts(
        bytes: &[u8],
    ) -> Result<(
        Self,
        Option<IndicatorQueues>,
        Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    )> {
        let (mut world, rest): (Self, _) =
            postcard::take_from_bytes(bytes).map_err(|e| Error::Snapshot(e.to_string()))?;
        let (queues, animator_offsets) = if rest.is_empty() {
            (None, None)
        } else {
            let (queues, rest) = postcard::take_from_bytes::<IndicatorQueues>(rest)
                .map_err(|e| Error::Snapshot(format!("indicator refreshes: {e}")))?;
            if rest.is_empty() {
                (Some(queues), None)
            } else {
                let (mut offsets, rest) =
                    postcard::take_from_bytes::<BTreeMap<u16, [sims_core::F32; 3]>>(rest)
                        .map_err(|e| Error::Snapshot(format!("animator offsets: {e}")))?;
                if !rest.is_empty() {
                    let (scales, rest) = crate::body_scale::take_body_scales(rest)
                        .map_err(|e| Error::Snapshot(format!("body scales: {e}")))?;
                    if !rest.is_empty() {
                        return Err(Error::Snapshot(format!(
                            "{} bytes after the body scales",
                            rest.len()
                        )));
                    }
                    world
                        .check_body_scales(&scales)
                        .map_err(|e| Error::Snapshot(format!("body scales: {e}")))?;
                    world.body_scales = scales;
                }
                offsets.retain(|id, &mut offset| {
                    if offset != [sims_core::F32::ZERO; 3]
                        && let Some(animator) = world.animators.get_mut(id)
                    {
                        animator.offset = offset;
                        true
                    } else {
                        false
                    }
                });
                (Some(queues), Some(offsets))
            }
        };
        world.mark_all_frame_storage_dirty();
        Ok((world, queues, animator_offsets))
    }

    /// Marks every existing [`Self::frame_storage`] entry dirty so each object
    /// performs one full `sync_frames` on its first frame push/pop after a
    /// save/restore (preserving bit-exact parity for lower frames edited before
    /// serialization).
    #[doc(hidden)]
    pub fn mark_all_frame_storage_dirty(&mut self) {
        if self.frame_storage.is_empty() {
            return;
        }
        let dirty = self.dirty_frames.as_mut();
        for &id in self.frame_storage.keys() {
            dirty.insert(id, u64::MAX);
        }
    }

    /// SHA-256 of the canonical encoding, computed via zero-allocation
    /// streaming serialization.
    pub fn hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        crate::hash_flavor::hash_postcard(self, &mut hasher);
        hasher.finalize().into()
    }

    /// [`World::hash`] as lowercase hex.
    pub fn hash_hex(&self) -> String {
        self.hash().iter().map(|b| format!("{b:02x}")).collect()
    }
}
