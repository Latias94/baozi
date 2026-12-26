use super::*;

#[test]
fn repeated_sanitized_names_are_bounded_before_export() {
    use baozi::scene::{AuthoredTransform, LogicalMesh, Node, Primitive};

    let case = Input {
        control: 0,
        writer: Writer::Stl(StlEncoding::Ascii),
        source: &[],
    };
    let mut scene = Scene::default();
    let part = Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    );
    let mut mesh = LogicalMesh::new(vec![part]);
    mesh.name = Some(format!("é\n{}", "x".repeat(16 * 1024)));
    let mesh = scene.add_mesh(mesh);
    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::default(); 100]);
    assert!(!within_export_budget(&scene, case.writer));
    assert!(!within_export_budget(&scene, Writer::Obj));
    assert!(!within_export_budget(&scene, Writer::Usdz));
    assert!(within_export_budget(
        &scene,
        Writer::Stl(StlEncoding::Binary)
    ));
    scene[mesh].name = Some("é\ntriangle".into());
    assert!(within_export_budget(&scene, case.writer));
    let (assets, _) = case.write(&scene).unwrap();
    let output = std::str::from_utf8(&assets.primary).unwrap();
    assert_eq!(
        output
            .lines()
            .filter(|&line| line == "solid __triangle")
            .count(),
        100
    );
    assert_eq!(
        output
            .lines()
            .filter(|&line| line == "endsolid __triangle")
            .count(),
        100
    );
}

#[test]
fn instanced_triangle_strip_is_bounded_before_flattening() {
    fn input(placements: usize) -> Vec<u8> {
        let document = format!(
            r#"{{
            "asset":{{"version":"2.0"}},
            "extensionsUsed":["EXT_mesh_gpu_instancing"],
            "accessors":[
                {{"componentType":5126,"count":130,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}},
                {{"componentType":5126,"count":{placements},"type":"VEC3"}}
            ],
            "meshes":[{{"primitives":[{{"mode":5,"attributes":{{"POSITION":0}}}}]}}],
            "nodes":[{{"mesh":0,"extensions":{{"EXT_mesh_gpu_instancing":{{"attributes":{{"TRANSLATION":1}}}}}}}}],
            "scenes":[{{"nodes":[0]}}],"scene":0
        }}"#
        );
        let mut framed = b"\xffBZ\x00\x04".to_vec();
        framed.extend_from_slice(document.as_bytes());
        framed
    }

    let permitted = input(64);
    let case = Input::decode(&permitted).unwrap();
    let scene = case.read_source().unwrap().scene;
    assert_eq!(scene.meshes[0].primitives[0].face_count(), 128);
    assert!(within_export_budget(&scene, case.writer));

    let amplified = input(65);
    let case = Input::decode(&amplified).unwrap();
    let scene = case.read_source().unwrap().scene;
    assert_eq!(
        scene.mesh_instances[0]
            .instance_transforms
            .as_ref()
            .unwrap()
            .len(),
        65
    );
    assert!(!within_export_budget(&scene, case.writer));
    assert!(within_export_budget(&scene, Writer::Glb));
    assert!(roundtrip(&amplified).is_none());
}

#[test]
fn compact_roundtrip_seeds_reach_strict_readback() {
    for seed in [
        include_bytes!("../../corpus/export_roundtrip/skinned_glb.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/triangle_obj.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/material_variants.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/vrm_avatar.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/binary_fbx.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/triangle_collada.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/assembly_threemf.bin").as_slice(),
        include_bytes!("../../corpus/export_roundtrip/animated_usdz.bin").as_slice(),
    ] {
        assert!(run(seed));
    }
    for seed in [
        include_bytes!("../../corpus/gltf_import/instancing.gltf").as_slice(),
        include_bytes!("../../corpus/gltf_import/material_variants.gltf").as_slice(),
        include_bytes!("../../corpus/gltf_import/vrm_avatar.gltf").as_slice(),
        include_bytes!("../../corpus/gltf_import/meshopt_indices_filters.gltf").as_slice(),
    ] {
        let mut input = vec![0x30];
        input.extend_from_slice(seed);
        assert!(run(&input));
    }
}

