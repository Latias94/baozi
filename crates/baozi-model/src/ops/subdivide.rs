//! Catmull–Clark and Loop subdivision with uniform semi-sharp creases.

use serde::{Deserialize, Serialize};

use super::{charge_mesh, charge_tags, invalid, planar_face};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::material::{TagId, UvScaleMode};
use crate::mesh::{Corner, EdgeId, EdgeMarks, Face, FaceId, PolyMesh, VertId, canonical_edge};
use crate::selector::{EdgeSelector, SelectorAssertion};
use crate::{ModelError, ModelLedger};

mod normals;
mod prepare;
mod stencil;

/// The subdivision scheme used to refine a closed polygon mesh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum SubdivisionScheme {
    /// Catmull–Clark refinement with quad output.
    #[default]
    CatmullClark,
    /// Loop refinement with Warren vertex weights and triangle output.
    Loop,
}

/// Initial sharpness for the logical edges selected by one rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreaseRule {
    /// Predicate on the original polygon edges.
    pub selector: EdgeSelector,
    /// Finite, nonnegative sharpness. Each refinement reduces it by one.
    pub weight: f64,
    /// Expected cardinality of the selector result.
    #[serde(default, skip_serializing_if = "crate::recipe::is_default")]
    pub assertion: SelectorAssertion,
}

