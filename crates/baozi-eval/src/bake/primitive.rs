use std::mem;

use baozi_core::{
    Aabb, AttributeDomain, CancellationToken, LogicalMesh, Primitive, TangentAttribute,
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
    primitive.indices = source.indices.clone();
    primitive.polygon_face_sizes = source.polygon_face_sizes.clone();
    primitive.texcoords = source.texcoords.clone();
    primitive.colors = source.colors.clone();
    primitive.smoothing_groups = source.smoothing_groups.clone();
    primitive.custom_attributes = source.custom_attributes.clone();
    primitive.metadata = source.metadata.clone();
    check_cancelled(cancellation)?;
    Ok(primitive)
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
        let vertices = primitive.positions.len();
        let indices = primitive.indices.as_ref().map_or(0, Vec::len);
        options.charge(
            &mut self.vertices,
            vertices,
            options.max_vertices,
            "baked vertices",
        )?;
        options.charge(
            &mut self.indices,
            indices,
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
