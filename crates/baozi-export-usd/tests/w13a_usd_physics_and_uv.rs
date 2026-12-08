#![forbid(unsafe_code)]

// The facade integration target runs w13a_usd_physics_and_uv/uv.rs with the model compiler,
// glTF importer and image decoder enabled.
use baozi_core::{Node, RigidBodyKind, RigidBodyPhysics, Scene, SceneSpace};
use baozi_export::{ExportErrorKind, ExportMode, ExportRegistry, Exporter};
use baozi_export_usd::UsdExporter;
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};
use glam::{DMat3, DQuat, DVec3};

fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(UsdExporter).unwrap();
    Exporter::new(registry).with_mode(ExportMode::Strict)
}

fn importer() -> Importer {
    Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
}

fn inertia_scene(inertia: [f64; 6], mass: f64) -> Scene {
    let mut scene = Scene::new();
    scene.space = SceneSpace::BLENDER;
    let mut node = Node::new();
    node.rigid_body = Some(RigidBodyPhysics::new(
        RigidBodyKind::Dynamic,
        mass,
        [0.0; 3],
        inertia,
    ));
    scene.add_root_node(node);
    scene
}

#[test]
fn rotated_cylinder_inertia_reconstructs_from_usd_principal_axes() {
    let (mass, radius, height) = (3.0, 1.0, 1.0);
    let axial = 0.5 * mass * radius * radius;
    let transverse = mass * (3.0 * radius * radius + height * height) / 12.0;
    let local = DMat3::from_diagonal(DVec3::new(axial, transverse, transverse));
    // The dyadic quaternion component ratio survives storage in quatf.
    let axes = DMat3::from_quat(DQuat::from_xyzw(2.0, 1.0, 0.0, 0.0).normalize());
    let [x, y, z] = (axes * local * axes.transpose()).to_cols_array_2d();
    let expected = [x[0], y[1], z[2], x[1], x[2], y[2]];
    assert!(expected[3].abs() > 0.2);
    let scene = inertia_scene(expected, mass);

    for name in ["cylinder.usda", "cylinder.usdc", "cylinder.usdz"] {
        let (assets, _) = exporter().export_to_memory(name, &scene).unwrap();
        let restored = importer().read_bytes(name, &assets.primary).unwrap().scene;
        let actual = restored
            .nodes
            .iter()
            .find_map(|node| node.rigid_body)
            .unwrap();
        let residual = actual
            .inertia_tensor
            .into_iter()
            .zip(expected)
            .map(|(actual, expected)| (actual - expected).abs())
            .fold(0.0, f64::max);
        assert!(residual < 1e-12, "{name}: {residual:e}");
    }
}

#[test]
fn inertia_triangle_inequality_uses_principal_moments_and_clamps_roundoff() {
    // Every diagonal meets the inequality, but the largest eigenvalue (2.125) does not.
    let impossible = inertia_scene([1.5, 1.5, 0.5, 0.625, 0.0, 0.0], 1.0);
    impossible.validate().unwrap();
    let mut bytes = Vec::new();
    let error = exporter()
        .export_to_writer("impossible.usda", &impossible, &mut bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("triangle inequality"))
    );
    assert!(bytes.is_empty());

    let near_boundary = inertia_scene([0.3 + 1e-11, 0.2, 0.1, 0.0, 0.0, 0.0], 1.0);
    let name = "boundary.usdc";
    let (assets, _) = exporter().export_to_memory(name, &near_boundary).unwrap();
    let restored = importer().read_bytes(name, &assets.primary).unwrap().scene;
    let [largest, middle, smallest, ..] = restored
        .nodes
        .iter()
        .find_map(|node| node.rigid_body)
        .unwrap()
        .inertia_tensor;
    assert!(largest <= middle + smallest);
    assert!((largest - 0.3).abs() < 3e-8);
}
