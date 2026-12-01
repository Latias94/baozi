use baozi_core::{
    AnimationChannel, AnimationInterpolation, AnimationTarget, AnimationValues, Scene, Vec3,
};
use baozi_format_fbx::FbxImporter;
use baozi_import::{ImportMode, Importer};

const UNIFORM: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension: { FBXHeaderVersion: 1003
    FBXVersion: 7400
}
Objects: {
    Model: 10, "Model::Parent", "Null" {
        Properties70: { P: "Lcl Scaling", "Lcl Scaling", "", "A", 2,2,2 }
    }
    Model: 11, "Model::Child", "Null" {
        Properties70: {
            P: "InheritType", "enum", "", "", 2
            P: "Lcl Translation", "Lcl Translation", "", "A", 1,2,3
            P: "Lcl Scaling", "Lcl Scaling", "", "A", 1,2,3
        }
    }
    AnimationStack: 20, "AnimStack::UniformScale", "" {
        Properties70: {
            P: "LocalStart", "KTime", "Time", "", 0
            P: "LocalStop", "KTime", "Time", "", 46186158000
        }
    }
    AnimationLayer: 21, "AnimLayer::Base", "" {}
    AnimationCurveNode: 22, "AnimCurveNode::S", "" {}
    AnimationCurve: 23, "AnimCurve::Uniform", "" {
        KeyTime: *2 { a: 0,46186158000 }
        KeyValueFloat: *2 { a: 2,4 }
        KeyAttrFlags: *1 { a: 4 }
        KeyAttrDataFloat: *4 { a: 0,0,0,0 }
        KeyAttrRefCount: *1 { a: 2 }
    }
}
Connections: {
    C: "OO", 10,0
    C: "OO", 11,10
    C: "OO", 21,20
    C: "OO", 22,21
    C: "OP", 23,22,"d|X"
    C: "OP", 23,22,"d|Y"
    C: "OP", 23,22,"d|Z"
    C: "OP", 22,10,"Lcl Scaling"
}
"#;

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(FbxImporter).with_mode(mode)
}

fn at(channel: &AnimationChannel, time: f64) -> f64 {
    let times = &channel.timestamps;
    let AnimationValues::Vec3(values) = &channel.values else {
        panic!("scale values");
    };
    assert_eq!(channel.interpolation, AnimationInterpolation::Linear);
    let i = times.partition_point(|&key| key <= time).saturating_sub(1);
    let a = f64::from(values[i][0]);
    if i + 1 == times.len() {
        return a;
    }
    let fraction = (time - times[i]) / (times[i + 1] - times[i]);
    a + fraction * (f64::from(values[i + 1][0]) - a)
}

fn named(scene: &Scene, name: &str) -> baozi_core::NodeId {
    scene
        .nodes_iter()
        .find(|(_, node)| node.name.as_deref() == Some(name))
        .unwrap()
        .0
}

#[test]
fn rrs_with_uniform_parent_animation_keeps_child_translation_and_cancels_scale() {
    for source in [
        UNIFORM.to_owned(),
        UNIFORM.replace(
            r#"P: "InheritType", "enum", "", "", 2"#,
            r#"P: "segmentScaleCompensate", "bool", "", "", 1"#,
        ),
    ] {
        let report = importer(ImportMode::Strict)
            .read_bytes("scale.fbx", source.as_bytes())
            .unwrap();
        assert!(report.diagnostics.is_empty());
        let scene = report.scene;
        scene.validate().unwrap();
        let parent = named(&scene, "Parent");
        let child = named(&scene, "Child");
        let world = scene.compute_world_transforms()[child];
        assert_eq!(
            world.transform_point3(Vec3::ZERO).to_array(),
            [2.0, 4.0, 6.0]
        );
        assert_eq!(
            world.transform_vector3(Vec3::ONE).to_array(),
            [1.0, 2.0, 3.0]
        );
        let channels = &scene.animations[0].channels;
        assert_eq!(channels.len(), 2);
        let channel = |id| {
            channels
                .iter()
                .find(|channel| channel.target == AnimationTarget::NodeScale(id))
                .unwrap()
        };
        for time in [0.0, 0.173, 0.5, 0.843, 1.0] {
            let parent_scale = at(channel(parent), time);
            assert!((parent_scale - (2.0 + 2.0 * time)).abs() < 1e-7);
            assert!((parent_scale * at(channel(child), time) - 1.0).abs() < 2e-5);
        }
    }
}

#[test]
fn rrs_reports_animated_anisotropy_or_zero_crossings() {
    for source in [
        UNIFORM.replace(r#"    C: "OP", 23,22,"d|Y""#, ""),
        UNIFORM.replace("a: 2,4", "a: 2,-4"),
    ] {
        let error = importer(ImportMode::Strict)
            .read_bytes("scale.fbx", source.as_bytes())
            .unwrap_err();
        assert!(
            error.to_string().contains("dynamic scale inheritance"),
            "{error}"
        );
        let report = importer(ImportMode::Lenient)
            .read_bytes("scale.fbx", source.as_bytes())
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "fbx.animated_inheritance")
        );
        assert_eq!(report.scene.animations[0].channels.len(), 1);
    }
}
