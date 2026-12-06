use baozi_core::{Aabb, LogicalMesh, Primitive, Scene, TopologyKind};

use super::{ordered, topology::list_topology, vertex_map::reserved};
use crate::util::{
    remap::{Rows, VertexMap, VertexOrder},
    topology::{checkpoint, validate_topology},
};
use crate::{PassContext, PostProcessDiagnosticSubject, PostProcessError, PostProcessPass};

mod features;
mod mesh;
mod qem;

pub(super) use features::CoincidentPositions;
pub(super) use mesh::Mesh;
use mesh::Unsupported;

#[derive(Clone, Copy)]
pub(super) enum ReductionMode {
    Single,
    Chain { mixed_borders: bool },
}

pub(super) struct Skipped {
    pub(super) code: &'static str,
    pub(super) message: &'static str,
}

type ReductionStart<'a> = Result<Option<Mesh<'a>>, Skipped>;

/// Simplifies triangle lists with quadric error metrics in mesh-local space.
///
/// Each collapse chooses an existing endpoint and keeps the bounds of referenced positions.
/// Surviving faces keep their authored attribute domains and face rows. With seam preservation,
/// corners that move to the receiving endpoint use that chart's authored shading, UV, and color
/// rows. Custom corner rows follow the surviving face. Edges with differing joint or weight rows
/// are always protected.
///
/// Non-manifold, inconsistently wound, degenerate, and morphed triangle lists are skipped with a
/// diagnostic. Topology and feature constraints can stop simplification above the target.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SimplifyMesh {
    /// Fraction of each primitive's triangles to keep, rounded up. Must be in `(0, 1]`.
    pub target_ratio: f32,
    /// Optional triangle target for each primitive, overriding `target_ratio`. A collapse may
    /// remove two faces, so the result can fall below this target by one triangle.
    pub target_triangles: Option<usize>,
    /// Optional maximum distance in mesh-local length units. A conservative cumulative bound
    /// limits how far any original referenced vertex may end up from its surviving endpoint.
    /// Must be finite and nonnegative.
    pub max_error: Option<f32>,
    /// Keeps open boundary vertices and edges in place.
    pub lock_borders: bool,
    /// Keeps authored shading, UV, and color seams and exact coincidences among referenced
    /// vertices on separate draws or charts, including material boundaries within a logical mesh.
    pub preserve_seams: bool,
}

/// Outcomes and triangle counts from a simplification pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SimplifyMeshStats {
    /// Primitives reduced to or below their target.
    pub primitives_simplified: usize,
    /// Primitives reduced but still above their target.
    pub primitives_partial: usize,
    /// Unsupported primitives and primitives left above their target without any reduction.
    pub primitives_skipped: usize,
    /// Eligible primitives that already met their target.
    pub primitives_unchanged: usize,
    /// Input triangles, including those in triangle strips and fans.
    pub triangles_before: usize,
    /// Output triangles, including those in triangle strips and fans.
    pub triangles_after: usize,
}

impl SimplifyMeshStats {
    fn add(&mut self, other: Self) {
        self.primitives_simplified += other.primitives_simplified;
        self.primitives_partial += other.primitives_partial;
        self.primitives_skipped += other.primitives_skipped;
        self.primitives_unchanged += other.primitives_unchanged;
        self.triangles_before += other.triangles_before;
        self.triangles_after += other.triangles_after;
    }
}

#[derive(Default)]
struct PrimitiveEdit {
    replacement: Option<Primitive>,
    stats: SimplifyMeshStats,
}

#[derive(Default)]
struct MeshEdit {
    replacements: Vec<(usize, Primitive)>,
    stats: SimplifyMeshStats,
}

impl Default for SimplifyMesh {
    fn default() -> Self {
        Self::new(0.5)
    }
}

impl PostProcessPass for SimplifyMesh {
    fn name(&self) -> &'static str {
        "simplify_mesh"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if !(0.0 < self.target_ratio && self.target_ratio <= 1.0) {
            return Err(PostProcessError::invalid(
                "simplify target_ratio must be finite and in (0, 1]",
            ));
        }
        if self
            .max_error
            .is_some_and(|error| !error.is_finite() || error < 0.0)
        {
            return Err(PostProcessError::invalid(
                "simplify max_error must be finite and nonnegative",
            ));
        }
        Ok(())
    }

    fn run(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, context).map(|_| ())
    }
}

