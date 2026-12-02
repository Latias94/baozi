use std::mem;

use baozi_core::{
    Aabb, AttributeDomain, CancellationToken, ColorChannel, CustomAttribute, CustomAttributeData,
    LogicalMesh, Primitive, TangentAttribute, TexcoordChannel, TexcoordValues, TopologyKind,
    TypedAttribute, Vec3,
};

use super::BakeOptions;
use crate::deform::EvaluatedPrimitive;
use crate::error::EvalError;
use crate::{check_cancelled, checkpoint};

pub(super) fn mesh_shell(source: &LogicalMesh) -> LogicalMesh {
    let mut mesh = LogicalMesh::default();
    mesh.name.clone_from(&source.name);
    mesh.metadata.clone_from(&source.metadata);
    mesh
}

pub(super) fn needs_vertex_frames(primitive: &Primitive) -> bool {
    primitive
        .normals
        .as_ref()
        .is_some_and(|attr| attr.domain != AttributeDomain::Vertex)
        || primitive
            .tangents
            .as_ref()
            .is_some_and(|attr| attr.domain != AttributeDomain::Vertex)
}

pub(super) fn morph_channels(
    primitive: &Primitive,
    weights: &[f32],
    cancellation: Option<&CancellationToken>,
) -> Result<(bool, bool), EvalError> {
    let (mut positions, mut directions) = (false, false);
    for (index, (delta, &weight)) in primitive.morph_deltas.iter().zip(weights).enumerate() {
        checkpoint(cancellation, index)?;
        if weight != 0.0 {
            positions |= delta.positions.is_some();
            directions |= delta.normals.is_some() || delta.tangents.is_some();
        }
    }
    Ok((positions, directions))
}

pub(super) fn materialize(
    source: &Primitive,
    evaluated: &mut EvaluatedPrimitive,
    (positions, directions): (bool, bool),
    cancellation: Option<&CancellationToken>,
) -> Result<Primitive, EvalError> {
    check_cancelled(cancellation)?;
    let mut primitive = Primitive::new(source.topology, Default::default());
    if positions {
        let mut bounds = None;
        for chunk in evaluated.positions.chunks(4096) {
            check_cancelled(cancellation)?;
            let chunk = Aabb::from_points(chunk.iter().copied().map(Vec3::from))
                .ok_or(EvalError::NonFinite("bounds position"))?;
            bounds = Some(bounds.map_or(chunk, |bounds: Aabb| bounds.union(chunk)));
        }
        primitive.bounds = bounds;
        primitive.positions = mem::take(&mut evaluated.positions).into();
    } else {
        primitive.bounds = source.bounds;
        primitive.positions = source.positions.clone();
    }
    if directions {
        if source.bitangents.is_some() {
            return Err(EvalError::Unsupported(
                "cannot bake explicit bitangents; use a signed vertex tangent basis",
            ));
        }
        if let Some(values) = evaluated.take_normals() {
            check_frames(
                &values,
                cancellation,
                "the sampled pose collapses a normal; choose another frame",
            )?;
            primitive.normals = Some(TypedAttribute::new(AttributeDomain::Vertex, values));
        }
        if let Some(source) = &source.tangents {
            let values = evaluated.take_tangents().ok_or(EvalError::Unsupported(
                "cannot bake tangents without vertex normals and a signed vertex tangent basis",
            ))?;
            check_frames(
                &values,
                cancellation,
                "the sampled pose collapses a tangent; choose another frame",
            )?;
            primitive.tangents = Some(TangentAttribute::new(
                AttributeDomain::Vertex,
                values,
                source.basis,
            ));
        }
    } else {
        primitive.normals = source.normals.clone();
        primitive.tangents = source.tangents.clone();
        primitive.bitangents = source.bitangents.clone();
    }
    primitive.material = source.material;
    primitive.material_variants = source.material_variants.clone();
    primitive.polygon_face_sizes = source.polygon_face_sizes.clone();
    primitive.smoothing_groups = source.smoothing_groups.clone();
    primitive.metadata = source.metadata.clone();
    let reverse = if positions && evaluated.has_reflected_faces() {
        reflected_index_count(source)?
    } else {
        None
    };
    if let Some(count) = reverse {
        reverse_connectivity(source, &mut primitive, evaluated, count, cancellation)?;
    } else {
        primitive.indices.clone_from(&source.indices);
        primitive.texcoords.clone_from(&source.texcoords);
        primitive.colors.clone_from(&source.colors);
        primitive
            .custom_attributes
            .clone_from(&source.custom_attributes);
    }
    check_cancelled(cancellation)?;
    Ok(primitive)
}

