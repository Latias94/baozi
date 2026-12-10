use baozi_core::{AttributeDomain, Primitive, TexcoordValues};
use earcut::Earcut;

use super::{
    PackUvs, UvTexelDensity,
    budget::{Buffer, Groups, Work, exhausted},
};
use crate::{
    PostProcessError,
    passes::{
        normals::{cross, sub},
        topology::{checked_vertex, finite_position},
        triangulate::triangulate_face,
    },
};

pub(super) const UNUSED: usize = usize::MAX;

pub(super) struct Geometry<'a> {
    pub corner_islands: Buffer<'a, usize>,
    pub triangles: Buffer<'a, [usize; 3]>,
}

#[derive(Clone, Copy, Default)]
struct ScaledSum {
    mantissa: f64,
    exp2: i32,
}

impl ScaledSum {
    fn add(&mut self, value: f64, exp2: i32) {
        if value <= 0.0 || !value.is_finite() {
            return;
        }
        let (m, e) = normalize_pow2(value, exp2);
        if self.mantissa == 0.0 {
            self.mantissa = m;
            self.exp2 = e;
            return;
        }
        if e >= self.exp2 {
            let diff = e.saturating_sub(self.exp2);
            let shifted = if diff >= 1022 {
                0.0
            } else {
                scale_pow2(self.mantissa, -diff)
            };
            let (nm, ne) = normalize_pow2(m + shifted, e);
            self.mantissa = nm;
            self.exp2 = ne;
        } else {
            let diff = self.exp2.saturating_sub(e);
            let shifted = if diff >= 1022 {
                0.0
            } else {
                scale_pow2(m, -diff)
            };
            let (nm, ne) = normalize_pow2(self.mantissa + shifted, self.exp2);
            self.mantissa = nm;
            self.exp2 = ne;
        }
    }

    fn sqrt(self) -> Option<(f64, i32)> {
        if self.mantissa <= 0.0 || !self.mantissa.is_finite() {
            return None;
        }
        let (m, e) = if self.exp2 & 1 != 0 {
            (self.mantissa * 2.0, self.exp2 - 1)
        } else {
            (self.mantissa, self.exp2)
        };
        Some(normalize_pow2(m.sqrt(), e / 2))
    }
}

fn split_pow2(value: f64) -> (f64, i32) {
    debug_assert!(value > 0.0 && value.is_finite());
    let mut v = value;
    let mut bias = 0i32;
    if v < f64::MIN_POSITIVE {
        v *= f64::from_bits(((1023 + 64) as u64) << 52);
        bias = -64;
    }
    let exp = (((v.to_bits() >> 52) & 0x7ff) as i32) - 1023;
    let mantissa = f64::from_bits((v.to_bits() & ((1u64 << 52) - 1)) | (1023u64 << 52));
    (mantissa, exp + bias)
}

fn normalize_pow2(value: f64, exp2: i32) -> (f64, i32) {
    let (m, e) = split_pow2(value);
    (m, exp2.saturating_add(e))
}

pub(super) fn scale_pow2(mut value: f64, mut exp2: i32) -> f64 {
    while exp2 > 512 {
        value *= f64::from_bits(((1023 + 512) as u64) << 52);
        exp2 -= 512;
    }
    while exp2 < -512 {
        value *= f64::from_bits(((1023 - 512) as u64) << 52);
        exp2 += 512;
    }
    if exp2 != 0 {
        value *= f64::from_bits(((1023 + exp2) as u64) << 52);
    }
    value
}

