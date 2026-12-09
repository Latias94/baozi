//! Mesh-local lightmap charts and pixel-aligned atlas packing.

mod atlas;

use std::{cell::Cell, cmp::Ordering, ops::Range};

use baozi_core::{
    AttributeDomain, LogicalMesh, Primitive, Scene, TexcoordChannel, TexcoordValues, TopologyKind,
};

use super::{
    float_scale::canonical_f64_bits,
    normals::{cross, dot, sub, unit},
    topology::{checked_vertex, checkpoint, finite_position, validate_topology},
};
use crate::{PassContext, PostProcessError, PostProcessErrorKind, PostProcessPass};

const MIN_NORMAL_DOT: f64 = 0.5;
const NO_FACE: usize = usize::MAX;

/// Generates a corner-domain lightmap UV channel for triangle lists.
///
/// Charts grow across exactly matching, oppositely directed manifold edges. Adjacent face
/// normals and the chart's seed normal must have a dot product of at least 0.5. Each chart is
/// projected orthogonally onto the seed plane. Charts with overlapping projections split into
/// individual triangles. The generated charts in a logical mesh share a square atlas.
///
/// By default appends UV1 and preserves any authored UV0. An input without UV channels gets a
/// zero-filled UV0 when writing UV1. Other appended sets must be contiguous. Existing target
/// channels are skipped by default and are outside the generated layout. Use replacement for
/// dedicated lightmap channels. Non-triangle lists are skipped and can be triangulated first.
/// Degenerate triangles and layouts that lose area at `f32` precision return an error.
/// The pass checks the context's memory budget and stages all edits before committing them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct GenerateLightmapUv {
    /// Destination UV set, starting at zero. Authored UV0 is protected.
    pub uv_set: u32,
    /// Width and height of the square atlas in pixels.
    pub resolution: u32,
    /// Padding reserved on each side of each chart, in pixels.
    pub gutter_px: u32,
    /// Whether to replace an existing target channel above UV0.
    pub overwrite_existing: bool,
}

impl Default for GenerateLightmapUv {
    fn default() -> Self {
        Self {
            uv_set: 1,
            resolution: 256,
            gutter_px: 2,
            overwrite_existing: false,
        }
    }
}

impl GenerateLightmapUv {
    /// Sets the destination UV index.
    #[must_use]
    pub const fn with_uv_set(mut self, value: u32) -> Self {
        self.uv_set = value;
        self
    }

    /// Sets the square atlas resolution in pixels.
    #[must_use]
    pub const fn with_resolution(mut self, value: u32) -> Self {
        self.resolution = value;
        self
    }

    /// Sets the padding per side of a chart in pixels.
    #[must_use]
    pub const fn with_gutter_px(mut self, value: u32) -> Self {
        self.gutter_px = value;
        self
    }

    /// Controls replacement of an existing target channel above UV0.
    #[must_use]
    pub const fn with_overwrite_existing(mut self, value: bool) -> Self {
        self.overwrite_existing = value;
        self
    }

    fn generates(self, draw: &Primitive) -> bool {
        draw.topology == TopologyKind::Triangles
            && draw.corner_count() != 0
            && (self.overwrite_existing || draw.texcoord(self.uv_set).is_none())
    }
}

