//! Flat chamfers on selected logical edges of a convex polyhedron.

use baozi_core::CancellationToken;

use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{FaceId, PolyMesh};
use crate::selector::{EdgeSelector, SelectorAssertion};

mod clip;

/// Cuts one flat chamfer across each selected convex edge. `width` is the
/// perpendicular setback measured in each incident face, in mesh units.
/// Fully selected corners receive a planar cap through their face inset points.
pub fn make_bevel_edges(
    source: &PolyMesh,
    selector: &EdgeSelector,
    width: f64,
    segments: u32,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    if !width.is_finite() || width <= 0.0 {
        return Err(invalid("bevel width must be finite and positive"));
    }
    if segments != 1 {
        return Err(invalid(
            "only segments == 1 (flat chamfer) is supported; multi-segment arc fillets are not enabled",
        ));
    }
    source
        .validate_surface_mesh(ledger, cancel)
        .map_err(|err| {
            if err.kind == ModelErrorKind::NonManifoldInput {
                invalid(format!(
                    "bevel requires a closed convex planar polyhedron: {err}"
                ))
            } else {
                err
            }
        })?;
    let mut work = Work { ledger, cancel };
    let bounds = source.aabb().ok_or_else(|| invalid("empty bevel source"))?;
    let eps = length(sub(bounds.max, bounds.min)) * 64.0 * f64::EPSILON;
    let normals = supporting_normals(source, eps, &mut work)?;
    work.step(source.edges().len())?;
    let selected = selector.select(source)?;
    assertion.check(selected.len())?;
    if selected.is_empty() {
        return Ok(source.clone());
    }
    work.ledger
        .charge_buffer(source.edges().len(), size_of::<bool>())?;
    work.ledger
        .charge_buffer(source.positions.len(), size_of::<usize>())?;
    work.ledger
        .charge_buffer(selected.len(), size_of::<Cut>())?;
    let mut marked = vec![false; source.edges().len()];
    let mut degree = vec![0_usize; source.positions.len()];
    let mut cuts = Vec::with_capacity(selected.len());
    for edge in selected {
        work.step(1)?;
        let [first, second] = source.edge_pair(edge)?;
        let [a, b] = [first, second].map(|half| normals[half.face.0 as usize]);
        let direction = unit(sub(
            source.positions[first.destination.0 as usize],
            source.positions[first.origin.0 as usize],
        ))?;
        let sine = dot(cross(a, b), direction);
        let angle = sine.atan2(dot(a, b)).to_degrees();
        if angle <= 1.0 || angle >= 179.0 {
            return Err(invalid(format!(
                "selected edge {} requires a convex angle strictly between 1 and 179 degrees (found {angle})",
                edge.0
            )));
        }
        marked[edge.0 as usize] = true;
        for vertex in [first.origin, first.destination] {
            degree[vertex.0 as usize] += 1;
        }
        let sum = add(a, b);
        cuts.push(Cut {
            origin: source.positions[first.origin.0 as usize],
            normal: unit(sum)?,
            offset: -width * (length(cross(a, b)) / length(sum)),
            material: source.faces[first.face.0 as usize]
                .meta
                .material
                .min(source.faces[second.face.0 as usize].meta.material),
            tag: "bevel",
        });
    }
    for (vertex, count) in degree.into_iter().enumerate() {
        work.step(1)?;
        if count >= 3 {
            work.ledger.charge_memory(size_of::<Cut>())?;
            cuts.push(corner_cut(
                source, vertex, &marked, &normals, width, eps, &mut work,
            )?);
        }
    }
    clip::cut_mesh(source, &cuts, &marked, eps, &mut work)
}

struct Work<'a> {
    ledger: &'a mut ModelLedger,
    cancel: Option<&'a CancellationToken>,
}

impl Work<'_> {
    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        if self.cancel.is_some_and(CancellationToken::is_cancelled) {
            return Err(ModelError::new(
                ModelErrorKind::Cancelled,
                "bevel cancelled",
            ));
        }
        self.ledger.charge_work(count)
    }
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

fn unit(v: Vec3D) -> Result<Vec3D, ModelError> {
    normalize(v).ok_or_else(|| invalid("degenerate bevel plane"))
}

struct Cut {
    origin: Vec3D,
    normal: Vec3D,
    offset: f64,
    material: MaterialSlotId,
    tag: &'static str,
}