fn scaled_triangle_area_3d(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> (f64, i32) {
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let max_e = e1
        .into_iter()
        .chain(e2)
        .fold(0.0_f64, |acc, v| acc.max(v.abs()));
    if max_e == 0.0 || !max_e.is_finite() {
        return (0.0, 0);
    }
    let (_, exp) = split_pow2(max_e);
    let s1 = e1.map(|v| scale_pow2(v, -exp));
    let s2 = e2.map(|v| scale_pow2(v, -exp));
    let [x, y, z] = cross(s1, s2);
    (x.hypot(y).hypot(z), exp.saturating_mul(2))
}

pub(in crate::passes) struct Island {
    pub group: usize,
    pub bounds: Bounds,
    pub density: f64,
    pub density_exp2: i32,
    area_uv: f64,
    area_3d: ScaledSum,
}

impl Island {
    pub(in crate::passes) fn from_weighted_bounds(bounds: Bounds, density: f64) -> Self {
        Self {
            group: 0,
            bounds,
            density,
            density_exp2: 0,
            area_uv: 0.0,
            area_3d: ScaledSum::default(),
        }
    }

    pub fn extent_shifted(&self, ref_exp2: i32) -> [f64; 2] {
        let shift = self.density_exp2.saturating_sub(ref_exp2);
        self.bounds
            .extent()
            .map(|length| scale_pow2(length * self.density, shift))
    }
}

#[derive(Clone, Copy)]
pub(in crate::passes) struct Bounds {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Bounds {
    fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        }
    }

    fn include(&mut self, uv: [f32; 2]) {
        for (axis, value) in uv.map(f64::from).into_iter().enumerate() {
            self.min[axis] = self.min[axis].min(value);
            self.max[axis] = self.max[axis].max(value);
        }
    }

    pub fn extent(self) -> [f64; 2] {
        std::array::from_fn(|axis| self.max[axis] - self.min[axis])
    }
}

#[derive(Clone, Copy)]
enum Face {
    Triangle([usize; 3]),
    Polygon { start: usize, len: usize },
}

impl Face {
    fn len(self) -> usize {
        match self {
            Self::Triangle(_) => 3,
            Self::Polygon { len, .. } => len,
        }
    }

    fn corner(self, i: usize) -> usize {
        match self {
            Self::Triangle(corners) => corners[i],
            Self::Polygon { start, .. } => start + i,
        }
    }
}

fn faces(draw: &Primitive) -> impl Iterator<Item = Face> + '_ {
    let mut start = 0;
    (0..draw.face_count()).map(move |face| {
        if let Some(sizes) = &draw.polygon_face_sizes {
            let len = sizes[face] as usize;
            let face = Face::Polygon { start, len };
            start += len;
            face
        } else {
            Face::Triangle(
                draw.triangle_corners(face)
                    .expect("validated surface topology"),
            )
        }
    })
}

pub(super) fn source_uv(values: &TexcoordValues, row: usize) -> [f32; 2] {
    match values {
        TexcoordValues::Vec2(values) => values[row],
        TexcoordValues::Vec3(values) => {
            let [u, v, _] = values[row];
            [u, v]
        }
        _ => unreachable!("validated UV encoding"),
    }
}

#[derive(Clone, Copy)]
struct Corner {
    vertex: usize,
    uv: [f32; 2],
}

struct Edge {
    vertices: [usize; 2],
    corners: [usize; 2],
    face: usize,
}

fn join_faces(
    draw: &Primitive,
    corners: &[Corner],
    groups: &mut Groups<'_>,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    // A non-indexed list or polygon ring has no shared vertex IDs. Strips and fans can
    // still share a literal input corner, even when their vertex stream is implicit.
    if draw.indices.is_none()
        && !matches!(
            draw.topology,
            baozi_core::TopologyKind::TriangleStrip | baozi_core::TopologyKind::TriangleFan
        )
    {
        return Ok(());
    }
    let mut edges = work.buffer();
    for (face_index, face) in faces(draw).enumerate() {
        for i in 0..face.len() {
            work.tick(1)?;
            let mut edge = [face.corner(i), face.corner((i + 1) % face.len())];
            let mut vertices = edge.map(|corner| corners[corner].vertex);
            if vertices[0] > vertices[1] {
                vertices.swap(0, 1);
                edge.swap(0, 1);
            }
            if vertices[0] != vertices[1] {
                edges.push(Edge {
                    vertices,
                    corners: edge,
                    face: face_index,
                })?;
            }
        }
    }
    work.sort(&mut edges, |a, b| a.vertices.cmp(&b.vertices))?;
    let mut start = 0;
    while start < edges.len() {
        let mut end = start + 1;
        while end < edges.len() && edges[start].vertices == edges[end].vertices {
            work.tick(1)?;
            end += 1;
        }
        work.tick(1)?;
        if let [a, b] = &edges[start..end]
            && a.face != b.face
            && a.corners.map(|corner| corners[corner].uv)
                == b.corners.map(|corner| corners[corner].uv)
        {
            groups.join(a.face, b.face);
        }
        start = end;
    }
    Ok(())
}

