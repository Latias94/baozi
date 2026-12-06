#![cfg(all(
    feature = "format-obj",
    feature = "format-gltf",
    feature = "format-fbx",
    feature = "format-ply"
))]

#[path = "load/sidecars.rs"]
mod sidecars;

use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use baozi::{
    AssetObservation, ImportLimits, Importer, Severity,
    formats::gltf::{GltfOptions, GltfStrictPreset},
};
use baozi_bevy::{BaoziAssetLoader, BaoziPlugin, BaoziSceneReport};
use bevy::{
    animation::{
        AnimatedBy, AnimationTargetId,
        graph::{AnimationGraphHandle, AnimationNodeIndex, AnimationNodeType},
    },
    asset::{
        AssetApp, AssetPlugin, LoadState,
        io::{AssetSourceBuilder, AssetSourceId, memory::Dir, memory::MemoryAssetReader},
    },
    camera::visibility::VisibilityPlugin,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler},
    mesh::{
        UvChannel, VertexAttributeValues,
        morph::{MeshMorphWeights, MorphWeights},
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::*,
    render::render_resource::{Face, TextureFormat},
};

const GLTF: &str = include_str!("fixtures/skinned.gltf");
const PAINT: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 112, 104, 56, 240, 31, 0, 5,
    4, 2, 128, 60, 158, 3, 128, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const ROUGHNESS: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 80, 76, 246, 253, 15, 0, 3,
    75, 1, 209, 200, 31, 66, 33, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[test]
fn obj_loads_as_a_spawnable_scene() {
    let mut app = headless(&[(
        "triangle.obj",
        b"o Triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )]);
    let scene: Handle<WorldAsset> = load(&mut app, "test://triangle.obj");
    spawn(&mut app, scene);

    let world = app.world_mut();
    let handle = world.query::<&Mesh3d>().single(world).unwrap().0.clone();
    let mesh = world.resource::<Assets<Mesh>>().get(&handle).unwrap();
    assert_eq!(mesh.count_vertices(), 3);
    assert_eq!(
        mesh.primitive_topology(),
        bevy::mesh::PrimitiveTopology::TriangleList
    );
    assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_some());
}

#[test]
fn manually_registered_loader_still_loads_without_a_report_asset_type() {
    let mut app =
        app_with_loader_assets(&[("triangle.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")]);
    app.register_asset_loader(BaoziAssetLoader::new());
    app.finish();
    app.cleanup();
    let scene: Handle<WorldAsset> = load(&mut app, "test://triangle.obj");
    assert!(
        app.world()
            .resource::<Assets<WorldAsset>>()
            .contains(&scene)
    );
}

#[test]
fn gltf_rigid_draws_share_meshes_by_world_winding() {
    let document = br#"{
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1,3]}],
        "extensionsUsed":["EXT_mesh_gpu_instancing"],
        "nodes":[
            {"mesh":0},
            {"scale":[-1,1,1],"children":[2]},
            {"mesh":0,"extensions":{"EXT_mesh_gpu_instancing":{"attributes":{
                "TRANSLATION":1,"SCALE":2
            }}}},
            {"mesh":0,"scale":[-1,1,1],"translation":[0,8,0]}
        ],
        "meshes":[{"primitives":[
            {"attributes":{"POSITION":0},"material":0},
            {"attributes":{"POSITION":0},"material":1}
        ]}],
        "materials":[{"doubleSided":false},{"doubleSided":true}],
        "buffers":[{"uri":"geometry.bin","byteLength":108}],
        "bufferViews":[
            {"buffer":0,"byteLength":36,"target":34962},
            {"buffer":0,"byteOffset":36,"byteLength":36},
            {"buffer":0,"byteOffset":72,"byteLength":36}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":2,"componentType":5126,"count":3,"type":"VEC3"}
        ]
    }"#;
    let mut geometry = Vec::new();
    floats(&mut geometry, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    floats(&mut geometry, &[0., 2., 0., 0., 4., 0., 0., 6., 0.]);
    floats(&mut geometry, &[1., 1., 1., -1., 1., 1., 1., 1., 1.]);
    let mut app = headless(&[("mirror.gltf", document), ("geometry.bin", &geometry)]);
    let scene = load(&mut app, "test://mirror.gltf");
    spawn(&mut app, scene);
    app.update();

    let world = app.world_mut();
    let mut query = world.query::<(&Mesh3d, &MeshMaterial3d<StandardMaterial>, &GlobalTransform)>();
    let materials = world.resource::<Assets<StandardMaterial>>();
    let (mut culled, double_sided): (Vec<_>, Vec<_>) = query
        .iter(world)
        .partition(|(_, material, _)| !materials.get(&material.0).unwrap().double_sided);
    culled.sort_by(|left, right| left.2.translation().y.total_cmp(&right.2.translation().y));
    let [normal, mirrored, cancelled, mirrored_again, separate_mirror] = culled.as_slice() else {
        panic!("expected five single-sided draws");
    };
    assert_eq!(normal.0, cancelled.0);
    assert_eq!(mirrored.0, mirrored_again.0);
    assert_eq!(mirrored.0, separate_mirror.0);
    assert_ne!(normal.0, mirrored.0);
    let material_handle = normal.1.0.clone();
    assert_eq!(
        materials.get(&material_handle).unwrap().cull_mode,
        Some(Face::Back)
    );
    assert_eq!(double_sided.len(), 5);
    let (first_mesh, first_material, _) = double_sided[0];
    assert_eq!(materials.get(&first_material.0).unwrap().cull_mode, None);
    assert!(double_sided.iter().all(|(mesh, _, _)| *mesh == first_mesh));
    assert!(
        culled
            .iter()
            .all(|(_, material, _)| material.0 == material_handle)
    );

    let meshes = world.resource::<Assets<Mesh>>();
    for (draw, material, transform) in culled.into_iter().chain(double_sided) {
        let mesh = meshes.get(&draw.0).unwrap();
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("expected positions");
        };
        let Some(VertexAttributeValues::Float32x3(normals)) =
            mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
        else {
            panic!("expected normals");
        };
        let indices = mesh
            .indices()
            .map_or_else(|| vec![0, 1, 2], |indices| indices.iter().collect());
        let [first, second, third]: [usize; 3] = indices.try_into().unwrap();
        let [origin, edge_one, edge_two] = [first, second, third]
            .map(|index| transform.transform_point(Vec3::from_array(positions[index])));
        let affine = transform.affine();
        let normal = affine.transform_vector3(Vec3::from_array(normals[first]));
        let sidedness = (edge_one - origin).cross(edge_two - origin).dot(normal);
        let unflipped_mirror =
            materials.get(&material.0).unwrap().double_sided && affine.matrix3.determinant() < 0.0;
        if unflipped_mirror {
            assert!(sidedness < 0.0);
        } else {
            assert!(sidedness > 0.0);
        }
    }
}

