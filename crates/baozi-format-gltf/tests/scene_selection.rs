mod common;

use baozi_core::SourceObjectKind;
use baozi_format_gltf::{
    FORMAT_ID, GltfFailureCode, GltfImportOptions, GltfImporter, GltfSceneSelection,
};
use baozi_import::authoring::FormatId;
use baozi_import::{
    AnimationTarget, FormatFailureDetailValue, FormatSelection, ImportCause, ImportConfigOverlay,
    ImportFailure, ImportLossDisposition, ImportLossKind, ImportLossSubject,
    ImportOperationControl, ImportReport, ImportRequest, ImportRequestLayer, ImportResult,
    LossPolicy, OptionCompileLimits, RegistryBuildLimits, RegistryBuilder, ResourceLimitsOverlay,
    ScopeAbortCause, SourceScopeEntityKind, SourceScopeSelectionOutcome,
    SourceScopeSelectionRequest,
};
use baozi_io::{AssetPath, MemoryAssetIo};
use common::{
    TestResult, assert_gltf_failure, expected_error, glb_with_json, gltf_failure,
    skinned_triangle_bin, skinned_triangle_gltf, source_coordinates, structural_locator,
    triangle_png,
};
use serde_json::{Value, json};
use std::sync::Arc;

const SOURCE: &str = "models/scene-selection.gltf";
const CHANNEL_OMITTED: &str = "gltf.animation_channel_outside_scene_omitted";

fn import_scene(
    document: &Value,
    selection: GltfSceneSelection,
    dependencies: impl IntoIterator<Item = (&'static str, Vec<u8>)>,
) -> TestResult<ImportResult<ImportReport>> {
    import_with_config(
        document,
        selection,
        dependencies,
        ImportConfigOverlay::default().with_loss_policy(LossPolicy::preserve_or_fail()),
    )
}

fn import_with_config(
    document: &Value,
    selection: GltfSceneSelection,
    dependencies: impl IntoIterator<Item = (&'static str, Vec<u8>)>,
    config: ImportConfigOverlay,
) -> TestResult<ImportResult<ImportReport>> {
    let io = MemoryAssetIo::new();
    let source = AssetPath::new(SOURCE)?;
    let _replaced = io.try_insert(
        source.clone(),
        Arc::<[u8]>::from(serde_json::to_vec(document)?),
    )?;
    for (path, bytes) in dependencies {
        let _replaced = io.try_insert(AssetPath::new(path)?, Arc::<[u8]>::from(bytes))?;
    }
    let mut registry = RegistryBuilder::new();
    registry.register(GltfImporter)?;
    let snapshot = registry.freeze(RegistryBuildLimits::default())?;
    let envelope = GltfImportOptions::default()
        .with_scene_selection(selection)
        .to_envelope()?;
    let caller = ImportRequestLayer::new(
        config.with_format_selection(FormatSelection::Forced(FormatId::new(FORMAT_ID)?)),
    )
    .try_with_format_option(envelope)?;
    let request = snapshot.plan(
        &ImportRequest::from_layers(ImportRequestLayer::default(), caller),
        OptionCompileLimits::default(),
    )?;
    Ok(request.read_asset(&io, source, ImportOperationControl::default()))
}

#[test]
fn position_source_is_required_only_for_selected_primitives() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(&common::data_uri_gltf())?;
    document["scenes"] = json!([{"nodes": [0]}, {"nodes": [2]}]);
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"mesh": 1}));
    document["meshes"].as_array_mut().unwrap().push(json!({
        "primitives": [{"attributes": {"COLOR_0": 0}}]
    }));
    let report = import_scene(&document, GltfSceneSelection::DocumentDefault, [])??;
    assert_eq!(report.scene().meshes().count(), 1);
    assert_scope_counts(&report, &[(SourceScopeEntityKind::Mesh, 1, 1)]);
    assert_selection(&report, GltfSceneSelection::DocumentDefault, 0);
    assert!(report.loss_evidence().is_empty());

    let failure = expected_error(import_scene(
        &document,
        GltfSceneSelection::SceneIndex(1),
        [],
    )?)?;
    assert_gltf_failure(
        &failure,
        GltfFailureCode::UnsupportedFeature,
        Some("POSITION source"),
    )?;

    document["meshes"][1]["primitives"][0]["attributes"]["COLOR_0"] = json!(999);
    let failure = reject_before_dependency_io(&document, GltfSceneSelection::DocumentDefault)?;
    assert_gltf_failure(
        &failure,
        GltfFailureCode::InvalidDocument,
        Some("reference is out of range"),
    )
}