impl SimplifyMesh {
    /// Simplifies eligible primitives and returns their outcomes independently of diagnostics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        context: &mut PassContext<'_>,
    ) -> Result<SimplifyMeshStats, PostProcessError> {
        context.check_cancelled()?;
        self.validate(scene)?;
        let mut stats = SimplifyMeshStats::default();
        let workers =
            ordered::mesh_workers(context, &scene.meshes, |primitive| self.cost(primitive));
        if workers > 1 {
            ordered::for_each(
                scene.meshes.iter_mut(),
                context,
                workers,
                |mesh_index, mesh, context, edit: &mut MeshEdit| {
                    context.check_cancelled()?;
                    let coincident = self.coincident_positions(mesh, context)?;
                    let has_morphs = !mesh.morph_targets.is_empty();
                    for (primitive_index, primitive) in mesh.primitives.iter().enumerate() {
                        let mut primitive_edit = PrimitiveEdit::default();
                        self.simplify_primitive(
                            primitive,
                            has_morphs,
                            coincident.as_ref(),
                            (mesh_index, primitive_index),
                            context,
                            &mut primitive_edit,
                        )?;
                        edit.stats.add(primitive_edit.stats);
                        if let Some(replacement) = primitive_edit.replacement {
                            edit.replacements.try_reserve(1)?;
                            edit.replacements.push((primitive_index, replacement));
                        }
                    }
                    Ok(())
                },
                |mesh, edit| {
                    stats.add(edit.stats);
                    for (index, primitive) in edit.replacements {
                        mesh.primitives[index] = primitive;
                    }
                },
            )?;
        } else {
            for (mesh_index, mesh) in scene.meshes.iter_mut().enumerate() {
                context.check_cancelled()?;
                let coincident = self.coincident_positions(mesh, context)?;
                let has_morphs = !mesh.morph_targets.is_empty();
                let workers =
                    ordered::workers(
                        context,
                        mesh.primitives.iter().map(|primitive| {
                            if has_morphs { 0 } else { self.cost(primitive) }
                        }),
                    );
                ordered::for_each(
                    mesh.primitives.iter_mut(),
                    context,
                    workers,
                    |primitive_index, primitive, context, edit| {
                        self.simplify_primitive(
                            primitive,
                            has_morphs,
                            coincident.as_ref(),
                            (mesh_index, primitive_index),
                            context,
                            edit,
                        )
                    },
                    |primitive, edit| {
                        stats.add(edit.stats);
                        ordered::replace(primitive, edit.replacement);
                    },
                )?;
            }
        }
        context.check_cancelled()?;
        Ok(stats)
    }

    /// Creates a pass with the given target ratio and locked borders and seams.
    pub const fn new(target_ratio: f32) -> Self {
        Self {
            target_ratio,
            target_triangles: None,
            max_error: None,
            lock_borders: true,
            preserve_seams: true,
        }
    }

    /// Sets the `target_ratio` setting.
    #[must_use]
    pub const fn with_target_ratio(mut self, value: f32) -> Self {
        self.target_ratio = value;
        self
    }

    /// Sets the `target_triangles` setting.
    #[must_use]
    pub const fn with_target_triangles(mut self, value: Option<usize>) -> Self {
        self.target_triangles = value;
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

    /// Sets `preserve_seams`.
    #[must_use]
    pub const fn with_preserve_seams(mut self, value: bool) -> Self {
        self.preserve_seams = value;
        self
    }

    pub(super) fn needs_reduction(&self, primitive: &Primitive) -> bool {
        primitive.topology == TopologyKind::Triangles
            && primitive.indices.is_some()
            && primitive.morph_deltas.is_empty()
            && self.target(primitive.face_count()) < primitive.face_count()
    }

    fn cost(&self, primitive: &Primitive) -> usize {
        if self.needs_reduction(primitive) {
            ordered::rows(primitive)
        } else {
            0
        }
    }

    pub(super) fn coincident_positions(
        &self,
        mesh: &LogicalMesh,
        context: &PassContext<'_>,
    ) -> Result<Option<CoincidentPositions>, PostProcessError> {
        if !self.preserve_seams || !mesh.morph_targets.is_empty() {
            return Ok(None);
        }
        let mut needs_features = false;
        for (index, primitive) in mesh.primitives.iter().enumerate() {
            checkpoint(Some(context), index)?;
            needs_features |= self.needs_reduction(primitive);
        }
        // All draws must see the same original positions, including draws left unchanged.
        needs_features
            .then(|| CoincidentPositions::collect(&mesh.primitives, context))
            .transpose()
    }

    fn simplify_primitive(
        &self,
        primitive: &Primitive,
        has_morphs: bool,
        coincident: Option<&CoincidentPositions>,
        (mesh, index): (usize, usize),
        context: &mut PassContext<'_>,
        edit: &mut PrimitiveEdit,
    ) -> Result<(), PostProcessError> {
        context.check_cancelled()?;
        let original = if list_topology(primitive.topology) == TopologyKind::Triangles {
            primitive.face_count()
        } else {
            0
        };
        edit.stats.triangles_before = original;
        edit.stats.triangles_after = original;
        let subject = PostProcessDiagnosticSubject::Primitive {
            mesh,
            primitive: index,
        };
        let mut reduction = match self.begin(
            primitive,
            has_morphs,
            coincident,
            ReductionMode::Single,
            context,
        )? {
            Ok(Some(reduction)) => reduction,
            Ok(None) => {
                edit.stats.primitives_unchanged = 1;
                return Ok(());
            }
            Err(skipped) => {
                context.warn_with_subject(
                    self.name(),
                    skipped.code,
                    subject,
                    format!("mesh {mesh} primitive {index}: {}", skipped.message),
                );
                edit.stats.primitives_skipped = 1;
                return Ok(());
            }
        };
        let target = self.target(original);
        reduction.reduce(target, self, context)?;
        let remaining = reduction.face_count();
        edit.stats.triangles_after = remaining;
        if remaining < original {
            edit.replacement = Some(rebuild(primitive, &reduction, context)?);
        }
        if remaining > target {
            context.warn_with_subject(
                self.name(),
                "simplify_mesh.target_unreached",
                subject,
                format!("mesh {mesh} primitive {index}: stopped at {remaining} triangles above the target of {target}"),
            );
            if edit.replacement.is_some() {
                edit.stats.primitives_partial = 1;
            } else {
                edit.stats.primitives_skipped = 1;
            }
        } else {
            edit.stats.primitives_simplified = 1;
        }
        Ok(())
    }

    pub(super) fn target(&self, faces: usize) -> usize {
        self.target_triangles
            .unwrap_or_else(|| (faces as f64 * f64::from(self.target_ratio)).ceil() as usize)
    }

    pub(super) fn begin<'a>(
        &self,
        primitive: &'a Primitive,
        has_morphs: bool,
        coincident: Option<&CoincidentPositions>,
        mode: ReductionMode,
        context: &PassContext<'_>,
    ) -> Result<ReductionStart<'a>, PostProcessError> {
        if primitive.topology != TopologyKind::Triangles {
            return Ok(Err(Skipped {
                code: "simplify_mesh.unsupported_topology",
                message: "simplification requires a triangle list",
            }));
        }
        if has_morphs || !primitive.morph_deltas.is_empty() {
            return Ok(Err(Skipped {
                code: "simplify_mesh.morph_targets",
                message: "skipped triangle simplification to preserve morph targets",
            }));
        }
        validate_topology(primitive, Some(context))?;
        let original = primitive.face_count();
        if original <= self.target(original) {
            return Ok(Ok(None));
        }
        if primitive.indices.is_none() {
            return Ok(Err(Skipped {
                code: "simplify_mesh.target_unreached",
                message: "unindexed triangles have no shared topology to collapse",
            }));
        }
        if u32::try_from(primitive.positions.len().saturating_sub(1)).is_err() {
            return Err(PostProcessError::invalid(
                "simplify vertex index exceeds u32",
            ));
        }

        Ok(
            match Mesh::new(primitive, coincident, self, mode, context)? {
                Ok(mesh) => Ok(Some(mesh)),
                Err(Unsupported::NonManifold) => Err(Skipped {
                    code: "simplify_mesh.non_manifold",
                    message: "skipped non-manifold or inconsistently wound triangles",
                }),
                Err(Unsupported::Degenerate) => Err(Skipped {
                    code: "simplify_mesh.degenerate",
                    message: "skipped degenerate or numerically unstable triangles",
                }),
            },
        )
    }
}