impl PostProcessPass for GenerateLightmapUv {
    fn name(&self) -> &'static str {
        "generate_lightmap_uv"
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if 2 * u64::from(self.gutter_px) >= u64::from(self.resolution) {
            return Err(PostProcessError::invalid(
                "lightmap UV resolution must exceed twice the gutter",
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
        let work = Work {
            context,
            steps: Cell::new(0),
            memory: Memory {
                live: Cell::new(0),
                limit: context.budget().max_memory_bytes,
            },
        };
        let mut edits = Buffer::new(&work.memory);
        for (index, mesh) in scene.meshes.iter().enumerate() {
            stage_mesh(mesh, index, *self, &work, &mut edits)?;
            let done = (index + 1) as f32 / scene.meshes.len() as f32;
            context.report_subprogress(self.name(), 0.95 * done)?;
        }
        context.report_subprogress(self.name(), 0.99)?;
        for edit in edits.into_retained() {
            let draw = &mut scene.meshes[edit.mesh].primitives[edit.primitive];
            edit.apply(draw, self.uv_set as usize);
        }
        Ok(())
    }
}

struct Work<'a, 'ctx> {
    context: &'a PassContext<'ctx>,
    steps: Cell<usize>,
    memory: Memory,
}

impl Work<'_, '_> {
    fn tick(&self) -> Result<(), PostProcessError> {
        let step = self.steps.get();
        self.steps.set(step.wrapping_add(1));
        checkpoint(Some(self.context), step)
    }

    // In-place heapsort allows cancellation during comparisons and uses no heap scratch.
    fn sort<T>(
        &self,
        rows: &mut [T],
        order: impl Fn(&T, &T) -> Ordering,
    ) -> Result<(), PostProcessError> {
        let sift = |rows: &mut [T], mut root: usize| -> Result<(), PostProcessError> {
            while root < rows.len() / 2 {
                self.tick()?;
                let mut child = 2 * root + 1;
                if child + 1 < rows.len() && order(&rows[child], &rows[child + 1]).is_lt() {
                    child += 1;
                }
                if !order(&rows[root], &rows[child]).is_lt() {
                    break;
                }
                rows.swap(root, child);
                root = child;
            }
            Ok(())
        };
        for root in (0..rows.len() / 2).rev() {
            sift(rows, root)?;
        }
        for end in (1..rows.len()).rev() {
            rows.swap(0, end);
            sift(&mut rows[..end], 0)?;
        }
        Ok(())
    }

    fn filled<T: Copy>(&self, len: usize, value: T) -> Result<Buffer<'_, T>, PostProcessError> {
        let mut rows = Buffer::new(&self.memory);
        rows.reserve(len)?;
        for _ in 0..len {
            self.tick()?;
            rows.values.push(value);
        }
        Ok(rows)
    }
}

struct Memory {
    live: Cell<usize>,
    limit: usize,
}

struct Buffer<'a, T> {
    values: Vec<T>,
    memory: &'a Memory,
}

impl<'a, T> Buffer<'a, T> {
    fn new(memory: &'a Memory) -> Self {
        Self {
            values: Vec::new(),
            memory,
        }
    }

    fn reserve(&mut self, capacity: usize) -> Result<(), PostProcessError> {
        if capacity <= self.values.capacity() {
            return Ok(());
        }
        let old = self.values.capacity() * size_of::<T>();
        let live = self.memory.live.get();
        let budget = self.memory.limit;
        let fits = |bytes| live.checked_add(bytes).is_some_and(|peak| peak <= budget);
        let exhausted =
            || PostProcessErrorKind::LimitExceeded("lightmap UV memory budget exceeded".into());
        // A growing allocation can temporarily coexist with its previous storage.
        if !capacity.checked_mul(size_of::<T>()).is_some_and(fits) {
            return Err(exhausted().into());
        }
        self.values
            .try_reserve_exact(capacity - self.values.len())?;
        let allocated = self.values.capacity() * size_of::<T>();
        self.memory.live.set(live - old + allocated);
        fits(allocated)
            .then_some(())
            .ok_or_else(|| exhausted().into())
    }

    fn push(&mut self, value: T) -> Result<(), PostProcessError> {
        if self.values.len() == self.values.capacity() {
            self.reserve(self.values.capacity().saturating_mul(2).max(4))?;
        }
        self.values.push(value);
        Ok(())
    }

    // Storage moved into an edit stays charged through the end of the pass.
    fn into_retained(mut self) -> Vec<T> {
        std::mem::take(&mut self.values)
    }
}

impl<T> Drop for Buffer<'_, T> {
    fn drop(&mut self) {
        self.memory
            .live
            .set(self.memory.live.get() - self.values.capacity() * size_of::<T>());
    }
}

struct Edit {
    mesh: usize,
    primitive: usize,
    channel: TexcoordChannel,
    append: Vec<TexcoordChannel>,
}

impl Edit {
    fn apply(mut self, draw: &mut Primitive, destination: usize) {
        if let Some(previous) = draw.texcoords.get_mut(destination) {
            self.channel.name = previous.name.take();
            *previous = self.channel;
        } else {
            self.append.append(&mut draw.texcoords);
            self.append.push(self.channel);
            draw.texcoords = self.append;
        }
    }
}

