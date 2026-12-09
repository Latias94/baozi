use baozi_core::SharedBytes;
use std::borrow::Cow;
use std::collections::HashSet;

use baozi_core::{
    AuthoredTransform, AuthoredTransform64, Axis, MeshInstance, MeshInstanceId, NodeId, Scene,
    SceneSpace, UvOrigin,
};
use baozi_postprocess::{ConvertSpace, PassContext, PostProcessErrorKind, PostProcessPass as _};

use baozi_export::{ExportContext, ExportError, ExportErrorKind};

use super::{
    UsdExportOptions, UsdPhysicsDialect,
    animation::{LiftedTransform, Motion},
    deform::Skeletons,
    geometry, identifier,
    layer::{Field, Layer, Prim, Value},
    materials, physics, visuals,
};

pub(super) struct Stage {
    pub(super) layer: Layer,
    pub(super) images: Vec<(String, SharedBytes)>,
}

pub(super) fn build(
    scene: &Scene,
    package: bool,
    options: UsdExportOptions,
    ctx: &mut ExportContext<'_>,
) -> Result<Stage, ExportError> {
    let write_physics = options.include_physics && physics::has_data(scene, ctx)?;
    let grouped = if write_physics {
        physics::articulation_roots(scene, ctx)?
    } else {
        Vec::new()
    };
    let uses = warn_source_losses(scene, write_physics, ctx)?;
    let adapted = adapt(scene, ctx)?;
    let scene = adapted.as_ref();
    if scene.vrm.as_deref().is_some_and(|vrm| !vrm.is_empty()) {
        ctx.warn_loss(
            "usd.scene_metadata",
            "OpenUSD omits VRM avatar and simulation data",
        )?;
    }
    if !scene.metadata.is_empty() {
        ctx.warn_loss(
            "usd.scene_metadata",
            "scene metadata has no mapping in the OpenUSD export profile",
        )?;
    }
    if !scene.material_variants.is_empty() {
        ctx.warn_loss(
            "usd.material_variants",
            "OpenUSD export writes only base material assignments",
        )?;
    }
    let mut layer = Layer::default();
    let name = identifier(scene.name.as_deref().unwrap_or("Scene"));
    let has_deformation = scene
        .mesh_instances
        .iter()
        .any(|instance| retains_instance(instance, write_physics) && is_deforming(scene, instance));
    let root = layer.add_prim(
        None,
        name.clone(),
        if has_deformation { "SkelRoot" } else { "Xform" },
    );
    layer.prims[root].display_name(scene.name.as_deref());
    layer.metadata = vec![
        Field::new("defaultPrim", Value::Token(name)),
        Field::new(
            "upAxis",
            Value::Token(
                if scene.space.up_axis == Some(Axis::PosZ) {
                    "Z"
                } else {
                    "Y"
                }
                .into(),
            ),
        ),
        Field::new(
            "metersPerUnit",
            Value::Double(scene.space.unit_scale_to_meters.unwrap_or(1.0)),
        ),
    ];
    if write_physics {
        physics::scene(&mut layer, root, scene.space)?;
    }
    let motion = Motion::new(scene, &mut layer, ctx)?;
    let meshes = scene.meshes.iter().zip(uses).flat_map(|(mesh, usage)| {
        [
            usage.rigid.then_some((mesh, false)),
            usage.deforming.then_some((mesh, true)),
        ]
        .into_iter()
        .flatten()
    });
    let materials = materials::write(&mut layer, root, scene, meshes, package, ctx)?;
    let mut physics_materials = HashSet::new();
    if write_physics {
        for (material, path) in scene.materials.iter().zip(&materials.material_paths) {
            ctx.check_cancelled()?;
            if material.physics.is_some() {
                physics_materials.insert(path.as_str());
            }
        }
    }
    let mut project = Projection {
        scene,
        root,
        layer,
        motion,
        skeletons: Skeletons::default(),
        material_paths: &materials.material_paths,
        write_physics,
        physics_materials,
        explicit_colliders: if write_physics {
            explicit_colliders(scene, ctx)?
        } else {
            Vec::new()
        },
    };
    project.write(&grouped, options.physics_dialect, ctx)?;
    project
        .skeletons
        .finish(&mut project.layer, root, &project.motion, ctx)?;
    Ok(Stage {
        layer: project.layer,
        images: materials.images,
    })
}

