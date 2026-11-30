#[path = "../support/gltf_corpus.rs"]
mod gltf_corpus;

use std::path::{Path, PathBuf};

use baozi::eval::{SceneEvaluator, ScenePose};
use baozi::export::ExportMode;
use baozi::formats::gltf::VrmMetadata;
use baozi::formats::gltf::vrm::{
    VrmConstraintKind, VrmExpressionOverride, VrmRollAxis, VrmSourceNodeIndex,
};
use baozi::scene::{ImageData, MetadataValue, Scene, ShadingModel, TopologyKind, Vec3};
use baozi::{ImportMode, Importer, Pipeline, PostProcessFlags, SceneSpace};
use baozi_asset_consumer::evaluate;

use gltf_corpus::{fixtures, import, import_khronos, near, roundtrip};

fn compare_draws(source: &Scene, output: &Scene, animation: Option<usize>, time: f64) {
    let source = evaluate(source, animation, time).unwrap();
    let output = evaluate(output, animation, time).unwrap();
    assert_eq!(source.draws.len(), output.draws.len());
    for (expected, actual) in source.draws.iter().zip(&output.draws) {
        assert_eq!(expected.positions.len(), actual.positions.len());
        for (&a, &b) in expected.positions.iter().zip(&actual.positions) {
            near(a, b);
        }
    }
}

fn compare_images(source: &Scene, output: &Scene) {
    assert_eq!(source.images.len(), output.images.len());
    for (a, b) in source.images.iter().zip(&output.images) {
        match (&a.data, &b.data) {
            (ImageData::Encoded { bytes: a, .. }, ImageData::Encoded { bytes: b, .. }) => {
                assert_eq!(a, b);
            }
            _ => panic!("expected an encoded image on both sides"),
        }
    }
}

fn compare_material_variants(source: &Scene, output: &Scene, asset: &str) {
    assert_eq!(
        output.materials, source.materials,
        "{asset}: material table"
    );
    assert_eq!(output.textures, source.textures, "{asset}: texture table");
    assert_eq!(output.meshes.len(), source.meshes.len(), "{asset}");
    for (mesh, (expected, actual)) in source.meshes.iter().zip(&output.meshes).enumerate() {
        assert_eq!(
            actual.primitives.len(),
            expected.primitives.len(),
            "{asset}: mesh {mesh}"
        );
        for (primitive, (expected, actual)) in expected
            .primitives
            .iter()
            .zip(&actual.primitives)
            .enumerate()
        {
            assert_eq!(
                actual.material, expected.material,
                "{asset}: mesh {mesh} primitive {primitive} default material"
            );
            let mut expected = expected.material_variants.clone();
            let mut actual = actual.material_variants.clone();
            expected.sort_unstable();
            actual.sort_unstable();
            assert_eq!(
                actual, expected,
                "{asset}: mesh {mesh} primitive {primitive} variant materials"
            );
        }
    }
}

fn compare_vrm_materials(source: &Scene, output: &Scene, asset: &str) {
    const MTOON: &str = "VRMC_materials_mtoon";

    assert_eq!(source.materials.len(), output.materials.len(), "{asset}");
    assert_eq!(source.textures, output.textures, "{asset}");
    assert_eq!(source.samplers, output.samplers, "{asset}");
    for (index, (expected, actual)) in source.materials.iter().zip(&output.materials).enumerate() {
        let mut expected = expected.clone();
        let mut actual = actual.clone();
        let payloads = (
            expected.metadata.remove(MTOON),
            actual.metadata.remove(MTOON),
        );
        // Typed factors and bindings cover the MToon fields rebuilt during export.
        assert_eq!(actual, expected, "{asset} material {index}");
        match payloads {
            (Some(MetadataValue::Map(expected)), Some(MetadataValue::Map(actual))) => {
                for key in [
                    "specVersion",
                    "transparentWithZWrite",
                    "renderQueueOffsetNumber",
                    "giEqualizationFactor",
                    "rimLightingMixFactor",
                    "outlineWidthMode",
                    "outlineLightingMixFactor",
                    "uvAnimationScrollXSpeedFactor",
                    "uvAnimationScrollYSpeedFactor",
                    "uvAnimationRotationSpeedFactor",
                    "extras",
                ] {
                    assert_eq!(
                        actual.get(key),
                        expected.get(key),
                        "{asset} material {index} {key}"
                    );
                }
            }
            (None, None) => {}
            _ => panic!("{asset} material {index} changed MToon extension presence"),
        }
    }
}