fn stage_mesh(
    mesh: &LogicalMesh,
    index: usize,
    pass: GenerateLightmapUv,
    work: &Work<'_, '_>,
    edits: &mut Buffer<'_, Edit>,
) -> Result<(), PostProcessError> {
    let scale = mesh_scale(mesh, pass, work)?;
    let mut charts = Buffer::new(&work.memory);
    let mut faces = Buffer::new(&work.memory);
    for draw in &mesh.primitives {
        work.tick()?;
        if pass.generates(draw) {
            project_charts(draw, scale, &mut charts, &mut faces, work)?;
        }
    }
    if charts.values.is_empty() {
        return Ok(());
    }
    atlas::pack(&mut charts.values, pass, work)?;
    let destination = pass.uv_set as usize;
    let mut charts = charts.values.iter();
    for (primitive, draw) in mesh.primitives.iter().enumerate() {
        work.tick()?;
        if !pass.generates(draw) {
            continue;
        }
        let mut rows = work.filled(draw.corner_count(), [0.0; 2])?;
        let mut remaining = draw.face_count();
        while remaining != 0 {
            let chart = charts.next().expect("every input face belongs to a chart");
            write_chart(
                chart,
                &mut faces.values,
                &mut rows.values,
                pass.resolution,
                work,
            )?;
            remaining -= chart.faces.len();
        }
        let mut append = Buffer::new(&work.memory);
        if destination >= draw.texcoords.len() {
            append.reserve(destination + 1)?;
        }
        if destination == 1 && draw.texcoords.is_empty() {
            let rows = work.filled(draw.face_count(), [0.0; 2])?.into_retained();
            append.values.push(TexcoordChannel::new(
                AttributeDomain::Face,
                TexcoordValues::Vec2(rows),
            ));
        }
        edits.push(Edit {
            mesh: index,
            primitive,
            channel: TexcoordChannel::new(
                AttributeDomain::Corner,
                TexcoordValues::Vec2(rows.into_retained()),
            ),
            append: append.into_retained(),
        })?;
    }
    Ok(())
}

fn mesh_scale(
    mesh: &LogicalMesh,
    pass: GenerateLightmapUv,
    work: &Work<'_, '_>,
) -> Result<f64, PostProcessError> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for draw in &mesh.primitives {
        work.tick()?;
        if !pass.generates(draw) {
            continue;
        }
        let count = draw.texcoords.len();
        let set = pass.uv_set as usize;
        if (set == 0 && count != 0) || set > count.max(1) {
            return Err(PostProcessError::invalid(
                "lightmap UV destination must preserve UV0 and keep sets contiguous",
            ));
        }
        validate_topology(draw, Some(work.context))?;
        for corner in 0..draw.corner_count() {
            work.tick()?;
            let point = finite_position(draw, checked_vertex(draw, corner)?)?;
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
    }
    let span = sub(max, min).into_iter().fold(f64::MIN_POSITIVE, f64::max);
    Ok(span.min(f64::MAX))
}

fn triangle(draw: &Primitive, face: usize) -> [[f64; 3]; 3] {
    // The mesh traversal validated the corner stream and its referenced positions.
    [0, 1, 2].map(|i| draw.positions.get_f64(draw.vertex_index(3 * face + i)))
}

fn offset(point: [f64; 3], origin: [f64; 3], scale: f64) -> [f64; 3] {
    std::array::from_fn(|axis| {
        let delta = point[axis] - origin[axis];
        if delta.is_finite() {
            delta / scale
        } else {
            point[axis] / scale - origin[axis] / scale
        }
    })
}

struct Face {
    normal: [f64; 3],
    neighbors: [usize; 3],
    visited: bool,
}

struct Edge {
    positions: [[u64; 3]; 2],
    corner: usize,
    reversed: bool,
}