pub(super) fn extract<'a>(
    draw: &Primitive,
    group: usize,
    pass: PackUvs,
    islands: &mut Buffer<'_, Island>,
    work: &'a Work<'_, '_>,
) -> Result<Geometry<'a>, PostProcessError> {
    let source = &draw.texcoords[pass.source_set as usize];
    if source.values.len() != draw.domain_len(source.domain) {
        return Err(PostProcessError::invalid(
            "UV packing source row count does not match its attribute domain",
        ));
    }
    if !matches!(
        source.values,
        TexcoordValues::Vec2(_) | TexcoordValues::Vec3(_)
    ) {
        return Err(PostProcessError::invalid(
            "UV packing encountered an unsupported UV encoding",
        ));
    }
    if source.domain == AttributeDomain::Face {
        return Err(PostProcessError::invalid(
            "UV packing encountered zero UV area in a constant Face-domain channel",
        ));
    }
    let mut corners = work.buffer();
    corners.reserve_exact(draw.corner_count())?;
    for corner in 0..draw.corner_count() {
        work.tick(1)?;
        let vertex = checked_vertex(draw, corner)?;
        let row = match source.domain {
            AttributeDomain::Vertex => vertex,
            AttributeDomain::Corner => corner,
            _ => {
                return Err(PostProcessError::invalid(
                    "UV packing encountered an unsupported UV domain",
                ));
            }
        };
        let uv = source_uv(&source.values, row);
        if !uv.into_iter().all(f32::is_finite) {
            return Err(PostProcessError::invalid(
                "UV packing encountered a non-finite source UV",
            ));
        }
        corners.push(Corner { vertex, uv })?;
    }
    let mut groups = Groups::new(draw.face_count(), work)?;
    join_faces(draw, &corners, &mut groups, work)?;
    let mut root_islands = work.filled(draw.face_count(), UNUSED)?;
    let mut corner_islands = work.filled(draw.corner_count(), UNUSED)?;
    let mut triangles = work.buffer();
    let first_island = islands.len();
    for (index, face) in faces(draw).enumerate() {
        work.tick(1)?;
        let root = groups.root(index);
        if root_islands[root] == UNUSED {
            if islands.len() == work.limits.max_islands {
                return Err(exhausted("max_islands"));
            }
            root_islands[root] = islands.len();
            islands.push(Island {
                group,
                bounds: Bounds::empty(),
                density: 1.0,
                density_exp2: 0,
                area_uv: 0.0,
                area_3d: ScaledSum::default(),
            })?;
        }
        let island_index = root_islands[root];
        let island = &mut islands[island_index];
        for i in 0..face.len() {
            work.tick(1)?;
            let corner = face.corner(i);
            if corner_islands[corner] != UNUSED && corner_islands[corner] != island_index {
                return Err(PostProcessError::invalid(
                    "UV packing cannot represent separate islands sharing a strip or fan corner; triangulate first",
                ));
            }
            corner_islands[corner] = island_index;
            island.bounds.include(corners[corner].uv);
        }
        let mut add_triangle = |indices: [usize; 3]| -> Result<(), PostProcessError> {
            work.tick(1)?;
            let [a, b, c] = indices.map(|index| corners[index].uv);
            let uv_area = orient(a, b, c).abs();
            if uv_area == 0.0 {
                return Err(PostProcessError::invalid(
                    "UV packing encountered a triangle with zero UV area",
                ));
            }
            island.area_uv += uv_area;
            let [a, b, c] = [
                finite_position(draw, corners[indices[0]].vertex)?,
                finite_position(draw, corners[indices[1]].vertex)?,
                finite_position(draw, corners[indices[2]].vertex)?,
            ];
            if pass.texel_density == UvTexelDensity::NormalizeMeshLocalArea {
                let (mag, exp2) = scaled_triangle_area_3d(a, b, c);
                island.area_3d.add(mag, exp2);
            }
            triangles.push(indices)
        };
        match face {
            Face::Triangle(indices) => add_triangle(indices)?,
            Face::Polygon { start, len } => {
                polygon(draw, &corners, start, len, work, add_triangle)?
            }
        }
    }
    let geometry = Geometry {
        corner_islands,
        triangles,
    };
    verify_triangles(
        &geometry,
        |corner| corners[corner].uv,
        None::<fn(usize) -> [f32; 2]>,
        work,
    )?;
    for island in &mut islands[first_island..] {
        work.tick(1)?;
        if pass.texel_density == UvTexelDensity::NormalizeMeshLocalArea {
            let Some((linear_m, linear_e)) = island.area_3d.sqrt() else {
                return Err(PostProcessError::invalid(
                    "UV packing encountered zero or unrepresentable mesh-local island area",
                ));
            };
            let uv_sqrt = island.area_uv.sqrt();
            if !uv_sqrt.is_finite() || uv_sqrt <= 0.0 {
                return Err(PostProcessError::invalid(
                    "UV packing encountered zero or unrepresentable mesh-local island area",
                ));
            }
            let (uv_m, uv_e) = split_pow2(uv_sqrt);
            let (dm, de) = normalize_pow2(linear_m / uv_m, linear_e.saturating_sub(uv_e));
            island.density = dm;
            island.density_exp2 = de;
        }
        if !island
            .bounds
            .extent()
            .into_iter()
            .all(|size| size.is_finite() && size > 0.0)
            || !island.density.is_finite()
            || island.density <= 0.0
        {
            return Err(PostProcessError::invalid(
                "UV packing encountered zero or unrepresentable mesh-local island area",
            ));
        }
    }
    Ok(geometry)
}

