use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use baozi::{
    AnimationInterpolation, AssetPath, AttributeSemanticRef, FrontFaceWinding, ImportCause,
    Importer, MemoryAssetIo, MorphDeltaSemantic, SourceObjectKind, TangentBasisRef,
    TangentEncodingRef, TargetSpace, UvOrigin,
    postprocess::{
        LengthRounding, NormalOptions, PostProcessControl, SpaceConversionOptions, TangentPolicy,
        convert_scene_space,
    },
};
use baozi_asset_consumer::{
    ApplicationAsset, ChannelTarget, EvaluationLimits, EvaluationRequest, FramePolicy,
    MorphPayload, MorphStream, NormalIntent, NormalPolicyCause, NormalPolicyFailure, Options,
    Result, SampleTime, evaluate, process, process_file,
};
use baozi_native_io_candidate::{FileSystemAssetIo, NativeDirectoryCapability};
use serde_json::Value;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn model(name: &str) -> String {
    format!("upstream/Models/{name}/glTF/{name}.gltf")
}

#[test]
fn upstream_models_match_source_counts_and_converted_mesh_bounds() -> Result<()> {
    let expected: Value = serde_json::from_str(include_str!("../fixtures/expectations.json"))?;
    for fixture in expected["fixtures"]
        .as_array()
        .ok_or("missing fixture list")?
    {
        if fixture["expected_outcome"] != "success" {
            continue;
        }
        let name = fixture["id"].as_str().ok_or("missing model name")?;
        let output = process_file(
            &fixtures(),
            fixture["path"].as_str().unwrap(),
            Options {
                normal_intent: NormalIntent::Preserve,
                ..Options::default()
            },
        )
        .map_err(|e| format!("{name}: {e}"))?;
        let asset = &output.asset;
        let counts = &fixture["counts"];
        let implicit_materials: BTreeSet<_> = asset
            .draws()
            .iter()
            .filter_map(|draw| {
                if let baozi::MaterialAssignment::ImplicitDefault(index) = draw.material {
                    Some(index)
                } else {
                    None
                }
            })
            .collect();
        assert!(
            implicit_materials.len() <= 1,
            "one shared generated glTF default"
        );
        for (key, actual) in [
            ("nodes", asset.nodes.len()),
            ("meshes", asset.mesh_count()),
            ("primitives", asset.draws().len()),
            ("mesh_instances", asset.instances.len()),
            ("skins", asset.skins.len()),
            ("animations", asset.animations().len()),
            // The pinned independent source manifest counts authored definitions only.
            (
                "materials",
                asset.materials.len() - implicit_materials.len(),
            ),
            ("images", asset.images.len()),
        ] {
            assert_eq!(
                actual as u64,
                counts[key].as_u64().unwrap(),
                "{name}: {key}"
            );
        }
        assert!(output.import_evidence.loss_evidence().is_empty(), "{name}");
        for (draw, expected) in asset
            .draws()
            .iter()
            .zip(fixture["primitives"].as_array().unwrap())
        {
            assert_eq!(
                draw.vertices.len() as u64,
                expected["vertex_count"].as_u64().unwrap(),
                "{name}: referenced source vertices"
            );
            assert_eq!(
                draw.indices.len() as u64,
                expected["index_count"].as_u64().unwrap(),
                "{name}: draw corners"
            );
            assert!(
                draw.indices
                    .iter()
                    .all(|&i| usize::try_from(i).unwrap() < draw.vertices.len()),
                "{name}: index bounds"
            );
            let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
            let source_has_normals = expected["attributes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|attribute| attribute == "NORMAL");
            for v in &draw.vertices {
                assert_eq!(
                    v.normal.is_some(),
                    source_has_normals,
                    "{name}: source normals"
                );
                let [low, high] = &mut bounds;
                for ((low, high), value) in low.iter_mut().zip(high).zip(v.position) {
                    *low = low.min(value);
                    *high = high.max(value);
                }
            }
            for lane in 0..3 {
                let (low, high) = if lane == 2 {
                    (
                        -expected["position_max"][lane].as_f64().unwrap() * 100.0,
                        -expected["position_min"][lane].as_f64().unwrap() * 100.0,
                    )
                } else {
                    (
                        expected["position_min"][lane].as_f64().unwrap() * 100.0,
                        expected["position_max"][lane].as_f64().unwrap() * 100.0,
                    )
                };
                assert!(
                    (bounds[0][lane] - low).abs() < 0.0001,
                    "{name}: lower {lane}"
                );
                assert!(
                    (bounds[1][lane] - high).abs() < 0.0001,
                    "{name}: upper {lane}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn texture_bytes_material_binding_uvs_and_reflected_winding_survive_scene_drop() -> Result<()> {
    let output = process_file(&fixtures(), &model("BoxTextured"), Options::default())?;
    let asset = output.asset;
    assert_eq!(
        asset.images[0].encoded_bytes.as_slice(),
        std::fs::read(fixtures().join("upstream/Models/BoxTextured/glTF/CesiumLogoFlat.png"))?
            .as_slice()
    );
    let binding = &asset.materials[0].bindings[0];
    assert_eq!(asset.textures[binding.texture].image, 0);
    assert_eq!(binding.uv_set, 0);
    let uv_set = u32::from(binding.uv_set);
    let uvs = asset.draws()[0]
        .uv_stream(uv_set)
        .ok_or("missing bound UV set")?;
    assert_eq!(uvs.values.len(), asset.draws()[0].vertices.len());
    let standard = process_file(
        &fixtures(),
        &model("BoxTextured"),
        Options {
            target: TargetSpace::STANDARD,
            ..Options::default()
        },
    )?;
    let before = &standard.asset.draws()[0];
    let after = &asset.draws()[0];
    let before_uvs = &before
        .uv_stream(uv_set)
        .ok_or("missing source UV set")?
        .values;
    let after_uvs = &after
        .uv_stream(uv_set)
        .ok_or("missing converted UV set")?
        .values;
    assert_eq!((after.vertices.len(), after.indices.len()), (24, 36));
    for (before_triangle, after_triangle) in before
        .indices
        .chunks_exact(3)
        .zip(after.indices.chunks_exact(3))
    {
        for (lane, source) in [0, 2, 1].into_iter().enumerate() {
            let before_index = usize::try_from(before_triangle[source])?;
            let after_index = usize::try_from(after_triangle[lane])?;
            assert_eq!(
                after_uvs[after_index].map(f64::to_bits),
                before_uvs[before_index].map(f64::to_bits)
            );
            let before = &before.vertices[before_index];
            let after = &after.vertices[after_index];
            let p = before.position;
            assert_eq!(after.position, [-p[0] * 100.0, p[1] * 100.0, p[2] * 100.0]);
        }
    }
    Ok(())
}

#[test]
fn shared_mesh_instances_keep_distinct_authored_transforms() -> Result<()> {
    let output = process_file(&fixtures(), &model("SimpleMeshes"), Options::default())?;
    assert_eq!(
        output.asset.instances[0].mesh,
        output.asset.instances[1].mesh
    );
    let node = &output.asset.nodes[output.asset.instances[1].node];
    let trs = node
        .transform
        .authored_trs()
        .ok_or("source TRS changed form")?;
    assert_eq!(trs.translation().x, 100.0);
    assert_eq!(trs.translation().y, 0.0);
    Ok(())
}

#[test]
fn skeletal_animation_keeps_all_influences_joint_bindings_and_keys() -> Result<()> {
    let expected: Value = serde_json::from_str(include_str!("../fixtures/expectations.json"))?;
    let expected = expected["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "RiggedSimple")
        .unwrap();
    let output = process_file(&fixtures(), &model("RiggedSimple"), Options::default())?;
    let asset = output.asset;
    let skin = &asset.skins[0];
    assert_eq!(
        skin.joints
            .iter()
            .map(|i| asset.nodes[*i].name.as_deref())
            .collect::<Vec<_>>(),
        [Some("Bone"), Some("Bone.001")]
    );
    assert_eq!(skin.inverse_binds.len(), 2);
    assert_eq!(asset.instances[0].skin, Some(0));
    assert_eq!(
        asset.nodes[asset.instances[0].node].name.as_deref(),
        Some("Cylinder")
    );
    let row = asset.draws()[0]
        .influences
        .as_ref()
        .ok_or("missing influences")?;
    assert_eq!(asset.draws()[0].vertices.len(), 160);
    assert_eq!(asset.draws()[0].indices.len(), 564);
    assert_eq!(row.offsets.len(), 161);
    assert_eq!(row.joints.len(), 640);
    assert_eq!(row.weights.len(), 640);
    for range in row.offsets.windows(2) {
        assert!(row.joints[range[0]..range[1]].iter().all(|j| *j < 2));
        assert!((row.weights[range[0]..range[1]].iter().sum::<f32>() - 1.0).abs() < 0.00001);
    }
    let sample = &expected["skin_influences"][0]["samples"][1];
    let joints: Vec<_> = sample["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    let weights: Vec<_> = sample["weights"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    assert!(
        row.offsets
            .windows(2)
            .any(|r| row.joints[r[0]..r[1]] == joints && row.weights[r[0]..r[1]] == weights)
    );
    let animation = &expected["animations"][0];
    let times: Vec<_> = animation["input_times"]
        .as_array()
        .unwrap()
        .iter()
        // The source accessor is F32. Widen its value exactly, independently of
        // serde_json's decimal-to-F64 parsing precision.
        .map(|v| f64::from(v.as_f64().unwrap() as f32))
        .collect();
    let clip = &asset.animations()[0];
    assert_eq!(clip.channels.len(), 3);
    assert_eq!(clip.duration, *times.last().unwrap());
    for (channel, source) in clip
        .channels
        .iter()
        .zip(animation["channels"].as_array().unwrap())
    {
        let curve = &asset.animation_curves()[channel.curve];
        assert_eq!(curve.interpolation(), AnimationInterpolation::Linear);
        assert_eq!(
            asset.animation_time_tracks()[curve.time_track()].times(),
            times
        );
        assert_eq!(curve.values().len(), times.len() * curve.width());
        let node = match channel.target {
            ChannelTarget::Translation(node)
            | ChannelTarget::Rotation(node)
            | ChannelTarget::Scale(node) => node,
            target => panic!("unexpected target: {target:?}"),
        };
        assert_eq!(asset.nodes[node].name.as_deref(), Some("Bone.001"));
        let path = source["target_path"].as_str().unwrap();
        assert!(matches!(
            (path, channel.target),
            ("translation", ChannelTarget::Translation(_))
                | ("rotation", ChannelTarget::Rotation(_))
                | ("scale", ChannelTarget::Scale(_))
        ));
        for sample in source["samples"].as_array().unwrap() {
            let key = sample["key"].as_u64().unwrap() as usize;
            for (lane, value) in sample["value"].as_array().unwrap().iter().enumerate() {
                let value = value.as_f64().unwrap() as f32;
                let expected = match (path, lane) {
                    ("translation", 2) => (f64::from(value) * -100.0) as f32,
                    ("translation", _) => (f64::from(value) * 100.0) as f32,
                    ("rotation", 0 | 1) => -value,
                    _ => value,
                };
                assert_eq!(
                    curve.values()[key * curve.width() + lane].to_bits(),
                    expected.to_bits()
                );
            }
        }
    }
    for (matrix, source) in skin.inverse_binds.iter().zip(
        expected["skins"][0]["inverse_bind_matrices"]
            .as_array()
            .unwrap(),
    ) {
        for column in 0..4 {
            for row in 0..4 {
                let source = source["values_column_major"][column * 4 + row]
                    .as_f64()
                    .unwrap() as f32;
                let scale = if column == 3 && row < 3 { 100.0 } else { 1.0 };
                let sign = if (column == 2) != (row == 2) {
                    -1.0
                } else {
                    1.0
                };
                let expected = (f64::from(source) * scale * sign) as f32;
                assert_eq!(matrix.cols[column][row], expected);
            }
        }
    }
    Ok(())
}

#[test]
fn morph_streams_and_weight_animation_remain_app_owned() -> Result<()> {
    let output = process_file(&fixtures(), &model("AnimatedMorphCube"), Options::default())?;
    let asset = output.asset;
    let draw = &asset.draws()[0];
    assert_eq!((draw.vertices.len(), draw.indices.len()), (24, 36));
    assert!(draw.vertices.iter().all(|v| v.tangent.is_some()));
    assert_eq!(draw.morphs.len(), 6);
    assert!(draw.morphs.iter().all(|m| m.payload.len() == 24));
    assert_eq!(
        asset.mesh_morph_weights[asset.instances[0].mesh],
        [0.0, 0.0]
    );
    assert!(asset.instances[0].morph_weights.is_none());
    let first = draw
        .morphs
        .iter()
        .find(|m| m.target == 0 && m.semantic == MorphDeltaSemantic::Position)
        .unwrap();
    let max_y = first
        .payload
        .explicit_values()
        .iter()
        .map(|v| v[1])
        .fold(0.0, f32::max);
    assert!((max_y - 1.893253).abs() < 0.00001);
    let clip = &asset.animations()[0];
    assert_eq!(clip.name.as_deref(), Some("Square"));
    let channel = &clip.channels[0];
    assert_eq!(channel.target, ChannelTarget::MorphWeights(0));
    let curve = &asset.animation_curves()[channel.curve];
    let values = curve.values();
    assert_eq!(curve.width(), 2);
    assert_eq!(
        asset.animation_time_tracks()[curve.time_track()]
            .times()
            .len(),
        127
    );
    assert_eq!(values.len(), 254);
    // Independently decoded from source accessor 11: preserve the authored tiny
    // negative final weight rather than clamping or normalizing it.
    assert_eq!(&values[..2], &[0.0, 0.0]);
    assert_eq!(
        &values[126..128],
        &[0.7233077883720398_f64, 0.2766921818256378].map(|v| v as f32)
    );
    assert_eq!(&values[252..], &[0.0, (-1.5258788721439487e-7_f64) as f32]);
    assert!((clip.duration - 4.19999743).abs() < 0.000001);
    Ok(())
}

#[test]
fn unchanged_morph_primitives_keep_source_json_after_edits_and_scene_drop() -> Result<()> {
    let primary = std::fs::read(fixtures().join(model("MorphPrimitivesTest")))?;
    for winding in [
        FrontFaceWinding::CounterClockwise,
        FrontFaceWinding::Clockwise,
    ] {
        let target = Options::default().target;
        let output = process_file(
            &fixtures(),
            &model("MorphPrimitivesTest"),
            Options {
                target: TargetSpace::try_new(
                    target.handedness(),
                    target.up_axis(),
                    target.front_axis(),
                    target.unit_scale_to_meters(),
                    winding,
                )?,
                ..Options::default()
            },
        )?;
        // process_file has destroyed every Scene before returning these owned values.
        let mut asset = output.asset;
        assert_eq!(asset.vertex_count(), 30);
        assert_eq!(asset.draws().len(), 2);
        assert_eq!(asset.draws()[0].vertices.len(), 21);
        assert_eq!(asset.draws()[0].indices.len(), 72);
        assert_eq!(asset.draws()[1].vertices.len(), 9);
        assert_eq!(asset.draws()[1].indices.len(), 24);
        assert_eq!(asset.materials.len(), 2);
        assert_ne!(asset.draws()[0].material, asset.draws()[1].material);
        assert_eq!(asset.mesh_morph_weights[asset.instances[0].mesh], [0.5]);
        assert!(asset.instances[0].morph_weights.is_none());
        for draw in asset.draws() {
            assert_eq!(draw.morphs.len(), 1);
            let delta = draw
                .morphs
                .iter()
                .find(|m| m.target == 0 && m.semantic == MorphDeltaSemantic::Position)
                .unwrap();
            assert_eq!(delta.payload.len(), draw.vertices.len());
            let max_y = delta
                .payload
                .explicit_values()
                .iter()
                .map(|v| v[1])
                .fold(0.0, f32::max);
            assert!((max_y - 20.0).abs() < 0.00001);
        }
        assert_eq!(
            asset.images[0].encoded_bytes.as_slice(),
            std::fs::read(
                fixtures().join("upstream/Models/MorphPrimitivesTest/glTF/uv_texture.jpg")
            )?
            .as_slice()
        );
        assert!(output.import_evidence.loss_evidence().is_empty());
        assert_eq!(asset.source_json_metadata.len(), 1);
        let metadata = &asset.source_json_metadata[0];
        assert_eq!(metadata.resource, model("MorphPrimitivesTest"));
        assert_eq!(metadata.format, "org.baozi.gltf");
        assert_eq!(metadata.locator.kind(), SourceObjectKind::Document);
        assert_eq!(metadata.locator.parent_index(), None);
        assert_eq!(metadata.locator.index(), 0);
        // The upstream resource is 5,610 bytes; its final newline is outside the root value.
        assert_eq!(metadata.locator.byte_range(), 0..5609);
        assert_eq!(metadata.key, "org.baozi.gltf:asset-extras");
        assert_eq!(metadata.media_type, "application/json");
        assert_eq!(metadata.payload, primary[98..245]);
        let value: Value = serde_json::from_slice(&metadata.payload)?;
        assert_eq!(value["title"], "multiple_primitives");
        assert_eq!(value["author"], "ft-lab");
        assert_eq!(
            value["license"],
            "CC BY-4.0 (https://creativecommons.org/licenses/by/4.0/)"
        );

        let sample_frames = |asset: &ApplicationAsset| {
            evaluate(
                asset,
                None,
                SampleTime::Declared(0.0),
                EvaluationRequest {
                    frames: FramePolicy::FrozenWeightNormalsOnly,
                    limits: EvaluationLimits::default(),
                    cancellation: None,
                },
            )
        };
        let omitted = sample_frames(&asset)?;
        let mut draws = asset.take_draws();
        for draw in &mut draws {
            draw.morphs.push(MorphStream {
                target: 0,
                semantic: MorphDeltaSemantic::Normal,
                payload: MorphPayload::Dense {
                    values: vec![[0.0; 3]; draw.vertices.len()],
                },
            });
        }
        asset.replace_draws(draws)?;
        let explicit = sample_frames(&asset)?;
        assert_eq!(omitted.draws.len(), 2);
        assert_eq!(omitted.draws.len(), explicit.draws.len());
        for (index, (omitted, explicit)) in omitted.draws.iter().zip(&explicit.draws).enumerate() {
            assert_eq!(omitted.positions, explicit.positions);
            assert_eq!(omitted.world_positions, explicit.world_positions);
            assert_eq!(omitted.world_normals, explicit.world_normals);
            assert_eq!(omitted.world_orientations, explicit.world_orientations);
            assert_eq!(
                omitted.world_positions.len(),
                asset.draws()[index].vertices.len()
            );
            assert_eq!(
                omitted.world_normals.as_ref().unwrap().len(),
                omitted.world_positions.len()
            );
        }
    }
    Ok(())
}

#[test]
fn authored_gltf_tangents_reflect_without_claiming_a_construction_algorithm() -> Result<()> {
    let io =
        FileSystemAssetIo::from_capability(NativeDirectoryCapability::open_ambient(fixtures())?);
    let report = Importer::new()?.read_asset(&io, AssetPath::new(model("AnimatedMorphCube"))?)?;
    let (mut scene, _) = report.into_parts();
    assert_eq!(scene.space().front_axis, baozi::Axis::PositiveZ);
    assert_eq!(scene.space().uv_origin, UvOrigin::UpperLeft);
    let tangents = |scene: &baozi::ValidatedScene| -> Vec<[f32; 4]> {
        let attribute = scene
            .meshes()
            .next()
            .unwrap()
            .primitives()
            .next()
            .unwrap()
            .attributes()
            .find(|a| a.semantic() == AttributeSemanticRef::Tangent)
            .unwrap();
        let conventions = attribute.tangent_conventions().unwrap();
        assert_eq!(conventions.basis, TangentBasisRef::Unknown);
        assert_eq!(conventions.encoding, TangentEncodingRef::SignInW);
        let baozi::AttributeData::DenseF32 { values, .. } = attribute.data() else {
            panic!("expected dense tangents");
        };
        values
            .chunks_exact(4)
            .map(|v| [v[0], v[1], v[2], v[3]])
            .collect()
    };
    let before = tangents(&scene);
    convert_scene_space(
        &mut scene,
        SpaceConversionOptions {
            target: Options::default().target,
            source_assumptions: None,
            length_rounding: LengthRounding::Allow,
        },
        PostProcessControl::default(),
    )?;
    for (before, after) in before.iter().zip(tangents(&scene)) {
        assert_eq!(after, [before[0], before[1], -before[2], -before[3]]);
    }
    Ok(())
}

#[test]
fn authored_rotation_envelope_rejects_outside_and_preserves_adjacent_control() -> Result<()> {
    let importer = Importer::new()?;
    // Adjacent F32 lengths bracket glTF's inclusive lower length limit while
    // keeping every static source component inside the format's [-1,1] range.
    for (bits, admitted) in [(0x3f7e_0808, true), (0x3f7e_0807, false)] {
        let key = [-0.0_f32, 0.0, 0.0, f32::from_bits(bits)];
        let document = serde_json::json!({
            "asset": {"version": "2.0"}, "scene": 0,
            "scenes": [{"nodes": [0]}], "nodes": [{"rotation": key}]
        });
        let result = importer.read_bytes("rotation-envelope.gltf", &serde_json::to_vec(&document)?);
        if admitted {
            let report = result?;
            let q = report
                .scene()
                .nodes()
                .next()
                .unwrap()
                .authored_transform()
                .authored_trs()
                .unwrap()
                .rotation();
            assert_eq!(
                [q.x, q.y, q.z, q.w].map(f32::to_bits),
                key.map(f32::to_bits)
            );
        } else {
            let baozi::Error::Import(failure) = result.unwrap_err() else {
                panic!("expected typed import rejection");
            };
            let ImportCause::Format(format) = failure.cause() else {
                panic!("expected format rejection: {failure:?}");
            };
            assert_eq!(format.code(), "gltf.invalid_document");
        }
    }
    Ok(())
}

#[test]
fn simple_skin_default_policy_rejects_implicit_flat_completion_after_valid_import() -> Result<()> {
    let error = process_file(&fixtures(), &model("SimpleSkin"), Options::default()).unwrap_err();
    let failure = error.downcast::<NormalPolicyFailure>().unwrap();
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::ImplicitFlatSkinUnsupported {
            mesh: 0,
            primitive: 0
        }
    ));
    assert_eq!(failure.report().scene().skin_count(), 1);
    let channel = failure
        .report()
        .scene()
        .animation_clips()
        .next()
        .unwrap()
        .channels()
        .next()
        .unwrap();
    assert_eq!((channel.key_count(), channel.value_width()), (12, 4));
    Ok(())
}

#[test]
fn polygon_selection_uses_one_geometry_publication_before_space_conversion() -> Result<()> {
    let io = MemoryAssetIo::new();
    let path = AssetPath::new("two.obj")?;
    io.try_insert(path.clone(), Arc::from(b"o first\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\no second\nv 0 0 1\nv 1 0 1\nv 1 1 1\nv 0 1 1\nf 5 6 7 8\n".as_slice()))?;
    let output = process(
        &io,
        path,
        Options {
            source_assumptions: Some(TargetSpace::STANDARD),
            normal_intent: NormalIntent::GeometryEdit {
                normals: NormalOptions::default(),
                tangents: TangentPolicy::Preserve,
            },
            ..Options::default()
        },
    )?;
    assert_eq!(output.asset.draws().len(), 2);
    assert_eq!(output.asset.vertex_count(), 8);
    assert!(
        output
            .asset
            .draws()
            .iter()
            .all(|d| d.vertices.len() == 4 && d.indices.len() == 6)
    );
    assert_eq!(output.metrics.changed_operations, 2);
    assert_eq!(
        output.asset.bounds(),
        Some([[-100.0, 0.0, 0.0], [0.0, 100.0, 100.0]])
    );
    Ok(())
}

#[test]
fn missing_normals_follow_the_declared_source_and_target_fronts() -> Result<()> {
    use FrontFaceWinding::{Clockwise, CounterClockwise};
    let with_winding = |space: TargetSpace, winding| {
        TargetSpace::try_new(
            space.handedness(),
            space.up_axis(),
            space.front_axis(),
            space.unit_scale_to_meters(),
            winding,
        )
    };
    for source_winding in [Clockwise, CounterClockwise] {
        for target_winding in [Clockwise, CounterClockwise] {
            let io = MemoryAssetIo::new();
            let path = AssetPath::new("triangle.obj")?;
            let source: &[u8] = match source_winding {
                Clockwise => b"v 0 0 0\nv 0 1 0\nv 1 0 0\nf 1 2 3\n",
                CounterClockwise => b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
                _ => unreachable!(),
            };
            io.try_insert(path.clone(), Arc::from(source))?;
            let output = process(
                &io,
                path,
                Options {
                    source_assumptions: Some(with_winding(TargetSpace::STANDARD, source_winding)?),
                    target: with_winding(Options::default().target, target_winding)?,
                    normal_intent: NormalIntent::GeometryEdit {
                        normals: NormalOptions::default(),
                        tangents: TangentPolicy::Preserve,
                    },
                    ..Options::default()
                },
            )?;
            let draw = &output.asset.draws()[0];
            assert!(
                draw.vertices
                    .iter()
                    .all(|v| v.normal == Some([0.0, 0.0, 1.0]))
            );
            let [a, b, c] = std::array::from_fn::<_, 3, _>(|i| {
                draw.vertices[usize::try_from(draw.indices[i]).unwrap()].position
            });
            let cross_z = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert_eq!(cross_z > 0.0, target_winding == CounterClockwise);
        }
    }
    Ok(())
}

#[test]
fn unknown_missing_normal_rule_is_recoverable_and_requires_a_named_intent() -> Result<()> {
    use baozi_asset_consumer::{NormalPolicyCause, NormalPolicyFailure};
    let io = MemoryAssetIo::new();
    let path = AssetPath::new("missing.obj")?;
    io.try_insert(
        path.clone(),
        Arc::from(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".as_slice()),
    )?;
    let options = Options {
        source_assumptions: Some(TargetSpace::STANDARD),
        ..Options::default()
    };
    let error = process(&io, path.clone(), options).unwrap_err();
    let failure = error.downcast::<NormalPolicyFailure>().unwrap();
    assert!(matches!(
        failure.cause(),
        NormalPolicyCause::FormatNormalRuleUnavailable {
            mesh: 0,
            primitive: 0
        }
    ));
    let (report, _) = failure.into_parts();
    assert_eq!(report.source(), &path);
    assert_eq!(
        report.format().id(),
        &baozi::FormatId::new("org.baozi.obj")?
    );
    assert!(report.evidence().matches_scene(report.scene()));
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    for normal_intent in [
        NormalIntent::Preserve,
        NormalIntent::GeometryEdit {
            normals: NormalOptions::default(),
            tangents: TangentPolicy::Preserve,
        },
    ] {
        let asset = process(
            &io,
            path.clone(),
            Options {
                normal_intent,
                ..options
            },
        )?
        .asset;
        assert_eq!(asset.draws()[0].indices, [0, 1, 2]);
        assert_eq!(asset.draws()[0].vertices.len(), 3);
        assert!(
            asset.draws()[0]
                .vertices
                .iter()
                .all(|v| v.normal.is_some() == (normal_intent != NormalIntent::Preserve))
        );
    }
    Ok(())
}
