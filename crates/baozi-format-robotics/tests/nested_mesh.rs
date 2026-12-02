#![cfg(feature = "urdf")]

use baozi_core::{
    AttributeDomain, AuthoredTransform, FrontFaceWinding, LogicalMesh, MetadataValue, Node,
    Primitive, Quat, Scene, SceneSpace, TexcoordChannel, TexcoordValues, TopologyKind, Vec3,
};
use baozi_format_robotics::UrdfImporter;
use baozi_import::{
    AssetPath, DecodeBudget, FormatImporter, FormatInfo, FormatRegistry, ImportContext,
    ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo,
};

struct StaticMesh;
const PROPERTY: &str = "user:authored";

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
        DecodeBudget::new(*ctx.limits(), ctx.budget()).charge_custom_property(PROPERTY.len(), 0)?;
        primitive
            .metadata
            .insert(PROPERTY.into(), MetadataValue::Bool(true));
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
fn sibling_urdf_meshes_share_custom_property_count_and_byte_limits() {
    let root = AssetPath::new("robot.urdf").unwrap();
    let first = AssetPath::new("first.testmesh").unwrap();
    let second = AssetPath::new("second.testmesh").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        root.clone(),
        &br#"<robot name="rig"><link name="base">
        <visual><geometry><mesh filename="first.testmesh"/></geometry></visual>
        <visual><geometry><mesh filename="second.testmesh"/></geometry></visual>
    </link></robot>"#[..],
    );
    for path in [first, second.clone()] {
        io.insert(path, &b"mesh payload"[..]);
    }
    let property_bytes = (size_of::<(String, MetadataValue)>() + PROPERTY.len()) as u64;
    let make_importer = |limits| {
        Importer::new(FormatRegistry::new())
            .with_format(UrdfImporter)
            .with_format(StaticMesh)
            .with_mode(ImportMode::Strict)
            .with_limits(limits)
    };
    let limits = ImportLimits::default().with_max_custom_properties(2);
    let report = make_importer(limits.with_max_custom_property_bytes(2 * property_bytes))
        .read_asset(&io, &root)
        .unwrap();
    assert_eq!(report.scene.meshes.len(), 2);
    assert!(
        report
            .scene
            .meshes
            .iter()
            .all(|mesh| mesh.primitives[0].metadata[PROPERTY] == MetadataValue::Bool(true))
    );
    for (limits, resource) in [
        (limits.with_max_custom_properties(1), "custom properties"),
        (
            limits.with_max_custom_property_bytes(property_bytes),
            "custom property bytes",
        ),
    ] {
        let error = make_importer(limits).read_asset(&io, &root).unwrap_err();
        assert_eq!(error.asset_path(), Some(&second));
        assert!(
            matches!(error.kind(), ImportErrorKind::LimitExceeded { resource: actual, .. } if *actual == resource)
        );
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

struct UnityLeftHandedMesh;

impl FormatImporter for UnityLeftHandedMesh {
    fn info(&self) -> FormatInfo {
        FormatInfo::new("unity-mesh", "Unity LH test mesh", &["unitymesh"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let _ = ctx.read_primary()?;
        let mut scene = Scene::new();
        scene.space = SceneSpace {
            unit_scale_to_meters: Some(0.5),
            ..SceneSpace::UNITY
        };
        let mut mat = baozi_core::Material::default();
        mat.volume = Some(baozi_core::VolumeFactors {
            thickness: 2.0,
            attenuation_distance: Some(4.0),
            attenuation_color: [1.0; 3],
        });
        let mat_id = scene.add_material(mat);
        let node = scene.add_root_node(Node::new());
        // In Unity (LH, +Y up, +Z front, CW front-face), CW triangle (0,0,0)->(0,1,0)->(1,0,0) faces -Z.
        let mut primitive = Primitive::new(
            TopologyKind::Triangles,
            vec![[0.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]].into(),
        );
        primitive.normals = Some(baozi_core::TypedAttribute::new(
            AttributeDomain::Vertex,
            vec![[0.0, 0.0, -1.0]; 3],
        ));
        primitive.tangents = Some(baozi_core::TangentAttribute::new(
            AttributeDomain::Vertex,
            vec![[1.0, 0.0, 0.0, 1.0]; 3],
            baozi_core::TangentBasis::MikkTSpace(0),
        ));
        primitive.material = Some(mat_id);
        let mesh = scene.add_mesh(LogicalMesh::new(vec![primitive]));
        scene.add_mesh_instance(node, mesh)?;
        Ok(scene)
    }
}

#[test]
fn left_handed_nested_mesh_preserves_outward_winding_tangent_handedness_and_volume_units() {
    let root = AssetPath::new("robots/arm.urdf").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        root.clone(),
        &br#"<robot name="lh"><link name="base">
        <visual><geometry><mesh filename="meshes/part.unitymesh"/></geometry></visual>
    </link></robot>"#[..],
    );
    io.insert(
        AssetPath::new("robots/meshes/part.unitymesh").unwrap(),
        &b"lh"[..],
    );

    // Minimal custom AssetIo that only implements open(), exercising import_nested_from in a subdir.
    struct MinimalIo<'a>(&'a MemoryAssetIo);
    impl baozi_import::AssetIo for MinimalIo<'_> {
        fn open(
            &self,
            path: &AssetPath,
        ) -> Result<baozi_import::AssetHandle, baozi_import::IoError> {
            self.0.open(path)
        }
    }

    let importer = Importer::new(FormatRegistry::new())
        .with_format(UrdfImporter)
        .with_format(UnityLeftHandedMesh)
        .with_mode(ImportMode::Strict);
    let report = importer.read_asset(&MinimalIo(&io), &root).unwrap();
    let scene = &report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.space, SceneSpace::BLENDER);

    // Instance transform must stay proper (det > 0), not reflected.
    let instance = &scene.mesh_instances[0];
    if let Some(locals) = &instance.instance_transforms {
        for local in locals {
            assert!(local.to_matrix().determinant3x3_f64() > 0.0);
        }
    }
    let prim = &scene.meshes[0].primitives[0];
    let positions = prim.positions.as_f32().unwrap();
    let idx = prim.indices.as_deref().unwrap();
    let p0 = Vec3::from_array(positions[idx[0] as usize]);
    let p1 = Vec3::from_array(positions[idx[1] as usize]);
    let p2 = Vec3::from_array(positions[idx[2] as usize]);
    let cross = (p1 - p0).cross(p2 - p0);
    let normal = Vec3::from_array(prim.normals.as_ref().unwrap().values[idx[0] as usize]);
    assert!(
        cross.dot(normal) > 0.0,
        "winding cross {cross:?} must align with outward normal {normal:?}"
    );
    // Reflection into right-handed Blender must flip tangent w handedness from +1 to -1.
    assert_eq!(prim.tangents.as_ref().unwrap().values[0][3], -1.0);
    // Unit scale 0.5 must scale Material::volume lengths.
    let volume = scene.materials[0].volume.unwrap();
    assert_eq!(volume.thickness, 1.0);
    assert_eq!(volume.attenuation_distance, Some(2.0));
}