fn assert_selection(report: &ImportReport, selection: GltfSceneSelection, scene_index: u64) {
    let scope = report.source_scope_record().expect("selection evidence");
    let expected = match selection {
        GltfSceneSelection::DocumentDefault => SourceScopeSelectionRequest::DocumentDefault,
        GltfSceneSelection::SceneIndex(index) => SourceScopeSelectionRequest::ExplicitScene {
            scene_index: u64::from(index),
        },
    };
    assert_eq!(scope.selection_request(), &expected);
    assert_eq!(
        scope.selection_outcome(),
        &SourceScopeSelectionOutcome::declared_scene(AssetPath::new(SOURCE).unwrap(), scene_index),
    );
}

fn assert_scope_counts(report: &ImportReport, expected: &[(SourceScopeEntityKind, u64, u64)]) {
    let scope = report.source_scope_record().expect("selection evidence");
    for &(kind, selected, omitted) in expected {
        assert_eq!(scope.counts(kind).selected(), selected, "{kind:?}");
        assert_eq!(scope.counts(kind).omitted(), omitted, "{kind:?}");
    }
}

fn reject_before_dependency_io(
    document: &Value,
    selection: GltfSceneSelection,
) -> TestResult<ImportFailure> {
    let mut limits = ResourceLimitsOverlay::default();
    limits.max_dependency_references = Some(0);
    let failure = expected_error(import_with_config(
        document,
        selection,
        [],
        ImportConfigOverlay::default()
            .with_loss_policy(LossPolicy::preserve_or_fail())
            .with_resource_limits(limits),
    )?)?;
    // A request would produce a ledger error instead of the caller's specific semantic cause.
    assert!(failure.source_scope_record().is_none());
    Ok(failure)
}

fn assert_invalid_scene(failure: &ImportFailure, index: u32) -> TestResult<()> {
    assert_gltf_failure(
        failure,
        GltfFailureCode::InvalidReference,
        Some("out of range"),
    )?;
    let envelope = gltf_failure(failure)?;
    assert!(envelope.details().iter().any(|detail| {
        detail.key() == "subject"
            && matches!(detail.value(), FormatFailureDetailValue::String(value)
                if value.as_str() == "scene-selection")
    }));
    assert!(envelope.details().iter().any(|detail| {
        detail.key() == "index"
            && matches!(detail.value(), FormatFailureDetailValue::Unsigned(value)
                if value == u64::from(index))
    }));
    assert!(failure.diagnostics().is_empty());
    assert!(failure.source_scope_record().is_none());
    Ok(())
}

#[test]
fn explicit_nonzero_scene_overrides_the_declared_default() -> TestResult<()> {
    let document = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [2]}],
        "nodes": [
            {"name": "Default"}, {"name": "Detached"},
            {"name": "Chosen", "children": [3]}, {"name": "ChosenChild"}
        ]
    });
    let report = import_scene(&document, GltfSceneSelection::SceneIndex(1), [])??;
    assert!(report.diagnostics().is_empty());
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::Scene, 1, 1),
            (SourceScopeEntityKind::Node, 2, 2),
        ],
    );
    let scene = report.scene();
    assert_eq!(scene.node_count(), 2);
    assert_eq!(scene.root_count(), 1);
    let root = scene.roots().next().unwrap();
    assert_eq!(root.name(), Some("Chosen"));
    assert_eq!(
        root.children().map(|node| node.name()).collect::<Vec<_>>(),
        [Some("ChosenChild")],
    );
    Ok(())
}

