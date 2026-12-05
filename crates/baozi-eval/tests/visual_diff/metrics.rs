use baozi_core::{CancellationToken, Primitive, Scene, TopologyKind};
use baozi_eval::EvalError;
use baozi_eval::preview::{
    ComparisonCaptureCoverage, ComparisonPanelCapture, ComparisonSurface, PreviewLayout,
    PreviewView, VisualBounds, VisualDiffConfig, VisualDiffFailure, VisualDiffProfile,
    VisualDiffVerdict, VisualOrthoFrustum, compare_captures, compare_scene_visuals,
};

use crate::{capture, compare, config, quad, unplaced};

fn blank(cfg: &VisualDiffConfig) -> ComparisonPanelCapture {
    let bounds = VisualBounds {
        min: [-1.0; 3],
        max: [1.0; 3],
    };
    let mut coverage = ComparisonCaptureCoverage::default();
    coverage.visible_bounds_m = Some(bounds);
    coverage.rendered_faces = 1;
    let width = cfg.width;
    let height = cfg.height;
    let pixels = (width * height) as usize;
    ComparisonPanelCapture {
        view: PreviewView::Front,
        frustum: VisualOrthoFrustum::fit(Some(bounds), PreviewView::Front, width, height).unwrap(),
        surface: ComparisonSurface {
            width,
            height,
            rgba: vec![[24, 28, 35, 255]; pixels],
            depth_m: vec![f32::INFINITY; pixels],
            surface_mask: vec![0; pixels],
            coplanar_tie_pixels: 0,
        },
        coverage,
    }
}

fn pixel(panel: &mut ComparisonPanelCapture, x: u32, y: u32, depth: f32, mask: u8, shade: u8) {
    let index = (y * panel.surface.width + x) as usize;
    panel.surface.depth_m[index] = depth;
    panel.surface.surface_mask[index] = mask;
    panel.surface.rgba[index] = [shade, shade, shade, 255];
}

#[test]
fn thin_rod_fails_the_component_limit_and_heatmap_uses_the_same_tolerance() {
    let mut cfg = config(PreviewView::Front, 128);
    cfg.heatmap = true;
    let mut right = blank(&cfg);
    for y in 6..106 {
        for x in 6..106 {
            pixel(&mut right, x, y, 0.0, 1, 180);
        }
    }
    let mut left = right.clone();
    for x in 106..114 {
        pixel(&mut left, x, 42, 0.0, 1, 180);
    }
    let cancel = CancellationToken::new();
    let compare = |cfg: &VisualDiffConfig| {
        compare_captures(
            std::slice::from_ref(&left),
            std::slice::from_ref(&right),
            cfg,
            &cancel,
        )
        .unwrap()
    };
    let strict = compare(&cfg);
    let panel = &strict.panels[0];
    assert_eq!(
        (panel.left_covered_pixels, panel.right_covered_pixels),
        (10_008, 10_000)
    );
    assert_eq!(
        (panel.union_pixels, panel.intersection_pixels),
        (10_008, 10_000)
    );
    assert!((panel.silhouette_iou - 0.9992).abs() < 1e-6);
    assert_eq!(panel.out_of_band_silhouette_pixels, 7);
    assert_eq!(panel.max_out_of_band_component_pixels, 7);
    assert_eq!(strict.verdict, VisualDiffVerdict::Different);
    assert_eq!(
        strict.failure_reasons,
        [VisualDiffFailure::OutOfBandComponent(PreviewView::Front)]
    );
    assert_eq!(
        strict.worst_panel["max_out_of_band_component_pixels"],
        PreviewView::Front
    );

    let image = strict.heatmap.unwrap();
    assert_eq!((image.width, image.height), (384, 128));
    let row = &image.rgba.as_chunks::<4>().0[42 * 384..43 * 384];
    assert_eq!(row[107], [180, 180, 180, 255]);
    assert_eq!(row[128 + 107], [24, 28, 35, 255]);
    assert_eq!(row[256 + 106], [77, 82, 105, 255]);
    assert_eq!(row[256 + 107..256 + 114], [[237, 99, 55, 255]; 7]);

    cfg.profile = VisualDiffProfile::Lossy;
    assert!(compare(&cfg).equal);
    cfg.boundary_tolerance_px = 0;
    assert_eq!(compare(&cfg).panels[0].max_out_of_band_component_pixels, 8);
}