#[test]
fn gltf_visibility_propagates_to_mesh_placements_and_preserves_transforms() {
    let document = br#"{
        "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0,2]}],
        "extensionsUsed":["KHR_node_visibility","EXT_mesh_gpu_instancing"],
        "nodes":[
            {"name":"Hidden","children":[1],"translation":[0,3,0],"extensions":{
                "KHR_node_visibility":{"visible":false}
            }},
            {"name":"Inherited","mesh":0,"translation":[0,4,0],"extensions":{
                "EXT_mesh_gpu_instancing":{"attributes":{"TRANSLATION":1}}
            }},
            {"name":"Visible","mesh":0}
        ],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "buffers":[{"uri":"geometry.bin","byteLength":60}],
        "bufferViews":[
            {"buffer":0,"byteLength":36,"target":34962},
            {"buffer":0,"byteOffset":36,"byteLength":24}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":2,"type":"VEC3"}
        ]
    }"#;
    let mut geometry = Vec::new();
    floats(
        &mut geometry,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
    );
    floats(&mut geometry, &[0.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
    let mut app = headless(&[("model.gltf", document), ("geometry.bin", &geometry)]);
    let scene = load(&mut app, "test://model.gltf");
    spawn(&mut app, scene);
    app.update();

    let world = app.world_mut();
    let mut names = world.query::<(Entity, &Name)>();
    let [hidden, inherited, visible] = ["Hidden", "Inherited", "Visible"].map(|label| {
        names
            .iter(world)
            .find_map(|(entity, name)| (name.as_str() == label).then_some(entity))
            .unwrap()
    });
    assert_eq!(world.get::<Visibility>(hidden), Some(&Visibility::Hidden));
    assert_eq!(world.get::<ChildOf>(inherited).unwrap().parent(), hidden);
    assert_eq!(
        world.get::<Visibility>(inherited),
        Some(&Visibility::Inherited)
    );

    let mut hidden_draws = Vec::new();
    let mut hidden_positions = Vec::new();
    let mut visible_draws = 0;
    let mut draws =
        world.query_filtered::<(Entity, &ChildOf, &InheritedVisibility), With<Mesh3d>>();
    for (drawable, child_of, visibility) in draws.iter(world) {
        let placement = child_of.parent();
        let owner = world.get::<ChildOf>(placement).unwrap().parent();
        assert_eq!(
            world.get::<Visibility>(drawable),
            Some(&Visibility::Inherited)
        );
        assert_eq!(
            world.get::<Visibility>(placement),
            Some(&Visibility::Inherited)
        );
        assert_eq!(visibility.get(), owner == visible);
        if owner == inherited {
            let position = world
                .get::<GlobalTransform>(drawable)
                .unwrap()
                .translation();
            assert_eq!(position.y, 7.0);
            hidden_positions.push(position.x.abs());
            hidden_draws.push(drawable);
        } else {
            assert_eq!(owner, visible);
            visible_draws += 1;
        }
    }
    hidden_positions.sort_by(f32::total_cmp);
    assert_eq!(hidden_positions, [0.0, 2.0]);
    assert_eq!(visible_draws, 1);

    world.entity_mut(hidden).insert(Visibility::Inherited);
    app.update();
    for entity in hidden_draws {
        assert!(
            app.world()
                .get::<InheritedVisibility>(entity)
                .unwrap()
                .get()
        );
    }
}

#[test]
fn bevy_tangents_match_the_top_left_uv_quad() {
    let mut app = headless(&[(
        "quad.obj",
        b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
          vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\n",
    )]);
    let mesh: Handle<Mesh> = load(&mut app, "test://quad.obj#Mesh0/Primitive0");
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh).unwrap();
    let Some(VertexAttributeValues::Float32x4(tangents)) = mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
    else {
        panic!("expected generated tangents");
    };
    assert_eq!(tangents.len(), 4);
    assert!(tangents.iter().all(|row| row[3] == 1.0));
}

#[test]
fn fbx_authored_tangent_signs_match_bevy_after_uv_conversion() {
    let input = br#"; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXHeaderVersion: 1003
    FBXVersion: 7400
}
Objects: {
    Geometry: 1, "Geometry::Triangle", "Mesh" {
        Vertices: *9 { a: 0,0,0,100,0,0,0,100,0 }
        PolygonVertexIndex: *3 { a: 0,1,-3 }
        LayerElementNormal: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Normals: *9 { a: 0,0,1,0,0,1,0,0,1 }
        }
        LayerElementTangent: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            Tangents: *9 { a: 1,0,0,1,0,0,1,0,0 }
            TangentsW: *3 { a: 1,-1,1 }
        }
        LayerElementUV: 0 {
            MappingInformationType: "ByVertice"
            ReferenceInformationType: "Direct"
            UV: *6 { a: 0,0,1,0,0,1 }
        }
    }
    Model: 2, "Model::Triangle", "Mesh" {}
}
Connections: {
    C: "OO",1,2
    C: "OO",2,0
}
"#;
    let mut app = headless(&[("authored.fbx", input)]);
    let mesh: Handle<Mesh> = load(&mut app, "test://authored.fbx#Mesh0/Primitive0");
    let meshes = app.world().resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh).unwrap();
    let Some(VertexAttributeValues::Float32x4(tangents)) = mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
    else {
        panic!("expected the authored tangent stream");
    };
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("expected converted UVs");
    };
    assert_eq!(uvs, &[[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]]);
    assert_eq!(
        tangents,
        &[
            [-1.0, 0.0, 0.0, 1.0],
            [-1.0, 0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
        ]
    );
}