#[test]
fn glb_uses_the_same_frozen_selector_and_records_its_container_identity() -> TestResult<()> {
    let document = br#"{
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "nodes": [{"name": "Default"}, {"name": "ExplicitGlb"}]
    }"#;
    let mut registry = RegistryBuilder::new();
    registry.register(GltfImporter)?;
    let snapshot = registry.freeze(RegistryBuildLimits::default())?;
    let caller = ImportRequestLayer::default().try_with_format_option(
        GltfImportOptions::default()
            .with_scene_selection(GltfSceneSelection::SceneIndex(1))
            .to_envelope()?,
    )?;
    let request = snapshot.plan(
        &ImportRequest::new().with_caller_layer(caller),
        OptionCompileLimits::default(),
    )?;
    let source = AssetPath::new("models/explicit.glb")?;
    let report = request.read_bytes(
        source.clone(),
        &glb_with_json(document),
        ImportOperationControl::default(),
    )?;
    let record = report.source_scope_record().unwrap();
    assert_eq!(
        record.selection_request(),
        &SourceScopeSelectionRequest::ExplicitScene { scene_index: 1 },
    );
    assert_eq!(
        record.selection_outcome(),
        &SourceScopeSelectionOutcome::declared_scene(source, 1),
    );
    assert_eq!(
        report
            .scene()
            .roots()
            .map(|node| node.name())
            .collect::<Vec<_>>(),
        [Some("ExplicitGlb")],
    );
    assert!(report.diagnostics().is_empty());
    Ok(())
}

#[test]
fn explicit_indices_resolve_both_scenes_without_a_declared_default() -> TestResult<()> {
    let document = json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [1]}, {"nodes": [0]}],
        "nodes": [{"name": "Second"}, {"name": "First"}]
    });
    let failure = reject_before_dependency_io(&document, GltfSceneSelection::DocumentDefault)?;
    assert_gltf_failure(
        &failure,
        GltfFailureCode::SceneSelectionRequired,
        Some("multiple scenes"),
    )?;
    assert!(gltf_failure(&failure)?.details().iter().any(|detail| {
        detail.key() == "subject"
            && matches!(detail.value(), FormatFailureDetailValue::String(value)
                if value.as_str() == "scene-selection")
    }));
    assert!(failure.diagnostics().is_empty());
    for (index, name) in [(0, "First"), (1, "Second")] {
        let report = import_scene(&document, GltfSceneSelection::SceneIndex(index), [])??;
        assert!(report.diagnostics().is_empty());
        assert_selection(
            &report,
            GltfSceneSelection::SceneIndex(index),
            u64::from(index),
        );
        assert_scope_counts(
            &report,
            &[
                (SourceScopeEntityKind::Scene, 1, 1),
                (SourceScopeEntityKind::Node, 1, 1),
            ],
        );
        assert_eq!(
            report
                .scene()
                .roots()
                .map(|node| node.name())
                .collect::<Vec<_>>(),
            [Some(name)],
        );
    }
    Ok(())
}

#[test]
fn explicit_zero_never_falls_back_to_parentless_nodes_without_scenes() -> TestResult<()> {
    for empty_array in [false, true] {
        let mut document = json!({
            "asset": {"version": "2.0"}, "nodes": [{"name": "Parentless"}],
            "buffers": [{"uri": "must-not-open.bin", "byteLength": 4}]
        });
        if empty_array {
            document["scenes"] = json!([]);
        }
        let failure = reject_before_dependency_io(&document, GltfSceneSelection::SceneIndex(0))?;
        assert_invalid_scene(&failure, 0)?;
    }
    Ok(())
}

#[test]
fn explicit_scene_at_length_or_u32_max_is_rejected_before_dependencies() -> TestResult<()> {
    let document = resource_document();
    for index in [2, u32::MAX] {
        let failure =
            reject_before_dependency_io(&document, GltfSceneSelection::SceneIndex(index))?;
        assert_invalid_scene(&failure, index)?;
    }
    Ok(())
}

#[test]
fn explicit_empty_scene_keeps_a_synthetic_root_without_importing_other_nodes() -> TestResult<()> {
    let document = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}, {"name": "Empty"}],
        "nodes": [{"name": "Omitted"}]
    });
    let report = import_scene(&document, GltfSceneSelection::SceneIndex(1), [])??;
    assert!(report.diagnostics().is_empty());
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::Scene, 1, 1),
            (SourceScopeEntityKind::Node, 0, 1),
        ],
    );
    assert_eq!(report.scene().node_count(), 0);
    assert_eq!(report.scene().root_count(), 0);
    let source = report
        .scene()
        .source_origin(report.scene().metadata_owner())?
        .unwrap();
    assert_eq!(
        structural_locator(source.locator()).map(source_coordinates),
        Some((SourceObjectKind::Scene, None, 1))
    );
    Ok(())
}