#[test]
fn writer_seeds_reach_strict_readback_in_both_export_modes() {
    use crate::support::{assert_loaded_assets, only_primitive};

    for (seed, control_offset, format, paths) in [
        (
            include_bytes!("../../corpus/export_roundtrip/gltf_separate_triangle.bin").as_slice(),
            3,
            "gltf",
            &["roundtrip.gltf", "roundtrip.bin"][..],
        ),
        (
            include_bytes!("../../corpus/export_roundtrip/obj_mtl_triangle.bin").as_slice(),
            3,
            "obj",
            &["roundtrip.obj", "roundtrip.mtl"][..],
        ),
        (
            include_bytes!("../../corpus/export_roundtrip/ply_triangle.bin").as_slice(),
            3,
            "ply",
            &["roundtrip.ply"][..],
        ),
        (
            include_bytes!("../../corpus/export_roundtrip/stl_triangle.bin").as_slice(),
            3,
            "stl",
            &["roundtrip.stl"][..],
        ),
        (
            include_bytes!("../../corpus/export_roundtrip/assembly_threemf.bin").as_slice(),
            0,
            "3mf",
            &["roundtrip.3mf"][..],
        ),
    ] {
        let mut data = seed.to_vec();
        for export_bit in [0, 0x20] {
            data[control_offset] = (seed[control_offset] & !0x20) | export_bit;
            let has_encoding_bit = matches!(format, "ply" | "stl");
            let encoding_bits: &[u8] = if has_encoding_bit { &[0, 8] } else { &[0] };
            for &encoding_bit in encoding_bits {
                if has_encoding_bit {
                    data[4] = seed[4] | encoding_bit;
                }
                let (export, readback) = roundtrip(&data).unwrap_or_else(|| {
                    panic!("{format} seed rejected for export bit {export_bit:#04x}")
                });
                assert_eq!(export.format.id, format);
                assert!(export.diagnostics.is_empty());
                assert_eq!(export.written_sidecars, &paths[1..]);
                assert_loaded_assets(&readback, paths);
                assert!(readback.diagnostics.is_empty());
                if format == "3mf" {
                    assert_eq!(readback.scene.meshes.len(), 1);
                    assert_eq!(readback.scene.mesh_instances.len(), 2);
                    continue;
                }
                let primitive = only_primitive(&readback.scene);
                assert_eq!(primitive.face_count(), 1);
                assert_eq!(primitive.positions.len(), 3);
                assert_eq!(
                    [0, 1, 2]
                        .map(|corner| primitive.positions.get_f64(primitive.vertex_index(corner))),
                    [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                );
                if format == "obj" {
                    let material = &readback.scene[primitive.material.unwrap()];
                    assert_eq!(material.name.as_deref(), Some("brick"));
                    assert_eq!(material.legacy.unwrap().diffuse, [0.75, 0.25, 0.125]);
                }
            }
        }
    }
}

#[test]
fn openusd_writers_roundtrip_a_triangle_in_both_export_modes() {
    let source = &include_bytes!("../../corpus/export_roundtrip/gltf_separate_triangle.bin")[5..];
    for (selector, name) in [
        (0x10, "roundtrip.usda"),
        (0x11, "roundtrip.usdc"),
        (0x12, "roundtrip.usdz"),
    ] {
        for mode in [0x10, 0x30] {
            let mut input = vec![0xff, b'B', b'Z', mode, selector];
            input.extend_from_slice(source);
            let (export, readback) =
                roundtrip(&input).unwrap_or_else(|| panic!("{name} rejected mode {mode:#04x}"));
            assert!(export.diagnostics.is_empty());
            crate::support::assert_loaded_assets(&readback, &[name]);
            let geometry = crate::support::only_primitive(&readback.scene);
            assert_eq!(geometry.face_count(), 1);
            assert_eq!(geometry.positions.len(), 3);
        }
    }
}

#[test]
fn openusd_morph_expansion_is_bounded_before_writing() {
    use baozi::scene::{LogicalMesh, MorphTargetDeltas, MorphTargetInfo, Node, Primitive};

    let mut scene = Scene::new();
    let mut primitive = Primitive::new(TopologyKind::Triangles, vec![[0.0_f32; 3]; 1024].into());
    primitive.indices = Some(vec![0, 1, 2]);
    let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
    let node = scene.add_root_node(Node::new());
    scene.add_mesh_instance(node, mesh).unwrap();
    for (count, permitted) in [(128, true), (129, false)] {
        let mesh = &mut scene[mesh];
        mesh.morph_targets.resize(count, MorphTargetInfo::default());
        mesh.default_morph_weights.resize(count, 0.0);
        mesh.primitives[0]
            .morph_deltas
            .resize(count, MorphTargetDeltas::default());
        scene.validate().unwrap();
        assert_eq!(within_export_budget(&scene, Writer::Usdz), permitted);
        assert!(within_export_budget(&scene, Writer::Glb));
    }
}

#[test]
fn non_gltf_writers_reject_deformation_in_strict_and_report_it_in_lenient() {
    let source = &include_bytes!("../../corpus/export_roundtrip/skinned_glb.bin")[1..];
    for (writer, code) in [
        (3, "export.deformation"),
        (4, "export.deformation"),
        (5, "export.deformation"),
        (6, "3mf.animations"),
    ] {
        let mut data = [b"\xffBZ".as_slice(), &[0x30, writer], source].concat();
        let input = Input::decode(&data).unwrap();
        let report = input.read_source().unwrap();
        let error = input.write(&report.scene).unwrap_err();
        assert!(
            matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code: actual, .. } if *actual == code),
            "{error}"
        );
        assert!(!run(&data));

        data[3] = 0x10;
        let (export, readback) = roundtrip(&data).unwrap();
        assert!(
            export
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
        assert!(readback.scene.animations.is_empty());
        assert!(readback.scene.skins.is_empty());
        assert!(!readback.scene.meshes.is_empty());
    }
}

