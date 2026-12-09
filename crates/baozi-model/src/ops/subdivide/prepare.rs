use super::{Counts, SubdivisionScheme, charge_tags, invalid, stencil};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::material::TagId;
use crate::math::{cross, dot, normalize, sub};
use crate::mesh::{CornerNormalEdits, EdgeMarks, Face, FaceId, PolyMesh};
use crate::{ModelError, ModelLedger};

pub(super) fn check_valence(mesh: &PolyMesh, control: CsgControl<'_>) -> Result<(), ModelError> {
    let edges = mesh.half_edges();
    let next = |edge: usize| {
        edges[edge]
            .twin
            .map(|twin| edges[twin.0 as usize].next.0 as usize)
    };
    for (index, start) in mesh.vertex_outgoing().iter().enumerate() {
        control.check()?;
        if let Some(first) = start {
            let first = first.0 as usize;
            let second = next(first);
            if second == Some(first) || second.and_then(next) == Some(first) {
                return Err(invalid(format!(
                    "subdivision vertex {index} requires valence at least 3"
                )));
            }
        }
    }
    Ok(())
}

pub(super) fn select_creases(
    mesh: &PolyMesh,
    creases: &[super::CreaseRule],
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<f64>, ModelError> {
    ledger.charge_buffer(mesh.edges().len(), size_of::<f64>())?;
    let mut sharpness = vec![0.0f64; mesh.edges().len()];
    for rule in creases {
        control.check()?;
        if !rule.weight.is_finite() || rule.weight < 0.0 {
            return Err(invalid("crease weight must be finite and nonnegative"));
        }
        let edges = rule
            .selector
            .select_with_origin(mesh, implicit_origin, ledger, control)?;
        rule.assertion.check(edges.len())?;
        for edge in edges {
            control.check()?;
            let weight = &mut sharpness[edge.0 as usize];
            *weight = weight.max(rule.weight);
        }
    }
    Ok(sharpness)
}

pub(super) fn split_input(
    source: &PolyMesh,
    scheme: SubdivisionScheme,
    sharpness: &mut Vec<f64>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<PolyMesh>, ModelError> {
    ledger.charge_buffer(source.faces.len(), size_of::<bool>())?;
    ledger.charge_work(source.half_edges().len())?;
    let mut plan = Vec::with_capacity(source.faces.len());
    let mut extra_faces = 0usize;
    let mut max_split = 0usize;
    for (i, face) in source.faces.iter().enumerate() {
        control.check()?;
        let n = face.corners.len();
        let id = FaceId(i as u32);
        let split = n > 3
            && (scheme == SubdivisionScheme::Loop
                || source.requires_control_split(id)
                || !center_in_kernel(source, id, face, control)?);
        if split {
            extra_faces = extra_faces.checked_add(n - 3).ok_or_else(overflow)?;
            max_split = max_split.max(n);
        }
        plan.push(split);
    }
    if extra_faces == 0 {
        return Ok(None);
    }
    let counts = Counts {
        vertices: source.positions.len(),
        edges: source
            .edges()
            .len()
            .checked_add(extra_faces)
            .ok_or_else(overflow)?,
        faces: source
            .faces
            .len()
            .checked_add(extra_faces)
            .ok_or_else(overflow)?,
    };
    counts.charge_mesh(ledger)?;
    ledger.charge_buffer(source.boolean_seam_edges().len(), 64)?;
    ledger.charge_buffer(source.triangulation_diagonals().len(), 64)?;
    charge_tags(source, ledger, control)?;
    ledger.charge_buffer(max_split, 256)?;
    for (i, (face, &split)) in source.faces.iter().zip(&plan).enumerate() {
        control.check()?;
        let n = face.corners.len();
        if split {
            ledger.charge_work(if source.has_tessellation(FaceId(i as u32)) {
                n
            } else {
                product(n, n)?
            })?;
        }
        let copies = if split { n - 2 } else { 1 };
        ledger.charge_buffer(product(copies, face.meta.tags.len())?, size_of::<TagId>())?;
        ledger.charge_buffer(
            product(copies - 1, face.meta.origins.len())?,
            size_of::<TagId>(),
        )?;
    }

    let mut faces = Vec::with_capacity(counts.faces);
    let mut tessellations = Vec::new();
    let mut overrides = CornerNormalEdits::default();
    for (i, (face, split)) in source.faces.iter().zip(plan).enumerate() {
        control.check()?;
        let id = FaceId(i as u32);
        if split {
            for triangle in source.triangulate_face_with_control(id, control)? {
                control.check()?;
                for (corner, local) in triangle.into_iter().enumerate() {
                    overrides.push(
                        FaceId(faces.len() as u32),
                        corner,
                        source.corner_normal(id, local),
                        ledger,
                    )?;
                }
                faces.push(Face {
                    corners: triangle.map(|corner| face.corners[corner]).into(),
                    meta: face.meta.clone(),
                });
            }
        } else {
            if source.has_tessellation(id) {
                ledger.charge_work(face.corners.len())?;
                ledger.charge_buffer(face.corners.len(), 2 * size_of::<[u32; 3]>())?;
                let triangles = source
                    .tessellated_face_with(id, &mut || control.check())?
                    .expect("stored triangles");
                tessellations.push((FaceId(faces.len() as u32), triangles.to_vec()));
            }
            for (corner, normal) in source.face_corner_normals(id) {
                control.check()?;
                overrides.push(FaceId(faces.len() as u32), corner, Some(normal), ledger)?;
            }
            faces.push(face.clone());
        }
    }
    let mut mesh = PolyMesh::new_with_control(
        source.positions.clone(),
        faces,
        source.tags.clone(),
        control,
    )?;
    mesh.origins = source.origins.clone();
    for (id, triangles) in tessellations {
        control.check()?;
        mesh.set_render_tessellation(id, triangles)?;
    }
    overrides.apply(&mut mesh, ledger, control)?;
    let mut remapped = vec![0.0; mesh.edges().len()];
    for (index, weight) in remapped.iter_mut().enumerate() {
        control.check()?;
        let [a, b] = mesh.edges()[index].vertices;
        let mut marks = source.edge_marks([a, b]);
        if let Some(id) = source.edge_id([a, b]) {
            *weight = sharpness[id.0 as usize];
        } else {
            marks |= EdgeMarks::CONSTRUCTION;
        }
        mesh.mark_edge_categories(a, b, marks);
    }
    *sharpness = remapped;
    Ok(Some(mesh))
}

fn center_in_kernel(
    mesh: &PolyMesh,
    id: FaceId,
    face: &Face,
    control: CsgControl<'_>,
) -> Result<bool, ModelError> {
    let center = stencil::face_point(mesh, face, control)?;
    let Some(normal) = normalize(mesh.face_area_vector_with(id, &mut || control.check())?) else {
        return Ok(false);
    };
    for i in 0..face.corners.len() {
        control.check()?;
        let [a, b] = [i, (i + 1) % face.corners.len()]
            .map(|j| mesh.positions[face.corners[j].vertex.0 as usize]);
        if dot(normal, cross(sub(b, a), sub(center, a))) <= 0.0 {
            return Ok(false);
        }
    }
    Ok(true)
}
