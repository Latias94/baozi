#![forbid(unsafe_code)]
#![cfg(all(
    feature = "format-gltf",
    feature = "format-obj",
    feature = "format-usd"
))]

use std::collections::HashSet;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use baozi::model::csg::{BooleanOp, CsgControl};
use baozi::model::external::NoopAssetResolver;
use baozi::model::material::MaterialDef;
use baozi::model::ops::{Axis, DeformKind, ShellDirection};
use baozi::model::profile::Profile2D;
use baozi::model::recipe::{InstanceNode, NodeDef, TransformDef};
use baozi::model::selector::{EdgeSelector, FaceSelector, SelectorAssertion};
use baozi::model::{
    CompileOptions, LoftSection, ModelBudget, Path3D, RecipeBuilder, compile_recipe,
};
use baozi::postprocess::{
    NarrowPositionsToF32, PackUvs, PassContext, PostProcessPass, UvPackDestination,
};
use baozi::{AssetPath, ExportMode, Exporter, Importer, MemoryAssetIo, Scene};
use baozi_bevy::BaoziPlugin;
use bevy::animation::AnimationPlugin;
use bevy::asset::{
    AssetPlugin, LoadState, RecursiveDependencyLoadState,
    io::{AssetSourceBuilder, AssetSourceId, memory::Dir, memory::MemoryAssetReader},
};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::VisibilityPlugin;
use bevy::gltf::{
    Gltf, GltfAssetLabel, GltfExtras, GltfMaterial, GltfMaterialExtras, GltfMaterialName, GltfMesh,
    GltfMeshExtras, GltfMeshName, GltfPlugin, GltfSceneExtras, GltfSceneName,
};
use bevy::image::ImagePlugin;
use bevy::mesh::{MeshPlugin, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues};
use bevy::pbr::PbrPlugin;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::shader::{Shader, ShaderLoader};
use bevy::transform::components::TransformTreeChanged;
use bevy::world_serialization::{WorldInstance, WorldSerializationPlugin};

const USDA: &[u8] = br#"#usda 1.0
(
    defaultPrim = "Root"
    metersPerUnit = 0.01
    upAxis = "Z"
)
def Xform "Root" {
    double3 xformOp:translate = (100, 200, 300)
    uniform token[] xformOpOrder = ["xformOp:translate"]
    def Mesh "Plate" {
        uniform token subdivisionScheme = "none"
        point3f[] points = [(0, 0, 0), (200, 0, 0), (200, 100, 50), (0, 100, 50)]
        int[] faceVertexCounts = [3, 3]
        int[] faceVertexIndices = [0, 1, 2, 0, 2, 3]
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (interpolation = "vertex")
    }
}
"#;

const OBJ: &[u8] = b"mtllib plate.mtl\no Plate\n\
    v -2 1 -1\nv 2 1 -1\nv 2 3 0\nv -2 3 0\n\
    vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
    usemtl paint\nf 1/1 2/2 3/3\nusemtl trim\nf 1/1 3/3 4/4\n";
const MTL: &[u8] = b"newmtl paint\nKd 1 1 1\nmap_Kd paint.png\nnewmtl trim\nKd 0 0 1\n";
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 112, 104, 56, 240, 31, 0, 5,
    4, 2, 128, 60, 158, 3, 128, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

struct ExpectedPrimitive {
    name: &'static str,
    triangle: [[f32; 3]; 3],
    base_color: LinearRgba,
    base_color_texel: Option<[u8; 4]>,
}

// Positions and material properties come from the OBJ, MTL, and PNG fixtures.
const TEXTURED_OBJ_PRIMITIVES: &[ExpectedPrimitive] = &[
    ExpectedPrimitive {
        name: "paint",
        triangle: [[-2.0, 1.0, -1.0], [2.0, 1.0, -1.0], [2.0, 3.0, 0.0]],
        base_color: LinearRgba::WHITE,
        base_color_texel: Some([64, 128, 192, 255]),
    },
    ExpectedPrimitive {
        name: "trim",
        triangle: [[-2.0, 1.0, -1.0], [2.0, 3.0, 0.0], [-2.0, 3.0, 0.0]],
        base_color: LinearRgba::BLUE,
        base_color_texel: None,
    },
];

