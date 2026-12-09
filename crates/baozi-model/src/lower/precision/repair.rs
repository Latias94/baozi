use std::collections::BTreeMap;

use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, dot, is_finite, length, sub};
use crate::mesh::{
    Corner, CornerNormalEdits, EdgeMarks, Face, FaceId, ManifoldSummary, PolyMesh, VertId,
    canonical_edge,
};
use crate::ops::auto_uv::orient_robust;

use super::diagnostic::{first_unstable_triangle, triangle_failure};
use super::{
    check_delivery, collapse, nearby_f32, needle_tip, polygon, rounded, same_winding, stable,
    triangle_normal, within_quantum,
};

pub(super) fn heal_if_needed(
    source: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    let Some((face, points)) = first_unstable_triangle(source, ledger, control)? else {
        return Ok(None);
    };
    let failure = |reason: &str| {
        collapse(format!(
            "face {}: {reason} at triangle vertices {points:?} m",
            face.0
        ))
    };
    let (original, shells) = source.validate_surface_mesh_with_scratch(ledger, control, 0)?;
    let mut repair = Repair::new(source, ledger, control)?;
    ledger.charge_buffer(source.positions.len(), size_of::<Vec3D>())?;
    let mut positions = source.positions.clone();
    // Each edit removes or improves a sliver. The ledger bounds the scans and
    // local topology work, including long strips of nearly collinear triangles.
    loop {
        control.check()?;
        match repair.step(source, &mut positions, ledger, control)? {
            Progress::Edited => (),
            Progress::Stalled => {
                let reason =
                    triangle_failure(points, points.map(rounded)).expect("unstable triangle");
                return Err(failure(reason));
            }
            Progress::Complete => {
                let mut healed = repair.finish(source, &positions, ledger, control)?;
                let (summary, healed_shells) = healed
                    .validate_surface_mesh_with_scratch(ledger, control, 0)
                    .map_err(|error| {
                        if error.kind == ModelErrorKind::NonManifoldInput {
                            failure(&format!(
                                "f32 repair produced an invalid surface ({})",
                                error.message
                            ))
                        } else {
                            error
                        }
                    })?;
                if euler(original) != euler(summary) || shells != healed_shells {
                    return Err(failure("f32 repair would change surface topology"));
                }
                check_delivery(&mut healed, points, ledger, control)?;
                return Ok(Some(healed));
            }
        }
    }
}

fn euler(summary: ManifoldSummary) -> i64 {
    summary.vertex_count as i64 - summary.edge_count as i64 + summary.face_count as i64
}

#[derive(Clone, Copy)]
struct Facet {
    face: FaceId,
    corners: [Corner; 3],
    normals: [Option<[f32; 3]>; 3],
}

impl Facet {
    fn ids(self) -> [VertId; 3] {
        self.corners.map(|corner| corner.vertex)
    }

    fn points(self, positions: &[Vec3D]) -> [Vec3D; 3] {
        self.ids().map(|id| positions[id.0 as usize])
    }

    fn corner(self, vertex: VertId) -> Corner {
        self.corners[self.corner_index(vertex)]
    }

    fn corner_index(self, vertex: VertId) -> usize {
        self.corners
            .into_iter()
            .position(|c| c.vertex == vertex)
            .expect("facet vertex")
    }

