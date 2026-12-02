#![cfg(any(feature = "urdf", feature = "mjcf"))]

use baozi_core::{
    AuthoredTransform, LogicalMesh, Node, Primitive, Quat, Scene, SceneSpace, TopologyKind, Vec3,
};
#[cfg(feature = "mjcf")]
use baozi_format_robotics::MjcfImporter;
#[cfg(feature = "urdf")]
use baozi_format_robotics::UrdfImporter;
use baozi_import::{
    AssetPath, FormatImporter, FormatInfo, ImportContext, ImportError, ImportLimits, ImportMode,
    Importer, MemoryAssetIo,
};

struct MixedVisibilityMesh;

impl FormatImporter for MixedVisibilityMesh {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("mixed-visibility", "Test scene", &["testmesh"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let _ = ctx.read_primary()?;
        let mut scene = Scene::new();
        scene.space = SceneSpace::BLENDER;
        let primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
        );
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        for (offset, visible) in [(2.0, false), (5.0, true)] {
            let mut root = Node::new();
            root.visible = visible;
            root.transform = AuthoredTransform::Trs {
                translation: Vec3::new(offset, 0.0, 0.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            };
            let root = scene.add_root_node(root);
            let child = scene.add_child_node(root, Node::new())?;
            scene.add_mesh_instance(child, mesh)?;
        }
        Ok(scene)
    }
}

fn assert_nested_visibility(importer: Importer, name: &str, model: &[u8]) {
    let root = AssetPath::new(name).unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(root.clone(), model);
    io.insert(
        AssetPath::new("shape.testmesh").unwrap(),
        &b"test scene"[..],
    );
    let report = importer
        .with_format(MixedVisibilityMesh)
        .with_limits(ImportLimits::default().with_max_meshes(1))
        .with_mode(ImportMode::Strict)
        .read_asset(&io, &root)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 2);
    assert_eq!(scene.mesh_instances[0].mesh, scene.mesh_instances[1].mesh);
    let effective = scene.compute_effective_visibility();
    let worlds = scene.compute_world_transforms();
    let placements: Vec<_> = scene
        .placements(&worlds)
        .map(|placement| {
            (
                placement.transform.transform_point3(Vec3::ZERO).x,
                effective[placement.node.unwrap().index()],
            )
        })
        .collect();
    assert_eq!(placements, [(2.0, false), (5.0, true)]);
}

#[cfg(feature = "urdf")]
#[test]
fn urdf_nested_mesh_keeps_visible_and_hidden_placements_of_one_mesh() {
    assert_nested_visibility(
        Importer::default().with_format(UrdfImporter),
        "robot.urdf",
        br#"<robot name="rig"><link name="base">
        <visual><geometry><mesh filename="shape.testmesh"/></geometry></visual>
        </link></robot>"#,
    );
}

#[cfg(feature = "mjcf")]
#[test]
fn mjcf_nested_mesh_keeps_visible_and_hidden_placements_of_one_mesh() {
    assert_nested_visibility(
        Importer::default().with_format(MjcfImporter),
        "robot.mjcf",
        br#"<mujoco>
        <asset><mesh name="shape" file="shape.testmesh"/></asset>
        <worldbody><geom type="mesh" mesh="shape"/></worldbody>
        </mujoco>"#,
    );
}
