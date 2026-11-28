#[path = "assets/export_corpus.rs"]
mod export_corpus;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use baozi::{
    AssetPath, FsAssetIo, Importer,
    scene::{
        AnimationClip, AnimationInterpolation, AttributeDomain, AuthoredTransform,
        ColorInterpretation, ImageData, LogicalMesh, MeshId, MeshInstance, MeshInstanceId,
        MetadataValue, Node, NodeId, Primitive, Quat, Scene, SceneSpace, Skin, TangentBasis,
        TextureRole, TopologyKind, Vec3,
    },
};
use baozi_asset_consumer::{evaluate, load_for_render, prepare_for_render};
use serde_json::{Value, json};

const MODELS: &[&str] = &[
    "BoxTextured",
    "BoxInterleaved",
    "SimpleMeshes",
    "SimpleSkin",
    "RiggedSimple",
    "AnimatedMorphCube",
    "MorphPrimitivesTest",
    "CesiumMan",
];

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn sample(model: &str) -> PathBuf {
    fixtures()
        .join("upstream/Models")
        .join(model)
        .join("glTF")
        .join(format!("{model}.gltf"))
}

fn import(root: &Path, path: &str) -> Scene {
    Importer::default()
        .read_asset(&FsAssetIo::new(root), &AssetPath::new(path).unwrap())
        .unwrap_or_else(|error| panic!("{path}: {error}"))
        .scene
}

fn count(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

fn workload_expectations() -> Value {
    serde_json::from_str(include_str!("../fixtures/workload-expectations.json")).unwrap()
}

fn workload<'a>(manifest: &'a Value, id: &str) -> &'a Value {
    manifest["families"]
        .as_array()
        .unwrap()
        .iter()
        .find(|family| family["id"] == id)
        .unwrap_or_else(|| panic!("missing workload {id}"))
}

fn assert_counts(scene: &Scene, expected: &Value, asset: &str) {
    for (key, actual) in [
        ("nodes", scene.nodes.len()),
        ("meshes", scene.meshes.len()),
        (
            "primitives",
            scene.meshes.iter().map(|mesh| mesh.primitives.len()).sum(),
        ),
        ("mesh_instances", scene.mesh_instances.len()),
        ("skins", scene.skins.len()),
        ("animations", scene.animations.len()),
        ("materials", scene.materials.len()),
        ("images", scene.images.len()),
    ] {
        assert_eq!(expected[key], actual, "{asset}: {key}");
    }
}

fn assert_instances(scene: &Scene, expected: &Value, asset: &str) {
    let expected = expected.as_array().unwrap();
    assert_eq!(scene.mesh_instances.len(), expected.len(), "{asset}");
    for (instance, fact) in scene.mesh_instances.iter().zip(expected) {
        assert_eq!(fact["node"], instance.node.index(), "{asset}");
        assert_eq!(fact["mesh"], instance.mesh.index(), "{asset}");
        assert_eq!(
            fact["skin"],
            json!(instance.skin.map(|skin| skin.index())),
            "{asset}"
        );
        if let Some(translation) = fact.get("translation") {
            assert_eq!(
                &json!(scene[instance.node].transform.to_matrix().columns[3][..3]),
                translation,
                "{asset}"
            );
        }
    }
}

fn assert_source_primitive(primitive: &Primitive, expected: &Value, asset: &str) {
    assert_eq!(expected["mode"], 4, "{asset}");
    assert_eq!(primitive.topology, TopologyKind::Triangles, "{asset}");
    let positions = primitive.positions.as_f32().unwrap();
    assert_eq!(expected["vertex_count"], positions.len(), "{asset}");
    assert_eq!(
        expected["index_count"],
        primitive.indices.as_ref().unwrap().len(),
        "{asset}"
    );
    for (axis, (low, high)) in expected["position_min"]
        .as_array()
        .unwrap()
        .iter()
        .zip(expected["position_max"].as_array().unwrap())
        .enumerate()
    {
        let (min, max) = positions
            .iter()
            .map(|position| f64::from(position[axis]))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), lane| {
                (min.min(lane), max.max(lane))
            });
        assert_close(min, low.as_f64().unwrap(), asset);
        assert_close(max, high.as_f64().unwrap(), asset);
    }
}

