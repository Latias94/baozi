#[path = "common/animated_roundtrip.rs"]
#[allow(dead_code)]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use std::path::Path;

use baozi::scene::{
    AttributeDomain, ColorChannel, ColorInterpretation, FrontFaceWinding, Material, ShadingModel,
};
use baozi::{ExportMode, ImportMode, Importer, Pipeline, SceneSpace};
use baozi_render_wgpu::{CameraInput, RenderSettings};

const ASSIMP_MODELS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../assets/fixtures/references/assimp/test/models"
);

#[test]
fn pinned_ply_stl_and_3mf_match_glb_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let fixtures = Path::new(ASSIMP_MODELS);
    for (path, mode) in [
        ("PLY/cube_binary_starts_with_nl.ply", ImportMode::Strict),
        ("STL/triangle_with_two_solids.stl", ImportMode::Lenient),
        ("3MF/box.3mf", ImportMode::Strict),
    ] {
        let mut scene = Importer::default()
            .with_mode(mode)
            .read_file(fixtures.join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}"))
            .scene;
        scene.materials.clear();
        let material = scene.add_material(Material {
            double_sided: true,
            ..Material::default()
        });
        for primitive in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            primitive.material = Some(material);
        }
        Pipeline::new()
            .with_target_space(SceneSpace::GLTF)
            .run(&mut scene)
            .unwrap();
        animated_roundtrip::verify_with_materials(
            scene,
            &importer,
            None,
            &[],
            RenderSettings::default(),
            ExportMode::Lenient,
        );
    }
}

#[test]
fn closed_obj_box_culls_by_winding_through_glb() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let mut scene = Importer::default()
        .with_mode(ImportMode::Lenient)
        .read_file(Path::new(ASSIMP_MODELS).join("OBJ/box_without_lineending.obj"))
        .unwrap()
        .scene;
    scene.space = SceneSpace::WGPU;
    scene.materials.clear();
    let material = scene.add_material(Material {
        shading_model: ShadingModel::Unlit,
        double_sided: false,
        ..Material::default()
    });
    let near_face = [1.0, 0.0, 0.0, 1.0];
    let far_face = [0.0, 0.0, 1.0, 1.0];
    let primitive = &mut scene.meshes[0].primitives[0];
    primitive.material = Some(material);
    let positions = &primitive.positions;
    primitive.colors.push(ColorChannel {
        name: Some("COLOR_0".into()),
        domain: AttributeDomain::Vertex,
        color_space: ColorInterpretation::LinearColor,
        values: (0..positions.len())
            .map(|index| {
                if positions.get_f64(index)[2] > 0.0 {
                    near_face
                } else {
                    far_face
                }
            })
            .collect(),
    });
    let settings = RenderSettings {
        width: 64,
        height: 64,
        camera: CameraInput::Eye([0.0, 0.0, 2.0]),
    };
    for (winding, expected) in [
        (FrontFaceWinding::CounterClockwise, near_face),
        (FrontFaceWinding::Clockwise, far_face),
    ] {
        scene.space.front_face_winding = Some(winding);
        let roundtrip = animated_roundtrip::verify_with_frame_check(
            scene.clone(),
            &importer,
            None,
            &[],
            settings,
            ExportMode::Lenient,
            |label, frame| {
                assert_eq!(frame.draws.len(), 1, "{label} draw count");
                assert_eq!(frame.draws[0].index_count, 36, "{label} cube index count");
                assert_eq!(
                    frame.pixel(frame.width / 2, frame.height / 2),
                    Some(expected),
                    "{label} center pixel with {winding:?} front faces"
                );
            },
        );
        assert!(roundtrip.meshes[0].primitives[0].normals.is_some());
    }
}
