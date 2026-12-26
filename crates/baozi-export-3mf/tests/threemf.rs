use baozi_core::{
    AlphaMode, AnimationClip, AttributeDomain, AuthoredTransform, BlendMode, Camera, ColorChannel,
    ColorInterpretation, FrontFaceWinding, Handedness, Image, ImageData, Light, LightKind,
    LogicalMesh, Mat4, Material, MetadataValue, MipmapFilter, MorphTargetDeltas, MorphTargetInfo,
    Node, PbrMetallicRoughness, Primitive, Quat, Sampler, Scene, SceneSpace, Skin, TexcoordChannel,
    TexcoordValues, TexelFilter, Texture, TextureAddressMode, TextureBinding, TextureRole,
    TopologyKind, Vec3,
};
use baozi_export::{ExportErrorKind, ExportMode, ExportRegistry, Exporter};
use baozi_export_3mf::{ThreeMfCompression, ThreeMfExportOptions, ThreeMfExporter};
use baozi_format_3mf::ThreeMfImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, FormatRegistry, ImportLimits, ImportMode, Importer, ZipAssetIo,
};
use quick_xml::{Reader, events::Event};

const TRIANGLE: [[f64; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 248, 15, 4, 0, 9, 251, 3,
    253, 251, 94, 107, 43, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const JPEG: &[u8] = &[
    255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0, 8,
    6, 6, 7, 6, 5, 8, 7, 7, 7, 9, 9, 8, 10, 12, 20, 13, 12, 11, 11, 12, 25, 18, 19, 15, 20, 29, 26,
    31, 30, 29, 26, 28, 28, 32, 36, 46, 39, 32, 34, 44, 35, 28, 28, 40, 55, 41, 44, 48, 49, 52, 52,
    52, 31, 39, 57, 61, 56, 50, 60, 46, 51, 52, 50, 255, 192, 0, 11, 8, 0, 1, 0, 1, 1, 1, 17, 0,
    255, 196, 0, 20, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 255, 196, 0, 20, 16, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 218, 0, 8, 1, 1, 0, 0, 63, 0, 31, 255,
    217,
];

fn exporter(mode: ExportMode) -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(ThreeMfExporter).unwrap();
    Exporter::new(registry).with_mode(mode)
}

fn import(bytes: &[u8]) -> Scene {
    let mut registry = FormatRegistry::new();
    registry.register(ThreeMfImporter).unwrap();
    let report = Importer::new(registry)
        .with_mode(ImportMode::Strict)
        .read_bytes("part.3mf", bytes)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    report.scene
}

fn model_xml(bytes: &[u8]) -> String {
    let package = ZipAssetIo::from_bytes(bytes.into(), &ImportLimits::default()).unwrap();
    let part = AssetPath::new("3D/3dmodel.model").unwrap();
    let AssetHandle::Bytes(xml) = package.open(&part).unwrap() else {
        panic!("expected buffered model XML")
    };
    std::str::from_utf8(&xml).unwrap().to_owned()
}

fn triangle() -> Primitive {
    Primitive::new(TopologyKind::Triangles, TRIANGLE.to_vec().into())
}

#[test]
fn manufacturing_build_omits_overlays_and_collision_proxies() {
    use baozi_core::GeometryRoleFlags as Roles;

    let mut solid = Primitive::new(
        TopologyKind::Triangles,
        vec![
            [0.0_f64, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]
        .into(),
    );
    solid.indices = Some(vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]);
    let mut scene = native(vec![solid.clone()]);
    let root = scene.add_root_node(Node::new());
    let mesh = scene.meshes_iter().next().unwrap().0;
    scene.add_mesh_instance(root, mesh).unwrap();
    let card = scene.add_mesh(LogicalMesh::new(vec![triangle()]));
    let proxy = scene.add_mesh(LogicalMesh::new(vec![solid]));
    for (mesh, role) in [(card, Roles::DECAL_OVERLAY), (proxy, Roles::COLLIDER_ONLY)] {
        let instance = scene.add_mesh_instance(root, mesh).unwrap();
        scene[instance].collision_role = role;
    }

    let (package, _) = exporter(ExportMode::Lenient)
        .export_to_bytes("part.3mf", &scene)
        .unwrap();
    let imported = import(&package);
    assert_eq!(imported.meshes.len(), 1);
    assert_eq!(imported.meshes[0].primitives[0].face_count(), 4);
}

fn native(primitives: Vec<Primitive>) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    scene.add_mesh(LogicalMesh::new(primitives));
    scene
}