fn assert_close(actual: f64, expected: f64, asset: &str) {
    assert!(
        (actual - expected).abs() <= 1.0e-7 * expected.abs().max(1.0),
        "{asset}: actual {actual}, expected {expected}"
    );
}

fn assert_skin(skin: &Skin, expected: &Value, asset: &str) {
    assert_eq!(
        expected["joints"],
        json!(
            skin.joints
                .iter()
                .map(|node| node.index())
                .collect::<Vec<_>>()
        ),
        "{asset}"
    );
    assert_eq!(
        expected["skeleton"],
        json!(skin.skeleton.map(|node| node.index())),
        "{asset}"
    );
    assert_eq!(
        skin.inverse_bind_matrices.len(),
        skin.joints.len(),
        "{asset}"
    );
    if let Some(samples) = expected
        .get("inverse_bind_matrices")
        .or_else(|| expected.get("inverse_bind_samples"))
    {
        for sample in samples.as_array().unwrap() {
            let matrix = skin.inverse_bind_matrices[count(&sample["joint_index"])];
            let values: [f32; 16] =
                serde_json::from_value(sample["values_column_major"].clone()).unwrap();
            assert_eq!(matrix.columns.as_flattened(), &values, "{asset}");
        }
    }
}

fn assert_clip(clip: &AnimationClip, expected: &Value, key_count: &str, asset: &str) {
    assert_eq!(expected["channel_count"], clip.channels.len(), "{asset}");
    let start = expected["time_min"].as_f64().unwrap();
    let end = expected["time_max"].as_f64().unwrap();
    assert_close(clip.duration, end, asset);
    let times = expected
        .get("input_times")
        .map(|times| serde_json::from_value::<Vec<f32>>(times.clone()).unwrap());
    for channel in &clip.channels {
        assert_eq!(
            channel.interpolation,
            AnimationInterpolation::Linear,
            "{asset}"
        );
        assert_eq!(expected[key_count], channel.timestamps.len(), "{asset}");
        assert_close(channel.timestamps[0], start, asset);
        assert_close(*channel.timestamps.last().unwrap(), end, asset);
        if let Some(times) = &times {
            assert!(
                channel
                    .timestamps
                    .iter()
                    .copied()
                    .eq(times.iter().copied().map(f64::from)),
                "{asset}: authored timestamps"
            );
        }
    }
}

