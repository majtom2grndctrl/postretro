// Reflection-probe cache key folding: labelled, fixed-width writes into one digest, and faces by stable identity.
// See: context/lib/build_pipeline.md §Build Cache (Key composition)

use crate::geometry::{GeometryResult, StableFaceId};

/// A digest under construction. Every write is fixed-width or
/// length-prefixed, so no two sequences of writes fold alike.
pub(in crate::reflection_probes) struct Fold(blake3::Hasher);

impl Fold {
    /// A digest in its own `domain`, so keys of different kinds never meet.
    pub(in crate::reflection_probes) fn new(domain: &str) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro reflection probe cache: ");
        hasher.update(domain.as_bytes());
        hasher.update(&[0]);
        Self(hasher)
    }

    pub(in crate::reflection_probes) fn u8(&mut self, value: u8) {
        self.0.update(&[value]);
    }

    pub(in crate::reflection_probes) fn u16(&mut self, value: u16) {
        self.0.update(&value.to_le_bytes());
    }

    pub(in crate::reflection_probes) fn u32(&mut self, value: u32) {
        self.0.update(&value.to_le_bytes());
    }

    pub(in crate::reflection_probes) fn u64(&mut self, value: u64) {
        self.0.update(&value.to_le_bytes());
    }

    pub(in crate::reflection_probes) fn u128(&mut self, value: u128) {
        self.0.update(&value.to_le_bytes());
    }

    pub(in crate::reflection_probes) fn f32(&mut self, value: f32) {
        self.0.update(&value.to_le_bytes());
    }

    pub(in crate::reflection_probes) fn f64(&mut self, value: f64) {
        self.0.update(&value.to_le_bytes());
    }

    /// Length-prefixed bytes.
    pub(in crate::reflection_probes) fn bytes(&mut self, bytes: &[u8]) {
        self.u64(bytes.len() as u64);
        self.0.update(bytes);
    }

    pub(in crate::reflection_probes) fn str(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    pub(in crate::reflection_probes) fn digest(&mut self, digest: &[u8; 32]) {
        self.0.update(digest);
    }

    /// Length-prefixed faces, in the order given.
    pub(in crate::reflection_probes) fn faces(&mut self, faces: &[StableFaceId]) {
        self.u64(faces.len() as u64);
        for face in faces {
            self.u128(face.geometry);
            self.u64(face.variant);
        }
    }

    pub(in crate::reflection_probes) fn finish(&self) -> [u8; 32] {
        *self.0.finalize().as_bytes()
    }
}

/// `faces` (Geometry face indices) by stable identity, sorted: a set that
/// survives a re-save renumbering them.
pub(in crate::reflection_probes) fn stable_faces(
    geometry: &GeometryResult,
    faces: &[u32],
) -> Vec<StableFaceId> {
    let mut ids: Vec<StableFaceId> = faces
        .iter()
        .map(|&face| geometry.face_id(face as usize))
        .collect();
    ids.sort_unstable();
    ids
}