#[test]
fn baozi_asset_server_spawns_fresh_downstream_exports() {
    let cases = [procedural(), z_up_centimeters(), textured_obj()];
    let mut app = headless_baozi(&cases);
    for case in &cases {
        let scene = load_world(&mut app, format!("smoke://{}", case.name));
        let root = spawn_world(&mut app, scene);
        verify_baozi_draws(app.world(), root, case);
    }
}

#[test]
fn bevy_native_gltf_plugin_spawns_fresh_downstream_exports() {
    let cases = [procedural(), z_up_centimeters(), textured_obj()];
    let mut app = headless_native_gltf(&cases);
    for case in &cases {
        let (root, gltf_handle) = spawn_native_gltf(&mut app, case);
        verify_native_gltf_draws(app.world(), root, &gltf_handle, case);
    }
}

#[test]
#[should_panic(expected = "material binding")]
fn baozi_asset_server_rejects_swapped_primitive_materials() {
    let case = textured_obj();
    let mut app = headless_baozi(std::slice::from_ref(&case));
    let scene = load_world(&mut app, format!("smoke://{}", case.name));
    let root = spawn_world(&mut app, scene);
    swap_draw_materials(app.world_mut());
    verify_baozi_draws(app.world(), root, &case);
}

#[test]
#[should_panic(expected = "material binding")]
fn bevy_native_gltf_plugin_rejects_swapped_primitive_materials() {
    let case = textured_obj();
    let mut app = headless_native_gltf(std::slice::from_ref(&case));
    let (root, gltf_handle) = spawn_native_gltf(&mut app, &case);
    swap_draw_materials(app.world_mut());
    verify_native_gltf_draws(app.world(), root, &gltf_handle, &case);
}

struct Case {
    name: &'static str,
    glb: Vec<u8>,
    bounds: ([f32; 3], [f32; 3]),
    draws: usize,
    explicit_materials: usize,
    uv1: bool,
    textured_draws: usize,
    expected_primitives: &'static [ExpectedPrimitive],
}

