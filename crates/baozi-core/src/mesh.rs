use crate::{
    Aabb, AttributeDomain, AuthoredTransform, ColorChannel, CustomAttribute, GeometryRoleFlags,
    InfluenceRows, MaterialId, MaterialVariantId, MeshId, MetadataMap, MorphTargetDeltas,
    MorphTargetInfo, NodeId, SkinId, TangentAttribute, TexcoordChannel, TypedAttribute,
};

/// How a primitive's ordered corner stream is assembled into faces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TopologyKind {
    /// One point per corner.
    Points,
    /// Independent line segments, one per pair of corners.
    Lines,
    /// Segments between consecutive corners, with a closing segment back to the first.
    LineLoop,
    /// Segments between consecutive corners, forming an open path.
    LineStrip,
    /// Independent triangles, one per group of three corners.
    #[default]
    Triangles,
    /// Connected triangles, one per consecutive triple with alternating corner order.
    TriangleStrip,
    /// Triangles sharing the first corner as an anchor.
    TriangleFan,
    /// Polygon faces defined by [`Primitive::polygon_face_sizes`].
    Polygons,
}

/// Mesh-local `[x, y, z]` vertex positions in the scene's length units.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum Positions {
    /// Single-precision coordinates.
    F32(Vec<[f32; 3]>),
    /// Double-precision coordinates.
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
    /// Returns the number of vertices.
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
        }
    }

    /// Returns whether the stream contains zero vertices.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Borrows the positions if stored as `f32`.
    pub fn as_f32(&self) -> Option<&[[f32; 3]]> {
        match self {
            Self::F32(values) => Some(values),
            Self::F64(_) => None,
        }
    }

    /// Borrows the positions if stored as `f64`.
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

    /// Copies positions into an owned vector using unchecked `as f32` casts when needed.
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

    /// Moves the `f32` vector without copying, or narrows `f64` positions with `as f32`.
    ///
    /// Narrowing does not validate the result. It can round, underflow, or overflow to infinity.
    pub fn into_f32_vec(self) -> Vec<[f32; 3]> {
        match self {
            Self::F32(values) => values,
            Self::F64(values) => values
                .into_iter()
                .map(|value| value.map(|component| component as f32))
                .collect(),
        }
    }

    /// Moves the `f64` vector without copying, or widens `f32` positions to `f64`.
    pub fn into_f64_vec(self) -> Vec<[f64; 3]> {
        match self {
            Self::F32(values) => values
                .into_iter()
                .map(|value| value.map(f64::from))
                .collect(),
            Self::F64(values) => values,
        }
    }
}

/// A drawable part of a [`LogicalMesh`] with one topology and base material assignment.
///
/// Positions define the vertex domain. Explicit indices can reuse vertices across corners.
/// A corner-domain attribute can give those corners distinct values, for example at a UV seam.
///
/// # Examples
///
/// Two indexed triangles share positions while storing UVs per corner.
///
/// ```
/// use baozi_core::{AttributeDomain, Primitive, TexcoordChannel, TexcoordValues, TopologyKind};
///
/// let mut quad = Primitive::new(
///     TopologyKind::Triangles,
///     vec![
///         [0.0_f32, 0.0, 0.0],
///         [1.0, 0.0, 0.0],
///         [1.0, 1.0, 0.0],
///         [0.0, 1.0, 0.0],
///     ]
///     .into(),
/// );
/// quad.indices = Some(vec![0, 1, 2, 0, 2, 3]);
/// quad.texcoords.push(TexcoordChannel::new(
///     AttributeDomain::Corner,
///     TexcoordValues::Vec2(vec![
///         [0.0, 0.0], [0.5, 0.0], [0.5, 1.0],
///         [0.5, 0.0], [1.0, 1.0], [0.5, 1.0],
///     ]),
/// ));
/// assert_eq!(quad.corner_count(), 6);
/// assert_eq!(quad.try_vertex_index(3), Some(0));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct Primitive {
    /// Face assembly rule for the corner stream.
    pub topology: TopologyKind,
    /// Optional base material ID used when a material variant supplies no override.
    pub material: Option<MaterialId>,
    /// Overrides of `material` keyed by scene variant ID, with at most one per variant.
    pub material_variants: Vec<(MaterialVariantId, MaterialId)>,
    /// Zero-based vertex index for each corner. `None` uses positions in order.
    /// An explicit empty list defines zero corners.
    pub indices: Option<Vec<u32>>,
    /// For [`TopologyKind::Polygons`], the number of consecutive corners per face.
    /// Each face needs at least three corners and the sizes must cover the corner stream.
    /// Use `None` for all other topologies.
    pub polygon_face_sizes: Option<Vec<u32>>,
    /// Authored vertex positions in mesh-local coordinates.
    pub positions: Positions,
    /// Mesh-local normal directions in the selected attribute domain.
    pub normals: Option<TypedAttribute<[f32; 3]>>,
    /// Mesh-local tangent directions with an authored basis.
    pub tangents: Option<TangentAttribute>,
    /// Explicit mesh-local bitangent directions in the selected attribute domain.
    pub bitangents: Option<TypedAttribute<[f32; 3]>>,
    /// Texture coordinate channels in zero-based UV set order.
    pub texcoords: Vec<TexcoordChannel>,
    /// Vertex, corner, or face color channels in authored order.
    pub colors: Vec<ColorChannel>,
    /// One group per face. Zero denotes a hard face with no smoothing group.
    pub smoothing_groups: Option<Vec<u32>>,
    /// Additional named attributes with explicit domains and scalar layouts.
    pub custom_attributes: Vec<CustomAttribute>,
    /// One skin influence row per vertex, using the placing instance's joint palette.
    pub influences: Option<InfluenceRows>,
    /// Payloads in the order of the owning mesh's morph targets.
    pub morph_deltas: Vec<MorphTargetDeltas>,
    /// Optional axis-aligned bounds in mesh-local coordinates.
    pub bounds: Option<Aabb>,
    /// Application or source metadata attached to the primitive.
    pub metadata: MetadataMap,
}

