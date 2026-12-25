//! A bounded import, edit, and read workflow for OBJ, PLY, glTF, and GLB assets.

use std::{mem, sync::OnceLock};

use baozi::{
    CancellationToken, EvalError, ImportLimits, Importer, Pipeline, PostProcessFlags, Scene,
    SceneSpace,
    eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose, bake_frame},
    formats::{gltf::GltfImporter, obj::ObjImporter, ply::PlyImporter},
    postprocess::{
        GenerateNormals, NormalMode, NormalizeMode, NormalizeScene, OptimizeGraph, PassContext,
        PostProcessDiagnostic, PostProcessError, PostProcessErrorKind, RemoveRedundantMaterials,
        Triangulate,
    },
    scene::{AnimationClipId, AnimationTarget, Handedness, Material, Node, TopologyKind},
};

use crate::support::{assert_scene_reads, importer};

const HEADER_BYTES: usize = 4;
const MAX_ASSET_BYTES: usize = 8 * 1024;
const EDIT_LIMITS: ImportLimits = ImportLimits::new()
    .with_max_file_bytes(MAX_ASSET_BYTES as u64)
    .with_max_total_bytes(MAX_ASSET_BYTES as u64)
    .with_max_files(1)
    .with_max_asset_observation_bytes((2 * MAX_ASSET_BYTES) as u64)
    .with_max_vertices(128)
    .with_max_indices(512)
    .with_max_meshes(4)
    .with_max_nodes(64)
    .with_max_depth(4)
    .with_max_image_bytes(MAX_ASSET_BYTES as u64)
    .with_max_custom_properties(0)
    .with_max_custom_property_bytes(0)
    .with_max_diagnostics(16);
const STANDARD_SPACE: SceneSpace = SceneSpace {
    uv_origin: None,
    ..SceneSpace::WGPU
};
const REFLECTED_CENTIMETERS: SceneSpace = SceneSpace {
    handedness: Some(Handedness::LeftHanded),
    unit_scale_to_meters: Some(0.01),
    ..STANDARD_SPACE
};

pub type EditResult = Result<Vec<PostProcessDiagnostic>, PostProcessError>;

#[derive(Debug)]
pub struct LifecycleRun {
    pub scene: Scene,
    pub triangulation: Option<EditResult>,
    pub normals: Option<EditResult>,
    pub preparation: Option<EditResult>,
    pub conversion: Option<EditResult>,
    pub normalization: Option<EditResult>,
    pub baking: Option<Result<(), EvalError>>,
}

