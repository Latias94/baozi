#![forbid(unsafe_code)]

use std::io::Cursor;

use baozi::{
    CancellationToken, ExportMode, ExportReport, Exporter, ImportMode, Importer, Scene, SceneSpace,
};
use baozi_core::{
    AlphaMode, AnimationClipId, ColorInterpretation, ImageData, TexcoordValues, TextureRole,
};
use baozi_eval::preview::{
    PreviewLayout, PreviewTexture, PreviewTextures, PreviewView, VisualDiffConfig,
    VisualDiffFailure, VisualDiffMode, VisualDiffOutput, VisualDiffProfile, VisualDiffVerdict,
    VisualFraming, compare_pose_visuals_with_textures, compare_scene_visuals_with_textures,
};
use baozi_eval::{SceneEvaluator, ScenePose};
use baozi_postprocess::{PackUvs, PassContext, PostProcessPass, UvPackDestination};
use semantic_oracle::cohort::{DownstreamSource, GltfLayout, build_downstream_cohort};
use semantic_oracle::generators::model_recipe::collapsed_or_flipped_uv_triangle;
use semantic_oracle::generators::{StructuredPly, StructuredStl};
use semantic_oracle::{OracleCheck, run_case};

const MODES: [VisualDiffMode; 2] = [VisualDiffMode::Albedo, VisualDiffMode::Normals];
const QUAD_VIEWS: [PreviewView; 4] = [
    PreviewView::Front,
    PreviewView::Right,
    PreviewView::Top,
    PreviewView::Iso,
];
const XY_PLANE_VIEWS: &[PreviewView] = &[PreviewView::Front, PreviewView::Iso];
const XZ_PLANE_VIEWS: &[PreviewView] = &[PreviewView::Top, PreviewView::Iso];

#[test]
fn downstream_sources_keep_their_visuals_in_glb() {
    for source in build_downstream_cohort().sources {
        let case = source.case_id;
        let restored = cohort_glb(&source);
        let has_blend = matches!(
            case,
            "obj_mtl_multi_material" | "threemf_reflected_mm" | "usda_instanced"
        );
        let views = match case {
            "usda_instanced" => XZ_PLANE_VIEWS,
            "skinned_animated_gltf" => XY_PLANE_VIEWS,
            _ => &QUAD_VIEWS,
        };
        for mode in MODES {
            let result = compare_scenes(case, &source.scene, &restored, mode);
            if has_blend && mode == VisualDiffMode::Albedo {
                assert_blended_albedo(&source, &restored, &result, views);
            } else {
                assert_match(case, &result, views);
            }
        }
    }
}

fn assert_blended_albedo(
    source: &DownstreamSource,
    restored: &Scene,
    result: &VisualDiffOutput,
    views: &[PreviewView],
) {
    let case = source.case_id;
    source
        .truth
        .verify(restored)
        .unwrap_or_else(|error| panic!("{case}: {error}"));
    assert_sampled(case, result, views);
    assert_eq!(
        result.verdict,
        VisualDiffVerdict::Inconclusive,
        "{case}: {result:?}"
    );
    assert_eq!(
        result.failure_reasons,
        [VisualDiffFailure::UncomparableAppearance],
        "{case}: {result:?}"
    );
    for coverage in [&result.left_coverage, &result.right_coverage] {
        assert!(coverage.blend_faces > 0, "{case}: {coverage:?}");
        assert_eq!(
            coverage.uncomparable_appearance_faces, coverage.blend_faces,
            "{case}"
        );
        assert_eq!(coverage.missing_texture_faces, 0, "{case}: {coverage:?}");
        assert_eq!(coverage.missing_material_faces, 0, "{case}: {coverage:?}");
    }

    // The opaque projection checks fixture albedo independently of blend compositing.
    let [left, right] = [&source.scene, restored].map(|scene| {
        let mut opaque = scene.clone();
        for material in &mut opaque.materials {
            if matches!(material.alpha_mode, AlphaMode::Blend(_)) {
                material.alpha_mode = AlphaMode::Opaque;
            }
        }
        opaque
    });
    let case = format!("{case} (opaque projection)");
    assert_match(
        &case,
        &compare_scenes(&case, &left, &right, VisualDiffMode::Albedo),
        views,
    );
}

