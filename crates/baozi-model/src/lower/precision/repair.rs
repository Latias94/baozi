use std::collections::BTreeMap;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{IDENTITY, Vec3D, add, dot, is_finite, length, mul_scalar, sub};
use crate::mesh::{
    Corner, EdgeMarks, Face, FaceId, ManifoldSummary, PolyMesh, VertId, canonical_edge,
};

use super::{MeshSurface, Triangle, Vertex, collapse, same_winding, triangle_normal, volume};

const MAX_REPAIRS: usize = 64;

pub(super) fn heal_if_needed(
    source: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    let Some(failure) = first_collapsing_face(source, ledger, control)? else {
        return Ok(None);
    };
    let source = source.clone();
    let failure = || {
        collapse(format!(
            "face {}: triangle area or winding would change under f32 quantization",
            failure.0,
        ))
    };
    let (original, shells) = source.validate_surface_mesh_with_scratch(ledger, control, 0)?;
    let mut repair = Repair::new(&source, ledger, control)?;
    for _ in 0..MAX_REPAIRS {
        control.check()?;
        match repair.step(&source.positions, ledger, control)? {
            Progress::Edited => (),
            Progress::Stalled => return Err(failure()),
            Progress::Complete => {
                let healed = repair.finish(source, ledger, control)?;
                let (summary, healed_shells) = healed
                    .validate_surface_mesh_with_scratch(ledger, control, 0)
                    .map_err(|error| {
                        if error.kind == ModelErrorKind::NonManifoldInput {
                            collapse(format!(
                                "f32 repair produced an invalid surface: {}",
                                error.message
                            ))
                        } else {
                            error
                        }
                    })?;
                if euler(original) != euler(summary) || shells != healed_shells {
                    return Err(failure());
                }
                check_delivery(&healed, ledger, control)?;
                return Ok(Some(healed));
            }
        }
    }
    Err(failure())
}

fn euler(summary: ManifoldSummary) -> i64 {
    summary.vertex_count as i64 - summary.edge_count as i64 + summary.face_count as i64
}

