use baozi_core::{Primitive, Scene, TopologyKind};

use super::simplify::{self, Mesh, ReductionMode, SimplifyMesh};
use super::vertex_map::reserved;
use crate::util::topology::checkpoint;
use crate::{PassContext, PostProcessError, PostProcessPass};

const PASS: &str = "lod_chain";

/// Settings for one level below LOD0.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct LodLevelSpec {
    /// Fraction of each primitive's LOD0 triangle count to keep, rounded up. A collapse may
    /// remove two triangles and undershoot by one. Ratios must be in `(0, 1)` and strictly
    /// decrease across levels.
    pub target_ratio: f32,
    /// Optional finite, nonnegative limit on cumulative geometric error relative to LOD0,
    /// in mesh-local length units. See [`LodEntry::geometric_error`].
    pub max_error: Option<f32>,
    /// Keeps the open borders present at the start of this level in place.
    pub lock_borders: bool,
}

impl LodLevelSpec {
    /// Creates a level with the given triangle ratio and locked open borders.
    pub const fn new(target_ratio: f32) -> Self {
        Self {
            target_ratio,
            max_error: None,
            lock_borders: true,
        }
    }

    /// Sets the `target_ratio` setting.
    #[must_use]
    pub const fn with_target_ratio(mut self, value: f32) -> Self {
        self.target_ratio = value;
        self
    }

    /// Sets the `max_error` setting.
    #[must_use]
    pub const fn with_max_error(mut self, value: Option<f32>) -> Self {
        self.max_error = value;
        self
    }

    /// Sets `lock_borders`.
    #[must_use]
    pub const fn with_lock_borders(mut self, value: bool) -> Self {
        self.lock_borders = value;
        self
    }

    fn simplify_options(self) -> SimplifyMesh {
        SimplifyMesh::default()
            .with_target_ratio(self.target_ratio)
            .with_target_triangles(None)
            .with_max_error(self.max_error)
            .with_lock_borders(self.lock_borders)
            .with_preserve_seams(true)
    }
}

/// A standalone scene at one level of detail.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct LodEntry {
    /// Scene snapshot with the original mesh, material, skin, and node IDs.
    pub scene: Scene,
    /// Fraction of LOD0 triangles remaining, or `1.0` for LOD0 even without triangles.
    /// Counts mesh definitions once, includes implied strip, fan, and polygon triangles,
    /// and excludes points and lines.
    pub achieved_ratio: f32,
    /// Cumulative upper bound on the mesh-local distance from a referenced LOD0 vertex to
    /// its surviving representative. Takes the maximum across all primitives, before instance
    /// transforms and deformation. An uncapped distance outside the finite `f32` range is
    /// reported as infinity.
    pub geometric_error: f32,
}

impl LodEntry {
    /// Creates an LOD snapshot with its measured ratio and error.
    pub const fn new(scene: Scene, achieved_ratio: f32, geometric_error: f32) -> Self {
        Self {
            scene,
            achieved_ratio,
            geometric_error,
        }
    }
}

/// Builds progressively coarser scene snapshots using [`SimplifyMesh`]'s endpoint QEM.
///
/// The first entry is a copy of `scene` with zero error. Only eligible indexed triangle lists
/// are simplified. Materials, authored seams, joint/weight discontinuities and unsupported
/// geometry are preserved. Targets are relative to LOD0, and each level continues folding the
/// same vertex clusters, so the error bound measures cumulative displacement from LOD0.
///
/// Each returned level has fewer triangles than its predecessor. Partial reductions are emitted
/// with `lod_chain.target_unreached`. A level with no reduction ends the chain with
/// `lod_chain.no_reduction`, which also covers ties after rounding triangle targets. If the
/// preceding level already exceeds a new error limit, `lod_chain.error_limit` ends the chain.
///
/// # Errors
///
/// Returns an error for invalid settings or scene data, allocation failure, or cancellation.
pub fn build_lod_chain(
    scene: &Scene,
    levels: &[LodLevelSpec],
    context: &mut PassContext<'_>,
) -> Result<Vec<LodEntry>, PostProcessError> {
    let mut entries = reduced_levels(scene, levels, context)?;
    add_lod0(&mut entries, scene.clone())?;
    context.check_cancelled()?;
    Ok(entries)
}