#[test]
fn rejects_a_single_blended_face_with_changed_blend_mode_or_alpha() {
    let source = cohort_source("threemf_reflected_mm");
    let restored = cohort_glb(&source);
    source.truth.verify(&restored).unwrap();
    let (part, material) = restored.meshes[0]
        .primitives
        .iter()
        .enumerate()
        .find_map(|(index, primitive)| {
            let id = primitive.material?;
            (matches!(restored[id].alpha_mode, AlphaMode::Blend(_)) && primitive.face_count() > 1)
                .then_some((index, id))
        })
        .expect("fixture needs multiple blended faces in a primitive");

    for change_blend_mode in [true, false] {
        let mut scene = restored.clone();
        let mut changed = scene[material].clone();
        if change_blend_mode {
            changed.alpha_mode = AlphaMode::Opaque;
        } else {
            changed.pbr_metallic_roughness.as_mut().unwrap().base_color[3] *= 0.5;
        }
        let material = scene.add_material(changed);
        let primitives = &mut scene.meshes[0].primitives;
        let mut one_face = primitives[part].clone();
        one_face.indices.as_mut().unwrap().truncate(3);
        primitives[part].indices.as_mut().unwrap().drain(..3);
        one_face.material = Some(material);
        primitives.push(one_face);
        assert_eq!(
            source.truth.verify(&scene).unwrap_err().check,
            OracleCheck::Faces
        );
    }
}

#[test]
fn skinned_glb_keeps_sampled_poses() {
    let source = cohort_source("skinned_animated_gltf");
    let restored = cohort_glb(&source);
    let clip = AnimationClipId::try_from(0_usize).unwrap();
    let evaluator = SceneEvaluator::new();
    let cancel = CancellationToken::new();
    assert_eq!(source.scene.animations[0].duration, 2.0);
    assert_eq!(restored.animations[0].duration, 2.0);
    for time in [0.0, 1.0, 2.0] {
        let case = format!("{} at {time}s", source.case_id);
        let [left, right] = [&source.scene, &restored].map(|scene| {
            let mut pose = ScenePose::default();
            evaluator
                .evaluate_clip(scene, clip, time, &mut pose)
                .unwrap();
            pose
        });
        let left_textures = decode_albedo(&case, &source.scene, Some(&left), &cancel);
        let right_textures = decode_albedo(&case, &restored, Some(&right), &cancel);
        for mode in MODES {
            let result = compare_pose_visuals_with_textures(
                (&source.scene, &left),
                (&restored, &right),
                &config(mode),
                &left_textures,
                &right_textures,
                &cancel,
            )
            .unwrap_or_else(|error| panic!("{case} {mode:?}: {error}"));
            let views: &[PreviewView] = if time == 0.0 {
                XY_PLANE_VIEWS
            } else {
                &QUAD_VIEWS
            };
            assert_match(&case, &result, views);
            for coverage in [&result.left_coverage, &result.right_coverage] {
                // The fully tip-weighted corner moves out of the rest plane in +Z.
                assert_eq!(coverage.visible_bounds_m.unwrap().max[2], time, "{case}");
            }
        }
    }
}

