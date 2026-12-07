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
    /// reads the payload.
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

    /// Reads [`World::encode_snapshot`]'s payload: the world, with its pending
    /// indicator refreshes and star pools ([`World::indicator_queues`]), its
    /// stored animator placement offsets applied to matching animators, and
    /// any body scales ([`World::body_scales`]) of its people. A payload
    /// missing the refreshes or the offsets, and bytes after the last part,
    /// are refused.
    pub fn decode_snapshot(bytes: &[u8]) -> Result<Self> {
        let (mut world, rest): (Self, _) =
            postcard::take_from_bytes(bytes).map_err(|e| Error::Snapshot(e.to_string()))?;
        let (queues, rest) = postcard::take_from_bytes::<IndicatorQueues>(rest)
            .map_err(|e| Error::Snapshot(format!("indicator refreshes: {e}")))?;
        let (offsets, rest) = postcard::take_from_bytes::<BTreeMap<u16, [sims_core::F32; 3]>>(rest)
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
        for (id, offset) in offsets {
            if offset != [sims_core::F32::ZERO; 3]
                && let Some(animator) = world.animators.get_mut(&id)
            {
                animator.offset = offset;
            }
        }
        world.indicator_queues = queues;
        world.mark_all_frame_storage_dirty();
        Ok(world)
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