pub fn run(data: &[u8]) -> Option<LifecycleRun> {
    let (&[selection, operations, policy, cancel], data) =
        data.split_first_chunk::<HEADER_BYTES>()?;
    if data.len() > MAX_ASSET_BYTES {
        return None;
    }
    static GLTF: OnceLock<Importer> = OnceLock::new();
    static OBJ: OnceLock<Importer> = OnceLock::new();
    static PLY: OnceLock<Importer> = OnceLock::new();
    let (importer, name) = if selection & 0x80 != 0 {
        let name = if data.starts_with(b"glTF") {
            "lifecycle.glb"
        } else {
            "lifecycle.gltf"
        };
        (
            GLTF.get_or_init(|| importer(GltfImporter::default(), EDIT_LIMITS)),
            name,
        )
    } else if selection & 1 == 0 {
        (
            OBJ.get_or_init(|| importer(ObjImporter, EDIT_LIMITS)),
            "lifecycle.obj",
        )
    } else {
        (
            PLY.get_or_init(|| importer(PlyImporter, EDIT_LIMITS)),
            "lifecycle.ply",
        )
    };
    let mut scene = importer.read_bytes(name, data).ok()?.scene;
    let primitive_count = scene
        .meshes
        .iter()
        .map(|mesh| mesh.primitives.len())
        .sum::<usize>();
    if primitive_count > 8 || !fits_edit_budget(&scene) {
        return None;
    }
    assert_scene_reads(&scene);
    assert_evaluation(&scene);

    if operations & 0x90 == 0x10 && scene.vrm.is_some() {
        exercise_vrm_remap(&mut scene, policy);
    }

    if operations & 0x80 != 0 {
        let pipeline = flagged_pipeline(selection, operations, policy, cancel);
        let cancelled = policy & 0x80 != 0 && cancel % 4 == 1;
        let result = edit(&mut scene, pipeline, None, None, cancelled);
        return Some(LifecycleRun {
            scene,
            triangulation: None,
            normals: None,
            preparation: Some(result),
            conversion: None,
            normalization: None,
            baking: None,
        });
    }

    let ordinal = usize::from((selection & 0x7f) >> 1) % primitive_count.max(1);
    let selected = scene
        .meshes
        .iter()
        .enumerate()
        .flat_map(|(mesh, value)| {
            (0..value.primitives.len()).map(move |primitive| (mesh, primitive))
        })
        .nth(ordinal);
    let cancel = cancel % 4;
    let mut normals_pass = if policy & 1 == 0 {
        GenerateNormals::default()
    } else {
        GenerateNormals::new(NormalMode::Flat)
    };
    normals_pass.overwrite = policy & 2 != 0;

    let mut preparation = None;
    let mut triangulation = None;
    let mut normals = None;
    if operations & 8 != 0 {
        let pipeline = Pipeline::new().with(Triangulate).with(normals_pass);
        preparation = Some(edit(
            &mut scene,
            pipeline,
            None,
            None,
            matches!(cancel, 1 | 2),
        ));
    } else if let Some((mesh, primitive)) = selected {
        let topology = scene.meshes[mesh].primitives[primitive].topology;
        if operations & 1 != 0
            && matches!(
                topology,
                TopologyKind::Triangles
                    | TopologyKind::Polygons
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan
            )
        {
            triangulation = Some(edit(
                &mut scene,
                Pipeline::new().with(Triangulate),
                selected,
                None,
                cancel == 1,
            ));
        }
        if operations & 2 != 0
            && scene.meshes[mesh].primitives[primitive].topology == TopologyKind::Triangles
        {
            normals = Some(edit(
                &mut scene,
                Pipeline::new().with(normals_pass),
                selected,
                None,
                cancel == 2,
            ));
        }
    }

    let mut conversion = None;
    if operations & 4 != 0 {
        let target = if policy & 4 == 0 {
            STANDARD_SPACE
        } else {
            REFLECTED_CENTIMETERS
        };
        let source = (policy & 8 == 0).then_some(SceneSpace {
            uv_origin: scene.space.uv_origin,
            ..STANDARD_SPACE
        });
        conversion = Some(edit(
            &mut scene,
            Pipeline::new().with_target_space(target),
            None,
            source,
            cancel == 3,
        ));
    }

    let normalization = (operations & 0x20 != 0 && fits_placement_budget(&scene)).then(|| {
        let pass = if policy & 0x10 == 0 {
            NormalizeScene::unit_box()
        } else {
            NormalizeScene::ground().with_target_extent(1.0)
        };
        let pass = if policy & 0x20 == 0 {
            pass
        } else {
            pass.with_mode(NormalizeMode::BakeGeometry)
        };
        edit(
            &mut scene,
            Pipeline::new().with_normalization(pass),
            None,
            None,
            cancel == 1,
        )
    });
    let baking = if operations & 0x40 != 0 && fits_placement_budget(&scene) {
        scene
            .animations
            .first()
            .map(|clip| clip.duration * 0.37)
            .map(|time| {
                let baked = bake_frame(&scene, AnimationClipId::new(0), time)?;
                assert!(baked.animations.is_empty());
                assert!(baked.skins.is_empty());
                baked.validate().expect("a baked scene must stay valid");
                assert_scene_reads(&baked);
                scene = baked;
                Ok(())
            })
    } else {
        None
    };
    Some(LifecycleRun {
        scene,
        triangulation,
        normals,
        preparation,
        conversion,
        normalization,
        baking,
    })
}

fn exercise_vrm_remap(scene: &mut Scene, policy: u8) {
    if scene
        .animations
        .iter()
        .flat_map(|clip| &clip.channels)
        .any(|channel| matches!(channel.target, AnimationTarget::Pointer(_)))
    {
        return;
    }
    let mut combined = Scene {
        space: scene.space,
        ..Scene::default()
    };
    combined.add_root_node(Node::new());
    combined.materials.push(Material::default());
    let map = combined
        .append_cloned(scene)
        .expect("valid typed VRM must append");
    let hips = scene.vrm.as_deref().and_then(|vrm| vrm.human_bone("hips"));
    assert_eq!(
        combined
            .vrm
            .as_deref()
            .and_then(|vrm| vrm.human_bone("hips")),
        hips.map(|id| map[id]),
    );
    if let Some((root, _)) = scene
        .nodes_iter()
        .nth(usize::from(policy) % scene.nodes.len().max(1))
    {
        let extracted = combined
            .extract_subtree(map[root])
            .expect("valid typed VRM must extract");
        assert_eq!(
            extracted,
            combined
                .clone()
                .into_subtree(map[root])
                .expect("owned typed VRM must extract"),
        );
        assert_scene_reads(&extracted);
    }
    let _ = edit(
        &mut combined,
        Pipeline::new()
            .with(OptimizeGraph::default())
            .with(RemoveRedundantMaterials::default()),
        None,
        None,
        false,
    );
    *scene = combined;
}