#[test]
fn packing_changes_uvs_without_changing_the_m2_visuals() {
    let source = cohort_source("m2_procedural_packed");
    let [before] = source.scene.meshes.as_slice() else {
        panic!("expected one compiled recipe mesh");
    };
    assert!(!before.primitives.is_empty());
    for (destination, written_set, channel_count) in [
        (UvPackDestination::AutoNewSet, 2, 3),
        (UvPackDestination::NewSet(2), 2, 3),
        (UvPackDestination::Replace(1), 1, 2),
    ] {
        let case = format!("{} {destination:?}", source.case_id);
        let mut packed = source.scene.clone();
        // The cohort already has UV1 packed at three pixels of padding from UV0.
        PackUvs::default()
            .with_destination(destination)
            .with_padding_px(8)
            .run(&mut packed, &mut PassContext::new())
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        packed.validate().unwrap();
        let [after] = packed.meshes.as_slice() else {
            panic!("{case}: expected one packed recipe mesh");
        };
        assert_eq!(before.primitives.len(), after.primitives.len(), "{case}");
        for (old, new) in before.primitives.iter().zip(&after.primitives) {
            assert_eq!(old.texcoords.len(), 2, "{case}");
            assert_eq!(new.texcoords.len(), channel_count, "{case}");
            assert_eq!(
                new.texcoords[..written_set],
                old.texcoords[..written_set],
                "{case}"
            );
            let previous = &old.texcoords[1];
            let repacked = &new.texcoords[written_set];
            assert_eq!(repacked.domain, previous.domain, "{case}");
            assert_ne!(
                repacked.values, previous.values,
                "{case} must repack the UVs"
            );
            assert_ne!(
                repacked.values, old.texcoords[0].values,
                "{case} copied the input UVs"
            );
            assert_eq!(
                collapsed_or_flipped_uv_triangle(old, new, written_set),
                None,
                "{case} collapsed or flipped a packed UV triangle"
            );
        }
        assert_scene_match(&case, &source.scene, &packed);
    }
}

#[test]
fn repacked_uv_triangle_check_rejects_collapsed_and_flipped_uvs() {
    let source = cohort_source("m2_procedural_packed");
    let old = &source.scene.meshes[0].primitives[0];
    assert_eq!(collapsed_or_flipped_uv_triangle(old, old, 1), None);
    for collapse in [true, false] {
        let mut packed = old.clone();
        let TexcoordValues::Vec2(values) = &mut packed.texcoords[1].values else {
            panic!("packed UV set must be two-dimensional");
        };
        for uv in values {
            uv[0] = if collapse { 0.5 } else { 1.0 - uv[0] };
        }
        assert_eq!(collapsed_or_flipped_uv_triangle(old, &packed, 1), Some(0));
    }
}

#[test]
fn structured_ply_keeps_its_visuals_in_glb() {
    // The public structured oracle returns coverage only. Replay its selector-zero
    // native ASCII pyramid so the visual oracle can retain the pre-export scene.
    run_case::<StructuredPly>(&[0]).unwrap();
    let ply = br"ply
format ascii 1.0
element vertex 5
property float x
property float y
property float z
property float s
property float t
property uchar red
property uchar green
property uchar blue
property ushort region_tag
property short label
element face 5
property list uchar int vertex_indices
end_header
-2 -1 0 0.0625 0.125 32 141 71 291 -564
-1 -1 0 0.25 0.25 51 128 102 1064 -547
-1 1 0 0.4375 0.375 70 115 133 1837 -530
-2 1 0 0.625 0.5 89 102 164 2610 -513
-1.75 0 2 0.8125 0.625 108 89 195 3383 -496
4 3 2 1 0
3 0 1 4
3 1 2 4
3 2 3 4
3 3 0 4
";
    let mut source = import("structured.ply", ply, "ply");
    assert_eq!(source.space, SceneSpace::UNKNOWN);
    source.space = SceneSpace::GLTF;
    let restored = export_glb(&source, &["gltf.polygon_triangulation"]);
    assert_scene_match("StructuredPly", &source, &restored);
}