#[test]
fn shared_roots_are_imported_once_in_the_explicit_scenes_authored_order() -> TestResult<()> {
    let document = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0, 2, 5]}, {"nodes": [2, 0]}],
        "nodes": [
            {"name": "RootA", "children": [4, 1]}, {"name": "SecondChild"},
            {"name": "RootB", "children": [3]}, {"name": "BChild"},
            {"name": "FirstChild"}, {"name": "Omitted"}
        ]
    });
    let report = import_scene(&document, GltfSceneSelection::SceneIndex(1), [])??;
    assert!(report.diagnostics().is_empty());
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::Scene, 1, 1),
            (SourceScopeEntityKind::Node, 5, 1),
        ],
    );
    let scene = report.scene();
    assert_eq!(scene.node_count(), 5);
    let roots = scene.roots().collect::<Vec<_>>();
    assert_eq!(
        roots.iter().map(|node| node.name()).collect::<Vec<_>>(),
        [Some("RootB"), Some("RootA")],
    );
    assert_eq!(
        roots[0]
            .children()
            .map(|node| node.name())
            .collect::<Vec<_>>(),
        [Some("BChild")],
    );
    assert_eq!(
        roots[1]
            .children()
            .map(|node| node.name())
            .collect::<Vec<_>>(),
        [Some("FirstChild"), Some("SecondChild")],
    );
    for name in ["RootA", "RootB", "FirstChild", "SecondChild", "BChild"] {
        assert_eq!(
            scene
                .nodes()
                .filter(|node| node.name() == Some(name))
                .count(),
            1,
        );
    }
    Ok(())
}

#[test]
fn structural_errors_in_an_omitted_scene_still_reject_the_document() -> TestResult<()> {
    for duplicate_root in [false, true] {
        let mut document = resource_document();
        let reason = if duplicate_root {
            document["scenes"][0]["nodes"] = json!([0, 0]);
            "duplicate root"
        } else {
            document["nodes"][0]["children"] = json!([0]);
            "cycle"
        };
        let failure = reject_before_dependency_io(&document, GltfSceneSelection::SceneIndex(1))?;
        assert_gltf_failure(&failure, GltfFailureCode::InvalidDocument, Some(reason))?;
        assert!(failure.diagnostics().is_empty());
    }
    Ok(())
}

fn resource_document() -> Value {
    json!({
        "asset": {"version": "2.0", "generator": "baozi-scene-selection-test"}, "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "nodes": [{"name": "Omitted", "mesh": 0}, {"name": "Chosen", "mesh": 1}],
        "buffers": [
            {"uri": "omitted.bin", "byteLength": 60},
            {"uri": "chosen.bin", "byteLength": 60}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24},
            {"buffer": 1, "byteLength": 36}, {"buffer": 1, "byteOffset": 36, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]},
            {"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC2"}
        ],
        "images": [{"uri": "omitted.png"}, {"uri": "chosen.png"}],
        "samplers": [{"wrapS": 33071}, {"wrapS": 10497}],
        "textures": [{"source": 0, "sampler": 0}, {"source": 1, "sampler": 1}],
        "materials": [
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}
        ],
        "meshes": [
            {"name": "OmittedMesh", "primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}]},
            {"name": "ChosenMesh", "primitives": [{"attributes": {"POSITION": 2, "TEXCOORD_0": 3}, "material": 1}]}
        ]
    })
}