/// Refines a closed embedded surface by one to five levels.
///
/// Loop splits polygons into their delivered triangles before refining. Catmull–Clark
/// does this for explicitly split control faces or faces whose mean lies outside
/// the strict kernel of the face. These diagonals are smooth construction edges.
/// Each child face interpolates its source face's UVs and custom corner normals independently. With
/// `smooth_normals`, nonzero smoothing groups are preserved and zero becomes one.
/// Otherwise all child faces use flat shading. Incoming hard edges continue to split
/// normals on their descendants. Geometric sharpness comes from this call's rules.
pub fn subdivide_with_control(
    mesh: &PolyMesh,
    levels: u32,
    scheme: SubdivisionScheme,
    creases: &[CreaseRule],
    smooth_normals: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    subdivide_with_origin(
        mesh,
        levels,
        scheme,
        creases,
        (
            smooth_normals,
            crate::CompileOptions::default().normal_shading(),
        ),
        None,
        ledger,
        control,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn subdivide_with_origin(
    mesh: &PolyMesh,
    levels: u32,
    scheme: SubdivisionScheme,
    creases: &[CreaseRule],
    (smooth_normals, shading): (bool, (f64, crate::NormalWeighting)),
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    if !(1..=5).contains(&levels) {
        return Err(invalid("subdivision levels must be from 1 to 5"));
    }
    ledger.check_segments(levels)?;
    mesh.ensure_adjacency_with(&mut || control.check())?;
    prepare::check_valence(mesh, control)?;
    let (_, component_count) = mesh.validate_surface_mesh_with_scratch(ledger, control, 0)?;
    let mut sharpness = prepare::select_creases(mesh, creases, implicit_origin, ledger, control)?;
    let mut result = prepare::split_input(mesh, scheme, &mut sharpness, ledger, control)?;
    for level in 1..=levels {
        let source = result.as_ref().unwrap_or(mesh);
        let counts = Counts::refined(source, scheme)?;
        let scratch = charge_level(source, counts, scheme, component_count, ledger, control)?;
        let mut next = refine(source, counts, scheme, &sharpness, smooth_normals, control)?;
        normals::propagate(source, &mut next, scheme, shading, ledger, control)?;
        sharpness = mark_child_edges(source, &mut next, &sharpness, level == levels, control)?;
        next.validate_surface_mesh_with_scratch(ledger, control, scratch)?;
        result = Some(next);
    }
    Ok(result.expect("at least one subdivision level"))
}

#[derive(Clone, Copy)]
struct Counts {
    vertices: usize,
    edges: usize,
    faces: usize,
}

impl Counts {
    fn refined(mesh: &PolyMesh, scheme: SubdivisionScheme) -> Result<Self, ModelError> {
        let vertices = mesh.positions.len();
        let edges = mesh.edges().len();
        let faces = mesh.faces.len();
        let edge_points = vertices.checked_add(edges).ok_or_else(overflow)?;
        match scheme {
            SubdivisionScheme::CatmullClark => Ok(Self {
                vertices: edge_points.checked_add(faces).ok_or_else(overflow)?,
                edges: product(edges, 4)?,
                faces: product(edges, 2)?,
            }),
            SubdivisionScheme::Loop => Ok(Self {
                vertices: edge_points,
                edges: product(edges, 2)?
                    .checked_add(product(faces, 3)?)
                    .ok_or_else(overflow)?,
                faces: product(faces, 4)?,
            }),
        }
    }

    fn charge_mesh(self, ledger: &mut ModelLedger) -> Result<(), ModelError> {
        charge_mesh(ledger, self.vertices, self.faces, product(self.edges, 2)?)?;
        // Sharpness by edge ID and arena space for construction/hard edge sets.
        ledger.charge_buffer(self.edges, size_of::<f64>() + 2 * 64)
    }
}

fn charge_level(
    mesh: &PolyMesh,
    counts: Counts,
    scheme: SubdivisionScheme,
    component_count: usize,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    counts.charge_mesh(ledger)?;
    charge_tags(mesh, ledger, control)?;
    for face in &mesh.faces {
        control.check()?;
        let children = match scheme {
            SubdivisionScheme::CatmullClark => face.corners.len(),
            SubdivisionScheme::Loop => 4,
        };
        // Includes the source face metadata copy used to create the child faces.
        ledger.charge_buffer(
            product(children + 1, face.meta.tags.len())?,
            size_of::<TagId>(),
        )?;
        ledger.charge_buffer(
            product(children, face.meta.origins.len())?,
            size_of::<TagId>(),
        )?;
    }
    ledger.charge_buffer(product(2, mesh.boolean_seam_edges().len())?, 64)?;
    ledger.charge_buffer(product(2, mesh.triangulation_diagonals().len())?, 64)?;
    let corners_per_face = match scheme {
        SubdivisionScheme::CatmullClark => {
            ledger.charge_buffer(counts.faces, size_of::<[[u32; 3]; 2]>())?;
            4
        }
        SubdivisionScheme::Loop => 3,
    };
    ledger.charge_work(product(mesh.half_edges().len(), 12)?)?;
    PolyMesh::prepay_validation_scratch(
        ledger,
        counts.vertices,
        product(counts.faces, corners_per_face - 2)?,
        corners_per_face,
        component_count,
    )
}

fn refine(
    source: &PolyMesh,
    counts: Counts,
    scheme: SubdivisionScheme,
    sharpness: &[f64],
    smooth_normals: bool,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    let vertices = source.positions.len();
    let face_start = vertices + source.edges().len();
    let mut points = vec![[0.0; 3]; counts.vertices];
    let (vertex_points, rest) = points.split_at_mut(vertices);
    let (edge_points, face_points) = rest.split_at_mut(source.edges().len());
    for (face, point) in source.faces.iter().zip(face_points.iter_mut()) {
        *point = stencil::face_point(source, face, control)?;
    }
    for (i, point) in vertex_points.iter_mut().enumerate() {
        *point = stencil::vertex_point(source, i, scheme, face_points, sharpness, control)?;
    }
    for (i, point) in edge_points.iter_mut().enumerate() {
        control.check()?;
        *point = stencil::edge_point(source, EdgeId(i as u32), scheme, face_points, sharpness[i])?;
    }

    let mut faces = Vec::with_capacity(counts.faces);
    let mut offset = 0;
    for (i, face) in source.faces.iter().enumerate() {
        control.check()?;
        let n = face.corners.len();
        let edges = &source.half_edges()[offset..offset + n];
        offset += n;
        let middle = |j: usize| Corner {
            vertex: edge_vertex(vertices, edges[j].edge),
            uv0: std::array::from_fn(|axis| {
                face.corners[j].uv0[axis].midpoint(face.corners[(j + 1) % n].uv0[axis])
            }),
        };
        let mut meta = face.meta.clone();
        meta.uv_basis = None;
        meta.uv_metric_tangents = None;
        meta.uv_scale_mode = UvScaleMode::AttachedToLocal;
        meta.smoothing_group = if smooth_normals {
            meta.smoothing_group.max(1)
        } else {
            0
        };
        let mut push = |corners| {
            faces.push(Face {
                corners,
                meta: meta.clone(),
            })
        };
        match scheme {
            SubdivisionScheme::CatmullClark => {
                let mut uv = [0.0f64; 2];
                for corner in &face.corners {
                    control.check()?;
                    for (sum, value) in uv.iter_mut().zip(corner.uv0) {
                        *sum += f64::from(value);
                    }
                }
                let center = Corner {
                    vertex: VertId((face_start + i) as u32),
                    uv0: uv.map(|sum| (sum / n as f64) as f32),
                };
                for (j, &corner) in face.corners.iter().enumerate() {
                    control.check()?;
                    push(vec![corner, middle(j), center, middle((j + n - 1) % n)]);
                }
            }
            SubdivisionScheme::Loop => {
                let [ab, bc, ca] = [0, 1, 2].map(middle);
                let [a, b, c] = [0, 1, 2].map(|j| face.corners[j]);
                for corners in [[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]] {
                    push(corners.into());
                }
            }
        }
    }
    let mut mesh = PolyMesh::new_with_control(points, faces, source.tags.clone(), control)?;
    mesh.origins = source.origins.clone();
    if scheme == SubdivisionScheme::CatmullClark {
        for i in 0..mesh.faces.len() {
            control.check()?;
            let id = FaceId(i as u32);
            if planar_face(&mesh, id, control)?.is_none() {
                let triangles = stencil::quad_triangles(&mesh, id)?;
                mesh.set_render_tessellation(id, triangles.into())?;
            }
        }
    }
    Ok(mesh)
}

fn edge_vertex(vertex_count: usize, edge: EdgeId) -> VertId {
    VertId((vertex_count + edge.0 as usize) as u32)
}

fn mark_child_edges(
    source: &PolyMesh,
    mesh: &mut PolyMesh,
    sharpness: &[f64],
    final_step: bool,
    control: CsgControl<'_>,
) -> Result<Vec<f64>, ModelError> {
    let mut next = if final_step {
        Vec::new()
    } else {
        vec![0.0; mesh.edges().len()]
    };
    for (i, edge) in source.edges().iter().enumerate() {
        control.check()?;
        let id = EdgeId(i as u32);
        let middle = edge_vertex(source.positions.len(), id);
        let mut marks = source.edge_marks(edge.vertices);
        if final_step && sharpness[i] >= 1.0 {
            marks |= EdgeMarks::HARD;
        }
        let child = (sharpness[i] - 1.0).max(0.0);
        for endpoint in edge.vertices {
            mesh.mark_edge_categories(endpoint, middle, marks);
            if !final_step && child > 0.0 {
                let index = mesh
                    .edge_id(canonical_edge(endpoint, middle))
                    .expect("refined edge");
                next[index.0 as usize] = child;
            }
        }
    }
    Ok(next)
}
