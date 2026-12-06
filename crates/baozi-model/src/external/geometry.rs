use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use baozi_core::{
    AttributeDomain, FrontFaceWinding, MeshInstance, NodeId, Primitive, Scene, TexcoordValues,
    TopologyKind, ValidationError,
};

use super::uv::{external_uvs_need_flip, flip_uv};
use super::{DEFAULT_MATERIAL_SLOT, asset_error, core_affine_to_row_major, scene_space_matrix};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::{FaceMeta, MaterialSlotId, TagInterner};
use crate::math::{
    IDENTITY, Mat4D, Vec3D, canonical_float, det3, invert_affine, is_finite, mul, transform_point,
};
use crate::mesh::{Corner, Edge, EdgeId, Face, FaceId, HalfEdge, HalfEdgeId, PolyMesh, VertId};
use crate::socket::Aabb64;

mod rest_pose;

use rest_pose::{RestPose, active_morphs, blended_skin_matrix, morphed_position};

/// Returns metric modeling-space bounds of vertices referenced by visible mesh placements.
/// Includes open meshes, lines, and points in the authored rest pose. Returns `None`
/// when no topology references a visible position.
pub fn external_scene_bounds(
    scene: &Scene,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Aabb64>, ModelError> {
    transformed_external_scene_bounds(scene, &IDENTITY, ledger, control)
}

pub(crate) fn transformed_external_scene_bounds(
    scene: &Scene,
    parent: &Mat4D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Aabb64>, ModelError> {
    control.check()?;
    let space = scene_space_matrix(scene.space)?;
    let mut bounds: Option<Aabb64> = None;
    let apply_parent = *parent != IDENTITY;
    let skin_to_model = if apply_parent {
        mul(parent, &space)
    } else {
        space
    };
    let mut rest_pose = RestPose::default();
    let mut morphs = Vec::new();
    visit_instances(scene, None, ledger, control, |source, ledger| {
        let instance = source.instance;
        let mesh = &scene[instance.mesh];
        let weights = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights);
        active_morphs(weights, &mut morphs, ledger, control)?;
        let palette = rest_pose.palette(scene, instance.skin, ledger, control)?;
        let world_inverse = (!palette.is_empty() && instance.instance_transforms.is_some())
            .then(|| invert_affine(&source.world))
            .transpose();
        for placed in source.placements() {
            control.check()?;
            let mut rigid = mul(&space, &placed);
            if apply_parent {
                rigid = mul(parent, &rigid);
            }
            // An instanced skin's world-space palette is offset relative to the mesh node.
            let skin_frame = world_inverse
                .as_ref()
                .map(|inverse| inverse.map_or(skin_to_model, |matrix| mul(&rigid, &matrix)));
            for (index, primitive) in mesh.primitives.iter().enumerate() {
                control.check()?;
                let corners = primitive.corner_count();
                ledger.charge_geometry(primitive.positions.len().min(corners), 0)?;
                ledger.charge_work(corners)?;
                for corner in 0..corners {
                    if corner.is_multiple_of(1024) {
                        control.check()?;
                    }
                    let vertex = primitive.vertex_index(corner);
                    let p = morphed_position(
                        primitive,
                        &mesh.morph_targets,
                        &morphs,
                        vertex,
                        ledger,
                        control,
                    )
                    .map_err(|error| primitive_context(error, source.node_name, index))?;
                    let point =
                        match blended_skin_matrix(primitive, palette, vertex, ledger, control)
                            .map_err(|error| primitive_context(error, source.node_name, index))?
                        {
                            Some(blend) => {
                                let frame = skin_frame.map_err(|error| {
                                    primitive_context(error.clone(), source.node_name, index)
                                })?;
                                // Compose before applying the point to preserve authored skin weight sums.
                                transform_point(&mul(&frame, &blend), p)
                            }
                            None => transform_point(&rigid, p),
                        };
                    let point = checked_position(point)
                        .map_err(|error| primitive_context(error, source.node_name, index))?;
                    bounds
                        .get_or_insert_with(|| Aabb64::from_point(point))
                        .expand(point);
                }
            }
        }
        Ok(())
    })?;
    Ok(bounds)
}

/// Extracts a static closed solid from visible mesh placements in metric modeling space.
///
/// A node filter matches node names exactly. Triangle lists, strips, fans, and polygon
/// faces retain base materials and convert authored UV0 to the modeling UV origin.
/// Coincident placed vertices are welded exactly across primitive boundaries, including
/// across material subsets.
pub fn extract_closed_solid_from_scene(
    scene: &Scene,
    node_filter: Option<&str>,
    material_override: Option<MaterialSlotId>,
    ledger: &mut ModelLedger,
) -> Result<PolyMesh, ModelError> {
    extract_closed_solid_with_control(
        scene,
        node_filter,
        material_override,
        ledger,
        CsgControl::default(),
    )
}

pub(crate) fn extract_closed_solid_with_control(
    scene: &Scene,
    node_filter: Option<&str>,
    material_override: Option<MaterialSlotId>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    let mut builder = SolidBuilder::default();
    let flip = external_uvs_need_flip(scene.space);
    let space = scene_space_matrix(scene.space)?;
    let change_winding = scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise);
    visit_instances(scene, node_filter, ledger, control, |source, ledger| {
        for placed in source.placements() {
            control.check()?;
            invert_affine(&placed).map_err(|error| error.at_node(source.node_name))?;
            let matrix = mul(&space, &placed);
            let reverse = change_winding ^ (det3(&placed) < 0.0);
            for (primitive_index, primitive) in
                scene[source.instance.mesh].primitives.iter().enumerate()
            {
                control.check()?;
                builder.append(
                    PrimitiveSource {
                        node: source.node,
                        node_name: source.node_name,
                        primitive,
                        primitive_index,
                        matrix,
                        reverse,
                    },
                    material_override,
                    flip,
                    ledger,
                    control,
                )?;
            }
        }
        Ok(())
    })?;
    builder.finish(scene, ledger, control)
}