fn procedural() -> Case {
    let mut sweep = Path3D::polyline(vec![[0.0; 3], [0.0, 2.5, 0.0]], false).unwrap();
    sweep.up_hint = Some([1.0, 0.0, 0.0]);
    let foot = Profile2D::rect(1.5, 1.125).unwrap();
    let sections = [0.0, 1.0].map(|height| LoftSection {
        profile: foot.clone(),
        transform: translation([0.0, height, 0.0]),
        seam_index: Some(0),
    });
    let mut builder = RecipeBuilder::new();
    for (name, base_color) in [
        ("body", [0.0, 0.0, 1.0, 1.0]),
        ("foot", [1.0, 0.0, 0.0, 1.0]),
        ("trim", [1.0, 1.0, 0.0, 1.0]),
    ] {
        builder = builder.material(
            name,
            MaterialDef {
                base_color,
                ..Default::default()
            },
        );
    }
    let recipe = builder
        .sweep("stock", Profile2D::rect(4.0, 3.0).unwrap(), sweep, None)
        .shell(
            "shell",
            "stock",
            0.3125,
            ShellDirection::Inward,
            Some(FaceSelector::Facing {
                dir: [0.0, 1.0, 0.0],
                angle_tol_deg: 1.0,
            }),
            SelectorAssertion::ExactCount(2),
        )
        .define("body", paint("shell", "body"))
        .loft("loft", sections.to_vec(), false, Some(4))
        .deform(
            "taper",
            "loft",
            DeformKind::Taper {
                axis: Axis::Y,
                scale_start: [1.0; 2],
                scale_end: [0.75, 0.875],
            },
            None,
        )
        .define("painted_foot", paint("taper", "foot"))
        .define("foot", shifted("painted_foot", [0.375, -0.75, 0.25]))
        .box_part("cutter", [1.5, 1.25, 0.75])
        .bevel_edges(
            "bevel",
            "cutter",
            EdgeSelector::All,
            0.0625,
            1,
            SelectorAssertion::ExactCount(12),
        )
        .define("painted_cutter", paint("bevel", "trim"))
        .define("hole", shifted("painted_cutter", [2.0625, 1.75, -0.125]))
        .define("tray", boolean(BooleanOp::Union, "body", "foot"))
        .define("drilled", boolean(BooleanOp::Difference, "tray", "hole"))
        .root(InstanceNode::new("drilled").transformed(TransformDef {
            translate: [2.0, 0.625, -1.5],
            rotate_deg: [0.0, 90.0, 0.0],
            ..Default::default()
        }))
        .build()
        .unwrap();
    let mut scene = compile_recipe(
        &recipe,
        &ModelBudget::default(),
        &CompileOptions::default(),
        &mut NoopAssetResolver,
        CsgControl::default(),
    )
    .unwrap()
    .scene;
    PackUvs::default()
        .with_destination(UvPackDestination::NewSet(1))
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    NarrowPositionsToF32
        .run(&mut scene, &mut PassContext::new())
        .unwrap();
    Case {
        name: "tray.glb",
        glb: export_glb(&scene, ExportMode::Strict),
        // The swept body supplies X/Z extrema after the quarter turn. The foot
        // projects 0.75 m below it before the 0.625 m root elevation.
        bounds: ([0.5, -0.125, -3.5], [3.5, 3.125, 0.5]),
        draws: 3,
        explicit_materials: 3,
        uv1: true,
        textured_draws: 0,
        expected_primitives: &[],
    }
}

fn z_up_centimeters() -> Case {
    let scene = Importer::default()
        .read_bytes("plate.usda", USDA)
        .unwrap()
        .scene;
    Case {
        name: "centimeters.glb",
        glb: export_glb(&scene, ExportMode::Lenient),
        // The Z-up stage maps (x, y, z) centimeters to (x, z, -y) meters.
        bounds: ([1.0, 3.0, -3.0], [3.0, 3.5, -2.0]),
        draws: 1,
        explicit_materials: 0,
        uv1: false,
        textured_draws: 0,
        expected_primitives: &[],
    }
}

fn textured_obj() -> Case {
    let mut io = MemoryAssetIo::new();
    for (name, bytes) in [("plate.obj", OBJ), ("plate.mtl", MTL), ("paint.png", PNG)] {
        io.insert(AssetPath::new(name).unwrap(), bytes.to_vec());
    }
    let scene = Importer::default()
        .read_asset(&io, &AssetPath::new("plate.obj").unwrap())
        .unwrap()
        .scene;
    Case {
        name: "materials.glb",
        glb: export_glb(&scene, ExportMode::Lenient),
        bounds: ([-2.0, 1.0, -1.0], [2.0, 3.0, 0.0]),
        draws: 2,
        explicit_materials: 2,
        uv1: false,
        textured_draws: 1,
        expected_primitives: TEXTURED_OBJ_PRIMITIVES,
    }
}

fn export_glb(scene: &Scene, mode: ExportMode) -> Vec<u8> {
    let (glb, _) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes("smoke.glb", scene)
        .unwrap();
    glb
}

fn headless(cases: &[Case]) -> App {
    let dir = Dir::default();
    for case in cases {
        dir.insert_asset(Path::new(case.name), case.glb.clone());
    }
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .register_asset_source(
            AssetSourceId::Name("smoke".into()),
            AssetSourceBuilder::new(move || Box::new(MemoryAssetReader { root: dir.clone() })),
        )
        .add_plugins((AssetPlugin::default(), TransformPlugin, VisibilityPlugin));
    app
}