#[test]
fn diagonally_touching_silhouette_pixels_form_one_component() {
    let cfg = config(PreviewView::Front, 16);
    let mut left = blank(&cfg);
    let mut right = left.clone();
    for coordinate in 2..9 {
        pixel(&mut left, coordinate, coordinate, 0.0, 1, 180);
    }
    pixel(&mut left, 12, 2, 0.0, 1, 180);
    pixel(&mut left, 13, 2, 0.0, 1, 180);
    pixel(&mut right, 1, 12, 0.0, 1, 180);
    let result = compare_captures(&[left], &[right], &cfg, &CancellationToken::new()).unwrap();
    assert_eq!(result.panels[0].out_of_band_silhouette_pixels, 10);
    assert_eq!(result.panels[0].max_out_of_band_component_pixels, 7);
    assert_eq!(result.panels[0].depth_delta_p99_m, None);
    assert_eq!(result.panels[0].delta_e_p99, None);
}

#[test]
fn sharp_depth_steps_erode_interiors_and_patches_use_only_interior_samples() {
    let cfg = config(PreviewView::Front, 16);
    let mut left = blank(&cfg);
    let mut right = left.clone();
    for y in 0..16 {
        for x in 0..16 {
            let depth = if x < 8 { 0.0 } else { 0.5 };
            pixel(&mut left, x, y, depth, 1, 0);
            let shade = if (6..10).contains(&x) || y == 0 || y == 15 {
                255
            } else {
                0
            };
            pixel(&mut right, x, y, depth, 1, shade);
        }
    }
    let result = compare_captures(&[left], &[right], &cfg, &CancellationToken::new()).unwrap();
    let panel = &result.panels[0];
    assert!(result.equal, "{:?}", result.failure_reasons);
    assert_eq!(panel.intersection_pixels, 256);
    assert_eq!(panel.interior_pixels, 140);
    assert_eq!(panel.valid_patch_windows, 4);
    assert_eq!(panel.max_patch_delta_e, Some(0.0));
    assert_eq!(panel.ssim, Some(1.0));
    assert_eq!(panel.spatial_color_error_p99, Some(0.0));
    assert!(!panel.used_overlap_fallback);
}

#[test]
fn tiny_overlap_uses_fallback_for_depth_color_and_facing() {
    let cfg = config(PreviewView::Front, 8);
    let mut left = blank(&cfg);
    let mut right = left.clone();
    for x in 0..8 {
        pixel(&mut left, x, 3, 0.0, 1, 0);
        pixel(&mut right, x, 3, 0.125, 2, 255);
    }
    let result = compare_captures(&[left], &[right], &cfg, &CancellationToken::new()).unwrap();
    let panel = &result.panels[0];
    assert_eq!(panel.interior_pixels, 0);
    assert_eq!(panel.intersection_pixels, 8);
    assert!(panel.used_overlap_fallback);
    assert_eq!(panel.depth_delta_p99_m, Some(0.125));
    assert_eq!(panel.backface_xor_pixels, 8);
    assert_eq!(panel.right_backface_pixels, 8);
    let delta_e = panel.delta_e_p99.unwrap();
    assert!((delta_e - 100.0).abs() < 1e-4);
    assert_eq!(panel.spatial_color_error_p99, Some(delta_e));
    assert_eq!(panel.valid_patch_windows, 0);
    assert_eq!(panel.max_patch_delta_e, None);
    assert_eq!(panel.ssim, None);
}

#[test]
fn earliest_quad_panel_wins_metric_ties() {
    let scene = unplaced(vec![quad(0.0)]);
    let mut cfg = config(PreviewView::Front, 65);
    cfg.layout = PreviewLayout::Quad;
    let result = compare(&scene, &scene, &cfg);
    assert!(result.equal);
    assert_eq!(result.panels.len(), 4);
    assert_eq!(result.worst_panel["silhouette_iou"], PreviewView::Front);
    assert_eq!(result.worst_panel["delta_e_p99"], PreviewView::Front);
    assert_eq!(result.worst_panel["depth_delta_p99_m"], PreviewView::Front);
}