#[test]
fn bevy_mesh_linearizes_ply_rgb_but_not_alpha() {
    let mut app = headless(&[(
        "color.ply",
        b"ply\nformat ascii 1.0\nelement vertex 1\n\
          property float x\nproperty float y\nproperty float z\n\
          property uchar red\nproperty uchar green\nproperty uchar blue\nproperty uchar alpha\n\
          end_header\n0 0 0 128 64 192 128\n",
    )]);
    let mesh: Handle<Mesh> = load(&mut app, "test://color.ply#Mesh0/Primitive0");
    let meshes = app.world().resource::<Assets<Mesh>>();
    let Some(VertexAttributeValues::Float32x4(colors)) =
        meshes.get(&mesh).unwrap().attribute(Mesh::ATTRIBUTE_COLOR)
    else {
        panic!("expected the vertex color");
    };
    for (actual, expected) in colors[0]
        .into_iter()
        .zip([0.21586, 0.05127, 0.52712, 128. / 255.])
    {
        close(actual, expected);
    }
}

#[test]
fn gltf_explicit_and_implicit_line_loops_close_as_strips() {
    let document = br#"{
        "asset":{"version":"2.0"},
        "scene":0,
        "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "meshes":[{"primitives":[
            {"attributes":{"POSITION":0},"mode":2},
            {"attributes":{"POSITION":0},"indices":1,"mode":2}
        ]}],
        "buffers":[{"uri":"loop.bin","byteLength":42}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}
        ]
    }"#;
    let mut geometry = Vec::new();
    floats(&mut geometry, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    geometry.extend([2_u16, 0, 1].into_iter().flat_map(u16::to_le_bytes));
    let mut app = headless(&[("loop.gltf", document), ("loop.bin", &geometry)]);
    for (label, order) in [
        ("Mesh0/Primitive0", [0, 1, 2, 0]),
        ("Mesh0/Primitive1", [2, 0, 1, 2]),
    ] {
        let mesh: Handle<Mesh> = load(&mut app, &format!("test://loop.gltf#{label}"));
        let meshes = app.world().resource::<Assets<Mesh>>();
        let mesh = meshes.get(&mesh).unwrap();
        assert_eq!(
            mesh.primitive_topology(),
            bevy::mesh::PrimitiveTopology::LineStrip
        );
        assert!(mesh.indices().unwrap().iter().eq(order));
    }
}

#[test]
fn obj_follows_a_nested_material_library_from_the_same_asset_source() {
    let mut app = headless(&[
        ("models/triangle.obj", b"mtllib materials/surface.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl Paint\nf 1/1 2/2 3/3\n"),
        ("models/materials/surface.mtl", b"newmtl Paint\nKd 0.25 0.5 0.75\nNs 6\nmap_Kd ../../pixels/paint.png\n"),
        ("pixels/paint.png", PAINT),
    ]);
    let scene = load(&mut app, "test://models/triangle.obj");
    spawn(&mut app, scene);
    let world = app.world_mut();
    let handle = world
        .query::<&MeshMaterial3d<StandardMaterial>>()
        .single(world)
        .unwrap()
        .0
        .clone();
    let material = world
        .resource::<Assets<StandardMaterial>>()
        .get(&handle)
        .unwrap();
    assert_eq!(material.metallic, 0.0);
    close(material.perceptual_roughness, 0.5);
    let image = world
        .resource::<Assets<Image>>()
        .get(material.base_color_texture.as_ref().unwrap())
        .unwrap();
    assert_eq!(image.data.as_deref(), Some([64, 128, 192, 255].as_slice()));
}

#[test]
fn scene_report_records_import_conditioning_and_projection_warnings() {
    let obj = b"mtllib missing.mtl\nmtllib surface.mtl\nv 0 0 0\nv 1 0 0\nv 2 0 0\n\
                vt 0 0\nvt 1 0\nvt 0 1\nusemtl Paint\nf 1/1 2/2 3/3\n";
    let mtl = b"newmtl Paint\nmap_d paint.png\n";
    let mut app = headless(&[
        ("model.obj", obj),
        ("surface.mtl", mtl),
        ("paint.png", PAINT),
    ]);
    let handle = load(&mut app, "test://model.obj#Report");
    let reports = app.world().resource::<Assets<BaoziSceneReport>>();
    let report = reports.get(&handle).unwrap();
    assert_eq!(report.format, "obj");
    assert!(report.has_warnings());
    assert!(report.first_animation().is_none());
    let diagnostic = |code| {
        let diagnostic = report
            .diagnostics
            .iter()
            .find(|item| item.code == code)
            .unwrap_or_else(|| panic!("missing {code} in {:?}", report.diagnostics));
        assert_eq!(diagnostic.severity, Severity::Warning);
        diagnostic
    };
    let missing = diagnostic("obj.mtl_unavailable");
    assert!(missing.message.contains("missing.mtl"));
    let location = missing.location.as_ref().unwrap();
    assert_eq!(location.path.as_ref().unwrap().as_str(), "model.obj");
    assert_eq!(location.line, Some(1));
    assert!(
        diagnostic("generate_normals")
            .message
            .contains("fallback normals")
    );
    let projection = diagnostic("bevy-material-texture");
    assert!(
        projection
            .message
            .contains("Opacity texture: not projected")
    );
    assert_eq!(
        projection
            .location
            .as_ref()
            .unwrap()
            .path
            .as_ref()
            .unwrap()
            .as_str(),
        "model.obj",
    );
    assert_eq!(
        report
            .observed_assets
            .iter()
            .map(|asset| (asset.path.as_str(), asset.status))
            .collect::<Vec<_>>(),
        [
            ("model.obj", AssetObservation::loaded(obj.len() as u64)),
            ("missing.mtl", AssetObservation::Missing),
            ("surface.mtl", AssetObservation::loaded(mtl.len() as u64)),
            ("paint.png", AssetObservation::loaded(PAINT.len() as u64)),
        ],
    );
}

