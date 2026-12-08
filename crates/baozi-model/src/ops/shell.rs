//! Wall thickness on closed polygon surfaces.

use super::motion_swept::{self, Trajectory};
use super::{charge_mesh, charge_tags, invalid, quad_triangles};
use crate::budget::{overflow, product};
use crate::csg::CsgControl;
use crate::material::{FaceMeta, PlanarUvBasis, TagId, TagInterner, UvScaleMode};
use crate::math::{Vec3D, cross, dot, mul_scalar, normalize, sub};
use crate::mesh::{Corner, EdgeMarks, Face, FaceId, PolyMesh, VertId};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::{ModelError, ModelErrorKind, ModelLedger};
use baozi_core::CancellationToken;
use serde::{Deserialize, Serialize};

mod offset;
mod opening;
mod surface;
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

/// Builds a closed wall from a closed, possibly non-convex or disconnected surface.
/// Selected coplanar patches become openings with fixed rim planes. Opening
/// perimeters must be vertex-disjoint and every component must retain faces.
/// Smooth inconsistent supports can use a bounded approximation of the thickness.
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
        None,
        ledger,
        CsgControl {
            cancel,
            deadline: None,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn make_shell_with_control(
    source: &PolyMesh,
    thickness: f64,
    direction: ShellDirection,
    open_faces: Option<&FaceSelector>,
    assertion: &SelectorAssertion,
    implicit_origin: Option<&str>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<PolyMesh, ModelError> {
    control.check()?;
    if !thickness.is_finite() || thickness <= 0. {
        return Err(invalid("wall thickness must be finite and positive"));
    }
    let (_, components) = source.validate_surface_mesh_with_scratch(ledger, control, 0)?;
    let selection = if let Some(selector) = open_faces {
        let selection = selector.select_with_origin(source, implicit_origin, ledger, control)?;
        assertion.check(selection.len())?;
        SelectorAssertion::NonEmpty.check(selection.len())?;
        selection
    } else {
        assertion.check(0)?;
        Vec::new()
    };
    let opening = opening::Openings::new(source, &selection, ledger, control)?;
    let mut layers = Layers::new(source, &opening, ledger, control)?;
    let (mut retained_corners, mut max_corners) = (0, 0);
    for (i, face) in source.faces.iter().enumerate() {
        control.check()?;
        if opening.normal(i).is_none() {
            retained_corners += face.corners.len();
            max_corners = max_corners.max(face.corners.len());
        }
    }
    let retained_faces = source.faces.len() - selection.len();
    let vertices = product(2, layers.starts.len())?;
    let faces = product(2, retained_faces)?
        .checked_add(opening.edges)
        .ok_or_else(overflow)?;
    let corners = product(2, retained_corners)?
        .checked_add(product(4, opening.edges)?)
        .ok_or_else(overflow)?;
    let triangles = corners - 2 * faces;
    charge_mesh(ledger, vertices, faces, corners)?;
    charge_tags(source, ledger, control)?;
    ledger.charge_buffer(faces, size_of::<Vec<[u32; 3]>>())?;
    ledger.charge_buffer(
        triangles,
        size_of::<[u32; 3]>() + size_of::<[Trajectory; 3]>(),
    )?;
    // An opening can split a component's retained faces. The validator bills
    // any additional components beyond this lower bound as it finds them.
    let component_floor = if selection.is_empty() {
        product(2, components)?
    } else {
        components
    };
    let prepaid = PolyMesh::prepay_validation_scratch(
        ledger,
        vertices,
        triangles,
        if opening.edges == 0 {
            max_corners
        } else {
            max_corners.max(4)
        },
        component_floor,
    )?;

    let surfaces = surface::Surface::new(
        source,
        &opening,
        retained_corners - 2 * retained_faces,
        ledger,
        control,
    )?;
    let sides = match direction {
        ShellDirection::Inward => [0., -1.],
        ShellDirection::Outward => [1., 0.],
        ShellDirection::Centered => [0.5, -0.5],
    };
    layers.positions.resize(vertices, [0.; 3]);
    let width = layers.starts.len();
    for (i, &vertex) in layers.starts.iter().enumerate() {
        let index = vertex.0 as usize;
        let [outer, inner] = offset::positions(
            source.positions[index],
            &surfaces.planes[index],
            surfaces.sharp[index],
            thickness,
            sides,
            ledger,
            control,
        )?;
        layers.positions[i] = outer;
        layers.positions[i + width] = inner;
    }
    let arcs = opening.arcs(source, &layers, ledger, control)?;
    let fillet_triangles = surfaces.fillet_triangles(source, &layers, ledger, control)?;
    let mut tags = source.tags.clone();
    let inner_tag = intern_tag(&mut tags, "shell_inner", ledger)?;
    let rim_tag = (opening.edges != 0)
        .then(|| intern_tag(&mut tags, "shell_rim", ledger))
        .transpose()?;
    let mut delivery = Delivery {
        source,
        layers: &layers,
        control,
        faces: Vec::with_capacity(faces),
        tessellations: Vec::with_capacity(faces),
        trajectories: Vec::with_capacity(triangles),
    };
    let mut base = 0;
    for (i, face) in source.faces.iter().enumerate() {
        control.check()?;
        let end = base + face.corners.len();
        if let Some(normal) = opening.normal(i) {
            for (h, &arc) in source.half_edges()[base..end].iter().zip(&arcs[base..end]) {
                control.check()?;
                let Some(arc) = arc else { continue };
                let wall = source.half_edges()[h.twin.expect("closed edge").0 as usize].face;
                let meta = &source.faces[wall.0 as usize].meta;
                charge_metadata_work(meta, 1, ledger)?;
                ledger.charge_buffer(meta.tags.len() + 1, 8)?;
                ledger.charge_buffer(meta.origins.len(), size_of::<TagId>())?;
                let (mut rim, tris) = rim_face(
                    &layers,
                    [h.origin, h.destination],
                    normal,
                    arc,
                    thickness,
                    meta.clone(),
                )?;
                tag(&mut rim, rim_tag.expect("opening tag"));
                delivery.push(rim, tris.map(|tri| (tri, normal)))?;
            }
        } else {
            charge_metadata_work(&face.meta, 2, ledger)?;
            ledger.charge_buffer(face.meta.tags.len() + 1, 16)?;
            // The source tag charge covers one origin copy per source face.
            ledger.charge_buffer(face.meta.origins.len(), size_of::<TagId>())?;
            let vertices = fillet_triangles.get(i).copied().flatten();
            let replacement = vertices.map(|vertices| {
                let [a, b, c] = vertices.map(|v| source.positions[v.0 as usize]);
                surface::Triangle {
                    corners: [0, 1, 2],
                    normal: normalize(cross(sub(b, a), sub(c, a))).expect("valid fillet triangle"),
                }
            });
            let tessellation = if replacement.is_some() {
                replacement.as_slice()
            } else {
                surfaces.faces[i].as_slice()
            };
            let last = face.corners.len() as u32 - 1;
            for inner in [false, true] {
                let mut wall = face.clone();
                if let Some(vertices) = vertices {
                    let basis = wall
                        .meta
                        .uv_basis
                        .expect("fillet face has a planar projection");
                    for (corner, vertex) in wall.corners.iter_mut().zip(vertices) {
                        *corner = Corner {
                            vertex,
                            uv0: basis.project(source.positions[vertex.0 as usize]),
                        };
                    }
                }
                if inner {
                    wall.corners.reverse();
                    tag(&mut wall, inner_tag);
                }
                for c in &mut wall.corners {
                    control.check()?;
                    c.vertex = layers.vertex(c.vertex, inner);
                    if sides[usize::from(inner)] != 0.
                        && wall.meta.uv_scale_mode == UvScaleMode::WorldTexelDensity
                        && let Some(basis) = wall.meta.uv_basis
                    {
                        c.uv0 = basis.project(layers.point(c.vertex));
                    }
                }
                let triangles = tessellation.iter().map(|tri| {
                    let [a, b, c] = tri.corners;
                    if inner {
                        ([last - a, last - c, last - b], mul_scalar(tri.normal, -1.))
                    } else {
                        (tri.corners, tri.normal)
                    }
                });
                delivery.push(wall, triangles)?;
            }
        }
        base = end;
    }
    motion_swept::check(&delivery.trajectories, ledger, control)?;
    let Delivery {
        faces,
        tessellations,
        ..
    } = delivery;
    let mut mesh =
        PolyMesh::new_with_control(std::mem::take(&mut layers.positions), faces, tags, control)?;
    mesh.origins = source.origins.clone();
    for (i, triangles) in tessellations.into_iter().enumerate() {
        control.check()?;
        mesh.set_face_tessellation(FaceId(i as u32), triangles)?;
    }
    for edge in surfaces.edges() {
        control.check()?;
        let marks = source.edge_marks(edge);
        if marks.is_empty() {
            continue;
        }
        for category in [
            EdgeMarks::HARD,
            EdgeMarks::BOOLEAN_SEAM,
            EdgeMarks::TRIANGULATION_DIAGONAL,
        ] {
            if marks.contains(category) {
                ledger.charge_buffer(2, 64)?;
            }
        }
        for inner in [false, true] {
            let [a, b] = edge.map(|v| layers.vertex(v, inner));
            mesh.mark_edge_categories(a, b, marks);
        }
    }
    mesh.validate_surface_mesh_with_scratch(ledger, control, prepaid)
        .map_err(|error| {
            if error.kind == ModelErrorKind::NonManifoldInput {
                invalid(format!("invalid shell offset: {}", error.message))
            } else {
                error
            }
        })?;
    Ok(mesh)
}

struct Layers {
    outer_ids: Vec<Option<VertId>>,
    starts: Vec<VertId>,
    positions: Vec<Vec3D>,
}

impl Layers {
    fn new(
        source: &PolyMesh,
        openings: &opening::Openings,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let vertices = source.positions.len();
        ledger.charge_buffer(vertices, size_of::<VertId>())?;
        ledger.charge_work(vertices)?;
        let mut starts = Vec::with_capacity(vertices);
        if openings.edges == 0 {
            for index in 0..vertices {
                control.check()?;
                starts.push(VertId(index as u32));
            }
            return Ok(Self {
                outer_ids: Vec::new(),
                starts,
                positions: Vec::new(),
            });
        }
        ledger.charge_buffer(vertices, size_of::<Option<VertId>>())?;
        ledger.charge_work(source.half_edges().len())?;
        let mut outer_ids = vec![None; vertices];
        for edge in source.half_edges() {
            control.check()?;
            if openings.normal(edge.face.0 as usize).is_none() {
                outer_ids[edge.origin.0 as usize] = Some(VertId(0));
            }
        }
        for (index, out) in outer_ids.iter_mut().enumerate() {
            control.check()?;
            if out.is_some() {
                *out = Some(VertId(starts.len() as u32));
                starts.push(VertId(index as u32));
            }
        }
        Ok(Self {
            outer_ids,
            starts,
            positions: Vec::new(),
        })
    }

    fn vertex(&self, source: VertId, inner: bool) -> VertId {
        let outer = if self.outer_ids.is_empty() {
            source
        } else {
            self.outer_ids[source.0 as usize].expect("retained vertex")
        };
        VertId(outer.0 + if inner { self.starts.len() as u32 } else { 0 })
    }

    fn point(&self, vertex: VertId) -> Vec3D {
        self.positions[vertex.0 as usize]
    }
}

struct Delivery<'a, 'control> {
    source: &'a PolyMesh,
    layers: &'a Layers,
    control: CsgControl<'control>,
    faces: Vec<Face>,
    tessellations: Vec<Vec<[u32; 3]>>,
    trajectories: Vec<[Trajectory; 3]>,
}

impl Delivery<'_, '_> {
    fn push(
        &mut self,
        face: Face,
        triangles: impl IntoIterator<Item = ([u32; 3], Vec3D)>,
    ) -> Result<(), ModelError> {
        let mut tessellation = Vec::with_capacity(face.corners.len() - 2);
        for (triangle, normal) in triangles {
            self.control.check()?;
            let ids = triangle.map(|i| face.corners[i as usize].vertex);
            let [a, b, c] = ids.map(|id| self.layers.point(id));
            let area = dot(cross(sub(b, a), sub(c, a)), normal);
            if !area.is_finite() || area <= 0. {
                return Err(invalid("shell collapses or reverses a delivered triangle"));
            }
            self.trajectories.push(ids.map(|vertex| {
                let source_id = self.layers.starts[vertex.0 as usize % self.layers.starts.len()];
                Trajectory {
                    start: self.source.positions[source_id.0 as usize],
                    end: self.layers.point(vertex),
                    vertex,
                }
            }));
            tessellation.push(triangle);
        }
        self.faces.push(face);
        self.tessellations.push(tessellation);
        Ok(())
    }
}

fn charge_metadata_work(
    meta: &FaceMeta,
    copies: usize,
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    // The inner wall or rim also scans its copied tags before adding its own tag.
    ledger.charge_work(product(copies + 1, meta.tags.len())?)?;
    ledger.charge_work(product(copies, meta.origins.len())?)
}

fn intern_tag(
    tags: &mut TagInterner,
    name: &str,
    ledger: &mut ModelLedger,
) -> Result<TagId, ModelError> {
    if let Some(id) = tags.get(name) {
        return Ok(id);
    }
    ledger.charge_memory(128 + 2 * name.len())?;
    Ok(tags.intern(name))
}

fn tag(face: &mut Face, id: TagId) {
    if !face.meta.tags.contains(&id) {
        face.meta.tags.push(id);
    }
}

fn rim_face(
    layers: &Layers,
    [a, b]: [VertId; 2],
    normal: Vec3D,
    arc: f64,
    thickness: f64,
    mut meta: FaceMeta,
) -> Result<(Face, [[u32; 3]; 2]), ModelError> {
    let ids = [
        layers.vertex(a, false),
        layers.vertex(b, false),
        layers.vertex(b, true),
        layers.vertex(a, true),
    ];
    let points = ids.map(|v| layers.point(v));
    let [p, q, _, r] = points;
    let u = normalize(sub(q, p)).ok_or_else(|| invalid("collapsed rim edge"))?;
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
    let tris = quad_triangles(points, normal)
        .ok_or_else(|| invalid("collapsed or inverted rim triangle"))?;
    let corners = ids
        .into_iter()
        .zip(points)
        .map(|(vertex, point)| Corner {
            vertex,
            uv0: basis.project(point),
        })
        .collect();
    meta.uv_basis = Some(basis);
    meta.uv_metric_tangents = None;
    Ok((Face { corners, meta }, tris))
}