fn flagged_pipeline(selection: u8, operations: u8, policy: u8, control: u8) -> Pipeline {
    let max_mesh_vertices = 3 + usize::from((control >> 2) & 7);
    let max_bone_weights = 1 + usize::from((control >> 5) & 3);
    let max_bones = 1 + usize::from((control >> 2) & 7);
    if policy & 0x80 == 0 {
        let flags = direct_flags(selection, operations, policy, control);
        let mut pipeline = Pipeline::from_flags(flags);
        if flags.contains(PostProcessFlags::SPLIT_LARGE_MESHES) {
            pipeline = pipeline.with_max_mesh_vertices(max_mesh_vertices);
        }
        if flags.contains(PostProcessFlags::LIMIT_BONE_WEIGHTS) {
            pipeline = pipeline.with_max_bone_weights(max_bone_weights);
        }
        if flags.contains(PostProcessFlags::SPLIT_BY_BONE_COUNT) {
            pipeline = pipeline.with_max_bones(max_bones);
        }
        if flags.contains(PostProcessFlags::SIMPLIFY_MESH) {
            let ratio = 0.25 * f32::from(1 + ((selection >> 4) & 3));
            pipeline = pipeline.with_simplify_ratio(ratio);
        }
        return pipeline;
    }
    let pipeline = match operations & 3 {
        0 => Pipeline::realtime_fast(),
        1 => Pipeline::realtime_quality().with_max_bone_weights(max_bone_weights),
        preset => {
            let mut pipeline = Pipeline::max_quality()
                .with_max_bone_weights(max_bone_weights)
                .with_max_mesh_vertices(max_mesh_vertices);
            if control & 0x80 != 0 {
                pipeline = pipeline.with_max_bones(max_bones);
            }
            if preset == 3 {
                pipeline.with_normal_angle(f32::from(policy & 7) * (std::f32::consts::PI / 7.0))
            } else {
                pipeline
            }
        }
    };
    match (policy >> 3) & 7 {
        1 => pipeline.for_wgpu(),
        2 => pipeline.for_vulkan(),
        3 => pipeline.for_opengl(),
        4 => pipeline.for_directx(),
        5 => pipeline.for_unity(),
        6 => pipeline.for_unreal(),
        7 => pipeline.for_blender(),
        _ => pipeline,
    }
}

fn direct_flags(selection: u8, operations: u8, policy: u8, control: u8) -> PostProcessFlags {
    let mask = u32::from(operations & 0x7f)
        | (u32::from(policy & 0x7f) << 7)
        | (u32::from(control >> 3) << 14)
        | (u32::from((selection >> 1) & 0x1f) << 19)
        | (u32::from(control & 0x07) << 24)
        | (u32::from((selection >> 6) & 1) << 27);
    PostProcessFlags::from_bits_truncate(mask)
}

fn fits_edit_budget(scene: &Scene) -> bool {
    let mut faces = 0;
    let mut streams = 0;
    let mut custom_scalars = 0;
    for p in scene.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        let morph_streams = p.morph_deltas.iter().map(|delta| {
            usize::from(delta.positions.is_some())
                + usize::from(delta.normals.is_some())
                + usize::from(delta.tangents.is_some())
        });
        let primitive_streams = 1
            + usize::from(p.normals.is_some())
            + usize::from(p.tangents.is_some())
            + usize::from(p.bitangents.is_some())
            + usize::from(p.influences.is_some())
            + p.texcoords.len()
            + p.colors.len()
            + p.custom_attributes.len()
            + morph_streams.sum::<usize>();
        if primitive_streams > 16 {
            return false;
        }
        faces += p.face_count();
        streams += primitive_streams;
        custom_scalars += p
            .custom_attributes
            .iter()
            .map(|attribute| attribute.data.len())
            .sum::<usize>();
    }
    faces <= 64 && streams <= 64 && custom_scalars <= 8_192
}

fn fits_placement_budget(scene: &Scene) -> bool {
    let (mut placements, mut vertices, mut corners) = (0usize, 0usize, 0usize);
    for instance in &scene.mesh_instances {
        let copies = instance.instance_transforms.as_ref().map_or(1, Vec::len);
        placements = placements.saturating_add(copies);
        for primitive in &scene[instance.mesh].primitives {
            vertices = vertices.saturating_add(copies.saturating_mul(primitive.positions.len()));
            corners = corners.saturating_add(copies.saturating_mul(primitive.corner_count()));
        }
        if placements > 32 || vertices > 1024 || corners > 4096 {
            return false;
        }
    }
    true
}