fn assert_binary_expressions(scene: &Scene, vrm: &VrmMetadata, binary_happy: bool, asset: &str) {
    use VrmExpressionOverride::{Blend, None};

    let expressions = vrm.avatar.as_ref().unwrap().expressions.as_ref().unwrap();
    assert_eq!(expressions.preset.len(), 2, "{asset}");
    assert!(expressions.custom.is_empty(), "{asset}");
    for (name, is_binary, override_blink, window_offset, meter) in [
        ("happy", binary_happy, Blend, [0.875, 0.0], "Meter Happy"),
        ("blink", !binary_happy, None, [0.0, 0.875], "Meter Blink"),
    ] {
        let expression = &expressions.preset[name];
        assert_eq!(
            (
                expression.is_binary,
                expression.override_blink,
                expression.override_look_at,
                expression.override_mouth
            ),
            (is_binary, override_blink, None, None),
            "{asset}: {name} expression flags"
        );
        assert!(expression.morph_target_binds.is_empty(), "{asset}: {name}");
        assert!(
            expression.material_color_binds.is_empty(),
            "{asset}: {name}"
        );
        let binds: Vec<_> = expression
            .texture_transform_binds
            .iter()
            .map(|bind| {
                let material = vrm.material_id(bind.material).unwrap();
                (
                    scene[material].name.as_deref().unwrap(),
                    bind.scale,
                    bind.offset,
                )
            })
            .collect();
        assert_eq!(
            binds,
            [
                ("Validation Window", [0.125; 2], window_offset),
                (meter, [255.0 / 512.0, 0.0], [1.0 / 1024.0, 0.0]),
            ],
            "{asset}: {name} texture transforms"
        );
    }
}

fn resolved_constraints<'a>(
    scene: &'a Scene,
    vrm: &VrmMetadata,
) -> Vec<(&'a str, &'a str, VrmConstraintKind, f32)> {
    let node_name = |index| scene[vrm.node_id(index).unwrap()].name.as_deref().unwrap();
    let mut constraints: Vec<_> = vrm
        .node_constraints
        .iter()
        .map(|(&target, constraint)| {
            (
                node_name(VrmSourceNodeIndex::new(target)),
                node_name(constraint.source),
                constraint.kind,
                constraint.weight,
            )
        })
        .collect();
    constraints.sort_unstable_by_key(|constraint| constraint.0);
    constraints
}

#[test]
fn pinned_khronos_assets_preserve_deformation_and_appearance_after_glb_roundtrip() {
    for name in [
        "AnimatedMorphCube",
        "AttenuationTest",
        "BoxInterleaved",
        "BoxTextured",
        "CesiumMan",
        "MorphPrimitivesTest",
        "RiggedSimple",
        "SimpleMeshes",
        "SimpleSkin",
        "SpecularTest",
    ] {
        let source = import_khronos(name);
        let output = roundtrip(&source, ExportMode::Strict, name);
        assert_eq!(output.materials, source.materials, "{name}");
        assert_eq!(output.mesh_instances, source.mesh_instances, "{name}");
        compare_images(&source, &output);
        compare_draws(&source, &output, None, 0.0);
        if let Some(clip) = source.animations.first() {
            compare_draws(&source, &output, Some(0), clip.duration * 0.63);
        }
    }
}