fn assert_strict_loss(scene: &Scene, expected: &str) {
    let mut out = Vec::new();
    let error = exporter(ExportMode::Strict)
        .export_to_writer("part.3mf", scene, &mut out)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::UnsupportedFeature { code, .. } if *code == expected),
        "{error:?}"
    );
    assert!(out.is_empty());
}

#[test]
fn visibility_loss_keeps_component_geometry_in_lenient_mode() {
    let mut scene = native(vec![triangle()]);
    let mesh = scene.meshes_iter().next().unwrap().0;
    let root = scene.add_root_node(Node::new());
    let child = scene.add_child_node(root, Node::new()).unwrap();
    scene.add_mesh_instance(child, mesh).unwrap();

    let (visible, report) = exporter(ExportMode::Strict)
        .export_to_bytes("part.3mf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());

    scene[root].visible = false;
    assert_strict_loss(&scene, "export.visibility");
    let (hidden, report) = exporter(ExportMode::Lenient)
        .export_to_bytes("part.3mf", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "export.visibility");
    assert_eq!(model_xml(&hidden), model_xml(&visible));
}

#[test]
fn shared_geometry_and_row_vector_placements_roundtrip_in_native_units() {
    let mut primitive = triangle();
    let coordinate = 1.000_000_000_000_000_2_f64;
    primitive.positions = vec![TRIANGLE[0], [coordinate, 0., 0.], TRIANGLE[2]].into();
    let mut scene = native(vec![primitive]);
    scene.space.unit_scale_to_meters = Some(0.0254);
    let mesh = scene.meshes_iter().next().unwrap().0;
    let matrix = Mat4::from_cols_array_2d([
        [0., 1., 0., 0.],
        [-2., 0., 0., 0.],
        [0.25, 0., 3., 0.],
        [5., 6., 7., 1.],
    ]);
    let mut root = Node::new();
    root.name = Some("frame & <bed>".into());
    root.transform = AuthoredTransform::Matrix(matrix);
    let root = scene.add_root_node(root);
    let first = scene.add_child_node(root, Node::new()).unwrap();
    let mut second = Node::new();
    second.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [-4., 2., 3., 1.],
    ]));
    let second = scene.add_child_node(root, second).unwrap();
    scene.add_mesh_instance(first, mesh).unwrap();
    scene.add_mesh_instance(second, mesh).unwrap();

    let (bytes, report) = exporter(ExportMode::Strict)
        .export_to_bytes("part.3mf", &scene)
        .unwrap();
    assert_eq!(report.format.id, "3mf");
    assert!(report.diagnostics.is_empty());
    assert!(report.written_sidecars.is_empty());
    let model = model_xml(&bytes);
    assert_eq!(model.matches("<mesh>").count(), 1);
    assert!(model.contains(r#"transform="0 1 0 -2 0 0 0.25 0 3 5 6 7""#));
    let after = import(&bytes);
    assert_eq!(after.space, scene.space);
    assert_eq!(after.meshes.len(), 1);
    assert_eq!(
        after.meshes[0].primitives[0].positions.get_f64(1)[0],
        coordinate
    );
    assert_eq!(after.nodes.len(), 3);
    assert_eq!(after.nodes[0].name, scene[root].name);
    assert_eq!(after.nodes[0].transform.to_matrix(), matrix);
    assert_eq!(after.nodes[2].transform, scene[second].transform);
    assert_eq!(
        after.compute_world_transforms(),
        scene.compute_world_transforms()
    );
    assert_eq!(after.mesh_instances.len(), 2);
    assert!(
        after
            .mesh_instances
            .iter()
            .all(|instance| instance.mesh == mesh)
    );
}

#[test]
fn open_mesh_reuses_one_surface_object_across_requested_roles() {
    for roles in [
        ["model", "surface"],
        ["surface", "model"],
        ["model", "solidsupport"],
    ] {
        let mut scene = native(vec![triangle()]);
        let mesh = scene.meshes_iter().next().unwrap().0;
        for (role, transform) in roles.into_iter().zip([
            AuthoredTransform::IDENTITY,
            AuthoredTransform::Trs {
                translation: Vec3::new(1., 0., 0.),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            },
        ]) {
            let mut node = Node::new();
            node.transform = transform;
            node.metadata
                .insert("3mf:type".into(), MetadataValue::String(role.into()));
            let node = scene.add_root_node(node);
            scene.add_mesh_instance(node, mesh).unwrap();
        }

        let (bytes, report) = exporter(ExportMode::Lenient)
            .export_to_bytes("roles.3mf", &scene)
            .unwrap();
        assert_eq!(model_xml(&bytes).matches("<mesh>").count(), 1, "{roles:?}");
        let codes: Vec<_> = report.diagnostics.iter().map(|loss| loss.code).collect();
        assert_eq!(codes, ["3mf.object_type"], "{roles:?}");

        let after = import(&bytes);
        assert_eq!(after.meshes.len(), 1);
        assert_eq!(after.mesh_instances.len(), 2);
        assert!(after.mesh_instances.iter().all(|item| item.mesh == mesh));
        assert_eq!(
            after.compute_world_transforms(),
            scene.compute_world_transforms()
        );
        for &node in &after.roots {
            assert_eq!(
                after[node].metadata["3mf:type"],
                MetadataValue::String("surface".into())
            );
        }
        assert_strict_loss(&scene, "3mf.object_type");
    }
}

#[test]
fn unsupported_topology_fails_before_a_write_and_lenient_preserves_the_triangles() {
    let lines = Primitive::new(TopologyKind::Lines, TRIANGLE[..2].to_vec().into());
    let scene = native(vec![triangle(), lines]);
    assert_strict_loss(&scene, "3mf.topology");
    let (bytes, report) = exporter(ExportMode::Lenient)
        .export_to_bytes("part.3mf", &scene)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|loss| loss.code == "3mf.topology")
    );
    let after = import(&bytes);
    assert_eq!(after.meshes[0].primitives.len(), 1);
    assert_eq!(
        after.meshes[0].primitives[0].positions.as_f64().unwrap(),
        TRIANGLE
    );
}