struct Projection<'a> {
    scene: &'a Scene,
    layer: Layer,
    root: usize,
    motion: Motion<'a>,
    skeletons: Skeletons<'a>,
    material_paths: &'a [String],
    write_physics: bool,
    physics_materials: HashSet<&'a str>,
    explicit_colliders: Vec<bool>,
}

struct Visit {
    id: NodeId,
    parent: usize,
    parent_body: Option<physics::BodyEndpoint>,
    articulation: Option<physics::Articulation>,
    inherited_visible: bool,
}

impl Projection<'_> {
    fn write(
        &mut self,
        grouped: &[bool],
        dialect: UsdPhysicsDialect,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let scene = self.scene;
        let mut joints = Vec::new();
        let mut prims = vec![0; scene.nodes.len()];
        let mut nodes = scene
            .roots
            .iter()
            .rev()
            .map(|&id| Visit {
                id,
                parent: self.root,
                parent_body: None,
                articulation: None,
                inherited_visible: true,
            })
            .collect::<Vec<_>>();
        while let Some(Visit {
            id,
            parent,
            parent_body,
            mut articulation,
            inherited_visible,
        }) = nodes.pop()
        {
            ctx.check_cancelled()?;
            let node = &scene[id];
            if !node.metadata.is_empty() {
                ctx.warn_loss(
                    "usd.node_metadata",
                    "node metadata has no mapping in the OpenUSD export profile",
                )?;
            }
            let rigid_body = node.rigid_body.filter(|_| self.write_physics);
            let lifted = articulation.filter(|_| rigid_body.is_some());
            if grouped.get(id.index()) == Some(&true) {
                articulation = Some(physics::Articulation::add(
                    scene,
                    &mut self.layer,
                    id,
                    parent,
                ));
            }
            let prim_parent = if rigid_body.is_some() {
                articulation.map_or(parent, |articulation| articulation.prim)
            } else {
                parent
            };
            let prim = self.layer.add_prim(
                Some(prim_parent),
                numbered_name("Node", id.0 as usize, node.name.as_deref()),
                "Xform",
            );
            prims[id.index()] = prim;
            let kinematic_parent = lifted.map(|_| self.layer.path(parent));
            let xform = &mut self.layer.prims[prim];
            xform.display_name(node.name.as_deref());
            if node.is_site {
                xform.custom_attribute("baozi:isSite", "bool", Value::Bool(true));
            }
            let visible = inherited_visible && node.visible;
            if !node.visible || lifted.is_some() && !visible {
                xform.attribute("visibility", "token", Value::Token("invisible".into()));
            }
            if let Some((articulation, target)) = lifted.zip(kinematic_parent) {
                xform
                    .relationship("baozi:kinematicParent", vec![target])
                    .custom = true;
                if node.visible && !visible {
                    xform.custom_attribute("baozi:kinematicVisible", "bool", Value::Bool(true));
                }
                let scope = LiftedTransform::Articulation {
                    relative_to: articulation.relative_to,
                };
                self.motion.lifted_node(scene, id, scope, xform, ctx)?;
            } else if rigid_body.is_some() && parent_body.is_some() {
                let scope = LiftedTransform::Reset {
                    joint_local: node.joint.is_some(),
                };
                self.motion.lifted_node(scene, id, scope, xform, ctx)?;
            } else {
                self.motion
                    .node(id, node.local_transform_f64(), xform, ctx)?;
            }
            let body = if let Some(body) = rigid_body {
                physics::rigid_body(xform, body, scene.space)?;
                Some(physics::BodyEndpoint { node: id, prim })
            } else {
                parent_body
            };
            if self.write_physics && node.joint.is_some() {
                joints.push(physics::JointPlacement {
                    id,
                    bodies: [parent_body, body],
                    articulation,
                });
            }
            let fallback = body.is_some_and(|body| !self.explicit_colliders[body.node.index()]);
            for &instance in &node.mesh_instances {
                ctx.check_cancelled()?;
                let value = &scene[instance];
                if !retains_instance(value, self.write_physics) {
                    continue;
                }
                if value.metadata.iter().any(|(name, metadata)| {
                    name != physics::COLLIDER_APPROXIMATION
                        || !self.write_physics
                        || !value.collision_role.is_collision()
                        || !physics::triangle_collider(metadata)
                }) {
                    ctx.warn_loss(
                        "usd.instance_metadata",
                        "mesh instance metadata has no mapping in the OpenUSD export profile",
                    )?;
                }
                if let Some(transforms) = &value.instance_transforms {
                    ctx.warn_loss(
                        "usd.instancing",
                        "OpenUSD export expands instance batches into separate mesh prims",
                    )?;
                    for (placement, transform) in transforms.iter().enumerate() {
                        self.mesh(prim, instance, Some((placement, *transform)), fallback, ctx)?;
                    }
                } else {
                    self.mesh(prim, instance, None, fallback, ctx)?;
                }
            }
            for (slot, &camera) in node.cameras.iter().enumerate() {
                visuals::camera(
                    &mut self.layer,
                    prim,
                    slot,
                    &scene[camera],
                    scene.space,
                    ctx,
                )?;
            }
            for (slot, &light) in node.lights.iter().enumerate() {
                visuals::light(&mut self.layer, prim, slot, &scene[light], ctx)?;
            }
            nodes.extend(node.children.iter().rev().map(|&id| Visit {
                id,
                parent: prim,
                parent_body: body,
                articulation,
                inherited_visible: visible,
            }));
        }
        if self.write_physics {
            physics::joints(&mut self.layer, self.root, scene, &joints, dialect, ctx)?;
            physics::filtered_pairs(&mut self.layer, scene, &prims, ctx)?;
        }
        self.skeletons.warn_unplaced(scene, self.write_physics, ctx)
    }

    fn mesh(
        &mut self,
        parent: usize,
        instance: MeshInstanceId,
        placement: Option<(usize, AuthoredTransform)>,
        fallback: bool,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        ctx.check_cancelled()?;
        let value = &self.scene[instance];
        let mesh = &self.scene[value.mesh];
        if !mesh.metadata.is_empty() {
            ctx.warn_loss(
                "usd.mesh_metadata",
                "mesh metadata has no mapping in the OpenUSD export profile",
            )?;
        }
        let mut name = numbered_name("Mesh", instance.0 as usize, mesh.name.as_deref());
        if let Some((ordinal, _)) = placement {
            name.push_str(&format!("_placement{ordinal}"));
        }
        let prim = self.layer.add_prim(Some(parent), name, "Mesh");
        self.layer.prims[prim].display_name(mesh.name.as_deref());
        if let Some((_, transform)) = placement {
            let columns = AuthoredTransform64::from(transform).to_matrix_f64();
            matrix(
                &mut self.layer.prims[prim],
                glam::DMat4::from_cols_array_2d(&columns),
            );
        }
        let geometry = geometry::write(
            &mut self.layer,
            prim,
            mesh,
            self.material_paths,
            self.scene.space.uv_origin == Some(UvOrigin::TopLeft),
            is_deforming(self.scene, value),
            ctx,
        )?;
        if !self.layer.prims[prim]
            .properties
            .iter()
            .any(|property| property.name == "points")
        {
            self.layer.prims[prim].schema = "Xform";
            return Ok(());
        }
        let role = value.collision_role;
        if role != baozi_core::GeometryRoleFlags::STRUCTURAL_VISUAL {
            self.layer.prims[prim].custom_attribute(
                "baozi:geometryRoles",
                "int",
                Value::Int(i32::from(role.bits())),
            );
        }
        if self.write_physics && (role.is_collision() || fallback && role.is_structural_mass()) {
            physics::collider(
                &mut self.layer.prims[prim..],
                value.collision_role,
                !value.collision_role.is_collision()
                    || value
                        .metadata
                        .get(physics::COLLIDER_APPROXIMATION)
                        .is_some_and(physics::triangle_collider),
                &self.physics_materials,
                ctx,
            )?;
        }
        self.skeletons.bind(
            &mut self.layer,
            self.root,
            prim,
            self.scene,
            instance,
            &geometry.sources,
            placement.is_some(),
            &self.motion,
            ctx,
        )
    }
}