fn first_collapsing_face(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<FaceId>, ModelError> {
    for (index, face) in mesh.faces.iter().enumerate() {
        control.check()?;
        let id = FaceId(index as u32);
        let test = |corners: [Corner; 3]| {
            !stable(corners.map(|corner| mesh.positions[corner.vertex.0 as usize]))
        };
        if face.corners.len() == 3 {
            ledger.charge_work(1)?;
            if test(*face.corners.first_chunk::<3>().expect("three corners")) {
                return Ok(Some(id));
            }
        } else {
            ledger.charge_work(product(face.corners.len(), face.corners.len())?)?;
            for triangle in mesh.triangulate_face_with_control(id, control)? {
                control.check()?;
                if test(triangle.map(|i| face.corners[i])) {
                    return Ok(Some(id));
                }
            }
        }
    }
    Ok(None)
}

#[derive(Clone, Copy)]
struct Facet {
    face: FaceId,
    corners: [Corner; 3],
}

impl Facet {
    fn ids(self) -> [VertId; 3] {
        self.corners.map(|corner| corner.vertex)
    }

    fn points(self, positions: &[Vec3D]) -> [Vec3D; 3] {
        self.ids().map(|id| positions[id.0 as usize])
    }
}

struct Repair {
    facets: Vec<Option<Facet>>,
    merged: Vec<VertId>,
}

enum Progress {
    Complete,
    Edited,
    Stalled,
}

impl Repair {
    fn new(
        source: &PolyMesh,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let count = source.half_edges().len() - 2 * source.faces.len();
        ledger.charge_buffer(count, size_of::<Option<Facet>>())?;
        ledger.charge_buffer(source.positions.len(), size_of::<VertId>())?;
        let mut facets = Vec::with_capacity(count);
        for (index, face) in source.faces.iter().enumerate() {
            control.check()?;
            let id = FaceId(index as u32);
            let count = face.corners.len();
            ledger.charge_work(product(count, count)?)?;
            for tri in source.triangulate_face_with_control(id, control)? {
                control.check()?;
                facets.push(Some(Facet {
                    face: id,
                    corners: tri.map(|i| face.corners[i]),
                }));
            }
        }
        Ok(Self {
            facets,
            merged: (0..source.positions.len() as u32).map(VertId).collect(),
        })
    }

    fn step(
        &mut self,
        positions: &[Vec3D],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Progress, ModelError> {
        let mut topology = None;
        for index in 0..self.facets.len() {
            control.check()?;
            ledger.charge_work(1)?;
            let Some(facet) = self.facets[index] else {
                continue;
            };
            let points = facet.points(positions);
            if stable(points) {
                continue;
            }
            let (topology, scratch) = match &mut topology {
                Some(topology) => topology,
                slot => slot.insert(Topology::new(
                    &self.facets,
                    positions.len(),
                    ledger,
                    control,
                )?),
            };
            if self.repair_facet(index, facet, positions, topology, ledger, control)? {
                ledger.release_memory(*scratch);
                return Ok(Progress::Edited);
            }
        }
        if let Some((_, scratch)) = topology {
            ledger.release_memory(scratch);
            Ok(Progress::Stalled)
        } else {
            Ok(Progress::Complete)
        }
    }

    fn repair_facet(
        &mut self,
        index: usize,
        facet: Facet,
        positions: &[Vec3D],
        topology: &Topology,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        let mut edges = [0, 1, 2];
        let points = facet.points(positions);
        let lengths = edges.map(|i| length(sub(points[(i + 1) % 3], points[i])));
        edges.sort_by(|&a, &b| lengths[a].total_cmp(&lengths[b]));
        let ids = facet.ids();
        for edge in edges {
            let a = edge;
            let b = (edge + 1) % 3;
            if within_quantum(points[a], points[b], points)
                && (self.contract_edge([ids[a], ids[b]], positions, topology, ledger, control)?
                    || self.contract_edge(
                        [ids[b], ids[a]],
                        positions,
                        topology,
                        ledger,
                        control,
                    )?)
            {
                return Ok(true);
            }
        }
        let longest = edges[2];
        Ok(self.split_cap_edge(index, longest, facet, positions, topology))
    }

    fn contract_edge(
        &mut self,
        [keep, remove]: [VertId; 2],
        positions: &[Vec3D],
        topology: &Topology,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        let Some([left, right]) = topology.pair(keep, remove) else {
            return Ok(false);
        };
        let [Some(left_face), Some(right_face)] = [self.facets[left], self.facets[right]] else {
            return Ok(false);
        };
        let opposite = [left_face, right_face].map(|facet| {
            facet
                .ids()
                .into_iter()
                .find(|&v| v != keep && v != remove)
                .expect("edge opposite")
        });
        let remove_ring = &topology.fans[remove.0 as usize];
        let keep_ring = &topology.fans[keep.0 as usize];
        let lookup = topology.edges.len().checked_ilog2().unwrap_or(0) as usize + 1;
        ledger.charge_work(product(remove_ring.len(), 3 * lookup)?)?;
        for &index in remove_ring {
            control.check()?;
            if [left, right].contains(&index) {
                continue;
            }
            let facet = self.facets[index].expect("fan references an active facet");
            let mut others = facet.ids().into_iter().filter(|&v| v != remove);
            let [a, b] = std::array::from_fn(|_| others.next().expect("triangle neighbor"));
            // The intersection of the vertex links may contain only the two
            // opposite vertices. A shared link edge would duplicate a face.
            if [a, b].into_iter().any(|v| {
                !opposite.contains(&v) && topology.edges.contains_key(&canonical_edge(v, keep))
            }) {
                return Ok(false);
            }
            if opposite.contains(&a) && opposite.contains(&b) {
                ledger.charge_work(keep_ring.len())?;
                for &other in keep_ring {
                    control.check()?;
                    let ids = self.facets[other].expect("active fan").ids();
                    if ids.contains(&a) && ids.contains(&b) {
                        return Ok(false);
                    }
                }
            }
            let changed = replace_vertex(facet, remove, keep);
            if !preserves_orientation(facet, changed, positions) {
                return Ok(false);
            }
        }
        for &index in remove_ring {
            if [left, right].contains(&index) {
                self.facets[index] = None;
            } else if let Some(facet) = self.facets[index] {
                self.facets[index] = Some(replace_vertex(facet, remove, keep));
            }
        }
        ledger.charge_work(self.merged.len())?;
        for (index, representative) in self.merged.iter_mut().enumerate() {
            super::checkpoint(control, index)?;
            if *representative == remove {
                *representative = keep;
            }
        }
        Ok(true)
    }

    fn split_cap_edge(
        &mut self,
        index: usize,
        edge: usize,
        sliver: Facet,
        positions: &[Vec3D],
        topology: &Topology,
    ) -> bool {
        let [a, b, apex] = std::array::from_fn(|i| sliver.ids()[(edge + i) % 3]);
        let [from, to, tip] = [a, b, apex].map(|v| positions[v.0 as usize]);
        let direction = sub(to, from);
        let t = dot(sub(tip, from), direction) / dot(direction, direction);
        if !(0.0 < t
            && t < 1.0
            && within_quantum(tip, add(from, mul_scalar(direction, t)), [from, to, tip]))
        {
            return false;
        }
        let Some([left, right]) = topology.pair(a, b) else {
            return false;
        };
        let neighbor = if left == index { right } else { left };
        let adjacent = self.facets[neighbor].expect("edge references an active facet");
        let Some(start) = (0..3).find(|&i| {
            adjacent.corners[i].vertex == b && adjacent.corners[(i + 1) % 3].vertex == a
        }) else {
            return false;
        };
        let [end, start, opposite] = std::array::from_fn(|i| adjacent.corners[(start + i) % 3]);
        if topology
            .edges
            .contains_key(&canonical_edge(apex, opposite.vertex))
        {
            return false;
        }
        let midpoint = Corner {
            vertex: apex,
            uv0: std::array::from_fn(|i| {
                let [a, b] = [start.uv0[i], end.uv0[i]].map(f64::from);
                (a + (b - a) * t) as f32
            }),
        };
        // Split the shared edge at the foot, then contract the two new sliver
        // triangles onto the apex. The operation replaces exactly two faces.
        let [first, second] =
            [[end, midpoint, opposite], [midpoint, start, opposite]].map(|corners| Facet {
                corners,
                ..adjacent
            });
        if ![first, second]
            .into_iter()
            .all(|changed| preserves_orientation(adjacent, changed, positions))
        {
            return false;
        }
        self.facets[neighbor] = Some(first);
        self.facets[index] = Some(second);
        true
    }

    fn finish(
        self,
        source: PolyMesh,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        ledger.charge_buffer(
            source.positions.len(),
            size_of::<Vec3D>() + size_of::<Option<VertId>>(),
        )?;
        ledger.charge_buffer(self.facets.len(), 576)?;
        let mut packed = vec![None; source.positions.len()];
        let mut positions = Vec::with_capacity(source.positions.len());
        let mut faces = Vec::with_capacity(self.facets.len());
        #[cfg(feature = "csg")]
        let (logical, mut representatives, mut groups) = (
            source.logical_face_ids(ledger, control)?,
            BTreeMap::<FaceId, FaceId>::new(),
            Vec::with_capacity(self.facets.len()),
        );
        let mut diagonals = BTreeMap::new();
        for facet in self.facets.into_iter().flatten() {
            control.check()?;
            let mut corners = facet.corners;
            for corner in &mut corners {
                let index = corner.vertex.0 as usize;
                corner.vertex = *packed[index].get_or_insert_with(|| {
                    let id = VertId(positions.len() as u32);
                    positions.push(source.positions[index]);
                    id
                });
            }
            #[cfg(feature = "csg")]
            groups.push(
                *representatives
                    .entry(logical[facet.face.0 as usize])
                    .or_insert(FaceId(faces.len() as u32)),
            );
            for i in 0..3 {
                let edge = canonical_edge(corners[i].vertex, corners[(i + 1) % 3].vertex);
                diagonals
                    .entry(edge)
                    .and_modify(|id| {
                        if *id != Some(facet.face) {
                            *id = None;
                        }
                    })
                    .or_insert(Some(facet.face));
            }
            let meta = &source.faces[facet.face.0 as usize].meta;
            ledger.charge_buffer(meta.tags.len() + meta.origins.len(), size_of::<u32>())?;
            faces.push(Face {
                corners: corners.to_vec(),
                meta: meta.clone(),
            });
        }
        for category in [
            source.hard_edges(),
            source.boolean_seam_edges(),
            source.construction_edges(),
            source.triangulation_diagonals(),
        ] {
            ledger.charge_work(category.len())?;
        }
        let mut mesh = PolyMesh::new_with_control(positions, faces, source.tags.clone(), control)?;
        mesh.origins = source.origins.clone();
        #[cfg(feature = "csg")]
        mesh.set_logical_face_groups(groups);
        for (category, edges) in [
            (EdgeMarks::HARD, source.hard_edges()),
            (EdgeMarks::BOOLEAN_SEAM, source.boolean_seam_edges()),
            (EdgeMarks::CONSTRUCTION, source.construction_edges()),
            (
                EdgeMarks::TRIANGULATION_DIAGONAL,
                source.triangulation_diagonals(),
            ),
        ] {
            for edge in edges {
                control.check()?;
                let [Some(a), Some(b)] =
                    edge.map(|id| packed[self.merged[id.0 as usize].0 as usize])
                else {
                    continue;
                };
                if mesh.edge_id(canonical_edge(a, b)).is_some() {
                    mesh.mark_edge_categories(a, b, category);
                }
            }
        }
        for edge in source.edges() {
            control.check()?;
            if let [Some(a), Some(b)] = edge
                .vertices
                .map(|id| packed[self.merged[id.0 as usize].0 as usize])
            {
                diagonals.remove(&canonical_edge(a, b));
            }
        }
        for ([a, b], owner) in diagonals {
            control.check()?;
            if owner.is_some() {
                mesh.mark_edge_categories(a, b, EdgeMarks::TRIANGULATION_DIAGONAL);
            }
        }
        Ok(mesh)
    }
}

struct Topology {
    fans: Vec<Vec<usize>>,
    edges: BTreeMap<[VertId; 2], [Option<usize>; 2]>,
}

impl Topology {
    fn new(
        facets: &[Option<Facet>],
        vertices: usize,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(Self, usize), ModelError> {
        let corners = product(facets.len(), 3)?;
        let scratch = product(corners, 96)?
            .checked_add(product(vertices, size_of::<Vec<usize>>())?)
            .ok_or_else(overflow)?;
        ledger.charge_memory(scratch)?;
        ledger.charge_work(product(
            corners,
            2 + corners.checked_ilog2().unwrap_or(0) as usize,
        )?)?;
        let mut fans = vec![Vec::new(); vertices];
        let mut edges = BTreeMap::<_, [Option<usize>; 2]>::new();
        for (index, facet) in facets.iter().enumerate() {
            super::checkpoint(control, index)?;
            let Some(facet) = facet else { continue };
            let [a, b, c] = facet.ids();
            for (from, to) in [(a, b), (b, c), (c, a)] {
                fans[from.0 as usize].push(index);
                let side = usize::from(from > to);
                if edges.entry(canonical_edge(from, to)).or_default()[side]
                    .replace(index)
                    .is_some()
                {
                    return Err(collapse(
                        "f32 repair encountered an unpaired surface edge".into(),
                    ));
                }
            }
        }
        Ok((Self { fans, edges }, scratch))
    }

    fn pair(&self, a: VertId, b: VertId) -> Option<[usize; 2]> {
        let [Some(left), Some(right)] = *self.edges.get(&canonical_edge(a, b))? else {
            return None;
        };
        Some([left, right])
    }
}

fn replace_vertex(mut facet: Facet, remove: VertId, keep: VertId) -> Facet {
    for corner in &mut facet.corners {
        if corner.vertex == remove {
            corner.vertex = keep;
        }
    }
    facet
}

fn preserves_orientation(before: Facet, after: Facet, positions: &[Vec3D]) -> bool {
    let points = after.points(positions);
    same_winding(
        triangle_normal(before.points(positions)),
        triangle_normal(points),
    ) && stable(points)
}

fn within_quantum(a: Vec3D, b: Vec3D, triangle: [Vec3D; 3]) -> bool {
    (0..3).all(|axis| {
        let magnitude = triangle.iter().map(|p| p[axis].abs()).fold(0.0, f64::max) as f32;
        let quantum = f64::from(magnitude.next_up()) - f64::from(magnitude);
        quantum.is_finite() && (a[axis] - b[axis]).abs() <= quantum
    })
}

fn stable(points: [Vec3D; 3]) -> bool {
    let after = points.map(|p| p.map(|v| f64::from(v as f32)));
    after.into_iter().all(is_finite)
        && same_winding(triangle_normal(points), triangle_normal(after))
}

fn check_delivery(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    ledger.charge_buffer(mesh.positions.len(), 144)?;
    ledger.charge_buffer(mesh.faces.len(), 256)?;
    ledger.charge_work(mesh.positions.len() + mesh.faces.len())?;
    let vertices = mesh
        .positions
        .iter()
        .enumerate()
        .map(|(index, &local)| Vertex {
            local,
            primitive: 0,
            index,
        })
        .collect();
    let triangles: Vec<_> = mesh
        .faces
        .iter()
        .enumerate()
        .map(|(index, face)| Triangle {
            vertices: std::array::from_fn(|i| face.corners[i].vertex.0 as usize),
            face: super::Face {
                primitive: 0,
                index,
            },
        })
        .collect();
    let shells = volume::ClosedShells::new(&triangles, control)?;
    MeshSurface {
        vertices,
        triangles,
        shells,
    }
    .check(&IDENTITY, baozi_core::Mat4::IDENTITY, control)
}
