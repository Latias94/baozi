//! Pure CPU planning and checked narrowing. Source tuple ordinals are never welded.

use crate::deformation::{DrawFrames, frames_for_draw};
use crate::material::CompiledMaterial;
use crate::{Control, Error, Result, add, cap, f32_at, mul, u32_at, vec_with_capacity};
use baozi::{MaterialAssignment, TopologyKind};
use baozi_asset_consumer::{ApplicationAsset, DrawBuffer, EvaluatedAsset, MorphStream};
use std::{mem::size_of, ops::Range};

pub const VERTEX_STRIDE: u64 = 64;
const ALPHA_MIN_OFFSET: usize = 12;
const ALPHA_MAX_OFFSET: usize = 28;
pub const SOURCE_NORMAL: u32 = 1;
pub const SOURCE_TANGENT: u32 = 2;
pub const SOURCE_COLOR: u32 = 4;
pub const WORLD_TANGENT: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScalarError {
    NonFinite,
    Overflow,
    Underflow,
    SubnormalUnsupported,
    PrecisionExceeded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScalarLocation {
    pub instance: usize,
    pub draw: usize,
    pub vertex: usize,
    pub stream: &'static str,
    pub lane: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Tolerance {
    pub absolute: f64,
    pub relative: f64,
}

impl Tolerance {
    pub const POSITION: Self = Self {
        absolute: 1e-6,
        relative: 1e-6,
    };
    pub const ATTRIBUTE: Self = Self {
        absolute: 1.0 / 1_048_576.0,
        relative: 1.0 / 1_048_576.0,
    };
    fn validate(self) -> Result<()> {
        if [self.absolute, self.relative]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.0)
        {
            Err(Error::InvalidLimit(
                "scalar tolerances must be finite and nonnegative",
            ))
        } else {
            Ok(())
        }
    }
}

pub fn narrow(x: f64, tolerance: Tolerance, location: ScalarLocation) -> Result<f32> {
    tolerance.validate()?;
    let failure = |kind| Error::Scalar { location, kind };
    if !x.is_finite() {
        return Err(failure(ScalarError::NonFinite));
    }
    let y = x as f32;
    if !y.is_finite() {
        return Err(failure(ScalarError::Overflow));
    }
    if x != 0.0 && y == 0.0 {
        return Err(failure(ScalarError::Underflow));
    }
    if y.is_subnormal() {
        return Err(failure(ScalarError::SubnormalUnsupported));
    }
    let allowed = tolerance.absolute + tolerance.relative * x.abs();
    if !allowed.is_finite() {
        return Err(Error::InvalidLimit("scalar error envelope overflow"));
    }
    if (f64::from(y) - x).abs() > allowed {
        return Err(failure(ScalarError::PrecisionExceeded));
    }
    Ok(y)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexWidth {
    U16,
    U32,
}
impl IndexWidth {
    pub fn bytes(self) -> u64 {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
    pub fn vertices(self) -> u64 {
        match self {
            Self::U16 => 65_536,
            Self::U32 => u64::from(u32::MAX) + 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PalettePolicy {
    /// All rows remain on CPU; the existing evaluator uses the complete instance skin.
    CpuFullRows,
    /// Validate deterministic palette remaps; this does not enable GPU skinning.
    Bounded {
        max_joints: u32,
        allow_cpu_fallback: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct DeviceLimits {
    pub index_width: IndexWidth,
    pub max_vertices_per_chunk: u64,
    pub max_indices_per_chunk: u32,
    pub max_chunk_bytes: u64,
    pub max_output_vertices: u64,
    pub max_output_indices: u64,
    pub max_chunks: u64,
    pub max_expansion: u32,
    pub max_plan_bytes: u64,
    pub max_gpu_bytes: u64,
    pub max_work: u64,
    pub max_cpu_joints: u32,
    pub palette: PalettePolicy,
    pub position_tolerance: Tolerance,
    pub attribute_tolerance: Tolerance,
}
impl Default for DeviceLimits {
    fn default() -> Self {
        Self {
            index_width: IndexWidth::U16,
            max_vertices_per_chunk: 65_536,
            max_indices_per_chunk: 1_048_575,
            max_chunk_bytes: 128 * 1024 * 1024,
            max_output_vertices: 2_000_000,
            max_output_indices: 8_000_000,
            max_chunks: 4096,
            max_expansion: 4,
            max_plan_bytes: 512 * 1024 * 1024,
            max_gpu_bytes: 512 * 1024 * 1024,
            max_work: 200_000_000,
            max_cpu_joints: 4096,
            palette: PalettePolicy::CpuFullRows,
            position_tolerance: Tolerance::POSITION,
            attribute_tolerance: Tolerance::ATTRIBUTE,
        }
    }
}

#[derive(Debug)]
pub struct InfluenceRows {
    pub offsets: Vec<usize>,
    /// Local palette slots, including zero weights and duplicate joint entries.
    pub joints: Vec<u32>,
    pub weights: Vec<f32>,
}

#[derive(Debug)]
pub struct Chunk {
    pub instance: usize,
    pub draw: usize,
    pub elements: Range<usize>,
    pub material: MaterialAssignment<usize>,
    pub compiled_material: usize,
    pub vertex_sources: Vec<u32>,
    pub indices: Vec<u32>,
    pub vertices: Vec<u8>,
    /// Vertex-major, all source UV sets in the source's ascending set order.
    pub uv_bytes: Vec<u8>,
    pub uv_sets: Vec<u32>,
    pub active_uv_ordinals: [u32; 4],
    /// Source Normal/Tangent/Color presence, plus WORLD_TANGENT when the packed
    /// tangent is evaluated world data. A normals-only frame packs the source tangent.
    /// Orientation-only draws leave both shading attributes zeroed.
    pub field_flags: u32,
    mask_alpha_origin: f32,
    pub orientation: i8,
    pub palette_policy: PalettePolicy,
    pub palette_source_joints: Vec<u32>,
    pub influences: Option<InfluenceRows>,
}

impl Chunk {
    pub fn uniform_bytes(&self) -> [u8; 32] {
        let mut bytes = [0; 32];
        for (index, value) in [
            self.vertex_sources.len() as u32,
            self.uv_sets.len() as u32,
            self.field_flags,
            self.mask_alpha_origin.to_bits(),
        ]
        .into_iter()
        .chain(self.active_uv_ordinals)
        .enumerate()
        {
            u32_at(&mut bytes, index * 4, value);
        }
        bytes
    }

    pub fn index_bytes(&self, width: IndexWidth) -> Result<Vec<u8>> {
        let count = usize::try_from(mul(self.indices.len() as u64, width.bytes())?)
            .map_err(|_| Error::InvalidLimit("index byte count"))?;
        let mut out = vec_with_capacity(count)?;
        for &index in &self.indices {
            match width {
                IndexWidth::U16 => out.extend_from_slice(
                    &u16::try_from(index)
                        .map_err(|_| Error::InvalidAsset("U16 local index"))?
                        .to_le_bytes(),
                ),
                IndexWidth::U32 => out.extend_from_slice(&index.to_le_bytes()),
            }
        }
        Ok(out)
    }
}

const UNIT_ALPHA_BITS: [u32; 2] = [0.0_f32.to_bits(), 1.0_f32.to_bits()];

struct MaskVertex {
    source: u32,
    alpha: [u32; 2],
}

struct MaskOverrideRun {
    start: usize,
    vertex: u32,
    alpha: [u32; 2],
    count: u32,
}

// The count fits in the previous per-corner record's padding on 64-bit targets.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<MaskOverrideRun>() == 24);

impl MaskOverrideRun {
    fn end(&self) -> usize {
        self.start + self.count as usize
    }
}

// Other corners can use any slot for the source. Its first use may leave the
// interval unclaimed, so a later provoking corner can reuse the same local vertex.
#[derive(Clone, Copy)]
struct SharedCorner {
    slot: u32,
    has_interval: bool,
}

impl SharedCorner {
    const EMPTY: Self = Self {
        slot: u32::MAX,
        has_interval: false,
    };
}

#[derive(Default)]
struct MaskVertices {
    vertices: Vec<MaskVertex>,
    overrides: Vec<MaskOverrideRun>,
    alpha_origin: f32,
}

impl MaskVertices {
    fn new(
        source: &DrawBuffer,
        material: &CompiledMaterial,
        planning: &mut Planning<'_>,
    ) -> Result<Self> {
        let mut layout = Self::default();
        let Some(cutoff) = material.variable_mask_cutoff() else {
            return Ok(layout);
        };
        if source.vertices.first().is_none_or(|v| v.color.is_none()) {
            return Ok(layout);
        }
        planning.reserve(&mut layout.vertices, source.vertices.len())?;
        for index in 0..source.vertices.len() {
            planning.charge(1)?;
            layout.vertices.push(MaskVertex {
                source: u32::try_from(index).map_err(|_| Error::InvalidLimit("source vertices"))?,
                alpha: [u32::MAX; 2],
            });
        }
        let unit_texture_alpha = material.has_unit_texture_alpha();
        let max_runs = (source.indices.len() / 3) as u64;
        let mut lowest_alpha = 1.0_f32;
        for (triangle, corners) in source.indices.chunks_exact(3).enumerate() {
            planning.charge(3)?;
            let alpha = |index: u32| {
                let alpha = source.vertices[index as usize].color.unwrap()[3] as f32;
                if alpha == 0.0 { 0.0 } else { alpha }
            };
            let [a, b, c] = [corners[0], corners[1], corners[2]].map(alpha);
            let min = a.min(b).min(c);
            let max = a.max(b).max(c);
            lowest_alpha = lowest_alpha.min(min);
            let bounds = if unit_texture_alpha && (min >= cutoff || max < cutoff) {
                // Coverage is constant across this triangle.
                [a.to_bits(); 2]
            } else if max < cutoff {
                // The clamped alpha stays below the positive cutoff even with a white texel.
                [0.0_f32.to_bits(); 2]
            } else {
                [min.to_bits(), max.to_bits()]
            };
            let vertex = corners[0];
            let entry = &mut layout.vertices[vertex as usize];
            if entry.alpha == [u32::MAX; 2] {
                entry.alpha = bounds;
            } else if entry.alpha != bounds {
                if let Some(run) = layout.overrides.last_mut()
                    && run.end() == triangle
                    && run.vertex == vertex
                    && run.alpha == bounds
                    && run.count < u32::MAX
                {
                    run.count += 1;
                    continue;
                }
                let count = layout.overrides.len() + 1;
                planning.grow(&mut layout.overrides, count, max_runs)?;
                layout.overrides.push(MaskOverrideRun {
                    start: triangle,
                    vertex,
                    alpha: bounds,
                    count: 1,
                });
            }
        }
        // Center the interpolation near the cutoff or the start of the authored range.
        // Every chunk of this draw must use the same origin.
        layout.alpha_origin = cutoff.max(lowest_alpha);
        if layout.overrides.is_empty() {
            return Ok(layout);
        }

        // Assign one slot per conflicting identity, then restore source order for chunking.
        let count = layout.overrides.len() as u64;
        let sort_work = mul(count, u64::from(count.ilog2()) + 1)?;
        planning.charge(sort_work)?;
        layout
            .overrides
            .sort_unstable_by_key(|run| (run.vertex, run.alpha));
        let maximum = add(layout.vertices.len() as u64, count)?;
        let mut previous = None;
        let mut slot = 0;
        for run in &mut layout.overrides {
            planning.charge(1)?;
            let key = (run.vertex, run.alpha);
            if previous != Some(key) {
                slot = u32::try_from(layout.vertices.len())
                    .map_err(|_| Error::InvalidLimit("mask vertex variants"))?;
                planning.grow(&mut layout.vertices, slot as usize + 1, maximum)?;
                layout.vertices.push(MaskVertex {
                    source: run.vertex,
                    alpha: run.alpha,
                });
                previous = Some(key);
            }
            run.vertex = slot;
        }
        planning.charge(sort_work)?;
        layout.overrides.sort_unstable_by_key(|run| run.start);
        planning.charge(0)?;
        Ok(layout)
    }

    fn source(&self, slot: u32) -> u32 {
        self.vertices
            .get(slot as usize)
            .map_or(slot, |entry| entry.source)
    }

    fn alpha(&self, slot: u32) -> [u32; 2] {
        self.vertices
            .get(slot as usize)
            .map_or([1.0_f32.to_bits(); 2], |entry| {
                if entry.alpha == [u32::MAX; 2] {
                    UNIT_ALPHA_BITS
                } else {
                    entry.alpha
                }
            })
    }
}

/// Private borrowed source/evaluation prevent substituting an input during upload.
/// Maps also cover retained, inactive streams; unused vertices remain in `source_draw`.
pub struct DevicePlan<'a> {
    asset: &'a ApplicationAsset,
    evaluation: &'a EvaluatedAsset,
    chunks: Vec<Chunk>,
    materials: Vec<CompiledMaterial>,
    limits: DeviceLimits,
    plan_bytes: u64,
    gpu_bytes: u64,
    work: u64,
}

// Counts owned Vec capacities, including simultaneous scratch and relocation overlap.
// Input borrows, stack records and allocator metadata are outside this byte contract.
pub(crate) struct Planning<'a> {
    limits: DeviceLimits,
    control: Control<'a>,
    work: u64,
    live_bytes: u64,
    #[cfg(test)]
    cancel_at_work: Option<u64>,
    #[cfg(test)]
    reservations: usize,
}

impl<'a> Planning<'a> {
    fn new(limits: DeviceLimits, control: Control<'a>) -> Self {
        Self {
            limits,
            control,
            work: 0,
            live_bytes: 0,
            #[cfg(test)]
            cancel_at_work: None,
            #[cfg(test)]
            reservations: 0,
        }
    }
    pub(crate) fn charge(&mut self, amount: u64) -> Result<()> {
        #[cfg(test)]
        if self.cancel_at_work.is_some_and(|at| self.work >= at)
            && let Some(flag) = self.control.cancellation
        {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.control.check()?;
        let next = add(self.work, amount)?;
        cap("planning work", next, self.limits.max_work)?;
        self.work = next;
        Ok(())
    }
    fn admit(&self, additional: u64) -> Result<()> {
        cap(
            "plan bytes",
            add(self.live_bytes, additional)?,
            self.limits.max_plan_bytes,
        )
    }
    fn retain(&mut self, bytes: u64) -> Result<()> {
        self.admit(bytes)?;
        self.live_bytes = add(self.live_bytes, bytes)?;
        Ok(())
    }
    fn release(&mut self, bytes: u64) {
        self.live_bytes -= bytes;
    }
    fn reserve<T>(&mut self, values: &mut Vec<T>, capacity: usize) -> Result<()> {
        self.charge(0)?;
        if capacity <= values.capacity() {
            return Ok(());
        }
        let old = mul(values.capacity() as u64, size_of::<T>() as u64)?;
        let requested = mul(capacity as u64, size_of::<T>() as u64)?;
        // The old allocation remains live until a relocating reservation completes.
        self.admit(requested)?;
        self.charge(mul(values.len() as u64, size_of::<T>() as u64)?)?;
        values.try_reserve_exact(capacity - values.len())?;
        #[cfg(test)]
        {
            self.reservations += 1;
        }
        let actual = mul(values.capacity() as u64, size_of::<T>() as u64)?;
        self.admit(actual)?;
        self.live_bytes = add(self.live_bytes - old, actual)?;
        self.charge(0)
    }
    fn grow<T>(&mut self, values: &mut Vec<T>, needed: usize, maximum: u64) -> Result<()> {
        if needed <= values.capacity() {
            return Ok(());
        }
        let capacity = add(values.capacity().max(1) as u64, values.capacity() as u64)?
            .max(needed as u64)
            .min(maximum);
        cap("vector capacity", needed as u64, capacity)?;
        self.reserve(
            values,
            usize::try_from(capacity).map_err(|_| Error::InvalidLimit("vector capacity"))?,
        )
    }
    fn zeros(&mut self, count: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.reserve(&mut out, count)?;
        while out.len() < count {
            let next = out.len() + 256.min(count - out.len());
            self.charge((next - out.len()) as u64)?;
            out.resize(next, 0);
        }
        Ok(out)
    }
}

impl<'a> DevicePlan<'a> {
    pub fn asset(&self) -> &'a ApplicationAsset {
        self.asset
    }
    pub fn evaluation(&self) -> &'a EvaluatedAsset {
        self.evaluation
    }
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }
    pub fn materials(&self) -> &[CompiledMaterial] {
        &self.materials
    }
    pub fn limits(&self) -> DeviceLimits {
        self.limits
    }
    pub fn plan_bytes(&self) -> u64 {
        self.plan_bytes
    }
    pub fn gpu_bytes(&self) -> u64 {
        self.gpu_bytes
    }
    pub fn work(&self) -> u64 {
        self.work
    }
    pub fn source_draw(&self, chunk: usize) -> Option<&'a DrawBuffer> {
        self.chunks
            .get(chunk)
            .and_then(|c| self.asset.draws().get(c.draw))
    }
    pub fn source_morph(&self, chunk: usize, stream: usize) -> Option<(&'a MorphStream, &[u32])> {
        let c = self.chunks.get(chunk)?;
        Some((
            self.asset.draws().get(c.draw)?.morphs.get(stream)?,
            &c.vertex_sources,
        ))
    }
    pub fn source_influence_row(
        &self,
        chunk: usize,
        local: usize,
    ) -> Option<(&'a [u32], &'a [f32])> {
        let c = self.chunks.get(chunk)?;
        let vertex = *c.vertex_sources.get(local)? as usize;
        let rows = self.asset.draws().get(c.draw)?.influences.as_ref()?;
        let range = *rows.offsets.get(vertex)?..*rows.offsets.get(vertex + 1)?;
        Some((rows.joints.get(range.clone())?, rows.weights.get(range)?))
    }

    pub fn prepare(
        asset: &'a ApplicationAsset,
        evaluation: &'a EvaluatedAsset,
        frames: &[DrawFrames<'_>],
        limits: DeviceLimits,
        control: Control<'_>,
    ) -> Result<Self> {
        control.check()?;
        limits.position_tolerance.validate()?;
        limits.attribute_tolerance.validate()?;
        if limits.max_vertices_per_chunk == 0
            || limits.max_indices_per_chunk < 3
            || limits.max_expansion == 0
        {
            return Err(Error::InvalidLimit(
                "nonzero triangle/output limits required",
            ));
        }
        let mut planning = Planning::new(limits, control);
        let mut out = Self {
            asset,
            evaluation,
            chunks: Vec::new(),
            materials: Vec::new(),
            limits,
            plan_bytes: 0,
            gpu_bytes: 0,
            work: 0,
        };
        // Validate each source table once, independent of the number of chunks or placements.
        for (draw, source) in asset.draws().iter().enumerate() {
            planning.charge(1)?;
            validate_draw(source, draw, &mut planning)?;
        }
        // Explicit frames may arrive in any order. Resolve them once to the same dense
        // instance/draw order as evaluation, instead of searching all frames for every draw.
        let mut instance_frame_offsets = Vec::<usize>::new();
        let mut draw_mesh_ordinals = Vec::<usize>::new();
        let mut frame_indices = Vec::<Option<usize>>::new();
        if !frames.is_empty() {
            planning.reserve(&mut instance_frame_offsets, asset.instances.len())?;
            let mut count = 0usize;
            for placement in &asset.instances {
                planning.charge(1)?;
                instance_frame_offsets.push(count);
                let len = asset
                    .mesh_draws(placement.mesh)
                    .ok_or(Error::InvalidAsset("instance mesh index"))?
                    .len();
                count = count
                    .checked_add(len)
                    .ok_or(Error::InvalidLimit("frame count"))?;
            }
            planning.reserve(&mut frame_indices, count)?;
            while frame_indices.len() < count {
                let next = frame_indices.len() + 256.min(count - frame_indices.len());
                planning.charge((next - frame_indices.len()) as u64)?;
                frame_indices.resize(next, None);
            }
            planning.reserve(&mut draw_mesh_ordinals, asset.draws().len())?;
            while draw_mesh_ordinals.len() < asset.draws().len() {
                let next = draw_mesh_ordinals.len()
                    + 256.min(asset.draws().len() - draw_mesh_ordinals.len());
                planning.charge((next - draw_mesh_ordinals.len()) as u64)?;
                draw_mesh_ordinals.resize(next, 0);
            }
            for mesh in 0..asset.mesh_count() {
                planning.charge(1)?;
                let draws = asset
                    .mesh_draws(mesh)
                    .ok_or(Error::InvalidAsset("mesh draw index"))?;
                for (ordinal, (draw, _)) in draws.enumerate() {
                    planning.charge(1)?;
                    draw_mesh_ordinals[draw] = ordinal;
                }
            }
        }
        for (frame_index, f) in frames.iter().enumerate() {
            planning.charge(1)?;
            let placement = asset
                .instances
                .get(f.instance)
                .ok_or(Error::InvalidAsset("explicit frame instance"))?;
            let source = asset
                .draws()
                .get(f.draw)
                .ok_or(Error::InvalidAsset("explicit frame draw"))?;
            if source.mesh != placement.mesh {
                return Err(Error::InvalidAsset("explicit frame placement"));
            }
            let slot = instance_frame_offsets[f.instance] + draw_mesh_ordinals[f.draw];
            if frame_indices[slot].replace(frame_index).is_some() {
                return Err(Error::InvalidAsset("duplicate explicit frames"));
            }
        }
        let mut expected = 0usize;
        let mut source_vertices = 0u64;
        let mut output_vertices = 0u64;
        let mut output_indices = 0u64;
        for (instance, placement) in asset.instances.iter().enumerate() {
            planning.charge(1)?;
            if placement.node >= asset.nodes.len() {
                return Err(Error::InvalidAsset("instance reference"));
            }
            let mut validated_skin = None;
            let mesh_draws = asset
                .mesh_draws(placement.mesh)
                .ok_or(Error::InvalidAsset("instance reference"))?;
            for (draw, source) in mesh_draws {
                planning.charge(1)?;
                let skin = if let Some(skin_index) = source.effective_skin(placement) {
                    if validated_skin.is_none() {
                        let skin = asset
                            .skins
                            .get(skin_index)
                            .ok_or(Error::InvalidAsset("skin index"))?;
                        cap(
                            "full CPU joint matrices",
                            skin.joints.len() as u64,
                            u64::from(limits.max_cpu_joints),
                        )?;
                        if skin.inverse_binds.len() != skin.joints.len() {
                            return Err(Error::InvalidAsset("skin inverse-bind correspondence"));
                        }
                        for &node in &skin.joints {
                            planning.charge(1)?;
                            if node >= asset.nodes.len() {
                                return Err(Error::InvalidAsset("skin joint node"));
                            }
                        }
                        validated_skin = Some(skin);
                    }
                    validated_skin
                } else {
                    None
                };
                let evaluated = evaluation
                    .draws
                    .get(expected)
                    .ok_or(Error::InvalidAsset("missing evaluated draw"))?;
                expected += 1;
                if evaluated.instance != instance
                    || evaluated.draw != draw
                    || evaluated.world_positions.len() != source.vertices.len()
                {
                    return Err(Error::InvalidAsset("evaluation correspondence"));
                }
                // This is a current-table reference check, even for unused vertices and zero weights.
                // Retained unbound rows deliberately have no instance palette bound.
                if let Some(skin) = skin {
                    let rows = source
                        .influences
                        .as_ref()
                        .ok_or(Error::InvalidAsset("skinned draw has no influences"))?;
                    for &joint in &rows.joints {
                        planning.charge(1)?;
                        if joint as usize >= skin.joints.len() {
                            return Err(Error::InvalidAsset(
                                "influence joint outside instance skin",
                            ));
                        }
                    }
                }
                let source_material = source.material.effective();
                let mut compiled = None;
                for (i, material) in out.materials.iter().enumerate() {
                    planning.charge(1)?;
                    if material.source == source_material {
                        compiled = Some(i);
                        break;
                    }
                }
                let compiled = if let Some(i) = compiled {
                    i
                } else {
                    cap(
                        "compiled materials",
                        add(out.materials.len() as u64, 1)?,
                        limits.max_chunks,
                    )?;
                    let count = out.materials.len() + 1;
                    planning.grow(&mut out.materials, count, limits.max_chunks)?;
                    let source = source_material
                        .map(|i| {
                            asset
                                .materials
                                .get(i)
                                .ok_or(Error::InvalidAsset("material index"))
                        })
                        .transpose()?;
                    // The fixed compiler reserves SLOT_COUNT UV ordinals internally.
                    let uv_capacity = mul(crate::material::SLOT_COUNT as u64, 4)?;
                    planning.admit(uv_capacity)?;
                    planning.charge(add(
                        256,
                        mul(source.map_or(0, |m| m.bindings.len()) as u64, 256)?,
                    )?)?;
                    let material = CompiledMaterial::compile(asset, source_material)?;
                    planning.retain(mul(material.active_uv_sets.capacity() as u64, 4)?)?;
                    planning.charge(0)?;
                    out.materials.push(material);
                    out.materials.len() - 1
                };
                let material = &out.materials[compiled];
                for &set in &material.active_uv_sets {
                    uv_ordinal(source, draw, set, &mut planning)?;
                }
                let weights = evaluation
                    .morph_weights
                    .get(instance)
                    .ok_or(Error::InvalidAsset("morph weight table"))?;
                for morph in &source.morphs {
                    planning.charge(1)?;
                    let weight = *weights
                        .get(morph.target)
                        .ok_or(Error::InvalidAsset("morph target index"))?;
                    if material.normal_maps().next().is_some()
                        && morph.semantic == baozi::MorphDeltaSemantic::Tangent
                        && weight != 0.0
                    {
                        for values in morph.payload.explicit_values().chunks(256) {
                            planning.charge(mul(values.len() as u64, 3)?)?;
                            if values.iter().flatten().any(|&v| v != 0.0) {
                                return Err(Error::UnsupportedTangentMorphNormalMap { draw });
                            }
                        }
                    }
                }
                let draw_frames = frame_indices
                    .get(expected - 1)
                    .copied()
                    .flatten()
                    .map(|frame| frames[frame]);
                let world_frames = frames_for_draw(
                    source,
                    evaluated,
                    draw_frames,
                    !material.unlit,
                    &mut planning,
                )?;
                let flags = source.vertices.first().map_or(0, vertex_flags)
                    | if world_frames.tangents.is_some() {
                        WORLD_TANGENT
                    } else {
                        0
                    };
                let masked = material.alpha_mode.mask_cutoff().is_some();
                let mask_vertices = MaskVertices::new(source, material, &mut planning)?;
                let mut overrides = mask_vertices.overrides.iter().peekable();
                let vertex_slots = source.vertices.len().max(mask_vertices.vertices.len());
                let mut shared_corners = Vec::<SharedCorner>::new();
                if !mask_vertices.overrides.is_empty() {
                    planning.reserve(&mut shared_corners, source.vertices.len())?;
                    while shared_corners.len() < source.vertices.len() {
                        let count = 256.min(source.vertices.len() - shared_corners.len());
                        planning.charge(count as u64)?;
                        shared_corners.resize(shared_corners.len() + count, SharedCorner::EMPTY);
                    }
                }
                // One dense lookup per draw has an exact, observable Vec capacity. Only the
                // chunk's used entries are reset; forced splits never clear the whole table.
                let mut lookup = Vec::<u32>::new();
                planning.reserve(&mut lookup, vertex_slots)?;
                while lookup.len() < vertex_slots {
                    let next = lookup.len() + 256.min(vertex_slots - lookup.len());
                    planning.charge((next - lookup.len()) as u64)?;
                    lookup.resize(next, u32::MAX);
                }
                for indices in source.indices.chunks(256) {
                    planning.charge(indices.len() as u64)?;
                    for &v in indices {
                        if lookup[v as usize] == u32::MAX {
                            source_vertices = add(source_vertices, 1)?;
                            lookup[v as usize] = 0;
                        }
                    }
                }
                for indices in source.indices.chunks(256) {
                    planning.charge(indices.len() as u64)?;
                    for &v in indices {
                        lookup[v as usize] = u32::MAX;
                    }
                }
                let mut cursor = 0usize;
                while cursor < source.indices.len() / 3 {
                    planning.charge(1)?;
                    cap(
                        "chunks",
                        add(out.chunks.len() as u64, 1)?,
                        limits.max_chunks,
                    )?;
                    let count = out.chunks.len() + 1;
                    planning.grow(&mut out.chunks, count, limits.max_chunks)?;
                    let mut chunk = Chunk {
                        instance,
                        draw,
                        elements: cursor..cursor,
                        material: source.material,
                        compiled_material: compiled,
                        vertex_sources: Vec::new(),
                        indices: Vec::new(),
                        vertices: Vec::new(),
                        uv_bytes: Vec::new(),
                        uv_sets: Vec::new(),
                        active_uv_ordinals: [u32::MAX; 4],
                        field_flags: flags,
                        mask_alpha_origin: mask_vertices.alpha_origin,
                        orientation: 0,
                        palette_policy: limits.palette,
                        palette_source_joints: Vec::new(),
                        influences: None,
                    };
                    let remaining = source.indices.len() - cursor * 3;
                    let max_indices = remaining.min(limits.max_indices_per_chunk as usize) as u64;
                    let max_vertices = (vertex_slots as u64)
                        .min(max_indices)
                        .min(limits.max_vertices_per_chunk)
                        .min(limits.index_width.vertices());
                    let mut row_count = 0u64;
                    while cursor < source.indices.len() / 3 {
                        planning.charge(32)?;
                        let element = &source.indices[cursor * 3..cursor * 3 + 3];
                        let parity = world_frames.orientations[element[0] as usize];
                        if element
                            .iter()
                            .any(|&v| world_frames.orientations[v as usize] != parity)
                        {
                            return Err(Error::MixedFrameOrientation {
                                instance,
                                draw,
                                element: cursor,
                            });
                        }
                        if chunk.orientation != 0 && chunk.orientation != parity {
                            break;
                        }
                        let alternative = overrides.peek().filter(|run| run.start <= cursor);
                        let first = alternative.map_or(element[0], |run| run.vertex);
                        let first_source = element[0] as usize;
                        let first_missing = lookup[first as usize] == u32::MAX;
                        let unbound = shared_corners
                            .get(first_source)
                            .filter(|entry| {
                                first_missing && entry.slot != u32::MAX && !entry.has_interval
                            })
                            .map(|entry| entry.slot);
                        let other_slot = |vertex| {
                            if vertex == element[0] {
                                first
                            } else {
                                shared_corners
                                    .get(vertex as usize)
                                    .filter(|entry| entry.slot != u32::MAX)
                                    .map_or(vertex, |entry| entry.slot)
                            }
                        };
                        let slots = [first, other_slot(element[1]), other_slot(element[2])];
                        let mut new = [first, 0, 0];
                        let mut new_count = usize::from(first_missing && unbound.is_none());
                        for &v in &slots[1..] {
                            if v != first
                                && lookup[v as usize] == u32::MAX
                                && !new[..new_count].contains(&v)
                            {
                                new[new_count] = v;
                                new_count += 1;
                            }
                        }
                        let vertices = add(chunk.vertex_sources.len() as u64, new_count as u64)?;
                        let indices = add(chunk.indices.len() as u64, 3)?;
                        let bytes = add(
                            mul(
                                vertices,
                                add(VERTEX_STRIDE, mul(source.uv_streams.len() as u64, 8)?)?,
                            )?,
                            mul(indices, limits.index_width.bytes())?,
                        )?;
                        let exceeded = if vertices
                            > limits
                                .max_vertices_per_chunk
                                .min(limits.index_width.vertices())
                        {
                            Some("local vertices")
                        } else if indices > u64::from(limits.max_indices_per_chunk) {
                            Some("local indices")
                        } else if bytes > limits.max_chunk_bytes {
                            Some("chunk bytes")
                        } else {
                            None
                        };
                        if let Some(dimension) = exceeded {
                            if chunk.indices.is_empty() {
                                return Err(Error::IndivisibleElementTooLarge {
                                    draw,
                                    element: cursor,
                                    dimension,
                                });
                            }
                            break;
                        }
                        cap(
                            "output vertices",
                            add(output_vertices, vertices)?,
                            limits.max_output_vertices,
                        )?;
                        cap(
                            "output indices",
                            add(output_indices, indices)?,
                            limits.max_output_indices,
                        )?;
                        let palette_start = chunk.palette_source_joints.len();
                        let mut added_rows = 0u64;
                        let mut palette_exceeded = false;
                        if let Some(rows) = &source.influences {
                            'rows: for &v in &new[..new_count] {
                                let vertex = mask_vertices.source(v) as usize;
                                let range = rows.offsets[vertex]..rows.offsets[vertex + 1];
                                added_rows = add(added_rows, range.len() as u64)?;
                                if shared_corners
                                    .get(vertex)
                                    .is_some_and(|entry| entry.slot != u32::MAX)
                                {
                                    continue;
                                }
                                for &joint in &rows.joints[range] {
                                    planning.charge(1)?;
                                    if joint_slot(
                                        &chunk.palette_source_joints,
                                        joint,
                                        &mut planning,
                                    )?
                                    .is_none()
                                    {
                                        let count = chunk.palette_source_joints.len() + 1;
                                        cap(
                                            "palette scratch",
                                            count as u64,
                                            u64::from(limits.max_cpu_joints),
                                        )?;
                                        if let PalettePolicy::Bounded {
                                            max_joints,
                                            allow_cpu_fallback,
                                        } = chunk.palette_policy
                                            && count > max_joints as usize
                                        {
                                            if chunk.indices.is_empty() && allow_cpu_fallback {
                                                chunk.palette_policy = PalettePolicy::CpuFullRows;
                                            } else {
                                                palette_exceeded = true;
                                                break 'rows;
                                            }
                                        }
                                        planning.grow(
                                            &mut chunk.palette_source_joints,
                                            count,
                                            u64::from(limits.max_cpu_joints),
                                        )?;
                                        chunk.palette_source_joints.push(joint);
                                    }
                                }
                            }
                        }
                        if palette_exceeded {
                            chunk.palette_source_joints.truncate(palette_start);
                            if chunk.indices.is_empty() {
                                return Err(Error::IndivisibleElementTooLarge {
                                    draw,
                                    element: cursor,
                                    dimension: "joint palette",
                                });
                            }
                            break;
                        }
                        // Grow only for admitted triangles; other limits can seal far before the draw tail.
                        planning.grow(
                            &mut chunk.vertex_sources,
                            vertices as usize,
                            max_vertices,
                        )?;
                        planning.grow(&mut chunk.indices, indices as usize, max_indices)?;
                        if let Some(previous) = unbound {
                            let local = std::mem::replace(&mut lookup[previous as usize], u32::MAX);
                            lookup[first as usize] = local;
                            chunk.vertex_sources[local as usize] = first;
                            shared_corners[first_source].slot = first;
                        }
                        for &v in &new[..new_count] {
                            lookup[v as usize] = chunk.vertex_sources.len() as u32;
                            chunk.vertex_sources.push(v);
                            if let Some(entry) =
                                shared_corners.get_mut(mask_vertices.source(v) as usize)
                                && entry.slot == u32::MAX
                            {
                                entry.slot = v;
                            }
                        }
                        if let Some(entry) = shared_corners.get_mut(first_source)
                            && entry.slot == first
                        {
                            entry.has_interval = true;
                        }
                        chunk.indices.extend(slots.map(|v| lookup[v as usize]));
                        chunk.orientation = parity;
                        row_count = add(row_count, added_rows)?;
                        cursor += 1;
                        // A chunk split retries the same triangle with the run still active.
                        if alternative.is_some_and(|run| run.end() == cursor) {
                            overrides.next();
                        }
                    }
                    chunk.elements.end = cursor;
                    output_vertices = add(output_vertices, chunk.vertex_sources.len() as u64)?;
                    output_indices = add(output_indices, chunk.indices.len() as u64)?;
                    let vertex_bytes = mul(chunk.vertex_sources.len() as u64, VERTEX_STRIDE)?;
                    let uv_bytes = mul(
                        mul(
                            chunk.vertex_sources.len() as u64,
                            source.uv_streams.len() as u64,
                        )?,
                        8,
                    )?;
                    let index_bytes = add(
                        mul(chunk.indices.len() as u64, limits.index_width.bytes())?,
                        3,
                    )? & !3;
                    out.gpu_bytes = add(
                        out.gpu_bytes,
                        add(add(vertex_bytes, uv_bytes.max(8))?, add(index_bytes, 32)?)?,
                    )?;
                    cap("GPU geometry bytes", out.gpu_bytes, limits.max_gpu_bytes)?;
                    chunk.vertices = planning.zeros(
                        usize::try_from(vertex_bytes)
                            .map_err(|_| Error::InvalidLimit("vertex bytes"))?,
                    )?;
                    chunk.uv_bytes = planning.zeros(
                        usize::try_from(uv_bytes).map_err(|_| Error::InvalidLimit("UV bytes"))?,
                    )?;
                    if source.influences.is_some() {
                        let mut rows = InfluenceRows {
                            offsets: Vec::new(),
                            joints: Vec::new(),
                            weights: Vec::new(),
                        };
                        planning.reserve(&mut rows.offsets, chunk.vertex_sources.len() + 1)?;
                        let count = usize::try_from(row_count)
                            .map_err(|_| Error::InvalidLimit("influence row entries"))?;
                        planning.reserve(&mut rows.joints, count)?;
                        planning.reserve(&mut rows.weights, count)?;
                        rows.offsets.push(0);
                        chunk.influences = Some(rows);
                    }
                    let stride = VERTEX_STRIDE as usize;
                    for (local, slot) in chunk.vertex_sources.iter_mut().enumerate() {
                        planning.charge(16 + 2 * u64::from(masked))?;
                        lookup[*slot as usize] = u32::MAX;
                        let alpha = masked.then(|| mask_vertices.alpha(*slot));
                        *slot = mask_vertices.source(*slot);
                        let vertex = *slot as usize;
                        if let Some(entry) = shared_corners.get_mut(vertex) {
                            *entry = SharedCorner::EMPTY;
                        }
                        let packed = &mut chunk.vertices[local * stride..(local + 1) * stride];
                        let location = |stream, lane| ScalarLocation {
                            instance,
                            draw,
                            vertex,
                            stream,
                            lane,
                        };
                        let normal = world_frames.normals.map(|normals| {
                            let [x, y, z] = normals[vertex];
                            [x, y, z, 0.0]
                        });
                        // Orientation-only draws leave the unused shading attributes zeroed.
                        // With a shading frame, keep the authored tangent as SOURCE data.
                        let tangent = normal.map(|_| {
                            world_frames
                                .tangents
                                .map(|tangents| tangents[vertex])
                                .or(source.vertices[vertex].tangent)
                                .unwrap_or([1.0, 0.0, 0.0, 1.0])
                        });
                        let color = source.vertices[vertex].color.unwrap_or([1.0; 4]);
                        if !(0.0..=1.0).contains(&color[3]) {
                            return Err(Error::InvalidAsset("vertex alpha outside unit interval"));
                        }
                        for (lane, value) in
                            evaluated.world_positions[vertex].into_iter().enumerate()
                        {
                            f32_at(
                                packed,
                                lane * 4,
                                narrow(
                                    value,
                                    limits.position_tolerance,
                                    location("position", lane),
                                )?,
                            );
                        }
                        for (offset, stream, values) in [
                            (16, "normal", normal),
                            (32, "tangent", tangent),
                            (48, "color", Some(color)),
                        ] {
                            let Some(values) = values else { continue };
                            for (lane, value) in values.into_iter().enumerate() {
                                let value = narrow(
                                    value,
                                    limits.attribute_tolerance,
                                    location(stream, lane),
                                )?;
                                f32_at(packed, offset + lane * 4, value);
                            }
                        }
                        if let Some([min, max]) = alpha {
                            u32_at(packed, ALPHA_MIN_OFFSET, min);
                            u32_at(packed, ALPHA_MAX_OFFSET, max);
                        }
                        for (set, stream) in source.uv_streams.iter().enumerate() {
                            planning.charge(2)?;
                            for (lane, value) in stream.values[vertex].into_iter().enumerate() {
                                f32_at(
                                    &mut chunk.uv_bytes,
                                    (local * source.uv_streams.len() + set) * 8 + lane * 4,
                                    narrow(
                                        value,
                                        limits.attribute_tolerance,
                                        location("uv", lane),
                                    )?,
                                );
                            }
                        }
                        if let (Some(source_rows), Some(rows)) =
                            (&source.influences, &mut chunk.influences)
                        {
                            pack_row(
                                source_rows,
                                source_rows.offsets[vertex]..source_rows.offsets[vertex + 1],
                                &chunk.palette_source_joints,
                                rows,
                                &mut planning,
                            )?;
                        }
                    }
                    for (slot, &set) in material.active_uv_sets.iter().enumerate() {
                        chunk.active_uv_ordinals[slot] =
                            u32::try_from(uv_ordinal(source, draw, set, &mut planning)?)
                                .map_err(|_| Error::InvalidLimit("UV ordinal"))?;
                    }
                    planning.reserve(&mut chunk.uv_sets, source.uv_streams.len())?;
                    for stream in &source.uv_streams {
                        planning.charge(1)?;
                        chunk.uv_sets.push(stream.set);
                    }
                    check_normal_map_triangles(source, &chunk, material, &mut planning)?;
                    out.chunks.push(chunk);
                }
                planning.release(mul(lookup.capacity() as u64, size_of::<u32>() as u64)?);
                planning.release(mul(
                    shared_corners.capacity() as u64,
                    size_of::<SharedCorner>() as u64,
                )?);
                planning.release(mul(
                    mask_vertices.vertices.capacity() as u64,
                    size_of::<MaskVertex>() as u64,
                )?);
                planning.release(mul(
                    mask_vertices.overrides.capacity() as u64,
                    size_of::<MaskOverrideRun>() as u64,
                )?);
                drop((lookup, shared_corners, mask_vertices));
            }
        }
        if expected != evaluation.draws.len() {
            return Err(Error::InvalidAsset("extra evaluated draws"));
        }
        cap(
            "vertex expansion",
            output_vertices,
            mul(source_vertices, u64::from(limits.max_expansion))?,
        )?;
        planning.release(mul(
            instance_frame_offsets.capacity() as u64,
            size_of::<usize>() as u64,
        )?);
        planning.release(mul(
            draw_mesh_ordinals.capacity() as u64,
            size_of::<usize>() as u64,
        )?);
        planning.release(mul(
            frame_indices.capacity() as u64,
            size_of::<Option<usize>>() as u64,
        )?);
        drop((instance_frame_offsets, draw_mesh_ordinals, frame_indices));
        planning.charge(0)?;
        out.plan_bytes = planning.live_bytes;
        out.work = planning.work;
        Ok(out)
    }
}

fn vertex_flags(v: &baozi_asset_consumer::Vertex) -> u32 {
    (u32::from(v.normal.is_some()) * SOURCE_NORMAL)
        | (u32::from(v.tangent.is_some()) * SOURCE_TANGENT)
        | (u32::from(v.color.is_some()) * SOURCE_COLOR)
}

fn validate_draw(source: &DrawBuffer, draw: usize, planning: &mut Planning<'_>) -> Result<()> {
    if source.topology != TopologyKind::TriangleList {
        return Err(Error::UnsupportedTopology { draw });
    }
    if !source.indices.len().is_multiple_of(3) {
        return Err(Error::InvalidAsset("triangle indices"));
    }
    let flags = source.vertices.first().map_or(0, vertex_flags);
    for vertices in source.vertices.chunks(256) {
        planning.charge(mul(vertices.len() as u64, 16)?)?;
        if vertices.iter().any(|v| vertex_flags(v) != flags) {
            return Err(Error::InvalidAsset("mixed optional vertex-field presence"));
        }
    }
    for indices in source.indices.chunks(256) {
        planning.charge(indices.len() as u64)?;
        if indices.iter().any(|&v| v as usize >= source.vertices.len()) {
            return Err(Error::InvalidAsset("triangle indices"));
        }
    }
    let mut previous = None;
    for stream in &source.uv_streams {
        planning.charge(1)?;
        if previous.is_some_and(|set| set >= stream.set)
            || stream.values.len() != source.vertices.len()
        {
            return Err(Error::InvalidAsset("UV stream correspondence"));
        }
        previous = Some(stream.set);
    }
    if let Some(rows) = &source.influences {
        if rows.offsets.len().checked_sub(1) != Some(source.vertices.len())
            || rows.offsets.first() != Some(&0)
            || rows.offsets.last() != Some(&rows.joints.len())
            || rows.joints.len() != rows.weights.len()
        {
            return Err(Error::InvalidAsset("complete influence rows"));
        }
        for offsets in rows.offsets.windows(2) {
            planning.charge(1)?;
            if offsets[0] > offsets[1] {
                return Err(Error::InvalidAsset("complete influence rows"));
            }
        }
        for weights in rows.weights.chunks(256) {
            planning.charge(weights.len() as u64)?;
            if weights.iter().any(|w| !w.is_finite()) {
                return Err(Error::InvalidAsset("complete influence rows"));
            }
        }
    }
    Ok(())
}

fn uv_ordinal(
    source: &DrawBuffer,
    draw: usize,
    set: u32,
    planning: &mut Planning<'_>,
) -> Result<usize> {
    planning.charge(u64::from(source.uv_streams.len().checked_ilog2().unwrap_or(0)) + 1)?;
    source
        .uv_streams
        .binary_search_by_key(&set, |s| s.set)
        .map_err(|_| Error::MissingUv { draw, set })
}

fn joint_slot(palette: &[u32], joint: u32, planning: &mut Planning<'_>) -> Result<Option<usize>> {
    for (block, values) in palette.chunks(256).enumerate() {
        planning.charge(values.len() as u64)?;
        if let Some(slot) = values.iter().position(|&j| j == joint) {
            return Ok(Some(block * 256 + slot));
        }
    }
    Ok(None)
}

fn pack_row(
    source: &baozi_asset_consumer::Influences,
    range: Range<usize>,
    palette: &[u32],
    rows: &mut InfluenceRows,
    planning: &mut Planning<'_>,
) -> Result<()> {
    for entry in range {
        planning.charge(1)?;
        let slot = joint_slot(palette, source.joints[entry], planning)?
            .ok_or(Error::InvalidAsset("palette correspondence"))?;
        rows.joints
            .push(u32::try_from(slot).map_err(|_| Error::InvalidLimit("palette slot"))?);
        rows.weights.push(source.weights[entry]);
    }
    rows.offsets.push(rows.joints.len());
    Ok(())
}

fn check_normal_map_triangles(
    source: &DrawBuffer,
    c: &Chunk,
    material: &CompiledMaterial,
    planning: &mut Planning<'_>,
) -> Result<()> {
    for map in material.normal_maps() {
        let ordinal = uv_ordinal(source, c.draw, map.uv_set, planning)?;
        for (element, triangle) in c.indices.chunks_exact(3).enumerate() {
            planning.charge(64)?;
            let mut p = [[0.0f32; 3]; 3];
            let mut uv = [[0.0f32; 2]; 3];
            for i in 0..3 {
                let v = triangle[i] as usize;
                for (lane, value) in p[i].iter_mut().enumerate() {
                    let offset = v * 64 + lane * 4;
                    *value = f32::from_le_bytes(
                        c.vertices[offset..offset + 4]
                            .try_into()
                            .map_err(|_| Error::InvalidAsset("packed position"))?,
                    );
                }
                let mut raw = [0.0; 2];
                for (lane, value) in raw.iter_mut().enumerate() {
                    let offset = (v * source.uv_streams.len() + ordinal) * 8 + lane * 4;
                    *value = f32::from_le_bytes(
                        c.uv_bytes[offset..offset + 4]
                            .try_into()
                            .map_err(|_| Error::InvalidAsset("packed UV"))?,
                    );
                }
                uv[i] = map.coordinate(raw);
            }
            let a = std::array::from_fn(|i| f64::from(p[1][i]) - f64::from(p[0][i]));
            let b = std::array::from_fn(|i| f64::from(p[2][i]) - f64::from(p[0][i]));
            let cross = crate::deformation::cross(a, b);
            let [origin, first, second] = uv.map(|point| point.map(f64::from));
            let d = (first[0] - origin[0]) * (second[1] - origin[1])
                - (first[1] - origin[1]) * (second[0] - origin[0]);
            if !d.is_finite() || d == 0.0 || cross == [0.0; 3] {
                return Err(Error::DegenerateNormalMapFrame {
                    draw: c.draw,
                    element: c.elements.start + element,
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use baozi_asset_consumer::{EvaluatedDraw, Influences, Vertex};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn palette_preflight_rejects_4096_entries_without_a_reservation() {
        let mut planning = Planning::new(
            DeviceLimits {
                max_plan_bytes: 1024,
                ..Default::default()
            },
            Control::default(),
        );
        let mut palette = Vec::<u32>::new();
        assert!(matches!(
            planning.reserve(&mut palette, 4096),
            Err(Error::Limit {
                dimension: "plan bytes",
                requested: 16_384,
                limit: 1024
            })
        ));
        assert_eq!(planning.reservations, 0);
        assert_eq!(palette.capacity(), 0);
    }

    #[test]
    fn growth_admits_resident_scratch_and_old_new_capacity_together() {
        let mut planning = Planning::new(
            DeviceLimits {
                max_plan_bytes: 96,
                ..Default::default()
            },
            Control::default(),
        );
        let mut resident = Vec::<u8>::new();
        let mut scratch = Vec::<u8>::new();
        planning.reserve(&mut resident, 32).unwrap();
        resident.resize(32, 0);
        planning.reserve(&mut scratch, 32).unwrap();
        scratch.resize(32, 0);
        assert_eq!(planning.live_bytes, 64);
        assert!(matches!(
            planning.reserve(&mut scratch, 64),
            Err(Error::Limit {
                dimension: "plan bytes",
                requested: 128,
                limit: 96
            })
        ));
        assert_eq!(planning.reservations, 2);
        assert_eq!(scratch.capacity(), 32);
    }

    #[test]
    fn row_packing_polls_and_charges_inside_a_single_long_vertex_row() {
        let source = Influences {
            offsets: vec![0, 1024],
            joints: vec![0; 1024],
            weights: vec![-0.0; 1024],
        };
        let flag = AtomicBool::new(false);
        let mut planning = Planning::new(
            DeviceLimits::default(),
            Control {
                cancellation: Some(&flag),
            },
        );
        let mut rows = InfluenceRows {
            offsets: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
        };
        planning.reserve(&mut rows.offsets, 2).unwrap();
        rows.offsets.push(0);
        planning.reserve(&mut rows.joints, 1024).unwrap();
        planning.reserve(&mut rows.weights, 1024).unwrap();
        planning.cancel_at_work = Some(64);
        assert!(matches!(
            pack_row(&source, 0..1024, &[0], &mut rows, &mut planning),
            Err(Error::Cancelled)
        ));
        assert!(flag.load(Ordering::Relaxed));
        assert_eq!(rows.joints.len(), 32);
        assert_eq!(rows.offsets, [0]);

        let mut planning = Planning::new(
            DeviceLimits {
                max_work: 64,
                ..Default::default()
            },
            Control::default(),
        );
        rows.joints.clear();
        rows.weights.clear();
        assert!(matches!(
            pack_row(&source, 0..1024, &[0], &mut rows, &mut planning),
            Err(Error::Limit {
                dimension: "planning work",
                requested: 65,
                limit: 64
            })
        ));
        assert_eq!(rows.joints.len(), 32);
    }

    #[test]
    fn palette_search_polls_between_blocks_before_finishing_one_entry() {
        let source = Influences {
            offsets: vec![0, 1],
            joints: vec![4095],
            weights: vec![1.0],
        };
        let palette: Vec<u32> = (0..4096).collect();
        let flag = AtomicBool::new(false);
        let mut planning = Planning::new(
            DeviceLimits::default(),
            Control {
                cancellation: Some(&flag),
            },
        );
        let mut rows = InfluenceRows {
            offsets: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
        };
        planning.reserve(&mut rows.offsets, 2).unwrap();
        rows.offsets.push(0);
        planning.reserve(&mut rows.joints, 1).unwrap();
        planning.reserve(&mut rows.weights, 1).unwrap();
        planning.cancel_at_work = Some(257);
        assert!(matches!(
            pack_row(&source, 0..1, &palette, &mut rows, &mut planning),
            Err(Error::Cancelled)
        ));
        assert_eq!(planning.work, 257);
        assert!(flag.load(Ordering::Relaxed));
        assert!(rows.joints.is_empty());
    }

    #[test]
    fn orientation_validation_cancels_mid_table_without_allocating_frame_scratch() {
        let source = DrawBuffer {
            mesh: 0,
            primitive: 0,
            material: MaterialAssignment::Authored(0),
            topology: TopologyKind::TriangleList,
            vertices: vec![
                Vertex {
                    position: [0.0; 3],
                    normal: Some([0.0, 0.0, 1.0]),
                    tangent: None,
                    color: None
                };
                1024
            ],
            indices: vec![],
            uv_streams: vec![],
            tangent_conventions: None,
            influences: None,
            morphs: vec![],
        };
        let evaluated = EvaluatedDraw {
            instance: 0,
            draw: 0,
            positions: vec![[0.0; 3]; 1024],
            world_positions: vec![[0.0; 3]; 1024],
            world_normals: None,
            world_tangents: None,
            world_orientations: Some(vec![1; 1024]),
        };
        let flag = AtomicBool::new(false);
        let mut planning = Planning::new(
            DeviceLimits::default(),
            Control {
                cancellation: Some(&flag),
            },
        );
        planning.cancel_at_work = Some(32);
        assert!(matches!(
            frames_for_draw(&source, &evaluated, None, false, &mut planning),
            Err(Error::Cancelled)
        ));
        assert_eq!(planning.work, 32);
        assert!(flag.load(Ordering::Relaxed));
        assert_eq!(planning.reservations, 0);
    }
}