fn explicit_colliders(scene: &Scene, ctx: &ExportContext<'_>) -> Result<Vec<bool>, ExportError> {
    let mut explicit = vec![false; scene.nodes.len()];
    let mut pending: Vec<_> = scene.roots.iter().map(|&id| (id, None)).collect();
    while let Some((id, parent)) = pending.pop() {
        ctx.check_cancelled()?;
        let node = &scene[id];
        let owner = if node.rigid_body.is_some() {
            Some(id)
        } else if node.joint.is_some() {
            None
        } else {
            parent
        };
        if let Some(owner) = owner {
            for &id in &node.mesh_instances {
                ctx.check_cancelled()?;
                let instance = &scene[id];
                explicit[owner.index()] |= instance.collision_role.is_collision()
                    && instance
                        .instance_transforms
                        .as_ref()
                        .is_none_or(|placements| !placements.is_empty())
                    && scene[instance.mesh]
                        .primitives
                        .iter()
                        .any(geometry::is_surface);
            }
        }
        pending.extend(node.children.iter().map(|&child| (child, owner)));
    }
    Ok(explicit)
}

pub(super) fn numbered_name(prefix: &str, ordinal: usize, name: Option<&str>) -> String {
    match name.filter(|name| !name.is_empty()) {
        Some(name) => format!("{prefix}{ordinal}_{}", identifier(name)),
        None => format!("{prefix}{ordinal}"),
    }
}

