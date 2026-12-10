use std::ops::Range;

use baozi_core::ortho_camera::{OrthoBasis, OrthoRecenter};
use baozi_core::{
    AnimationTarget, AttributeDomain, AuthoredTransform, GltfAnimationPointer, GltfPointerHost,
    Mat4, MeshId, MeshInstanceId, NodeId, NormalTransform, Primitive, Scene, TopologyKind, Vec3,
};

use crate::PostProcessError;

use super::super::normals::{cross, sub, unit};
use super::ProjectMultiviewConfig;
use super::budget::{Buffer, Work};
use super::material::{DrawMode, draw_mode};

pub(super) struct Geometry<'a> {
    pub placements: Buffer<'a, Placement>,
    pub draws: Buffer<'a, Draw>,
    pub triangles: Buffer<'a, Triangle>,
    pub basis: OrthoBasis,
    pub center: OrthoRecenter,
    pub target_uv: usize,
    pub has_blend: bool,
}

pub(super) struct Placement {
    pub mesh: MeshId,
    pub instance: Option<MeshInstanceId>,
    pub local: Option<AuthoredTransform>,
    pub world: Mat4,
    pub normal_transform: Option<NormalTransform>,
    pub reflected: bool,
    pub draws: Range<usize>,
}

pub(super) struct Draw {
    pub placement: usize,
    pub primitive: usize,
    pub mode: DrawMode,
    pub triangles: Range<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Triangle {
    pub draw: usize,
    pub face: usize,
    pub corners: [usize; 3],
    pub vertices: [usize; 3],
    pub world: [[f64; 3]; 3],
    pub normal: Vec3,
    pub preview_normal: Option<Vec3>,
}

impl Geometry<'_> {
    pub fn primitive<'s>(&self, scene: &'s Scene, draw: &Draw) -> &'s Primitive {
        &scene[self.placements[draw.placement].mesh].primitives[draw.primitive]
    }

    pub fn projectable(&self, draw: &Draw) -> bool {
        draw.mode.project && !draw.triangles.is_empty()
    }
}

pub(super) fn collect<'a>(
    scene: &Scene,
    config: &ProjectMultiviewConfig,
    work: &'a Work<'_, '_>,
) -> Result<Geometry<'a>, PostProcessError> {
    let basis = OrthoBasis::new(scene.space).map_err(PostProcessError::invalid)?;
    let mut placements = placements(scene, work)?;
    let center = measure(scene, &placements, work)?;
    let mut draws = work.buffer();
    let mut triangles = work.buffer();
    let mut target_uv = 0;
    let mut has_blend = false;
    for (id, placement) in placements.iter_mut().enumerate() {
        work.step()?;
        let first_draw = draws.len();
        let reverse = basis.flip_winding() ^ placement.reflected;
        for (primitive, source) in scene[placement.mesh].primitives.iter().enumerate() {
            work.step()?;
            let mode = draw_mode(scene, source, config);
            let first = triangles.len();
            match source.topology {
                TopologyKind::Triangles => {
                    let mut positions = work.buffer();
                    // Use one rounded world point per authored vertex, just like the preview.
                    positions.reserve(source.positions.len())?;
                    for vertex in 0..source.positions.len() {
                        work.step()?;
                        positions.push(
                            placement
                                .world
                                .transform_point3_f64(source.positions.get_f64(vertex)),
                        )?;
                    }
                    for face in 0..source.face_count() {
                        work.step()?;
                        if let Some(triangle) =
                            triangle(source, &positions, &center, draws.len(), face, reverse)?
                        {
                            u32::try_from(triangles.len()).ok().filter(|&id| id != u32::MAX)
                                .ok_or_else(|| PostProcessError::invalid("projection triangle count exceeds the coverage index range"))?;
                            triangles.push(triangle)?;
                        }
                    }
                }
                TopologyKind::TriangleStrip
                | TopologyKind::TriangleFan
                | TopologyKind::Polygons
                    if source.face_count() != 0 =>
                {
                    return Err(PostProcessError::invalid(
                        "multiview projection requires triangulated surface primitives",
                    ));
                }
                _ => {}
            }
            if first != triangles.len() {
                has_blend |= !mode.occludes;
                if mode.project {
                    target_uv = target_uv.max(source.texcoords.len());
                    // A valid binding consumes its UV set, including bindings on variants.
                    for material in source
                        .material
                        .iter()
                        .chain(source.material_variants.iter().map(|(_, id)| id))
                    {
                        work.step()?;
                        let material = scene.material(*material).ok_or_else(|| {
                            PostProcessError::invalid("projection references an unknown material")
                        })?;
                        for binding in &material.bindings {
                            work.step()?;
                            if source.texcoord(binding.uv_set).is_none() {
                                return Err(PostProcessError::invalid(
                                    "projected primitive has a binding to a missing UV set",
                                ));
                            }
                        }
                    }
                }
                draws.push(Draw {
                    placement: id,
                    primitive,
                    mode,
                    triangles: first..triangles.len(),
                })?;
            }
        }
        placement.draws = first_draw..draws.len();
    }
    Ok(Geometry {
        placements,
        draws,
        triangles,
        basis,
        center,
        target_uv,
        has_blend,
    })
}

