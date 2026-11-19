mod common;

use baozi_core::{AlphaMode, ShadingModel};
use baozi_format_gltf::GltfFailureCode;
use common::{
    GltfTestOptions, TestResult, assert_gltf_failure, expected_error, glb_with_json, import_assets,
    import_assets_result,
};
use serde_json::{Value, json};

#[test]
fn authored_mask_base_alpha_and_cutoff_round_trip_without_narrowing() -> TestResult<()> {
    for unlit in [false, true] {
        for (alpha, cutoff, survives) in [
            (0.7_f64, 0.7_f64.next_down(), true),
            (0.7, 0.7, true),
            (0.7, 0.7_f64.next_up(), false),
            (0.75, 0.75, true),
            (1.0, 1.0, true),
            (1.0, 1.00000001, false),
            (1.0, 1.5, false),
            (1.0, 1e100, false),
            (-0.0, 0.0, true),
            (0.0, 1e-50, false),
        ] {
            let mut document: Value = serde_json::from_slice(&common::data_uri_gltf())?;
            document["materials"][0] = json!({
                "alphaMode": "MASK",
                "alphaCutoff": cutoff,
                "pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, alpha]}
            });
            if unlit {
                document["extensionsUsed"] = json!(["KHR_materials_unlit"]);
                document["materials"][0]["extensions"] = json!({"KHR_materials_unlit": {}});
            }
            let json = serde_json::to_vec(&document)?;
            let glb = glb_with_json(&json);
            for (source, bytes) in [("mask.gltf", json), ("mask.glb", glb)] {
                let (report, diagnostics) =
                    import_assets(source, [(source, bytes)], GltfTestOptions::memory())?;
                assert!(diagnostics.is_empty());
                assert!(report.loss_evidence().is_empty());
                let material = report
                    .scene()
                    .meshes()
                    .next()
                    .unwrap()
                    .primitives()
                    .next()
                    .unwrap()
                    .authored_material()
                    .unwrap();
                assert_eq!(
                    material.shading_model(),
                    if unlit {
                        ShadingModel::Unlit
                    } else {
                        ShadingModel::PbrMetallicRoughness
                    }
                );
                let AlphaMode::Mask(threshold) = material.alpha_mode() else {
                    panic!("authored mask must remain a mask");
                };
                assert_eq!(threshold.get().to_bits(), cutoff.to_bits());
                let (rgb, actual_alpha) = material
                    .factors()
                    .pbr_metallic_roughness()
                    .unwrap()
                    .base_color();
                assert_eq!(rgb, [1.0; 3]);
                assert_eq!(actual_alpha.to_bits(), alpha.to_bits());
                assert_eq!(actual_alpha >= threshold.get(), survives);
            }
        }
    }
    Ok(())
}

#[test]
fn negative_mask_cutoff_and_out_of_range_opacity_are_invalid_documents() -> TestResult<()> {
    for material in [
        json!({"alphaMode": "MASK", "alphaCutoff": -0.5}),
        json!({"alphaMode": "MASK", "alphaCutoff": -1e-50}),
        json!({"alphaMode": "MASK", "alphaCutoff": 1.5,
            "pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, 1.5]}}),
        json!({"pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, 1.00000001]}}),
        json!({"pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, -1e-50]}}),
    ] {
        let mut document: Value = serde_json::from_slice(&common::data_uri_gltf())?;
        document["materials"][0] = material;
        let (result, diagnostics) = import_assets_result(
            "mask.gltf",
            [("mask.gltf", serde_json::to_vec(&document)?)],
            GltfTestOptions::memory(),
        )?;
        let error = expected_error(result)?;
        assert!(diagnostics.is_empty());
        assert_gltf_failure(&error, GltfFailureCode::InvalidDocument, None)?;
    }
    Ok(())
}