/// Builds the LOD chain, moving the supplied scene into LOD0 without cloning its payloads.
pub fn into_lod_chain(
    scene: Scene,
    levels: &[LodLevelSpec],
    context: &mut PassContext<'_>,
) -> Result<Vec<LodEntry>, PostProcessError> {
    let mut entries = reduced_levels(&scene, levels, context)?;
    add_lod0(&mut entries, scene)?;
    Ok(entries)
}

fn add_lod0(entries: &mut Vec<LodEntry>, scene: Scene) -> Result<(), PostProcessError> {
    entries.try_reserve(1)?;
    entries.insert(
        0,
        LodEntry {
            scene,
            achieved_ratio: 1.0,
            geometric_error: 0.0,
        },
    );
    Ok(())
}

fn reduced_levels(
    scene: &Scene,
    levels: &[LodLevelSpec],
    context: &mut PassContext<'_>,
) -> Result<Vec<LodEntry>, PostProcessError> {
    context.check_cancelled()?;
    let mut previous_ratio = 1.0;
    for (index, spec) in levels.iter().enumerate() {
        checkpoint(Some(context), index)?;
        spec.simplify_options()
            .validate(scene)
            .map_err(|error| PostProcessError::invalid(format!("LOD{}: {error}", index + 1)))?;
        if spec.target_ratio >= previous_ratio {
            return Err(PostProcessError::invalid(format!(
                "LOD{} target_ratio must be lower than the preceding level's ratio",
                index + 1
            )));
        }
        previous_ratio = spec.target_ratio;
    }
    scene.validate()?;
    context.check_cancelled()?;
    let mut entries: Vec<LodEntry> = Vec::new();
    let Some(first) = levels.first() else {
        context.check_cancelled()?;
        return Ok(entries);
    };
    let mode = ReductionMode::Chain {
        mixed_borders: levels
            .iter()
            .any(|spec| spec.lock_borders != first.lock_borders),
    };
    let mut lod0_triangles = 0usize;
    let mut reductions = reserved(scene.meshes.len())?;
    for (index, mesh) in scene.meshes.iter().enumerate() {
        checkpoint(Some(context), index)?;
        let mut states = reserved(mesh.primitives.len())?;
        for (index, primitive) in mesh.primitives.iter().enumerate() {
            checkpoint(Some(context), index)?;
            lod0_triangles = lod0_triangles
                .checked_add(triangle_count(primitive))
                .ok_or_else(|| PostProcessError::invalid("LOD0 triangle count overflow"))?;
            states.push(Reduction::default());
        }
        reductions.push(states);
    }

    let mut previous_count = lod0_triangles;
    for (index, spec) in levels.iter().enumerate() {
        context.check_cancelled()?;
        let level = index + 1;
        let previous_error = entries.last().map_or(0.0, |entry| entry.geometric_error);
        if let Some(limit) = spec.max_error
            && previous_error > limit
        {
            context.warn_with_code(
                PASS,
                "lod_chain.error_limit",
                format!("LOD{level} error limit {limit} is below the preceding level's cumulative error {previous_error}"),
            );
            break;
        }
        let stats = reduce_level(
            scene,
            &mut reductions,
            spec.simplify_options(),
            mode,
            context,
        )?;
        if stats.triangles == previous_count {
            let reason = if stats.missed == 0 {
                "the preceding level already meets every rounded target"
            } else {
                "the current constraints prevented further collapses"
            };
            context.warn_with_code(
                PASS,
                "lod_chain.no_reduction",
                format!("LOD{level} stopped at {previous_count} triangles (sum of primitive targets: {}). {reason}", stats.target),
            );
            break;
        }
        if stats.missed != 0 {
            context.warn_with_code(
                PASS,
                "lod_chain.target_unreached",
                format!("LOD{level} has {} triangles (sum of primitive targets: {}). {} primitives stopped above their targets", stats.triangles, stats.target, stats.missed),
            );
        }
        let previous_scene = entries.last().map_or(scene, |entry| &entry.scene);
        let snapshot = snapshot(scene, previous_scene, &reductions, context)?;
        entries.try_reserve(1)?;
        entries.push(LodEntry {
            scene: snapshot,
            achieved_ratio: (stats.triangles as f64 / lod0_triangles as f64) as f32,
            geometric_error: round_error_up(stats.error),
        });
        previous_count = stats.triangles;
    }
    context.check_cancelled()?;
    Ok(entries)
}

#[derive(Default)]
struct Reduction<'a> {
    started: bool,
    mesh: Option<Mesh<'a>>,
}