#[test]
fn gpu_instancing_and_meshopt_survive_export_without_expanding_draw_nodes() {
    let source = import_khronos("SimpleInstancing");
    let placements = source.mesh_instances[0]
        .instance_transforms
        .as_ref()
        .unwrap();
    assert_eq!(placements.len(), 125);
    let output = roundtrip(&source, ExportMode::Strict, "SimpleInstancing");
    assert_eq!(output.nodes.len(), 1);
    assert_eq!(output.mesh_instances, source.mesh_instances);
    compare_draws(&source, &output, None, 0.0);

    let input = fixtures().join("../../../../fuzz/corpus/gltf_import/meshopt_interleaved.gltf");
    let source = import(&input, ImportMode::Strict);
    let output = roundtrip(&source, ExportMode::Strict, "meshopt_interleaved.gltf");
    assert_eq!(output.meshes, source.meshes);
}

#[test]
fn assimp_compatibility_assets_export_to_strict_glb() {
    let root = fixtures().join("references/assimp/test/models");
    for (name, mode, meshes, triangles) in [
        ("OBJ/concave_polygon.obj", ImportMode::Strict, 1, 64),
        ("OBJ/box_without_lineending.obj", ImportMode::Lenient, 1, 12),
        (
            "PLY/cube_binary_starts_with_nl.ply",
            ImportMode::Strict,
            1,
            12,
        ),
        (
            "STL/triangle_with_two_solids.stl",
            ImportMode::Lenient,
            2,
            2,
        ),
        ("3MF/box.3mf", ImportMode::Strict, 1, 12),
        ("3MF/production_components.3mf", ImportMode::Strict, 2, 8),
    ] {
        let source = import(&root.join(name), mode);
        let output = roundtrip(&source, ExportMode::Lenient, name);
        assert_eq!(output.meshes.len(), meshes, "{name}");
        let actual: usize = output
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .filter(|primitive| primitive.topology == TopologyKind::Triangles)
            .map(|primitive| primitive.face_count())
            .sum();
        assert_eq!(actual, triangles, "{name}");
    }
}

#[test]
fn pinned_3mf_packages_preserve_build_geometry_and_sharing() {
    let root = fixtures().join("references/assimp/test/models/3MF");
    let importer = Importer::default().with_mode(ImportMode::Strict);
    for name in ["box.3mf", "production_components.3mf"] {
        let source = importer.read_file(root.join(name)).unwrap().scene;
        let (bytes, export) = baozi::Exporter::default()
            .with_mode(ExportMode::Strict)
            .export_to_bytes(name, &source)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let output = importer.read_bytes(name, &bytes).unwrap();
        assert!(
            output.diagnostics.is_empty(),
            "{name}: {:?}",
            output.diagnostics
        );
        output.scene.validate().unwrap();
        assert_eq!(output.scene.space, source.space);
        assert_eq!(output.scene.meshes.len(), source.meshes.len());
        assert_eq!(
            output.scene.mesh_instances.len(),
            source.mesh_instances.len()
        );
        assert_eq!(output.scene.roots.len(), source.roots.len());
        assert_eq!(output.scene.compute_bounds(), source.compute_bounds());
        assert!(
            export.diagnostics.is_empty(),
            "{name}: {:?}",
            export.diagnostics
        );
        compare_draws(&source, &output.scene, None, 0.0);
    }
}