pub(super) fn matrix(prim: &mut Prim, transform: glam::DMat4) {
    if transform != glam::DMat4::IDENTITY {
        prim.attribute(
            "xformOp:transform",
            "matrix4d",
            Value::Matrix(transform.to_cols_array()),
        );
        xform_order(prim, ["xformOp:transform"]);
    }
}

pub(super) fn xform_order<const COUNT: usize>(prim: &mut Prim, order: [&str; COUNT]) {
    prim.uniform(
        "xformOpOrder",
        "token[]",
        Value::Tokens(order.map(str::to_owned).to_vec()),
    );
}

#[derive(Clone, Copy, Default)]
struct MeshUse {
    rigid: bool,
    deforming: bool,
    excluded_collision: bool,
}

fn is_deforming(scene: &Scene, instance: &MeshInstance) -> bool {
    instance.skin.is_some() || !scene[instance.mesh].morph_targets.is_empty()
}

fn retains_instance(instance: &MeshInstance, write_physics: bool) -> bool {
    write_physics || instance.collision_role.is_visual()
}

fn warn_source_losses(
    scene: &Scene,
    write_physics: bool,
    ctx: &mut ExportContext<'_>,
) -> Result<Vec<MeshUse>, ExportError> {
    let mut meshes = vec![MeshUse::default(); scene.meshes.len()];
    for instance in &scene.mesh_instances {
        ctx.check_cancelled()?;
        let usage = &mut meshes[instance.mesh.index()];
        if !retains_instance(instance, write_physics) {
            usage.excluded_collision = true;
            continue;
        }
        if is_deforming(scene, instance) {
            usage.deforming = true;
        } else {
            usage.rigid = true;
        }
    }
    let mut cameras = vec![false; scene.cameras.len()];
    let mut lights = vec![false; scene.lights.len()];
    for node in &scene.nodes {
        ctx.check_cancelled()?;
        for &camera in &node.cameras {
            cameras[camera.index()] = true;
        }
        for &light in &node.lights {
            lights[light.index()] = true;
        }
    }
    for (unplaced, code, entity) in [
        (
            meshes
                .iter()
                .position(|usage| !usage.rigid && !usage.deforming && !usage.excluded_collision),
            "usd.unplaced_mesh",
            "mesh",
        ),
        (
            cameras.iter().position(|&placed| !placed),
            "usd.unplaced_camera",
            "camera",
        ),
        (
            lights.iter().position(|&placed| !placed),
            "usd.unplaced_light",
            "light",
        ),
    ] {
        if let Some(index) = unplaced {
            ctx.warn_loss(
                code,
                format!("OpenUSD export omits unreferenced {entity} definitions (starting at ID {index})"),
            )?;
        }
    }
    for (mesh, usage) in scene.meshes.iter().zip(&meshes) {
        if !usage.rigid && !usage.deforming {
            continue;
        }
        for primitive in &mesh.primitives {
            ctx.check_cancelled()?;
            if !geometry::supports(primitive) {
                ctx.warn_loss(
                    "usd.topology",
                    format!(
                        "the OpenUSD mesh profile omits {:?} topology",
                        primitive.topology
                    ),
                )?;
            } else if usage.deforming
                && !geometry::is_surface(primitive)
                && (!primitive.positions.is_empty()
                    || primitive.bounds.is_some()
                    || !primitive.metadata.is_empty())
            {
                ctx.warn_loss(
                    "usd.faceless_deformation",
                    "OpenUSD export omits primitives without faces from deforming meshes",
                )?;
            }
        }
    }
    Ok(meshes)
}