fn chosen_triangle() -> Vec<u8> {
    [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect()
}

#[test]
fn explicit_scene_acquires_only_its_mesh_material_texture_and_buffer_closure() -> TestResult<()> {
    let report = import_scene(
        &resource_document(),
        GltfSceneSelection::SceneIndex(1),
        [
            ("models/chosen.bin", chosen_triangle()),
            ("models/chosen.png", triangle_png()),
        ],
    )??;
    assert!(report.diagnostics().is_empty());
    assert!(report.loss_evidence().is_empty());
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    for kind in [
        SourceScopeEntityKind::Scene,
        SourceScopeEntityKind::Node,
        SourceScopeEntityKind::Mesh,
        SourceScopeEntityKind::Primitive,
        SourceScopeEntityKind::Material,
        SourceScopeEntityKind::Texture,
        SourceScopeEntityKind::Image,
        SourceScopeEntityKind::Sampler,
        SourceScopeEntityKind::Buffer,
    ] {
        assert_scope_counts(&report, &[(kind, 1, 1)]);
    }
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::BufferView, 2, 2),
            (SourceScopeEntityKind::Accessor, 2, 2),
        ],
    );
    let scene = report.scene();
    assert_eq!(scene.node_count(), 1);
    assert_eq!(scene.mesh_count(), 1);
    assert_eq!(scene.mesh_instance_count(), 1);
    assert_eq!(scene.material_count(), 1);
    assert_eq!(scene.image_count(), 1);
    assert_eq!(scene.sampler_count(), 1);
    assert_eq!(scene.texture_count(), 1);
    let mesh = scene.meshes().next().unwrap();
    assert_eq!(mesh.name(), Some("ChosenMesh"));
    assert_eq!(mesh.primitives().next().unwrap().vertex_count(), 3);
    let observations = report.resources();
    let mut resources = observations
        .acquired()
        .iter()
        .map(|class| class.identity().value().as_str())
        .collect::<Vec<_>>();
    resources.sort_unstable();
    assert_eq!(
        resources,
        ["models/chosen.bin", "models/chosen.png", SOURCE]
    );
    assert_eq!(observations.requests().len(), 2);
    Ok(())
}

#[test]
fn selection_request_and_counts_survive_dependency_failure() -> TestResult<()> {
    let failure = expected_error(import_with_config(
        &resource_document(),
        GltfSceneSelection::SceneIndex(1),
        [],
        ImportConfigOverlay::default(),
    )?)?;
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::AssetOpen(_))));
    let scope = failure
        .source_scope_record()
        .expect("validated selection precedes dependency IO");
    assert_eq!(
        scope.selection_request(),
        &SourceScopeSelectionRequest::ExplicitScene { scene_index: 1 }
    );
    assert_eq!(
        scope.selection_outcome(),
        &SourceScopeSelectionOutcome::declared_scene(AssetPath::new(SOURCE)?, 1)
    );
    for kind in [SourceScopeEntityKind::Scene, SourceScopeEntityKind::Buffer] {
        assert_eq!(
            (scope.counts(kind).selected(), scope.counts(kind).omitted()),
            (1, 1)
        );
    }
    assert!(failure.diagnostics().is_empty());
    assert!(failure.loss_evidence().is_empty());
    Ok(())
}

#[test]
fn explicit_skin_rejects_joints_and_skeletons_outside_the_selected_closure() -> TestResult<()> {
    for skeleton_outside in [false, true] {
        let mut document: Value = serde_json::from_slice(&skinned_triangle_gltf())?;
        document["nodes"][0]
            .as_object_mut()
            .unwrap()
            .remove("children");
        document["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("children");
        document["scenes"] = json!([{"nodes": [0,1,2,3]}, {"nodes": [1,2]}]);
        let reason = if skeleton_outside {
            document["scenes"][1]["nodes"] = json!([1, 2, 3]);
            document["skins"][0]["skeleton"] = json!(0);
            "skeleton root node 0 outside the imported scene"
        } else {
            "joint node 3 outside the imported scene"
        };
        let failure = reject_before_dependency_io(&document, GltfSceneSelection::SceneIndex(1))?;
        assert_gltf_failure(&failure, GltfFailureCode::InvalidDocument, Some(reason))?;
        assert!(failure.diagnostics().is_empty());
    }
    Ok(())
}

#[test]
fn explicit_skin_closure_keeps_original_skin_and_node_ordinals() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(&skinned_triangle_gltf())?;
    document["scenes"] = json!([{"nodes": [4]}, {"nodes": [0]}]);
    document["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "OmittedJoint"}));
    document["skins"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"joints": [4], "skeleton": 4}));
    document["nodes"][2]["skin"] = json!(1);
    let report = import_scene(
        &document,
        GltfSceneSelection::SceneIndex(1),
        [("models/skin.bin", skinned_triangle_bin())],
    )??;
    assert!(report.diagnostics().is_empty());
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::Scene, 1, 1),
            (SourceScopeEntityKind::Node, 4, 1),
            (SourceScopeEntityKind::Skin, 1, 1),
            (SourceScopeEntityKind::Mesh, 1, 0),
            (SourceScopeEntityKind::Buffer, 1, 0),
            (SourceScopeEntityKind::BufferView, 5, 0),
            (SourceScopeEntityKind::Accessor, 5, 0),
        ],
    );
    assert_eq!(report.scene().mesh_instance_count(), 1);
    Ok(())
}