#[test]
fn structured_stl_keeps_its_visuals_in_glb() {
    // Replay the native ASCII solid from selector one to cover its millimeter contract.
    run_case::<StructuredStl>(&[1]).unwrap();
    let stl = br"solid oracle
facet normal 0 0 -1
outer loop
vertex 3 -4 1
vertex 3 -1 1
vertex 5 -4 1
endloop
endfacet
facet normal 0 -1 0
outer loop
vertex 3 -4 1
vertex 5 -4 1
vertex 3 -4 5
endloop
endfacet
facet normal -1 0 0
outer loop
vertex 3 -4 1
vertex 3 -4 5
vertex 3 -1 1
endloop
endfacet
facet normal 0.76822126 0.51214755 0.38411063
outer loop
vertex 5 -4 1
vertex 3 -1 1
vertex 3 -4 5
endloop
endfacet
endsolid oracle
";
    let mut source = import("structured.stl", stl, "stl");
    assert_eq!(source.space, SceneSpace::UNKNOWN);
    source.space = SceneSpace {
        unit_scale_to_meters: Some(0.001),
        ..SceneSpace::GLTF
    };
    let restored = export_glb(&source, &["gltf.unit_scale"]);
    assert_scene_match("StructuredStl", &source, &restored);
}

#[test]
fn rejects_millimeters_misread_as_meters() {
    let source = cohort_source("threemf_reflected_mm");
    let restored = cohort_glb(&source);
    let mode = VisualDiffMode::Normals;
    assert_match(
        source.case_id,
        &compare_scenes(source.case_id, &source.scene, &restored, mode),
        &QUAD_VIEWS,
    );
    let mut wrong_units = source.scene;
    assert_eq!(wrong_units.space.unit_scale_to_meters, Some(0.001));
    wrong_units.space.unit_scale_to_meters = Some(1.0);
    let result = compare_scenes(
        "millimeters misread as meters",
        &wrong_units,
        &restored,
        mode,
    );
    assert_eq!(result.verdict, VisualDiffVerdict::Different, "{result:?}");
    assert!(
        result.failure_reasons.iter().any(|reason| matches!(
            reason,
            VisualDiffFailure::SilhouetteIou(PreviewView::Front)
                | VisualDiffFailure::SingleSidedEmpty(PreviewView::Front)
        )),
        "{result:?}"
    );
    let [large, correct] = [&result.left_coverage, &result.right_coverage].map(|coverage| {
        let bounds = coverage.visible_bounds_m.unwrap();
        bounds.max[0] - bounds.min[0]
    });
    assert!(
        (large / correct - 1000.0).abs() < 0.001,
        "{large} / {correct}"
    );
    assert!(!result.independent_framing);
    assert!(result.panels[0].silhouette_iou < 0.01, "{result:?}");
}

#[test]
fn rejects_reversed_winding_with_unchanged_normals() {
    let source = cohort_source("textured_glb_asset");
    let mut restored = cohort_glb(&source);
    let mode = VisualDiffMode::Normals;
    assert_match(
        source.case_id,
        &compare_scenes(source.case_id, &source.scene, &restored, mode),
        &QUAD_VIEWS,
    );
    let cube = &mut restored.meshes[0].primitives[0];
    assert!(cube.normals.is_some());
    let indices = cube.indices.as_mut().unwrap();
    let (triangles, remainder) = indices.as_chunks_mut::<3>();
    assert!(remainder.is_empty() && !triangles.is_empty());
    for triangle in triangles {
        triangle.swap(1, 2);
    }
    let result = compare_scenes("reversed winding", &source.scene, &restored, mode);
    assert_sampled("reversed winding", &result, &QUAD_VIEWS);
    assert_eq!(result.verdict, VisualDiffVerdict::Different, "{result:?}");
    assert!(
        result
            .failure_reasons
            .contains(&VisualDiffFailure::BackfaceXorRatio(PreviewView::Front)),
        "{result:?}"
    );
    assert!(
        result
            .failure_reasons
            .iter()
            .all(|reason| matches!(reason, VisualDiffFailure::BackfaceXorRatio(_))),
        "{result:?}"
    );
}