#[test]
fn pinned_samples_match_independently_recorded_source_facts() {
    let manifest: Value =
        serde_json::from_str(include_str!("../fixtures/expectations.json")).unwrap();
    let entries = manifest["fixtures"].as_array().unwrap();
    assert_eq!(entries.len(), MODELS.len() - 1);
    for fixture in entries {
        let asset = fixture["id"].as_str().unwrap();
        assert_eq!(fixture["expected_outcome"], "success", "{asset}");
        let scene = import(&fixtures(), fixture["path"].as_str().unwrap());
        assert_eq!(scene.space, SceneSpace::GLTF, "{asset}");
        let counts = &fixture["counts"];
        assert_counts(&scene, counts, asset);
        assert_instances(&scene, &fixture["mesh_instances"], asset);
        assert_eq!(
            counts["morph_targets"],
            scene
                .meshes
                .iter()
                .map(|mesh| mesh.morph_targets.len())
                .sum::<usize>(),
            "{asset}"
        );
        for fact in fixture["primitives"].as_array().unwrap() {
            let primitive =
                &scene.meshes[count(&fact["mesh"])].primitives[count(&fact["primitive"])];
            assert_source_primitive(primitive, fact, asset);
            assert_eq!(
                fact["morph_target_count"],
                primitive.morph_deltas.len(),
                "{asset}"
            );
            let attributes = fact["attributes"].as_array().unwrap();
            for (name, present) in [
                ("NORMAL", primitive.normals.is_some()),
                ("TANGENT", primitive.tangents.is_some()),
                ("TEXCOORD_0", !primitive.texcoords.is_empty()),
                ("JOINTS_0", primitive.influences.is_some()),
            ] {
                assert_eq!(
                    present,
                    attributes.iter().any(|attr| attr == name),
                    "{asset}: {name}"
                );
            }
        }
        for fact in fixture["skins"].as_array().into_iter().flatten() {
            assert_skin(&scene.skins[count(&fact["skin"])], fact, asset);
        }
        for fact in fixture["animations"].as_array().into_iter().flatten() {
            assert_clip(
                &scene.animations[count(&fact["animation"])],
                fact,
                "keyframe_count",
                asset,
            );
        }
        for fact in fixture["mesh_default_morph_weights"]
            .as_array()
            .into_iter()
            .flatten()
        {
            assert_eq!(
                fact["weights"],
                json!(scene.meshes[count(&fact["mesh"])].default_morph_weights),
                "{asset}"
            );
        }
        let metadata = fixture["source_metadata"].as_array().into_iter().flatten();
        assert_eq!(
            scene.metadata.contains_key("asset.extras"),
            metadata.clone().next().is_some(),
            "{asset}"
        );
        for fact in metadata {
            assert_eq!(fact["owner"], "scene", "{asset}");
            assert_eq!(fact["value_type"], "Map", "{asset}");
            assert_eq!(fact["key"], "asset.extras", "{asset}");
            let entries = fact["decoded_json"].as_object().unwrap();
            let expected = MetadataValue::Map(
                entries
                    .iter()
                    .map(|(key, value)| {
                        (
                            key.clone(),
                            MetadataValue::String(value.as_str().unwrap().into()),
                        )
                    })
                    .collect(),
            );
            assert_eq!(
                scene.metadata.get(fact["key"].as_str().unwrap()),
                Some(&expected),
                "{asset}"
            );
        }
    }
}

#[test]
fn all_khronos_samples_load_and_prepare_with_default_import_settings() {
    for &model in MODELS {
        let scene =
            load_for_render(sample(model)).unwrap_or_else(|error| panic!("{model}: {error}"));
        assert_eq!(scene.space, SceneSpace::WGPU, "{model}");
        assert!(!scene.mesh_instances.is_empty(), "{model}");
        let draws = evaluate(&scene, None, 0.0)
            .unwrap_or_else(|error| panic!("{model}: {error}"))
            .draws;
        assert!(!draws.is_empty(), "{model}");
        for draw in draws {
            let p = &scene[scene[draw.instance].mesh].primitives[draw.primitive];
            assert!(p.indices.is_some(), "{model}");
            assert_eq!(draw.positions.len(), p.positions.len(), "{model}");
            if let Some(n) = &p.normals {
                assert_eq!(n.domain, AttributeDomain::Vertex, "{model}");
            }
            if let Some(t) = &p.tangents {
                assert_eq!(t.domain, AttributeDomain::Vertex, "{model}");
            }
            if model == "BoxTextured" {
                assert_eq!(
                    p.tangents.as_ref().unwrap().basis,
                    TangentBasis::MikkTSpaceUv(0)
                );
                assert!(!scene.images.is_empty());
            }
        }
    }
}