fn animation_document() -> Value {
    json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "nodes": [{"name": "Omitted"}, {"name": "Chosen"}],
        "buffers": [
            {"uri": "omitted-clip.bin", "byteLength": 32},
            {"uri": "chosen-animation.bin", "byteLength": 32},
            {"uri": "duration.bin", "byteLength": 8},
            {"uri": "omitted-output.bin", "byteLength": 24}
        ],
        "bufferViews": [
            {"buffer": 0, "byteLength": 8}, {"buffer": 0, "byteOffset": 8, "byteLength": 24},
            {"buffer": 1, "byteLength": 8}, {"buffer": 1, "byteOffset": 8, "byteLength": 24},
            {"buffer": 2, "byteLength": 8}, {"buffer": 3, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"},
            {"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [4]},
            {"bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "animations": [
            {"name": "OmittedClip", "samplers": [{"input": 0, "output": 1}],
             "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]},
            {"name": "Mixed", "samplers": [
                {"input": 4, "output": 5}, {"input": 2, "output": 3}, {"input": 2, "output": 3}
             ], "channels": [
                {"sampler": 0, "target": {"node": 0, "path": "translation"}},
                {"sampler": 1, "target": {"node": 1, "path": "translation"}},
                {"sampler": 2, "target": {"node": 1, "path": "scale"}}
             ]}
        ]
    })
}

#[test]
fn explicit_mixed_animation_requires_source_semantic_loss_permission() -> TestResult<()> {
    let failure =
        reject_before_dependency_io(&animation_document(), GltfSceneSelection::SceneIndex(1))?;
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::SourceSemanticLossRejectedByLossPolicy { code }
            if code.as_str() == CHANNEL_OMITTED)));
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(
        failure.diagnostics()[0].object_path(),
        Some("/animations/1/channels/0")
    );
    assert_eq!(failure.loss_evidence().len(), 1);
    let loss = &failure.loss_evidence()[0];
    assert_eq!(loss.kind(), ImportLossKind::SourceSemanticLoss);
    assert_eq!(
        loss.subject(),
        ImportLossSubject::SourceEntity(SourceScopeEntityKind::AnimationChannel),
    );
    assert_eq!(loss.code().as_str(), CHANNEL_OMITTED);
    assert_eq!(
        loss.disposition(),
        ImportLossDisposition::RejectedByLossPolicy
    );
    Ok(())
}