impl Primitive {
    /// Creates an unindexed primitive with authored positions and the given topology.
    /// Use [`Scene::validate`](crate::Scene::validate) to check topology and attribute counts.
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

    /// Returns the expected number of elements for an attribute in the given domain.
    pub fn domain_len(&self, domain: AttributeDomain) -> usize {
        match domain {
            AttributeDomain::Vertex => self.positions.len(),
            AttributeDomain::Corner => self.corner_count(),
            AttributeDomain::Face => self.face_count(),
        }
    }

    /// Copies explicit indices to `u16` without truncating them.
    /// Returns `None` for unindexed primitives or any value outside the `u16` range.
    /// For GPU strip draws, the caller must separately guard the restart index `u16::MAX`.
    pub fn indices_u16(&self) -> Option<Vec<u16>> {
        self.indices
            .as_ref()?
            .iter()
            .map(|&index| u16::try_from(index).ok())
            .collect()
    }

    /// Returns an override for the variant, or the primitive's base material.
    pub fn material_for_variant(&self, variant: Option<MaterialVariantId>) -> Option<MaterialId> {
        variant
            .and_then(|variant| {
                self.material_variants
                    .iter()
                    .find(|&&(id, _)| id == variant)
                    .map(|&(_, material)| material)
            })
            .or(self.material)
    }

    /// Returns the UV channel at the given zero-based set index.
    pub fn texcoord(&self, set: u32) -> Option<&TexcoordChannel> {
        self.texcoords.get(set as usize)
    }

    /// Returns the first authored color channel, when present.
    pub fn primary_color(&self) -> Option<&ColorChannel> {
        self.colors.first()
    }

    /// Returns the three corner indices of a triangle, before resolving vertex indices.
    /// Supports triangle lists, strips, and fans, correcting for strip parity.
    pub fn triangle_corners(&self, face: usize) -> Option<[usize; 3]> {
        if face >= self.face_count() {
            return None;
        }
        Some(match self.topology {
            TopologyKind::Triangles => [3 * face, 3 * face + 1, 3 * face + 2],
            TopologyKind::TriangleStrip if face.is_multiple_of(2) => [face, face + 1, face + 2],
            TopologyKind::TriangleStrip => [face + 1, face, face + 2],
            TopologyKind::TriangleFan => [0, face + 1, face + 2],
            _ => return None,
        })
    }

    /// Returns whether every domain-tagged attribute is stored per vertex.
    pub fn is_vertex_domain(&self) -> bool {
        self.normals
            .iter()
            .map(|attribute| attribute.domain)
            .chain(self.tangents.iter().map(|attribute| attribute.domain))
            .chain(self.bitangents.iter().map(|attribute| attribute.domain))
            .chain(self.texcoords.iter().map(|attribute| attribute.domain))
            .chain(self.colors.iter().map(|attribute| attribute.domain))
            .chain(
                self.custom_attributes
                    .iter()
                    .map(|attribute| attribute.domain),
            )
            .all(|domain| domain == AttributeDomain::Vertex)
    }
}

/// Shareable mesh geometry and morph target definitions. A [`MeshInstance`] supplies placement.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct LogicalMesh {
    /// Optional display name of the mesh.
    pub name: Option<String>,
    /// Ordered drawable parts, each with its own positions, topology, and attributes.
    pub primitives: Vec<Primitive>,
    /// Definitions shared by every primitive. Each primitive supplies one payload per target.
    pub morph_targets: Vec<MorphTargetInfo>,
    /// One finite default weight per morph target, in target order.
    pub default_morph_weights: Vec<f32>,
    /// Application or source metadata attached to the mesh.
    pub metadata: MetadataMap,
    /// Zero-based object index in the source glTF document, when retained.
    pub source_index: Option<u32>,
}

impl LogicalMesh {
    /// Creates a logical mesh containing the given primitives.
    pub fn new(primitives: Vec<Primitive>) -> Self {
        Self {
            primitives,
            ..Self::default()
        }
    }
}

/// A mesh attached to a node with shared deformation and optional repeated placements.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct MeshInstance {
    /// Placing node, which lists this instance among its mesh attachments.
    pub node: NodeId,
    /// Mesh geometry used by every placement of this instance.
    pub mesh: MeshId,
    /// `None` places the mesh once at the node. `Some` places it only at the listed transforms,
    /// each local to the node, so an empty list places it zero times.
    pub instance_transforms: Option<Vec<AuthoredTransform>>,
    /// Joint palette used to interpret the mesh's skin influence rows, when selected.
    pub skin: Option<SkinId>,
    /// Overrides the mesh's default morph weights with one finite value per target.
    /// `None` uses the mesh defaults.
    pub morph_weights: Option<Vec<f32>>,
    /// Application or source metadata attached to the instance.
    pub metadata: MetadataMap,
    /// Roles for rendering, collisions, structural mass, and manufacturing.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "GeometryRoleFlags::is_default")
    )]
    pub collision_role: GeometryRoleFlags,
}

impl MeshInstance {
    /// Places a mesh once at a node, without skin or morph overrides.
    pub fn new(mesh: MeshId, node: NodeId) -> Self {
        Self {
            node,
            mesh,
            instance_transforms: None,
            skin: None,
            morph_weights: None,
            metadata: MetadataMap::new(),
            collision_role: GeometryRoleFlags::default(),
        }
    }
}
