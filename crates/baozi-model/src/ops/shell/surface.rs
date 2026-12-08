use std::collections::{BTreeMap, btree_map::Entry};
use std::f64::consts::FRAC_1_SQRT_2;

use super::opening::Openings;
use crate::budget::product;
use crate::csg::CsgControl;
use crate::math::{Vec3D, canonical_float, cross, dot, length, normalize, sub};
use crate::mesh::{EdgeId, FaceId, PolyMesh, VertId, canonical_edge};
use crate::{ModelError, ModelLedger};

#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub(super) normal: Vec3D,
    pub(super) fixed: bool,
    pub(super) group: u32,
}

pub(super) struct Triangle {
    pub(super) corners: [u32; 3],
    pub(super) normal: Vec3D,
}

type TriangleEdge = ([VertId; 2], Vec3D, u32);

pub(super) struct Surface {
    pub(super) faces: Vec<Vec<Triangle>>,
    pub(super) planes: Vec<Vec<Plane>>,
    pub(super) sharp: Vec<bool>,
    edges: Vec<TriangleEdge>,
    fillet_bands: Vec<Option<[u64; 2]>>,
}

impl Surface {
    pub(super) fn new(
        mesh: &PolyMesh,
        opening: &Openings,
        retained_triangles: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let nf = mesh.faces.len();
        let nv = mesh.positions.len();
        let triangles = mesh.half_edges().len() - 2 * nf;
        let edge_uses = product(3, retained_triangles)?;
        ledger.charge_buffer(nf, size_of::<Vec<Triangle>>())?;
        ledger.charge_buffer(
            nv,
            size_of::<Vec<Plane>>() + size_of::<usize>() + size_of::<bool>(),
        )?;
        ledger.charge_buffer(triangles, size_of::<Triangle>() + 3 * size_of::<Plane>())?;
        ledger.charge_buffer(edge_uses, size_of::<TriangleEdge>())?;
        ledger.charge_work(product(
            edge_uses,
            1 + edge_uses.checked_ilog2().unwrap_or(0) as usize,
        )?)?;
        let max_corners = mesh
            .faces
            .iter()
            .map(|face| face.corners.len())
            .max()
            .unwrap_or(0);
        ledger.charge_buffer(max_corners, 256)?;
        ledger.charge_work(product(6, triangles)?)?;
        let mut faces = Vec::with_capacity(nf);
        let mut counts = vec![0; nv];
        let mut edges = Vec::with_capacity(edge_uses);
        for (i, face) in mesh.faces.iter().enumerate() {
            control.check()?;
            let id = FaceId(i as u32);
            let n = face.corners.len();
            let retained = opening.normal(i).is_none();
            ledger.charge_work(if mesh.has_tessellation(id) {
                n
            } else {
                product(n, n)?
            })?;
            let mut local = Vec::with_capacity(n - 2);
            for triangle in mesh.triangulate_face_with_control(id, control)? {
                control.check()?;
                let corners = triangle.map(|c| face.corners[c]);
                let normal =
                    normalize(mesh.triangle_area_vector(id, corners)?).expect("valid area");
                let vertices = corners.map(|corner| corner.vertex);
                for j in 0..3 {
                    counts[vertices[j].0 as usize] += 1;
                    if retained {
                        let edge = canonical_edge(vertices[j], vertices[(j + 1) % 3]);
                        edges.push((edge, normal, face.meta.smoothing_group));
                    }
                }
                local.push(Triangle {
                    corners: triangle.map(|c| c as u32),
                    normal,
                });
            }
            faces.push(local);
        }
        let mut planes = Vec::with_capacity(nv);
        for count in counts {
            control.check()?;
            planes.push(Vec::with_capacity(count));
        }
        for (i, triangles) in faces.iter().enumerate() {
            let face = &mesh.faces[i];
            let fixed = opening.normal(i);
            for triangle in triangles {
                control.check()?;
                let plane = Plane {
                    normal: fixed.unwrap_or(triangle.normal),
                    fixed: fixed.is_some(),
                    group: face.meta.smoothing_group,
                };
                for c in triangle.corners {
                    planes[face.corners[c as usize].vertex.0 as usize].push(plane);
                }
            }
        }
        // Use delivered sides, including diagonals inside explicitly tessellated faces.
        control.check()?;
        edges.sort_unstable_by_key(|entry| entry.0);
        let mut sharp = vec![false; nv];
        for adjacent in edges.chunk_by(|a, b| a.0 == b.0) {
            control.check()?;
            let (edge, normal, group) = adjacent[0];
            // A tessellated fillet can have steep diagonals within its smooth
            // group. Keep the crease guard where neither face promises continuity.
            let sharp_bend = adjacent.get(1).is_some_and(|&(_, other, other_group)| {
                (group == 0 || group != other_group)
                    && dot(normal, other) + 8. * f64::EPSILON < FRAC_1_SQRT_2
            });
            if sharp_bend || mesh.hard_edges().contains(&edge) {
                for v in edge {
                    sharp[v.0 as usize] = true;
                }
            }
        }
        let fillet_bands = if opening.edges == 0 {
            fillet_supports(mesh, &faces, &mut planes, &sharp, ledger, control)?
        } else {
            Vec::new()
        };
        Ok(Self {
            faces,
            planes,
            sharp,
            edges,
            fillet_bands,
        })
    }