#[test]
fn scene_report_preserves_postprocess_diagnostic_severity() {
    use baozi::{
        Pipeline, Scene, SceneSpace,
        postprocess::{
            PassContext, PostProcessDiagnostic, PostProcessError, PostProcessPass,
            Severity as PassSeverity,
        },
    };

    struct ReportDiagnostics;

    impl PostProcessPass for ReportDiagnostics {
        fn name(&self) -> &'static str {
            "report_diagnostics"
        }

        fn run(&self, _: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
            for (code, severity) in [
                ("test.info", PassSeverity::Info),
                ("test.warning", PassSeverity::Warning),
                ("test.error", PassSeverity::Error),
            ] {
                ctx.record_diagnostic(
                    PostProcessDiagnostic::new(self.name(), code, "test diagnostic")
                        .with_severity(severity),
                );
            }
            Ok(())
        }
    }

    let mut app = headless_with_loader(
        &[("triangle.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")],
        BaoziAssetLoader::new()
            .with_pipeline(Pipeline::for_gpu(SceneSpace::WGPU).with(ReportDiagnostics))
            .with_scene_reports(),
    );
    app.init_asset::<BaoziSceneReport>();
    let report = load::<BaoziSceneReport>(&mut app, "test://triangle.obj#Report");
    let assets = app.world().resource::<Assets<BaoziSceneReport>>();
    let report = assets.get(&report).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code.starts_with("test."))
            .map(|diagnostic| (diagnostic.code, diagnostic.severity))
            .collect::<Vec<_>>(),
        [
            ("test.info", Severity::Info),
            ("test.warning", Severity::Warning),
            ("test.error", Severity::Error),
        ]
    );
}

#[test]
fn obj_packs_compatible_scalar_maps_and_projects_ior_to_reflectance() {
    let obj = b"mtllib pbr.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\n\
                vt 0 0\nvt 1 0\nvt 0 1\nusemtl Paint\nf 1/1 2/2 3/3\n";
    for (maps, expected) in [
        (
            "map_Pm -imfchan b paint.png\nmap_Pr -imfchan g rough.png\n",
            [255, 99, 192, 255],
        ),
        ("map_Pr -imfchan g rough.png\n", [255, 99, 255, 255]),
        (
            "map_Pm -imfchan b paint.png\nmap_Pr -clamp on -imfchan g rough.png\n",
            [255, 255, 192, 255],
        ),
    ] {
        let mtl = format!("newmtl Paint\nNi 2\nPm 0.75\nPr 0.5\nmap_d paint.png\n{maps}");
        let mut app = headless(&[
            ("pbr.obj", obj),
            ("pbr.mtl", mtl.as_bytes()),
            ("paint.png", PAINT),
            ("rough.png", ROUGHNESS),
        ]);
        let material: Handle<StandardMaterial> = load(&mut app, "test://pbr.obj#Material0");
        let world = app.world();
        let material = world
            .resource::<Assets<StandardMaterial>>()
            .get(&material)
            .unwrap();
        close(material.reflectance, 5.0 / 6.0);
        assert_eq!(material.ior, 2.0);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert_eq!(
            (material.metallic, material.perceptual_roughness),
            (0.75, 0.5)
        );
        let packed = world
            .resource::<Assets<Image>>()
            .get(material.metallic_roughness_texture.as_ref().unwrap())
            .unwrap();
        assert_eq!(packed.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        assert_eq!(packed.data.as_deref(), Some(expected.as_slice()));
    }
}

#[test]
fn gltf_preserves_material_factors_uvs_samplers_and_color_interpretation() {
    let mut app = skinned_app(GLTF);
    let scene: Handle<WorldAsset> = load(&mut app, "test://models/rig.gltf");
    let material: Handle<StandardMaterial> = load(&mut app, "test://models/rig.gltf#Material0");
    spawn(&mut app, scene);
    let world = app.world_mut();
    let material = world
        .resource::<Assets<StandardMaterial>>()
        .get(&material)
        .unwrap();
    assert_eq!(
        material.base_color,
        Color::linear_rgba(0.25, 0.5, 0.75, 0.8)
    );
    assert_eq!(material.metallic, 0.6);
    assert_eq!(material.perceptual_roughness, 0.3);
    assert_eq!(material.emissive, LinearRgba::rgb(1.5, 1.0, 0.5));
    assert_eq!(material.ior, 1.25);
    assert_eq!(
        (
            material.specular_transmission,
            material.clearcoat,
            material.clearcoat_perceptual_roughness,
        ),
        (0.375, 0.625, 0.25)
    );
    assert_eq!(material.alpha_mode, AlphaMode::Mask(0.35));
    assert!(material.cull_mode.is_none());
    assert_eq!(material.base_color_channel, UvChannel::Uv1);
    assert_eq!(material.metallic_roughness_channel, UvChannel::Uv0);
    assert_eq!(
        material.uv_transform.transform_point2(Vec2::ONE),
        Vec2::new(0.75, 0.875)
    );

    let images = world.resource::<Assets<Image>>();
    let color = images
        .get(material.base_color_texture.as_ref().unwrap())
        .unwrap();
    let data = images
        .get(material.metallic_roughness_texture.as_ref().unwrap())
        .unwrap();
    let occlusion = images
        .get(material.occlusion_texture.as_ref().unwrap())
        .unwrap();
    assert_eq!(
        color.texture_descriptor.format,
        TextureFormat::Rgba8UnormSrgb
    );
    assert_eq!(data.texture_descriptor.format, TextureFormat::Rgba8Unorm);
    assert_eq!(color.data.as_deref(), Some([64, 128, 192, 255].as_slice()));
    assert_eq!(data.data, color.data);
    assert_eq!(occlusion.data.as_ref().unwrap()[0], 207);
    let ImageSampler::Descriptor(sampler) = &color.sampler else {
        panic!("expected the model's sampler");
    };
    assert_eq!(sampler.address_mode_u, ImageAddressMode::ClampToEdge);
    assert_eq!(sampler.address_mode_v, ImageAddressMode::MirrorRepeat);
    assert_eq!(sampler.min_filter, ImageFilterMode::Nearest);
    assert_eq!(sampler.mag_filter, ImageFilterMode::Nearest);
}

#[test]
fn gltf_skins_remap_joints_and_clips_animate_only_the_canonical_targets() {
    let mut app = skinned_app(GLTF);
    let report: Handle<BaoziSceneReport> = load(&mut app, "test://models/rig.gltf#Report");
    let world = app.world();
    let report = world
        .resource::<Assets<BaoziSceneReport>>()
        .get(&report)
        .unwrap();
    assert_eq!(report.format, "gltf");
    let entry = report.animation_by_name("Test motion").unwrap();
    assert!(report.animation_by_name("test motion").is_none());
    assert!(std::ptr::eq(entry, report.first_animation().unwrap()));
    assert_eq!(entry.index, 0);
    assert_eq!(entry.duration_seconds, 2.0);
    assert!(
        world
            .resource::<Assets<AnimationClip>>()
            .contains(&entry.clip)
    );
    let (catalog_clip, node_index) = (entry.clip.clone(), entry.node_index);
    let scene: Handle<WorldAsset> = load(&mut app, "test://models/rig.gltf");
    let clip: Handle<AnimationClip> = load(&mut app, "test://models/rig.gltf#Animation0");
    let graph: Handle<AnimationGraph> = load(&mut app, "test://models/rig.gltf#AnimationGraph");
    assert_eq!(catalog_clip, clip);
    spawn(&mut app, scene);
    let world = app.world_mut();
    let (player, graph_handle) = world
        .query::<(Entity, &AnimationGraphHandle)>()
        .single(world)
        .unwrap();
    assert_eq!(graph_handle.0, graph);
    let graph = world
        .resource::<Assets<AnimationGraph>>()
        .get(&graph)
        .unwrap();
    assert!(matches!(
        &graph.get(node_index).unwrap().node_type,
        AnimationNodeType::Clip(handle) if *handle == clip
    ));
    let (draw, mesh, skin) = world
        .query::<(Entity, &Mesh3d, &SkinnedMesh)>()
        .single(world)
        .unwrap();
    let (mesh, skin) = (mesh.0.clone(), skin.clone());
    let (second, first) = (skin.joints[0], skin.joints[1]);
    let first_id: AnimationTargetId = ["/Rig%2FRoot/Bone%23A#1"].into_iter().collect();
    let second_id: AnimationTargetId = ["/Rig%2FRoot/Bone%23A#2"].into_iter().collect();
    assert_eq!(world.get::<AnimationTargetId>(first), Some(&first_id));
    assert_eq!(world.get::<AnimationTargetId>(second), Some(&second_id));
    assert_eq!(world.get::<AnimatedBy>(first).unwrap().0, player);
    assert_eq!(world.get::<Name>(first).unwrap().as_str(), "Bone#A");
    assert_eq!(mesh_morph_weights(world, draw), &[0.5]);
    close(
        world.get::<GlobalTransform>(draw).unwrap().translation().y,
        13.0,
    );

    let poses = world
        .resource::<Assets<SkinnedMeshInverseBindposes>>()
        .get(&skin.inverse_bindposes)
        .unwrap();
    assert_eq!(poses[0], Mat4::from_translation(-Vec3::Y));
    assert_eq!(poses[1], Mat4::from_translation(Vec3::Y * 2.0));
    let meshes = world.resource::<Assets<Mesh>>();
    let mesh = meshes.get(&mesh).unwrap();
    assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_0).is_some());
    assert!(mesh.attribute(Mesh::ATTRIBUTE_UV_1).is_some());
    let Some(VertexAttributeValues::Uint16x4(joints)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)
    else {
        panic!("expected Uint16x4 joint indices");
    };
    let Some(VertexAttributeValues::Float32x4(weights)) =
        mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
    else {
        panic!("expected Float32x4 joint weights");
    };
    let world_y = joints[0]
        .into_iter()
        .zip(weights[0])
        .map(|(slot, weight)| {
            let joint = skin.joints[usize::from(slot)];
            let joint_world = world.get::<GlobalTransform>(joint).unwrap().to_matrix();
            weight
                * (joint_world * poses[usize::from(slot)])
                    .transform_point3(Vec3::ZERO)
                    .y
        })
        .sum();
    close(world_y, 13.75);
    let deltas = mesh.morph_targets().unwrap().len();
    let rigid = world
        .query_filtered::<&Mesh3d, Without<SkinnedMesh>>()
        .single(world)
        .unwrap()
        .0
        .clone();
    let rigid = world.resource::<Assets<Mesh>>().get(&rigid).unwrap();
    assert!(rigid.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_none());
    assert_eq!(rigid.morph_targets().unwrap().len(), deltas);

    let clip = world
        .resource::<Assets<AnimationClip>>()
        .get(&clip)
        .unwrap();
    assert_eq!(clip.duration(), 2.0);
    assert_eq!(clip.curves_for_target(first_id).unwrap().len(), 2);
    assert!(clip.curves_for_target(second_id).is_none());
    world
        .get_mut::<AnimationPlayer>(player)
        .unwrap()
        .play(node_index)
        .pause()
        .seek_to(1.0);
    app.update();

    let world = app.world();
    let animated = world.get::<Transform>(first).unwrap();
    close(animated.translation.y, 4.0);
    close(animated.scale.x, 2.5);
    close(world.get::<Transform>(second).unwrap().translation.y, 4.0);
    close(
        world.get::<GlobalTransform>(draw).unwrap().translation().y,
        13.0,
    );
    let placement = world.get::<ChildOf>(draw).unwrap().parent();
    close(
        world.get::<MorphWeights>(placement).unwrap().weights()[0],
        0.75,
    );
    close(mesh_morph_weights(world, draw)[0], 0.75);
}