#[test]
fn rejects_flipped_v_on_an_asymmetric_texture() {
    let source = cohort_source("textured_glb_asset");
    let mut restored = cohort_glb(&source);
    let mode = VisualDiffMode::Albedo;
    assert_match(
        source.case_id,
        &compare_scenes(source.case_id, &source.scene, &restored, mode),
        &QUAD_VIEWS,
    );
    let set = restored.materials[0]
        .binding(TextureRole::BaseColor)
        .unwrap()
        .uv_set;
    let TexcoordValues::Vec2(uvs) =
        &mut restored.meshes[0].primitives[0].texcoords[set as usize].values
    else {
        panic!("the cube needs two-dimensional albedo UVs");
    };
    for uv in uvs {
        uv[1] = 1.0 - uv[1];
    }
    let result = compare_scenes("flipped texture V", &source.scene, &restored, mode);
    assert_albedo_difference("flipped texture V", &result, &QUAD_VIEWS);
    assert!(
        result
            .failure_reasons
            .contains(&VisualDiffFailure::PatchDeltaE(PreviewView::Front)),
        "{result:?}"
    );
}

#[test]
fn rejects_decoding_linear_base_color_as_srgb() {
    let source = cohort_source("skinned_animated_gltf");
    let mut restored = cohort_glb(&source);
    let mode = VisualDiffMode::Albedo;
    assert_match(
        source.case_id,
        &compare_scenes(source.case_id, &source.scene, &restored, mode),
        XY_PLANE_VIEWS,
    );
    let factors = restored.materials[0]
        .pbr_metallic_roughness
        .as_mut()
        .unwrap();
    let [r, g, b, alpha] = factors.base_color;
    let [r, g, b] = ColorInterpretation::srgb_to_linear_rgb([r, g, b]);
    factors.base_color = [r, g, b, alpha];
    let result = compare_scenes("double-decoded base color", &source.scene, &restored, mode);
    assert_albedo_difference("double-decoded base color", &result, XY_PLANE_VIEWS);
}

fn cohort_source(case: &str) -> DownstreamSource {
    build_downstream_cohort()
        .sources
        .into_iter()
        .find(|source| source.case_id == case)
        .unwrap_or_else(|| panic!("missing cohort source {case}"))
}

fn cohort_glb(source: &DownstreamSource) -> Scene {
    let (assets, report) = source
        .export_gltf(GltfLayout::Glb)
        .unwrap_or_else(|error| panic!("{}: {error}", source.case_id));
    assert_export_losses(source.case_id, &report, &source.truth.expected_loss_codes);
    assert!(assets.sidecars.is_empty(), "{}", source.case_id);
    assert!(assets.primary.starts_with(b"glTF"), "{}", source.case_id);
    import(&assets.primary_name, &assets.primary, "gltf")
}

fn export_glb(scene: &Scene, expected_losses: &[&str]) -> Scene {
    let (bytes, report) = Exporter::default()
        .with_mode(ExportMode::Lenient)
        .export_to_bytes("structured.glb", scene)
        .unwrap();
    assert_export_losses("structured.glb", &report, expected_losses);
    import("structured.glb", &bytes, "gltf")
}

fn assert_export_losses(case: &str, report: &ExportReport, expected: &[&str]) {
    let mut actual: Vec<_> = report
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{case}: {report:?}");
    assert_eq!(
        report.loss_occurred(),
        !expected.is_empty(),
        "{case}: {report:?}"
    );
    assert!(!report.diagnostics_truncated(), "{case}: {report:?}");
}

fn import(name: &str, bytes: &[u8], format: &str) -> Scene {
    let report = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes(name, bytes)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(report.format.id, format, "{name}");
    assert!(
        report.diagnostics.is_empty(),
        "{name}: {:?}",
        report.diagnostics
    );
    report.scene
}