fn headless_baozi(cases: &[Case]) -> App {
    let mut app = headless(cases);
    app.add_plugins(BaoziPlugin::default());
    app.finish();
    app.cleanup();
    app
}

fn headless_native_gltf(cases: &[Case]) -> App {
    let mut app = headless(cases);
    // PBR registers Bevy's glTF material handler without a render sub-app.
    app.init_asset::<Shader>()
        .init_asset_loader::<ShaderLoader>()
        .add_plugins((
            WorldSerializationPlugin,
            AnimationPlugin,
            ImagePlugin::default(),
            MeshPlugin,
            GltfPlugin::default(),
            PbrPlugin::default(),
        ))
        .register_type::<Name>()
        .register_type::<Transform>()
        .register_type::<GlobalTransform>()
        .register_type::<TransformTreeChanged>()
        .register_type::<ChildOf>()
        .register_type::<Children>()
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<Aabb>()
        .register_type::<Mesh3d>()
        .register_type::<GltfSceneName>()
        .register_type::<GltfMeshName>()
        .register_type::<GltfMaterialName>()
        .register_type::<GltfExtras>()
        .register_type::<GltfSceneExtras>()
        .register_type::<GltfMeshExtras>()
        .register_type::<GltfMaterialExtras>();
    app.finish();
    app.cleanup();
    app
}

fn load_world(app: &mut App, path: String) -> Handle<WorldAsset> {
    load_asset::<WorldAsset>(app, path)
}

fn load_asset<A: Asset>(app: &mut App, path: String) -> Handle<A> {
    let server = app.world().resource::<AssetServer>().clone();
    let asset = server.load::<A>(path.clone());
    advance(app, &path, |_| {
        if let LoadState::Failed(error) = server.load_state(asset.id()) {
            panic!("{path}: {error}");
        }
        match server.recursive_dependency_load_state(asset.id()) {
            RecursiveDependencyLoadState::Failed(error) => panic!("{path}: {error}"),
            _ => server.is_loaded_with_dependencies(asset.id()),
        }
    });
    asset
}

fn spawn_world(app: &mut App, scene: Handle<WorldAsset>) -> Entity {
    let root = app.world_mut().spawn(WorldAssetRoot(scene)).id();
    advance(app, "spawned WorldAsset", |world| {
        world.get::<WorldInstance>(root).is_some_and(|instance| {
            world
                .resource::<WorldInstanceSpawner>()
                .instance_is_ready(**instance)
        })
    });
    root
}

fn spawn_native_gltf(app: &mut App, case: &Case) -> (Entity, Handle<Gltf>) {
    let asset_path = format!("smoke://{}", case.name);
    let gltf = load_asset::<Gltf>(app, asset_path.clone());
    let scene_path = GltfAssetLabel::Scene(0).from_asset(asset_path).to_string();
    let scene = load_world(app, scene_path);
    (spawn_world(app, scene), gltf)
}

fn swap_draw_materials(world: &mut World) {
    let bindings: Vec<_> = world
        .query_filtered::<(Entity, &MeshMaterial3d<StandardMaterial>), With<Mesh3d>>()
        .iter(world)
        .map(|(entity, material)| (entity, material.clone()))
        .collect();
    let [(first, first_material), (second, second_material)] = bindings.as_slice() else {
        panic!("expected two textured OBJ draw entities with materials");
    };
    assert_ne!(first_material, second_material);
    world.entity_mut(*first).insert(second_material.clone());
    world.entity_mut(*second).insert(first_material.clone());
}

