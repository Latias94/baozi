#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use baozi::export::UsdEncoding;
use baozi::scene::{
    AnimationTarget, AuthoredTransform, Material, TextureChannel, TextureChannelSwizzle,
    TextureRole,
};
use semantic_oracle::cohort::{GltfLayout, build_downstream_cohort};
use semantic_oracle::{OracleCheck, SemanticGroundTruth, assert_export_losses};

const IDS: [&str; 8] = [
    "m2_procedural_packed",
    "textured_glb_asset",
    "obj_mtl_multi_material",
    "threemf_reflected_mm",
    "usda_instanced",
    "skinned_animated_gltf",
    "m4_strict_universal",
    "m4_full_showcase",
];

#[test]
fn usd_cells_have_stable_metadata_and_reimport() {
    let cohort = build_downstream_cohort();
    assert_eq!(cohort.sources.each_ref().map(|source| source.case_id), IDS);
    assert_eq!(cohort.usd_cells().count(), IDS.len() * 3);
    let mut ids = BTreeSet::new();
    for (source, cell) in cohort.usd_cells() {
        assert!(ids.insert(&cell.case_id));
        assert!(cell.case_id.starts_with(source.case_id));
        assert!(!cell.arkit_eligible || cell.encoding == UsdEncoding::Usdz);
        let (assets, report) = source
            .export_usd(cell.encoding)
            .unwrap_or_else(|error| panic!("{}: {error}", cell.case_id));
        assert_eq!(assets.primary_name, cell.case_id);
        assert_export_losses(&report, cell.expected_loss_codes);
        let (again, again_report) = source.export_usd(cell.encoding).unwrap();
        assert_export_losses(&again_report, cell.expected_loss_codes);
        assert_eq!(assets, again, "{}", cell.case_id);
        source
            .verify_usd_reimport(cell, &assets)
            .unwrap_or_else(|error| panic!("{}: {error}", cell.case_id));
    }
}

#[test]
fn m4_cohorts_require_playback_probes_in_every_layout() {
    for mut source in build_downstream_cohort()
        .sources
        .into_iter()
        .filter(|source| matches!(source.case_id, "m4_strict_universal" | "m4_full_showcase"))
    {
        for time in [0.0, 0.0625, 0.25, 0.5, 0.75, 1.0] {
            let probes = &source.truth.animation_probes;
            assert!(
                probes
                    .iter()
                    .any(|probe| { probe.node_name == "Rotor" && probe.time_seconds == time }),
                "{}: missing rotor probe at {time}s",
                source.case_id
            );
            assert!(
                probes
                    .iter()
                    .any(|probe| { probe.skinned_vertex.is_some() && probe.time_seconds == time }),
                "{}: missing skinned vertex probe at {time}s",
                source.case_id
            );
        }
        for cell in &source.usd_cells {
            assert_eq!(cell.animation_probes, source.truth.animation_probes);
        }
        let rotor = source
            .scene
            .nodes_iter()
            .find_map(|(id, node)| (node.name.as_deref() == Some("Rotor")).then_some(id))
            .unwrap();
        source.scene.animations[0]
            .channels
            .retain(|channel| channel.target != AnimationTarget::NodeRotation(rotor));
        for layout in [GltfLayout::Glb, GltfLayout::Embedded, GltfLayout::Separate] {
            let (assets, report) = source.export_gltf(layout).unwrap();
            assert_export_losses(&report, &source.truth.expected_loss_codes);
            assert_eq!(
                source.verify_gltf_reimport(&assets).unwrap_err().check,
                OracleCheck::Animation,
                "{}: {layout:?} accepted a frozen rotor",
                source.case_id
            );
        }
        for cell in &source.usd_cells {
            let (assets, report) = source.export_usd(cell.encoding).unwrap();
            assert_export_losses(&report, cell.expected_loss_codes);
            assert_eq!(
                source.verify_usd_reimport(cell, &assets).unwrap_err().check,
                OracleCheck::Animation,
                "{}: accepted a frozen rotor",
                cell.case_id
            );
        }
    }
}

#[test]
fn full_usd_material_reimport_rejects_changed_preserved_inputs_with_the_same_losses() {
    let mut source = build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == "m4_full_showcase")
        .unwrap();
    let index = source
        .scene
        .materials
        .iter()
        .position(|material| material.name.as_deref() == Some("Coated"))
        .unwrap();
    let original = source.scene.materials[index].clone();
    type MaterialMutation = (&'static str, fn(&mut Material));
    let mutations: [MaterialMutation; 5] = [
        ("IOR", |material| material.ior = Some(1.25)),
        ("clearcoat factor", |material| {
            material.clearcoat.as_mut().unwrap().factor = 0.75
        }),
        ("clearcoat roughness", |material| {
            material.clearcoat.as_mut().unwrap().roughness = 0.5
        }),
        ("emission", |material| {
            material.emissive = [0.5, 0.25, 0.125]
        }),
        ("ORM channel", |material| {
            material
                .bindings
                .iter_mut()
                .find(|binding| binding.role == TextureRole::MetallicRoughness)
                .unwrap()
                .swizzle =
                TextureChannelSwizzle::Two([TextureChannel::Green, TextureChannel::Blue]);
        }),
    ];
    for (label, mutate) in mutations {
        source.scene.materials[index] = original.clone();
        mutate(&mut source.scene.materials[index]);
        for cell in &source.usd_cells {
            let (assets, report) = source.export_usd(cell.encoding).unwrap();
            assert_export_losses(&report, cell.expected_loss_codes);
            let error = source.verify_usd_reimport(cell, &assets).unwrap_err();
            assert_eq!(
                error.check,
                OracleCheck::Faces,
                "{}: {label}: {error}",
                cell.case_id
            );
        }
    }
}