#[test]
fn gltf_plays_cubic_morph_at_keys_between_keys_and_past_the_end() {
    let mut app = cubic_morph_app(include_str!("fixtures/cubic_morph.gltf"));
    let scene = load(&mut app, "test://cubic_morph.gltf");
    spawn(&mut app, scene);
    let world = app.world_mut();
    let player = world
        .query_filtered::<Entity, With<AnimationPlayer>>()
        .single(world)
        .unwrap();
    let (draw, parent) = world
        .query_filtered::<(Entity, &ChildOf), With<MeshMorphWeights>>()
        .single(world)
        .unwrap();
    let placement = parent.parent();
    for (time, expected) in [
        (0.0, [0.125, 0.75]),
        (1.0, [0.5625, 0.4375]),
        (2.0, [0.875, 0.25]),
        (3.0, [0.875, 0.25]),
    ] {
        app.world_mut()
            .get_mut::<AnimationPlayer>(player)
            .unwrap()
            .play(AnimationNodeIndex::new(1))
            .pause()
            .seek_to(time);
        app.update();
        let world = app.world();
        assert_eq!(
            world.get::<MorphWeights>(placement).unwrap().weights(),
            expected
        );
        assert_eq!(mesh_morph_weights(world, draw), expected);
    }
}

#[test]
fn gltf_morph_parent_references_the_first_draw_with_target_data() {
    let document = include_str!("fixtures/cubic_morph.gltf").replace(
        r#""primitives": [{"#,
        r#""primitives": [{"attributes": {"POSITION": 0}}, {"#,
    );
    let mut app = cubic_morph_app(&document);
    let scene = load(&mut app, "test://cubic_morph.gltf");
    spawn(&mut app, scene);
    let world = app.world_mut();
    let first_mesh = world
        .query::<&MorphWeights>()
        .single(world)
        .unwrap()
        .first_mesh()
        .cloned();
    let morphed = world
        .query_filtered::<&Mesh3d, With<MeshMorphWeights>>()
        .single(world)
        .unwrap()
        .0
        .clone();
    let rigid = world
        .query_filtered::<&Mesh3d, Without<MeshMorphWeights>>()
        .single(world)
        .unwrap()
        .0
        .clone();
    assert_eq!(first_mesh, Some(morphed.clone()));
    let meshes = world.resource::<Assets<Mesh>>();
    assert!(meshes.get(&morphed).unwrap().morph_targets().is_some());
    assert!(meshes.get(&rigid).unwrap().morph_targets().is_none());
}