fn advance(app: &mut App, operation: &str, ready: impl Fn(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.update();
        if ready(app.world()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {operation}"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

fn verify_baozi_draws(world: &World, root: Entity, case: &Case) {
    // The default Baozi loader maps glTF's +Z front to Bevy's -Z front.
    verify_draws(world, root, case, Vec3::new(-1.0, 1.0, -1.0), "Baozi");
}

fn verify_draws(world: &World, root: Entity, case: &Case, axis_sign: Vec3, loader: &str) {
    let label = format!("{loader} {}", case.name);
    let meshes = world.resource::<Assets<Mesh>>();
    let materials = world.resource::<Assets<StandardMaterial>>();
    let images = world.resource::<Assets<Image>>();
    let mut material_ids = HashSet::new();
    let mut matched_primitives = HashSet::new();
    let mut draws = 0;
    let mut textured_draws = 0;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut pending = vec![root];
    while let Some(entity) = pending.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            pending.extend(children.iter());
        }
        let Some(Mesh3d(mesh)) = world.get::<Mesh3d>(entity) else {
            continue;
        };
        let Some(MeshMaterial3d(material_handle)) =
            world.get::<MeshMaterial3d<StandardMaterial>>(entity)
        else {
            panic!("{label}: entity {entity} has no MeshMaterial3d");
        };
        let mesh = meshes.get(mesh).unwrap();
        let transform = world.get::<GlobalTransform>(entity).unwrap();
        material_ids.insert(material_handle.id());
        let material = materials
            .get(material_handle)
            .expect("loaded draw material");
        verify_uv(mesh, Mesh::ATTRIBUTE_UV_0, &label);
        if case.uv1 {
            verify_uv(mesh, Mesh::ATTRIBUTE_UV_1, &label);
        }
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("{label}: drawable has no float3 positions");
        };
        for position in positions {
            let point = transform.transform_point(Vec3::from_array(*position)) * axis_sign;
            assert!(point.is_finite(), "{label}: {point}");
            min = min.min(point);
            max = max.max(point);
        }
        if !case.expected_primitives.is_empty() {
            let triangle = draw_triangle(mesh, positions, transform, axis_sign, &label);
            let expected = case
                .expected_primitives
                .iter()
                .find(|expected| {
                    expected.triangle.iter().all(|position| {
                        triangle
                            .iter()
                            .any(|point| point.abs_diff_eq(Vec3::from_array(*position), 1e-5))
                    })
                })
                .unwrap_or_else(|| panic!("{label}: unexpected primitive geometry {triangle:?}"));
            assert!(
                matched_primitives.insert(expected.name),
                "{label}: duplicate {} primitive",
                expected.name
            );
            verify_material_binding(material, images, expected, &label);
        }
        textured_draws += usize::from(material.base_color_texture.is_some());
        draws += 1;
    }
    assert_eq!(draws, case.draws, "{label}: mesh count");
    assert_eq!(
        material_ids.len(),
        case.draws,
        "{label}: bound material count"
    );
    assert_eq!(
        textured_draws, case.textured_draws,
        "{label}: textured draws"
    );
    assert_eq!(
        matched_primitives.len(),
        case.expected_primitives.len(),
        "{label}: matched primitives"
    );
    for (actual, expected) in [(min, case.bounds.0), (max, case.bounds.1)] {
        assert!(
            actual.abs_diff_eq(Vec3::from_array(expected), 1e-5),
            "{label}: expected {expected:?}, got {actual}"
        );
    }
    eprintln!(
        "{label}: {draws} draws, UV1={}, glTF-space bounds {min} to {max}",
        case.uv1
    );
}

fn draw_triangle(
    mesh: &Mesh,
    positions: &[[f32; 3]],
    transform: &GlobalTransform,
    axis_sign: Vec3,
    label: &str,
) -> [Vec3; 3] {
    assert_eq!(
        mesh.primitive_topology(),
        PrimitiveTopology::TriangleList,
        "{label}: primitive topology"
    );
    let indices: Vec<_> = match mesh.indices() {
        Some(indices) => indices.iter().collect(),
        None => (0..positions.len()).collect(),
    };
    let [a, b, c] = indices.as_slice() else {
        panic!("{label}: expected a single triangle in the draw");
    };
    [*a, *b, *c]
        .map(|index| transform.transform_point(Vec3::from_array(positions[index])) * axis_sign)
}