fn decode_albedo(
    case: &str,
    scene: &Scene,
    pose: Option<&ScenePose>,
    cancel: &CancellationToken,
) -> PreviewTextures {
    let mut textures = PreviewTextures::default();
    let ids = PreviewTextures::required_image_ids(scene, pose, Some(cancel))
        .unwrap_or_else(|error| panic!("{case}: {error}"));
    for id in ids {
        let ImageData::Encoded {
            bytes, media_type, ..
        } = &scene[id].data
        else {
            panic!("{case}: missing embedded albedo image {id}");
        };
        assert_eq!(
            media_type.as_deref(),
            Some("image/png"),
            "{case}: image {id}"
        );
        let mut reader = png::Decoder::new(Cursor::new(bytes.as_ref()))
            .read_info()
            .unwrap_or_else(|error| panic!("{case}: albedo image {id}: {error}"));
        let mut rgba = vec![0; reader.output_buffer_size().expect("bounded RGBA PNG")];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba, "{case}: image {id}");
        assert_eq!(info.bit_depth, png::BitDepth::Eight, "{case}: image {id}");
        rgba.truncate(info.buffer_size());
        textures.images.insert(
            id,
            PreviewTexture::new(info.width, info.height, rgba).unwrap(),
        );
    }
    textures
}

fn config(mode: VisualDiffMode) -> VisualDiffConfig {
    let mut config = VisualDiffConfig::default();
    config.layout = PreviewLayout::Quad;
    config.mode = mode;
    config.profile = VisualDiffProfile::Strict;
    config.framing = VisualFraming::SharedCanonicalUnion;
    config
}

fn compare_scenes(
    case: &str,
    left: &Scene,
    right: &Scene,
    mode: VisualDiffMode,
) -> VisualDiffOutput {
    let cancel = CancellationToken::new();
    let [left_textures, right_textures] =
        [left, right].map(|scene| decode_albedo(case, scene, None, &cancel));
    assert_eq!(
        left_textures.images.len(),
        right_textures.images.len(),
        "{case}"
    );
    compare_scene_visuals_with_textures(
        left,
        right,
        &config(mode),
        &left_textures,
        &right_textures,
        &cancel,
    )
    .unwrap_or_else(|error| panic!("{case} {mode:?}: {error}"))
}

fn assert_scene_match(case: &str, left: &Scene, right: &Scene) {
    for mode in MODES {
        assert_match(case, &compare_scenes(case, left, right, mode), &QUAD_VIEWS);
    }
}

fn assert_match(case: &str, result: &VisualDiffOutput, views: &[PreviewView]) {
    assert_sampled(case, result, views);
    assert_eq!(
        result.verdict,
        VisualDiffVerdict::Match,
        "{case}: {result:?}"
    );
    assert!(result.failure_reasons.is_empty(), "{case}: {result:?}");
}

fn assert_sampled(case: &str, result: &VisualDiffOutput, views: &[PreviewView]) {
    assert_eq!(
        result
            .panels
            .iter()
            .map(|panel| panel.view)
            .collect::<Vec<_>>(),
        QUAD_VIEWS,
        "{case}"
    );
    for coverage in [&result.left_coverage, &result.right_coverage] {
        assert!(coverage.rendered_triangles > 0, "{case}: {coverage:?}");
        assert_eq!(coverage.skipped_polygon_faces, 0, "{case}: {coverage:?}");
    }
    for view in views {
        let panel = result
            .panels
            .iter()
            .find(|panel| panel.view == *view)
            .unwrap();
        assert!(
            panel.left_covered_pixels > 0
                && panel.right_covered_pixels > 0
                && panel.intersection_pixels > 0
                && panel.delta_e_p99.is_some()
                && panel.depth_delta_p99_fraction.is_some(),
            "{case}: {view:?} needs shared surface samples: {panel:?}"
        );
    }
}

fn assert_albedo_difference(case: &str, result: &VisualDiffOutput, views: &[PreviewView]) {
    assert_sampled(case, result, views);
    assert_eq!(
        result.verdict,
        VisualDiffVerdict::Different,
        "{case}: {result:?}"
    );
    assert!(
        result
            .failure_reasons
            .contains(&VisualDiffFailure::DeltaEP99(PreviewView::Front)),
        "{case}: {result:?}"
    );
    assert!(
        result.failure_reasons.iter().all(|reason| matches!(
            reason,
            VisualDiffFailure::DeltaEP99(_)
                | VisualDiffFailure::PatchDeltaE(_)
                | VisualDiffFailure::Ssim(_)
        )),
        "{case}: {result:?}"
    );
}