fn adapt<'a>(scene: &'a Scene, ctx: &mut ExportContext<'_>) -> Result<Cow<'a, Scene>, ExportError> {
    let source = scene.space;
    let target = SceneSpace {
        unit_scale_to_meters: source.unit_scale_to_meters.or(Some(1.0)),
        uv_origin: Some(UvOrigin::BottomLeft),
        ..if matches!(source.up_axis, Some(Axis::PosZ | Axis::NegZ)) {
            SceneSpace::BLENDER
        } else {
            SceneSpace::GLTF
        }
    };
    let spatial = !scene.nodes.is_empty() || !scene.meshes.is_empty();
    if spatial
        && (source.up_axis.is_none()
            || source.front_axis.is_none()
            || source.handedness.is_none()
            || source.unit_scale_to_meters.is_none()
            || !scene.meshes.is_empty() && source.front_face_winding.is_none())
        || source.uv_origin.is_none()
            && scene
                .meshes
                .iter()
                .flat_map(|mesh| &mesh.primitives)
                .any(|primitive| !primitive.texcoords.is_empty())
    {
        ctx.warn_loss("usd.unknown_space", "authored data lacks one or more coordinate conventions; using OpenUSD defaults for those conventions")?;
    }
    ctx.check_cancelled()?;
    let target_with_source_uvs = SceneSpace {
        uv_origin: source.uv_origin,
        ..target
    };
    if ConvertSpace::new(target_with_source_uvs)
        .is_identity(source)
        .map_err(|error| ExportError::invalid_data(error.to_string()))?
    {
        // Geometry and texture bindings project explicitly top-left UVs into USD space.
        return Ok(Cow::Borrowed(scene));
    }
    let mut adapted = scene.clone();
    for mesh in &mut adapted.meshes {
        ctx.check_cancelled()?;
        mesh.primitives.retain(geometry::supports);
    }
    let mut passes = PassContext::new().with_cancellation(ctx.cancellation().clone());
    ConvertSpace::new(target)
        .run(&mut adapted, &mut passes)
        .map_err(|error| {
            if matches!(error.kind(), PostProcessErrorKind::Cancelled) {
                ExportErrorKind::Cancelled.into()
            } else {
                ExportError::invalid_data(error.to_string())
            }
        })?;
    for diagnostic in passes.into_diagnostics() {
        ctx.warn_loss("usd.space_conversion", diagnostic.message)?;
    }
    adapted.validate().map_err(ExportErrorKind::Validation)?;
    Ok(Cow::Owned(adapted))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use baozi_core::{
        AttributeDomain, Image, ImageData, LogicalMesh, Material, Node, PbrMetallicRoughness,
        Primitive, Scene, SceneSpace, TexcoordChannel, TexcoordValues, Texture, TextureBinding,
        TextureRole, TopologyKind, UvOrigin, Vec2,
    };
    use baozi_postprocess::{ConvertSpace, PassContext, PostProcessPass as _};

    use baozi_export::{ExportErrorKind, ExportMode, ExportOptions};

    use super::adapt;
    use crate::tests::{exporter, with_context};

    fn textured_scene(space: SceneSpace) -> Scene {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
        let mut scene = Scene::new();
        scene.space = space;
        let image = scene.add_image(Image::new(ImageData::Encoded {
            bytes: PNG.into(),
            media_type: Some("image/png".into()),
            uri: None,
        }));
        let texture = scene.add_texture(Texture::new(image));
        let mut binding = TextureBinding::new(TextureRole::BaseColor, texture);
        binding.transform.offset = Vec2::new(0.25, -0.125);
        binding.transform.pivot = Vec2::new(0.125, 0.375);
        binding.transform.scale = Vec2::new(1.25, -0.75);
        binding.transform.rotation = std::f32::consts::FRAC_PI_3;
        let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness::default());
        material.bindings.push(binding);
        let material = scene.add_material(material);
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        primitive.material = Some(material);
        primitive.texcoords = vec![
            TexcoordChannel::new(
                AttributeDomain::Vertex,
                TexcoordValues::Vec2(vec![[1.25, -0.25], [-0.5, 1.125], [0.0, -0.0]]),
            ),
            TexcoordChannel::new(
                AttributeDomain::Corner,
                TexcoordValues::Vec3(vec![
                    [f32::MAX, -f32::MAX, 0.75],
                    [-0.0, 0.5, -0.5],
                    [0.25, f32::MAX, 0.0],
                ]),
            ),
        ];
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        let node = scene.add_root_node(Node::new());
        scene.add_mesh_instance(node, mesh).unwrap();
        scene
    }

    #[test]
    fn uv_only_adaptation_borrows_the_scene() {
        let options = ExportOptions::new().with_mode(ExportMode::Strict);
        with_context(&options, |ctx| {
            let mut scene = textured_scene(SceneSpace::GLTF);
            let adapted = adapt(&scene, ctx)?;
            assert!(matches!(adapted, Cow::Borrowed(source) if std::ptr::eq(source, &scene)));

            scene.space = SceneSpace::WGPU;
            let adapted = adapt(&scene, ctx)?;
            assert!(matches!(adapted, Cow::Owned(_)));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn texture_projection_matches_eager_space_conversion() {
        let target = SceneSpace {
            uv_origin: Some(UvOrigin::BottomLeft),
            ..SceneSpace::GLTF
        };
        for (space, mode) in [
            (SceneSpace::GLTF, ExportMode::Strict),
            (SceneSpace::WGPU, ExportMode::Strict),
            (SceneSpace::GLTF, ExportMode::Lenient),
        ] {
            let mut source = textured_scene(space);
            if mode == ExportMode::Lenient {
                source.meshes[0].primitives.push(Primitive::new(
                    TopologyKind::Triangles,
                    vec![[2.0_f32, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0]].into(),
                ));
            }
            let mut converted = source.clone();
            ConvertSpace::new(target)
                .run(&mut converted, &mut PassContext::default())
                .unwrap();
            let exporter = exporter().with_mode(mode);
            for name in ["texture.usda", "texture.usdc", "texture.usdz"] {
                let (projected, report) = exporter.export_to_memory(name, &source).unwrap();
                let (expected, reference) = exporter.export_to_memory(name, &converted).unwrap();
                assert_eq!(projected.primary, expected.primary, "{name} in {space:?}");
                assert_eq!(projected.sidecars, expected.sidecars);
                assert_eq!(
                    projected.sidecars.len(),
                    usize::from(!name.ends_with(".usdz"))
                );
                assert_eq!(report.diagnostics, reference.diagnostics);
            }
        }
    }

    #[test]
    fn unknown_uv_origin_preserves_coordinates_in_lenient_mode() {
        let mut scene = textured_scene(SceneSpace {
            uv_origin: None,
            ..SceneSpace::GLTF
        });
        let strict = exporter().with_mode(ExportMode::Strict);
        let error = strict.export_to_memory("unknown.usda", &scene).unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "usd.unknown_space",
                ..
            }
        ));
        let lenient = exporter().with_mode(ExportMode::Lenient);
        let (unknown, report) = lenient.export_to_memory("unknown.usda", &scene).unwrap();
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "usd.unknown_space");

        scene.space.uv_origin = Some(UvOrigin::BottomLeft);
        let (bottom_left, _) = strict.export_to_memory("unknown.usda", &scene).unwrap();
        assert_eq!(unknown.primary, bottom_left.primary);
    }
}
