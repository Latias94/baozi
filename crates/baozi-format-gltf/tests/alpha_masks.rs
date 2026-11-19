mod common;

use baozi_core::{AlphaMode, ShadingModel};
use baozi_format_gltf::GltfFailureCode;
use common::{
    GltfTestOptions, TestResult, assert_gltf_failure, expected_error, glb_with_json, import_assets,
    import_assets_result,
};
use serde_json::{Value, json};

#[test]
fn authored_mask_threshold_round_trips_and_rejects_opaque_alpha_above_one() -> TestResult<()> {
    for unlit in [false, true] {
        for (cutoff, opaque_alpha_survives) in [
            (1.0_f64, true),
            (1.00000001, false),
            (1.5, false),
            (1e100, false),
        ] {
            let mut document: Value = serde_json::from_slice(&common::data_uri_gltf())?;
            document["materials"][0] = json!({
                "alphaMode": "MASK",
                "alphaCutoff": cutoff,
                "pbrMetallicRoughness": {"baseColorFactor": [1.0, 1.0, 1.0, 1.0]}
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
                let alpha = material
                    .factors()
                    .pbr_metallic_roughness()
                    .unwrap()
                    .base_color()
                    .a;
                assert_eq!(alpha, 1.0);
                // The renderer discards fragments whose alpha is below the retained threshold.
                assert_eq!(f64::from(alpha) >= threshold.get(), opaque_alpha_survives);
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