#[test]
fn nonuniform_corner_properties_write_both_indices_and_roundtrip() {
    let mut colored = Primitive::new(
        TopologyKind::Triangles,
        [TRIANGLE[0], TRIANGLE[1], TRIANGLE[2], [0., 0., 1.]]
            .to_vec()
            .into(),
    );
    colored.indices = Some(vec![0, 1, 2, 0, 2, 3, 0, 3, 1]);
    let red = [1., 0., 0., 1.];
    let blue = [0., 0., 1., 1.];
    let colors = [[red, red, blue], [red, blue, red], [blue; 3]].concat();
    colored.colors.push(ColorChannel::new(
        AttributeDomain::Corner,
        ColorInterpretation::LinearColor,
        colors.clone(),
    ));
    let scene = native(vec![colored]);
    let (bytes, report) = exporter(ExportMode::Strict)
        .export_to_bytes("corners.3mf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(
        import(&bytes).meshes[0].primitives[0].colors[0].values,
        colors
    );

    let model = model_xml(&bytes);
    let mut xml = Reader::from_str(&model);
    let mut indices = Vec::new();
    loop {
        match xml.read_event().unwrap() {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == "triangle" => {
                indices.push(["p1", "p2", "p3"].map(|key| {
                    tag.try_get_attribute(key)
                        .unwrap()
                        .map(|attr| attr.value.parse::<u32>().unwrap())
                }));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(
        indices,
        [
            [Some(0), Some(0), Some(1)],
            [Some(0), Some(1), Some(0)],
            [Some(1), None, None],
        ]
    );
}

#[test]
fn overlapping_material_runs_are_written_in_primitive_and_face_order() {
    let mut scene = native(Vec::new());
    let [red, blue] =
        [("Red", [1., 0., 0., 1.]), ("Blue", [0., 0., 1., 1.])].map(|(name, base_color)| {
            let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
                base_color,
                metallic: 0.,
                roughness: 1.,
            });
            material.name = Some(name.into());
            scene.add_material(material)
        });
    let [origin, east, north] = TRIANGLE;
    let faces = [
        [origin, east, north],
        [east, north, origin],
        [origin, east, north],
        [north, origin, east],
    ];
    for (material, corners) in [(red, &faces[..2]), (blue, &faces[2..3]), (red, &faces[3..])] {
        let vertices: Vec<_> = corners.iter().flatten().copied().collect();
        let mut primitive = Primitive::new(TopologyKind::Triangles, vertices.into());
        primitive.material = Some(material);
        scene.meshes[0].primitives.push(primitive);
    }
    let (bytes, report) = exporter(ExportMode::Strict)
        .export_to_bytes("overlap.3mf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let model = model_xml(&bytes);
    let mut xml = Reader::from_str(&model);
    let mut properties = Vec::new();
    loop {
        match xml.read_event().unwrap() {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == "triangle" => {
                let prop = tag.try_get_attribute("p1").unwrap().unwrap();
                properties.push(prop.value.parse::<u32>().unwrap());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert_eq!(properties, [0, 0, 1, 0]);

    let after = import(&bytes);
    let runs = &after.meshes[0].primitives;
    let names: Vec<_> = runs
        .iter()
        .map(|run| after[run.material.unwrap()].name.as_deref())
        .collect();
    assert_eq!(names, [Some("Red"), Some("Blue"), Some("Red")]);
    let actual: Vec<_> = runs
        .iter()
        .flat_map(|run| {
            (0..run.face_count()).map(move |face| {
                run.triangle_corners(face)
                    .unwrap()
                    .map(|corner| run.positions.get_f64(run.vertex_index(corner)))
            })
        })
        .collect();
    assert_eq!(actual, faces);
}

#[test]
fn native_properties_roundtrip_through_the_registry_and_opc() {
    let uv = [[-0.25, 0.5], [2.0, 0.], [0.75, 1.]];
    let mut scene = native(vec![triangle()]);
    let [red, blue, alpha] = [128, 27, 93].map(|byte| f32::from(byte as u8) / 255.0);
    let base_color = [
        ColorInterpretation::srgb_to_linear_channel(red),
        0.,
        1.,
        alpha,
    ];
    let mut base = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        base_color,
        metallic: 0.,
        roughness: 1.,
    });
    base.name = Some("iron & glass \"finish\"\t\r\n".into());
    base.alpha_mode = AlphaMode::Blend(BlendMode::Alpha);
    let material = scene.add_material(base.clone());
    let mut colored = triangle();
    colored.colors.push(ColorChannel::new(
        AttributeDomain::Corner,
        ColorInterpretation::SrgbColor,
        vec![[1., 0., blue, 1.], [0., 1., 0., 1.], [0., 0., 1., 1.]],
    ));
    let mut painted = triangle();
    painted.material = Some(material);
    let mut surfaces = vec![colored, painted];
    let png = scene.add_image(Image::new(ImageData::Encoded {
        bytes: PNG.into(),
        media_type: None,
        uri: Some("../../source.png".into()),
    }));
    let jpeg = scene.add_image(Image::new(ImageData::Encoded {
        bytes: JPEG.into(),
        media_type: Some("image/jpeg".into()),
        uri: None,
    }));
    for (image, filter, mipmap) in [
        (png, TexelFilter::Nearest, MipmapFilter::None),
        (jpeg, TexelFilter::Linear, MipmapFilter::None),
        (png, TexelFilter::Linear, MipmapFilter::Linear),
    ] {
        let mut sampler = Sampler::default();
        sampler.address_u = TextureAddressMode::MirroredRepeat;
        sampler.address_v = TextureAddressMode::ClampToEdge;
        sampler.minification = filter;
        sampler.magnification = filter;
        sampler.mipmap = mipmap;
        let sampler = scene.add_sampler(sampler);
        let mut texture = Texture::new(image);
        texture.sampler = Some(sampler);
        let texture = scene.add_texture(texture);
        let mut material = Material::default();
        material
            .bindings
            .push(TextureBinding::new(TextureRole::BaseColor, texture));
        let mut textured = triangle();
        textured.material = Some(scene.add_material(material));
        textured.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(uv.to_vec()),
        ));
        surfaces.push(textured);
    }
    scene.meshes[0].primitives = surfaces;
    scene.metadata.insert(
        "Description".into(),
        MetadataValue::String("<details>\r\n& \"literal\"".into()),
    );
    let (bytes, report) = exporter(ExportMode::Strict)
        .export_to_bytes("appearance.3MF", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    assert!(report.written_sidecars.is_empty());

    let after = import(&bytes);
    assert_eq!(after.metadata, scene.metadata);
    assert_eq!(after.meshes.len(), 1);
    let [colors, painted, nearest, smooth, auto] = after.meshes[0].primitives.as_slice() else {
        panic!("expected color, base material, and three textures");
    };
    assert_eq!(
        colors.colors[0].values[0],
        [1., 0., ((blue + 0.055) / 1.055).powf(2.4), 1.]
    );
    assert_eq!(
        colors.colors[0].values[1..],
        [[0., 1., 0., 1.], [0., 0., 1., 1.]]
    );
    let paint = &after[painted.material.unwrap()];
    assert_eq!(paint.name, base.name);
    assert_eq!(paint.alpha_mode, base.alpha_mode);
    let actual_color = paint.pbr_metallic_roughness.unwrap().base_color;
    assert!((actual_color[0] - base_color[0]).abs() <= f32::EPSILON);
    assert_eq!(actual_color[1..], base_color[1..]);
    assert_eq!(after.images.len(), 2);
    for (primitive, (payload, mime, filter, mipmap)) in [nearest, smooth, auto].into_iter().zip([
        (PNG, "image/png", TexelFilter::Nearest, MipmapFilter::None),
        (JPEG, "image/jpeg", TexelFilter::Linear, MipmapFilter::None),
        (PNG, "image/png", TexelFilter::Linear, MipmapFilter::Linear),
    ]) {
        assert_eq!(
            primitive.texcoords[0].values,
            TexcoordValues::Vec2(uv.to_vec())
        );
        let binding = after[primitive.material.unwrap()]
            .binding(TextureRole::BaseColor)
            .unwrap();
        let texture = &after[binding.texture];
        let sampler = &after[texture.sampler.unwrap()];
        assert_eq!(
            (sampler.address_u, sampler.address_v),
            (
                TextureAddressMode::MirroredRepeat,
                TextureAddressMode::ClampToEdge
            )
        );
        assert_eq!(
            (sampler.minification, sampler.magnification, sampler.mipmap),
            (filter, filter, mipmap)
        );
        let ImageData::Encoded {
            bytes,
            media_type,
            uri,
        } = &after[texture.image].data
        else {
            panic!("expected a package texture")
        };
        assert_eq!(bytes.as_ref(), payload);
        assert_eq!(media_type.as_deref(), Some(mime));
        assert!(uri.as_deref().unwrap().starts_with("/3D/Textures/"));
    }
    assert_eq!(after.textures[0].image, after.textures[2].image);
    assert_eq!(
        exporter(ExportMode::Strict)
            .export_to_bytes("appearance.3mf", &after)
            .unwrap()
            .0,
        bytes,
    );
}

#[test]
fn xml_compression_levels_preserve_package_contents() {
    let positions = (0..256)
        .flat_map(|x| {
            let x = f64::from(x);
            [[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x, 1.0, 0.0]]
        })
        .collect::<Vec<_>>();
    let scene = native(vec![Primitive::new(
        TopologyKind::Triangles,
        positions.into(),
    )]);
    let write = |exporter: Exporter| exporter.export_to_bytes("part.3mf", &scene).unwrap().0;
    let default = write(exporter(ExportMode::Strict));
    let configured = |level| {
        write(
            exporter(ExportMode::Strict)
                .with_option(ThreeMfExportOptions::default().with_compression(level)),
        )
    };
    assert_eq!(configured(ThreeMfCompression::Fast), default);

    let model = model_xml(&default);
    let balanced = configured(ThreeMfCompression::Balanced);
    let best = configured(ThreeMfCompression::Best);
    assert_eq!(model_xml(&balanced), model);
    assert_eq!(model_xml(&best), model);
    assert!(balanced != default || best != default);
}

#[test]
fn mixed_plain_and_painted_faces_keep_their_appearance_for_each_placement() {
    let mut scene = native(vec![triangle()]);
    let mut colored = triangle();
    colored.colors.push(ColorChannel::new(
        AttributeDomain::Face,
        ColorInterpretation::LinearColor,
        vec![[1., 0., 0., 1.]],
    ));
    scene.meshes[0].primitives.push(colored);
    let mesh = scene.meshes_iter().next().unwrap().0;
    let node = scene.add_root_node(Node::new());
    let instance = scene.add_mesh_instance(node, mesh).unwrap();
    let shifted = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [5., 0., 0., 1.],
    ]));
    scene[instance].instance_transforms = Some(vec![AuthoredTransform::IDENTITY, shifted]);
    let output = exporter(ExportMode::Strict)
        .export_to_bytes("assembly.3mf", &scene)
        .unwrap()
        .0;
    let after = import(&output);
    assert_eq!(after.meshes.len(), 2);
    assert!(after.meshes[0].primitives[0].colors.is_empty());
    assert_eq!(
        after.meshes[1].primitives[0].colors[0].values,
        [[1., 0., 0., 1.]; 3]
    );
    let worlds = after.compute_world_transforms();
    let placements: Vec<_> = after
        .placements(&worlds)
        .map(|placement| (placement.mesh, placement.transform))
        .collect();
    assert_eq!(
        placements,
        [
            (0.into(), Mat4::IDENTITY),
            (1.into(), Mat4::IDENTITY),
            (0.into(), shifted.to_matrix()),
            (1.into(), shifted.to_matrix())
        ]
    );
}

