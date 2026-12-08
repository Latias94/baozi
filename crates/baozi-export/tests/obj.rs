use baozi_core::{
    AlphaMode, AttributeDomain, AuthoredTransform, Axis, BlendMode, ClearcoatFactors,
    FrontFaceWinding, GeometryRoleFlags, Image, ImageData, ImageId, LegacyMaterial, LogicalMesh,
    Material, MaterialId, MeshId, MeshInstance, MeshInstanceId, MetadataValue, Node, NodeId,
    PbrMetallicRoughness, Primitive, Scene, ShadingModel, TexcoordChannel, TexcoordValues, Texture,
    TextureBinding, TextureId, TextureRole, TextureTransform, TopologyKind, TypedAttribute,
    UvOrigin, Vec2, Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, Exporter};

fn mesh_scene(primitive: Primitive) -> Scene {
    Scene {
        meshes: vec![{
            let mut mesh = LogicalMesh::new(vec![primitive]);
            mesh.name = Some("front panel".into());
            mesh
        }],
        ..Scene::default()
    }
}

fn triangle() -> Primitive {
    Primitive::new(
        TopologyKind::Triangles,
        vec![[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
    )
}

#[test]
fn exports_visual_solids_and_unplaced_meshes_without_collider_only_instances() {
    let mut scene = mesh_scene(triangle());
    for (name, role) in [
        ("collider", GeometryRoleFlags::COLLIDER_ONLY),
        ("visual", GeometryRoleFlags::VISUAL),
        ("solid", GeometryRoleFlags::SOLID_DEFAULT),
    ] {
        let mut mesh = LogicalMesh::new(vec![triangle()]);
        mesh.name = Some(if role.is_visual() {
            name.into()
        } else {
            String::new()
        });
        let mesh = scene.add_mesh(mesh);
        let mut node = Node::new();
        node.name = Some(name.into());
        let node = scene.add_root_node(node);
        let instance = scene.add_mesh_instance(node, mesh).unwrap();
        scene[instance].collision_role = role;
    }

    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("visual.obj", &scene)
        .unwrap();

    assert!(report.diagnostics.is_empty(), "{report:?}");
    let text = String::from_utf8(bytes).unwrap();
    let objects: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("o "))
        .collect();
    assert_eq!(objects, ["visual", "solid", "front panel"]);
    let faces: Vec<_> = text.lines().filter(|line| line.starts_with("f ")).collect();
    assert_eq!(faces, ["f 1 2 3", "f 4 5 6", "f 7 8 9"]);
}

#[test]
fn polygons_use_independent_corner_indices_and_shared_vertices() {
    let mut scene = mesh_scene({
        let mut primitive = Primitive::new(
            TopologyKind::Polygons,
            vec![
                [0.0f32, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 1.0, 0.0],
            ]
            .into(),
        );
        primitive.indices = Some(vec![0, 1, 2, 3, 1, 4, 5, 2]);
        primitive.polygon_face_sizes = Some(vec![4, 4]);
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec3(vec![
                [0.0, 0.25, 0.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 2.0],
                [0.0, 1.0, 3.0],
                [0.5, 0.0, 4.0],
                [1.0, 0.0, 5.0],
                [1.0, 1.0, 6.0],
                [0.5, 1.0, 7.0],
            ]),
        }];
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Face,
            values: vec![[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]],
        });
        primitive.smoothing_groups = Some(vec![42, 0]);
        primitive
    });
    scene.meshes.push({
        let mut mesh = LogicalMesh::new(vec![{
            let mut primitive = triangle();
            primitive.normals = Some(TypedAttribute {
                domain: AttributeDomain::Vertex,
                values: vec![[0.0, 0.0, 1.0]; 3],
            });
            primitive
        }]);
        mesh.name = Some("back panel".into());
        mesh
    });
    scene.space.uv_origin = Some(UvOrigin::TopLeft);

    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("panels.obj", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(
        text.lines().filter(|line| line.starts_with("v ")).count(),
        9
    );
    assert!(text.contains("o front panel\n"));
    assert!(text.contains("vt 0 0.75 0\n"));
    assert!(text.contains("s 42\nf 1/1/1 2/2/1 3/3/1 4/4/1\n"));
    assert!(text.contains("s off\nf 2/5/2 5/6/2 6/7/2 3/8/2\n"));
    assert!(text.contains("o back panel\n"));
    assert!(text.contains("f 7//3 8//4 9//5\n"));
}

