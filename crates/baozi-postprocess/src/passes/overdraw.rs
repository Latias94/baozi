use std::ops::Range;

use baozi_core::{Material, MaterialId, Primitive, Scene, TopologyKind};

use super::{
    cache_opt::{CACHE_SIZE, cache_misses},
    normals::{PositionFrame, dot, max_abs, sub},
    space::invert_cross_sign,
    vertex_map::{filled, reserved},
};
use crate::{
    PassContext, PostProcessError, PostProcessPass,
    util::{
        references::needs_draw_sorting,
        remap::Rows,
        topology::{checkpoint, replace_faces, validate_topology},
    },
};

const SORT_KEY_RADIUS: usize = 1023;

/// Reorders opaque triangle clusters to favor early depth rejection.
///
/// Run this after vertex cache optimization. Blended and transmissive material assignments,
/// including variants, retain their original draw order.
#[derive(Debug, Clone, Copy)]
pub struct OptimizeOverdraw {
    /// Maximum permitted ACMR as a multiple of the original draw's 16-entry LRU ACMR.
    /// Must be finite and at least `1.0`. Defaults to `1.05`.
    pub threshold: f32,
}

impl Default for OptimizeOverdraw {
    fn default() -> Self {
        Self { threshold: 1.05 }
    }
}

impl PostProcessPass for OptimizeOverdraw {
    fn name(&self) -> &'static str {
        "optimize_overdraw"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if !self.threshold.is_finite() || self.threshold < 1.0 {
            return Err(PostProcessError::invalid(
                "overdraw threshold must be finite and at least 1.0",
            ));
        }
        Ok(())
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        let invert_cross = invert_cross_sign(scene.space);
        for draw in scene
            .meshes
            .iter_mut()
            .flat_map(|mesh| &mut mesh.primitives)
        {
            context.check_cancelled()?;
            if draw.topology == TopologyKind::Triangles
                && !requires_draw_order(
                    draw,
                    &scene.materials,
                    scene.material_variants.len(),
                    context,
                )?
            {
                optimize(draw, invert_cross, f64::from(self.threshold), context)?;
            }
        }
        context.check_cancelled()
    }
}

fn requires_draw_order(
    draw: &Primitive,
    materials: &[Material],
    variant_count: usize,
    context: &PassContext<'_>,
) -> Result<bool, PostProcessError> {
    let material_needs_order = |id: MaterialId| {
        materials
            .get(id.index())
            .map(needs_draw_sorting)
            .ok_or_else(|| {
                PostProcessError::invalid(format!(
                    "primitive references out-of-bounds material {}",
                    id.0
                ))
            })
    };
    let mut ordered = draw
        .material
        .map(material_needs_order)
        .transpose()?
        .unwrap_or(false);
    for (index, &(variant, material)) in draw.material_variants.iter().enumerate() {
        checkpoint(Some(context), index)?;
        if variant.index() >= variant_count {
            return Err(PostProcessError::invalid(format!(
                "primitive references out-of-bounds material variant {}",
                variant.0
            )));
        }
        ordered |= material_needs_order(material)?;
    }
    Ok(ordered)
}

