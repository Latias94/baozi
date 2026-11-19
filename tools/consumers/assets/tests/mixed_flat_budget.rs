use std::sync::Arc;

use baozi::{
    AssetPath, MaterialAssignment, MemoryAssetIo, TopologyKind,
    postprocess::{
        NormalMode, NormalOptions, PostProcessBudgets, PostProcessRunError, TangentPolicy,
    },
};
use baozi_asset_consumer::{NormalIntent, Options, Result, process};
use serde_json::json;

#[test]
fn public_gltf_flat_workflow_keeps_4095_point_draws_within_the_review_storage_budget() -> Result<()>
{
    const POINT_DRAWS: usize = 4_095;
    const STORAGE_BYTES: u64 = 2_883_584;
    const FIXTURE: &str = "gltf-4095-points-one-flat-triangle";

    let positions = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let payload: Vec<u8> = positions.into_iter().flat_map(f32::to_le_bytes).collect();
    let mut primitives = vec![json!({"mode": 0, "attributes": {"POSITION": 0}}); POINT_DRAWS];
    primitives.push(json!({"mode": 4, "attributes": {"POSITION": 0}}));
    // Every primitive references the same three F32 positions in the source accessor.
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": primitives}],
        "buffers": [{"uri": "mixed-flat-budget.bin", "byteLength": 36}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]
        }]
    });
    let io = MemoryAssetIo::new();
    let source = AssetPath::new("mixed-flat-budget.gltf")?;
    io.try_insert(source.clone(), Arc::from(serde_json::to_vec(&document)?))?;
    io.try_insert(AssetPath::new("mixed-flat-budget.bin")?, Arc::from(payload))?;

    // These are the public CLI's --normal-intent flat and --postprocess-bytes settings.
    // Keep its default coordinate conversion, so extraction exercises the complete workflow.
    let output = match process(
        &io,
        source,
        Options {
            normal_intent: NormalIntent::GeometryEdit {
                normals: NormalOptions {
                    mode: NormalMode::Flat,
                    ..NormalOptions::default()
                },
                tangents: TangentPolicy::Preserve,
            },
            postprocess_budgets: PostProcessBudgets {
                storage_bytes: STORAGE_BYTES,
                ..PostProcessBudgets::default()
            },
            ..Options::default()
        },
    ) {
        Ok(output) => output,
        Err(error) => {
            if let Some(PostProcessRunError::Rejected {
                operation,
                resources,
                ..
            }) = error.downcast_ref::<PostProcessRunError>()
            {
                println!(
                    "asset_mixed_flat_budget {}",
                    json!({
                        "fixture": FIXTURE,
                        "outcome": "rejected",
                        "operation": operation.to_string(),
                        "storage_bytes": STORAGE_BYTES,
                        "max_postprocess_peak_live_bytes": resources.peak_live_bytes(),
                        "peak_scope": "failing postprocess invocation",
                        "postprocess_work_actions": resources.consumed_work_actions(),
                        "attempted_postprocess_work_actions": resources.attempted_work_actions(),
                        "error": error.to_string()
                    })
                );
            } else {
                println!(
                    "asset_mixed_flat_budget {}",
                    json!({
                        "fixture": FIXTURE,
                        "outcome": "failed_before_terminal_postprocess_evidence",
                        "storage_bytes": STORAGE_BYTES,
                        "max_postprocess_peak_live_bytes": null,
                        "error": error.to_string()
                    })
                );
            }
            return Err(error);
        }
    };
    drop(io);

    let asset = &output.asset;
    let skipped_points = asset
        .draws()
        .iter()
        .filter(|draw| {
            draw.topology == TopologyKind::Points
                && draw.vertices.iter().all(|vertex| vertex.normal.is_none())
        })
        .count();
    let normal_draws = asset
        .draws()
        .iter()
        .filter(|draw| draw.vertices.iter().any(|vertex| vertex.normal.is_some()))
        .count();
    // Retain actual operation accounting in captured test output on success or later assertion
    // failure. This is neither elapsed-time evidence nor an aggregate process-memory peak.
    println!(
        "asset_mixed_flat_budget {}",
        json!({
            "fixture": FIXTURE,
            "outcome": "success",
            "storage_bytes": STORAGE_BYTES,
            "max_postprocess_peak_live_bytes": output.metrics.max_postprocess_peak_live_bytes,
            "peak_scope": "maximum of completed postprocess invocation peaks",
            "postprocess_work_actions": output.metrics.postprocess_work_actions,
            "selected_geometry_reconstructions": output.metrics.selected_geometry_reconstructions,
            "changed_operations": output.metrics.changed_operations,
            "draws": asset.draws().len(),
            "draw_vertices": asset.vertex_count(),
            "point_draws_without_normals": skipped_points,
            "draws_with_normals": normal_draws,
            "loss_records": output.import_evidence.loss_evidence().len()
        })
    );

    assert_eq!(
        output.import_evidence.format().id().as_str(),
        "org.baozi.gltf"
    );
    assert!(output.import_evidence.loss_evidence().is_empty());
    assert_eq!(output.metrics.selected_geometry_reconstructions, 1);
    assert_eq!(output.metrics.changed_operations, 2);
    assert_eq!(
        output.metrics.postprocess_work_action_contract,
        Some("typed-scene-preparation-actions/v1")
    );
    assert!(output.metrics.max_postprocess_peak_live_bytes > 0);
    assert_eq!(
        (asset.mesh_count(), asset.nodes.len(), asset.instances.len()),
        (1, 1, 1)
    );
    assert_eq!((asset.instances[0].node, asset.instances[0].mesh), (0, 0));
    assert_eq!(asset.draws().len(), POINT_DRAWS + 1);
    assert_eq!(asset.vertex_count(), 3 * (POINT_DRAWS + 1));
    assert_eq!(skipped_points, POINT_DRAWS);
    assert_eq!(normal_draws, 1);
    assert_eq!(asset.bounds(), Some([[0.0; 3], [100.0, 100.0, 0.0]]));
    for (ordinal, draw) in asset.draws().iter().enumerate() {
        let triangle = ordinal == POINT_DRAWS;
        assert_eq!((draw.mesh, draw.primitive), (0, ordinal));
        assert_eq!(draw.material, MaterialAssignment::ImplicitDefault(0));
        assert_eq!(
            draw.topology,
            if triangle {
                TopologyKind::TriangleList
            } else {
                TopologyKind::Points
            }
        );
        assert_eq!(draw.indices, [0, 1, 2]);
        assert_eq!(draw.vertices.len(), 3);
        assert!(draw.influences.is_none());
        assert!(draw.morphs.is_empty());
        assert!(draw.uv_streams.is_empty());
        assert!(draw.tangent_conventions.is_none());
        let expected = if triangle {
            // The CLI's default reflected target reverses triangle winding during conversion.
            [[0.0, 0.0, 0.0], [0.0, 100.0, 0.0], [100.0, 0.0, 0.0]]
        } else {
            [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0]]
        };
        for (vertex, position) in draw.vertices.iter().zip(expected) {
            assert_eq!(vertex.position, position, "primitive {ordinal}");
            assert_eq!(
                vertex.normal,
                triangle.then_some([0.0, 0.0, -1.0]),
                "primitive {ordinal}"
            );
            assert!(vertex.tangent.is_none());
            assert!(vertex.color.is_none());
        }
    }
    Ok(())
}
