use super::float_scale::{canonical_f32_bits as f32_bits, canonical_f64_bits as f64_bits};
use baozi_core::{MetadataMap, MetadataValue};
use std::{
    hash::{Hash, Hasher},
    mem::discriminant,
};

pub(super) fn hash_metadata_map(metadata: &MetadataMap, state: &mut impl Hasher) {
    metadata.len().hash(state);
    for (name, value) in metadata {
        name.hash(state);
        hash_metadata(value, state);
    }
}

pub(super) fn hash_metadata(value: &MetadataValue, state: &mut impl Hasher) {
    use MetadataValue::*;
    discriminant(value).hash(state);
    match value {
        Bool(v) => v.hash(state),
        Int(v) => v.hash(state),
        Uint(v) => v.hash(state),
        Float(v) => f64_bits(*v).hash(state),
        String(v) => v.hash(state),
        Bytes(v) => v.hash(state),
        Vec2(v) => v.map(f32_bits).hash(state),
        Vec3(v) => v.map(f32_bits).hash(state),
        Vec4(v) => v.map(f32_bits).hash(state),
        Mat4(v) => v.map(|row| row.map(f32_bits)).hash(state),
        Array(v) => {
            v.len().hash(state);
            for value in v {
                hash_metadata(value, state);
            }
        }
        Map(v) => hash_metadata_map(v, state),
        _ => (),
    }
}
