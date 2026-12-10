//! Integer-pixel packing for mesh-local UV islands.

pub(super) mod budget;
pub(super) mod geometry;
pub(super) mod layout;
mod preflight;
mod writeback;

use baozi_core::Scene;

use self::budget::Work;
use crate::{PassContext, PostProcessError, PostProcessPass};

/// Which primitives share an atlas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UvPackScope {
    /// Share an atlas across matching materials and across linked material variants.
    /// Materials that a later deduplication pass could merge share an atlas.
    #[default]
    PerMaterial,
    /// Share one atlas across the scene's surface primitives.
    GlobalScene,
}

/// Where to write the packed coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UvPackDestination {
    /// Append at the common next UV index, failing if primitives disagree or the index is in use.
    #[default]
    AutoNewSet,
    /// Append at this explicit unbound UV index. It must be next on every participating primitive.
    NewSet(u32),
    /// Replace an existing unbound set. Frames with unknown UV provenance and affected morph
    /// directions are rejected. An affected MikkTSpace frame and its bitangents are cleared only
    /// when normals are available and no material needs the authored frame. To regenerate it,
    /// run tangent generation for this set after packing (and triangulation, if needed).
    Replace(u32),
}

/// How to size islands relative to one another before fitting them into an atlas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum UvTexelDensity {
    /// Equalize the ratio of UV area to static mesh-local surface area across islands.
    /// Placements of a mesh reuse the same UVs. Non-uniformly scaled placements produce a warning.
    #[default]
    NormalizeMeshLocalArea,
    /// Keep the relative sizes of the authored islands.
    PreserveRelative,
}

/// Bounds on temporary storage and work performed by [`PackUvs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct UvPackLimits {
    /// Maximum total UV islands across the scene.
    pub max_islands: usize,
    /// Maximum simultaneous free rectangles in one packing attempt.
    pub max_free_rects: usize,
    /// Maximum work units for comparisons, traversal, and geometry checks across the pass.
    pub max_comparisons: usize,
    /// Maximum layout attempts per atlas, including alternate ordering at a previously tried scale.
    pub max_search_steps: usize,
    /// Maximum temporary bytes, including staged UV streams and atlas layouts.
    pub max_scratch_bytes: usize,
}

impl Default for UvPackLimits {
    fn default() -> Self {
        Self {
            max_islands: 100_000,
            max_free_rects: 65_536,
            max_comparisons: 50_000_000,
            max_search_steps: 32,
            max_scratch_bytes: 128 * 1024 * 1024,
        }
    }
}