fn adjacency<'a>(
    draw: &Primitive,
    scale: f64,
    work: &'a Work<'_, '_>,
) -> Result<Buffer<'a, Face>, PostProcessError> {
    let mut faces = Buffer::new(&work.memory);
    faces.reserve(draw.face_count())?;
    let mut edges = Buffer::new(&work.memory);
    edges.reserve(draw.corner_count())?;
    for face in 0..draw.face_count() {
        work.tick()?;
        let points = triangle(draw, face);
        let [a, b, c] = points;
        let normal = unit(offset(b, a, scale))
            .zip(unit(offset(c, a, scale)))
            .and_then(|(ab, ac)| unit(cross(ab, ac)))
            .ok_or_else(|| {
                PostProcessError::invalid("lightmap UV generation requires nondegenerate triangles")
            })?;
        faces.values.push(Face {
            normal,
            neighbors: [NO_FACE; 3],
            visited: false,
        });
        let keys = points.map(|point| point.map(canonical_f64_bits));
        for local in 0..3 {
            let mut positions = [keys[local], keys[(local + 1) % 3]];
            let reversed = positions[0] > positions[1];
            if reversed {
                positions.swap(0, 1);
            }
            edges.values.push(Edge {
                positions,
                reversed,
                corner: 3 * face + local,
            });
        }
    }
    work.sort(&mut edges.values, |a, b| a.positions.cmp(&b.positions))?;
    let mut start = 0;
    while start < edges.values.len() {
        work.tick()?;
        let mut end = start + 1;
        while end < edges.values.len()
            && edges.values[end].positions == edges.values[start].positions
        {
            work.tick()?;
            end += 1;
        }
        if let [a, b] = &edges.values[start..end]
            && a.reversed != b.reversed
        {
            let (left, right) = (a.corner / 3, b.corner / 3);
            if dot(faces.values[left].normal, faces.values[right].normal) >= MIN_NORMAL_DOT {
                faces.values[left].neighbors[a.corner % 3] = right;
                faces.values[right].neighbors[b.corner % 3] = left;
            }
        }
        start = end;
    }
    Ok(faces)
}

fn projector(
    draw: &Primitive,
    seed: usize,
    normal: [f64; 3],
    scale: f64,
) -> impl Fn(usize) -> ProjectedFace + '_ {
    let origin = triangle(draw, seed)[0];
    let axis = if normal[0].abs() < 0.8 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = unit(cross(axis, normal)).expect("selected axis yields a tangent");
    let axes = [u, cross(normal, u)];
    move |face| {
        let points = triangle(draw, face)
            .map(|p| offset(p, origin, scale))
            .map(|p| axes.map(|axis| dot(p, axis)));
        ProjectedFace::new(face, points)
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [f64; 2],
    max: [f64; 2],
}

impl Bounds {
    fn extent(self) -> [f64; 2] {
        std::array::from_fn(|axis| self.max[axis] - self.min[axis])
    }

    fn include(&mut self, other: Self) {
        for axis in 0..2 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
    }
}

struct ProjectedFace {
    index: usize,
    points: [[f64; 2]; 3],
    bounds: Bounds,
}

impl ProjectedFace {
    fn new(index: usize, points: [[f64; 2]; 3]) -> Self {
        let [a, b, c] = points;
        let bounds = Bounds {
            min: std::array::from_fn(|axis| a[axis].min(b[axis]).min(c[axis])),
            max: std::array::from_fn(|axis| a[axis].max(b[axis]).max(c[axis])),
        };
        Self {
            index,
            points,
            bounds,
        }
    }
}

struct Chart {
    faces: Range<usize>,
    bounds: Bounds,
    cell: [[u32; 2]; 2],
}

impl Chart {
    fn new(faces: Range<usize>, bounds: Bounds) -> Self {
        Self {
            faces,
            bounds,
            cell: [[0; 2]; 2],
        }
    }
}

