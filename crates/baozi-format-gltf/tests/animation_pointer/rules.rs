use baozi_core::{AnimationTarget, AnimationValues, AuthoredTransform, EulerOrder, Mat4, NodeId};
use baozi_import::ImportMode;
use serde_json::json;

use super::{
    LIGHT, channel, core_node_pointer_document, document, output, read, visibility_document,
};

#[test]
fn visibility_accepts_normalized_and_unnormalized_bytes() {
    for normalized in [false, true] {
        let mut doc = visibility_document();
        let output = output(&mut doc, &[0, 7], "SCALAR", 5121, 2);
        doc["accessors"][output]["normalized"] = json!(normalized);
        doc["animations"][0]["samplers"][0]["output"] = json!(output);
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let report = read(&doc, mode).unwrap();
            assert!(report.diagnostics.is_empty());
            assert_eq!(
                report.scene.animations[0].channels[0].values,
                AnimationValues::Bool(vec![false, true])
            );
        }
    }
}

#[test]
fn matrix_translation_pointer_preserves_the_local_transform() {
    let mut doc = core_node_pointer_document();
    doc["animations"][0]["channels"] = json!([channel("/nodes/1/translation", 0)]);
    // Cover rotations with positive and negative traces, a reflection, and each rank below three.
    for (rotation, scale) in [
        ([0.25, -0.5, 0.5], [8.0, 0.25, -2.0]),
        ([2.8, 0.25, 0.5], [8.0, 0.25, 2.0]),
        ([0.25, -0.5, 0.5], [0.0, 0.25, 2.0]),
        ([0.25, -0.5, 0.5], [0.0, 0.0, -2.0]),
        ([0.25, -0.5, 0.5], [0.0; 3]),
    ] {
        let matrix = Mat4::from_trs(
            [7.0, 8.0, 9.0].into(),
            EulerOrder::Xyz.to_quat(rotation),
            scale.into(),
        );
        doc["nodes"][1]["matrix"] = json!(<[f32; 16]>::from(matrix));
        let mode = if scale.contains(&0.0) {
            ImportMode::Lenient
        } else {
            ImportMode::Strict
        };
        let report = read(&doc, mode).unwrap();
        let scene = report.scene;
        let node = NodeId(0);
        let transform = scene[node].transform;
        assert!(matches!(transform, AuthoredTransform::Trs { .. }));
        for (actual, expected) in <[f32; 16]>::from(transform.to_matrix())
            .into_iter()
            .zip(<[f32; 16]>::from(matrix))
        {
            assert!((actual - expected).abs() < 2e-6, "{actual} != {expected}");
        }
        let track = &scene.animations[0].channels[0];
        assert_eq!(track.target, AnimationTarget::NodeTranslation(node));
        assert_eq!(
            track.values,
            AnimationValues::Vec3(vec![[0.0, 1.0, -1.0], [1.0, 0.0, 0.0]])
        );
        scene.validate().unwrap();
    }
}

