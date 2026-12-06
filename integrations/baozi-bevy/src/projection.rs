use std::collections::HashMap;

use baozi::{
    AssetPath, ImportLimits, Scene as BaoziScene,
    eval::ScenePose,
    scene::{AuthoredTransform, MeshInstanceId, SkinId},
};
use bevy::{
    animation::{AnimatedBy, AnimationTargetId, graph::AnimationGraphHandle},
    asset::LoadContext,
    camera::visibility::NoFrustumCulling,
    math::{DMat3, DQuat, DVec3},
    mesh::{
        morph::{MeshMorphWeights, MorphWeights},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    pbr::MAX_JOINTS,
    prelude::*,
};

use crate::{
    BaoziLoadError, BaoziSceneReport, animation, labeled, material, mesh,
    report::ProjectionDiagnostics,
};

pub(crate) fn scene(
    mut source: BaoziScene,
    mut report: Option<BaoziSceneReport>,
    path: AssetPath,
    context: &mut LoadContext<'_>,
    limits: &ImportLimits,
) -> Result<WorldAsset, BaoziLoadError> {
    let mut warnings = ProjectionDiagnostics::new(
        report.as_mut().map(|report| &mut report.diagnostics),
        path,
        limits.max_diagnostics,
    );
    let mut world = World::new();
    let graph = Graph::spawn(&mut source, &mut world)?;
    let materials = material::project(&source, context, limits, &mut warnings)?;
    let meshes = mesh::MeshAssets::new(limits);
    add_instances(&mut source, &graph, &materials, &mut world, context, meshes)?;
    if let Some(animations) = animation::project(
        &source,
        &graph.targets,
        &graph.morph_targets,
        context,
        &mut warnings,
    )? {
        world.entity_mut(graph.root).insert((
            AnimationPlayer::default(),
            AnimationGraphHandle(animations.graph),
        ));
        if let Some(report) = &mut report {
            report.animations = animations.entries;
        }
    }
    materials.finish_images(source.images, &source.samplers, limits, context)?;
    if let Some(report) = report {
        labeled(context, "Report".into(), report);
    }
    Ok(WorldAsset::new(world))
}

struct Graph {
    root: Entity,
    entities: Vec<Entity>,
    orientations: Vec<i8>,
    targets: Vec<AnimationTargetId>,
    morph_targets: Vec<AnimationTargetId>,
}

impl Graph {
    fn spawn(source: &mut BaoziScene, world: &mut World) -> Result<Self, BaoziLoadError> {
        let paths = source.canonical_node_paths();
        let targets: Vec<_> = paths.iter().map(|path| target_id(path)).collect();
        let mut morph_targets = vec![target_id(""); source.mesh_instances.len()];
        let animated = !source.animations.is_empty();
        let root = world
            .spawn((
                Name::new("Baozi"),
                Transform::IDENTITY,
                Visibility::Inherited,
            ))
            .id();
        let mut entities = Vec::with_capacity(paths.len());
        let mut orientations = Vec::with_capacity(paths.len());
        for (index, node) in source.nodes.iter_mut().enumerate() {
            let transform = transform(node.transform).map_err(|reason| {
                BaoziLoadError::Projection(format!("node {}: {reason}", paths[index]))
            })?;
            orientations.push(determinant_sign(node.transform));
            let name = node.name.take().unwrap_or_else(|| paths[index].clone());
            let visibility = if node.visible {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            let mut entity = world.spawn((Name::new(name), transform, visibility));
            if animated {
                entity.insert((targets[index], AnimatedBy(root)));
            }
            entities.push(entity.id());
            for (slot, instance) in node.mesh_instances.iter().enumerate() {
                morph_targets[instance.index()] =
                    target_id(&format!("{}/#mesh-{slot}", paths[index]));
            }
        }
        for &id in &source.roots {
            world.entity_mut(entities[id.index()]).insert(ChildOf(root));
        }
        let mut pending = source.roots.clone();
        while let Some(parent) = pending.pop() {
            let sign = orientations[parent.index()];
            for &child in &source[parent].children {
                orientations[child.index()] *= sign;
                pending.push(child);
                world
                    .entity_mut(entities[child.index()])
                    .insert(ChildOf(entities[parent.index()]));
            }
        }
        Ok(Self {
            root,
            entities,
            orientations,
            targets,
            morph_targets,
        })
    }
}

fn target_id(key: &str) -> AnimationTargetId {
    [key].into_iter().collect()
}

fn add_instances(
    source: &mut BaoziScene,
    graph: &Graph,
    materials: &material::MaterialAssets,
    world: &mut World,
    context: &mut LoadContext<'_>,
    mut meshes: mesh::MeshAssets,
) -> Result<(), BaoziLoadError> {
    let mut skins = SkinAssets::default();
    let mut bindings = Vec::with_capacity(source.mesh_instances.len());
    let mut usage: Vec<_> = source.meshes.iter().map(mesh::Usage::new).collect();
    for (index, instance) in source.mesh_instances.iter().enumerate() {
        let Some(use_mesh) = usage.get_mut(instance.mesh.index()) else {
            return Err(BaoziLoadError::Projection(format!(
                "missing mesh for instance {index}"
            )));
        };
        let placements = instance
            .instance_transforms
            .as_deref()
            .unwrap_or(&[AuthoredTransform::IDENTITY]);
        if placements.is_empty() || source[instance.mesh].primitives.is_empty() {
            continue;
        }
        let skin = if let Some(skin) = instance.skin {
            if placements
                .iter()
                .any(|local| local.to_matrix() != baozi::Mat4::IDENTITY)
            {
                return Err(BaoziLoadError::Projection(format!(
                    "skinned instance {index} has a nonidentity batch placement"
                )));
            }
            Some(
                skins
                    .get(source, MeshInstanceId(index as u32), skin, graph, context)?
                    .clone(),
            )
        } else {
            None
        };
        let orientation = graph.orientations[instance.node.index()];
        let mirrored = placements
            .iter()
            .any(|&local| orientation * determinant_sign(local) < 0);
        use_mesh.record(skin.is_some(), mirrored);
        bindings.push((index, skin));
    }
    for (index, skin) in bindings {
        let instance = &source.mesh_instances[index];
        let logical = &mut source.meshes[instance.mesh.index()];
        let primitives = meshes.get(
            instance.mesh,
            logical,
            usage[instance.mesh.index()],
            skin.is_some(),
            &source.materials,
            context,
        )?;
        let placements = instance
            .instance_transforms
            .as_deref()
            .unwrap_or(&[AuthoredTransform::IDENTITY]);
        let weights = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&logical.default_morph_weights);
        let first_morphed = primitives.iter().find(|asset| asset.morphed);
        let parent = graph.entities[instance.node.index()];
        let orientation = graph.orientations[instance.node.index()];
        for (placement, &local) in placements.iter().enumerate() {
            let mirrored = orientation * determinant_sign(local) < 0;
            let local = transform(local).map_err(|reason| {
                BaoziLoadError::Projection(format!(
                    "instance {index} placement {placement}: {reason}"
                ))
            })?;
            let mut entity = world.spawn((local, Visibility::Inherited, ChildOf(parent)));
            if let Some(asset) = first_morphed {
                entity.insert(MorphWeights::new(
                    weights.to_vec(),
                    Some(asset.mesh(mirrored).clone()),
                )?);
                if !source.animations.is_empty() {
                    entity.insert((graph.morph_targets[index], AnimatedBy(graph.root)));
                }
            }
            let entity = entity.id();
            for asset in primitives {
                let mut drawable = world.spawn((
                    Mesh3d(asset.mesh(mirrored).clone()),
                    MeshMaterial3d(materials.get(asset.material).clone()),
                    Visibility::Inherited,
                    ChildOf(entity),
                ));
                if let Some(skin) = skin.as_ref().filter(|_| asset.skinned) {
                    drawable.insert((skin.clone(), NoFrustumCulling));
                }
                if asset.morphed {
                    drawable.insert((MeshMorphWeights::Reference(entity), NoFrustumCulling));
                }
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct SkinAssets {
    pose: Option<ScenePose>,
    palette: Vec<baozi::Mat4>,
    assets: HashMap<SkinId, SkinnedMesh>,
}

impl SkinAssets {
    fn get(
        &mut self,
        source: &BaoziScene,
        instance: MeshInstanceId,
        id: SkinId,
        graph: &Graph,
        context: &mut LoadContext<'_>,
    ) -> Result<&SkinnedMesh, BaoziLoadError> {
        if self.pose.is_none() {
            self.pose = Some(ScenePose::from_rest(source)?);
        }
        self.pose.as_ref().unwrap().skin_palette_for_instance(
            source,
            instance,
            &mut self.palette,
        )?;
        let skin = &source[id];
        if self.palette.len() != skin.joints.len() || skin.joints.len() > MAX_JOINTS {
            return Err(BaoziLoadError::Projection(format!(
                "skin {} has {} joints, Bevy supports at most {MAX_JOINTS}",
                id.index(),
                skin.joints.len()
            )));
        }
        Ok(self.assets.entry(id).or_insert_with(|| SkinnedMesh {
            inverse_bindposes: labeled(
                context,
                format!("Skin{}/InverseBindposes", id.index()),
                SkinnedMeshInverseBindposes::from(
                    skin.inverse_bind_matrices
                        .iter()
                        .map(|matrix| Mat4::from_cols_array_2d(&matrix.to_cols_array_2d()))
                        .collect::<Vec<_>>(),
                ),
            ),
            joints: skin
                .joints
                .iter()
                .map(|joint| graph.entities[joint.index()])
                .collect(),
        }))
    }
}

fn determinant_sign(local: AuthoredTransform) -> i8 {
    let determinant = match local {
        AuthoredTransform::Trs { scale, .. } => {
            scale.to_array().into_iter().map(f64::from).product()
        }
        _ => local.to_matrix().determinant3x3_f64(),
    };
    if determinant < 0.0 {
        -1
    } else if determinant > 0.0 {
        1
    } else {
        0
    }
}

fn transform(local: AuthoredTransform) -> Result<Transform, &'static str> {
    match local {
        AuthoredTransform::Trs {
            translation,
            rotation,
            scale,
        } => Ok(Transform {
            translation: Vec3::from_array(translation.to_array()),
            rotation: Quat::from_array(rotation.normalize_or_identity().to_array()),
            scale: Vec3::from_array(scale.to_array()),
        }),
        AuthoredTransform::Matrix(matrix) => decompose_matrix(matrix),
        _ => Err("unknown transform encoding"),
    }
}

fn decompose_matrix(matrix: baozi::Mat4) -> Result<Transform, &'static str> {
    const TOLERANCE: f64 = 16.0 * f32::EPSILON as f64;
    const NOT_TRS: &str = "affine matrix is not representable as Bevy TRS";

    if !matrix.is_finite() || !matrix.is_affine() {
        return Err("expected a finite affine matrix");
    }
    let columns = matrix.to_cols_array_2d();
    let [x, y, z, translation] =
        columns.map(|[x, y, z, _]| DVec3::new(f64::from(x), f64::from(y), f64::from(z)));
    let [mut sx, sy, sz] = [x.length(), y.length(), z.length()];
    if [sx, sy, sz].contains(&0.0) {
        return Err("a singular affine matrix cannot be decomposed into Bevy TRS");
    }
    let (mut x, y, z) = (x / sx, y / sy, z / sz);
    if [x.dot(y), x.dot(z), y.dot(z)]
        .into_iter()
        .any(|dot| dot.abs() > TOLERANCE)
    {
        return Err(NOT_TRS);
    }
    if x.cross(y).dot(z) < 0.0 {
        x = -x;
        sx = -sx;
    }
    let scale = Vec3::new(sx as f32, sy as f32, sz as f32);
    if !scale.is_finite() {
        return Err(NOT_TRS);
    }
    let y = (y - x * x.dot(y)).normalize();
    let rotation = DQuat::from_mat3(&DMat3::from_cols(x, y, x.cross(y)));
    let transform = Transform {
        translation: translation.as_vec3(),
        rotation: rotation.as_quat().normalize(),
        scale,
    };
    let same = columns
        .into_iter()
        .zip(transform.to_matrix().to_cols_array_2d())
        .all(|(expected, actual)| {
            let tolerance =
                TOLERANCE * f64::from(expected.into_iter().map(f32::abs).fold(0.0, f32::max));
            expected
                .into_iter()
                .zip(actual)
                .all(|(lhs, rhs)| (f64::from(lhs) - f64::from(rhs)).abs() <= tolerance)
        });
    if same { Ok(transform) } else { Err(NOT_TRS) }
}