fn optimize(
    draw: &mut Primitive,
    invert_cross: bool,
    threshold: f64,
    context: &PassContext<'_>,
) -> Result<(), PostProcessError> {
    if draw.corner_count() == 0 {
        return validate_topology(draw, Some(context));
    }
    let frame = PositionFrame::from_triangles(draw, context)?;
    let face_count = draw.face_count();
    if face_count < 2 {
        return Ok(());
    }
    let hard = hard_clusters(draw, context)?;
    let soft = soft_clusters(draw, &hard, threshold, context)?;
    if soft.len() < 2 {
        return Ok(());
    }
    let mesh_centroid = mesh_centroid(draw, &frame, context)?;
    let baseline = draw
        .indices
        .as_deref()
        .map(|indices| {
            cache_misses(indices.iter().copied(), context).map(|misses| (indices, misses))
        })
        .transpose()?;

    // Try the finer partition first, then preserve more locality with the original boundaries.
    let fallback = (hard.len() > 1 && hard.len() < soft.len()).then_some(hard.as_slice());
    for starts in std::iter::once(soft.as_slice()).chain(fallback) {
        let Some(order) =
            sort_clusters(draw, starts, &frame, mesh_centroid, invert_cross, context)?
        else {
            continue;
        };
        let faces = order
            .iter()
            .flat_map(|&cluster| cluster_faces(starts, cluster, face_count));
        // Every implicit vertex is used once. Explicit indices can gain or lose cross-cluster hits.
        if let Some((indices, before)) = baseline {
            let reordered = faces
                .clone()
                .flat_map(|face| indices[3 * face..3 * face + 3].iter().copied());
            let after = cache_misses(reordered, context)?;
            // The denominator of ACMR is unchanged, so compare the measured miss counts directly.
            if (before as f64).mul_add(threshold, -(after as f64)) < 0.0 {
                continue;
            }
        }

        let mut source_faces = reserved(face_count)?;
        let mut source_corners = reserved(draw.corner_count())?;
        for (destination, face) in faces.enumerate() {
            checkpoint(Some(context), destination)?;
            source_faces.push(face);
            source_corners.extend(3 * face..3 * face + 3);
        }
        return replace_faces(
            draw,
            TopologyKind::Triangles,
            None,
            &source_corners,
            Rows::Mapped(&source_faces),
            Some(context),
        );
    }
    Ok(())
}

/// Local FIFO estimate for building clusters, as in meshoptimizer's overdraw pass.
#[derive(Default)]
struct ClusterCache {
    vertices: [usize; CACHE_SIZE],
    len: usize,
    next: usize,
}

impl ClusterCache {
    fn add_face(&mut self, draw: &Primitive, face: usize) -> usize {
        let mut misses = 0;
        for corner in 3 * face..3 * face + 3 {
            let vertex = draw.vertex_index(corner);
            if !self.vertices[..self.len].contains(&vertex) {
                misses += 1;
                self.vertices[self.next] = vertex;
                self.next = (self.next + 1) % CACHE_SIZE;
                self.len = (self.len + 1).min(CACHE_SIZE);
            }
        }
        misses
    }
}

fn cluster_faces(starts: &[usize], cluster: usize, face_count: usize) -> Range<usize> {
    starts[cluster]..starts.get(cluster + 1).copied().unwrap_or(face_count)
}

fn hard_clusters(
    draw: &Primitive,
    context: &PassContext<'_>,
) -> Result<Vec<usize>, PostProcessError> {
    let mut starts = Vec::new();
    let mut cache = ClusterCache::default();
    for face in 0..draw.face_count() {
        checkpoint(Some(context), face)?;
        let misses = cache.add_face(draw, face);
        if face == 0 || misses == 3 {
            starts.try_reserve(1)?;
            starts.push(face);
        }
    }
    Ok(starts)
}

fn soft_clusters(
    draw: &Primitive,
    hard: &[usize],
    threshold: f64,
    context: &PassContext<'_>,
) -> Result<Vec<usize>, PostProcessError> {
    let mut starts = reserved(hard.len())?;
    for (cluster, &first) in hard.iter().enumerate() {
        checkpoint(Some(context), cluster)?;
        starts.try_reserve(1)?;
        starts.push(first);
        let faces = cluster_faces(hard, cluster, draw.face_count());
        if faces.len() == 1 {
            continue;
        }
        let mut cache = ClusterCache::default();
        let mut misses = 0;
        for face in faces.clone() {
            checkpoint(Some(context), face)?;
            misses += cache.add_face(draw, face);
        }
        let local_limit = threshold * misses as f64 / faces.len() as f64;

        let mut cache = ClusterCache::default();
        let mut misses = 0;
        let mut begin = first;
        let mut previous_split = None;
        for face in faces {
            checkpoint(Some(context), face)?;
            misses += cache.add_face(draw, face);
            let end = face + 1;
            if misses as f64 <= local_limit * (end - begin) as f64 {
                // Keep the last complete segment with its tail, which may have poor cold-cache ACMR.
                if let Some(split) = previous_split.replace(end) {
                    starts.try_reserve(1)?;
                    starts.push(split);
                }
                begin = end;
                misses = 0;
                cache = ClusterCache::default();
            }
        }
    }
    Ok(starts)
}

