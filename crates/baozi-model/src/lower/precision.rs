use std::collections::{HashMap, TryReserveError, hash_map::Entry};

use baozi_core::{AuthoredTransform, LogicalMesh, Mat4, NodeId, Primitive, Scene, TopologyKind};
use earcut::Earcut;

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::external::core_affine_to_row_major;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, cross, dot, is_finite, mul, normalize, position_key, sub,
    transform_point,
};
use crate::mesh::PolyMesh;

pub(crate) mod polygon;
mod repair;
mod volume;

pub(crate) fn quantize_and_heal_f32_if_needed(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    repair::heal_if_needed(mesh, ledger, control)
}

/// Checks that `f32` delivery preserves welding, triangle area and winding, and the
/// sign of each closed shell's volume in mesh-local and placed coordinates.
/// Positions round in mesh-local coordinates before the placed `f32` transform is applied.
pub fn validate_f32_quantization_safety(scene: &Scene) -> Result<(), ModelError> {
    validate_quantization(scene, CsgControl::default())
}

pub(crate) fn validate_quantization(
    scene: &Scene,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let worlds = scene.compute_world_transforms();
    let reference_worlds = reference_world_transforms(scene, control)?;
    let mut instances_by_mesh = Vec::new();
    reserve(&mut instances_by_mesh, scene.meshes.len())?;
    instances_by_mesh.resize_with(scene.meshes.len(), Vec::new);
    for (index, (id, instance)) in scene.mesh_instances_iter().enumerate() {
        checkpoint(control, index)?;
        if let Some(instances) = instances_by_mesh.get_mut(instance.mesh.index()) {
            reserve(instances, 1)?;
            instances.push(id);
        }
    }
    for ((mesh, logical), instances) in scene.meshes_iter().zip(instances_by_mesh) {
        control.check()?;
        let name = |node| scene.node(node).and_then(|node| node.name.as_deref());
        let mesh_name = instances
            .iter()
            .find_map(|&id| name(scene[id].node))
            .or(logical.name.as_deref());
        let local_context = |error: ModelError| {
            error.at_node(mesh_name.map_or_else(|| format!("mesh {}", mesh.0), str::to_owned))
        };
        let surface = MeshSurface::new(logical, control).map_err(local_context)?;
        surface
            .check(&IDENTITY, Mat4::IDENTITY, control)
            .map_err(local_context)?;
        for id in instances {
            let instance = &scene[id];
            let Some(reference_world) = reference_worlds.get(instance.node.index()) else {
                continue;
            };
            let locals = instance.instance_transforms.as_deref();
            let reference_placements = locals
                .into_iter()
                .flatten()
                .map(|local| mul(reference_world, &reference_local_transform(*local)))
                .chain(locals.is_none().then_some(*reference_world));
            for (placement, reference) in scene
                .instance_placements(id, &worlds)
                .zip(reference_placements)
            {
                control.check()?;
                if reference == IDENTITY && placement.transform == Mat4::IDENTITY {
                    continue;
                }
                surface
                    .check(&reference, placement.transform, control)
                    .map_err(|err| match name(instance.node) {
                        Some(name) => err.at_node(name),
                        None => local_context(err),
                    })?;
            }
        }
    }
    Ok(())
}

// Mirror the native traversal while composing the scene's local matrices in f64.
// The delivered path uses the native f32 world and instance matrices.
fn reference_world_transforms(
    scene: &Scene,
    control: CsgControl<'_>,
) -> Result<Vec<Mat4D>, ModelError> {
    let mut worlds = Vec::new();
    reserve(&mut worlds, scene.nodes.len())?;
    worlds.resize(scene.nodes.len(), IDENTITY);
    let mut visited = Vec::new();
    reserve(&mut visited, scene.nodes.len())?;
    visited.resize(scene.nodes.len(), false);
    let mut pending = Vec::<(NodeId, Option<NodeId>)>::new();
    reserve(&mut pending, scene.roots.len())?;
    pending.extend(scene.roots.iter().rev().map(|&id| (id, None)));
    while let Some((id, parent)) = pending.pop() {
        control.check()?;
        let Some(node) = scene.node(id) else {
            continue;
        };
        if std::mem::replace(&mut visited[id.index()], true) {
            continue;
        }
        let local = reference_local_transform(node.transform);
        worlds[id.index()] = parent.map_or(local, |parent| mul(&worlds[parent.index()], &local));
        reserve(&mut pending, node.children.len())?;
        pending.extend(node.children.iter().rev().map(|&child| (child, Some(id))));
    }
    Ok(worlds)
}