    pub(super) fn edges(&self) -> impl Iterator<Item = [VertId; 2]> + '_ {
        self.edges
            .chunk_by(|a, b| a.0 == b.0)
            .map(|group| group[0].0)
    }

    pub(super) fn fillet_triangles(
        &self,
        mesh: &PolyMesh,
        layers: &super::Layers,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<Option<[VertId; 3]>>, ModelError> {
        let mut patches = BTreeMap::<_, FilletPatch>::new();
        let search = self.fillet_bands.len().checked_ilog2().unwrap_or(0) as usize + 1;
        for (index, &band) in self.fillet_bands.iter().enumerate() {
            control.check()?;
            ledger.charge_work(search)?;
            let Some(band) = band else { continue };
            let triangle = std::array::from_fn(|i| mesh.faces[index].corners[i].vertex);
            let sign = self.faces[index][0].normal[1].signum();
            if !valid_band_triangle(mesh, layers, triangle, sign)
                && let Entry::Vacant(entry) = patches.entry(band)
            {
                ledger.charge_memory(size_of::<FilletPatch>() + 48)?;
                entry.insert(FilletPatch::default());
            }
        }
        if patches.is_empty() {
            return Ok(Vec::new());
        }
        ledger.charge_buffer(self.fillet_bands.len(), 2 * size_of::<usize>())?;
        for (index, band) in self.fillet_bands.iter().enumerate() {
            control.check()?;
            ledger.charge_work(search)?;
            if let Some(patch) = band.and_then(|key| patches.get_mut(&key)) {
                patch.faces.push(index);
            }
        }
        for edge in mesh.half_edges() {
            control.check()?;
            ledger.charge_work(2 * search)?;
            let band = self.fillet_bands[edge.face.0 as usize];
            let Some(patch) = band.and_then(|key| patches.get_mut(&key)) else {
                continue;
            };
            let twin = mesh.half_edges()[edge.twin.expect("closed source").0 as usize];
            if self.fillet_bands[twin.face.0 as usize] == band {
                if !mesh
                    .edge_marks(canonical_edge(edge.origin, edge.destination))
                    .is_empty()
                {
                    return Ok(Vec::new());
                }
                continue;
            }
            ledger.charge_memory(2 * size_of::<VertId>() + 32)?;
            if patch
                .boundary
                .insert(edge.origin, edge.destination)
                .is_some()
            {
                return Ok(Vec::new());
            }
        }
        ledger.charge_buffer(self.fillet_bands.len(), size_of::<Option<[VertId; 3]>>())?;
        let mut replacements = vec![None; self.fillet_bands.len()];
        for patch in patches.into_values() {
            control.check()?;
            let first = patch.faces[0];
            for &index in &patch.faces {
                control.check()?;
                if !matching_fillet_faces(mesh, first, index, ledger)? {
                    return Ok(Vec::new());
                }
            }
            let sign = self.faces[first][0].normal[1].signum();
            let Some(triangles) = patch.triangulate(mesh, layers, sign, ledger, control)? else {
                return Ok(Vec::new());
            };
            for (index, triangle) in patch.faces.into_iter().zip(triangles) {
                control.check()?;
                replacements[index] = Some(triangle);
            }
        }
        Ok(replacements)
    }
}

