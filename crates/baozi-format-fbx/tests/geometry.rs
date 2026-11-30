use baozi_core::{
    AttributeDomain, CustomAttributeData, TangentBasis, TexcoordValues, TopologyKind,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{ImportErrorKind, ImportLimits, ImportMode, Importer};
use std::fmt::Write as _;

const POSITIONS: &str = "0.0000000000001,0,0,1,0,0,1,1,0,0,1,0,0,-1,0";

fn mesh(indices: &str, index_count: usize, layers: &str) -> String {
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{
    FBXHeaderVersion: 1003
    FBXVersion: 7400
}}
Objects: {{
    Geometry: 1, "Geometry::Mesh", "Mesh" {{
        Vertices: *15 {{ a: {POSITIONS} }}
        PolygonVertexIndex: *{index_count} {{ a: {indices} }}
        {layers}
    }}
    Model: 2, "Model::Mesh", "Mesh" {{}}
    Material: 3, "Material::First", "" {{
        Version: 102
        ShadingModel: "lambert"
    }}
    Material: 4, "Material::Second", "" {{
        Version: 102
        ShadingModel: "lambert"
    }}
}}
Connections: {{
    C: "OO",1,2
    C: "OO",2,0
    C: "OO",3,2
    C: "OO",4,2
}}
"#
    )
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

