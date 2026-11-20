#![cfg(all(feature = "format-gltf", feature = "postprocess"))]

use baozi::{
    AssetPath, AttributeData, AttributeDomain, AttributeSemanticRef, Axis, FrontFaceWinding,
    Handedness, ImportOperationControl, ImportRequest, Importer, OptionCompileLimits, TargetSpace,
    ValidatedScene,
    postprocess::{
        ExistingNormals, NormalOptions, PostProcessControl, PostProcessRunDisposition,
        SpaceConversionOptions, TangentPolicy, convert_scene_space, generate_normals,
    },
};

fn model(names: &[String]) -> Vec<u8> {
    let custom = names
        .iter()
        .map(|name| format!(",\"{name}\":1"))
        .collect::<String>();
    let document = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\"nodes\":[{{\"mesh\":0}}],\"buffers\":[{{\"byteLength\":48}}],\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36}},{{\"buffer\":0,\"byteOffset\":36,\"byteLength\":12}}],\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"min\":[0,0,0],\"max\":[1,1,0]}},{{\"bufferView\":1,\"componentType\":5126,\"count\":3,\"type\":\"SCALAR\"}}],\"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0{custom}}}}}]}}]}}"
    );
    let mut json = document.into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let payload = [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.125, -0.25, 0.5,
    ];
    let mut bytes = Vec::new();
    for word in [0x4654_6c67, 2, (12 + 8 + json.len() + 8 + 48) as u32] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
    bytes.extend(json);
    bytes.extend_from_slice(&48_u32.to_le_bytes());
    bytes.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
    for value in payload {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn custom_fields(scene: &ValidatedScene) -> Vec<(String, usize, usize)> {
    let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
    primitive
        .attributes()
        .filter_map(|attribute| {
            let AttributeSemanticRef::Custom(name) = attribute.semantic() else {
                return None;
            };
            let AttributeData::DenseF32 { lanes: 1, values } = attribute.data() else {
                panic!("custom scalar must retain its source width");
            };
            assert_eq!(values, &[0.125, -0.25, 0.5]);
            Some((
                name.to_owned(),
                name.as_ptr() as usize,
                values.as_ptr() as usize,
            ))
        })
        .collect()
}

#[test]
fn spatial_edits_share_unchanged_custom_fields_without_charging_their_count_or_name_length() {
    let importer = Importer::new().unwrap();
    let request = importer
        .plan(&ImportRequest::new(), OptionCompileLimits::default())
        .unwrap();
    let mut observations = Vec::new();
    for (count, padding) in [(4, 0), (4, 40), (128, 0), (128, 40)] {
        let mut names = (0..count)
            .map(|index| format!("_field_{index}_{}", "x".repeat(padding)))
            .collect::<Vec<_>>();
        names.sort();
        let input = model(&names);
        let imported = request
            .read_bytes(
                AssetPath::new("custom-names.glb").unwrap(),
                &input,
                ImportOperationControl::default(),
            )
            .unwrap();
        let (mut scene, evidence) = imported.into_parts();
        let original = custom_fields(&scene);
        assert_eq!(original.len(), names.len());
        for (field, name) in original.iter().zip(&names) {
            assert_eq!(field.0, format!("gltf:{name}"));
        }
        drop(evidence);
        let mut runs = Vec::new();
        for existing in [ExistingNormals::Preserve, ExistingNormals::Replace] {
            let before = scene.generation();
            let target = scene
                .meshes()
                .next()
                .unwrap()
                .primitives()
                .next()
                .unwrap()
                .id();
            let report = generate_normals(
                &mut scene,
                target,
                NormalOptions {
                    existing,
                    ..Default::default()
                },
                TangentPolicy::Preserve,
                PostProcessControl::default(),
            )
            .unwrap();
            assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
            assert!(report.matches_scene(&scene));
            assert_ne!(scene.generation(), before);
            assert_eq!(custom_fields(&scene), original);
            let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
            let normal = primitive.normals(AttributeDomain::Face).unwrap();
            assert_eq!(normal.len(), 1);
            let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
                panic!("generated Normal must remain F32");
            };
            assert_eq!(values, &[0.0, 0.0, 1.0]);
            let resources = report.resources();
            runs.push((
                resources.attempted_work_actions(),
                resources.consumed_work_actions(),
                resources.peak_live_bytes(),
            ));
            drop(report);
            assert_eq!(custom_fields(&scene), original);
        }
        let target = TargetSpace::try_new(
            Handedness::Left,
            Axis::PositiveY,
            Axis::NegativeZ,
            1.0,
            FrontFaceWinding::Clockwise,
        )
        .unwrap();
        let before = scene.generation();
        let report = convert_scene_space(
            &mut scene,
            SpaceConversionOptions {
                target,
                source_assumptions: None,
                ..Default::default()
            },
            PostProcessControl::default(),
        )
        .unwrap();
        assert_eq!(report.disposition(), PostProcessRunDisposition::Changed);
        assert!(report.matches_scene(&scene));
        assert_ne!(scene.generation(), before);
        assert_eq!(custom_fields(&scene), original);
        let primitive = scene.meshes().next().unwrap().primitives().next().unwrap();
        let position = primitive.positions().unwrap();
        let AttributeData::DenseF32 { lanes: 3, values } = position.data() else {
            panic!("converted Position must retain its source width");
        };
        let expected = [0.0_f32, 0.0, -0.0, 1.0, 0.0, -0.0, 0.0, 1.0, -0.0];
        assert_eq!(
            values.iter().copied().map(f32::to_bits).collect::<Vec<_>>(),
            expected.map(f32::to_bits)
        );
        let normal = primitive.normals(AttributeDomain::Face).unwrap();
        let AttributeData::DenseF32 { lanes: 3, values } = normal.data() else {
            panic!("converted Normal must retain its source width");
        };
        assert_eq!(values, &[0.0, 0.0, -1.0]);
        assert!(primitive.indices().is_none());
        let resources = report.resources();
        runs.push((
            resources.attempted_work_actions(),
            resources.consumed_work_actions(),
            resources.peak_live_bytes(),
        ));
        observations.push(runs);
    }
    for observation in &observations[1..] {
        assert_eq!(&observations[0], observation);
    }
}
