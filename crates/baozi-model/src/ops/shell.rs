//! Wall thickness by exact intersection of offset convex support planes.

use super::{charge_mesh, charge_tags, invalid, plane, poll};
use crate::budget::{overflow, product};
use crate::material::{FaceMeta, PlanarUvBasis, TagId};
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{Corner, EdgeId, Face, FaceId, PolyMesh, VertId};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelError, ModelErrorKind, ModelLedger};
use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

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
/// Selected openings must be vertex-disjoint. Their planes stay fixed on both sides.
pub fn make_shell(
    source: &PolyMesh,
    thickness: f64,
    direction: ShellDirection,
    open_faces: Option<&FaceSelector>,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    poll(cancel)?;
    if !thickness.is_finite() || thickness <= 0. {
        return Err(invalid("wall thickness must be finite and positive"));
    }
    source.ensure_adjacency()?;
    let nf = source.faces.len();
    let nv = source.positions.len();
    let nc = source.half_edges().len();
    ledger.charge_buffer(nf, 128)?;
    ledger.charge_buffer(nv, 64)?;
    ledger.charge_buffer(nc, 32)?;
    let mut supports = Vec::with_capacity(nf);
    for i in 0..nf {
        poll(cancel)?;
        let (n, origin) = plane(source, FaceId(i as u32), cancel)?;
        supports.push(Support {
            n,
            origin,
            removed: false,
        });
    }
    source.validate_surface_mesh(ledger, cancel)?;
    require_connected(source, cancel)?;
    let mut rim_edges = 0;
    if let Some(selector) = open_faces {
        let selection = selector.select(source)?;
        assertion.check(selection.len())?;
        SelectorAssertion::NonEmpty.check(selection.len())?;
        if selection.len() == nf {
            return Err(invalid("shell cannot remove all faces"));
        }
        // On a validated closed vertex fan, removing a single incident face leaves one
        // umbrella and exactly two boundary edges. Disallow a second removed face here.
        let mut on_rim = vec![false; nv];
        for id in selection {
            supports[id.0 as usize].removed = true;
            for c in &source.faces[id.0 as usize].corners {
                poll(cancel)?;
                if std::mem::replace(&mut on_rim[c.vertex.0 as usize], true) {
                    return Err(invalid("opening boundaries touch at a vertex"));
                }
                rim_edges += 1;
            }
        }
    }
    let retained = supports.iter().filter(|p| !p.removed).count();
    let vertices = product(nv, 2)?;
    u32::try_from(vertices).map_err(|_| overflow())?;
    let face_count = product(2, retained)?
        .checked_add(rim_edges)
        .ok_or_else(overflow)?;
    let corners = product(2, nc)?
        .checked_add(product(2, rim_edges)?)
        .ok_or_else(overflow)?;
    charge_mesh(ledger, vertices, face_count, corners)?;
    charge_tags(source, ledger)?;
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
    for (i, &p) in source.positions.iter().enumerate() {
        poll(cancel)?;
        incident.clear();
        let first = source.vertex_outgoing()[i].expect("validated closed fan");
        let mut edge = first;
        loop {
            poll(cancel)?;
            let h = source.half_edges()[edge.0 as usize];
            incident.push(supports[h.face.0 as usize]);
            edge = source.half_edges()[h.twin.expect("validated closed edge").0 as usize].next;
            if edge == first {
                break;
            }
        }
        let unit = solve(&incident, cancel)?;
        if length(unit) * outer.abs().max(inner.abs()) > 3. * thickness {
            return Err(invalid("shell offset exceeds the miter limit"));
        }
        let a = add(p, mul_scalar(unit, outer));
        let b = add(p, mul_scalar(unit, inner));
        // Adding the offset to a large translated coordinate can lose the wall
        // thickness even when the displacement solve itself is accurate.
        for &support in &incident {
            for (point, d) in [(a, outer), (b, inner)] {
                let error = dot(support.n, sub(point, p)) - d * support.weight();
                if !error.is_finite() || error.abs() > thickness * 1e-8 {
                    return Err(invalid("wall thickness cannot be resolved at this vertex"));
                }
            }
        }
        ledger.charge_work(nf)?;
        for &support in &supports {
            poll(cancel)?;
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
        positions[i] = a;
        positions[nv + i] = b;
    }
    for edge in source.edges() {
        poll(cancel)?;
        let [i, j] = edge.vertices.map(|v| v.0 as usize);
        let direction = sub(source.positions[j], source.positions[i]);
        for layer in [0, nv] {
            if dot(direction, sub(positions[layer + j], positions[layer + i])) <= 0.0 {
                return Err(invalid("offset collapses or reverses a source edge"));
            }
        }
    }
    let mut tags = source.tags.clone();
    let inner_tag = tags.intern("shell_inner");
    let rim_tag = (rim_edges > 0).then(|| tags.intern("shell_rim"));
    let mut faces = Vec::with_capacity(face_count);
    let mut base = 0;
    for (face, support) in source.faces.iter().zip(&supports) {
        poll(cancel)?;
        if support.removed {
            let mut arc = 0.;
            for h in &source.half_edges()[base..base + face.corners.len()] {
                poll(cancel)?;
                let wall = source.half_edges()[h.twin.expect("closed edge").0 as usize].face;
                let meta = &source.faces[wall.0 as usize].meta;
                ledger.charge_buffer(meta.tags.len() + 1, 8)?;
                let (mut rim, len) = rim_face(
                    &positions,
                    [h.origin, h.destination],
                    support.n,
                    arc,
                    thickness,
                    meta.clone(),
                )?;
                tag(&mut rim, rim_tag.expect("opening tag"));
                faces.push(rim);
                arc += len;
            }
        } else {
            ledger.charge_buffer(face.meta.tags.len() + 1, 16)?;
            for inside in [false, true] {
                let mut wall = face.clone();
                if inside {
                    wall.corners.reverse();
                    tag(&mut wall, inner_tag);
                }
                for c in &mut wall.corners {
                    poll(cancel)?;
                    if inside {
                        c.vertex.0 += nv as u32;
                    }
                    if let Some(basis) = wall.meta.uv_basis {
                        c.uv0 = basis.project(positions[c.vertex.0 as usize]);
                    }
                }
                faces.push(wall);
            }
        }
        base += face.corners.len();
    }
    let mut mesh = PolyMesh::new(positions, faces, tags)?;
    for (i, edge) in source.edges().iter().enumerate() {
        poll(cancel)?;
        if source.is_construction_edge(EdgeId(i as u32)) {
            let [a, b] = edge.vertices;
            mesh.mark_construction_edge(a, b);
            mesh.mark_construction_edge(VertId(a.0 + nv as u32), VertId(b.0 + nv as u32));
        }
    }
    mesh.validate_surface_mesh(ledger, cancel).map_err(|e| {
        if e.kind == ModelErrorKind::NonManifoldInput {
            invalid(format!("invalid shell offset: {}", e.message))
        } else {
            e
        }
    })?;
    Ok(mesh)
}

fn tag(face: &mut Face, id: TagId) {
    if !face.meta.tags.contains(&id) {
        face.meta.tags.push(id);
    }
}

// Choose three independent rows by pivot size. Coplanar rows never add rank, but
// every original constraint (including a fixed rim plane) must agree with the solution.
fn solve(planes: &[Support], cancel: Option<&CancellationToken>) -> Result<Vec3D, ModelError> {
    let first = planes[0];
    let mut second = first;
    let mut best = 0.;
    for &p in planes {
        poll(cancel)?;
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
        poll(cancel)?;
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
        poll(cancel)?;
        if (dot(p.n, delta) - p.weight()).abs() >= 1e-9 {
            return Err(invalid(
                "incident offset planes have no common intersection",
            ));
        }
    }
    Ok(delta)
}

fn require_connected(
    mesh: &PolyMesh,
    cancel: Option<&CancellationToken>,
) -> Result<(), ModelError> {
    let mut seen = vec![false; mesh.faces.len()];
    seen[0] = true;
    let mut stack = vec![FaceId(0)];
    while let Some(id) = stack.pop() {
        let edges = mesh.half_edges();
        let start = edges.partition_point(|h| h.face < id);
        for h in &edges[start..start + mesh.faces[id.0 as usize].corners.len()] {
            poll(cancel)?;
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
) -> Result<(Face, f64), ModelError> {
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
    Ok((Face { corners, meta }, length(edge)))
}