#[test]
fn polygons_and_attribute_domains_survive_material_splitting() {
    let input = mesh(
        "0,1,-3,0,2,-4,0,3,4,-2",
        10,
        r#"
        LayerElementMaterial: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Materials: *3 { a: 1,1,0 }
        }
        LayerElementNormal: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Normals: *9 { a: 0,0,3,0,0,1,0,0,-2 }
            NormalsIndex: *3 { a: 1,2,0 }
        }
        LayerElementTangent: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Tangents: *15 { a: 1,0,0,1,0,0,1,0,0,1,0,0,1,0,0 }
            TangentsW: *5 { a: 1,1,1,1,1 }
        }
        LayerElementBinormal: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "IndexToDirect"
            Binormals: *6 { a: 0,0,1,0,1,0 }
            BinormalsIndex: *5 { a: 1,1,1,1,1 }
        }
        LayerElementUV: 7 {
            Name: "Lightmap"
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            UV: *10 { a: 0,0,0.25,0,0.5,0,0.75,0,1,0 }
        }
        LayerElementUV: 0 {
            Name: "Diffuse"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *8 { a: 0,0,1,0,1,1,0,1 }
            UVIndex: *10 { a: 0,1,2,3,2,1,0,3,2,1 }
        }
        LayerElementColor: 0 {
            MappingInformationType: "AllSame"
            ReferenceInformationType: "IndexToDirect"
            Colors: *8 { a: 0,0,0,1,0.5,0.25,1,0.75 }
            ColorIndex: *1 { a: 1 }
        }
        LayerElementSmoothing: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Smoothing: *3 { a: 17,0,4 }
            SmoothingIndex: *3 { a: 2,1,0 }
        }
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("mesh.fbx", input.as_bytes())
        .unwrap();
    report.scene.validate().unwrap();
    let parts = &report.scene.meshes[0].primitives;
    assert_eq!(parts.len(), 2);
    let quad = parts
        .iter()
        .find(|part| part.topology == TopologyKind::Polygons)
        .unwrap();
    let triangles = parts
        .iter()
        .find(|part| part.topology == TopologyKind::Triangles)
        .unwrap();
    assert_eq!(
        report.scene[quad.material.unwrap()].name.as_deref(),
        Some("First")
    );
    assert_eq!(
        report.scene[triangles.material.unwrap()].name.as_deref(),
        Some("Second")
    );
    assert_eq!(quad.polygon_face_sizes.as_deref(), Some(&[4][..]));
    assert_eq!(quad.positions.as_f64().unwrap()[0], [1.0e-13, 0.0, 0.0]);
    assert_eq!(quad.positions.len(), 4);
    assert_eq!(triangles.positions.len(), 4);
    assert_eq!(triangles.indices.as_deref(), Some(&[0, 1, 2, 0, 2, 3][..]));
    assert_eq!(quad.smoothing_groups.as_deref(), Some(&[17][..]));
    assert_eq!(triangles.smoothing_groups.as_deref(), Some(&[4, 0][..]));
    let normals = triangles.normals.as_ref().unwrap();
    assert_eq!(normals.domain, AttributeDomain::Face);
    assert_eq!(normals.values, [[0.0, 0.0, 1.0], [0.0, 0.0, -2.0]]);
    let bitangents = triangles.bitangents.as_ref().unwrap();
    assert_eq!(bitangents.domain, AttributeDomain::Vertex);
    assert_eq!(bitangents.values, [[0.0, 1.0, 0.0]; 4]);
    let tangents = triangles.tangents.as_ref().unwrap();
    assert_eq!(tangents.domain, AttributeDomain::Corner);
    assert_eq!(tangents.basis, TangentBasis::SignInW);
    assert_eq!(tangents.values[..3], [[1.0, 0.0, 0.0, 1.0]; 3]);
    assert_eq!(tangents.values[3..], [[1.0, 0.0, 0.0, -1.0]; 3]);
    let [uvs, lightmap] = triangles.texcoords.as_slice() else {
        panic!("expected two UV sets");
    };
    assert_eq!(uvs.name.as_deref(), Some("Diffuse"));
    assert_eq!(uvs.domain, AttributeDomain::Corner);
    assert_eq!(
        uvs.values,
        TexcoordValues::Vec2(vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
            [1.0, 1.0],
            [1.0, 0.0]
        ])
    );
    assert_eq!(lightmap.name.as_deref(), Some("Lightmap"));
    assert_eq!(lightmap.domain, AttributeDomain::Vertex);
    assert_eq!(
        lightmap.values,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [0.25, 0.0], [0.5, 0.0], [0.75, 0.0]])
    );
    assert_eq!(triangles.colors[0].domain, AttributeDomain::Vertex);
    assert_eq!(triangles.colors[0].values, [[0.5, 0.25, 1.0, 0.75]; 4]);

    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    {
        let geometry_start = input.find("    Geometry:").unwrap();
        let model_start = input.find("    Model:").unwrap();
        let mut additional =
            input[geometry_start..model_start].replacen("Geometry: 1", "Geometry: 5", 1);
        let end = additional.rfind("\n    }").unwrap();
        additional.insert_str(
            end,
            r#"
        LayerElementTangent: 2 {
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            Tangents: *3 { a: 0,1,0 }
            TangentsW: *1 { a: -1 }
        }
        LayerElementSmoothing: 1 {
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            Smoothing: *10 { a: 1,0,1,0,1,0,1,0,1,0 }
        }"#,
        );
        additional.push_str(
            r#"    Geometry: 6, "Geometry::NoFaces", "Mesh" { Vertices: *3 { a: 1,2,3 } }
"#,
        );
        let mut combined = input.clone();
        combined.insert_str(model_start, &additional);
        let connection_start = combined.find("    C: \"OO\",2,0").unwrap();
        combined.insert_str(connection_start, "    C: \"OO\",5,2\n");
        let options = baozi_import::ImportOptions::new().with_mode(ImportMode::Strict);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let serial = importer(ImportMode::Strict)
            .with_options(options.clone())
            .read_bytes("mesh.fbx", combined.as_bytes())
            .unwrap();
        let parallel = importer(ImportMode::Strict)
            .with_options(options.with_thread_pool(std::sync::Arc::new(pool)))
            .read_bytes("mesh.fbx", combined.as_bytes())
            .unwrap();
        assert_eq!(parallel.scene.meshes.len(), 3);
        assert_eq!(
            parallel.scene.meshes[1].primitives[0]
                .custom_attributes
                .len(),
            2
        );
        assert_eq!(parallel.scene.meshes[2].primitives[0].corner_count(), 0);
        assert_eq!(parallel, serial);
    }
}