#[derive(Default)]
struct LevelStats {
    triangles: usize,
    target: usize,
    missed: usize,
    error: f64,
}

fn reduce_level<'a>(
    source: &'a Scene,
    reductions: &mut [Vec<Reduction<'a>>],
    options: SimplifyMesh,
    mode: ReductionMode,
    context: &mut PassContext<'_>,
) -> Result<LevelStats, PostProcessError> {
    let mut stats = LevelStats::default();
    for (mesh_index, (mesh, states)) in source.meshes.iter().zip(reductions).enumerate() {
        context.check_cancelled()?;
        let mut needs_features = false;
        for (index, (primitive, state)) in mesh.primitives.iter().zip(states.iter()).enumerate() {
            checkpoint(Some(context), index)?;
            if !state.started && options.needs_reduction(primitive) {
                needs_features = true;
                break;
            }
        }
        let coincident = if needs_features {
            options.coincident_positions(mesh, context)?
        } else {
            None
        };
        let has_morphs = !mesh.morph_targets.is_empty();
        for (index, (primitive, state)) in mesh.primitives.iter().zip(states).enumerate() {
            checkpoint(Some(context), index)?;
            let original = triangle_count(primitive);
            let target = options.target(original);
            if !state.started && target < original {
                state.started = true;
                match options.begin(primitive, has_morphs, coincident.as_ref(), mode, context)? {
                    Ok(reduction) => state.mesh = reduction,
                    Err(skipped) => context.warn_with_code(
                        PASS,
                        "lod_chain.skipped_primitive",
                        format!("mesh {mesh_index} primitive {index}: {}", skipped.message),
                    ),
                }
            }
            let remaining = if let Some(reduction) = &mut state.mesh {
                reduction.reduce(target, &options, context)?;
                stats.error = stats.error.max(reduction.geometric_error());
                reduction.face_count()
            } else {
                original
            };
            stats.triangles += remaining;
            stats.target += target;
            stats.missed += usize::from(remaining > target);
        }
    }
    Ok(stats)
}

fn snapshot(
    source: &Scene,
    previous: &Scene,
    reductions: &[Vec<Reduction<'_>>],
    context: &PassContext<'_>,
) -> Result<Scene, PostProcessError> {
    context.check_cancelled()?;
    let mut snapshot = Scene {
        name: previous.name.clone(),
        space: previous.space,
        roots: previous.roots.clone(),
        nodes: previous.nodes.clone(),
        meshes: reserved(previous.meshes.len())?,
        mesh_instances: previous.mesh_instances.clone(),
        materials: previous.materials.clone(),
        material_variants: previous.material_variants.clone(),
        images: previous.images.clone(),
        samplers: previous.samplers.clone(),
        textures: previous.textures.clone(),
        skins: previous.skins.clone(),
        cameras: previous.cameras.clone(),
        lights: previous.lights.clone(),
        animations: previous.animations.clone(),
        metadata: previous.metadata.clone(),
        vrm: previous.vrm.clone(),
        collision_filter_pairs: previous.collision_filter_pairs.clone(),
    };
    for ((source, mesh), states) in source.meshes.iter().zip(&previous.meshes).zip(reductions) {
        context.check_cancelled()?;
        let mut output = baozi_core::LogicalMesh::new(reserved(mesh.primitives.len())?);
        output.name.clone_from(&mesh.name);
        output.morph_targets.clone_from(&mesh.morph_targets);
        output
            .default_morph_weights
            .clone_from(&mesh.default_morph_weights);
        output.metadata.clone_from(&mesh.metadata);
        output.source_index = mesh.source_index;
        for (index, state) in states.iter().enumerate() {
            checkpoint(Some(context), index)?;
            let primitive = if let Some(reduction) = &state.mesh
                && reduction.face_count() < mesh.primitives[index].face_count()
            {
                simplify::rebuild(&source.primitives[index], reduction, context)?
            } else {
                mesh.primitives[index].clone()
            };
            output.primitives.push(primitive);
        }
        snapshot.meshes.push(output);
    }
    snapshot.validate()?;
    Ok(snapshot)
}

fn triangle_count(primitive: &Primitive) -> usize {
    match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            primitive.face_count()
        }
        TopologyKind::Polygons => primitive.corner_count() - 2 * primitive.face_count(),
        _ => 0,
    }
}

fn round_error_up(error: f64) -> f32 {
    let rounded = error as f32;
    if f64::from(rounded) < error {
        rounded.next_up()
    } else {
        rounded
    }
}