#[derive(Clone, Copy)]
struct Pending {
    id: NodeId,
    world_of_parent: Mat4D,
    depth: usize,
}

struct PrimitiveSource<'a> {
    node: NodeId,
    node_name: &'a str,
    primitive: &'a Primitive,
    primitive_index: usize,
    matrix: Mat4D,
    reverse: bool,
}

impl PrimitiveSource<'_> {
    fn point(&self, vertex: usize) -> Result<Vec3D, ModelError> {
        checked_position(transform_point(
            &self.matrix,
            self.primitive.positions.get_f64(vertex),
        ))
        .map_err(|error| self.context(error))
    }

    fn context(&self, error: ModelError) -> ModelError {
        primitive_context(error, self.node_name, self.primitive_index)
    }
}

fn checked_position(point: Vec3D) -> Result<Vec3D, ModelError> {
    if !is_finite(point) {
        return Err(ModelError::singular_transform(
            "placement produced a non-finite position",
        ));
    }
    Ok(point.map(canonical_float))
}

fn primitive_context(mut error: ModelError, node: &str, primitive: usize) -> ModelError {
    error.message = format!("external primitive {primitive}: {}", error.message);
    error.at_node(node)
}

fn visit_instances(
    scene: &Scene,
    node_filter: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut(InstanceSource<'_>, &mut ModelLedger) -> Result<(), ModelError>,
) -> Result<(), ModelError> {
    ledger.charge_buffer(scene.nodes.len(), size_of::<Pending>())?;
    ledger.charge_buffer(scene.mesh_instances.len(), size_of::<bool>())?;
    control
        .cancel
        .map_or_else(
            || scene.validate(),
            |token| scene.validate_with_policy(token, Scene::validate),
        )
        .map_err(|error| scene_validation(scene, error, control))?;
    let mut pending = Vec::new();
    pending.extend(scene.roots.iter().rev().map(|&id| Pending {
        id,
        world_of_parent: IDENTITY,
        depth: 1,
    }));
    let mut matched = node_filter.is_none();
    while let Some(Pending {
        id,
        world_of_parent,
        depth,
    }) = pending.pop()
    {
        control.check()?;
        let node = &scene[id];
        if !node.visible {
            continue;
        }
        ledger.check_depth(depth)?;
        let world = mul(
            &world_of_parent,
            &core_affine_to_row_major(node.transform.to_matrix()),
        );
        pending.extend(node.children.iter().rev().map(|&id| Pending {
            id,
            world_of_parent: world,
            depth: depth + 1,
        }));
        if node_filter.is_some() && node.name.as_deref() != node_filter {
            continue;
        }
        matched = true;
        let node_name = node_label(scene, id);
        for &instance in &node.mesh_instances {
            let source = InstanceSource {
                node: id,
                node_name: &node_name,
                instance: &scene[instance],
                world,
            };
            let count = source.placements().len();
            ledger.charge_instances(count)?;
            if count != 0 {
                control.check()?;
                visit(source, ledger)?;
            }
        }
    }
    if !matched {
        return Err(asset_error(format!(
            "external node filter {node_filter:?} matches no active node"
        )));
    }
    Ok(())
}

struct InstanceSource<'a> {
    node: NodeId,
    node_name: &'a str,
    instance: &'a MeshInstance,
    world: Mat4D,
}