impl Cut {
    fn distance(&self, p: Vec3D) -> f64 {
        dot(self.normal, sub(p, self.origin)) - self.offset
    }
}

fn supporting_normals(
    mesh: &PolyMesh,
    eps: f64,
    work: &mut Work<'_>,
) -> Result<Vec<Vec3D>, ModelError> {
    // Every outward face plane of a convex solid supports the entire mesh.
    work.ledger
        .charge_buffer(mesh.faces.len(), size_of::<Vec3D>())?;
    let mut normals = Vec::with_capacity(mesh.faces.len());
    for (i, face) in mesh.faces.iter().enumerate() {
        let n = mesh.face_normal(FaceId(i as u32))?;
        let origin = mesh.positions[face.corners[0].vertex.0 as usize];
        work.step(face.corners.len())?;
        if face
            .corners
            .iter()
            .any(|c| dot(n, sub(mesh.positions[c.vertex.0 as usize], origin)).abs() > eps)
        {
            return Err(invalid("bevel requires planar faces"));
        }
        for chunk in mesh.positions.chunks(256) {
            work.step(chunk.len())?;
            if chunk.iter().any(|&p| dot(n, sub(p, origin)) > eps) {
                return Err(invalid("bevel requires a single convex polyhedron"));
            }
        }
        normals.push(n);
    }
    // The validated surface is embedded. A connected convex polyhedron has Euler characteristic 2.
    if mesh.positions.len().checked_add(mesh.faces.len()) != mesh.edges().len().checked_add(2) {
        return Err(invalid("bevel requires a single convex component"));
    }
    Ok(normals)
}

fn corner_cut(
    mesh: &PolyMesh,
    vertex: usize,
    marked: &[bool],
    normals: &[Vec3D],
    width: f64,
    eps: f64,
    work: &mut Work<'_>,
) -> Result<Cut, ModelError> {
    let origin = mesh.positions[vertex];
    let first = mesh.vertex_outgoing()[vertex].ok_or_else(|| invalid("empty corner fan"))?;
    let mut current = first;
    let mut rays = Vec::new();
    let mut material = MaterialSlotId(u32::MAX);
    loop {
        work.step(1)?;
        let outgoing = mesh.half_edges()[current.0 as usize];
        let incoming =
            mesh.half_edges()[outgoing.twin.ok_or_else(|| invalid("open corner fan"))?.0 as usize];
        current = incoming.next;
        let next = mesh.half_edges()[current.0 as usize];
        material = material.min(mesh.faces[next.face.0 as usize].meta.material);
        // A coplanar seam partitions one supporting face. Its original segment
        // is clipped and retained, but it does not define a corner inset line.
        if length(sub(
            normals[incoming.face.0 as usize],
            normals[outgoing.face.0 as usize],
        )) > 64.0 * f64::EPSILON
        {
            let direction = unit(sub(mesh.positions[outgoing.destination.0 as usize], origin))?;
            let inset = if marked[outgoing.edge.0 as usize] {
                width
            } else {
                0.0
            };
            rays.push((direction, inset));
        }
        if current == first {
            break;
        }
    }
    let mut points = Vec::with_capacity(rays.len());
    for (&(a, inset_a), &(b, inset_b)) in rays.iter().zip(rays.iter().cycle().skip(1)) {
        // Moving along either side by w / sin(theta) sets back w from the opposite side.
        let sin = length(cross(a, b));
        if sin <= 64.0 * f64::EPSILON {
            return Err(invalid("degenerate inset lines in bevel corner"));
        }
        points.push(add(
            mul_scalar(a, inset_b / sin),
            mul_scalar(b, inset_a / sin),
        ));
    }
    let p = points[0];
    let area = points[1..].windows(2).fold([0.0; 3], |sum, pair| {
        add(sum, cross(sub(pair[0], p), sub(pair[1], p)))
    });
    let mut normal = unit(area)?;
    if dot(normal, p) > 0.0 {
        normal = mul_scalar(normal, -1.0);
    }
    if points.iter().any(|&q| dot(normal, sub(q, p)).abs() > eps) || dot(normal, p) >= -eps {
        return Err(invalid(
            "unsupported high-valence bevel corner: face insets require a common cutting plane",
        ));
    }
    Ok(Cut {
        origin,
        normal,
        offset: dot(normal, p),
        material,
        tag: "bevel_corner",
    })
}
