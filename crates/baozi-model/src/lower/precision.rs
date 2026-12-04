use std::collections::BTreeMap;

use baozi_core::{LogicalMesh, Scene, TopologyKind};

use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, cross, dot, is_finite, position_key, sub, transform_point,
};

/// Checks `f32` position quantization in mesh-local and placed coordinates.
///
/// Triangle area and winding must survive casting. The geometric vertex mapping must
/// remain injective across all triangle primitives of a logical mesh, preserving welded
/// edge incidences even when a material boundary duplicates the vertex indices.
pub fn validate_f32_quantization_safety(scene: &Scene) -> Result<(), ModelError> {
    validate_quantization(scene, CsgControl::default())
}

pub(crate) fn validate_quantization(
    scene: &Scene,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    for (mesh, logical) in scene.meshes.iter().enumerate() {
        check_mesh(logical, &IDENTITY, control)
            .map_err(|err| err.at_node(format!("mesh {mesh}")))?;
    }
    let worlds = scene.compute_world_transforms();
    for placement in scene.placements(&worlds) {
        let mat = std::array::from_fn(|i| {
            std::array::from_fn(|j| f64::from(placement.transform.columns[j][i]))
        });
        if mat != IDENTITY {
            let name = placement
                .node
                .and_then(|id| scene.node(id))
                .and_then(|node| node.name.as_deref());
            let result = check_mesh(&scene[placement.mesh], &mat, control);
            result.map_err(|err| {
                err.at_node(
                    name.map_or_else(|| format!("mesh {}", placement.mesh.0), str::to_owned),
                )
            })?;
        }
    }
    Ok(())
}

fn check_mesh(mesh: &LogicalMesh, mat: &Mat4D, control: CsgControl<'_>) -> Result<(), ModelError> {
    let mut quantized_to_original = BTreeMap::new();
    for (primitive_id, primitive) in mesh.primitives.iter().enumerate() {
        if !matches!(
            primitive.topology,
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan
        ) {
            continue;
        }
        for index in 0..primitive.face_count() {
            if index.is_multiple_of(1024) {
                control.check()?;
            }
            let corners = primitive
                .triangle_corners(index)
                .expect("triangle topology");
            let fail = |reason: &str| {
                collapse(format!(
                    "primitive {primitive_id}, triangle {index}: {reason}"
                ))
            };
            let mut positions = [[0.0; 3]; 3];
            for (p, corner) in positions.iter_mut().zip(corners) {
                let vertex = primitive
                    .try_vertex_index(corner)
                    .ok_or_else(|| fail("invalid triangle corner"))?;
                if vertex >= primitive.positions.len() {
                    return Err(fail("triangle index out of bounds"));
                }
                *p = transform_point(mat, primitive.positions.get_f64(vertex));
            }
            let quantized = positions.map(|p| p.map(|v| f64::from(v as f32)));
            if !quantized.into_iter().all(is_finite) {
                return Err(fail("position exceeds f32 range"));
            }
            let oriented = triangle_area(positions);
            let narrowed = triangle_area(quantized);
            if narrowed == [0.0; 3] || !is_finite(narrowed) || dot(oriented, narrowed) <= 0.0 {
                return Err(fail(
                    "triangle area or winding would change under f32 quantization",
                ));
            }
            for (old, new) in positions.into_iter().zip(quantized) {
                let old = position_key(old);
                let previous = quantized_to_original
                    .entry(position_key(new))
                    .or_insert(old);
                if *previous != old {
                    return Err(fail("distinct vertices weld under f32 quantization"));
                }
            }
        }
    }
    Ok(())
}

fn triangle_area([a, b, c]: [Vec3D; 3]) -> Vec3D {
    cross(sub(b, a), sub(c, a))
}

fn collapse(message: String) -> ModelError {
    ModelError::new(ModelErrorKind::PrecisionCollapse, message)
}