fn polygon(
    draw: &Primitive,
    corners: &[Corner],
    start: usize,
    len: usize,
    work: &Work<'_, '_>,
    mut add_triangle: impl FnMut([usize; 3]) -> Result<(), PostProcessError>,
) -> Result<(), PostProcessError> {
    // Ear clipping can compare every corner with every other corner. Bound that call before
    // handing it to the shared triangulator, including its private Earcut working storage.
    work.tick(
        len.checked_mul(len)
            .ok_or_else(|| exhausted("max_comparisons"))?,
    )?;
    let _earcut = work.charge(
        len.checked_mul(512)
            .ok_or_else(|| exhausted("max_scratch_bytes"))?,
    )?;
    let mut points = work.buffer();
    points.reserve_exact(len)?;
    for corner in &corners[start..start + len] {
        work.tick(1)?;
        points.push(finite_position(draw, corner.vertex)?)?;
    }
    let mut triangles = Vec::new();
    triangles.try_reserve_exact(3 * len)?;
    triangulate_face(
        &mut points,
        &mut Earcut::new(),
        &mut triangles,
        work.context,
    )?;
    if triangles.is_empty() {
        return Err(PostProcessError::invalid(
            "UV packing could not triangulate a polygon face",
        ));
    }
    for &triangle in triangles.as_chunks::<3>().0 {
        add_triangle(triangle.map(|corner| start + corner))?;
    }
    Ok(())
}

