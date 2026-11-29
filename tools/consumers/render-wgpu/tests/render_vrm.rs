#[path = "common/animated_roundtrip.rs"]
#[allow(dead_code)]
mod animated_roundtrip;
#[allow(dead_code)]
mod common;

use baozi::scene::{
    AnimationChannel, AnimationClip, AnimationInterpolation, AnimationTarget, AnimationValues,
    Material, MeshInstanceId, MorphDelta,
};
use baozi::{ExportMode, ImportMode, Importer};
use baozi_render_wgpu::{CameraInput, RenderSettings};

#[test]
fn vrm_avatar_and_animated_morph_match_glb_readback() {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let mut scene = importer
        .read_bytes(
            "avatar.vrm",
            include_bytes!("../../../../fuzz/corpus/gltf_import/vrm_avatar.gltf"),
        )
        .unwrap()
        .scene;
    assert!(scene.metadata.contains_key("vrm"));
    let material = scene.add_material(Material {
        double_sided: true,
        ..Material::default()
    });
    scene.meshes[0].primitives[0].material = Some(material);
    scene.meshes[0].primitives[0].morph_deltas[0].positions =
        Some(MorphDelta::Dense(vec![[0.75, 0.0, 0.0]; 3]));
    scene.add_animation(AnimationClip::new(
        1.0,
        vec![AnimationChannel::new(
            AnimationTarget::MeshInstanceMorphWeights(MeshInstanceId::new(0)),
            AnimationInterpolation::Linear,
            vec![0.0, 1.0],
            AnimationValues::MorphWeights {
                target_count: 1,
                values: vec![0.0, 1.0],
            },
        )],
    ));
    let roundtrip = animated_roundtrip::verify_with_materials(
        scene,
        &importer,
        Some(0),
        &[0.0, 0.37, 0.73],
        RenderSettings {
            width: 144,
            height: 128,
            camera: CameraInput::Eye([-0.5, 0.5, 2.5]),
        },
        ExportMode::Strict,
    );
    assert!(roundtrip.metadata.contains_key("vrm"));
}