fn placements<'a>(
    scene: &Scene,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, Placement>, PostProcessError> {
    let mut output = work.buffer();
    if scene.mesh_instances.is_empty() {
        output.reserve(scene.meshes.len())?;
        for (id, _) in scene.meshes_iter() {
            work.step()?;
            output.push(Placement::new(id, None, None, Mat4::IDENTITY))?;
        }
        // The preview has no deformation source for an unplaced mesh.
        reject_animation(scene, &[], &[], &output, work)?;
        return Ok(output);
    }
    let nodes = node_worlds(scene, work)?;
    let track_animation = !scene.animations.is_empty();
    let mut visual_nodes = work.filled(
        if track_animation {
            scene.nodes.len()
        } else {
            0
        },
        false,
    )?;
    let mut visual_instances = work.filled(
        if track_animation {
            scene.mesh_instances.len()
        } else {
            0
        },
        false,
    )?;
    for (id, instance) in scene.mesh_instances_iter() {
        work.step()?;
        if !instance.collision_role.is_visual()
            || instance
                .instance_transforms
                .as_ref()
                .is_some_and(Vec::is_empty)
        {
            continue;
        }
        let node_world = nodes.get(instance.node.index()).ok_or_else(|| {
            PostProcessError::invalid("visual instance references an unknown node")
        })?;
        if !node_world.visible {
            continue;
        }
        let mesh = scene.mesh(instance.mesh).ok_or_else(|| {
            PostProcessError::invalid("visual instance references an unknown mesh")
        })?;
        if instance.skin.is_some() {
            return Err(PostProcessError::invalid(
                "multiview projection requires static visual placements without skins; bake the pose first",
            ));
        }
        for &weight in instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights)
        {
            work.step()?;
            if weight != 0.0 {
                return Err(PostProcessError::invalid(
                    "multiview projection requires inactive morph targets; bake the pose first",
                ));
            }
        }
        if track_animation {
            visual_instances[id.index()] = true;
            let mut current = Some(instance.node);
            while let Some(node) = current {
                work.step()?;
                if std::mem::replace(&mut visual_nodes[node.index()], true) {
                    break;
                }
                current = scene[node].parent;
            }
        }
        let locals = instance.instance_transforms.as_deref();
        for index in 0..locals.map_or(1, <[_]>::len) {
            work.step()?;
            let local = locals.map(|rows| rows[index]);
            let world = local.map_or(node_world.matrix, |local| {
                node_world.matrix * local.to_matrix()
            });
            if !world.is_affine() || !world.is_finite() {
                return Err(PostProcessError::invalid(
                    "multiview projection encountered a non-finite or non-affine placement",
                ));
            }
            output.push(Placement::new(instance.mesh, Some(id), local, world))?;
        }
    }
    reject_animation(scene, &visual_nodes, &visual_instances, &output, work)?;
    Ok(output)
}

impl Placement {
    fn new(
        mesh: MeshId,
        instance: Option<MeshInstanceId>,
        local: Option<AuthoredTransform>,
        world: Mat4,
    ) -> Self {
        let normal_transform = world.normal_transform();
        Self {
            mesh,
            instance,
            local,
            world,
            normal_transform,
            reflected: normal_transform.is_some_and(|matrix| matrix.is_reflected()),
            draws: 0..0,
        }
    }
}

#[derive(Clone, Copy)]
struct NodeWorld {
    matrix: Mat4,
    reachable: bool,
    visible: bool,
}

fn node_worlds<'a>(
    scene: &Scene,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, NodeWorld>, PostProcessError> {
    let mut nodes = work.filled(
        scene.nodes.len(),
        NodeWorld {
            matrix: Mat4::IDENTITY,
            reachable: false,
            visible: false,
        },
    )?;
    let mut stack = work.buffer();
    for &root in scene.roots.iter().rev() {
        work.step()?;
        stack.push((root, None::<NodeId>))?;
    }
    while let Some((id, parent)) = stack.pop() {
        work.step()?;
        let node = scene.node(id).ok_or_else(|| {
            PostProcessError::invalid("projection found an invalid node in the scene hierarchy")
        })?;
        let local = node.transform.to_matrix();
        if node.parent != parent || nodes[id.index()].reachable {
            return Err(PostProcessError::invalid(
                "projection found an inconsistent scene hierarchy",
            ));
        }
        nodes[id.index()] = NodeWorld {
            matrix: parent.map_or(local, |id| nodes[id.index()].matrix * local),
            reachable: true,
            visible: node.visible && parent.is_none_or(|id| nodes[id.index()].visible),
        };
        for &child in node.children.iter().rev() {
            work.step()?;
            stack.push((child, Some(id)))?;
        }
    }
    Ok(nodes)
}