#[test]
fn usd_animation_probes_reject_the_static_mesh_and_materials_in_all_encodings() {
    let mut source = build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == "skinned_animated_gltf")
        .unwrap();
    source.scene.animations.clear();
    source.scene.skins.clear();
    for instance in &mut source.scene.mesh_instances {
        instance.skin = None;
    }
    for mesh in &mut source.scene.meshes {
        for primitive in &mut mesh.primitives {
            primitive.influences = None;
        }
    }
    for cell in &source.usd_cells {
        assert_eq!(cell.animation_probes.len(), 9, "{}", cell.case_id);
        let (assets, report) = source.export_usd(cell.encoding).unwrap();
        assert_export_losses(&report, &[]);
        let mut static_cell = cell.clone();
        static_cell.animation_probes.clear();
        source.verify_usd_reimport(&static_cell, &assets).unwrap();
        let error = source.verify_usd_reimport(cell, &assets).unwrap_err();
        assert_eq!(
            error.check,
            OracleCheck::Animation,
            "{}: {error}",
            cell.case_id
        );
    }
}

#[test]
fn usd_instance_checks_reject_an_interior_placement_moved_within_the_same_bounds() {
    let mut source = build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == "usda_instanced")
        .unwrap();
    let transforms = source
        .scene
        .mesh_instances
        .iter_mut()
        .find_map(|instance| instance.instance_transforms.as_mut())
        .unwrap();
    let mut interior = transforms[0].to_matrix();
    interior.columns[3][0] += 0.25;
    transforms[0] = AuthoredTransform::Matrix(interior);
    let union = |truth: &SemanticGroundTruth| {
        truth
            .instances
            .iter()
            .map(|instance| instance.world_bounds_m)
            .reduce(|(min, max), (a, b)| {
                (
                    std::array::from_fn(|i| min[i].min(a[i])),
                    std::array::from_fn(|i| max[i].max(b[i])),
                )
            })
            .unwrap()
    };
    assert_eq!(
        union(&source.truth),
        union(&SemanticGroundTruth::from_scene(&source.scene).unwrap())
    );

    for cell in &source.usd_cells {
        let (assets, report) = source.export_usd(cell.encoding).unwrap();
        assert_export_losses(&report, cell.expected_loss_codes);
        assert_eq!(
            source.verify_usd_reimport(cell, &assets).unwrap_err().check,
            OracleCheck::Bounds
        );
    }
}

#[test]
fn usd_reimport_rejects_a_prim_that_lenient_import_would_skip() {
    let cohort = build_downstream_cohort();
    let source = &cohort.sources[0];
    let cell = &source.usd_cells[0];
    let (mut assets, _) = source.export_usd(cell.encoding).unwrap();
    assets
        .primary
        .extend_from_slice(b"\ndef UnsupportedPrim \"Unexpected\" {}\n");
    let error = source.verify_usd_reimport(cell, &assets).unwrap_err();
    assert_eq!(error.check, OracleCheck::Scene);
    assert!(
        error.detail.contains("unsupported UnsupportedPrim"),
        "{error}"
    );
}

#[test]
fn three_gltf_layouts_are_stable_and_keep_the_source_semantics() {
    let cohort = build_downstream_cohort();
    for source in cohort.sources {
        for layout in [GltfLayout::Glb, GltfLayout::Embedded, GltfLayout::Separate] {
            let case = format!("{} {layout:?}", source.case_id);
            let (assets, report) = source
                .export_gltf(layout)
                .unwrap_or_else(|error| panic!("{case}: {error}"));
            assert_export_losses(&report, &source.truth.expected_loss_codes);
            let (again, again_report) = source.export_gltf(layout).unwrap();
            assert_export_losses(&again_report, &source.truth.expected_loss_codes);
            assert_eq!(assets, again, "{case}");
            let mut sidecars: Vec<_> = assets
                .sidecars
                .iter()
                .map(|(name, _)| name.clone())
                .collect();
            sidecars.sort_unstable();
            assert_eq!(sidecars, source.expected_gltf_sidecars(layout), "{case}");
            match layout {
                GltfLayout::Glb => {
                    assert!(assets.primary.starts_with(b"glTF"));
                }
                GltfLayout::Embedded => {
                    let json: serde_json::Value = serde_json::from_slice(&assets.primary).unwrap();
                    assert!(
                        json["buffers"][0]["uri"]
                            .as_str()
                            .unwrap()
                            .starts_with("data:")
                    );
                }
                GltfLayout::Separate => {}
            }
            source
                .verify_gltf_reimport(&assets)
                .unwrap_or_else(|error| panic!("{case}: {error}"));
        }
    }
}