#[test]
fn empty_stl_emits_the_explicit_loss_and_reads_in_lenient() {
    for writer in [5, 13] {
        let mut data = [b"\xffBZ".as_slice(), &[0x11, writer], b"v 0 0 0\np 1\n"].concat();
        let (export, readback) = roundtrip(&data).unwrap();
        assert!(
            export
                .diagnostics
                .iter()
                .any(|warning| warning.code == "stl.empty")
        );
        assert!(readback.scene.meshes.is_empty());
        assert!(
            readback
                .diagnostics
                .iter()
                .any(|warning| warning.code == "stl-empty-solid")
        );
        data[3] |= 0x20;
        assert!(!run(&data));
    }
}

#[test]
fn each_compression_reaches_strict_readback() {
    // A float normal of [0.6, 0.0, 0.8] loses precision in a normalized short.
    let source = br#"{
    "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
    "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],
    "accessors":[
        {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
        {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"}
    ],
    "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36}],
    "buffers":[{"byteLength":72,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAmpkZPwAAAADNzEw/mpkZPwAAAADNzEw/mpkZPwAAAADNzEw/"}]
}"#;
    let mut input = vec![0];
    input.extend_from_slice(source);
    for writer in [0, 0x08] {
        for (bits, compression, strict_success) in [
            (0, GltfCompression::None, true),
            (0x40, GltfCompression::Quantized, false),
            (0x80, GltfCompression::Meshopt, false),
        ] {
            input[0] = 0x10 | writer | bits;
            assert_eq!(
                Input::decode(&input).unwrap().export_options().option(),
                Some(&compression)
            );
            assert!(run(&input), "control byte {:#04x}", input[0]);
            input[0] |= 0x20;
            if !strict_success {
                let request = Input::decode(&input).unwrap();
                let report = request.read_source().unwrap();
                let error = request.write(&report.scene).unwrap_err();
                assert!(
                    matches!(
                        error.kind(),
                        ExportErrorKind::UnsupportedFeature {
                            code: "gltf.quantization",
                            ..
                        }
                    ),
                    "{error}"
                );
            }
            assert_eq!(
                run(&input),
                strict_success,
                "control byte {:#04x}",
                input[0]
            );
        }
    }
}

#[test]
fn vrm_with_optional_nulls_and_nested_extensions_reaches_strict_readback() {
    let source = r#"{
    "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
    "nodes": [
        {"children": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]},
        {"extensions": {"VRMC_node_constraint": {
            "specVersion": "1.0", "constraint": {"roll": null, "rotation": {"source": 0}}
        }}},
        {"name": "spine"}, {"name": "leftUpperLeg"}, {"name": "leftLowerLeg"},
        {"name": "leftFoot"}, {"name": "rightUpperLeg"}, {"name": "rightLowerLeg"},
        {"name": "rightFoot"}, {"name": "leftUpperArm"}, {"name": "leftLowerArm"},
        {"name": "leftHand"}, {"name": "rightUpperArm"}, {"name": "rightLowerArm"},
        {"name": "rightHand"}
    ],
    "extensionsUsed": ["VRMC_vrm", "VRMC_springBone", "VRMC_node_constraint"],
    "extensions": {
        "VRMC_vrm": {
            "specVersion": "1.0", "lookAt": null,
            "meta": {"name": "Avatar", "authors": ["Baozi"], "licenseUrl": "https://vrm.dev/licenses/1.0/"},
            "humanoid": {"humanBones": {
                "hips": {"node": 0}, "head": {"node": 1}, "spine": {"node": 2},
                "leftUpperLeg": {"node": 3}, "leftLowerLeg": {"node": 4}, "leftFoot": {"node": 5},
                "rightUpperLeg": {"node": 6}, "rightLowerLeg": {"node": 7}, "rightFoot": {"node": 8},
                "leftUpperArm": {"node": 9}, "leftLowerArm": {"node": 10}, "leftHand": {"node": 11},
                "rightUpperArm": {"node": 12}, "rightLowerArm": {"node": 13}, "rightHand": {"node": 14}
            }}
        },
        "VRMC_springBone": {"specVersion": "1.0", "springs": [{"center": null, "joints": [{"node": 1}]}]}
    }
}"#;
    let with_extension = source.replace(
        r#""rotation": {"source": 0}"#,
        r#""rotation": {"source": 0, "extensions": {"VENDOR_nested": {}}}"#,
    );
    for (document, has_nested_extension) in [(source, false), (with_extension.as_str(), true)] {
        let mut input = vec![0];
        input.extend_from_slice(document.as_bytes());
        for control in [0, 0x08, 0x20, 0x28] {
            input[0] = control;
            let expected = !has_nested_extension || control & 0x20 == 0;
            assert_eq!(run(&input), expected, "control byte {control:#04x}");
        }
    }
}
