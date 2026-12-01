use std::collections::BTreeSet;

use baozi::eval::quality::analyze_scene_quality;
use baozi::postprocess::canonical_geometry_hash;
use baozi::scene::Scene;
use serde::Serialize;

use super::inspect::{encode_hex_32, scene_counts};

#[derive(Debug, Clone, Serialize)]
pub struct DiffEntryDto {
    pub path: String,
    pub left: String,
    pub right: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneDiffDto {
    pub left_name: String,
    pub right_name: String,
    pub identical_geometry_hash: bool,
    pub left_hash: Option<String>,
    pub right_hash: Option<String>,
    pub difference_count: usize,
    pub differences: Vec<DiffEntryDto>,
    pub added_features: Vec<String>,
    pub removed_features: Vec<String>,
}

pub fn diff_scenes(left_name: &str, left: &Scene, right_name: &str, right: &Scene) -> SceneDiffDto {
    let mut diffs = Vec::new();
    let lc = scene_counts(left);
    let rc = scene_counts(right);

    push_if_diff(&mut diffs, "counts.nodes", lc.nodes, rc.nodes);
    push_if_diff(&mut diffs, "counts.meshes", lc.meshes, rc.meshes);
    push_if_diff(
        &mut diffs,
        "counts.primitives",
        lc.primitives,
        rc.primitives,
    );
    push_if_diff(&mut diffs, "counts.vertices", lc.vertices, rc.vertices);
    push_if_diff(&mut diffs, "counts.triangles", lc.triangles, rc.triangles);
    push_if_diff(&mut diffs, "counts.materials", lc.materials, rc.materials);
    push_if_diff(&mut diffs, "counts.images", lc.images, rc.images);
    push_if_diff(&mut diffs, "counts.skins", lc.skins, rc.skins);
    push_if_diff(
        &mut diffs,
        "counts.animations",
        lc.animations,
        rc.animations,
    );

    if left.space != right.space {
        diffs.push(DiffEntryDto {
            path: "scene.space".into(),
            left: format!("{:?} / {:?}", left.space.up_axis, left.space.handedness),
            right: format!("{:?} / {:?}", right.space.up_axis, right.space.handedness),
        });
    }

    if let (Some(lb), Some(rb)) = (left.compute_bounds(), right.compute_bounds()) {
        let delta = (lb.min.x - rb.min.x)
            .abs()
            .max((lb.min.y - rb.min.y).abs())
            .max((lb.min.z - rb.min.z).abs())
            .max((lb.max.x - rb.max.x).abs())
            .max((lb.max.y - rb.max.y).abs())
            .max((lb.max.z - rb.max.z).abs());
        if delta > 1e-4 {
            diffs.push(DiffEntryDto {
                path: "bounds.max_corner_delta".into(),
                left: format!(
                    "[{:.2},{:.2},{:.2}]..[{:.2},{:.2},{:.2}]",
                    lb.min.x, lb.min.y, lb.min.z, lb.max.x, lb.max.y, lb.max.z
                ),
                right: format!(
                    "[{:.2},{:.2},{:.2}]..[{:.2},{:.2},{:.2}]",
                    rb.min.x, rb.min.y, rb.min.z, rb.max.x, rb.max.y, rb.max.z
                ),
            });
        }
    }

    if let (Ok(lq), Ok(rq)) = (analyze_scene_quality(left), analyze_scene_quality(right)) {
        push_if_diff(
            &mut diffs,
            "quality.is_watertight",
            lq.is_watertight,
            rq.is_watertight,
        );
        push_if_diff(
            &mut diffs,
            "quality.boundary_edges",
            lq.boundary_edges,
            rq.boundary_edges,
        );
        push_if_diff(
            &mut diffs,
            "quality.non_manifold_edges",
            lq.non_manifold_edges,
            rq.non_manifold_edges,
        );
        if (lq.surface_area - rq.surface_area).abs() > 1e-4 {
            diffs.push(DiffEntryDto {
                path: "quality.surface_area".into(),
                left: format!("{:.6}", lq.surface_area),
                right: format!("{:.6}", rq.surface_area),
            });
        }
        if (lq.signed_volume - rq.signed_volume).abs() > 1e-4 {
            diffs.push(DiffEntryDto {
                path: "quality.signed_volume".into(),
                left: format!("{:.6}", lq.signed_volume),
                right: format!("{:.6}", rq.signed_volume),
            });
        }
    }

    let left_hash = canonical_geometry_hash(left, 1e-4).ok().map(encode_hex_32);
    let right_hash = canonical_geometry_hash(right, 1e-4).ok().map(encode_hex_32);
    let identical_geometry_hash = left_hash.is_some() && left_hash == right_hash;

    let left_feats: BTreeSet<String> = left
        .inspect_features()
        .iter()
        .map(|(f, _)| format!("{f:?}"))
        .collect();
    let right_feats: BTreeSet<String> = right
        .inspect_features()
        .iter()
        .map(|(f, _)| format!("{f:?}"))
        .collect();
    let added_features = right_feats.difference(&left_feats).cloned().collect();
    let removed_features = left_feats.difference(&right_feats).cloned().collect();

    SceneDiffDto {
        left_name: left_name.to_owned(),
        right_name: right_name.to_owned(),
        identical_geometry_hash,
        left_hash,
        right_hash,
        difference_count: diffs.len(),
        differences: diffs,
        added_features,
        removed_features,
    }
}

fn push_if_diff<T: PartialEq + ToString>(
    diffs: &mut Vec<DiffEntryDto>,
    path: &str,
    left: T,
    right: T,
) {
    if left != right {
        diffs.push(DiffEntryDto {
            path: path.into(),
            left: left.to_string(),
            right: right.to_string(),
        });
    }
}
