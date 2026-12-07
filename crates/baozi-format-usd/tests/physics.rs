use baozi_core::{CollisionRole, KinematicJointKind, MetadataValue, NodeId, RigidBodyKind};
use baozi_eval::{KinematicSweepConfig, audit::analyze_kinematic_sweep};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

#[test]
fn separately_bound_physics_material_uses_stage_mass_and_length_units() {
    let source = br#"#usda 1.0
(
    metersPerUnit = 0.5
    kilogramsPerUnit = 2
)
def Xform "Link" (prepend apiSchemas = ["PhysicsRigidBodyAPI", "PhysicsMassAPI", "MaterialBindingAPI"]) {
    bool physics:rigidBodyEnabled = false
    float physics:mass = 2.5
    point3f physics:centerOfMass = (0.25, 0.5, 0.75)
    float3 physics:diagonalInertia = (1, 2, 3)
    quatf physics:principalAxes = (0, 0, 0, 0)
    rel material:binding:physics = <../Rubber>
    def Cube "Painted" (prepend apiSchemas = ["PhysicsCollisionAPI", "MaterialBindingAPI"]) {
        rel material:binding = </Paint>
    }
    def Cube "Bare" (prepend apiSchemas = ["PhysicsCollisionAPI"]) {}
}
def Material "Rubber" (prepend apiSchemas = ["PhysicsMaterialAPI"]) {
    float physics:density = 80
    float physics:staticFriction = 0.75
    float physics:dynamicFriction = 0.5
    float physics:restitution = 0.25
}
def Material "Paint" {
    token outputs:surface.connect = </Paint/Surface.outputs:surface>
    def Shader "Surface" {
        uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor = (0.25, 0.5, 0.75)
        token outputs:surface
    }
}
"#;
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes("materials.usda", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let body = scene[NodeId(0)].rigid_body.unwrap();
    assert_eq!(body.kind, RigidBodyKind::Static);
    assert_eq!(body.mass_kg, 5.0);
    assert_eq!(body.center_of_mass, [0.25, 0.5, 0.75]);
    assert_eq!(body.inertia_tensor, [2.0, 4.0, 6.0, 0.0, 0.0, 0.0]);
    assert_eq!(scene.mesh_instances.len(), 2);
    for instance in &scene.mesh_instances {
        assert_eq!(instance.collision_role, CollisionRole::VisualAndCollision);
        let material = &scene[scene[instance.mesh].primitives[0].material.unwrap()];
        let physics = material.physics.unwrap();
        assert_eq!(physics.static_friction, Some(0.75));
        assert_eq!(physics.dynamic_friction, Some(0.5));
        assert_eq!(physics.restitution, Some(0.25));
        assert_eq!(physics.density_kg_m3, Some(1280.0));
        if scene[instance.node].name.as_deref() == Some("Painted") {
            assert_eq!(
                material.pbr_metallic_roughness.unwrap().base_color,
                [0.25, 0.5, 0.75, 1.0]
            );
        }
    }
}

#[test]
fn joint_targets_reparent_static_frames_and_preserve_an_unbounded_revolute() {
    let source = br#"#usda 1.0
(metersPerUnit = 1)
def Xform "Assembly" {
    def Xform "Base" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {
        bool physics:rigidBodyEnabled = false
        double3 xformOp:translate = (2, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }
    def Xform "Link" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {
        bool physics:kinematicEnabled = true
        double3 xformOp:translate = (5, 0, 0)
        uniform token[] xformOpOrder = ["!resetXformStack!", "xformOp:translate"]
    }
    def PhysicsRevoluteJoint "Hinge" {
        rel physics:body0 = <../Base>
        rel physics:body1 = <../Link>
        float physics:lowerLimit = -inf
        float physics:upperLimit = inf
    }
}
"#;
    let report = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict)
        .read_bytes("hinge.usda", source)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let node = &scene[NodeId(2)];
    assert_eq!(node.parent, Some(NodeId(1)));
    assert_eq!(
        node.transform.to_matrix().transform_point3_f64([0.0; 3]),
        [3.0, 0.0, 0.0]
    );
    let joint = node.joint.as_ref().unwrap();
    assert_eq!(joint.kind, KinematicJointKind::Continuous);
    assert_eq!(joint.axis, [1.0, 0.0, 0.0]);
    assert!(joint.limits.is_none());
}

#[test]
fn unsupported_physics_keeps_lenient_sweeps_incomplete_and_strict_imports_fail() {
    for (body, detail) in [
        (
            r#"def PhysicsSphericalJoint "Ball" {}"#,
            "PhysicsSphericalJoint",
        ),
        (
            r#"def Plane "Ground" (prepend apiSchemas = ["PhysicsCollisionAPI"]) {}"#,
            "PhysicsCollisionAPI",
        ),
        (
            r#"def Mesh "Hulls" (prepend apiSchemas = ["PhysicsCollisionAPI", "PhysicsMeshCollisionAPI"]) {
    point3f[] points = [(0, 0, 0), (0, 1, 0), (1, 0, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    uniform token subdivisionScheme = "none"
    uniform token physics:approximation = "convexDecomposition"
}"#,
            "convexDecomposition",
        ),
    ] {
        let source = format!("#usda 1.0\n{body}\n");
        let importer = Importer::default().with_format(UsdImporter);
        let report = importer
            .read_bytes("partial.usda", source.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "usd.physics_omitted"
                    && diagnostic.message.contains(detail))
        );
        assert_eq!(
            report.scene.metadata.get("baozi.usd.physics_omitted"),
            Some(&MetadataValue::Bool(true))
        );
        let sweep =
            analyze_kinematic_sweep(&report.scene, &KinematicSweepConfig::default(), None).unwrap();
        assert!(sweep.incomplete && !sweep.passed);
        assert_eq!(sweep.pose_evaluations, 0);
        let error = importer
            .with_mode(ImportMode::Strict)
            .read_bytes("partial.usda", source.as_bytes())
            .unwrap_err();
        assert!(error.to_string().contains(detail));
    }
}