#[test]
fn baked_mirrors_keep_winding_and_corner_lanes_aligned() {
    let mut scene = mesh_scene({
        let mut primitive = triangle();
        primitive.normals = Some(TypedAttribute {
            domain: AttributeDomain::Corner,
            values: vec![[1.0, 1.0, 0.0]; 3],
        });
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Corner,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }];
        primitive
    });
    scene.roots.push(NodeId(0));
    scene.nodes.push({
        let mut node = Node::default();
        node.name = Some("front panel".into());
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(4.0, 0.0, 0.0),
            rotation: Default::default(),
            scale: Vec3::new(-2.0, 1.0, 1.0),
        };
        node.mesh_instances = vec![MeshInstanceId(0)];
        node
    });
    scene
        .mesh_instances
        .push(MeshInstance::new(MeshId(0), NodeId(0)));
    let exporter = Exporter::default().with_mode(ExportMode::Strict);
    let (bytes, _) = exporter.export_to_bytes("baked.obj", &scene).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("v 4 0 0\nv 2 0 0\nv 4 1 0\n"));
    assert!(text.contains("f 1/1/1 3/3/3 2/2/2\n"));
    let normal: Vec<f32> = text
        .lines()
        .find_map(|line| line.strip_prefix("vn "))
        .unwrap()
        .split_ascii_whitespace()
        .map(|value| value.parse().unwrap())
        .collect();
    assert!((normal[0] + 0.447_213_6).abs() < 1e-6);
    assert!((normal[1] - 0.894_427_2).abs() < 1e-6);
    assert_eq!(normal[2], 0.0);

    scene.space.front_face_winding = Some(FrontFaceWinding::Clockwise);
    let (bytes, _) = exporter.export_to_bytes("baked.obj", &scene).unwrap();
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("f 1/1/1 2/2/2 3/3/3\n")
    );
}

