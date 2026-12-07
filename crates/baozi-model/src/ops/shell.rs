//! Wall thickness by exact intersection of offset convex support planes.

use super::{charge_mesh, charge_tags, invalid, planar_face};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::material::{FaceMeta, PlanarUvBasis, TagId};
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{Corner, EdgeId, Face, FaceId, HalfEdgeId, PolyMesh, VertId};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelError, ModelErrorKind, ModelLedger};
use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Placement of a wall relative to the source support planes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ShellDirection {
    /// Keeps the exterior in place.
    #[default]
    Inward,
    /// Keeps the cavity in place.
    Outward,
    /// Offsets each side by half the thickness.
    Centered,
}

#[derive(Clone, Copy)]
struct Support {
    n: Vec3D,
    origin: Vec3D,
    removed: bool,
}
impl Support {
    fn weight(self) -> f64 {
        if self.removed { 0. } else { 1. }
    }
    fn distance(self, p: Vec3D) -> f64 {
        dot(self.n, sub(p, self.origin))
    }
}

/// Builds a closed wall from a single convex solid with planar support faces.
/// Coplanar selected faces can share construction edges within an opening.
/// Opening perimeters must be vertex-disjoint, and their planes stay fixed on both sides.
pub fn make_shell(
    source: &PolyMesh,
    thickness: f64,
    direction: ShellDirection,
    open_faces: Option<&FaceSelector>,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    make_shell_with_control(
        source,
        thickness,
        direction,
        open_faces,
        assertion,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

pub(crate) fn make_shell_with_control(
    source: &PolyMesh,
    thickness: f64,
    direction: ShellDirection,
    open_faces: Option<&FaceSelector>,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    if !thickness.is_finite() || thickness <= 0. {
        return Err(invalid("wall thickness must be finite and positive"));
    }
    source.ensure_adjacency_with(&mut || control.check())?;
    let nf = source.faces.len();
    let nv = source.positions.len();
    let nc = source.half_edges().len();
    ledger.charge_buffer(nf, 128)?;
    ledger.charge_buffer(nv, 64)?;
    ledger.charge_buffer(nc, 32)?;
    let mut supports = Vec::with_capacity(nf);
    for i in 0..nf {
        control.check()?;
        let id = FaceId(i as u32);
        let (n, origin) = planar_face(source, id, control)?.ok_or_else(|| {
            if source.has_tessellation(id) {
                invalid(format!(
                    "Shell requires planar supports; face {i} is non-planar and tessellated"
                ))
            } else {
                invalid(format!("face {i} must be planar"))
            }
        })?;
        supports.push(Support {
            n,
            origin,
            removed: false,
        });
    }
    source.validate_surface_mesh_with_control(ledger, control)?;
    require_connected(source, control)?;
    let mut retained_corners = nc;
    let (retained, boundary, rim_edges) = if let Some(selector) = open_faces {
        let selection = selector.select_with_control(source, ledger, control)?;
        assertion.check(selection.len())?;
        SelectorAssertion::NonEmpty.check(selection.len())?;
        if selection.len() == nf {
            return Err(invalid("shell cannot remove all faces"));
        }
        let retained = nf - selection.len();
        for id in selection {
            control.check()?;
            supports[id.0 as usize].removed = true;
            retained_corners -= source.faces[id.0 as usize].corners.len();
        }
        let (boundary, rim_edges) = opening_boundary(source, &supports, control)?;
        (retained, boundary, rim_edges)
    } else {
        assertion.check(0)?;
        (nf, Vec::new(), 0)
    };
    let mut vertex_ids = vec![None; nv];
    for edge in source.half_edges() {
        control.check()?;
        if !supports[edge.face.0 as usize].removed {
            vertex_ids[edge.origin.0 as usize] = Some(VertId(0));
        }
    }
    // Vertices inside a removed cap have no wall or rim incidences.
    let mut layer_vertices = 0;
    for id in &mut vertex_ids {
        control.check()?;
        if let Some(id) = id {
            *id = VertId(layer_vertices as u32);
            layer_vertices += 1;
        }
    }
    let vertices = product(layer_vertices, 2)?;
    u32::try_from(vertices).map_err(|_| overflow())?;
    let face_count = product(2, retained)?
        .checked_add(rim_edges)
        .ok_or_else(overflow)?;
    let corners = product(2, retained_corners)?
        .checked_add(product(4, rim_edges)?)
        .ok_or_else(overflow)?;
    charge_mesh(ledger, vertices, face_count, corners)?;
    charge_tags(source, ledger, control)?;
    let (outer, inner) = match direction {
        ShellDirection::Inward => (0., -thickness),
        ShellDirection::Outward => (thickness, 0.),
        ShellDirection::Centered => (thickness * 0.5, -thickness * 0.5),
    };
    let bounds = source
        .aabb()
        .ok_or_else(|| invalid("shell requires finite bounds"))?;
    let eps = length(sub(bounds.max, bounds.min)) * 1e-10;
    let mut positions = vec![[0.; 3]; vertices];
    let mut incident = Vec::new();
    for (i, (&p, &id)) in source.positions.iter().zip(&vertex_ids).enumerate() {
        control.check()?;
        let Some(id) = id else { continue };
        incident.clear();
        let first = source.vertex_outgoing()[i].expect("validated closed fan");
        let mut edge = first;
        loop {
            control.check()?;
            let h = source.half_edges()[edge.0 as usize];
            incident.push(supports[h.face.0 as usize]);
            edge = source.half_edges()[h.twin.expect("validated closed edge").0 as usize].next;
            if edge == first {
                break;
            }
        }
        let unit = solve(&incident, control)?;
        if length(unit) * outer.abs().max(inner.abs()) > 3. * thickness {
            return Err(invalid("shell offset exceeds the miter limit"));
        }
        let a = add(p, mul_scalar(unit, outer));
        let b = add(p, mul_scalar(unit, inner));
        // Adding the offset to a large translated coordinate can lose the wall
        // thickness even when the displacement solve itself is accurate.
        for &support in &incident {
            control.check()?;
            for (point, d) in [(a, outer), (b, inner)] {
                let error = dot(support.n, sub(point, p)) - d * support.weight();
                if !error.is_finite() || error.abs() > thickness * 1e-8 {
                    return Err(invalid("wall thickness cannot be resolved at this vertex"));
                }
            }
        }
        ledger.charge_work(nf)?;
        for &support in &supports {
            control.check()?;
            if support.distance(p) > eps {
                return Err(invalid("shell source violates a convex support half-space"));
            }
            let w = support.weight();
            if support.distance(a) > w * outer + eps || support.distance(b) > w * inner + eps {
                return Err(invalid("offset violates a support half-space"));
            }
            if open_faces.is_none() && support.distance(b) >= outer {
                return Err(invalid(
                    "shell cavity must lie strictly inside the exterior",
                ));
            }
        }
        positions[id.0 as usize] = a;
        positions[layer_vertices + id.0 as usize] = b;
    }
    for (index, edge) in source.edges().iter().enumerate() {
        control.check()?;
        if edge_removed(source, &supports, EdgeId(index as u32)) {
            continue;
        }
        let [i, j] = edge.vertices.map(|v| v.0 as usize);
        let [a, b] = edge
            .vertices
            .map(|v| wall_vertex(&vertex_ids, v).0 as usize);
        let direction = sub(source.positions[j], source.positions[i]);
        for layer in [0, layer_vertices] {
            if dot(direction, sub(positions[layer + b], positions[layer + a])) <= 0.0 {
                return Err(invalid("offset collapses or reverses a source edge"));
            }
        }
    }
    let arcs = opening_arcs(source, &boundary, &vertex_ids, &positions, control)?;
    let mut tags = source.tags.clone();
    let inner_tag = tags.intern("shell_inner");
    let rim_tag = (rim_edges > 0).then(|| tags.intern("shell_rim"));
    let mut faces = Vec::with_capacity(face_count);
    let mut tessellations = Vec::new();
    let mut base = 0;
    for (index, (face, support)) in source.faces.iter().zip(&supports).enumerate() {
        control.check()?;
        if support.removed {
            let range = base..base + face.corners.len();
            for (h, &arc) in source.half_edges()[range.clone()].iter().zip(&arcs[range]) {
                control.check()?;
                let Some(arc) = arc else { continue };
                let wall = source.half_edges()[h.twin.expect("closed edge").0 as usize].face;
                let meta = &source.faces[wall.0 as usize].meta;
                ledger.charge_buffer(meta.tags.len() + 1, 8)?;
                let mut rim = rim_face(
                    &positions,
                    [h.origin, h.destination].map(|v| wall_vertex(&vertex_ids, v)),
                    support.n,
                    arc,
                    thickness,
                    meta.clone(),
                )?;
                tag(&mut rim, rim_tag.expect("opening tag"));
                faces.push(rim);
            }
        } else {
            let id = FaceId(index as u32);
            if source.has_tessellation(id) {
                ledger.charge_buffer(face.corners.len(), 64)?;
                tessellations.push((id, FaceId(faces.len() as u32)));
            }
            ledger.charge_buffer(face.meta.tags.len() + 1, 16)?;
            for inside in [false, true] {
                let mut wall = face.clone();
                if inside {
                    wall.corners.reverse();
                    tag(&mut wall, inner_tag);
                }
                let offset = if inside { inner } else { outer };
                for c in &mut wall.corners {
                    control.check()?;
                    c.vertex = wall_vertex(&vertex_ids, c.vertex);
                    if inside {
                        c.vertex.0 += layer_vertices as u32;
                    }
                    if offset != 0.
                        && let Some(basis) = wall.meta.uv_basis
                    {
                        c.uv0 = basis.project(positions[c.vertex.0 as usize]);
                    }
                }
                faces.push(wall);
            }
        }
        base += face.corners.len();
    }
    let mut mesh = PolyMesh::new(positions, faces, tags)?;
    for (source_id, outer_id) in tessellations {
        control.check()?;
        let last = source.faces[source_id.0 as usize].corners.len() as u32 - 1;
        let triangles = source.triangulate_face_with_control(source_id, control)?;
        let mut outer = Vec::with_capacity(triangles.len());
        let mut inner = Vec::with_capacity(triangles.len());
        for triangle in triangles {
            control.check()?;
            let [a, b, c] = triangle.map(|corner| corner as u32);
            outer.push([a, b, c]);
            inner.push([last - a, last - c, last - b]);
        }
        mesh.set_face_tessellation(outer_id, outer)?;
        mesh.set_face_tessellation(FaceId(outer_id.0 + 1), inner)?;
    }
    for (i, edge) in source.edges().iter().enumerate() {
        control.check()?;
        let id = EdgeId(i as u32);
        let construction = source.is_construction_edge(id);
        let hard = source.hard_edges().contains(&edge.vertices);
        if (!construction && !hard) || edge_removed(source, &supports, id) {
            continue;
        }
        let [a, b] = edge.vertices.map(|v| wall_vertex(&vertex_ids, v));
        let [inner_a, inner_b] = [a, b].map(|v| VertId(v.0 + layer_vertices as u32));
        if construction {
            mesh.mark_construction_edge(a, b);
            mesh.mark_construction_edge(inner_a, inner_b);
        }
        if hard {
            ledger.charge_buffer(2, 64)?;
            mesh.mark_hard_edge(a, b);
            mesh.mark_hard_edge(inner_a, inner_b);
        }
    }
    mesh.validate_surface_mesh_with_control(ledger, control)
        .map_err(|e| {
            if e.kind == ModelErrorKind::NonManifoldInput {
                invalid(format!("invalid shell offset: {}", e.message))
            } else {
                e
            }
        })?;
    Ok(mesh)
}

fn opening_boundary(
    source: &PolyMesh,
    supports: &[Support],
    control: CsgControl<'_>,
) -> Result<(Vec<Option<HalfEdgeId>>, usize), ModelError> {
    let mut outgoing = vec![None; source.positions.len()];
    let mut incoming = vec![false; source.positions.len()];
    let mut count = 0;
    let edges = source.half_edges();
    for (index, h) in edges.iter().enumerate() {
        control.check()?;
        let support = supports[h.face.0 as usize];
        if !support.removed {
            continue;
        }
        let opposite = edges[h.twin.expect("validated closed edge").0 as usize];
        let neighbor = supports[opposite.face.0 as usize];
        if neighbor.removed {
            // Both planes contain the shared edge, so their normals must agree.
            if !source.is_construction_edge(h.edge) || length(sub(support.n, neighbor.n)) > 1e-10 {
                return Err(invalid(
                    "opening faces may only share coplanar construction edges",
                ));
            }
            continue;
        }
        if outgoing[h.origin.0 as usize]
            .replace(HalfEdgeId(index as u32))
            .is_some()
            || std::mem::replace(&mut incoming[h.destination.0 as usize], true)
        {
            return Err(invalid("opening boundaries touch at a vertex"));
        }
        count += 1;
    }
    for (&out, has_incoming) in outgoing.iter().zip(incoming) {
        control.check()?;
        if out.is_some() != has_incoming {
            return Err(invalid("opening boundary must form a closed loop"));
        }
    }
    Ok((outgoing, count))
}

fn opening_arcs(
    source: &PolyMesh,
    boundary: &[Option<HalfEdgeId>],
    vertex_ids: &[Option<VertId>],
    positions: &[Vec3D],
    control: CsgControl<'_>,
) -> Result<Vec<Option<f64>>, ModelError> {
    if boundary.is_empty() {
        return Ok(Vec::new());
    }
    let edges = source.half_edges();
    let mut arcs = vec![None; edges.len()];
    for (index, h) in edges.iter().enumerate() {
        control.check()?;
        let start = HalfEdgeId(index as u32);
        if boundary[h.origin.0 as usize] != Some(start) || arcs[index].is_some() {
            continue;
        }
        // Start each loop at its first source half-edge, keeping the rim's U seam stable.
        let mut arc = 0.;
        let mut current = start;
        loop {
            control.check()?;
            let h = edges[current.0 as usize];
            arcs[current.0 as usize] = Some(arc);
            let [a, b] =
                [h.origin, h.destination].map(|v| positions[wall_vertex(vertex_ids, v).0 as usize]);
            arc += length(sub(b, a));
            current = boundary[h.destination.0 as usize].expect("validated opening loop");
            if current == start {
                break;
            }
        }
    }
    Ok(arcs)
}

fn edge_removed(source: &PolyMesh, supports: &[Support], id: EdgeId) -> bool {
    source
        .edge_half_edges(id)
        .expect("indexed edge")
        .iter()
        .all(|edge| supports[source.half_edges()[edge.0 as usize].face.0 as usize].removed)
}

fn wall_vertex(ids: &[Option<VertId>], id: VertId) -> VertId {
    ids[id.0 as usize].expect("retained vertex")
}

fn tag(face: &mut Face, id: TagId) {
    if !face.meta.tags.contains(&id) {
        face.meta.tags.push(id);
    }
}

// Choose three independent rows by pivot size. Coplanar rows never add rank, but
// every original constraint (including a fixed rim plane) must agree with the solution.
fn solve(planes: &[Support], control: CsgControl<'_>) -> Result<Vec3D, ModelError> {
    let first = planes[0];
    let mut second = first;
    let mut best = 0.;
    for &p in planes {
        control.check()?;
        let score = length(cross(first.n, p.n));
        if score > best {
            best = score;
            second = p;
        }
    }
    let ab = cross(first.n, second.n);
    let mut third = first;
    let mut det: f64 = 0.;
    for &p in planes {
        control.check()?;
        let d = dot(ab, p.n);
        if d.abs() > det.abs() {
            det = d;
            third = p;
        }
    }
    if det.abs() <= 1e-10 {
        return Err(invalid(
            "vertex has fewer than three independent support planes",
        ));
    }
    let delta = mul_scalar(
        add(
            add(
                mul_scalar(cross(second.n, third.n), first.weight()),
                mul_scalar(cross(third.n, first.n), second.weight()),
            ),
            mul_scalar(ab, third.weight()),
        ),
        1. / det,
    );
    for &p in planes {
        control.check()?;
        if (dot(p.n, delta) - p.weight()).abs() >= 1e-9 {
            return Err(invalid(
                "incident offset planes have no common intersection",
            ));
        }
    }
    Ok(delta)
}

fn require_connected(mesh: &PolyMesh, control: CsgControl<'_>) -> Result<(), ModelError> {
    let mut seen = vec![false; mesh.faces.len()];
    seen[0] = true;
    let mut stack = vec![FaceId(0)];
    while let Some(id) = stack.pop() {
        let edges = mesh.half_edges();
        let start = edges.partition_point(|h| h.face < id);
        for h in &edges[start..start + mesh.faces[id.0 as usize].corners.len()] {
            control.check()?;
            let neighbor = edges[h.twin.expect("validated closed edge").0 as usize].face;
            if !std::mem::replace(&mut seen[neighbor.0 as usize], true) {
                stack.push(neighbor);
            }
        }
    }
    if seen.contains(&false) {
        return Err(invalid("shell requires a single connected component"));
    }
    Ok(())
}

fn rim_face(
    positions: &[Vec3D],
    [a, b]: [VertId; 2],
    normal: Vec3D,
    arc: f64,
    thickness: f64,
    mut meta: FaceMeta,
) -> Result<Face, ModelError> {
    let nv = (positions.len() / 2) as u32;
    let ids = [a, b, VertId(b.0 + nv), VertId(a.0 + nv)];
    let [p, q, _, r] = ids.map(|v| positions[v.0 as usize]);
    let edge = sub(q, p);
    let u = normalize(edge).ok_or_else(|| invalid("collapsed rim edge"))?;
    let v = cross(normal, u);
    let width = dot(sub(r, p), v);
    if width <= 0. || !width.is_finite() {
        return Err(invalid("collapsed or inverted rim"));
    }
    let basis = PlanarUvBasis {
        origin: sub(p, mul_scalar(u, arc)),
        u_axis: u,
        v_axis: mul_scalar(v, thickness / width),
        texels_per_meter: 1.,
    };
    let corners = ids
        .into_iter()
        .map(|vertex| Corner {
            vertex,
            uv0: basis.project(positions[vertex.0 as usize]),
        })
        .collect();
    meta.uv_basis = Some(basis);
    Ok(Face { corners, meta })
}

#[cfg(test)]
#[test]
fn shell_preserves_hard_edges_on_both_retained_layers() {
    use crate::ModelBudget;
    use crate::material::MaterialSlotId;
    use crate::primitives::make_box;

    let mut base = make_box([2.; 3]).unwrap();
    let cap = base.faces.pop().unwrap();
    let [a, b, c, d]: [_; 4] = cap.corners.try_into().unwrap();
    let material = MaterialSlotId(7);
    let mut meta = cap.meta;
    meta.material = material;
    for corners in [[a, b, c], [c, d, a]] {
        base.faces.push(Face {
            corners: corners.into(),
            meta: meta.clone(),
        });
    }
    base.rebuild_adjacency().unwrap();
    base.mark_construction_edge(a.vertex, c.vertex);
    base.mark_construction_edge(b.vertex, c.vertex);

    // A wall edge, an opening boundary edge, and a diagonal inside the opening.
    let hard_edges = [
        [VertId(0), VertId(1)],
        [a.vertex, b.vertex],
        [a.vertex, c.vertex],
    ];
    let mut source = base.clone();
    for [a, b] in hard_edges {
        source.mark_hard_edge(a, b);
    }
    let opening = FaceSelector::Material(material);
    let shell = |mesh: &PolyMesh, opening: Option<&FaceSelector>, ledger: &mut ModelLedger| {
        make_shell(
            mesh,
            0.25,
            ShellDirection::Inward,
            opening,
            &SelectorAssertion::None,
            ledger,
            None,
        )
    };
    for opening in [None, Some(&opening)] {
        let mut base_ledger = ModelLedger::new(&ModelBudget::default());
        let mut expected = shell(&base, opening, &mut base_ledger).unwrap();
        let retained_edges = if opening.is_some() {
            &hard_edges[..2]
        } else {
            &hard_edges[..]
        };
        let layer = base.positions.len() as u32;
        for &[a, b] in retained_edges {
            expected.mark_hard_edge(a, b);
            expected.mark_hard_edge(VertId(a.0 + layer), VertId(b.0 + layer));
        }

        let mut ledger = ModelLedger::new(&ModelBudget::default());
        let mesh = shell(&source, opening, &mut ledger).unwrap();
        assert_eq!(mesh.hard_edges(), expected.hard_edges());
        assert_eq!(mesh, expected);
        assert_eq!(
            ledger.usage().memory_bytes,
            base_ledger.usage().memory_bytes + retained_edges.len() * 2 * 64
        );

        let mut tight = ModelLedger::new(&ModelBudget {
            max_memory_bytes: ledger.usage().memory_bytes - 1,
            ..Default::default()
        });
        assert_eq!(
            shell(&source, opening, &mut tight).unwrap_err().kind,
            ModelErrorKind::BudgetExceeded
        );
    }
}
