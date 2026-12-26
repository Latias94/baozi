use std::cell::Cell;

use baozi_core::{
    FrontFaceWinding, Handedness, LogicalMesh, MeshInstance, MeshInstanceId, NodeId, Positions,
    Primitive, Scene, TopologyKind,
};

use crate::deform::{ABSOLUTE_MORPH_ROW_BYTES, Morphs};
use crate::occurrence::{MeshPlacements, MeshSources};
use crate::{EvalError, EvaluatedPrimitive, ScenePose, WidePose, preview::topology::convex_planar};

use super::bvh::Bvh;
use super::control::{Stop, Work, WorkResult};
use super::link_owner;
use super::math::{Bounds, Point, scale};
use super::occupancy::OccupancyMode;
use super::report::{ContactBody, ContactTriangleMark, ContactTriangleRef, ContactUnknownReason};
use super::shells::{self, Component};
use super::tri_tri::Triangle;

pub(super) struct Body {
    pub(super) link: Option<NodeId>,
    pub(super) bounds: Option<Bounds>,
    pub(super) triangles: Vec<Triangle>,
    pub(super) components: Vec<Component>,
    pub(super) tree: Bvh,
    pub(super) problem: Option<ContactUnknownReason>,
    pub(super) unbounded: bool,
    pub(super) closed: bool,
    pub(super) all_shells_outward: bool,
    pub(super) has_f32_positions: bool,
    pub(super) occupancy: Cell<Option<Result<OccupancyMode, ContactUnknownReason>>>,
}

#[derive(Clone, Copy)]
pub(super) struct Source<'a> {
    source: MeshPlacements<'a>,
    mesh: &'a LogicalMesh,
    placement: usize,
    outward_winding: f64,
    pub(super) link: Option<NodeId>,
}

pub(super) fn visit_sources(
    sources: MeshSources<'_>,
    work: &mut Work<'_>,
    visit: impl FnMut(Source<'_>, &mut Work<'_>) -> WorkResult<()>,
) -> WorkResult<()> {
    let cache_bytes = crate::occurrence::visibility_cache_bytes(sources.scene);
    let cached = cache_bytes
        .filter(|&bytes| bytes > 0)
        .is_some_and(|bytes| work.charge(Some(bytes)).is_ok());
    let result = visit_placements(sources.scene, sources.visible_cached(cached), work, visit);
    if cached && let Some(bytes) = cache_bytes {
        work.bytes = work.bytes.saturating_sub(bytes);
    }
    result
}

pub(super) fn visit_placements<'a>(
    scene: &'a Scene,
    placements: impl Iterator<Item = Result<MeshPlacements<'a>, EvalError>>,
    work: &mut Work<'_>,
    mut visit: impl FnMut(Source<'a>, &mut Work<'_>) -> WorkResult<()>,
) -> WorkResult<()> {
    // The volume determinant is positive for right-handed, counterclockwise exteriors.
    let reverse = (scene.space.handedness == Some(Handedness::LeftHanded))
        ^ (scene.space.front_face_winding == Some(FrontFaceWinding::Clockwise));
    let outward_winding = if reverse { -1.0 } else { 1.0 };
    for source in placements {
        let source = source.map_err(Stop::occurrence)?;
        let mesh = scene
            .mesh(source.mesh)
            .ok_or(Stop::Invalid("invalid contact mesh instance"))?;
        let link = source
            .instance
            .map(|(_, instance)| link(scene, instance, work))
            .transpose()?
            .flatten();
        for placement in 0..source.count() {
            work.step()?;
            visit(
                Source {
                    source,
                    mesh,
                    placement,
                    outward_winding,
                    link,
                },
                work,
            )?;
        }
    }
    Ok(())
}

fn link(scene: &Scene, instance: &MeshInstance, work: &mut Work<'_>) -> WorkResult<Option<NodeId>> {
    let owner = link_owner(scene, instance.node, || work.step())?;
    Ok((owner != instance.node
        || scene
            .node(owner)
            .is_some_and(|node| node.rigid_body.is_some() || node.joint.is_some())
        || instance.collision_role.is_collision())
    .then_some(owner))
}