#[test]
fn obj_text_keeps_f64_coordinates_and_literal_object_names() {
    let positions = [
        [f64::from(0.1f32), 0.0, 0.0],
        [1.000_000_000_000_000_2, 0.0, 0.0],
        [0.0, f64::from_bits(1), 0.0],
    ];
    let mut scene = mesh_scene(Primitive::new(
        TopologyKind::Triangles,
        positions.to_vec().into(),
    ));
    let name = "panel \"α\" \\ spare";
    scene.meshes[0].name = Some(name.into());
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("precise.obj", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let text = String::from_utf8(bytes).unwrap();
    assert!(
        text.lines()
            .any(|line| line.strip_prefix("o ") == Some(name))
    );
    for (row, expected) in text
        .lines()
        .filter_map(|line| line.strip_prefix("v "))
        .zip(positions)
    {
        let mut fields = row.split_ascii_whitespace();
        let actual = std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
        assert_eq!(actual, expected);
        assert!(fields.next().is_none());
    }
}

#[test]
fn mtl_keeps_legacy_and_pbr_factors_and_shares_a_packed_texture_sidecar() {
    let mut scene = mesh_scene({
        let mut primitive = triangle();
        primitive.material = Some(MaterialId(1));
        primitive.texcoords = vec![TexcoordChannel {
            name: None,
            domain: AttributeDomain::Vertex,
            values: TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        }];
        primitive
    });
    scene.space.uv_origin = Some(UvOrigin::TopLeft);
    scene.meshes[0].primitives.push({
        let mut primitive = triangle();
        primitive.material = Some(MaterialId(0));
        primitive
    });
    scene.meshes[0].primitives.push(triangle());
    scene.materials = vec![
        {
            let mut material = Material::default();
            material.name = Some("old paint".into());
            material.shading_model = ShadingModel::LegacyPhong;
            material.legacy = Some(LegacyMaterial {
                ambient: [0.125; 3],
                emissive: [0.0625; 3],
                shininess: 32.0,
                optical_density: Some(1.5),
                ..LegacyMaterial::default()
            });
            material.ior = Some(1.5);
            material
        },
        {
            let mut material = Material::default();
            material.name = Some("clear paint".into());
            material.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
            material.pbr_metallic_roughness = Some(PbrMetallicRoughness {
                base_color: [0.5, 0.25, 1.0, 0.75],
                metallic: 0.625,
                roughness: 0.375,
            });
            material.clearcoat = Some(ClearcoatFactors {
                factor: 0.5,
                roughness: 0.25,
            });
            material.bindings.push({
                let mut binding = TextureBinding::new(TextureRole::MetallicRoughness, TextureId(0));
                binding.transform = TextureTransform {
                    offset: Vec2::new(0.25, 0.125),
                    scale: Vec2::new(2.0, 0.5),
                    ..TextureTransform::IDENTITY
                };
                binding
            });
            material
        },
    ];
    let image_bytes = b"\x89PNG\r\n\x1a\nfixture";
    scene.images.push(Image::new(ImageData::Encoded {
        bytes: image_bytes.as_slice().into(),
        media_type: None,
        uri: Some("../../source".into()),
    }));
    scene.textures.push(Texture::new(ImageId(0)));
    let mut assets = Vec::new();
    let report = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_sink("sample.obj", &scene, |name: &str, bytes: &[u8]| {
            assets.push((name.to_owned(), bytes.to_vec()));
            Ok(())
        })
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let image = assets
        .iter()
        .find(|(name, _)| name.ends_with(".png"))
        .unwrap();
    assert_eq!(image.0, "sample_image_0.png");
    assert_eq!(image.1, image_bytes);
    assert_eq!(assets.len(), 3);
    let library = assets
        .iter()
        .find(|(name, _)| name == "sample.mtl")
        .unwrap();
    let mtl = std::str::from_utf8(&library.1).unwrap();
    assert!(mtl.contains("newmtl old paint\nKa 0.125 0.125 0.125\n"));
    assert!(mtl.contains("Ke 0.0625 0.0625 0.0625\n"));
    assert!(mtl.contains("Ns 32\n"));
    assert!(mtl.contains("Ni 1.5\n"));
    assert!(mtl.contains("newmtl clear paint\n"));
    assert!(mtl.contains("Kd 0.5 0.25 1\n"));
    assert!(mtl.contains("d 0.75\n"));
    assert!(mtl.contains("Pr 0.375\nPm 0.625\n"));
    assert!(mtl.contains("Pc 0.5\nPcr 0.25\n"));
    assert!(mtl.contains("map_Pm -o 0.25 0.375 -s 2 0.5 -imfchan b sample_image_0.png\n"));
    assert!(mtl.contains("map_Pr -o 0.25 0.375 -s 2 0.5 -imfchan g sample_image_0.png\n"));
    let (name, primary) = assets.last().unwrap();
    assert_eq!(name, "sample.obj");
    let obj = std::str::from_utf8(primary).unwrap();
    assert!(obj.starts_with("mtllib sample.mtl\n"));
    assert!(obj.contains("usemtl clear paint\n"));
    assert!(obj.contains("usemtl old paint\n"));
    assert!(obj.contains("usemtl\nf 7 8 9\n"));
}

#[test]
fn strict_rejects_lost_fields_before_writing_and_lenient_keeps_geometry() {
    let mut scene = mesh_scene(triangle());
    scene.meshes[0].primitives[0].material = Some(MaterialId(0));
    scene.materials.push(Material::default());
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let mut bytes = Vec::new();
    let error = strict
        .export_to_writer("mesh.obj", &scene, &mut bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "obj.material_sidecars",
            ..
        }
    ));
    assert!(bytes.is_empty());

    scene.materials[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
    let mut delivered = Vec::new();
    let error = strict
        .export_to_sink("mesh.obj", &scene, |name: &str, _: &[u8]| {
            delivered.push(name.to_owned());
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "obj.material_alpha",
            ..
        }
    ));
    assert!(delivered.is_empty());

    scene.meshes[0].name = Some("head\nusemtl injected".into());
    scene.space.up_axis = Some(Axis::PosY);
    let (bytes, report) = Exporter::default()
        .export_to_bytes("mesh.obj", &scene)
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("o head_usemtl injected\n"));
    assert!(!text.lines().any(|line| line.starts_with("usemtl")));
    assert!(text.contains("f 1 2 3\n"));
    for code in ["obj.scene_space", "obj.name", "obj.material_sidecars"] {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
    }
}