macro_rules! builders {
    ($($(#[$doc:meta])* $setter:ident($field:ident: $ty:ty);)*) => {
        $(
            $(#[$doc])*
            #[must_use]
            pub const fn $setter(mut self, value: $ty) -> Self {
                self.$field = value;
                self
            }
        )*
    };
}

impl UvPackLimits {
    builders! {
        /// Sets the scene-wide island limit.
        with_max_islands(max_islands: usize);
        /// Sets the per-attempt free rectangle limit.
        with_max_free_rects(max_free_rects: usize);
        /// Sets the scene-wide work limit.
        with_max_comparisons(max_comparisons: usize);
        /// Sets the per-atlas scale probe limit.
        with_max_search_steps(max_search_steps: usize);
        /// Sets the temporary storage limit in bytes.
        with_max_scratch_bytes(max_scratch_bytes: usize);
    }
}

/// Packs surface UV islands using deterministic MaxRects best-short-side fit.
///
/// By default, reads UV0 and appends an unbound channel, with two pixels of padding on each
/// side of each island at 1024 pixels. Islands are grouped by effective material and sized by
/// mesh-local area. A proper 90-degree rotation is allowed. Point and line primitives are skipped.
/// Packing preserves topology and every non-target UV stream. A vertex-domain output becomes
/// corner-domain when a vertex needs distinct island transforms. A surface whose UV triangles
/// have zero area or overlap within an island is rejected, including face-constant UV channels.
/// If distinct islands require the same strip or fan corner, triangulate before packing.
/// On failure or cancellation, no scene edits are committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct PackUvs {
    /// Zero-based source UV set.
    pub source_set: u32,
    /// Destination policy.
    pub destination: UvPackDestination,
    /// Per-island padding on each side, in pixels.
    pub padding_px: u32,
    /// Width and height of the integer-pixel atlas.
    pub target_resolution: u32,
    /// Which primitives share an atlas.
    pub scope: UvPackScope,
    /// How authored island sizes are adjusted.
    pub texel_density: UvTexelDensity,
    /// Whether to consider a 90-degree rotation when placing an island.
    pub allow_rotation: bool,
    /// Limits on packing work and memory.
    pub limits: UvPackLimits,
}

impl Default for PackUvs {
    fn default() -> Self {
        Self {
            source_set: 0,
            destination: UvPackDestination::default(),
            padding_px: 2,
            target_resolution: 1024,
            scope: UvPackScope::default(),
            texel_density: UvTexelDensity::default(),
            allow_rotation: true,
            limits: UvPackLimits::default(),
        }
    }
}

impl PackUvs {
    /// Version of the packing algorithm, for callers' cache keys.
    pub const ALGORITHM_VERSION: u32 = 1;

    builders! {
        /// Sets the source UV set.
        with_source_set(source_set: u32);
        /// Sets the destination policy.
        with_destination(destination: UvPackDestination);
        /// Sets the per-side padding in pixels.
        with_padding_px(padding_px: u32);
        /// Sets the square atlas resolution in pixels.
        with_target_resolution(target_resolution: u32);
        /// Sets which primitives share an atlas.
        with_scope(scope: UvPackScope);
        /// Sets the relative sizing policy.
        with_texel_density(texel_density: UvTexelDensity);
        /// Controls 90-degree rotation during placement.
        with_allow_rotation(allow_rotation: bool);
        /// Sets the work and memory limits.
        with_limits(limits: UvPackLimits);
    }
}

impl PostProcessPass for PackUvs {
    fn name(&self) -> &'static str {
        "pack_uvs"
    }

    fn validate(&self, _scene: &Scene) -> Result<(), PostProcessError> {
        if self.target_resolution == 0
            || u64::from(self.padding_px) * 2 >= self.target_resolution.into()
        {
            return Err(PostProcessError::invalid(
                "UV packing configuration requires 0 <= 2 * padding_px < target_resolution",
            ));
        }
        if [
            self.limits.max_islands,
            self.limits.max_free_rects,
            self.limits.max_comparisons,
            self.limits.max_search_steps,
            self.limits.max_scratch_bytes,
        ]
        .contains(&0)
        {
            return Err(PostProcessError::invalid(
                "UV packing configuration requires nonzero limits",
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
        let nonuniform = self.pack(scene, context)?;
        if nonuniform {
            context.warn_with_code(self.name(), "pack_uvs.nonuniform_instance_scale",
                "UV density uses mesh-local area. Non-uniform instance scaling changes world-space density.");
        }
        Ok(())
    }
}

impl PackUvs {
    fn pack(&self, scene: &mut Scene, context: &PassContext<'_>) -> Result<bool, PostProcessError> {
        let work = Work::new(self.limits, context);
        let Some(plan) = preflight::plan(scene, *self, &work)? else {
            return Ok(false);
        };
        let nonuniform = self.texel_density == UvTexelDensity::NormalizeMeshLocalArea
            && preflight::has_nonuniform_placement(scene, &plan.jobs, &work)?;
        let mut islands = work.buffer();
        let mut geometry = work.buffer();
        for job in &*plan.jobs {
            work.tick(1)?;
            let primitive = &scene.meshes[job.mesh].primitives[job.primitive];
            geometry.push(geometry::extract(
                primitive,
                job.group,
                *self,
                &mut islands,
                &work,
            )?)?;
        }
        context.report_subprogress(self.name(), 0.3)?;
        let placements = layout::pack(&islands, *self, &work)?;
        context.report_subprogress(self.name(), 0.8)?;
        let mut edits = work.buffer();
        for (job, geometry) in plan.jobs.iter().zip(&*geometry) {
            work.tick(1)?;
            let primitive = &scene.meshes[job.mesh].primitives[job.primitive];
            edits.push(writeback::stage(
                primitive,
                *self,
                plan.destination,
                geometry,
                &islands,
                &placements,
                &work,
            )?)?;
        }
        context.report_subprogress(self.name(), 0.99)?;
        for (job, edit) in plan.jobs.iter().zip(edits.into_vec()) {
            edit.apply(
                &mut scene.meshes[job.mesh].primitives[job.primitive],
                plan.destination,
                job.clear_frame,
            );
        }
        Ok(nonuniform)
    }
}
