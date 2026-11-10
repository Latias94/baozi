//! Concrete rooted evidence for the closed set of Scene edits.

/// Root tag for an edit outcome; distinct from fresh-import Scene evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneEditEvidenceTag;

/// Flattened primitive-local source-corner triples, in output triangle order. Selected edits
/// prefix the sequence with the actual origin count, so an absent relation is represented by `[0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneGeometryCornerOriginsTag;

/// Source-face to contiguous output-triangle prefix offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneGeometryFaceOffsetsTag;

pub(super) const REVISION: u32 = 2;
pub(super) const OPERATION_SPACE_CONVERSION: u32 = 3;
pub(super) const OPERATION_SELECTION: u32 = 5;
pub(super) const SELECTION_CORNER_PREFIX_FIELDS: usize = 1;
pub(super) const OPERATION_SEMANTIC_VERSION: u32 = 1;
pub(super) const OUTCOME_CHANGED: u32 = 1;

// Values encode declared effects, not claims that a cached value exists.
pub(super) const PRESERVE_VERTEX_IDENTITY: u32 = 1;
pub(super) const PRESERVE_SOURCE_FIELDS_BY_ORIGIN: u32 = 2;
pub(super) const PRESERVE_SCALAR_BITS_AND_SPARSE_ENCODING: u32 = 4;
pub(super) const INVALIDATE_PRIMITIVE_MESH_SCENE_BOUNDS: u32 = 7;

pub(super) mod field {
    pub(crate) const OPERATION_KIND: usize = 3;
    pub(crate) const OPTIONS_ALGORITHM: usize = 15;
    pub(crate) const OPTIONS_DIGEST_FIRST: usize = 16;
    pub(crate) const SOURCE_UNIT_BITS: usize = 20;
    pub(crate) const TARGET_UNIT_BITS: usize = 21;
    pub(crate) const CORNER_ORIGINS: usize = 22;
    pub(crate) const FACE_OFFSETS: usize = 23;
}

/// Complete spatial facts; no primitive coordinates are implied by these cells.
pub(super) mod space_field {
    pub(crate) const SOURCE_HANDEDNESS: usize = 4;
    pub(crate) const SOURCE_UP: usize = 5;
    pub(crate) const SOURCE_FRONT: usize = 6;
    pub(crate) const SOURCE_WINDING: usize = 7;
    pub(crate) const TARGET_HANDEDNESS: usize = 8;
    pub(crate) const TARGET_UP: usize = 9;
    pub(crate) const TARGET_FRONT: usize = 10;
    pub(crate) const TARGET_WINDING: usize = 11;
    pub(crate) const ASSUMED_MASK: usize = 12;
    pub(crate) const REVERSE_WINDING: usize = 13;
    pub(crate) const CHANGES_COORDINATES: usize = 14;
}

pub(super) const fn tangent_domain_word(domain: crate::attribute::AttributeDomain) -> Option<u32> {
    match domain {
        crate::attribute::AttributeDomain::Vertex => Some(0),
        crate::attribute::AttributeDomain::Corner => Some(1),
        crate::attribute::AttributeDomain::Face => Some(2),
        crate::attribute::AttributeDomain::Instance => None,
    }
}

pub(super) const ROOT_FIELDS: usize = 24;
const _: [(); ROOT_FIELDS] = [(); field::FACE_OFFSETS + 1];