// Evaluate the authored TRS with the same normalized rotation algebra as Mat4::from_trs,
// retaining the entries in f64 through composition and application.
fn reference_local_transform(local: AuthoredTransform) -> Mat4D {
    let AuthoredTransform::Trs {
        translation,
        rotation,
        scale,
    } = local
    else {
        return core_affine_to_row_major(local.to_matrix());
    };
    let [x, y, z, w] = rotation.to_array().map(f64::from);
    let [sx, sy, sz] = scale.to_array().map(f64::from);
    let [tx, ty, tz] = translation.to_array().map(f64::from);
    let [xx, yy, zz, ww] = [x * x, y * y, z * z, w * w];
    let [xy, xz, yz, wx, wy, wz] = [x * y, x * z, y * z, w * x, w * y, w * z];
    let norm_squared = xx + yy + zz + ww;
    let twice_inv_norm = 2.0 / norm_squared;
    let diagonal = |axis_squared, other_a, other_b| {
        let (positive, positive_low) = two_sum(axis_squared, ww);
        let (negative, negative_low) = two_sum(other_a, other_b);
        ((positive - negative) + (positive_low - negative_low)) / norm_squared
    };
    [
        [
            diagonal(xx, yy, zz) * sx,
            (xy - wz) * twice_inv_norm * sy,
            (xz + wy) * twice_inv_norm * sz,
            tx,
        ],
        [
            (xy + wz) * twice_inv_norm * sx,
            diagonal(yy, xx, zz) * sy,
            (yz - wx) * twice_inv_norm * sz,
            ty,
        ],
        [
            (xz - wy) * twice_inv_norm * sx,
            (yz + wx) * twice_inv_norm * sy,
            diagonal(zz, xx, yy) * sz,
            tz,
        ],
        IDENTITY[3],
    ]
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let b_high = sum - a;
    (sum, (a - (sum - b_high)) + (b - b_high))
}

#[derive(Clone, Copy)]
struct Face {
    primitive: usize,
    index: usize,
}

impl Face {
    fn collapse(self, reason: &str) -> ModelError {
        collapse(format!(
            "primitive {}, face {}: {reason}",
            self.primitive, self.index
        ))
    }
}

struct Vertex {
    local: Vec3D,
    primitive: usize,
    index: usize,
}

impl Vertex {
    fn collapse(&self, reason: &str) -> ModelError {
        collapse(format!(
            "primitive {}, vertex {}: {reason}",
            self.primitive, self.index
        ))
    }
}

struct Triangle {
    vertices: [usize; 3],
    face: Face,
}

struct MeshSurface {
    vertices: Vec<Vertex>,
    triangles: Vec<Triangle>,
    shells: volume::ClosedShells,
}

impl MeshSurface {
    fn new(mesh: &LogicalMesh, control: CsgControl<'_>) -> Result<Self, ModelError> {
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        let mut geometric_vertices = HashMap::new();
        for (primitive_id, primitive) in mesh.primitives.iter().enumerate() {
            if !matches!(
                primitive.topology,
                TopologyKind::Triangles
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan
                    | TopologyKind::Polygons
            ) {
                continue;
            }
            let corners = collect_corners(
                primitive,
                primitive_id,
                &mut vertices,
                &mut geometric_vertices,
                control,
            )?;
            if primitive.topology == TopologyKind::Polygons {
                collect_polygon_triangles(
                    primitive,
                    primitive_id,
                    &corners,
                    &vertices,
                    &mut triangles,
                    control,
                )?;
            } else {
                reserve(&mut triangles, primitive.face_count())?;
                for index in 0..primitive.face_count() {
                    checkpoint(control, index)?;
                    let face = Face {
                        primitive: primitive_id,
                        index,
                    };
                    let corners_of_face = primitive
                        .triangle_corners(index)
                        .expect("triangle topology");
                    triangles.push(Triangle {
                        vertices: corners_of_face.map(|corner| corners[corner]),
                        face,
                    });
                }
            }
        }
        drop(geometric_vertices);
        let shells = volume::ClosedShells::new(&triangles, control)?;
        Ok(Self {
            vertices,
            triangles,
            shells,
        })
    }

    fn check(
        &self,
        reference: &Mat4D,
        delivered: Mat4,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let mut quantized_to_original = HashMap::new();
        quantized_to_original
            .try_reserve(self.vertices.len())
            .map_err(allocation_error)?;
        let mut positions = Vec::new();
        reserve(&mut positions, self.vertices.len())?;
        for (index, vertex) in self.vertices.iter().enumerate() {
            checkpoint(control, index)?;
            let before = transform_point(reference, vertex.local);
            let [x, y, z] = vertex.local.map(|value| value as f32);
            let [cx, cy, cz, translation] = delivered.columns;
            let after = std::array::from_fn(|axis| {
                f64::from(cx[axis] * x + cy[axis] * y + cz[axis] * z + translation[axis])
            });
            if !is_finite(before) || !is_finite(after) {
                return Err(vertex.collapse("placed position exceeds representable range"));
            }
            let original = position_key(before);
            let previous = quantized_to_original
                .entry(position_key(after))
                .or_insert(original);
            if *previous != original {
                return Err(vertex.collapse("distinct vertices weld under f32 quantization"));
            }
            positions.push([before, after]);
        }
        for (index, triangle) in self.triangles.iter().enumerate() {
            checkpoint(control, index)?;
            let [a, b, c] = triangle.vertices.map(|vertex| positions[vertex]);
            if !same_winding(
                triangle_normal([a[0], b[0], c[0]]),
                triangle_normal([a[1], b[1], c[1]]),
            ) {
                return Err(triangle
                    .face
                    .collapse("triangle area or winding would change under f32 quantization"));
            }
        }
        self.shells.check(&self.triangles, &positions, control)
    }
}