impl Source<'_> {
    pub(super) fn identity(self) -> ContactBody {
        ContactBody {
            mesh: self.source.mesh,
            instance: self.source.instance.map(|(id, _)| id),
            node: self.source.instance.map(|(_, instance)| instance.node),
            placement_index: self.placement,
            deformed: false,
        }
    }

    pub(super) fn extract(
        self,
        pose: &ScenePose,
        wide: &WidePose<'_>,
        units: f64,
        body_index: usize,
        first_triangle: usize,
        work: &mut Work<'_>,
    ) -> WorkResult<(ContactBody, Body, Vec<ContactTriangleMark>)> {
        let mut identity = self.identity();
        let mut marks = Vec::new();
        let mut body = Body {
            link: self.link,
            bounds: None,
            triangles: Vec::new(),
            components: Vec::new(),
            tree: Bvh::default(),
            problem: None,
            unbounded: false,
            closed: false,
            all_shells_outward: false,
            has_f32_positions: false,
            occupancy: Cell::new(None),
        };
        let mut vertex_offset = 0_usize;
        for (index, primitive) in self.mesh.primitives.iter().enumerate() {
            work.step()?;
            let first_vertex = vertex_offset;
            vertex_offset = vertex_offset
                .checked_add(primitive.positions.len())
                .ok_or(Stop::Budget)?;
            body.has_f32_positions |= matches!(primitive.positions, Positions::F32(_));
            let count = triangle_count(primitive, work)?;
            work.reserve(&mut body.triangles, count)?;
            work.reserve(&mut marks, count)?;
            let start = work.bytes;
            let mut evaluated = EvaluatedPrimitive::default();
            let positions = if let Some((instance_id, instance)) = self.source.instance {
                identity.deformed |=
                    actively_deformed(primitive, pose, instance_id, instance, work)?;
                let weights = pose.morph_weights(instance_id).unwrap_or_default();
                // The evaluator below records malformed morph data on the body.
                let absolute = Morphs::new(
                    primitive,
                    &self.mesh.morph_targets,
                    weights,
                    work.cancellation,
                )
                .map_or(Ok(false), |morphs| {
                    morphs.has_absolute_targets(|delta| delta.positions.is_some())
                })
                .map_err(|_| Stop::Cancelled)?;
                charge_deformation(primitive, absolute, work)?;
                if let Err(error) = wide.deform_primitive_at(
                    instance_id,
                    self.placement,
                    index,
                    false,
                    &mut evaluated,
                ) {
                    work.bytes = start;
                    match error {
                        EvalError::Cancelled => return Err(Stop::Cancelled),
                        EvalError::Allocation | EvalError::LimitExceeded(_) => {
                            return Err(Stop::Budget);
                        }
                        _ => {
                            body.unbounded = true;
                            body.problem = Some(ContactUnknownReason::NumericIndeterminate);
                            continue;
                        }
                    }
                }
                Some(evaluated.positions_f64())
            } else {
                None
            };
            let source = PrimitiveSource {
                primitive,
                positions,
                units,
                first_vertex,
            };
            body.append(
                &source,
                |face| self.source.instance.is_some() && evaluated.is_face_reflected(face),
                ContactTriangleRef::new(body_index, index, 0, 0),
                first_triangle,
                &mut marks,
                work,
            )?;
            drop(evaluated);
            work.bytes = start;
        }
        body.components = shells::certify(&mut body.triangles, work)?;
        body.closed = !body.components.is_empty() && body.problem.is_none();
        body.all_shells_outward = body.closed;
        for component in &body.components {
            work.step()?;
            body.closed &= component.closed;
            body.all_shells_outward &=
                component.closed && component.winding == self.outward_winding;
        }
        body.tree = Bvh::build(&body.triangles, work)?;
        Ok((identity, body, marks))
    }
}