fn reflected_index_count(source: &Primitive) -> Result<Option<usize>, EvalError> {
    match source.topology {
        TopologyKind::Triangles | TopologyKind::Polygons => Ok(Some(source.corner_count())),
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan => source
            .face_count()
            .checked_mul(3)
            .map(Some)
            .ok_or(EvalError::LimitExceeded("baked indices")),
        _ => Ok(None),
    }
}

fn reverse_connectivity(
    source: &Primitive,
    output: &mut Primitive,
    evaluated: &EvaluatedPrimitive,
    count: usize,
    cancellation: Option<&CancellationToken>,
) -> Result<(), EvalError> {
    let mut corners = Vec::new();
    corners.try_reserve_exact(count)?;
    if matches!(
        source.topology,
        TopologyKind::TriangleStrip | TopologyKind::TriangleFan
    ) {
        output.topology = TopologyKind::Triangles;
        for face in 0..source.face_count() {
            checkpoint(cancellation, face)?;
            let mut triangle = source
                .triangle_corners(face)
                .expect("triangle strip or fan face");
            if evaluated.is_face_reflected(face) {
                triangle.swap(1, 2);
            }
            corners.extend(triangle);
        }
    } else {
        corners.extend(0..count);
        crate::winding::reverse_faces(
            source,
            &mut corners,
            |face| evaluated.is_face_reflected(face),
            cancellation,
        )?;
    }
    let mut indices = Vec::new();
    indices.try_reserve_exact(count)?;
    for (row, &corner) in corners.iter().enumerate() {
        checkpoint(cancellation, row)?;
        let vertex = source
            .try_vertex_index(corner)
            .ok_or(EvalError::InvalidData("invalid corner index"))?;
        indices.push(u32::try_from(vertex).map_err(|_| EvalError::LimitExceeded("baked indices"))?);
    }
    output.indices = Some(indices);

    // Skinned normals and tangents have already been evaluated in the vertex domain.
    let order = CornerOrder {
        corners: &corners,
        cancellation,
    };
    output.texcoords.try_reserve_exact(source.texcoords.len())?;
    for channel in &source.texcoords {
        let values = if channel.domain == AttributeDomain::Corner {
            match &channel.values {
                TexcoordValues::Vec2(values) => TexcoordValues::Vec2(order.gather(values, 1)?),
                TexcoordValues::Vec3(values) => TexcoordValues::Vec3(order.gather(values, 1)?),
                _ => return Err(EvalError::Unsupported("UV encoding")),
            }
        } else {
            channel.values.clone()
        };
        output.texcoords.push(TexcoordChannel {
            name: channel.name.clone(),
            domain: channel.domain,
            values,
        });
    }
    output.colors.try_reserve_exact(source.colors.len())?;
    for channel in &source.colors {
        let values = if channel.domain == AttributeDomain::Corner {
            order.gather(&channel.values, 1)?
        } else {
            channel.values.clone()
        };
        output.colors.push(ColorChannel {
            name: channel.name.clone(),
            domain: channel.domain,
            color_space: channel.color_space,
            values,
        });
    }
    output
        .custom_attributes
        .try_reserve_exact(source.custom_attributes.len())?;
    for attribute in &source.custom_attributes {
        let data = if attribute.domain == AttributeDomain::Corner {
            let lanes = attribute.lanes;
            match &attribute.data {
                CustomAttributeData::F32(values) => {
                    CustomAttributeData::F32(order.gather(values, lanes)?)
                }
                CustomAttributeData::F64(values) => {
                    CustomAttributeData::F64(order.gather(values, lanes)?)
                }
                CustomAttributeData::I32(values) => {
                    CustomAttributeData::I32(order.gather(values, lanes)?)
                }
                CustomAttributeData::U32(values) => {
                    CustomAttributeData::U32(order.gather(values, lanes)?)
                }
                _ => return Err(EvalError::Unsupported("custom attribute encoding")),
            }
        } else {
            attribute.data.clone()
        };
        output.custom_attributes.push(CustomAttribute::new(
            &attribute.name,
            attribute.domain,
            attribute.lanes,
            data,
        ));
    }
    Ok(())
}