#[test]
fn coverage_distinguishes_truly_empty_unrenderable_and_single_sided_scenes() {
    let cfg = config(PreviewView::Front, 32);
    let empty = Scene::new();
    let line = unplaced(vec![Primitive::new(
        TopologyKind::Lines,
        vec![[0.0; 3], [1.0; 3]].into(),
    )]);
    let solid = unplaced(vec![quad(0.0)]);
    let empty_result = compare(&empty, &empty, &cfg);
    assert!(empty_result.equal);
    assert_eq!(empty_result.panels[0].union_pixels, 0);

    let skipped = compare(&line, &line, &cfg);
    assert_eq!(skipped.verdict, VisualDiffVerdict::Inconclusive);
    assert!(!skipped.equal);
    assert_eq!(
        skipped.failure_reasons,
        [VisualDiffFailure::InconclusiveCoverage]
    );
    assert_eq!(skipped.left_coverage.skipped_line_primitives, 1);

    let mut polygon = Primitive::new(TopologyKind::Polygons, Vec::<[f32; 3]>::new().into());
    polygon.polygon_face_sizes = Some(Vec::new());
    let polygon = unplaced(vec![polygon]);
    let skipped = compare(&empty, &polygon, &cfg);
    assert_eq!(skipped.verdict, VisualDiffVerdict::Inconclusive);
    assert_eq!(skipped.right_coverage.skipped_empty_surface_primitives, 1);

    let one_side = compare(&empty, &solid, &cfg);
    assert_eq!(one_side.verdict, VisualDiffVerdict::Different);
    assert_eq!(
        one_side.failure_reasons,
        [VisualDiffFailure::SingleSidedEmpty(PreviewView::Front)]
    );
}

#[test]
fn exact_depth_ties_are_deterministic_and_reset_at_nearer_depths() {
    let cfg = config(PreviewView::Front, 32);
    let front = quad(0.0);
    let mut back = front.clone();
    back.indices = Some(vec![0, 2, 1, 0, 3, 2]);
    let forward = capture(&unplaced(vec![front.clone(), back.clone()]), &cfg);
    let reverse = capture(&unplaced(vec![back.clone(), front.clone()]), &cfg);
    assert_eq!(forward.surface, reverse.surface);
    assert!(!forward.surface.surface_mask.contains(&2));
    let covered = forward
        .surface
        .surface_mask
        .iter()
        .filter(|&&mask| mask == 1)
        .count();
    assert!(covered > 500);
    assert_eq!(forward.surface.coplanar_tie_pixels, covered as u64);

    let nearer = capture(&unplaced(vec![front, back, quad(1e-12)]), &cfg);
    assert_eq!(nearer.surface.coplanar_tie_pixels, 0);
    assert_eq!(nearer.surface.depth_m[16 * 32 + 16], -5e-13);
    assert_eq!(nearer.surface.depth_m[0], f32::INFINITY);
}

#[test]
fn compare_captures_rejects_inconsistent_frusta_and_invalid_depth() {
    let cfg = config(PreviewView::Front, 16);
    let left = blank(&cfg);
    let mut right = left.clone();
    right.frustum.origin_m[2] = 0.25;
    let cancel = CancellationToken::new();
    let compare = |right| compare_captures(std::slice::from_ref(&left), &[right], &cfg, &cancel);
    assert!(matches!(compare(right), Err(EvalError::InvalidData(_))));
    let mut right = left.clone();
    right.surface.depth_m[0] = 0.0;
    assert!(matches!(compare(right), Err(EvalError::InvalidData(_))));
}

#[test]
fn enabling_only_the_heatmap_exceeds_the_shared_memory_budget() {
    let scene = unplaced(vec![quad(0.0)]);
    let mut cfg = config(PreviewView::Front, 64);
    cfg.budget = cfg.budget.with_max_memory_bytes(165_000);
    assert!(compare(&scene, &scene, &cfg).equal);
    cfg.heatmap = true;
    let result = compare_scene_visuals(&scene, &scene, &cfg, &CancellationToken::new());
    assert!(matches!(
        result,
        Err(EvalError::LimitExceeded("visual comparison memory_bytes"))
    ));
}