#[derive(Default)]
struct FilletPatch {
    faces: Vec<usize>,
    boundary: BTreeMap<VertId, VertId>,
}

impl FilletPatch {
    fn triangulate(
        &self,
        mesh: &PolyMesh,
        layers: &super::Layers,
        sign: f64,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Option<Vec<[VertId; 3]>>, ModelError> {
        let count = self.faces.len();
        if self.boundary.len() != count {
            return Ok(None);
        }
        ledger.charge_buffer(count, 4 * size_of::<VertId>() + 48)?;
        ledger.charge_work(product(
            count,
            count.checked_ilog2().unwrap_or(0) as usize + 1,
        )?)?;
        let mut boundary = self.boundary.clone();
        let mut rings = [Vec::new(), Vec::new()];
        for ring in &mut rings {
            let Some((start, mut next)) = boundary.pop_first() else {
                return Ok(None);
            };
            ring.push(start);
            while next != start {
                control.check()?;
                ring.push(next);
                let Some(destination) = boundary.remove(&next) else {
                    return Ok(None);
                };
                next = destination;
            }
        }
        let [left, mut right] = rings;
        if !(boundary.is_empty() && left.len() >= 3 && right.len() >= 3) {
            return Ok(None);
        }
        right.reverse();
        let point = |v: VertId| mesh.positions[v.0 as usize];
        let distance = |a, b| length(sub(point(a), point(b)));
        let mut best = (f64::INFINITY, 0);
        for (i, &b) in right.iter().enumerate() {
            control.check()?;
            let d = distance(left[0], b);
            if d < best.0 {
                best = (d, i);
            }
        }
        right.rotate_left(best.1);
        let [m, n] = [left.len(), right.len()];
        let vertex = |i, j| (left[i % m], right[j % n]);
        let from_left = |i, j| {
            let (a, b) = vertex(i, j);
            [left[(i - 1) % m], a, b]
        };
        let from_right = |i, j| {
            let (a, b) = vertex(i, j);
            [a, b, right[(j - 1) % n]]
        };
        // A strip triangulation advances one contour at a time. Keep choices
        // valid at both ends of the offset and prefer short cross-ring edges.
        let cells = product(m + 1, n + 1)?;
        ledger.charge_buffer(cells, size_of::<(f64, bool)>())?;
        ledger.charge_work(product(cells, 8)?)?;
        let mut path = vec![(f64::INFINITY, false); cells];
        let cell = |i, j| i * (n + 1) + j;
        path[0] = (0.0, false);
        for i in 0..=m {
            for j in 0..=n {
                control.check()?;
                if i == 0 && j == 0 {
                    continue;
                }
                let (a, b) = vertex(i, j);
                let cost = distance(a, b);
                let mut best = (f64::INFINITY, false);
                for (advance_left, can_advance) in [(true, i > 0), (false, j > 0)] {
                    if !can_advance {
                        continue;
                    }
                    let prior = cell(
                        i - usize::from(advance_left),
                        j - usize::from(!advance_left),
                    );
                    let cost = path[prior].0 + cost;
                    let triangle = if advance_left {
                        from_left(i, j)
                    } else {
                        from_right(i, j)
                    };
                    if cost < best.0 && valid_band_triangle(mesh, layers, triangle, sign) {
                        best = (cost, advance_left);
                    }
                }
                path[cell(i, j)] = best;
            }
        }
        if !path[cell(m, n)].0.is_finite() {
            return Ok(None);
        }
        ledger.charge_buffer(count, size_of::<[VertId; 3]>())?;
        let mut triangles = Vec::with_capacity(count);
        let (mut i, mut j) = (m, n);
        while i + j > 0 {
            control.check()?;
            if path[cell(i, j)].1 {
                triangles.push(from_left(i, j));
                i -= 1;
            } else {
                triangles.push(from_right(i, j));
                j -= 1;
            }
        }
        Ok(Some(triangles))
    }
}

fn matching_fillet_faces(
    mesh: &PolyMesh,
    left: usize,
    right: usize,
    ledger: &mut ModelLedger,
) -> Result<bool, ModelError> {
    let [a, b] = [left, right].map(|i| &mesh.faces[i].meta);
    ledger.charge_work(a.tags.len() + b.tags.len() + a.origins.len() + b.origins.len())?;
    Ok(a.material == b.material
        && a.tags == b.tags
        && a.origins == b.origins
        && a.uv_scale_mode == b.uv_scale_mode
        && a.uv_basis.is_some()
        && b.uv_basis.is_some()
        && a.smoothing_group == b.smoothing_group)
}

fn valid_band_triangle(
    mesh: &PolyMesh,
    layers: &super::Layers,
    triangle: [VertId; 3],
    sign: f64,
) -> bool {
    let area = |[a, b, c]: [Vec3D; 3]| cross(sub(b, a), sub(c, a));
    let before = area(triangle.map(|v| mesh.positions[v.0 as usize]));
    before[1] * sign > 0.0
        && [false, true].into_iter().all(|inner| {
            let after = area(triangle.map(|v| layers.point(layers.vertex(v, inner))));
            after[1] * sign > 0.0 && dot(before, after) > 0.0
        })
}

#[derive(Clone, Copy)]
struct FilletFace {
    levels: [f64; 2],
    axial: f64,
    bevel: bool,
}

impl FilletFace {
    fn above(self, level: f64) -> bool {
        if self.levels[0] != self.levels[1] {
            return level == self.levels[0];
        }
        self.axial > 0.0
    }
}

#[derive(Clone, Copy)]
struct Band {
    opposite: f64,
    width: f64,
    axial: f64,
}

// Extrusion fillets are triangulated annular strips. Some ears lie entirely
// on one intermediate ring. Their horizontal normals and the normals of long
// diagonal cuts are poor thickness constraints. Offset the actual contours
// using a common meridian slope per strip to keep those ears from folding.
fn fillet_supports(
    mesh: &PolyMesh,
    faces: &[Vec<Triangle>],
    planes: &mut [Vec<Plane>],
    sharp: &[bool],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<Option<[u64; 2]>>, ModelError> {
    let Some(bevel) = mesh.tags.get("bevel_face") else {
        return Ok(Vec::new());
    };
    let (Some(side), Some(top), Some(bottom)) = (
        mesh.tags.get("side"),
        mesh.tags.get("cap_top"),
        mesh.tags.get("cap_bottom"),
    ) else {
        return Ok(Vec::new());
    };
    let level_key = |level, above| (canonical_float(level).to_bits(), above);
    let sort = mesh.faces.len().checked_ilog2().unwrap_or(0) as usize + 1;
    ledger.charge_buffer(mesh.faces.len(), size_of::<FilletFace>())?;
    ledger.charge_buffer(mesh.faces.len(), 2 * (size_of::<Band>() + 48))?;
    let mut bands = BTreeMap::<_, Band>::new();
    let mut sections = Vec::with_capacity(mesh.faces.len());
    for (face, triangles) in mesh.faces.iter().zip(faces) {
        control.check()?;
        ledger.charge_work(face.corners.len() + face.meta.tags.len() + 2 * sort)?;
        let axial = triangles[0].normal[1];
        let bevel = face.meta.smoothing_group != 0 && face.meta.tags.contains(&bevel);
        let wall = face.meta.tags.contains(&side) && axial.abs() <= 1e-12;
        let cap = [top, bottom].iter().any(|tag| face.meta.tags.contains(tag));
        let mut levels = [f64::INFINITY, f64::NEG_INFINITY];
        for corner in &face.corners {
            let y = mesh.positions[corner.vertex.0 as usize][1];
            levels = [levels[0].min(y), levels[1].max(y)];
        }
        if !(bevel && face.corners.len() == 3 || wall || cap && levels[0] == levels[1]) {
            return Ok(Vec::new());
        }
        sections.push(FilletFace {
            levels,
            axial,
            bevel,
        });
        if levels[0] == levels[1] {
            continue;
        }
        let mut width: f64 = 0.0;
        for (&a, &b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
            let [a, b] = [a, b].map(|c| mesh.positions[c.vertex.0 as usize]);
            if a[1] == b[1] {
                width = width.max(length(sub(a, b)));
            }
        }
        for (i, level) in levels.into_iter().enumerate() {
            let opposite = levels[1 - i];
            let entry = bands.entry(level_key(level, i == 0)).or_insert(Band {
                opposite,
                width,
                axial,
            });
            if entry.opposite != opposite {
                return Ok(Vec::new());
            }
            // A long contour edge gives the most stable slope for the strip.
            if width > entry.width {
                *entry = Band {
                    opposite,
                    width,
                    axial,
                };
            }
        }
    }
    ledger.charge_buffer(planes.len(), size_of::<(u8, [Vec3D; 4])>())?;
    let mut contours = vec![(0_u8, [[0.0; 3]; 4]); planes.len()];
    ledger.charge_work(product(mesh.edges().len(), 2 * sort + 1)?)?;
    for (i, edge) in mesh.edges().iter().enumerate() {
        control.check()?;
        let [a, b] = edge.vertices.map(|v| mesh.positions[v.0 as usize]);
        if a[1] != b[1] {
            continue;
        }
        let ids = mesh
            .edge_half_edges(EdgeId(i as u32))
            .expect("edge incidences");
        let [first, second] = [ids[0], ids[1]].map(|id| mesh.half_edges()[id.0 as usize]);
        let [left, right] = [first, second].map(|h| sections[h.face.0 as usize]);
        if !(left.bevel || right.bevel) || left.above(a[1]) == right.above(a[1]) {
            continue;
        }
        let upper = if left.above(a[1]) { first } else { second };
        let [x, _, z] = sub(
            mesh.positions[upper.destination.0 as usize],
            mesh.positions[upper.origin.0 as usize],
        );
        let Some([nx, _, nz]) = normalize([-z, 0.0, x]) else {
            return Ok(Vec::new());
        };
        let mut normals = [[0.0; 3]; 2];
        for (normal, section) in normals.iter_mut().zip([left, right]) {
            let y = if section.bevel {
                let Some(band) = bands.get(&level_key(a[1], section.above(a[1]))) else {
                    return Ok(Vec::new());
                };
                band.axial
            } else {
                section.axial
            };
            let radial = (1.0 - y * y).max(0.0).sqrt();
            *normal = [nx * radial, y, nz * radial];
        }
        for vertex in edge.vertices {
            let index = vertex.0 as usize;
            let (count, supports) = &mut contours[index];
            if *count == 2 || sharp[index] {
                return Ok(Vec::new());
            }
            let start = 2 * usize::from(*count);
            supports[start..start + 2].copy_from_slice(&normals);
            *count += 1;
        }
    }
    ledger.charge_buffer(sections.len(), size_of::<Option<[u64; 2]>>())?;
    let mut face_bands = Vec::with_capacity(sections.len());
    for (face, section) in mesh.faces.iter().zip(sections) {
        control.check()?;
        ledger.charge_work(face.corners.len() + sort)?;
        if section.bevel
            && face
                .corners
                .iter()
                .any(|c| contours[c.vertex.0 as usize].0 != 2)
        {
            return Ok(Vec::new());
        }
        let mut levels = section.levels;
        if section.bevel && levels[0] == levels[1] {
            let Some(band) = bands.get(&level_key(levels[0], section.above(levels[0]))) else {
                return Ok(Vec::new());
            };
            levels = [levels[0].min(band.opposite), levels[1].max(band.opposite)];
        }
        face_bands.push(
            section
                .bevel
                .then(|| levels.map(|p| canonical_float(p).to_bits())),
        );
    }
    for (planes, (count, normals)) in planes.iter_mut().zip(contours) {
        control.check()?;
        ledger.charge_work(1)?;
        if count == 2 {
            ledger.charge_buffer(
                normals.len().saturating_sub(planes.capacity()),
                size_of::<Plane>(),
            )?;
            planes.clear();
            planes.extend(normals.map(|normal| Plane {
                normal,
                fixed: false,
                group: 1,
            }));
        }
    }
    Ok(face_bands)
}