#[test]
fn repeated_placements_keep_their_sanitized_object_names() {
    let mut scene = mesh_scene(triangle());
    scene.meshes[0].name = Some("main\npanel".into());
    let root = scene.add_root_node(Node::new());
    let placed = scene.add_mesh_instance(root, MeshId(0)).unwrap();
    scene[placed].instance_transforms = Some(vec![AuthoredTransform::IDENTITY; 2]);
    let mut named = Node::new();
    named.name = Some("other\npanel".into());
    let named = scene.add_root_node(named);
    scene.add_mesh_instance(named, MeshId(0)).unwrap();

    let (bytes, report) = Exporter::default()
        .export_to_bytes("panels.obj", &scene)
        .unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let names: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("o "))
        .collect();
    assert_eq!(names, ["main_panel", "main_panel", "other_panel"]);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|warning| warning.code == "obj.name")
    );
}

#[test]
fn obj_reports_an_explicit_empty_mesh_name() {
    let mut scene = mesh_scene(triangle());
    scene.meshes[0].name = Some(String::new());
    let (bytes, report) = Exporter::default()
        .export_to_bytes("mesh.obj", &scene)
        .unwrap();
    assert!(bytes.starts_with(b"o\n"));
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "obj.object_name");

    let mut bytes = Vec::new();
    let error = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_writer("mesh.obj", &scene, &mut bytes)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ExportErrorKind::UnsupportedFeature {
            code: "obj.object_name",
            ..
        }
    ));
    assert!(bytes.is_empty());
}

#[test]
fn obj_reports_names_of_parent_and_empty_nodes_it_cannot_write() {
    let mut scene = mesh_scene(triangle());
    scene.roots = vec![NodeId(0), NodeId(2)];
    scene.nodes = vec![
        {
            let mut node = Node::new();
            node.children = vec![NodeId(1)];
            node
        },
        {
            let mut node = Node::new();
            node.parent = Some(NodeId(0));
            node.mesh_instances = vec![MeshInstanceId(0)];
            node
        },
        Node::default(),
    ];
    scene
        .mesh_instances
        .push(MeshInstance::new(MeshId(0), NodeId(1)));

    let strict = Exporter::default().with_mode(ExportMode::Strict);
    for (index, name) in [(0, "parent"), (2, "empty node"), (1, "")] {
        scene.nodes[index].name = Some(name.into());
        let mut bytes = Vec::new();
        let error = strict
            .export_to_writer("nodes.obj", &scene, &mut bytes)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "obj.node_name",
                ..
            }
        ));
        assert!(bytes.is_empty());
        let (bytes, report) = Exporter::default()
            .export_to_bytes("nodes.obj", &scene)
            .unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with("o "))
                .collect::<Vec<_>>(),
            ["o front panel"]
        );
        assert!(text.contains("f 1 2 3\n"));
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(report.diagnostics[0].code, "obj.node_name");
        scene.nodes[index].name = None;
    }
}

#[test]
fn only_obj_can_exempt_its_reconstructible_object_metadata() {
    let mut scene = mesh_scene(triangle());
    scene.meshes[0]
        .metadata
        .insert("obj:ordinal".into(), MetadataValue::Uint(0));
    scene.meshes[0].metadata.insert(
        "obj:object".into(),
        MetadataValue::String("front panel".into()),
    );
    let strict = Exporter::default().with_mode(ExportMode::Strict);
    let (_, report) = strict.export_to_bytes("object.obj", &scene).unwrap();
    assert!(report.diagnostics.is_empty());

    #[cfg(any(feature = "format-ply", feature = "format-stl"))]
    for filename in [
        #[cfg(feature = "format-ply")]
        "object.ply",
        #[cfg(feature = "format-stl")]
        "object.stl",
    ] {
        let mut bytes = Vec::new();
        let error = strict
            .export_to_writer(filename, &scene, &mut bytes)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "export.metadata",
                ..
            }
        ));
        assert!(bytes.is_empty());
    }
}
