use crate::{
    Aabb, AttributeDomain, AuthoredTransform, ColorChannel, CustomAttribute, InfluenceRows,
    MaterialId, MaterialVariantId, MeshId, MetadataMap, MorphTargetDeltas, MorphTargetInfo, NodeId,
    SkinId, TangentAttribute, TexcoordChannel, TypedAttribute,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TopologyKind {
    Points,
    Lines,
    LineLoop,
    LineStrip,
    #[default]
    Triangles,
    TriangleStrip,
    TriangleFan,
    Polygons,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Positions {
    F32(Vec<[f32; 3]>),
    F64(Vec<[f64; 3]>),
}

impl Default for Positions {
    fn default() -> Self {
        Self::F32(Vec::new())
    }
}

impl From<Vec<[f32; 3]>> for Positions {
    fn from(values: Vec<[f32; 3]>) -> Self {
        Self::F32(values)
    }
}

impl From<Vec<[f64; 3]>> for Positions {
    fn from(values: Vec<[f64; 3]>) -> Self {
        Self::F64(values)
    }
}

impl Positions {
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn as_f32(&self) -> Option<&[[f32; 3]]> {
        match self {
            Self::F32(values) => Some(values),
            Self::F64(_) => None,
        }
    }

    pub fn as_f64(&self) -> Option<&[[f64; 3]]> {
        match self {
            Self::F32(_) => None,
            Self::F64(values) => Some(values),
        }
    }

    /// Returns the position at `i`, casting each component to `f32` when needed.
    /// Panics if `i` is out of bounds.
    pub fn get_f32(&self, i: usize) -> [f32; 3] {
        match self {
            Self::F32(values) => values[i],
            Self::F64(values) => values[i].map(|component| component as f32),
        }
    }

    /// Returns the position at `i`, widening `f32` components when needed.
    /// Panics if `i` is out of bounds.
    pub fn get_f64(&self, i: usize) -> [f64; 3] {
        match self {
            Self::F32(values) => values[i].map(f64::from),
            Self::F64(values) => values[i],
        }
    }

    pub fn to_f32_vec(&self) -> Vec<[f32; 3]> {
        match self {
            Self::F32(values) => values.clone(),
            Self::F64(values) => values
                .iter()
                .map(|value| value.map(|component| component as f32))
                .collect(),
        }
    }

    /// Copies positions into an owned vector, widening `f32` components when needed.
    pub fn to_f64_vec(&self) -> Vec<[f64; 3]> {
        match self {
            Self::F32(values) => values.iter().map(|value| value.map(f64::from)).collect(),
            Self::F64(values) => values.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Primitive {
    pub topology: TopologyKind,
    pub material: Option<MaterialId>,
    /// Overrides of `material` keyed by scene variant ID, with at most one per variant.
    #[cfg_attr(feature = "serde", serde(default))]
    pub material_variants: Vec<(MaterialVariantId, MaterialId)>,
    pub indices: Option<Vec<u32>>,
    /// Number of consecutive corners in each polygon face.
    pub polygon_face_sizes: Option<Vec<u32>>,
    pub positions: Positions,
    pub normals: Option<TypedAttribute<[f32; 3]>>,
    pub tangents: Option<TangentAttribute>,
    pub bitangents: Option<TypedAttribute<[f32; 3]>>,
    pub texcoords: Vec<TexcoordChannel>,
    pub colors: Vec<ColorChannel>,
    /// One group per face. Zero denotes a hard face with no smoothing group.
    pub smoothing_groups: Option<Vec<u32>>,
    pub custom_attributes: Vec<CustomAttribute>,
    pub influences: Option<InfluenceRows>,
    /// Payloads in the order of the owning mesh's morph targets.
    pub morph_deltas: Vec<MorphTargetDeltas>,
    pub bounds: Option<Aabb>,
    pub metadata: MetadataMap,
}

impl Primitive {
    pub fn new(topology: TopologyKind, positions: Positions) -> Self {
        Self {
            topology,
            positions,
            ..Self::default()
        }
    }

    /// Counts elements in the index stream, or positions for an unindexed primitive.
    pub fn corner_count(&self) -> usize {
        self.indices
            .as_ref()
            .map_or_else(|| self.positions.len(), Vec::len)
    }

    /// Counts faces implied by the topology, including point and segment faces.
    pub fn face_count(&self) -> usize {
        let corners = self.corner_count();
        match self.topology {
            TopologyKind::Points => corners,
            TopologyKind::Lines => corners / 2,
            TopologyKind::LineLoop if corners >= 2 => corners,
            TopologyKind::LineLoop => 0,
            TopologyKind::LineStrip => corners.saturating_sub(1),
            TopologyKind::Triangles => corners / 3,
            TopologyKind::TriangleStrip | TopologyKind::TriangleFan => corners.saturating_sub(2),
            TopologyKind::Polygons => self.polygon_face_sizes.as_ref().map_or(0, Vec::len),
        }
    }

    /// Resolves a corner in `0..self.corner_count()` to its vertex index.
    pub fn vertex_index(&self, corner: usize) -> usize {
        self.indices
            .as_ref()
            .map_or(corner, |indices| indices[corner] as usize)
    }

    /// Returns `None` if the corner or its referenced vertex is out of bounds.
    pub fn try_vertex_index(&self, corner: usize) -> Option<usize> {
        let vertex = match &self.indices {
            Some(indices) => usize::try_from(*indices.get(corner)?).ok()?,
            None => corner,
        };
        (vertex < self.positions.len()).then_some(vertex)
    }

    pub fn domain_len(&self, domain: AttributeDomain) -> usize {
        match domain {
            AttributeDomain::Vertex => self.positions.len(),
            AttributeDomain::Corner => self.corner_count(),
            AttributeDomain::Face => self.face_count(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LogicalMesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
    pub morph_targets: Vec<MorphTargetInfo>,
    pub default_morph_weights: Vec<f32>,
    pub metadata: MetadataMap,
}

/// A mesh attached to a node with shared deformation and optional repeated placements.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MeshInstance {
    pub node: NodeId,
    pub mesh: MeshId,
    /// `None` places the mesh once at the node. `Some` places it only at the listed transforms,
    /// each local to the node, so an empty list places it zero times.
    #[cfg_attr(feature = "serde", serde(default))]
    pub instance_transforms: Option<Vec<AuthoredTransform>>,
    pub skin: Option<SkinId>,
    pub morph_weights: Option<Vec<f32>>,
    pub metadata: MetadataMap,
}