fn triangle_normal([a, b, c]: [Vec3D; 3]) -> Option<Vec3D> {
    normalize(cross(sub(b, a), sub(c, a)))
}

fn same_winding(a: Option<Vec3D>, b: Option<Vec3D>) -> bool {
    a.zip(b).is_some_and(|(a, b)| dot(a, b) > 0.0)
}

fn collect_corners(
    primitive: &Primitive,
    primitive_id: usize,
    vertices: &mut Vec<Vertex>,
    geometric_vertices: &mut HashMap<[u64; 3], usize>,
    control: CsgControl<'_>,
) -> Result<Vec<usize>, ModelError> {
    let mut corners = Vec::new();
    reserve(&mut corners, primitive.corner_count())?;
    for corner in 0..primitive.corner_count() {
        checkpoint(control, corner)?;
        let index = primitive.try_vertex_index(corner).ok_or_else(|| {
            collapse(format!(
                "primitive {primitive_id}, corner {corner}: invalid vertex index"
            ))
        })?;
        let local = primitive.positions.get_f64(index);
        let vertex = Vertex {
            local,
            primitive: primitive_id,
            index,
        };
        if !local.iter().all(|&value| (value as f32).is_finite()) {
            return Err(vertex.collapse("local position exceeds f32 range"));
        }
        geometric_vertices
            .try_reserve(1)
            .map_err(allocation_error)?;
        let id = match geometric_vertices.entry(position_key(local)) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let id = vertices.len();
                reserve(vertices, 1)?;
                vertices.push(vertex);
                entry.insert(id);
                id
            }
        };
        corners.push(id);
    }
    Ok(corners)
}

fn collect_polygon_triangles(
    primitive: &Primitive,
    primitive_id: usize,
    corners: &[usize],
    vertices: &[Vertex],
    triangles: &mut Vec<Triangle>,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let sizes = primitive.polygon_face_sizes.as_deref().ok_or_else(|| {
        collapse(format!(
            "primitive {primitive_id}: missing polygon face sizes"
        ))
    })?;
    let mut remaining = corners;
    let mut points = Vec::new();
    let mut earcut = Earcut::new();
    let mut triangulated = Vec::new();
    for (index, &size) in sizes.iter().enumerate() {
        checkpoint(control, index)?;
        let face = Face {
            primitive: primitive_id,
            index,
        };
        let size = size as usize;
        if !(3..=polygon::MAX_POLYGON_CORNERS).contains(&size) {
            return Err(face.collapse("invalid polygon size"));
        }
        let (ring, rest) = remaining
            .split_at_checked(size)
            .ok_or_else(|| face.collapse("polygon size exceeds remaining corners"))?;
        remaining = rest;
        points.clear();
        reserve(&mut points, size)?;
        for (index, &vertex) in ring.iter().enumerate() {
            checkpoint(control, index)?;
            points.push(vertices[vertex].local);
        }
        polygon::triangulate(&mut points, &mut earcut, &mut triangulated, control)?;
        let (faces, _) = triangulated.as_chunks::<3>();
        reserve(triangles, faces.len())?;
        for (index, triangle) in faces.iter().enumerate() {
            checkpoint(control, index)?;
            triangles.push(Triangle {
                vertices: triangle.map(|corner| ring[corner]),
                face,
            });
        }
    }
    if !remaining.is_empty() {
        return Err(collapse(format!(
            "primitive {primitive_id}: polygon sizes do not cover all corners"
        )));
    }
    Ok(())
}

fn reserve<T>(values: &mut Vec<T>, count: usize) -> Result<(), ModelError> {
    values.try_reserve(count).map_err(allocation_error)
}

fn allocation_error(error: TryReserveError) -> ModelError {
    ModelError::new(
        ModelErrorKind::BudgetExceeded,
        format!("precision validation buffers: {error}"),
    )
}

fn checkpoint(control: CsgControl<'_>, index: usize) -> Result<(), ModelError> {
    if index.is_multiple_of(1024) {
        control.check()?;
    }
    Ok(())
}

fn collapse(message: String) -> ModelError {
    ModelError::new(ModelErrorKind::PrecisionCollapse, message)
}