fn project_charts(
    draw: &Primitive,
    scale: f64,
    charts: &mut Buffer<'_, Chart>,
    projected: &mut Buffer<'_, ProjectedFace>,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let mut faces = adjacency(draw, scale, work)?;
    for seed in 0..faces.values.len() {
        work.tick()?;
        if faces.values[seed].visited {
            continue;
        }
        let normal = faces.values[seed].normal;
        let project = projector(draw, seed, normal, scale);
        let first = project(seed);
        let mut bounds = first.bounds;
        let start = projected.values.len();
        projected.push(first)?;
        faces.values[seed].visited = true;
        let mut head = start;
        while head < projected.values.len() {
            work.tick()?;
            let face = projected.values[head].index;
            for neighbor in faces.values[face].neighbors {
                if neighbor != NO_FACE
                    && !faces.values[neighbor].visited
                    && dot(normal, faces.values[neighbor].normal) >= MIN_NORMAL_DOT
                {
                    let face = project(neighbor);
                    bounds.include(face.bounds);
                    projected.push(face)?;
                    faces.values[neighbor].visited = true;
                }
            }
            head += 1;
        }
        let range = start..head;
        if folded(&mut projected.values[range.clone()], bounds, work)? {
            for offset in range {
                work.tick()?;
                let index = projected.values[offset].index;
                let face = projector(draw, index, faces.values[index].normal, scale)(index);
                charts.push(Chart::new(offset..offset + 1, face.bounds))?;
                projected.values[offset] = face;
            }
        } else {
            charts.push(Chart::new(range, bounds))?;
        }
    }
    Ok(())
}

fn orient([ax, ay]: [f64; 2], [bx, by]: [f64; 2], [cx, cy]: [f64; 2]) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn separates(a: &ProjectedFace, b: &ProjectedFace) -> bool {
    (0..3).any(|i| {
        b.points
            .iter()
            .all(|&p| orient(a.points[i], a.points[(i + 1) % 3], p) <= 0.0)
    })
}

fn folded(
    faces: &mut [ProjectedFace],
    bounds: Bounds,
    work: &Work<'_, '_>,
) -> Result<bool, PostProcessError> {
    let [width, height] = bounds.extent();
    let axis = usize::from(height > width);
    let other = 1 - axis;
    work.sort(faces, |a, b| {
        a.bounds.min[axis]
            .total_cmp(&b.bounds.min[axis])
            .then(a.index.cmp(&b.index))
    })?;
    for (i, a) in faces.iter().enumerate() {
        work.tick()?;
        let [p, q, r] = a.points;
        if orient(p, q, r) <= 0.0 {
            return Ok(true);
        }
        for b in &faces[i + 1..] {
            work.tick()?;
            if a.bounds.max[axis] <= b.bounds.min[axis] {
                break;
            }
            if a.bounds.max[other] > b.bounds.min[other]
                && b.bounds.max[other] > a.bounds.min[other]
                && !separates(a, b)
                && !separates(b, a)
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn write_chart(
    chart: &Chart,
    faces: &mut [ProjectedFace],
    rows: &mut [[f32; 2]],
    resolution: u32,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let faces = &mut faces[chart.faces.clone()];
    let [min, max] = chart
        .cell
        .map(|point| point.map(|value| (f64::from(value) / f64::from(resolution)) as f32));
    // Round both edges strictly inward so even a zero-gutter chart stays inside its cell.
    let lower = min.map(f32::next_up);
    let upper = max.map(f32::next_down);
    let [w, h] = chart.bounds.extent();
    let size = w.max(h);
    if w <= 0.0 || h <= 0.0 || (0..2).any(|axis| lower[axis] >= upper[axis]) {
        return Err(PostProcessError::invalid(
            "lightmap UV chart is unrepresentable at f32 precision",
        ));
    }
    let axis_scale =
        |axis: usize, extent| (f64::from(upper[axis]) - f64::from(lower[axis])) / (extent / size);
    let scale = axis_scale(0, w).min(axis_scale(1, h));
    for face in &mut *faces {
        work.tick()?;
        let uv = face.points.map(|point| {
            std::array::from_fn(|axis| {
                let fraction = (point[axis] - chart.bounds.min[axis]) / size;
                ((f64::from(lower[axis]) + fraction * scale) as f32).clamp(lower[axis], upper[axis])
            })
        });
        rows[3 * face.index..3 * face.index + 3].copy_from_slice(&uv);
        *face = ProjectedFace::new(face.index, uv.map(|point| point.map(f64::from)));
    }
    if folded(faces, chart.bounds, work)? {
        return Err(PostProcessError::invalid(
            "lightmap UV chart loses area or overlaps at f32 precision",
        ));
    }
    Ok(())
}