#[test]
fn evaluates_one_draw_per_node_local_placement() {
    let translated = |x| AuthoredTransform::Trs {
        translation: [x, 0.0, 0.0].into(),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    let mut scene = Scene {
        roots: vec![NodeId(0)],
        nodes: vec![{
            let mut node = Node::new();
            node.transform = AuthoredTransform::Trs {
                translation: Vec3::ZERO,
                rotation: Quat::IDENTITY,
                scale: [2.0, 1.0, 1.0].into(),
            };
            node.mesh_instances = vec![MeshInstanceId(0)];
            node
        }],
        meshes: vec![LogicalMesh::new(vec![Primitive::new(
            TopologyKind::Points,
            vec![[1.0f32, 0.0, 0.0]].into(),
        )])],
        mesh_instances: vec![{
            let mut instance = MeshInstance::new(MeshId(0), NodeId(0));
            instance.skin = None;
            instance.morph_weights = None;
            instance.instance_transforms = Some(vec![translated(2.0), translated(-3.0)]);
            instance.metadata = Default::default();
            instance
        }],
        ..Default::default()
    };
    let evaluate_positions = |scene: &Scene| {
        evaluate(scene, None, 0.0)
            .unwrap()
            .draws
            .into_iter()
            .map(|draw| draw.positions[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        evaluate_positions(&scene),
        [[6.0, 0.0, 0.0], [-4.0, 0.0, 0.0]]
    );
    scene.mesh_instances[0].instance_transforms = Some(Vec::new());
    assert!(evaluate_positions(&scene).is_empty());
    scene.mesh_instances[0].instance_transforms = None;
    assert_eq!(evaluate_positions(&scene), [[2.0, 0.0, 0.0]]);
}

#[test]
fn real_skin_and_morph_animations_change_evaluated_world_positions() {
    for model in [
        "SimpleSkin",
        "RiggedSimple",
        "AnimatedMorphCube",
        "CesiumMan",
    ] {
        let scene = load_for_render(sample(model)).unwrap();
        let clip = &scene.animations[0];
        let start = clip.channels[0].timestamps[0];
        let span = clip.duration - start;
        let pose = evaluate(&scene, Some(0), start).unwrap();
        assert!(!pose.draws.is_empty(), "{model}");
        let changed = [0.25, 0.5, 0.75].into_iter().any(|fraction| {
            let time = start + span * fraction;
            evaluate(&scene, Some(0), time)
                .unwrap()
                .draws
                .iter()
                .zip(&pose.draws)
                .any(|(before, after)| {
                    before
                        .positions
                        .iter()
                        .flatten()
                        .zip(after.positions.iter().flatten())
                        .any(|(before, after)| (before - after).abs() > 1.0e-4)
                })
        });
        assert!(changed, "{model}");
    }
}

#[cfg(feature = "allocation-metrics")]
#[test]
fn a_warmed_pose_and_draw_reuse_their_allocations_across_frames() {
    use baozi::eval::{EvaluatedPrimitive, SceneEvaluator, ScenePose};
    use baozi::scene::AnimationClipId;

    for model in ["CesiumMan", "AnimatedMorphCube"] {
        let scene = load_for_render(sample(model)).unwrap();
        let evaluator = SceneEvaluator::new();
        let clip = AnimationClipId::new(0);
        let duration = scene[clip].duration;
        let instance = MeshInstanceId::new(0);
        let mut pose = ScenePose::from_rest(&scene).unwrap();
        let mut out = EvaluatedPrimitive::default();
        evaluator
            .deform_primitive(&scene, &pose, instance, 0, &mut out)
            .unwrap();

        let measured = allocation_counter::measure(|| {
            for frame in 0..16 {
                evaluator
                    .evaluate_clip(&scene, clip, duration * f64::from(frame) / 16.0, &mut pose)
                    .unwrap();
                evaluator
                    .deform_primitive(&scene, &pose, instance, 0, &mut out)
                    .unwrap();
            }
        });
        assert_eq!(measured.count_total, 0, "{model}: {measured:?}");
    }
}

#[test]
fn cesium_man_matches_recorded_source_and_prepared_workload() {
    let manifest = workload_expectations();
    let facts = workload(&manifest, "cesium-man");
    let asset = facts["path"].as_str().unwrap();
    let mut scene = import(&fixtures(), asset);
    assert_counts(&scene, &facts["counts"], asset);
    assert_instances(&scene, &facts["mesh_instances"], asset);
    let primitive = &scene.meshes[0].primitives[0];
    assert_source_primitive(primitive, &facts["primitive"], asset);
    let prefix: Vec<u32> =
        serde_json::from_value(facts["primitive"]["first_source_indices"].clone()).unwrap();
    assert!(
        primitive.indices.as_ref().unwrap().starts_with(&prefix),
        "{asset}"
    );
    let influences = primitive.influences.as_ref().unwrap();
    assert_eq!(
        facts["influences"]["active_slots"],
        influences
            .weights
            .iter()
            .filter(|weight| **weight > 0.0)
            .count()
    );
    for fact in facts["influences"]["samples"].as_array().unwrap() {
        let (joints, weights) = influences.row(count(&fact["vertex"])).unwrap();
        assert_eq!(fact["joints"], json!(joints));
        let expected: Vec<f32> = serde_json::from_value(fact["weights"].clone()).unwrap();
        assert_eq!(weights, expected);
    }
    assert_skin(&scene.skins[0], &facts["skin"], asset);
    assert_clip(
        &scene.animations[0],
        &facts["animation"],
        "keys_per_channel",
        asset,
    );

    let source_positions = primitive.positions.as_f32().unwrap();
    let prepared_corners: Vec<_> = primitive
        .indices
        .as_ref()
        .unwrap()
        .iter()
        .map(|&index| {
            let [x, y, z] = source_positions[index as usize];
            [-x, y, -z]
        })
        .collect();
    prepare_for_render(&mut scene).unwrap();
    let expected = &facts["expected"];
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(expected["draw_indices"], primitive.corner_count());
    assert!(
        (0..primitive.corner_count())
            .map(|corner| primitive.positions.get_f32(primitive.vertex_index(corner)))
            .eq(prepared_corners),
        "{asset}: prepared triangle corners"
    );
    let bounds: [[f32; 3]; 2] =
        serde_json::from_value(expected["mesh_local_bounds"].clone()).unwrap();
    assert_eq!(<[[f32; 3]; 2]>::from(primitive.bounds.unwrap()), bounds);
}

struct GeneratedWorkloads(PathBuf);

impl GeneratedWorkloads {
    fn new(grids: &[Value], primitives: &[Value]) -> Self {
        let root = std::env::temp_dir().join(format!(
            "baozi-asset-workloads-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let generated = Self(root);
        let python = std::env::var_os("BAOZI_WORKLOAD_PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        let mut command = Command::new(python);
        command
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../scripts/generate_asset_workloads.py"),
            )
            .arg("--output-dir")
            .arg(&generated.0);
        for (flag, values) in [("--grid-size", grids), ("--primitive-count", primitives)] {
            for value in values {
                command.arg(flag).arg(value.to_string());
            }
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        generated
    }
}

impl Drop for GeneratedWorkloads {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn assert_prepared_normal(primitive: &Primitive, expected: &Value, asset: &str) {
    let expected: [f32; 3] = serde_json::from_value(expected.clone()).unwrap();
    let normals = primitive.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Vertex, "{asset}");
    assert_eq!(normals.values.len(), primitive.positions.len(), "{asset}");
    assert!(
        normals.values.iter().all(|normal| *normal == expected),
        "{asset}"
    );
}

#[test]
fn generated_workloads_match_recorded_geometry_and_resource_sharing() {
    let manifest = workload_expectations();
    let grids = workload(&manifest, "static-quads");
    let shared = workload(&manifest, "shared-primitives");
    let sizes = grids["ci_grid_sizes"].as_array().unwrap();
    let primitive_counts = shared["ci_primitive_counts"].as_array().unwrap();
    let generated = GeneratedWorkloads::new(sizes, primitive_counts);
    for size in sizes.iter().map(count) {
        let asset = format!("static-quads-{size}.obj");
        let mut scene = import(&generated.0, &asset);
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Polygons, "{asset}");
        assert_eq!(primitive.positions.len(), (size + 1).pow(2), "{asset}");
        assert_eq!(primitive.face_count(), size * size, "{asset}");
        assert!(primitive.normals.is_none(), "{asset}");
        scene.space = SceneSpace::WGPU;
        prepare_for_render(&mut scene).unwrap();
        let primitive = &scene.meshes[0].primitives[0];
        assert_eq!(primitive.topology, TopologyKind::Triangles, "{asset}");
        assert_eq!(primitive.positions.len(), (size + 1).pow(2), "{asset}");
        assert_eq!(primitive.corner_count(), 6 * size * size, "{asset}");
        assert_prepared_normal(primitive, &grids["expected_normal"], &asset);
    }
    let geometry = &shared["fixed_geometry"];
    for primitive_count in primitive_counts.iter().map(count) {
        let directory = format!("shared-primitives-{primitive_count}");
        let asset = format!("{directory}/model.gltf");
        let mut scene = import(&generated.0, &asset);
        let fixed = &shared["fixed_counts"];
        for (key, actual) in [
            ("nodes", scene.nodes.len()),
            ("meshes", scene.meshes.len()),
            ("mesh_instances", scene.mesh_instances.len()),
            ("materials", scene.materials.len()),
            ("textures", scene.textures.len()),
            ("images", scene.images.len()),
        ] {
            assert_eq!(fixed[key], actual, "{asset}: {key}");
        }
        assert!(
            scene
                .mesh_instances
                .iter()
                .all(|instance| instance.mesh.index() == 0),
            "{asset}"
        );
        let ImageData::Encoded { bytes, .. } = &scene.images[0].data else {
            panic!("{asset}: expected the encoded shared image");
        };
        assert_eq!(
            &bytes[..],
            fs::read(generated.0.join(&directory).join("pixel.png")).unwrap()
        );
        assert!(scene.materials.iter().all(|material| {
            matches!(material.bindings.as_slice(), [binding] if binding.role == TextureRole::BaseColor
                && scene[binding.texture].image.index() == 0)
        }), "{asset}");
        assert_eq!(scene.meshes[0].primitives.len(), primitive_count, "{asset}");
        let positions: Vec<[f32; 3]> =
            serde_json::from_value(geometry["positions"].clone()).unwrap();
        let indices: Vec<u32> = serde_json::from_value(geometry["indices"].clone()).unwrap();
        for primitive in &scene.meshes[0].primitives {
            assert_eq!(primitive.positions.as_f32().unwrap(), positions, "{asset}");
            assert_eq!(primitive.indices.as_ref().unwrap(), &indices, "{asset}");
            assert!(primitive.normals.is_none(), "{asset}");
        }

        prepare_for_render(&mut scene).unwrap();
        let translation: [f32; 3] =
            serde_json::from_value(shared["expected_second_node_translation"].clone()).unwrap();
        assert_eq!(
            scene.nodes[1].transform.to_matrix().columns[3][..3],
            translation,
            "{asset}"
        );
        let observed = &scene.meshes[0].primitives;
        let expected = shared["default_cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["primitive_count"] == primitive_count)
            .unwrap();
        assert_eq!(observed.len(), primitive_count, "{asset}");
        assert_eq!(
            expected["draw_vertices"],
            observed
                .iter()
                .map(|primitive| primitive.positions.len())
                .sum::<usize>(),
            "{asset}"
        );
        assert_eq!(
            expected["draw_indices"],
            observed.iter().map(Primitive::corner_count).sum::<usize>(),
            "{asset}"
        );
        for primitive in observed {
            assert_prepared_normal(primitive, &shared["expected_normal"], &asset);
        }
    }
}

#[test]
fn authored_khronos_material_extensions_survive_import() {
    let attenuation = baozi::load_file(sample("AttenuationTest")).unwrap().scene;
    let thickness = attenuation
        .materials
        .iter()
        .find(|material| material.name.as_deref() == Some("R3_ThicknessTex_Mat"))
        .unwrap();
    assert_eq!(thickness.transmission.unwrap().factor, 1.0);
    let volume = thickness.volume.unwrap();
    assert_eq!(volume.thickness, 2.0);
    assert_eq!(volume.attenuation_distance, Some(1.0));
    assert_eq!(volume.attenuation_color, [0.1, 0.5, 0.9]);
    let binding = thickness
        .bindings
        .iter()
        .find(|binding| binding.role == TextureRole::Thickness)
        .unwrap();
    assert_eq!(binding.color_interpretation, ColorInterpretation::Data);
    let image = &attenuation[attenuation[binding.texture].image];
    assert!(matches!(&image.data, ImageData::Encoded { bytes, .. } if !bytes.is_empty()));

    let specular = baozi::load_file(sample("SpecularTest")).unwrap().scene;
    let hdr = specular
        .materials
        .iter()
        .find(|material| material.name.as_deref() == Some("M7.5_HDR"))
        .unwrap();
    assert_eq!(hdr.specular.unwrap().color, [25.0; 3]);
}