fn mesh_centroid(
    draw: &Primitive,
    frame: &PositionFrame,
    context: &PassContext<'_>,
) -> Result<[f64; 3], PostProcessError> {
    let mut centroid = [0.0; 3];
    for corner in 0..draw.corner_count() {
        checkpoint(Some(context), corner)?;
        let point = frame.point(draw.positions.get_f64(draw.vertex_index(corner)));
        for (total, coordinate) in centroid.iter_mut().zip(point) {
            *total += coordinate;
        }
    }
    Ok(centroid.map(|coordinate| coordinate / draw.corner_count() as f64))
}

fn sort_clusters(
    draw: &Primitive,
    starts: &[usize],
    frame: &PositionFrame,
    mesh_centroid: [f64; 3],
    invert_cross: bool,
    context: &PassContext<'_>,
) -> Result<Option<Vec<usize>>, PostProcessError> {
    let mut scores = reserved(starts.len())?;
    // A small floor in normalized coordinates keeps nearly coplanar patches tied.
    let mut scale = 1.0e-9_f64;
    for cluster in 0..starts.len() {
        let faces = cluster_faces(starts, cluster, draw.face_count());
        let score = cluster_score(draw, faces, frame, mesh_centroid, invert_cross, context)?;
        scale = scale.max(score.abs());
        scores.push(score);
    }

    let key = |score: f64| {
        let radius = SORT_KEY_RADIUS as f64;
        (radius - (score / scale * radius).round()) as usize
    };
    let mut offsets = [0; 2 * SORT_KEY_RADIUS + 1];
    let mut previous = 0;
    let mut improves = false;
    for (cluster, &score) in scores.iter().enumerate() {
        checkpoint(Some(context), cluster)?;
        let key = key(score);
        improves |= key < previous;
        previous = key;
        offsets[key] += 1;
    }
    if !improves {
        return Ok(None);
    }

    // Stable counting sort preserves face order within a cluster and source order for ties.
    let mut offset = 0;
    for count in &mut offsets {
        let size = *count;
        *count = offset;
        offset += size;
    }
    let mut order = filled(scores.len(), 0)?;
    for (cluster, score) in scores.into_iter().enumerate() {
        checkpoint(Some(context), cluster)?;
        let output = &mut offsets[key(score)];
        order[*output] = cluster;
        *output += 1;
    }
    Ok(Some(order))
}

fn cluster_score(
    draw: &Primitive,
    faces: Range<usize>,
    frame: &PositionFrame,
    mesh_centroid: [f64; 3],
    invert_cross: bool,
    context: &PassContext<'_>,
) -> Result<f64, PostProcessError> {
    let mut area = 0.0;
    let mut centroid = [0.0; 3];
    let mut normal = [0.0; 3];
    for face in faces {
        checkpoint(Some(context), face)?;
        let face_normal = frame.face_area(draw, face, invert_cross);
        let scale = max_abs(face_normal);
        if scale == 0.0 {
            continue;
        }
        let scaled = face_normal.map(|value| value / scale);
        let weight = scale * dot(scaled, scaled).sqrt();
        area += weight;
        for corner in 3 * face..3 * face + 3 {
            let point = frame.point(draw.positions.get_f64(draw.vertex_index(corner)));
            for (total, coordinate) in centroid.iter_mut().zip(point) {
                *total += coordinate * (weight / 3.0);
            }
        }
        for (total, component) in normal.iter_mut().zip(face_normal) {
            *total += component;
        }
    }
    if area == 0.0 {
        return Ok(0.0);
    }
    // Area weighting favors large surfaces. Opposing normals reduce the cluster's priority.
    let centroid = centroid.map(|coordinate| coordinate / area);
    let normal = normal.map(|component| component / area);
    Ok(dot(sub(centroid, mesh_centroid), normal))
}
