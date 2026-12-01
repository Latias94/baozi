#![cfg(feature = "urdf")]

use baozi_core::{
    AttributeDomain, AuthoredTransform, FrontFaceWinding, LogicalMesh, Node, Primitive, Quat,
    Scene, SceneSpace, TexcoordChannel, TexcoordValues, TopologyKind, Vec3,
};
use baozi_format_robotics::UrdfImporter;
use baozi_import::{
    AssetPath, FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportError,
    ImportLimits, ImportMode, Importer, MemoryAssetIo,
};

struct StaticMesh;

impl FormatImporter for StaticMesh {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("sample-mesh", "Test mesh", &["testmesh"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        assert_eq!(&*ctx.read_primary()?, b"mesh payload");
        let mut scene = Scene::new();
        scene.space = SceneSpace {
            unit_scale_to_meters: Some(0.01),
            front_face_winding: Some(FrontFaceWinding::Clockwise),
            ..SceneSpace::GLTF
        };
        let mut node = Node::new();
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::new(0.0, 200.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        let node = scene.add_root_node(node);
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0f32, 0.0, 0.0], [0.0, 100.0, 0.0], [100.0, 0.0, 0.0]].into(),
        );
        primitive.texcoords.push(TexcoordChannel::new(
            AttributeDomain::Corner,
            TexcoordValues::Vec2(vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]]),
        ));
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        scene.add_mesh_instance(node, mesh)?;
        Ok(scene)
    }
}

#[test]
fn nested_mesh_units_basis_uv_and_winding_are_applied_once_for_shared_placements() {
    let root = AssetPath::new("assets/robot.urdf").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        root.clone(),
        &br#"<robot name="rig"><link name="base">
        <visual><geometry><mesh filename="shape.testmesh" scale="2 2 2"/></geometry></visual>
        <visual><geometry><mesh filename="./shape.testmesh"/></geometry></visual>
    </link></robot>"#[..],
    );
    io.insert(
        AssetPath::new("assets/shape.testmesh").unwrap(),
        &b"mesh payload"[..],
    );
    let importer = Importer::new(FormatRegistry::new())
        .with_format(UrdfImporter)
        .with_format(StaticMesh)
        .with_format_id("urdf")
        .with_mode(ImportMode::Strict)
        .with_limits(ImportLimits::default().with_max_files(2).with_max_meshes(1));
    let report = importer.read_asset(&io, &root).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.loaded_assets().count(), 2);
    let scene = report.scene;
    assert_eq!(scene.space, SceneSpace::BLENDER);
    assert_eq!(scene.meshes.len(), 1);
    assert_eq!(scene.mesh_instances.len(), 2);
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.indices.as_deref(), Some([0, 2, 1].as_slice()));
    assert_eq!(
        primitive.texcoords[0].values,
        TexcoordValues::Vec2(vec![[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]])
    );
    let bounds = scene.compute_bounds().unwrap();
    assert!((bounds.min - Vec3::new(0.0, 0.0, 2.0)).length() < 1e-6);
    assert!((bounds.max - Vec3::new(2.0, 0.0, 6.0)).length() < 1e-6);
}