#[test]
fn edge_mapping_uses_the_outgoing_edge_and_matches_both_sides() {
    let input = mesh(
        "0,1,-3,0,2,-4",
        6,
        r#"
        Edges: *5 { a: 0,1,2,4,5 }
        LayerElementColor: 0 {
            MappingInformationType: "ByEdge"
            ReferenceInformationType: "IndexToDirect"
            Colors: *8 { a: 0,0,0,1,1,0,0,1 }
            ColorIndex: *5 { a: 0,0,1,0,0 }
        }
        LayerElementSmoothing: 0 {
            MappingInformationType: "ByEdge"
            ReferenceInformationType: "Direct"
            Smoothing: *5 { a: 0,0,1,0,0 }
        }
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("edges.fbx", input.as_bytes())
        .unwrap();
    let part = &report.scene.meshes[0].primitives[0];
    assert_eq!(part.colors[0].domain, AttributeDomain::Corner);
    let black = [0.0, 0.0, 0.0, 1.0];
    let red = [1.0, 0.0, 0.0, 1.0];
    assert_eq!(
        part.colors[0].values,
        [black, black, red, red, black, black]
    );
    let sharpness = part
        .custom_attributes
        .iter()
        .find(|a| a.name == "fbx.edge_smoothing")
        .unwrap();
    assert_eq!(sharpness.domain, AttributeDomain::Corner);
    assert_eq!(
        sharpness.data,
        CustomAttributeData::U32(vec![0, 0, 1, 1, 0, 0])
    );
}

#[test]
fn colors_without_color_indices_are_direct_and_empty_channels_are_ignored() {
    let input = mesh(
        "2,0,-2",
        3,
        r#"
        LayerElementColor: 0 {
            Name: "VertexColors"
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "IndexToDirect"
            Colors: *20 { a: 1,0,0,1,0,1,0,1,0,0,1,1,0,0,0,1,0,0,0,1 }
        }
        LayerElementColor: 1 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "IndexToDirect"
        }
        LayerElementUV: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
        }
        LayerElementNormal: 0 {
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            Normals: *0 { a: }
        }
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("colors.fbx", input.as_bytes())
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let part = &report.scene.meshes[0].primitives[0];
    assert!(part.texcoords.is_empty());
    assert!(part.normals.is_none());
    let colors = &part.colors;
    assert_eq!(colors.len(), 1);
    assert_eq!(colors[0].name.as_deref(), Some("VertexColors"));
    assert_eq!(colors[0].domain, AttributeDomain::Vertex);
    assert_eq!(
        colors[0].values,
        [
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0]
        ]
    );
}