#[test]
fn gltf_shear_fails_to_load_without_panicking() {
    let mut app = headless(&[(
        "shear.gltf",
        br#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[
            {"matrix":[1,0,0,0, 0.5,1,0,0, 0,0,1,0, 0,0,0,1]}
        ]}"#,
    )]);
    assert_load_failure(
        &mut app,
        "test://shear.gltf",
        "not representable as Bevy TRS",
    );
}

#[test]
fn gltf_matrix_projection_retains_tiny_and_large_reflected_scales() {
    let mut app = headless(&[(
        "matrix.gltf",
        br#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],"nodes":[
            {"name":"Tiny","matrix":[1e-13,0,0,0, 0,1e-13,0,0, 0,0,1e-13,0, 0,0,0,1]},
            {"name":"Reflected","matrix":[0,-1e25,0,0, -2e25,0,0,0, 0,0,3e25,0, 0,0,0,1]}
        ]}"#,
    )]);
    let scene = load(&mut app, "test://matrix.gltf");
    spawn(&mut app, scene);
    let world = app.world_mut();
    let mut transforms = world.query::<(&Name, &Transform)>();
    let mut find = |name| {
        transforms
            .iter(world)
            .find_map(|(label, transform)| (label.as_str() == name).then_some(*transform))
            .unwrap()
    };
    for scale in find("Tiny").scale.to_array() {
        close(scale / 1e-13, 1.0);
    }
    let reflected = find("Reflected");
    let matrix = reflected.to_matrix();
    assert!(reflected.scale.x < 0.);
    for (column, expected) in [
        (matrix.x_axis, [0., 1., 0.]),
        (matrix.y_axis, [2., 0., 0.]),
        (matrix.z_axis, [0., 0., 3.]),
    ] {
        for (actual, expected) in column.truncate().to_array().into_iter().zip(expected) {
            close(actual / 1e25, expected);
        }
    }
}

#[test]
fn gltf_rejects_an_instance_with_no_finite_mesh_local_skin_palette() {
    let singular = GLTF.replace(
        r#"{"name": "Rigid", "mesh": 0}"#,
        r#"{"name": "SecondSkinUse", "mesh": 0, "skin": 0, "scale": [0, 1, 1]}"#,
    );
    let mut app = skinned_app(&singular);
    assert_load_failure(
        &mut app,
        "test://models/rig.gltf",
        "skin palette requires an invertible mesh node",
    );
}

fn assert_load_failure(app: &mut App, path: &str, reason: &str) {
    let server = app.world().resource::<AssetServer>().clone();
    let handle: Handle<WorldAsset> = server.load(path.to_owned());
    advance_until(app, |_| match server.load_state(handle.id()) {
        LoadState::Failed(error) => {
            assert!(error.to_string().contains(reason), "{error}");
            true
        }
        LoadState::Loaded => panic!("invalid scene was accepted: {reason}"),
        _ => false,
    });
}

fn close(value: f32, expected: f32) {
    assert!((value - expected).abs() < 1e-5, "{value} != {expected}");
}

fn mesh_morph_weights(world: &World, drawable: Entity) -> &[f32] {
    let Some(MeshMorphWeights::Reference(source)) = world.get::<MeshMorphWeights>(drawable) else {
        panic!("expected the drawable to reference the animated morph weights");
    };
    assert_eq!(world.get::<ChildOf>(drawable).unwrap().parent(), *source);
    world.get::<MorphWeights>(*source).unwrap().weights()
}