struct TriangleBounds {
    index: usize,
    island: usize,
    bounds: Bounds,
    winding: f64,
}

pub(super) fn verify_triangles(
    geometry: &Geometry<'_>,
    uv: impl Fn(usize) -> [f32; 2],
    source: Option<impl Fn(usize) -> [f32; 2]>,
    work: &Work<'_, '_>,
) -> Result<(), PostProcessError> {
    let mut ordered = work.buffer();
    ordered.reserve_exact(geometry.triangles.len())?;
    for (index, &triangle) in geometry.triangles.iter().enumerate() {
        work.tick(1)?;
        let [a, b, c] = triangle.map(&uv);
        let winding = orient(a, b, c);
        if winding == 0.0
            || source.as_ref().is_some_and(|source| {
                let [a, b, c] = triangle.map(source);
                orient(a, b, c).is_sign_positive() != winding.is_sign_positive()
            })
        {
            return Err(PostProcessError::invalid(
                "UV packing lost triangle area or orientation at f32 precision",
            ));
        }
        let mut bounds = Bounds::empty();
        for point in [a, b, c] {
            bounds.include(point);
        }
        ordered.push(TriangleBounds {
            index,
            island: geometry.corner_islands[triangle[0]],
            bounds,
            winding,
        })?;
    }
    work.sort(&mut ordered, |a, b| {
        a.island
            .cmp(&b.island)
            .then_with(|| a.bounds.min[0].total_cmp(&b.bounds.min[0]))
            .then_with(|| a.index.cmp(&b.index))
    })?;
    for (i, a) in ordered.iter().enumerate() {
        work.tick(1)?;
        for b in &ordered[i + 1..] {
            work.tick(1)?;
            if a.island != b.island || a.bounds.max[0] <= b.bounds.min[0] {
                break;
            }
            if a.bounds.max[1] <= b.bounds.min[1] || b.bounds.max[1] <= a.bounds.min[1] {
                continue;
            }
            let first = geometry.triangles[a.index].map(&uv);
            let second = geometry.triangles[b.index].map(&uv);
            if !separates(first, second, a.winding) && !separates(second, first, b.winding) {
                return Err(PostProcessError::invalid(
                    "UV packing found overlapping triangles inside an island",
                ));
            }
        }
    }
    Ok(())
}

// Two convex triangles have disjoint interiors if one edge's exterior closed half-plane
// contains the other triangle. Shared vertices and edges are allowed.
fn separates(a: [[f32; 2]; 3], b: [[f32; 2]; 3], winding: f64) -> bool {
    (0..3).any(|i| {
        b.into_iter()
            .all(|p| orient(a[i], a[(i + 1) % 3], p) * winding <= 0.0)
    })
}

fn orient(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f64 {
    if a == b || b == c || c == a {
        return 0.0;
    }
    let [[ax, ay], [bx, by], [cx, cy]] = [a, b, c].map(|point| point.map(f64::from));
    let left = (bx - ax) * (cy - ay);
    let right = (by - ay) * (cx - ax);
    let det = left - right;
    if det.abs() > (left.abs() + right.abs()) * (8.0 * f64::EPSILON) {
        return det;
    }
    // A product of two f32 coordinates is exact in f64. Sum the six signed products as a
    // floating-point expansion when cancellation makes the fast orientation sign uncertain.
    let mut expansion = [0.0; 6];
    for (i, mut carry) in [ax * by, bx * cy, cx * ay, -ay * bx, -by * cx, -cy * ax]
        .into_iter()
        .enumerate()
    {
        for component in &mut expansion[..i] {
            let sum = carry + *component;
            let rounded_component = sum - carry;
            *component = (carry - (sum - rounded_component)) + (*component - rounded_component);
            carry = sum;
        }
        expansion[i] = carry;
    }
    expansion.into_iter().sum()
}