fn assert_evaluation(scene: &Scene) {
    let evaluator = SceneEvaluator::new();
    let mut pose = ScenePose::default();
    let result = if let Some(clip) = scene.animations.first() {
        evaluator.evaluate_clip(
            scene,
            AnimationClipId::new(0),
            clip.duration * 0.37,
            &mut pose,
        )
    } else {
        evaluator.evaluate_rest(scene, &mut pose)
    };
    if result.is_err() {
        return;
    }
    assert_eq!(pose.worlds().len(), scene.nodes.len());
    assert!(pose.worlds().iter().all(|world| world.is_finite()));
    let mut out = EvaluatedPrimitive::default();
    for (id, instance) in scene.mesh_instances_iter().take(4) {
        if let Some(primitive) = scene[instance.mesh].primitives.first()
            && evaluator
                .deform_primitive(scene, &pose, id, 0, &mut out)
                .is_ok()
        {
            assert_eq!(out.positions.len(), primitive.positions.len());
            assert!(
                out.positions
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            );
        }
    }
}

fn edit(
    scene: &mut Scene,
    pipeline: Pipeline,
    selected: Option<(usize, usize)>,
    source_space: Option<SceneSpace>,
    cancelled: bool,
) -> EditResult {
    // A pass may leave partial edits on failure. Publish only the successful bounded copy.
    let mut candidate = scene.clone();
    if let Some(space) = source_space {
        candidate.space = space;
    }
    let token = CancellationToken::new();
    if cancelled {
        token.cancel();
    }
    let before_cancel = cancelled.then(|| candidate.clone());
    let mut context = PassContext::new()
        .with_cancellation(token.clone())
        .with_max_diagnostics(EDIT_LIMITS.max_diagnostics);
    let result = if let Some((mesh, primitive)) = selected {
        edit_primitive(&mut candidate, mesh, primitive, &pipeline, &mut context)
    } else {
        pipeline.run_with(&mut candidate, &mut context)
    };
    if let Some(before) = before_cancel {
        let error = result
            .as_ref()
            .expect_err("a pre-cancelled pipeline must reject");
        assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
        assert_eq!(
            candidate, before,
            "pre-cancellation must leave the input intact"
        );
    }
    if let Err(error) = &result
        && matches!(error.kind(), PostProcessErrorKind::Validation(_))
    {
        panic!("bounded pipeline output must stay valid: {error}");
    }
    result?;
    candidate
        .validate()
        .expect("bounded pipeline output must stay valid");
    assert_scene_reads(&candidate);
    assert_evaluation(&candidate);
    *scene = candidate;
    Ok(context.into_diagnostics())
}

fn edit_primitive(
    scene: &mut Scene,
    mesh: usize,
    primitive: usize,
    pipeline: &Pipeline,
    context: &mut PassContext<'_>,
) -> Result<(), PostProcessError> {
    // Keep arena references valid while a whole-scene pass sees only the selected primitive.
    let mut parked: Vec<_> = scene
        .meshes
        .iter_mut()
        .map(|mesh| mem::take(&mut mesh.primitives))
        .collect();
    let slot = &mut parked[mesh][primitive];
    scene.meshes[mesh].primitives.push(mem::take(slot));
    let result = pipeline.run_with(scene, context);
    *slot = scene.meshes[mesh]
        .primitives
        .pop()
        .expect("geometry passes preserve the primitive slot");
    for (mesh, primitives) in scene.meshes.iter_mut().zip(parked) {
        mesh.primitives = primitives;
    }
    result
}

#[cfg(test)]
mod tests {
    use baozi::postprocess::PostProcessPass;

    use super::{
        PassContext, Pipeline, PostProcessError, PostProcessFlags, Scene, direct_flags, edit,
    };

    struct InvalidateSpace;

    impl PostProcessPass for InvalidateSpace {
        fn name(&self) -> &'static str {
            "invalidate_space"
        }

        fn run(&self, scene: &mut Scene, _: &mut PassContext<'_>) -> Result<(), PostProcessError> {
            scene.space.unit_scale_to_meters = Some(0.0);
            Ok(())
        }
    }

    #[test]
    #[should_panic(expected = "bounded pipeline output must stay valid")]
    fn pipeline_validation_error_panics_instead_of_being_returned() {
        let mut scene = Scene::default();
        scene.validate().unwrap();
        let pipeline = Pipeline::new().with(InvalidateSpace);
        let _ = edit(&mut scene, pipeline, None, None, false);
    }

    #[test]
    fn each_builtin_pass_has_a_distinct_direct_flag_bit() {
        let mut observed = PostProcessFlags::empty();
        for (byte, bits) in [7u8, 7, 8, 6].into_iter().enumerate() {
            for bit in 0..bits {
                let value = 1 << bit;
                let (selection, operations, policy, control) = match byte {
                    0 => (0, value, 0, 0),
                    1 => (0, 0, value, 0),
                    2 => (0, 0, 0, value),
                    _ => (value << 1, 0, 0, 0),
                };
                let flags = direct_flags(selection, operations, policy, control);
                assert!(flags.bits().is_power_of_two() && !observed.intersects(flags));
                observed.insert(flags);
            }
        }
        assert_eq!(observed, PostProcessFlags::all());
    }
}
