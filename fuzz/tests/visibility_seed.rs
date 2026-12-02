use baozi::{ImportMode, scene::AnimationValues};
use baozi_fuzz::support::read_gltf;

#[test]
fn node_visibility_seed_exercises_inheritance_and_boolean_animation() {
    let bytes = include_bytes!("../corpus/gltf_import/node_visibility.gltf");
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let report = read_gltf(bytes, mode).unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        assert_eq!(scene.compute_effective_visibility(), [false, false]);
        assert!(scene.nodes[1].visible);
        assert_eq!(scene.nodes[1].mesh_instances.len(), 1);
        assert_eq!(
            scene.animations[0].channels[0].values,
            AnimationValues::Bool(vec![false, true]),
        );
    }
}