#[test]
fn assimp_collada_assets_match_reference_scene_counts() {
    let root = fixtures().join("references/assimp/test/models/Collada");
    // Assimp 6.0.5 with zero postprocess flags and skeleton visualization meshes disabled.
    let cases = [
        ("box_nested_animation.dae", 12, 0, 0, 1, 1),
        ("cameras.dae", 0, 3, 0, 0, 0),
        ("cube_triangulate.dae", 12, 2, 2, 0, 0),
        ("cube_tristrips.dae", 12, 2, 2, 0, 0),
        ("cube_with_2UVs.DAE", 12, 0, 0, 0, 0),
        ("lights.dae", 0, 0, 5, 0, 0),
    ];
    for (name, faces, cameras, lights, joints, clips) in cases {
        let path = root.join(name);
        let scene = if name == "cube_tristrips.dae" {
            let error = Importer::default()
                .with_mode(ImportMode::Strict)
                .read_file(&path)
                .unwrap_err();
            assert!(error.to_string().contains("XML ID contains whitespace"));
            let importer = Importer::default().with_mode(ImportMode::Lenient);
            let error = importer.read_file(&path).unwrap_err();
            assert!(error.to_string().contains("duplicate XML ID"));
            let source = std::fs::read_to_string(&path)
                .unwrap()
                .replace(r#"<light id="light"/>"#, "")
                .replace(r#"<light id="pointLightShape1"/>"#, "");
            let report = importer.read_bytes(name, source.as_bytes()).unwrap();
            assert_eq!(report.diagnostics[0].code, "collada.xml_id");
            report.scene
        } else {
            import(&path, ImportMode::Strict)
        };
        scene.validate().unwrap();
        assert_eq!(scene.meshes.len(), usize::from(faces > 0), "{name}");
        let parts = || scene.meshes.iter().flat_map(|mesh| &mesh.primitives);
        assert_eq!(
            parts().map(|part| part.face_count()).sum::<usize>(),
            faces,
            "{name}"
        );
        assert_eq!(scene.cameras.len(), cameras, "{name}");
        assert_eq!(scene.lights.len(), lights, "{name}");
        assert_eq!(
            scene
                .skins
                .iter()
                .map(|skin| skin.joints.len())
                .sum::<usize>(),
            joints,
            "{name}"
        );
        assert_eq!(scene.animations.len(), clips, "{name}");
        if name == "cube_tristrips.dae" {
            assert!(parts().all(|part| part.topology == TopologyKind::TriangleStrip));
        }
        if name == "cube_with_2UVs.DAE" {
            assert!(parts().all(|part| part.texcoords.len() == 2));
        }
    }
}

#[test]
fn animated_assimp_collada_skin_survives_strict_glb_readback() {
    let path = fixtures().join("references/assimp/test/models/Collada/box_nested_animation.dae");
    let mut scene = import(&path, ImportMode::Strict);
    Pipeline::from_flags(PostProcessFlags::TRIANGULATE | PostProcessFlags::UNIFY_AND_JOIN_VERTICES)
        .with_target_space(SceneSpace::GLTF)
        .run(&mut scene)
        .unwrap();
    let (glb, export) = baozi::Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("roundtrip.glb", &scene)
        .unwrap();
    assert!(
        export
            .diagnostics
            .iter()
            .any(|value| value.code == "gltf.shading_model")
    );
    let output = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("roundtrip.glb", &glb)
        .unwrap()
        .scene;
    assert_eq!(output.skins.len(), 1);
    assert_eq!(output.animations.len(), 1);
    let duration = scene.animations[0].duration;
    assert!(duration > 0.0);
    for fraction in [0.0, 0.37, 0.73] {
        compare_draws(&scene, &output, Some(0), fraction * duration);
    }
    assert_ne!(
        evaluate(&scene, Some(0), 0.0).unwrap().draws[0].positions,
        evaluate(&scene, Some(0), 0.73 * duration).unwrap().draws[0].positions,
    );
}

#[test]
#[ignore = "requires the reference checkouts documented under fixtures/references"]
fn optional_reference_corpora_roundtrip_real_meshopt_variants_and_vrm() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../repo-ref");
    let khronos = std::env::var_os("BAOZI_KHRONOS_DIR")
        .map_or_else(|| repo.join("glTF-Sample-Assets"), PathBuf::from);
    for (name, mode, variant_count) in [
        (
            "DragonAttenuation/glTF-Meshopt-EXT/DragonAttenuation.gltf",
            ImportMode::Strict,
            2,
        ),
        (
            "MaterialsVariantsShoe/glTF-Binary/MaterialsVariantsShoe.glb",
            ImportMode::Lenient,
            3,
        ),
    ] {
        let source = import(&khronos.join("Models").join(name), mode);
        assert_eq!(source.material_variants.len(), variant_count, "{name}");
        let mapped_variants: usize = source
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.primitives)
            .map(|primitive| primitive.material_variants.len())
            .sum();
        assert_eq!(mapped_variants, variant_count, "{name}: source mappings");
        let output = roundtrip(&source, ExportMode::Lenient, name);
        compare_material_variants(&source, &output, name);
        compare_images(&source, &output);
        compare_draws(&source, &output, None, 0.0);
    }
    let vrm = std::env::var_os("BAOZI_VRM_DIR")
        .map_or_else(|| repo.join("vrm-specification"), PathBuf::from);
    for name in [
        "Seed-san",
        "VRM1_Constraint_Twist_Sample",
        "VRMC_materials_mtoon_UV_Animation_Test",
        "VRMC_vrm_expressions_isBinary_Overridden",
        "VRMC_vrm_expressions_isBinary_Overrides",
    ] {
        let input = vrm
            .join("samples")
            .join(name)
            .join("vrm")
            .join(format!("{name}.vrm"));
        let source = import(&input, ImportMode::Strict);
        let output = roundtrip(&source, ExportMode::Strict, name);
        compare_images(&source, &output);
        compare_vrm_materials(&source, &output, name);
        let source_vrm = VrmMetadata::from_scene(&source)
            .unwrap_or_else(|| panic!("{name}: missing source VRM metadata"));
        let output_vrm = VrmMetadata::from_scene(&output)
            .unwrap_or_else(|| panic!("{name}: missing roundtrip VRM metadata"));
        match name {
            "VRM1_Constraint_Twist_Sample" => {
                let expected = resolved_constraints(&source, &source_vrm);
                assert_eq!(expected.len(), 14, "{name}");
                assert!(
                    expected.contains(&(
                        "J_Roll_L_UpperArm",
                        "J_Bip_L_UpperArm",
                        VrmConstraintKind::Roll(VrmRollAxis::X),
                        0.5,
                    )),
                    "{name}"
                );
                assert_eq!(
                    resolved_constraints(&output, &output_vrm),
                    expected,
                    "{name}"
                );
                let mut source_pose = ScenePose::default();
                let mut output_pose = ScenePose::default();
                SceneEvaluator::with_vrm_constraints(&source)
                    .unwrap()
                    .evaluate_rest(&source, &mut source_pose)
                    .unwrap();
                SceneEvaluator::with_vrm_constraints(&output)
                    .unwrap()
                    .evaluate_rest(&output, &mut output_pose)
                    .unwrap();
                for &id in source_vrm.node_constraints.keys() {
                    let a = source_vrm.node_id(VrmSourceNodeIndex::new(id)).unwrap();
                    let source_name = &source[a].name;
                    let b = output_vrm
                        .node_constraints
                        .keys()
                        .find_map(|&index| {
                            let node = output_vrm.node_id(VrmSourceNodeIndex::new(index))?;
                            (&output[node].name == source_name).then_some(node)
                        })
                        .unwrap();
                    for direction in [Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)] {
                        near(
                            source_pose.worlds()[a].transform_point3(direction).into(),
                            output_pose.worlds()[b].transform_point3(direction).into(),
                        );
                    }
                }
            }
            "VRMC_vrm_expressions_isBinary_Overridden"
            | "VRMC_vrm_expressions_isBinary_Overrides" => {
                let binary_happy = name.ends_with("_Overrides");
                assert_binary_expressions(&source, &source_vrm, binary_happy, name);
                assert_binary_expressions(&output, &output_vrm, binary_happy, name);
            }
            "VRMC_materials_mtoon_UV_Animation_Test" => {
                assert!(
                    output
                        .materials
                        .iter()
                        .any(|material| material.shading_model == ShadingModel::Toon)
                );
            }
            _ => {}
        }
        compare_draws(&source, &output, None, 0.0);
    }
}