fn reject_animation(
    scene: &Scene,
    nodes: &[bool],
    instances: &[bool],
    placements: &[Placement],
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    if scene.animations.is_empty() || placements.is_empty() {
        return Ok(());
    }
    let mut materials = work.filled(scene.materials.len(), false)?;
    let mut meshes = work.filled(scene.meshes.len(), false)?;
    for placement in placements {
        work.step()?;
        if std::mem::replace(&mut meshes[placement.mesh.index()], true) {
            continue;
        }
        for primitive in &scene[placement.mesh].primitives {
            work.step()?;
            for id in primitive
                .material
                .iter()
                .chain(primitive.material_variants.iter().map(|(_, id)| id))
            {
                work.step()?;
                if let Some(visible) = materials.get_mut(id.index()) {
                    *visible = true;
                }
            }
        }
    }
    let has_node = |id: NodeId| nodes.get(id.index()) == Some(&true);
    let has_instance = |id: MeshInstanceId| instances.get(id.index()) == Some(&true);
    for clip in &scene.animations {
        work.step()?;
        for channel in &clip.channels {
            work.step()?;
            let animated = match &channel.target {
                AnimationTarget::NodeTranslation(node)
                | AnimationTarget::NodeRotation(node)
                | AnimationTarget::NodeScale(node)
                | AnimationTarget::NodeEulerRotation { node, .. } => has_node(*node),
                AnimationTarget::MeshInstanceMorphWeights(id)
                | AnimationTarget::SparseMorphWeight { instance: id, .. } => has_instance(*id),
                AnimationTarget::Pointer(path) => {
                    GltfAnimationPointer::parse(path).is_some_and(|pointer| match pointer.host() {
                        GltfPointerHost::Node(node) => has_node(node),
                        GltfPointerHost::Material(id) => materials.get(id.index()) == Some(&true),
                        _ => false,
                    })
                }
                _ => false,
            };
            if animated {
                return Err(PostProcessError::invalid(
                    "multiview projection requires static visual placements; bake scene animation before projecting",
                ));
            }
        }
    }
    Ok(())
}

fn measure(
    scene: &Scene,
    placements: &[Placement],
    work: &Work<'_, '_>,
) -> Result<OrthoRecenter, PostProcessError> {
    let mut bounds = None;
    for placement in placements {
        work.step()?;
        for draw in &scene[placement.mesh].primitives {
            work.step()?;
            // Both the no-instance fallback and placed geometry use every vertex for framing.
            for vertex in 0..draw.positions.len() {
                work.step()?;
                let position = placement
                    .world
                    .transform_point3_f64(draw.positions.get_f64(vertex));
                if !position.into_iter().all(f64::is_finite) {
                    return Err(PostProcessError::invalid(
                        "multiview projection encountered a non-finite world position",
                    ));
                }
                let (min, max) = bounds.get_or_insert((position, position));
                for axis in 0..3 {
                    min[axis] = min[axis].min(position[axis]);
                    max[axis] = max[axis].max(position[axis]);
                }
            }
        }
    }
    let (min, max) = bounds.unwrap_or(([0.0; 3], [0.0; 3]));
    Ok(OrthoRecenter::from_bounds(min, max))
}

fn triangle(
    source: &Primitive,
    positions: &[[f64; 3]],
    center: &OrthoRecenter,
    draw: usize,
    face: usize,
    reverse: bool,
) -> Result<Option<Triangle>, PostProcessError> {
    let corners = [3 * face, 3 * face + 1, 3 * face + 2];
    let mut vertices = [0; 3];
    for (vertex, corner) in vertices.iter_mut().zip(corners) {
        *vertex = source.try_vertex_index(corner).ok_or_else(|| {
            PostProcessError::invalid("projection triangle references an unknown vertex")
        })?;
    }
    let world = vertices.map(|vertex| positions[vertex]);
    let Some(normal) = geometric_normal(world, reverse) else {
        return Ok(None);
    };
    let preview_normal = geometric_normal(
        world.map(|p| center.position(p).to_array().map(f64::from)),
        reverse,
    );
    Ok(Some(Triangle {
        draw,
        face,
        corners,
        vertices,
        world,
        normal,
        preview_normal,
    }))
}

pub(super) fn geometric_normal(mut points: [[f64; 3]; 3], reverse: bool) -> Option<Vec3> {
    if reverse {
        points.swap(1, 2);
    }
    let [a, b, c] = points;
    let edge = |end| {
        let d = sub(end, a);
        unit(if d.into_iter().all(f64::is_finite) {
            d
        } else {
            sub(end.map(|x| x * 0.5), a.map(|x| x * 0.5))
        })
    };
    unit(cross(edge(b)?, edge(c)?)).map(|v| Vec3::from_array(v.map(|x| x as f32)))
}

impl Triangle {
    pub fn rows(self, domain: AttributeDomain) -> [usize; 3] {
        match domain {
            AttributeDomain::Face => [self.face; 3],
            AttributeDomain::Corner => self.corners,
            _ => self.vertices,
        }
    }

    pub fn point(self, w: [f64; 3]) -> [f64; 3] {
        interpolate(self.world, w)
    }
}

pub(super) fn interpolate<const N: usize>(
    [a, b, c]: [[f64; N]; 3],
    [_, v, w]: [f64; 3],
) -> [f64; N] {
    std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * v + (c[axis] - a[axis]) * w)
}