fn cubic_morph_app(document: &str) -> App {
    let mut geometry = Vec::new();
    floats(&mut geometry, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
    floats(&mut geometry, &[0., 0., 1.].repeat(3));
    floats(&mut geometry, &[0., 2.]);
    floats(&mut geometry, &[0., 0., 0.125, 0.75, 0.5, -0.5]);
    floats(&mut geometry, &[0.25, -0.25, 0.875, 0.25, 0., 0.]);
    headless(&[
        ("cubic_morph.gltf", document.as_bytes()),
        ("cubic_morph.bin", &geometry),
    ])
}

fn skinned_app(document: &str) -> App {
    let mut geometry = Vec::new();
    floats(
        &mut geometry,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
    );
    floats(&mut geometry, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    floats(&mut geometry, &[0.25, 0.25, 0.75, 0.25, 0.25, 0.75]);
    geometry.extend([0, 1, 0, 0].repeat(3));
    floats(&mut geometry, &[0.25, 0.75, 0.0, 0.0].repeat(3));
    for translation in [-Vec3::Y, 2.0 * Vec3::Y] {
        floats(
            &mut geometry,
            &Mat4::from_translation(translation).to_cols_array(),
        );
    }
    floats(&mut geometry, &[0.0, 2.0]);
    floats(&mut geometry, &[0.0, 2.0, 0.0, 0.0, 6.0, 0.0]);
    floats(
        &mut geometry,
        &[
            0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 1.0, 1.0, 0.0, 0.0,
            0.0,
        ],
    );
    floats(&mut geometry, &[0.0, 0.5, 0.0].repeat(3));
    floats(&mut geometry, &[0.5, 1.0]);
    floats(&mut geometry, &[0.0, 3.0, 0.0, 0.0, 5.0, 0.0]);
    geometry.extend([0_u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    assert_eq!(geometry.len(), 450);
    headless(&[
        ("models/rig.gltf", document.as_bytes()),
        ("models/geometry.bin", &geometry),
        ("pixels/paint.png", PAINT),
    ])
}

fn floats(buffer: &mut Vec<u8>, values: &[f32]) {
    buffer.extend(values.iter().copied().flat_map(f32::to_le_bytes));
}

#[test]
fn plugin_with_limits_rejects_oversized_asset() {
    let mut limits = ImportLimits::default();
    limits.max_file_bytes = 8;
    let mut app = headless_with_plugin(
        &[(
            "triangle.obj",
            b"o Triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )],
        BaoziPlugin::new().with_limits(limits),
    );
    assert_load_failure(&mut app, "test://triangle.obj", "primary file bytes");
}

const IMAGE_BUDGET_FIXTURE: &[(&str, &[u8])] = {
    const PNG_16X16: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 16, 0, 0, 0, 16, 8,
        6, 0, 0, 0, 31, 243, 255, 97, 0, 0, 0, 25, 73, 68, 65, 84, 120, 156, 99, 80, 104, 248, 255,
        159, 18, 204, 48, 106, 192, 168, 1, 163, 6, 12, 23, 3, 0, 181, 177, 158, 31, 247, 11, 14,
        249, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    &[
        ("textured.obj", b"mtllib surface.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl Paint\nf 1/1 2/2 3/3\n"),
        ("surface.mtl", b"newmtl Paint\nmap_Kd paint.png\n"),
        ("paint.png", PNG_16X16),
    ]
};

#[test]
fn plugin_with_limits_rejects_decoded_images_over_budget() {
    let limits = ImportLimits::default().with_max_image_bytes(128);
    let mut app =
        headless_with_plugin(IMAGE_BUDGET_FIXTURE, BaoziPlugin::new().with_limits(limits));
    assert_load_failure(
        &mut app,
        "test://textured.obj",
        "exceeds the remaining output budget of 128 bytes",
    );

    // Preserve IHDR but corrupt the start of the compressed IDAT payload.
    let mut corrupted = IMAGE_BUDGET_FIXTURE[2].1.to_vec();
    corrupted[41] = 0;
    let files = [
        IMAGE_BUDGET_FIXTURE[0],
        IMAGE_BUDGET_FIXTURE[1],
        ("paint.png", corrupted.as_slice()),
    ];
    let mut limited = headless_with_plugin(&files, BaoziPlugin::new().with_limits(limits));
    assert_load_failure(
        &mut limited,
        "test://textured.obj",
        "exceeds the remaining output budget of 128 bytes",
    );
    let mut permitted = headless_with_plugin(
        &files,
        BaoziPlugin::new().with_limits(limits.with_max_image_bytes(1024)),
    );
    assert_load_failure(&mut permitted, "test://textured.obj", "PNG");
}

#[test]
fn embedded_and_external_images_share_the_decoded_output_budget() {
    let mut buffer = Vec::new();
    floats(&mut buffer, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    floats(&mut buffer, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    let png = IMAGE_BUDGET_FIXTURE[2].1;
    let image_offset = buffer.len();
    buffer.extend_from_slice(png);
    let gltf = r#"{
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],"meshes":[{"primitives":[{
            "attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0
        }]}],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}
        ],
        "buffers":[{"uri":"scene.bin","byteLength":BUFFER_LEN}],
        "bufferViews":[
            {"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24},
            {"buffer":0,"byteOffset":PNG_OFFSET,"byteLength":PNG_LEN}
        ],
        "images":[{"bufferView":2,"mimeType":"image/png"},{"uri":"paint.png"}],
        "textures":[{"source":0},{"source":1}],
        "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}},
                       "emissiveFactor":[1,1,1],"emissiveTexture":{"index":1}}]
    }"#
    .replace("BUFFER_LEN", &buffer.len().to_string())
    .replace("PNG_OFFSET", &image_offset.to_string())
    .replace("PNG_LEN", &png.len().to_string());
    let plugin = BaoziPlugin::new();
    #[cfg(all(feature = "parallel", not(target_family = "wasm")))]
    let plugin = plugin.with_importer(Arc::new(
        Importer::default().with_thread_pool(Arc::new(
            baozi::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .unwrap(),
        )),
    ));

    let fixture = |buffer| {
        [
            ("textured.gltf", gltf.as_bytes()),
            ("scene.bin", buffer),
            ("paint.png", PAINT),
        ]
    };
    let mut corrupted = buffer.clone();
    corrupted[image_offset + 41] = 0;
    let mut limited = headless_with_plugin(
        &fixture(&corrupted),
        plugin
            .clone()
            .with_limits(ImportLimits::default().with_max_image_bytes(1027)),
    );
    assert_load_failure(
        &mut limited,
        "test://textured.gltf",
        "decoded image 1 exceeds the remaining output budget of 3 bytes",
    );

    let mut permitted = headless_with_plugin(
        &fixture(&buffer),
        plugin.with_limits(ImportLimits::default().with_max_image_bytes(1028)),
    );
    for (path, size) in [
        ("test://textured.gltf#Texture0", 16),
        ("test://textured.gltf#Texture1", 1),
    ] {
        let handle = load::<Image>(&mut permitted, path);
        let images = permitted.world().resource::<Assets<Image>>();
        let image = images.get(&handle).unwrap();
        assert_eq!((image.width(), image.height()), (size, size));
    }
}

#[test]
fn loader_with_owned_importer_preserves_image_decode_budget() {
    let importer =
        Importer::default().with_limits(ImportLimits::default().with_max_image_bytes(128));
    let mut app = headless_with_loader(
        IMAGE_BUDGET_FIXTURE,
        BaoziAssetLoader::new().with_importer(importer),
    );
    assert_load_failure(
        &mut app,
        "test://textured.obj",
        "exceeds the remaining output budget of 128 bytes",
    );
}

#[test]
fn plugin_with_shared_importer_preserves_image_decode_budget_until_overridden() {
    let limits = ImportLimits::default().with_max_image_bytes(128);
    let importer = Arc::new(Importer::default().with_limits(limits));
    let plugin = BaoziPlugin::new().with_importer(Arc::clone(&importer));
    let mut limited = headless_with_plugin(IMAGE_BUDGET_FIXTURE, plugin.clone());
    assert_load_failure(
        &mut limited,
        "test://textured.obj",
        "exceeds the remaining output budget of 128 bytes",
    );

    let mut overridden = headless_with_plugin(
        IMAGE_BUDGET_FIXTURE,
        plugin.with_limits(limits.with_max_image_bytes(1024)),
    );
    let image: Handle<Image> = load(&mut overridden, "test://textured.obj#Texture0");
    let images = overridden.world().resource::<Assets<Image>>();
    let image = images.get(&image).unwrap();
    assert_eq!((image.width(), image.height()), (16, 16));
    assert_eq!(image.data.as_ref().map(Vec::len), Some(16 * 16 * 4));
    assert_eq!(importer.limits().max_image_bytes, 128);
}

#[test]
fn plugin_with_limits_overrides_shared_importer_during_discovery_and_import() {
    let importer =
        Arc::new(Importer::default().with_limits(ImportLimits::default().with_max_file_bytes(8)));
    let mut app = headless_with_plugin(
        IMAGE_BUDGET_FIXTURE,
        BaoziPlugin::new()
            .with_limits(ImportLimits::default())
            .with_importer(importer),
    );
    let _: Handle<WorldAsset> = load(&mut app, "test://textured.obj");
}

const NEAR_UNIT_GLTF: &str = r#"{
    "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
    "nodes":[{"rotation":[0,0,0,0.994]}]
}"#;
const ROTATION_ERROR: &str = "rotation must be a finite unit quaternion";

#[test]
fn plugin_with_strict_gltf_enables_strict_mode_and_applies_the_preset() {
    let outside_khronos_tolerance = NEAR_UNIT_GLTF.replace("0.994", "0.98");
    let mut khronos = headless_with_plugin(
        &[
            ("rotation.gltf", NEAR_UNIT_GLTF.as_bytes()),
            ("short_rotation.gltf", outside_khronos_tolerance.as_bytes()),
        ],
        BaoziPlugin::new().with_strict_gltf(GltfStrictPreset::KhronosValidator),
    );
    let _: Handle<WorldAsset> = load(&mut khronos, "test://rotation.gltf");
    assert_load_failure(&mut khronos, "test://short_rotation.gltf", ROTATION_ERROR);

    let mut exact = headless_with_plugin(
        &[("rotation.gltf", NEAR_UNIT_GLTF.as_bytes())],
        BaoziPlugin::new().with_strict_gltf(GltfStrictPreset::Exact),
    );
    assert_load_failure(&mut exact, "test://rotation.gltf", ROTATION_ERROR);
}

#[test]
fn importer_gltf_tolerances_take_precedence_over_plugin_preset() {
    let importer = Arc::new(Importer::default().with_option(GltfOptions::khronos_validator()));
    let mut app = headless_with_plugin(
        &[("rotation.gltf", NEAR_UNIT_GLTF.as_bytes())],
        BaoziPlugin::new()
            .with_importer(importer)
            .with_strict_gltf(GltfStrictPreset::Exact),
    );
    let _: Handle<WorldAsset> = load(&mut app, "test://rotation.gltf");
}

#[test]
fn loader_strict_gltf_overrides_shared_importer_mode_and_preset() {
    let importer = Arc::new(Importer::default().with_option(GltfStrictPreset::KhronosValidator));
    let mut app = headless_with_loader(
        &[("rotation.gltf", NEAR_UNIT_GLTF.as_bytes())],
        BaoziAssetLoader::new()
            .with_strict_gltf(GltfStrictPreset::Exact)
            .with_importer(importer),
    );
    assert_load_failure(&mut app, "test://rotation.gltf", ROTATION_ERROR);
}

#[test]
fn plugin_with_extensions_limits_registered_formats() {
    let mut app = headless_with_plugin(
        &[(
            "triangle.obj",
            b"o Triangle\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )],
        BaoziPlugin::new().with_extensions(["obj"]),
    );
    let scene: Handle<WorldAsset> = load(&mut app, "test://triangle.obj");
    spawn(&mut app, scene);
}

fn headless(files: &[(&str, &[u8])]) -> App {
    headless_with_plugin(files, BaoziPlugin::default())
}

fn headless_with_plugin(files: &[(&str, &[u8])], plugin: BaoziPlugin) -> App {
    let mut app = app_with_assets(files);
    app.add_plugins(plugin);
    app.finish();
    app.cleanup();
    app
}

fn headless_with_loader(files: &[(&str, &[u8])], loader: BaoziAssetLoader) -> App {
    let mut app = app_with_loader_assets(files);
    loader.register(&mut app);
    app.finish();
    app.cleanup();
    app
}

fn app_with_loader_assets(files: &[(&str, &[u8])]) -> App {
    let mut app = app_with_assets(files);
    app.add_plugins(bevy::world_serialization::WorldSerializationPlugin)
        .init_asset::<Mesh>()
        .init_asset::<Image>()
        .init_asset::<SkinnedMeshInverseBindposes>()
        .init_asset::<StandardMaterial>();
    app
}

fn app_with_assets(files: &[(&str, &[u8])]) -> App {
    let dir = Dir::default();
    for (path, data) in files {
        dir.insert_asset(Path::new(path), data.to_vec());
    }
    app_with_source(
        AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
        AssetPlugin::default(),
    )
}

fn app_with_source(source: AssetSourceBuilder, plugin: AssetPlugin) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .register_asset_source(AssetSourceId::Name("test".into()), source)
        .add_plugins((plugin, TransformPlugin, VisibilityPlugin));
    app
}

fn load<A: Asset>(app: &mut App, path: &str) -> Handle<A> {
    let server = app.world().resource::<AssetServer>().clone();
    let handle = server.load(path.to_owned());
    advance_until(app, |_| match server.load_state(handle.id()) {
        LoadState::Failed(error) => panic!("{error}"),
        _ => server.is_loaded_with_dependencies(handle.id()),
    });
    handle
}

fn spawn(app: &mut App, scene: Handle<WorldAsset>) -> Entity {
    let host = app.world_mut().spawn(WorldAssetRoot(scene)).id();
    advance_until(app, |world| world.get::<Children>(host).is_some());
    host
}

fn advance_until(app: &mut App, ready: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update();
        if ready(app.world()) {
            break;
        }
        assert!(Instant::now() < deadline, "Bevy app did not settle");
        thread::sleep(Duration::from_millis(1));
    }
}