#[test]
fn authored_space_converts_axes_winding_transform_and_uvs_together() {
    let mut scene = native(vec![triangle()]);
    scene.space = SceneSpace {
        handedness: Some(Handedness::LeftHanded),
        front_face_winding: Some(FrontFaceWinding::Clockwise),
        ..SceneSpace::GLTF
    };
    let mesh = scene.meshes_iter().next().unwrap().0;
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: PNG.into(),
        media_type: None,
        uri: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::default();
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    let material = scene.add_material(material);
    let primitive = &mut scene[mesh].primitives[0];
    primitive.material = Some(material);
    primitive.texcoords.push(TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0., 0.], [1., 0.25], [1., 0.75]]),
    ));
    let mut root = Node::new();
    root.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [4., 5., 6., 1.],
    ]));
    let root = scene.add_root_node(root);
    scene.add_mesh_instance(root, mesh).unwrap();
    let output = exporter(ExportMode::Strict)
        .export_to_bytes("space.3mf", &scene)
        .unwrap()
        .0;
    let after = import(&output);
    assert_eq!(after.space, SceneSpace::BLENDER);
    let primitive = &after.meshes[0].primitives[0];
    assert_eq!(
        primitive.positions.as_f64().unwrap(),
        [[0., 0., 0.], [0., 0., 1.], [-1., 0., 0.]]
    );
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0., 1.], [1., 0.25], [1., 0.75]])
    );
    assert_eq!(
        after.nodes[0]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        Vec3::new(-4., -6., 5.)
    );

    let TexcoordValues::Vec2(uv) = &mut scene[mesh].primitives[0].texcoords[0].values else {
        unreachable!();
    };
    // Subtracting this value from one rounds in both directions to the original magnitude.
    uv[0][1] = 33_554_432.0;
    assert_strict_loss(&scene, "3mf.uv_precision");
}