pub(super) fn rebuild(
    source: &Primitive,
    mesh: &Mesh<'_>,
    context: &PassContext<'_>,
) -> Result<Primitive, PostProcessError> {
    let face_count = mesh.face_count();
    let corner_count = face_count * 3; // Only removes faces from the validated triangle list.
    let mut faces = reserved(face_count)?;
    let mut indices = reserved(corner_count)?;
    let mut order = VertexOrder::new(source.positions.len())?;
    let [min, max] = mesh.bounds();
    for (face, triangle) in mesh.faces().iter().enumerate() {
        checkpoint(Some(context), face)?;
        if let Some(triangle) = triangle {
            faces.push(face);
            for vertex in triangle.vertices {
                indices.push(order.index(vertex)?);
            }
        }
    }
    let mut output = VertexMap::Separate {
        vertices: order.vertices(),
        corners: Rows::TriangleCorners(&faces),
    }
    .remap_with_context(source, Rows::Mapped(&faces), Some(indices), Some(context))?;
    if let Some(corner_sources) = mesh.corner_sources() {
        features::remap_corner_features(source, &mut output, &faces, corner_sources, context)?;
    }
    output.bounds = source
        .bounds
        .and_then(|_| Aabb::try_from_f64_extrema(min, max));
    context.check_cancelled()?;
    Ok(output)
}
