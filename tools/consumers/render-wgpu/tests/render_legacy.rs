#[path = "common/animated_roundtrip.rs"]
#[allow(dead_code)]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use std::path::Path;

use baozi::scene::Material;
use baozi::{ExportMode, ImportMode, Importer, Pipeline, SceneSpace};
use baozi_render_wgpu::RenderSettings;

#[test]
fn pinned_obj_ply_stl_and_3mf_match_glb_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../assets/fixtures/references/assimp/test/models");
    for (path, mode) in [
        ("OBJ/box_without_lineending.obj", ImportMode::Lenient),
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