#[test]
fn strict_rejects_nonrepresentable_appearance_and_lenient_keeps_the_base_pose() {
    let mut scene = native(vec![triangle()]);
    scene.meshes[0].primitives[0].colors.push(ColorChannel::new(
        AttributeDomain::Vertex,
        ColorInterpretation::LinearColor,
        vec![[1., 0., 0., 0.5]; 3],
    ));
    assert_strict_loss(&scene, "3mf.color_alpha");
    scene.meshes[0].primitives[0].colors[0]
        .values
        .fill([0.5, 0., 0., 1.]);
    assert_strict_loss(&scene, "3mf.color_precision");
    scene.meshes[0].primitives[0].colors.clear();

    let material = scene.add_material(Material::pbr_metallic_roughness(
        PbrMetallicRoughness::default(),
    ));
    scene.meshes[0].primitives[0].material = Some(material);
    assert_strict_loss(&scene, "3mf.material_lobes");
    scene[material]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap()
        .metallic = 0.;
    let image = scene.add_image(Image::new(ImageData::External {
        uri: "photo.jpg".into(),
        media_type: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    scene[material]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    scene.meshes[0].primitives[0]
        .texcoords
        .push(TexcoordChannel::new(
            AttributeDomain::Vertex,
            TexcoordValues::Vec2(vec![[0., 0.]; 3]),
        ));
    assert_strict_loss(&scene, "3mf.image");

    let root = scene.add_root_node(Node::new());
    let mesh = scene.meshes_iter().next().unwrap().0;
    scene.add_mesh_instance(root, mesh).unwrap();
    scene[mesh].morph_targets.push(MorphTargetInfo::default());
    scene[mesh].default_morph_weights.push(0.);
    scene[mesh].primitives[0]
        .morph_deltas
        .push(MorphTargetDeltas::default());
    assert_strict_loss(&scene, "3mf.morph_targets");
    scene.add_light(Light::new(LightKind::Directional, [1.; 3], 1.));
    assert_strict_loss(&scene, "3mf.lights");
    scene.add_camera(Camera::default());
    assert_strict_loss(&scene, "3mf.cameras");
    scene.add_skin(Skin::new(vec![root], vec![Mat4::IDENTITY]));
    assert_strict_loss(&scene, "3mf.skins");
    scene.add_animation(AnimationClip::new(1., Vec::new()));
    assert_strict_loss(&scene, "3mf.animations");
    let (bytes, report) = exporter(ExportMode::Lenient)
        .export_to_bytes("base.3mf", &scene)
        .unwrap();
    for code in [
        "3mf.animations",
        "3mf.skins",
        "3mf.cameras",
        "3mf.lights",
        "3mf.morph_targets",
        "3mf.image",
    ] {
        assert!(
            report.diagnostics.iter().any(|loss| loss.code == code),
            "{code}"
        );
    }
    assert_eq!(
        import(&bytes).meshes[0].primitives[0]
            .positions
            .as_f64()
            .unwrap(),
        TRIANGLE
    );
}

#[test]
fn lenient_rebases_custom_units_without_losing_the_build_translation() {
    let mut scene = native(vec![triangle()]);
    scene.space.unit_scale_to_meters = Some(0.125);
    let mut root = Node::new();
    root.transform = AuthoredTransform::Matrix(Mat4::from_cols_array_2d([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [8., 16., 24., 1.],
    ]));
    let root = scene.add_root_node(root);
    let mesh = scene.meshes_iter().next().unwrap().0;
    scene.add_mesh_instance(root, mesh).unwrap();
    assert_strict_loss(&scene, "3mf.units");
    let mut bytes = Vec::new();
    let report = exporter(ExportMode::Lenient)
        .export_to_writer("metres.3mf", &scene, &mut bytes)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "3mf.units");
    let after = import(&bytes);
    assert_eq!(after.space.unit_scale_to_meters, Some(1.0));
    assert_eq!(
        after.meshes[0].primitives[0].positions.as_f64().unwrap(),
        [[0., 0., 0.], [0.125, 0., 0.], [0., 0.125, 0.]]
    );
    assert_eq!(
        after.nodes[0]
            .transform
            .to_matrix()
            .transform_point3(Vec3::ZERO),
        Vec3::new(1., 2., 3.)
    );
}

#[test]
fn lenient_omits_repeated_index_triangles_before_strict_readback() {
    let mut primitive = triangle();
    primitive.indices = Some(vec![0, 1, 1, 0, 1, 2]);
    let scene = native(vec![primitive]);
    assert_strict_loss(&scene, "3mf.degenerate_triangle");
    let (bytes, report) = exporter(ExportMode::Lenient)
        .export_to_bytes("filtered.3mf", &scene)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "3mf.degenerate_triangle");
    assert_eq!(
        import(&bytes).meshes[0].primitives[0].indices.as_deref(),
        Some([0, 1, 2].as_slice())
    );
}

#[test]
fn colored_solid_reassembles_the_same_shared_edges_after_strict_readback() {
    let vertices = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let mut scene = native(Vec::new());
    let mesh = scene.meshes_iter().next().unwrap().0;
    for (indices, color, name) in [
        ([0, 2, 1, 0, 1, 3], [1., 0., 0., 1.], "red"),
        ([0, 3, 2, 1, 2, 3], [0., 0., 1., 1.], "blue"),
    ] {
        let mut face = Primitive::new(TopologyKind::Triangles, vertices.to_vec().into());
        face.indices = Some(indices.to_vec());
        let mut paint = Material::pbr_metallic_roughness(PbrMetallicRoughness {
            base_color: color,
            metallic: 0.,
            roughness: 1.,
        });
        paint.name = Some(name.into());
        face.material = Some(scene.add_material(paint));
        scene[mesh].primitives.push(face);
    }
    let mut root = Node::new();
    root.metadata
        .insert("3mf:type".into(), MetadataValue::String("model".into()));
    let root = scene.add_root_node(root);
    scene.add_mesh_instance(root, mesh).unwrap();

    let strict = exporter(ExportMode::Strict);
    let (bytes, _) = strict.export_to_bytes("solid.3mf", &scene).unwrap();
    let model = model_xml(&bytes);
    assert_eq!(model.matches("<vertex ").count(), 4);
    assert_eq!(model.matches("<triangle ").count(), 4);
    let after = import(&bytes);
    assert_eq!(
        after.nodes[0].metadata["3mf:type"],
        MetadataValue::String("model".into())
    );
    assert_eq!(after.meshes[0].primitives.len(), 2);
    assert_eq!(after.materials, scene.materials);
    assert_eq!(
        strict.export_to_bytes("solid.3mf", &after).unwrap().0,
        bytes
    );

    scene[mesh].primitives[1].indices = Some(vec![0, 2, 3, 1, 2, 3]);
    assert_strict_loss(&scene, "3mf.object_type");
    let (bytes, report) = exporter(ExportMode::Lenient)
        .export_to_bytes("open.3mf", &scene)
        .unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|loss| loss.code == "3mf.object_type")
    );
    let after = import(&bytes);
    assert_eq!(
        after.nodes[0].metadata["3mf:type"],
        MetadataValue::String("surface".into())
    );
    assert_eq!(after.meshes[0].primitives.len(), 2);
}

#[test]
fn missing_uv_channel_uses_dedicated_code_separate_from_extra_uv_channels() {
    let mut scene = native(vec![triangle()]);
    let image = scene.add_image(Image::new(ImageData::Encoded {
        bytes: PNG.into(),
        media_type: Some("image/png".into()),
        uri: None,
    }));
    let texture = scene.add_texture(Texture::new(image));
    let mut material = Material::pbr_metallic_roughness(PbrMetallicRoughness {
        metallic: 0.0,
        roughness: 1.0,
        ..Default::default()
    });
    material
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    scene.meshes[0].primitives[0].material = Some(scene.add_material(material));

    // Bound base-color texture with no UV channel emits `3mf.missing_uv_channel`.
    assert_strict_loss(&scene, "3mf.missing_uv_channel");

    // Adding a matching UV channel plus an extra unused UV channel emits `3mf.uv_channels`,
    // not `3mf.missing_uv_channel`.
    let uv = TexcoordChannel::new(
        AttributeDomain::Vertex,
        TexcoordValues::Vec2(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
    );
    scene.meshes[0].primitives[0].texcoords.push(uv.clone());
    scene.meshes[0].primitives[0].texcoords.push(uv);
    assert_strict_loss(&scene, "3mf.uv_channels");
}