impl InstanceSource<'_> {
    fn placements(&self) -> impl ExactSizeIterator<Item = Mat4D> + '_ {
        let locals = self.instance.instance_transforms.as_deref();
        (0..locals.map_or(1, <[_]>::len)).map(move |index| {
            locals.map_or(self.world, |locals| {
                mul(
                    &self.world,
                    &core_affine_to_row_major(locals[index].to_matrix()),
                )
            })
        })
    }
}

fn node_label(scene: &Scene, id: NodeId) -> Cow<'_, str> {
    scene
        .node(id)
        .and_then(|node| node.name.as_deref())
        .map_or_else(|| Cow::Owned(format!("node {id}")), Cow::Borrowed)
}

fn scene_validation(scene: &Scene, error: ValidationError, control: CsgControl<'_>) -> ModelError {
    match error {
        ValidationError::Cancelled => ModelError::new(ModelErrorKind::Cancelled, error.to_string()),
        ValidationError::InvalidTransform(id) => {
            ModelError::singular_transform(error.to_string()).at_node(node_label(scene, id))
        }
        ValidationError::InvalidInstanceTransform { instance, .. } => {
            let model_error = ModelError::singular_transform(error.to_string());
            if let Some(instance) = scene.mesh_instances.get(instance) {
                model_error.at_node(node_label(scene, instance.node))
            } else {
                model_error
            }
        }
        ValidationError::NonFiniteValue(field @ ("positions" | "texture coordinates")) => {
            let model_error = asset_error(format!("invalid external scene: {error}"));
            match non_finite_primitive(scene, field, control) {
                Ok(Some((mesh, primitive))) => {
                    if let Some(instance) =
                        scene.mesh_instances.iter().find(|i| i.mesh.index() == mesh)
                    {
                        primitive_context(model_error, &node_label(scene, instance.node), primitive)
                    } else {
                        asset_error(format!(
                            "external mesh {mesh} primitive {primitive}: {error}"
                        ))
                    }
                }
                Ok(None) => model_error,
                Err(interrupted) => interrupted,
            }
        }
        other => asset_error(format!("invalid external scene: {other}")),
    }
}

fn non_finite_primitive(
    scene: &Scene,
    field: &str,
    control: CsgControl<'_>,
) -> Result<Option<(usize, usize)>, ModelError> {
    // Core validation reports the attribute kind without identifying its mesh.
    for (mesh_index, mesh) in scene.meshes.iter().enumerate() {
        for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
            control.check()?;
            let non_finite = if field == "positions" {
                scan_non_finite(
                    (0..primitive.positions.len())
                        .map(|i| is_finite(primitive.positions.get_f64(i))),
                    control,
                )?
            } else {
                let mut found = false;
                for uv in &primitive.texcoords {
                    found = match &uv.values {
                        TexcoordValues::Vec2(rows) => scan_non_finite(
                            rows.iter().map(|row| row.iter().all(|v| v.is_finite())),
                            control,
                        )?,
                        TexcoordValues::Vec3(rows) => scan_non_finite(
                            rows.iter().map(|row| row.iter().all(|v| v.is_finite())),
                            control,
                        )?,
                        _ => false,
                    };
                    if found {
                        break;
                    }
                }
                found
            };
            if non_finite {
                return Ok(Some((mesh_index, primitive_index)));
            }
        }
    }
    control.check()?;
    Ok(None)
}

