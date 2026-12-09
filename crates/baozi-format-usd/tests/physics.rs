use baozi_core::{CollisionRole, KinematicJointKind, MetadataValue, NodeId, RigidBodyKind};
use baozi_eval::{KinematicSweepConfig, audit::analyze_kinematic_sweep};
use baozi_format_usd::UsdImporter;
use baozi_import::{ImportMode, Importer};

#[test]
fn native_mimic_schemas_resolve_forward_relative_joint_targets_and_convert_units() {
    for (schema, properties) in [
        (
            "NewtonMimicAPI",
            r#"
        rel newton:mimicJoint = <../Leader>
        float newton:mimicCoef0 = 5
        float newton:mimicCoef1 = 2"#,
        ),
        (
            "PhysxMimicJointAPI:rotY",
            r#"
        rel physxMimicJoint:rotY:referenceJoint = <../Leader>
        float physxMimicJoint:rotY:offset = -5
        float physxMimicJoint:rotY:gearing = -2"#,
        ),
        (
            "PhysxMimicJointAPI:transY",
            r#"
        rel physxMimicJoint:transY:referenceJoint = <../Leader>
        float physxMimicJoint:transY:offset = -5
        float physxMimicJoint:transY:gearing = -2"#,
        ),
    ] {
        let source = format!(
            r#"#usda 1.0
(metersPerUnit = 0.01)
def Xform "Assembly" {{
    def Xform "Base" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {{
        bool physics:rigidBodyEnabled = false
    }}
    def Xform "Arm" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {{
        bool physics:kinematicEnabled = true
    }}
    def Xform "Slide" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {{
        bool physics:kinematicEnabled = true
    }}
    def PhysicsPrismaticJoint "Follower" (prepend apiSchemas = ["{schema}"]) {{
        uniform token physics:axis = "Y"
        rel physics:body0 = <../Arm>
        rel physics:body1 = <../Slide>
        {properties}
    }}
    def PhysicsRevoluteJoint "Leader" (displayName = "Drive hinge") {{
        rel physics:body0 = <../Base>
        rel physics:body1 = <../Arm>
        float physics:lowerLimit = -90
        float physics:upperLimit = 90
    }}
}}
"#
        );
        let report = Importer::default()
            .with_format(UsdImporter)
            .with_mode(ImportMode::Strict)
            .read_bytes("mimic.usda", source.as_bytes())
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let joint = report
            .scene
            .nodes
            .iter()
            .filter_map(|node| node.joint.as_ref())
            .find(|joint| joint.name == "Follower")
            .unwrap();
        let mimic = joint.mimic.as_ref().unwrap();
        assert_eq!(mimic.joint, "Drive hinge");
        assert_eq!(mimic.offset, 0.05);
        assert!((mimic.multiplier - 0.02_f64.to_degrees()).abs() < 1e-12);
    }
}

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
fn legacy_nested_and_external_flat_articulations_restore_the_same_joint_tree() {
    let source = r#"#usda 1.0
(metersPerUnit = 1)
def Xform "Assembly" ROOT_SCHEMA {
    def Xform "Base" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {
        bool physics:rigidBodyEnabled = false
        double3 xformOp:translate = (1048576.03125, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    BASE_END
    def Xform "Slider" (prepend apiSchemas = ["PhysicsRigidBodyAPI"]) {
        bool physics:kinematicEnabled = true
        double3 xformOp:translate = (TRANSLATION, 0, 0)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }
    NESTED_END
    def PhysicsPrismaticJoint "Slide" {
        uniform token physics:axis = "X"
        float physics:lowerLimit = -0.125
        float physics:upperLimit = 0.25
        point3f physics:localPos0 = (0.125, 0, 0)
        point3f physics:localPos1 = (0, 0, 0)
        rel physics:body0 = </Assembly/Base>
        rel physics:body1 = <BODY_PATH>
    }
}
"#;
    let read = |flat| {
        let input = if flat {
            source
                .replace(
                    "ROOT_SCHEMA",
                    "(prepend apiSchemas = [\"PhysicsArticulationRootAPI\"])",
                )
                .replace("BASE_END", "}")
                .replace("NESTED_END", "")
                .replace("TRANSLATION", "1048576.15625")
                .replace("BODY_PATH", "/Assembly/Slider")
        } else {
            source
                .replace("ROOT_SCHEMA", "")
                .replace("BASE_END", "")
                .replace("NESTED_END", "}")
                .replace("TRANSLATION", "0.125")
                .replace("BODY_PATH", "/Assembly/Base/Slider")
        };
        Importer::default()
            .with_format(UsdImporter)
            .with_mode(ImportMode::Strict)
            .read_bytes("assembly.usda", input.as_bytes())
            .unwrap()
            .scene
    };
    let nested = read(false);
    let flat = read(true);
    for scene in [&nested, &flat] {
        assert_eq!(scene[NodeId(2)].parent, Some(NodeId(1)));
        assert_eq!(
            scene.compute_world_transforms_f64()[2][3],
            [1048576.15625, 0.0, 0.0, 1.0]
        );
    }
    assert_eq!(flat[NodeId(2)].joint, nested[NodeId(2)].joint);
    let config = KinematicSweepConfig::default();
    assert_eq!(
        analyze_kinematic_sweep(&flat, &config, None).unwrap(),
        analyze_kinematic_sweep(&nested, &config, None).unwrap()
    );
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