impl Body {
    fn append(
        &mut self,
        source: &PrimitiveSource<'_>,
        reflected: impl Fn(usize) -> bool,
        reference: ContactTriangleRef,
        first_triangle: usize,
        marks: &mut Vec<ContactTriangleMark>,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        let primitive = source.primitive;
        let mut emit = |face, subtriangle, corners: Option<[usize; 3]>, work: &mut Work<'_>| {
            work.step()?;
            let Some(mut corners) = corners else {
                self.unbounded = true;
                self.problem = Some(ContactUnknownReason::NumericIndeterminate);
                return Ok(());
            };
            if reflected(face) {
                corners.swap(1, 2);
            }
            let [Some(a), Some(b), Some(c)] =
                corners.map(|corner| primitive.try_vertex_index(corner))
            else {
                self.unbounded = true;
                self.problem = Some(ContactUnknownReason::NumericIndeterminate);
                return Ok(());
            };
            let vertices = [a, b, c];
            let [Some(first), Some(second), Some(third)] =
                vertices.map(|vertex| source.point(vertex))
            else {
                self.unbounded = true;
                self.problem = Some(ContactUnknownReason::NumericIndeterminate);
                return Ok(());
            };
            let points = [first, second, third];
            self.include(Bounds::of(points));
            let source_vertices = vertices.map(|vertex| source.first_vertex + vertex);
            match Triangle::new(points, source_vertices, first_triangle + marks.len()) {
                Ok(Some(triangle)) => {
                    let key = ContactTriangleRef {
                        source_face: face,
                        subtriangle,
                        ..reference
                    };
                    marks.push((key, Default::default()));
                    self.triangles.push(triangle);
                }
                Ok(None) => self.problem = Some(ContactUnknownReason::DegenerateGeometry),
                Err(_) => self.problem = Some(ContactUnknownReason::NumericIndeterminate),
            }
            Ok(())
        };
        match primitive.topology {
            TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
                for face in 0..primitive.face_count() {
                    emit(face, 0, primitive.triangle_corners(face), work)?;
                }
                if primitive.topology == TopologyKind::Triangles
                    && !primitive.corner_count().is_multiple_of(3)
                {
                    self.include_unsupported(source, work)?;
                }
            }
            TopologyKind::Polygons => {
                let mut unsupported = false;
                if let Some(sizes) = &primitive.polygon_face_sizes {
                    let mut start = 0_usize;
                    for (face, &size) in sizes.iter().enumerate() {
                        work.step()?;
                        let Some(end) = start
                            .checked_add(size as usize)
                            .filter(|&end| end <= primitive.corner_count())
                        else {
                            unsupported = true;
                            break;
                        };
                        let mut valid = size >= 3;
                        for corner in start..end {
                            work.step()?;
                            valid &= source.corner(corner).is_some();
                        }
                        if valid
                            && convex_planar(start..end, work.cancellation, |corner| {
                                source.corner(corner).unwrap()
                            })
                            .map_err(|_| Stop::Cancelled)?
                        {
                            for corner in start + 2..end {
                                emit(
                                    face,
                                    corner - start - 2,
                                    Some([start, corner - 1, corner]),
                                    work,
                                )?;
                            }
                        } else {
                            unsupported = true;
                        }
                        start = end;
                    }
                    unsupported |= start != primitive.corner_count();
                } else {
                    unsupported = true;
                }
                if unsupported {
                    self.include_unsupported(source, work)?;
                }
            }
            _ => self.include_unsupported(source, work)?,
        }
        Ok(())
    }

    fn include(&mut self, bounds: Bounds) {
        self.bounds = Some(
            self.bounds
                .map_or(bounds, |existing| existing.union(bounds)),
        );
    }

    fn include_unsupported(
        &mut self,
        source: &PrimitiveSource<'_>,
        work: &mut Work<'_>,
    ) -> WorkResult<()> {
        if !source.primitive.positions.is_empty() {
            self.problem = Some(ContactUnknownReason::UnsupportedPrimitive);
        }
        for index in 0..source.primitive.positions.len() {
            work.step()?;
            if let Some(point) = source.point(index) {
                self.include(Bounds::of([point]));
            } else {
                self.unbounded = true;
            }
        }
        Ok(())
    }
}

struct PrimitiveSource<'a> {
    primitive: &'a Primitive,
    positions: Option<&'a [Point]>,
    units: f64,
    first_vertex: usize,
}

impl PrimitiveSource<'_> {
    fn corner(&self, corner: usize) -> Option<Point> {
        self.point(self.primitive.try_vertex_index(corner)?)
    }

    fn point(&self, index: usize) -> Option<Point> {
        let point = self.positions.map_or_else(
            || self.primitive.positions.get_f64(index),
            |rows| rows[index],
        );
        let point = scale(point, self.units);
        point.into_iter().all(f64::is_finite).then_some(point)
    }
}

fn triangle_count(primitive: &Primitive, work: &mut Work<'_>) -> WorkResult<usize> {
    match primitive.topology {
        TopologyKind::Triangles | TopologyKind::TriangleStrip | TopologyKind::TriangleFan => {
            Ok(primitive.face_count())
        }
        TopologyKind::Polygons => {
            let mut count = 0_usize;
            for &size in primitive.polygon_face_sizes.iter().flatten() {
                work.step()?;
                count = count
                    .checked_add((size as usize).saturating_sub(2))
                    .ok_or(Stop::Budget)?;
            }
            Ok(count.min(primitive.corner_count()))
        }
        _ => Ok(0),
    }
}

fn charge_deformation(
    primitive: &Primitive,
    absolute: bool,
    work: &mut Work<'_>,
) -> WorkResult<()> {
    let count = primitive.positions.len();
    // Wide morphs reuse the f64 stream for local accumulation and world output.
    let rows = size_of::<[f64; 3]>()
        + usize::from(absolute) * ABSOLUTE_MORPH_ROW_BYTES
        + if primitive.influences.is_some() {
            size_of::<Option<bool>>()
        } else {
            0
        };
    work.charge(count.checked_mul(rows))?;
    if primitive.influences.is_some() {
        work.charge(primitive.face_count().checked_mul(size_of::<bool>()))?;
    }
    Ok(())
}

fn actively_deformed(
    primitive: &Primitive,
    pose: &ScenePose,
    id: MeshInstanceId,
    instance: &MeshInstance,
    work: &mut Work<'_>,
) -> WorkResult<bool> {
    if let Some(rows) = primitive
        .influences
        .as_ref()
        .filter(|_| instance.skin.is_some())
    {
        for &weight in &rows.weights {
            work.step()?;
            if weight > 0.0 {
                return Ok(true);
            }
        }
    }
    if let Some(weights) = pose.morph_weights(id) {
        for (&weight, delta) in weights.iter().zip(&primitive.morph_deltas) {
            work.step()?;
            if weight != 0.0
                && (delta.positions.is_some()
                    || delta.normals.is_some()
                    || delta.tangents.is_some())
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
