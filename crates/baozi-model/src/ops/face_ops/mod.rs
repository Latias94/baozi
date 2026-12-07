//! Insets and extrusions of selected faces on closed polygon meshes.

use std::ops::Range;

use baozi_core::CancellationToken;

use super::{charge_mesh, charge_tags, invalid};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::math::Vec3D;
use crate::mesh::{FaceId, PolyMesh, VertId};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelError, ModelErrorKind, ModelLedger};

mod deliver;
mod geometry;
mod layout;

/// Insets selected planar faces by a positive perpendicular setback in mesh units.
/// Positive `depth` recesses the cap, and negative `depth` raises it.
/// With `individual` false, connected faces sharing a plane inset together.
#[allow(clippy::too_many_arguments)]
pub fn inset_faces(
    mesh: &PolyMesh,
    selector: &FaceSelector,
    distance: f64,
    depth: f64,
    individual: bool,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    let work = Work::with_cancel(ledger, cancel);
    let op = Operation::Inset { distance, depth };
    apply(op, mesh, (selector, None), individual, assertion, work)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn inset_faces_with_control(
    mesh: &PolyMesh,
    selector: &FaceSelector,
    distance: f64,
    depth: f64,
    individual: bool,
    assertion: &SelectorAssertion,
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    let op = Operation::Inset { distance, depth };
    let work = Work { ledger, control };
    let selection = (selector, implicit_origin);
    apply(op, mesh, selection, individual, assertion, work)
}

/// Extrudes selected faces by a signed distance and a positive uniform scale.
/// With `individual` false, each edge-connected region moves as one cap, using
/// its surface centroid and area-weighted normal. Zero distance requires a scale change.
#[allow(clippy::too_many_arguments)]
pub fn extrude_faces(
    mesh: &PolyMesh,
    selector: &FaceSelector,
    distance: f64,
    scale: f64,
    individual: bool,
    assertion: &SelectorAssertion,
    ledger: &mut ModelLedger,
    cancel: Option<&CancellationToken>,
) -> Result<PolyMesh, ModelError> {
    let work = Work::with_cancel(ledger, cancel);
    let op = Operation::Extrude { distance, scale };
    apply(op, mesh, (selector, None), individual, assertion, work)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn extrude_faces_with_control(
    mesh: &PolyMesh,
    selector: &FaceSelector,
    distance: f64,
    scale: f64,
    individual: bool,
    assertion: &SelectorAssertion,
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    let op = Operation::Extrude { distance, scale };
    let work = Work { ledger, control };
    let selection = (selector, implicit_origin);
    apply(op, mesh, selection, individual, assertion, work)
}

#[derive(Clone, Copy)]
enum Operation {
    Inset { distance: f64, depth: f64 },
    Extrude { distance: f64, scale: f64 },
}

struct Work<'a> {
    ledger: &'a mut ModelLedger,
    control: CsgControl<'a>,
}

impl<'a> Work<'a> {
    fn with_cancel(ledger: &'a mut ModelLedger, cancel: Option<&'a CancellationToken>) -> Self {
        let control = CsgControl {
            cancel,
            deadline: None,
        };
        Self { ledger, control }
    }

    fn step(&mut self, count: usize) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(count)
    }

    fn vec<T>(&mut self, count: usize) -> Result<Vec<T>, ModelError> {
        self.ledger.charge_buffer(count, size_of::<T>())?;
        Ok(Vec::with_capacity(count))
    }
}

struct SourceFace {
    edges: Range<usize>,
    triangles: Vec<[usize; 3]>,
}

const UNSELECTED: usize = usize::MAX;
const PENDING: usize = usize::MAX - 1;