fn scan_non_finite(
    finite_rows: impl Iterator<Item = bool>,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    for (index, finite) in finite_rows.enumerate() {
        if index.is_multiple_of(256) || !finite {
            control.check()?;
        }
        if !finite {
            return Ok(true);
        }
    }
    Ok(false)
}

#[derive(Default)]
struct SolidBuilder {
    positions: Vec<Vec3D>,
    welded: BTreeMap<[u64; 3], VertId>,
    faces: Vec<Face>,
    sources: Vec<FaceSource>,
}

struct FaceSource {
    first_face: usize,
    node: NodeId,
    primitive: usize,
}

impl SolidBuilder {
    fn append(
        &mut self,
        source: PrimitiveSource<'_>,
        material_override: Option<MaterialSlotId>,
        flip: bool,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        let primitive = source.primitive;
        let faces = primitive.face_count();
        let corners = primitive.corner_count();
        let triangles = match primitive.topology {
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                faces
            }
            TopologyKind::Polygons => corners
                .checked_sub(faces.checked_mul(2).ok_or_else(overflow)?)
                .ok_or_else(overflow)?,
            _ => {
                return Err(source.context(non_manifold(
                    "a solid requires polygonal surface primitives",
                )));
            }
        };
        if faces == 0 {
            return Ok(());
        }
        let stored_corners = if primitive.topology == TopologyKind::Polygons {
            corners
        } else {
            faces.checked_mul(3).ok_or_else(overflow)?
        };
        let vertices = primitive.positions.len();
        ledger.charge_geometry(vertices, triangles)?;
        ledger.charge_buffer(
            vertices,
            size_of::<Vec3D>() + size_of::<[u64; 3]>() + size_of::<VertId>() + 32,
        )?;
        ledger.charge_buffer(faces, size_of::<Face>())?;
        ledger.charge_buffer(
            stored_corners,
            size_of::<Corner>()
                + size_of::<HalfEdge>()
                + size_of::<Edge>()
                + 2 * size_of::<HalfEdgeId>()
                + 32,
        )?;
        ledger.charge_buffer(1, size_of::<FaceSource>())?;
        self.sources.push(FaceSource {
            first_face: self.faces.len(),
            node: source.node,
            primitive: source.primitive_index,
        });
        let material = material_override.unwrap_or_else(|| {
            primitive
                .material
                .map_or(DEFAULT_MATERIAL_SLOT, |id| MaterialSlotId(id.0))
        });
        let mut start = 0;
        for face in 0..faces {
            if face.is_multiple_of(1024) {
                control.check()?;
            }
            let mut corners = if let Some(sizes) = &primitive.polygon_face_sizes {
                let end = start + sizes[face] as usize;
                let corners = self.face_corners(&source, start..end, face, flip)?;
                start = end;
                corners
            } else {
                let indices = primitive.triangle_corners(face).ok_or_else(|| {
                    source.context(non_manifold(format!("invalid topology for face {face}")))
                })?;
                self.face_corners(&source, indices, face, flip)?
            };
            if source.reverse {
                corners.reverse();
            }
            let smoothing_group = primitive
                .smoothing_groups
                .as_ref()
                .map_or(0, |groups| groups[face]);
            self.faces.push(Face {
                corners,
                meta: FaceMeta {
                    material,
                    smoothing_group,
                    ..FaceMeta::default()
                },
            });
        }
        Ok(())
    }

    fn face_corners(
        &mut self,
        source: &PrimitiveSource<'_>,
        indices: impl IntoIterator<Item = usize>,
        face: usize,
        flip: bool,
    ) -> Result<Vec<Corner>, ModelError> {
        let corners = indices
            .into_iter()
            .map(|index| {
                let vertex = source.primitive.vertex_index(index);
                let point = source.point(vertex)?;
                let key = point.map(f64::to_bits);
                let id = match self.welded.entry(key) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let id =
                            VertId(u32::try_from(self.positions.len()).map_err(|_| overflow())?);
                        entry.insert(id);
                        self.positions.push(point);
                        id
                    }
                    std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                };
                let uv0 = uv0(source.primitive, index, vertex, face, flip)
                    .map_err(|error| source.context(error))?;
                Ok(Corner { vertex: id, uv0 })
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        if !distinct_vertices(&corners) {
            return Err(
                source.context(non_manifold(format!("face {face} repeats a welded vertex")))
            );
        }
        Ok(corners)
    }

    fn finish(
        self,
        scene: &Scene,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        control.check()?;
        if self.faces.is_empty() {
            return Err(non_manifold(
                "external solid contains no active surface primitives",
            ));
        }
        let mesh = PolyMesh::new(self.positions, self.faces, TagInterner::default())?;
        if let Err(error) = mesh.validate_surface_mesh_with_control(ledger, control) {
            if error.kind != ModelErrorKind::NonManifoldInput {
                return Err(error);
            }
            let face = first_invalid_face(&mesh, control)?;
            let source_index = self
                .sources
                .partition_point(|source| source.first_face <= face)
                - 1;
            let source = &self.sources[source_index];
            return Err(primitive_context(
                error,
                &node_label(scene, source.node),
                source.primitive,
            ));
        }
        Ok(mesh)
    }
}