#[test]
fn allowed_mixed_animation_preserves_duration_order_and_source_identities() -> TestResult<()> {
    let chosen = [0.0_f32, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let duration = [0.0_f32, 4.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let report = import_with_config(
        &animation_document(),
        GltfSceneSelection::SceneIndex(1),
        [
            ("models/chosen-animation.bin", chosen),
            ("models/duration.bin", duration),
        ],
        ImportConfigOverlay::default().with_loss_policy(
            LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
        ),
    )??;
    assert_selection(&report, GltfSceneSelection::SceneIndex(1), 1);
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(report.diagnostics()[0].code().as_str(), CHANNEL_OMITTED);
    assert_eq!(
        report.diagnostics()[0].object_path(),
        Some("/animations/1/channels/0")
    );
    assert_eq!(report.loss_evidence().len(), 1);
    assert_eq!(
        report.loss_evidence()[0].kind(),
        ImportLossKind::SourceSemanticLoss
    );
    assert_eq!(
        report.loss_evidence()[0].subject(),
        ImportLossSubject::SourceEntity(SourceScopeEntityKind::AnimationChannel),
    );
    assert_eq!(
        report.loss_evidence()[0].disposition(),
        ImportLossDisposition::Applied
    );
    assert_scope_counts(
        &report,
        &[
            (SourceScopeEntityKind::Scene, 1, 1),
            (SourceScopeEntityKind::Node, 1, 1),
            (SourceScopeEntityKind::Animation, 1, 1),
            (SourceScopeEntityKind::AnimationChannel, 2, 2),
            (SourceScopeEntityKind::AnimationSampler, 3, 1),
            (SourceScopeEntityKind::Buffer, 2, 2),
            (SourceScopeEntityKind::BufferView, 3, 3),
            (SourceScopeEntityKind::Accessor, 3, 3),
        ],
    );
    let scene = report.scene();
    assert_eq!(scene.animation_clip_count(), 1);
    let clip = scene.animation_clips().next().unwrap();
    let source = scene.source_origin(clip.metadata_owner())?.unwrap();
    assert_eq!(
        structural_locator(source.locator()).map(source_coordinates),
        Some((SourceObjectKind::Animation, None, 1))
    );
    assert_eq!(clip.name(), Some("Mixed"));
    assert_eq!(clip.duration(), 4.0);
    assert_eq!(clip.channel_count(), 2);
    let target = scene.nodes().next().unwrap().id();
    for (index, expected_target) in [
        AnimationTarget::NodeTranslation(target),
        AnimationTarget::NodeScale(target),
    ]
    .into_iter()
    .enumerate()
    {
        let channel = clip.channel(index).unwrap();
        assert_eq!(channel.target(), expected_target);
        assert_eq!(channel.key_times(), &[0.0, 1.0]);
        assert_eq!(channel.values(), &[0.0, 0.0, 0.0, 1.0, 2.0, 3.0]);
        let source = scene.source_origin(channel.metadata_owner())?.unwrap();
        assert_eq!(
            structural_locator(source.locator()).map(source_coordinates),
            Some((
                SourceObjectKind::AnimationChannel,
                Some(1),
                index as u64 + 1
            ))
        );
    }
    let mut resources = report
        .resources()
        .acquired()
        .iter()
        .map(|class| class.identity().value().as_str())
        .collect::<Vec<_>>();
    resources.sort_unstable();
    assert_eq!(
        resources,
        ["models/chosen-animation.bin", "models/duration.bin", SOURCE]
    );
    Ok(())
}

#[test]
fn channel_owners_use_global_rows_when_source_ordinals_repeat_across_clips() -> TestResult<()> {
    let mut document = animation_document();
    document["animations"] = json!([
        {"name": "FirstRetained", "samplers": [{"input": 2, "output": 3}],
         "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}]},
        {"name": "SecondRetained", "samplers": [{"input": 2, "output": 3}],
         "channels": [{"sampler": 0, "target": {"node": 1, "path": "scale"}}]}
    ]);
    let chosen = [0.0_f32, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let report = import_scene(
        &document,
        GltfSceneSelection::SceneIndex(1),
        [("models/chosen-animation.bin", chosen)],
    )??;
    let scene = report.scene();
    assert_eq!(scene.animation_clip_count(), 2);
    for (index, clip) in scene.animation_clips().enumerate() {
        for channel in [clip.channel(0).unwrap(), clip.channels().next().unwrap()] {
            let source = scene.source_origin(channel.metadata_owner())?.unwrap();
            let locator = structural_locator(source.locator()).unwrap();
            assert_eq!(locator.kind(), SourceObjectKind::AnimationChannel);
            assert_eq!(locator.parent_index(), Some(index as u64));
            assert_eq!(locator.index(), 0);
        }
    }
    assert!(report.diagnostics().is_empty());
    Ok(())
}

#[test]
fn requested_modes_keep_selection_requests_and_the_same_direct_scene_origin() -> TestResult<()> {
    let document = json!({
        "asset": {"version": "2.0"}, "scene": 1,
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "nodes": [{"name": "Omitted"}, {"name": "Chosen"}]
    });
    let default = import_scene(&document, GltfSceneSelection::DocumentDefault, [])??;
    let explicit = import_scene(&document, GltfSceneSelection::SceneIndex(1), [])??;
    assert_selection(&default, GltfSceneSelection::DocumentDefault, 1);
    assert_selection(&explicit, GltfSceneSelection::SceneIndex(1), 1);
    for report in [&default, &explicit] {
        assert_eq!(report.scene().nodes().len(), 1);
        let roots = report.scene().roots().collect::<Vec<_>>();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].name(), Some("Chosen"));
        assert_eq!(report.scene().nodes().next().unwrap().id(), roots[0].id());
    }
    assert_ne!(
        default.source_scope_record().unwrap().selection_request(),
        explicit.source_scope_record().unwrap().selection_request()
    );
    for report in [&default, &explicit] {
        let scene = report.scene();
        let source = scene.source_origin(scene.metadata_owner())?.unwrap();
        assert_eq!(
            structural_locator(source.locator()).map(source_coordinates),
            Some((SourceObjectKind::Scene, None, 1))
        );
    }
    Ok(())
}