struct CornerOrder<'a> {
    corners: &'a [usize],
    cancellation: Option<&'a CancellationToken>,
}

impl CornerOrder<'_> {
    fn gather<T: Copy>(&self, values: &[T], lanes: usize) -> Result<Vec<T>, EvalError> {
        if lanes == 0 || !values.len().is_multiple_of(lanes) {
            return Err(EvalError::InvalidData("invalid corner attribute layout"));
        }
        let count = self
            .corners
            .len()
            .checked_mul(lanes)
            .ok_or(EvalError::LimitExceeded("baked corner attribute values"))?;
        let mut output = Vec::new();
        output.try_reserve_exact(count)?;
        for (row, &corner) in self.corners.iter().enumerate() {
            checkpoint(self.cancellation, row)?;
            if corner >= values.len() / lanes {
                return Err(EvalError::InvalidData("invalid corner attribute layout"));
            }
            let start = corner * lanes;
            output.extend_from_slice(&values[start..start + lanes]);
        }
        Ok(output)
    }
}

fn check_frames<const N: usize>(
    values: &[[f32; N]],
    cancellation: Option<&CancellationToken>,
    error: &'static str,
) -> Result<(), EvalError> {
    for chunk in values.chunks(4096) {
        check_cancelled(cancellation)?;
        if chunk.contains(&[0.0; N]) {
            return Err(EvalError::InvalidData(error));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub(super) struct MeshBudget {
    meshes: usize,
    vertices: usize,
    indices: usize,
}

impl MeshBudget {
    pub(super) fn charge_mesh(&mut self, options: &BakeOptions<'_>) -> Result<(), EvalError> {
        options.charge(&mut self.meshes, 1, options.max_meshes, "baked meshes")
    }

    pub(super) fn charge_primitive(
        &mut self,
        primitive: &Primitive,
        options: &BakeOptions<'_>,
    ) -> Result<(), EvalError> {
        options.charge(
            &mut self.vertices,
            primitive.positions.len(),
            options.max_vertices,
            "baked vertices",
        )?;
        options.charge(
            &mut self.indices,
            primitive.indices.as_ref().map_or(0, Vec::len),
            options.max_indices,
            "baked indices",
        )
    }

    pub(super) fn charge_reflected_indices(
        &mut self,
        primitive: &Primitive,
        options: &BakeOptions<'_>,
    ) -> Result<(), EvalError> {
        let authored = primitive.indices.as_ref().map_or(0, Vec::len);
        let added = reflected_index_count(primitive)?
            .unwrap_or(authored)
            .saturating_sub(authored);
        options.charge(
            &mut self.indices,
            added,
            options.max_indices,
            "baked indices",
        )
    }

    pub(super) fn unify(
        &mut self,
        source: &Primitive,
        options: &BakeOptions<'_>,
    ) -> Result<Primitive, EvalError> {
        const NON_VERTEX_FRAMES: EvalError = EvalError::Unsupported(
            "baking deformed normals and tangents requires vertex-domain attributes",
        );
        let unify = options.unify.ok_or(NON_VERTEX_FRAMES)?;
        let primitive = unify(
            source,
            options.max_vertices - self.vertices,
            options.max_indices - self.indices,
        );
        options.check()?;
        let primitive = primitive?;
        if needs_vertex_frames(&primitive) {
            return Err(NON_VERTEX_FRAMES);
        }
        self.charge_primitive(&primitive, options)?;
        Ok(primitive)
    }
}