fn apply(
    op: Operation,
    mesh: &PolyMesh,
    (selector, implicit_origin): (&FaceSelector, Option<&str>),
    individual: bool,
    assertion: &SelectorAssertion,
    mut work: Work<'_>,
) -> Result<PolyMesh, ModelError> {
    work.control.check()?;
    let valid_dimensions = match op {
        Operation::Inset { distance, depth } => {
            distance > 0.0 && distance.is_finite() && depth.is_finite()
        }
        Operation::Extrude { distance, scale } => {
            distance.is_finite()
                && scale.is_finite()
                && scale > 0.0
                && (distance != 0.0 || scale != 1.0)
        }
    };
    if !valid_dimensions {
        return Err(invalid("invalid face inset or extrusion dimensions"));
    }
    let (_, components) = mesh.validate_surface_mesh_with_scratch(work.ledger, work.control, 0)?;
    let selected = selector.select_with_origin(mesh, implicit_origin, work.ledger, work.control)?;
    assertion.check(selected.len())?;
    if selected.is_empty() {
        return copy_unchanged(mesh, &mut work);
    }
    let nf = mesh.faces.len();
    charge_tags(mesh, work.ledger, work.control)?;
    let mut prepared = work.vec(nf)?;
    let mut first = 0;
    let mut max_corners = 0;
    for (i, face) in mesh.faces.iter().enumerate() {
        let id = FaceId(i as u32);
        let n = face.corners.len();
        max_corners = max_corners.max(n);
        work.step(if mesh.has_tessellation(id) {
            n
        } else {
            product(n, n)?
        })?;
        work.ledger.charge_buffer(n, 256)?;
        let triangles = mesh.triangulate_face_with_control(id, work.control)?;
        prepared.push(SourceFace {
            edges: first..first + n,
            triangles,
        });
        first += n;
    }
    let regions = geometry::partition(mesh, &selected, &prepared, op, individual, &mut work)?;
    let walls = regions.walls;
    let vertices = sum(mesh.positions.len(), walls)?;
    let faces = sum(nf, walls)?;
    let corners = sum(mesh.half_edges().len(), product(4, walls)?)?;
    charge_mesh(work.ledger, vertices, faces, corners)?;
    let prepaid = PolyMesh::prepay_validation_scratch(
        work.ledger,
        vertices,
        corners - 2 * faces,
        max_corners.max(4),
        components,
    )?;
    let layout = layout::Layout::new(mesh, regions, vertices, &mut work)?;
    let out = deliver::build(mesh, &prepared, op, layout, &mut work)?;
    match out.validate_surface_mesh_with_scratch(work.ledger, work.control, prepaid) {
        Ok(_) => Ok(out),
        Err(error) if error.kind == ModelErrorKind::NonManifoldInput => Err(invalid(error.message)),
        Err(error) => Err(error),
    }
}

fn copy_unchanged(mesh: &PolyMesh, work: &mut Work<'_>) -> Result<PolyMesh, ModelError> {
    charge_mesh(
        work.ledger,
        mesh.positions.len(),
        mesh.faces.len(),
        mesh.half_edges().len(),
    )?;
    charge_tags(mesh, work.ledger, work.control)?;
    for marks in [
        mesh.hard_edges(),
        mesh.boolean_seam_edges(),
        mesh.construction_edges(),
        mesh.triangulation_diagonals(),
    ] {
        work.step(marks.len())?;
        work.ledger.charge_buffer(marks.len(), 64)?;
    }
    for (i, face) in mesh.faces.iter().enumerate() {
        work.step(sum(face.meta.tags.len(), face.meta.origins.len())?)?;
        work.ledger
            .charge_buffer(face.meta.tags.len(), size_of::<crate::material::TagId>())?;
        if mesh.has_tessellation(FaceId(i as u32)) {
            work.ledger
                .charge_buffer(face.corners.len() - 2, size_of::<[u32; 3]>())?;
        }
    }
    let copy = mesh.clone();
    work.control.check()?;
    Ok(copy)
}

fn sum(a: usize, b: usize) -> Result<usize, ModelError> {
    a.checked_add(b).ok_or_else(overflow)
}

fn point(mesh: &PolyMesh, id: VertId) -> Vec3D {
    mesh.positions[id.0 as usize]
}

fn twin(mesh: &PolyMesh, edge: usize) -> usize {
    let edge = &mesh.half_edges()[edge];
    edge.twin.expect("validated closed edge").0 as usize
}