#[test]
fn uv_layers_with_the_same_id_keep_their_authored_order() {
    let mut layers = String::new();
    let ids = (0..40).map(|index| index * 7 % 5).collect::<Vec<_>>();
    for (index, id) in ids.iter().enumerate() {
        writeln!(
            layers,
            r#"LayerElementUV: {id} {{
                Name: "UV{index}"
                MappingInformationType: "AllSame"
                ReferenceInformationType: "Direct"
                UV: *2 {{ a: 0,0 }}
            }}"#,
        )
        .unwrap();
    }
    let input = mesh("0,1,-3", 3, &layers);
    let report = importer(ImportMode::Strict)
        .read_bytes("ties.fbx", input.as_bytes())
        .unwrap();
    let primitive = &report.scene.meshes[0].primitives[0];
    let expected = (0..5)
        .flat_map(|id| {
            ids.iter()
                .enumerate()
                .filter(move |&(_, value)| *value == id)
        })
        .map(|(index, _)| format!("UV{index}"))
        .collect::<Vec<_>>();
    assert_eq!(
        primitive
            .texcoords
            .iter()
            .map(|channel| channel.name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn unassigned_faces_stay_unbound_and_missing_layers_use_the_first_slot() {
    let importer = importer(ImportMode::Strict);
    let input = mesh(
        "0,1,-3,0,2,-4",
        6,
        r#"
        LayerElementMaterial: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Materials: *2 { a: -1,0 }
        }
        "#,
    );
    let report = importer.read_bytes("slots.fbx", input.as_bytes()).unwrap();
    let scene = &report.scene;
    let [unbound, first_slot] = scene.meshes[0].primitives.as_slice() else {
        panic!("expected two face groups");
    };
    assert_eq!(unbound.material, None);
    assert_eq!(unbound.face_count(), 1);
    assert_eq!(
        scene[first_slot.material.unwrap()].name.as_deref(),
        Some("First")
    );
    assert_eq!(first_slot.face_count(), 1);

    let input = mesh("0,1,-3", 3, "");
    let report = importer.read_bytes("slots.fbx", input.as_bytes()).unwrap();
    let scene = &report.scene;
    let first_slot = scene.meshes[0].primitives[0].material.unwrap();
    assert_eq!(scene[first_slot].name.as_deref(), Some("First"));
}

#[test]
fn tangent_w_is_indexed_with_xyz_without_an_explicit_bitangent() {
    let input = mesh(
        "0,1,-3",
        3,
        r#"
        LayerElementTangent: 0 {
            MappingInformationType: "ByControlPoint"
            ReferenceInformationType: "IndexToDirect"
            Tangents: *6 { a: 1,0,0,0,1,0 }
            TangentsIndex: *5 { a: 1,0,1,0,0 }
            TangentsW: *2 { a: 1,-1 }
        }
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("tangent.fbx", input.as_bytes())
        .unwrap();
    let tangent = report.scene.meshes[0].primitives[0]
        .tangents
        .as_ref()
        .unwrap();
    assert_eq!(tangent.domain, AttributeDomain::Vertex);
    assert_eq!(tangent.basis, TangentBasis::SignInW);
    assert_eq!(
        tangent.values,
        [
            [0.0, 1.0, 0.0, -1.0],
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, -1.0]
        ]
    );
}

#[test]
fn the_primary_uv_uses_its_layer_binding_for_tangent_vectors() {
    let input = mesh(
        "0,1,-3",
        3,
        r#"
        LayerElementUV: 7 {
            Name: "Secondary"
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            UV: *2 { a: 1,0 }
        }
        LayerElementUV: 2 {
            Name: "Primary"
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            UV: *2 { a: 0,0 }
        }
        LayerElementTangent: 2 {
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            Tangents: *3 { a: 1,0,0 }
            TangentsW: *1 { a: 1 }
        }
        LayerElementTangent: 5 {
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            Tangents: *3 { a: -1,0,0 }
            TangentsW: *1 { a: -1 }
        }
        Layer: 0 {
            LayerElement: {
                Type: "LayerElementUV"
                TypedIndex: 2
            }
            LayerElement: {
                Type: "LayerElementTangent"
                TypedIndex: 5
            }
        }
        Layer: 1 {
            LayerElement: {
                Type: "LayerElementUV"
                TypedIndex: 7
            }
            LayerElement: {
                Type: "LayerElementTangent"
                TypedIndex: 2
            }
        }
        "#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("tangent-sets.fbx", input.as_bytes())
        .unwrap();
    let part = &report.scene.meshes[0].primitives[0];
    assert_eq!(part.texcoords[0].name.as_deref(), Some("Primary"));
    assert_eq!(part.texcoords[1].name.as_deref(), Some("Secondary"));
    assert_eq!(
        part.tangents.as_ref().unwrap().values,
        [[-1.0, 0.0, 0.0, -1.0]; 3]
    );
    let secondary = part
        .custom_attributes
        .iter()
        .find(|attribute| attribute.name == "fbx.tangent.2")
        .unwrap();
    assert_eq!(secondary.lanes, 4);
    assert_eq!(
        secondary.data,
        CustomAttributeData::F32([1.0, 0.0, 0.0, 1.0].repeat(3))
    );
}

#[test]
fn malformed_or_unsupported_layers_report_their_names() {
    let input = mesh(
        "0,1,-3",
        3,
        r#"
        LayerElementUV: 0 {
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "IndexToDirect"
            UV: *2 { a: 0,0 }
            UVIndex: *3 { a: 0,3,0 }
        }
        LayerElementNormal: 0 {
            MappingInformationType: "AllSame"
            ReferenceInformationType: "Direct"
            Normals: *3 { a: 0,0,1 }
        }
        LayerElementColor: 0 {
            MappingInformationType: "None"
            ReferenceInformationType: "Direct"
            Colors: *4 { a: 1,0,0,1 }
        }
        "#,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("bad-layer.fbx", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("LayerElementUV"));
    let report = importer(ImportMode::Lenient)
        .read_bytes("bad-layer.fbx", input.as_bytes())
        .unwrap();
    let part = &report.scene.meshes[0].primitives[0];
    assert!(part.texcoords.is_empty());
    assert!(part.colors.is_empty());
    assert_eq!(part.normals.as_ref().unwrap().values, [[0.0, 0.0, 1.0]; 3]);
    for name in ["LayerElementUV", "LayerElementColor"] {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "fbx.geometry.layer" && d.message.contains(name))
        );
    }
}

#[test]
fn material_values_that_vary_within_a_polygon_require_recovery() {
    let input = mesh(
        "0,1,-3",
        3,
        r#"
        LayerElementMaterial: 0 {
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            Materials: *3 { a: 0,1,0 }
        }
        "#,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("material.fbx", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("no single material slot"));
    let report = importer(ImportMode::Lenient)
        .read_bytes("material.fbx", input.as_bytes())
        .unwrap();
    let scene = &report.scene;
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.face_count(), 1);
    assert_eq!(
        scene[primitive.material.unwrap()].name.as_deref(),
        Some("First")
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "fbx.geometry.material")
    );
}