fn uv0(
    primitive: &Primitive,
    corner: usize,
    vertex: usize,
    face: usize,
    flip: bool,
) -> Result<[f32; 2], ModelError> {
    let Some(uv) = primitive.texcoord(0) else {
        return Ok([0.0; 2]);
    };
    let index = match uv.domain {
        AttributeDomain::Vertex => vertex,
        AttributeDomain::Corner => corner,
        AttributeDomain::Face => face,
        _ => {
            return Err(asset_error(
                "external primitive uses an unsupported UV0 domain",
            ));
        }
    };
    let uv = match &uv.values {
        TexcoordValues::Vec2(values) => values[index],
        TexcoordValues::Vec3(values) => {
            let [u, v, _] = values[index];
            [u, v]
        }
        _ => {
            return Err(asset_error(
                "external primitive uses an unsupported UV0 layout",
            ));
        }
    };
    Ok(if flip { flip_uv(uv) } else { uv })
}

fn distinct_vertices(corners: &[Corner]) -> bool {
    if let [a, b, c] = corners {
        return a.vertex != b.vertex && b.vertex != c.vertex && c.vertex != a.vertex;
    }
    let mut vertices = BTreeSet::new();
    corners.iter().all(|corner| vertices.insert(corner.vertex))
}

fn first_invalid_face(mesh: &PolyMesh, control: CsgControl<'_>) -> Result<usize, ModelError> {
    for index in 0..mesh.faces.len() {
        control.check()?;
        if mesh.face_area(FaceId(index as u32)).is_err() {
            return Ok(index);
        }
    }
    for (index, _) in mesh.edges().iter().enumerate() {
        control.check()?;
        if let Some(&[id, ..]) = mesh.edge_half_edges(EdgeId(index as u32)) {
            let half_edge = &mesh.half_edges()[id.0 as usize];
            if half_edge.twin.is_none() {
                return Ok(half_edge.face.0 as usize);
            }
        }
    }
    Ok(0)
}

fn non_manifold(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::NonManifoldInput, message)
}

#[cfg(test)]
mod tests {
    use baozi_core::CancellationToken;

    use super::*;

    #[test]
    fn non_finite_scan_observes_cancellation_before_reaching_the_bad_row() {
        let token = CancellationToken::new();
        let control = CsgControl {
            cancel: Some(&token),
            ..CsgControl::default()
        };
        let mut scanned = 0;
        let finite = (0..1024).map(|index| {
            scanned += 1;
            if index == 1 {
                token.cancel();
            }
            index < 1023
        });

        let error = scan_non_finite(finite, control).unwrap_err();
        assert_eq!(error.kind, ModelErrorKind::Cancelled);
        assert!(scanned <= 257);
    }
}