    fn uv_winding(self) -> Option<bool> {
        let [a, b, c] = self.corners.map(|corner| corner.uv0.map(f64::from));
        let area = orient_robust(a, b, c);
        (area != 0.0).then_some(area > 0.0)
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
            ledger.charge_work(if source.has_tessellation(id) {
                count
            } else {
                product(count, count)?
            })?;
            for tri in source.triangulate_face_with_control(id, control)? {
                control.check()?;
                facets.push(Some(Facet {
                    face: id,
                    corners: tri.map(|i| face.corners[i]),
                    normals: tri.map(|i| source.corner_normal(id, i)),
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
        source: &PolyMesh,
        positions: &mut [Vec3D],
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
                slot => slot.insert(Topology::new(&self.facets, positions, ledger, control)?),
            };
            if self.repair_facet(index, facet, (source, positions), topology, ledger, control)? {
                ledger.release_memory(*scratch);
                return Ok(Progress::Edited);
            }
        }
        if let Some((topology, scratch)) = topology {
            let edited = self.nudge_sliver(source, positions, &topology, ledger, control)?;
            ledger.release_memory(scratch);
            Ok(if edited {
                Progress::Edited
            } else {
                Progress::Stalled
            })
        } else {
            Ok(Progress::Complete)
        }
    }

    fn repair_facet(
        &mut self,
        index: usize,
        facet: Facet,
        (source, positions): (&PolyMesh, &[Vec3D]),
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
                && (self.contract_edge(
                    [ids[a], ids[b]],
                    (source, positions),
                    topology,
                    ledger,
                    control,
                )? || self.contract_edge(
                    [ids[b], ids[a]],
                    (source, positions),
                    topology,
                    ledger,
                    control,
                )?)
            {
                return Ok(true);
            }
        }
        Ok(self.flip_sliver_edge(index, edges[2], facet, source, positions, topology))
    }

    fn contract_edge(
        &mut self,
        [keep, remove]: [VertId; 2],
        (source, positions): (&PolyMesh, &[Vec3D]),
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
        let replacement = left_face.corner(keep);
        let opposite = [left_face, right_face].map(|facet| {
            facet
                .ids()
                .into_iter()
                .find(|&v| v != keep && v != remove)
                .expect("edge opposite")
        });
        let remove_ring = &topology.fans[remove.0 as usize];
        let keep_ring = &topology.fans[keep.0 as usize];
        let update = |facet: Facet| replace_vertex(facet, remove, replacement);
        let lookup = topology.edges.len().checked_ilog2().unwrap_or(0) as usize + 1;
        ledger.charge_work(product(remove_ring.len(), 5 * lookup)?)?;
        for &index in remove_ring {
            control.check()?;
            let facet = self.facets[index].expect("fan references an active facet");
            let mut others = facet.ids().into_iter().filter(|&v| v != remove);
            let [a, b] = std::array::from_fn(|_| others.next().expect("triangle neighbor"));
            // Lock vertices incident to a feature. The retained end can lie
            // on a feature because its position and corner UVs stay fixed.
            for neighbor in [a, b] {
                let edge = [remove, neighbor];
                let adjacent = topology.other(edge, index, &self.facets);
                let meta = &source.faces[facet.face.0 as usize].meta;
                ledger.charge_work(meta.tags.len() + meta.origins.len())?;
                if feature_edge(source, edge, facet, adjacent, positions) {
                    return Ok(false);
                }
            }
            if [left, right].contains(&index) {
                continue;
            }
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
            let changed = update(facet);
            let winding = facet.uv_winding();
            if !preserves_orientation(facet, changed, positions)
                || !stable(changed.points(positions))
                || (winding.is_some() && winding != changed.uv_winding())
            {
                return Ok(false);
            }
        }
        // Check the prospective surface with its new vertex IDs before editing it.
        let removed = |index| index == left || index == right;
        let fan = remove_ring
            .iter()
            .filter(|&&index| !removed(index))
            .map(|&index| update(self.facets[index].expect("active fan")).ids());
        let surface = self.facets.iter().enumerate().filter_map(|(index, facet)| {
            if removed(index) {
                None
            } else {
                facet.map(|facet| update(facet).ids())
            }
        });
        if !polygon::fan_is_clear(fan, surface, positions, ledger, control)? {
            return Ok(false);
        }
        for &index in remove_ring {
            if [left, right].contains(&index) {
                self.facets[index] = None;
            } else if let Some(facet) = self.facets[index] {
                self.facets[index] = Some(update(facet));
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

    fn flip_sliver_edge(
        &mut self,
        index: usize,
        edge: usize,
        sliver: Facet,
        source: &PolyMesh,
        positions: &[Vec3D],
        topology: &Topology,
    ) -> bool {
        let [a, b, apex] = std::array::from_fn(|i| sliver.ids()[(edge + i) % 3]);
        let [from, to, tip] = [a, b, apex].map(|v| positions[v.0 as usize]);
        if !needle_tip([from, to, tip]) || marked_feature(source, [a, b]) {
            return false;
        }
        let Some([left, right]) = topology.pair(a, b) else {
            return false;
        };
        let neighbor = if left == index { right } else { left };
        let adjacent = self.facets[neighbor].expect("edge references an active facet");
        if source.faces[sliver.face.0 as usize].meta != source.faces[adjacent.face.0 as usize].meta
            || corner_seam([a, b], sliver, adjacent)
        {
            return false;
        }
        let Some(start) = (0..3).find(|&i| {
            adjacent.corners[i].vertex == b && adjacent.corners[(i + 1) % 3].vertex == a
        }) else {
            return false;
        };
        let order = [start, (start + 1) % 3, (start + 2) % 3];
        let [end, start, opposite] = order.map(|i| adjacent.corners[i]);
        let [end_normal, start_normal, opposite_normal] = order.map(|i| adjacent.normals[i]);
        if topology
            .edges
            .contains_key(&canonical_edge(apex, opposite.vertex))
        {
            return false;
        }
        let apex = sliver.corner_index(apex);
        let apex_normal = sliver.normals[apex];
        let apex = sliver.corners[apex];
        let first = Facet {
            corners: [end, apex, opposite],
            normals: [end_normal, apex_normal, opposite_normal],
            ..adjacent
        };
        let second = Facet {
            corners: [apex, start, opposite],
            normals: [apex_normal, start_normal, opposite_normal],
            ..sliver
        };
        let replacement = [first, second];
        if !replacement
            .into_iter()
            .all(|changed| preserves_orientation(adjacent, changed, positions))
            || !advances_repair([sliver, adjacent], replacement, positions)
        {
            return false;
        }
        let winding = sliver.uv_winding();
        if winding.is_some()
            && winding == adjacent.uv_winding()
            && replacement
                .into_iter()
                .any(|facet| facet.uv_winding() != winding)
        {
            return false;
        }
        self.facets[neighbor] = Some(first);
        self.facets[index] = Some(second);
        true
    }

    fn nudge_sliver(
        &self,
        source: &PolyMesh,
        positions: &mut [Vec3D],
        topology: &Topology,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        // Feature junctions can share a rounding cell while remaining distinct
        // in f64. Keep their connectivity and UVs and try adjacent f32 cells.
        ledger.charge_buffer(positions.len(), size_of::<bool>())?;
        let mut tried = vec![false; positions.len()];
        let result = (|| {
            for facet in self.facets.iter().flatten() {
                control.check()?;
                ledger.charge_work(1)?;
                if stable(facet.points(positions)) {
                    continue;
                }
                for vertex in facet.ids() {
                    let index = vertex.0 as usize;
                    if std::mem::replace(&mut tried[index], true) {
                        continue;
                    }
                    let fan = &topology.fans[index];
                    let triangles = || {
                        fan.iter()
                            .map(|&id| self.facets[id].expect("active vertex fan").ids())
                    };
                    ledger.charge_work(27)?;
                    for candidate in nearby_f32(source.positions[index]) {
                        let grid_point = rounded(candidate);
                        if grid_point == rounded(positions[index]) || !is_finite(grid_point) {
                            continue;
                        }
                        ledger.charge_work(fan.len())?;
                        if !polygon::stabilizes_fan(
                            vertex,
                            candidate,
                            triangles(),
                            positions,
                            control,
                        )? {
                            continue;
                        }
                        ledger.charge_work(positions.len())?;
                        let mut unique = true;
                        for (other, &p) in positions.iter().enumerate() {
                            super::checkpoint(control, other)?;
                            if index != other
                                && !topology.fans[other].is_empty()
                                && rounded(p) == grid_point
                            {
                                unique = false;
                                break;
                            }
                        }
                        if unique {
                            let previous = std::mem::replace(&mut positions[index], candidate);
                            let surface = self.facets.iter().flatten().copied().map(Facet::ids);
                            if polygon::fan_is_clear(
                                triangles(),
                                surface,
                                positions,
                                ledger,
                                control,
                            )? {
                                return Ok(true);
                            }
                            positions[index] = previous;
                        }
                    }
                }
            }
            Ok(false)
        })();
        ledger.release_memory(tried.len());
        result
    }

    fn finish(
        self,
        source: &PolyMesh,
        repaired_positions: &[Vec3D],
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
        let mut normals = CornerNormalEdits::default();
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
                    positions.push(repaired_positions[index]);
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
            for (i, normal) in facet.normals.into_iter().enumerate() {
                normals.push(FaceId(faces.len() as u32), i, normal, ledger)?;
            }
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
        normals.apply(&mut mesh, ledger, control)?;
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
        positions: &[Vec3D],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(Self, usize), ModelError> {
        let corners = product(facets.len(), 3)?;
        let vertices = positions.len();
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
                    let points = [from, to].map(|vertex| positions[vertex.0 as usize]);
                    return Err(collapse(format!(
                        "f32 repair encountered an unpaired surface edge at {points:?} m"
                    )));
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

    fn other(&self, [a, b]: [VertId; 2], index: usize, facets: &[Option<Facet>]) -> Facet {
        let [left, right] = self.pair(a, b).expect("validated closed surface");
        facets[if left == index { right } else { left }].expect("active adjacent facet")
    }
}

fn feature_edge(
    source: &PolyMesh,
    edge: [VertId; 2],
    left: Facet,
    right: Facet,
    positions: &[Vec3D],
) -> bool {
    let [first, second] = [left, right].map(|facet| &source.faces[facet.face.0 as usize].meta);
    let [a, b] = [left, right].map(|facet| triangle_normal(facet.points(positions)));
    marked_feature(source, edge)
        || first != second
        || corner_seam(edge, left, right)
        || a.zip(b)
            .is_none_or(|(a, b)| dot(a, b) < std::f64::consts::FRAC_1_SQRT_2)
}

fn marked_feature(mesh: &PolyMesh, edge: [VertId; 2]) -> bool {
    let marks = mesh.edge_marks(edge);
    marks.contains(EdgeMarks::HARD)
        || marks.contains(EdgeMarks::BOOLEAN_SEAM)
        || marks.contains(EdgeMarks::CONSTRUCTION)
}

fn corner_seam(edge: [VertId; 2], left: Facet, right: Facet) -> bool {
    edge.into_iter().any(|vertex| {
        let [a, b] = [left, right].map(|facet| facet.corner_index(vertex));
        left.corners[a].uv0 != right.corners[b].uv0 || left.normals[a] != right.normals[b]
    })
}

fn replace_vertex(mut facet: Facet, remove: VertId, keep: Corner) -> Facet {
    for corner in &mut facet.corners {
        if corner.vertex == remove {
            *corner = keep;
        }
    }
    facet
}

fn preserves_orientation(before: Facet, after: Facet, positions: &[Vec3D]) -> bool {
    same_winding(
        triangle_normal(before.points(positions)),
        triangle_normal(after.points(positions)),
    )
}

fn advances_repair(before: [Facet; 2], after: [Facet; 2], positions: &[Vec3D]) -> bool {
    let score = |facets: [Facet; 2]| {
        let mut lengths = facets.map(|facet| {
            let points = facet.points(positions);
            if stable(points) {
                return 0.0;
            }
            let [a, b, c] = points;
            length(sub(a, b))
                .max(length(sub(b, c)))
                .max(length(sub(c, a)))
        });
        lengths.sort_by(|a, b| b.total_cmp(a));
        (
            lengths.iter().filter(|&&length| length > 0.0).count(),
            lengths,
        )
    };
    let (before_count, before_lengths) = score(before);
    let (after_count, after_lengths) = score(after);
    // A diagonal may span several collinear ears. Let an unstable triangle
    // progress along that strip until a wider neighboring face can absorb it.
    after_count < before_count || (after_count == before_count && after_lengths > before_lengths)
}