#[test]
fn split_vertices_and_indices_count_against_the_import_limits() {
    let input = mesh(
        "0,1,-3,0,2,-4",
        6,
        r#"
        LayerElementMaterial: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "IndexToDirect"
            Materials: *2 { a: 1,0 }
        }
        "#,
    );
    for resource in ["vertices", "indices"] {
        let limits = ImportLimits {
            max_vertices: if resource == "vertices" { 5 } else { 6 },
            max_indices: if resource == "indices" { 5 } else { 6 },
            ..ImportLimits::default()
        };
        let error = importer(ImportMode::Strict)
            .with_limits(limits)
            .read_bytes("limits.fbx", input.as_bytes())
            .unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, maximum: 5, actual: 6 } if *actual == resource),
            "{error}"
        );
    }
}

#[test]
fn polygon_control_point_indices_are_bounds_checked_in_both_modes() {
    let input = mesh("0,1,-9223372036854775808", 3, "");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode)
            .read_bytes("bad-corner.fbx", input.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains("control point outside Vertices"));
    }
}

#[test]
fn lenient_polygon_repair_keeps_original_face_addresses() {
    let input = mesh(
        "-5,0,-2,0,1,2",
        6,
        r#"
        LayerElementColor: 0 {
            MappingInformationType: "ByPolygon"
            ReferenceInformationType: "Direct"
            Colors: *12 { a: 0,0,1,1,1,0,0,1,0,1,0,1 }
        }
        "#,
    );
    let error = importer(ImportMode::Strict)
        .read_bytes("bad-face.fbx", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("PolygonVertexIndex"));
    let report = importer(ImportMode::Lenient)
        .read_bytes("bad-face.fbx", input.as_bytes())
        .unwrap();
    let parts = &report.scene.meshes[0].primitives;
    assert_eq!(parts.len(), 3);
    for (topology, indices, color) in [
        (TopologyKind::Points, &[0][..], [0.0, 0.0, 1.0, 1.0]),
        (TopologyKind::Lines, &[0, 1][..], [1.0, 0.0, 0.0, 1.0]),
        (
            TopologyKind::Triangles,
            &[0, 1, 2][..],
            [0.0, 1.0, 0.0, 1.0],
        ),
    ] {
        let part = parts.iter().find(|part| part.topology == topology).unwrap();
        assert_eq!(part.indices.as_deref(), Some(indices));
        assert_eq!(part.colors[0].domain, AttributeDomain::Face);
        assert_eq!(part.colors[0].values, [color]);
    }
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == "fbx.geometry.polygon")
            .count(),
        1
    );
}

#[test]
fn empty_and_all_hard_smoothing_layers_allow_a_missing_edge_table() {
    let layer = |data: &str| {
        format!(
            r#"
        LayerElementSmoothing: 0 {{
            MappingInformationType: "ByEdge"
            ReferenceInformationType: "Direct"
            {data}
        }}
        "#
        )
    };
    for (data, expected) in [("", None), ("Smoothing: *3 { a: 0,0,0 }", Some(&[0][..]))] {
        let input = mesh("0,1,-3", 3, &layer(data));
        let report = importer(ImportMode::Strict)
            .read_bytes("smoothing.fbx", input.as_bytes())
            .unwrap();
        assert_eq!(
            report.scene.meshes[0].primitives[0]
                .smoothing_groups
                .as_deref(),
            expected
        );
    }
    let input = mesh("0,1,-3", 3, &layer("Smoothing: *3 { a: 0,1,0 }"));
    let error = importer(ImportMode::Strict)
        .read_bytes("smoothing.fbx", input.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("requires an Edges table"));
}