fn verify_material_binding(
    material: &StandardMaterial,
    images: &Assets<Image>,
    expected: &ExpectedPrimitive,
    label: &str,
) {
    let binding = format!("{label}: {} material binding", expected.name);
    match expected.base_color_texel {
        Some(texel) => {
            let image = material
                .base_color_texture
                .as_ref()
                .and_then(|handle| images.get(handle))
                .unwrap_or_else(|| panic!("{binding}: missing loaded base-color image"));
            assert_eq!(image.size(), UVec2::ONE, "{binding}: image size");
            assert_eq!(
                image.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb,
                "{binding}: image format"
            );
            assert_eq!(
                image.data.as_deref(),
                Some(texel.as_slice()),
                "{binding}: texel"
            );
        }
        None => assert!(
            material.base_color_texture.is_none()
                && material.emissive_texture.is_none()
                && material.metallic_roughness_texture.is_none()
                && material.normal_map_texture.is_none()
                && material.occlusion_texture.is_none(),
            "{binding}: unexpected texture"
        ),
    }
    assert_eq!(
        material.base_color.to_linear(),
        expected.base_color,
        "{binding}: base color"
    );
}

fn verify_native_gltf_draws(world: &World, root: Entity, gltf_handle: &Handle<Gltf>, case: &Case) {
    let gltfs = world.resource::<Assets<Gltf>>();
    let gltf_meshes = world.resource::<Assets<GltfMesh>>();
    let gltf_materials = world.resource::<Assets<GltfMaterial>>();
    let images = world.resource::<Assets<Image>>();
    let gltf = gltfs.get(gltf_handle).unwrap();

    let mut material_ids = HashSet::new();
    let mut textured_primitives = 0;
    for mesh_handle in &gltf.meshes {
        let gltf_mesh = gltf_meshes.get(mesh_handle).unwrap();
        for primitive in &gltf_mesh.primitives {
            if let Some(mat_handle) = &primitive.material {
                material_ids.insert(mat_handle.id());
                let material = gltf_materials.get(mat_handle).unwrap();
                if let Some(image) = &material.base_color_texture {
                    assert_eq!(
                        images.get(image).unwrap().size(),
                        UVec2::ONE,
                        "native glTF {}: base_color_texture size",
                        case.name
                    );
                    textured_primitives += 1;
                }
            }
        }
    }
    assert_eq!(
        material_ids.len(),
        case.explicit_materials,
        "native glTF {}: material count",
        case.name
    );
    assert_eq!(
        textured_primitives, case.textured_draws,
        "native glTF {}: textured primitives",
        case.name
    );

    // Native Bevy GltfPlugin preserves glTF coordinates by default.
    verify_draws(world, root, case, Vec3::ONE, "native glTF");
}

fn verify_uv(mesh: &Mesh, attribute: MeshVertexAttribute, case: &str) {
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(attribute) else {
        panic!("{case}: drawable is missing {}", attribute.name);
    };
    assert!(
        !uvs.is_empty() && uvs.len() == mesh.count_vertices(),
        "{case}"
    );
    assert!(
        uvs.iter().flatten().all(|value| value.is_finite()),
        "{case}"
    );
}

fn paint(source: &str, material: &str) -> NodeDef {
    NodeDef::PaintMaterial {
        source: source.into(),
        selector: FaceSelector::All,
        material: material.into(),
        assertion: SelectorAssertion::default(),
    }
}

fn translation(translate: [f64; 3]) -> TransformDef {
    TransformDef {
        translate,
        ..Default::default()
    }
}

fn shifted(source: &str, offset: [f64; 3]) -> NodeDef {
    NodeDef::Transform {
        source: source.into(),
        transform: translation(offset),
    }
}

fn boolean(op: BooleanOp, left: &str, right: &str) -> NodeDef {
    NodeDef::Boolean {
        op,
        left: left.into(),
        right: right.into(),
        engine: None,
    }
}