#[test]
fn matrix_authorship_still_restricts_channels_after_translation() {
    let mut doc = core_node_pointer_document();
    doc["nodes"][1]["matrix"] = json!(<[f32; 16]>::from(Mat4::IDENTITY));
    let mut translation = doc["animations"][0].clone();
    translation["channels"] = json!([channel("/nodes/1/translation", 0)]);
    for target in [
        channel("/nodes/1/rotation", 1),
        channel("/nodes/1/scale", 2),
        json!({"sampler": 0, "target": {"node": 1, "path": "translation"}}),
    ] {
        let mut invalid = translation.clone();
        invalid["channels"] = json!([target]);
        doc["animations"] = json!([translation, invalid]);
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let error = read(&doc, mode).unwrap_err();
            assert!(
                error.to_string().contains("matrix-authored node"),
                "{error}"
            );
        }
    }

    doc["animations"] = json!([translation]);
    let mut shear = Mat4::IDENTITY;
    shear.columns[1][0] = 0.5;
    doc["nodes"][1]["matrix"] = json!(<[f32; 16]>::from(shear));
    let error = read(&doc, ImportMode::Lenient).unwrap_err();
    assert!(error.to_string().contains("decomposed to TRS"), "{error}");

    let oversized_scale = Mat4::from_cols_array_2d([
        [f32::MAX, f32::MAX, 0.0, 0.0],
        [-1.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    doc["nodes"][1]["matrix"] = json!(<[f32; 16]>::from(oversized_scale));
    let error = read(&doc, ImportMode::Strict).unwrap_err();
    assert!(error.to_string().contains("decomposed to TRS"), "{error}");
}

#[test]
fn whole_morph_weights_overlap_element_pointers_before_resolution() {
    let mut doc = core_node_pointer_document();
    doc.as_object_mut().unwrap().remove("extensionsRequired");
    let element = channel("/nodes/1/weights/0", 3);
    for whole in [
        channel("/nodes/1/weights", 3),
        json!({"sampler": 3, "target": {"node": 1, "path": "weights"}}),
    ] {
        for channels in [json!([whole, element]), json!([element, whole])] {
            doc["animations"][0]["channels"] = channels;
            for mode in [ImportMode::Strict, ImportMode::Lenient] {
                let error = read(&doc, mode).unwrap_err();
                assert!(error.to_string().contains("overlapping weights"), "{error}");
            }
        }
    }
    doc["animations"][0]["channels"] = json!([element, channel("/nodes/1/weights/1", 3)]);
    let report = read(&doc, ImportMode::Lenient).unwrap();
    assert_eq!(report.diagnostics.len(), 2);
    assert!(report.scene.animations.is_empty());
}

const IOR_EXTENSION: &str = "KHR_materials_ior";
const IOR: &str = "/materials/1/extensions/KHR_materials_ior/ior";

#[test]
fn ior_pointer_keys_require_at_least_one_and_ignore_cubic_derivative_ranges() {
    let mut doc = document();
    doc["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(IOR_EXTENSION));
    doc["materials"][1]["extensions"][IOR_EXTENSION] = json!({});
    doc["animations"][0]["channels"] = json!([channel(IOR, 0)]);
    doc["animations"][0]["samplers"][0]["interpolation"] = json!("CUBICSPLINE");
    for key in [1.0f32, 0.0, 0.75] {
        let values = [-3.0, key, 0.0, 0.0, 1.6, -2.0];
        let bytes: Vec<_> = values.into_iter().flat_map(f32::to_le_bytes).collect();
        let accessor = output(&mut doc, &bytes, "SCALAR", 5126, values.len());
        doc["animations"][0]["samplers"][0]["output"] = json!(accessor);
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let result = read(&doc, mode);
            if key == 1.0 {
                assert_eq!(
                    result.unwrap().scene.animations[0].channels[0].values,
                    AnimationValues::Scalar(values.into())
                );
            } else {
                let error = result.unwrap_err();
                assert!(
                    error.to_string().contains("outside the valid range"),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn ior_pointer_to_static_zero_reports_loss_and_keeps_the_material() {
    let mut doc = document();
    doc["extensionsUsed"]
        .as_array_mut()
        .unwrap()
        .push(json!(IOR_EXTENSION));
    doc["materials"][1]["extensions"][IOR_EXTENSION] = json!({"ior": 0});
    doc["animations"][0]["channels"] = json!([channel(LIGHT, 0)]);
    let report = read(&doc, ImportMode::Strict).unwrap();
    assert_eq!(report.scene.materials[0].ior, Some(0.0));

    let bytes: Vec<_> = [1.25f32, 1.6]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let accessor = output(&mut doc, &bytes, "SCALAR", 5126, 2);
    doc["animations"][0]["samplers"][1]["output"] = json!(accessor);
    doc["animations"][0]["channels"] = json!([channel(IOR, 1), channel(LIGHT, 0)]);
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = read(&doc, mode).unwrap_err();
        assert!(
            error.to_string().contains("has a static IOR of zero"),
            "{error}"
        );
    }
    doc.as_object_mut().unwrap().remove("extensionsRequired");
    assert!(read(&doc, ImportMode::Strict).is_err());
    let report = read(&doc, ImportMode::Lenient).unwrap();
    assert_eq!(report.scene.materials[0].ior, Some(0.0));
    assert_eq!(report.scene.animations[0].channels.len(), 1);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "gltf-animation-pointer");
}
