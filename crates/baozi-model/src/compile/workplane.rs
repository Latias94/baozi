use std::sync::Arc;

use super::{Evaluated, Evaluator, Shape, primitive_budget};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::{BooleanOp, CsgControl, ManifoldSolid};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::TagId;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, add, cross, det3, dot, invert_affine, is_finite, length, mul_scalar,
    normalize, sub, transform_point,
};
use crate::mesh::{FaceId, PolyMesh};
use crate::primitives::extrude_profile_with_budget;
use crate::profile::Profile2D;
use crate::recipe::{FaceFeatureOp, FaceFrameOrigin, FrameSpec, NodeDef, UpAxis};
use crate::selector::{FaceSelector, SelectorAssertion};
use crate::socket::{Aabb64, BuiltInAnchor, Socket, SocketFrame, SocketRef};

const PLANAR_TOLERANCE_M: f64 = 1e-4;
const DEFAULT_MARGIN_M: f64 = 1e-4;

impl Evaluator<'_, '_> {
    pub(super) fn eval_face_feature(
        &mut self,
        node: &NodeDef,
        name: &str,
    ) -> Result<Evaluated, ModelError> {
        let NodeDef::FaceFeature {
            source,
            selector,
            allow_multi_region,
            up,
            origin,
            operation,
            assertion,
            tag,
        } = node
        else {
            unreachable!("face feature dispatch");
        };
        if let FaceFeatureOp::DefineSockets { sockets } = operation {
            let mut value = self.eval(source)?.as_ref().clone();
            let inverse = invert_affine(&value.mat)?;
            self.ledger
                .charge_buffer(sockets.len(), size_of::<Socket>())?;
            let mut named = std::collections::BTreeMap::new();
            for (name, frame) in sockets {
                self.control.check()?;
                if name.is_empty() || name.contains('/') {
                    return Err(ModelError::new(
                        ModelErrorKind::InvalidSocket,
                        "socket name must be nonempty and contain no path separator",
                    ));
                }
                let frame = self.resolve_frame(frame, 1)?.transform(&inverse)?;
                self.ledger.charge_buffer(name.len(), 2)?;
                named.insert(name.clone(), frame.to_socket(name.clone()));
            }
            value.sockets = Arc::new(named);
            return Ok(value);
        }
        if !crate::has_csg_backend() {
            return Err(ModelError::new(
                ModelErrorKind::CsgBackendUnavailable,
                "enable the csg feature to evaluate face_feature",
            ));
        }
        let (frame, sockets, operation) = match operation {
            FaceFeatureOp::InFrame { frame, operation } => {
                let frame = Workplane::from(self.resolve_frame(frame, 1)?);
                let (_, sockets) = self.modifier_input(source, None)?;
                (frame, sockets, operation.as_ref())
            }
            operation => {
                let (mesh, sockets) = self.modifier_input(source, None)?;
                let faces = self.frame_faces(source, selector, *assertion, &mesh)?;
                let frame = Workplane::from_faces(
                    &mesh,
                    &faces,
                    (*up, self.recipe.up_axis),
                    *origin,
                    &mut self.ledger,
                    self.control,
                )?;
                if !allow_multi_region {
                    require_single_region(
                        &mesh,
                        &faces,
                        frame.z_axis,
                        "face_feature",
                        &mut self.ledger,
                        self.control,
                    )?;
                }
                (frame, sockets, operation)
            }
        };
        let extrusion = FeatureExtrusion::new(operation)?;
        let mut tool = extrusion.build(&frame, tag.as_deref(), &mut self.ledger, self.control)?;
        tool.stamp_origin(name, &mut self.ledger, self.control)?;

        // Recover polygons for selection, then apply the Boolean to the original solid
        // so previous Manifold runs retain their geometry and provenance.
        let value = self.eval(source)?;
        let mut source_solid = self.place_solid(&value.shape, &value.mat, None)?;
        source_solid.stamp_origin(source, &mut self.ledger, self.control)?;
        self.inherit_tool_material(&source_solid, &mut tool)?;
        let solid = source_solid.boolean(
            &tool,
            extrusion.boolean,
            self.options.default_engine,
            &mut self.ledger,
            self.control,
        )?;
        self.diagnose_boolean(name, &source_solid, &solid, extrusion.boolean)?;
        let bounds = solid.bounds();
        Ok(Evaluated {
            sockets,
            ..Evaluated::new(Shape::Solid(Arc::new(solid)), bounds)
        })
    }

    fn frame_faces(
        &mut self,
        source: &str,
        selector: &FaceSelector,
        assertion: SelectorAssertion,
        mesh: &PolyMesh,
    ) -> Result<Vec<FaceId>, ModelError> {
        let faces =
            selector.select_with_origin(mesh, Some(source), &mut self.ledger, self.control)?;
        assertion
            .check(faces.len())
            .and_then(|()| SelectorAssertion::NonEmpty.check(faces.len()))
            .map_err(|error| self.face_mismatch(error, Some(selector), mesh, source))?;
        Ok(faces)
    }

    pub(super) fn resolve_frame(
        &mut self,
        spec: &FrameSpec,
        depth: usize,
    ) -> Result<SocketFrame, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        self.ledger.charge_work(1)?;
        match spec {
            FrameSpec::Explicit { origin, normal, up } => {
                let z = normalize(*normal)
                    .ok_or_else(|| invalid("frame normal must be finite and nonzero"))?;
                let [_, y] = plane_axes(z, Some(*up), self.recipe.up_axis)?;
                SocketFrame::new(*origin, y, z)
            }
            FrameSpec::Face {
                source,
                selector,
                up,
                allow_multi_region,
            } => {
                let (mesh, _) = self.modifier_input(source, None)?;
                let faces =
                    self.frame_faces(source, selector, SelectorAssertion::NonEmpty, &mesh)?;
                let z = mean_normal(&mesh, &faces, &mut self.ledger, self.control)?;
                let default = self.recipe.up_axis.direction();
                let hint = up.or_else(|| (length(cross(default, z)) > 1e-12).then_some(default));
                let [_, y] = plane_axes(z, hint, self.recipe.up_axis)?;
                let origin = face_centroid(&mesh, &faces, z, &mut self.ledger, self.control)?;
                if !allow_multi_region {
                    require_single_region(
                        &mesh,
                        &faces,
                        z,
                        "face_frame",
                        &mut self.ledger,
                        self.control,
                    )?;
                }
                SocketFrame::new(origin, y, z)
            }
            FrameSpec::Socket { source, socket } => {
                let value = self.eval(source)?;
                self.ledger.charge_memory(socket.len())?;
                self.resolve_socket(&value, &SocketRef::Named(socket.clone()))
            }
            FrameSpec::Transform {
                base,
                translate_local,
                rotate_z_deg,
            } => {
                if !is_finite(*translate_local) || !rotate_z_deg.is_finite() {
                    return Err(invalid("frame translation and rotation must be finite"));
                }
                let base = self.resolve_frame(base, depth + 1)?;
                let (sin, cos) = rotate_z_deg.rem_euclid(360.0).to_radians().sin_cos();
                let [x, y, z] = base.axes();
                SocketFrame::new(
                    transform_point(&base.matrix(), *translate_local),
                    add(mul_scalar(x, -sin), mul_scalar(y, cos)),
                    z,
                )
            }
        }
    }
}

fn require_single_region(
    mesh: &PolyMesh,
    faces: &[FaceId],
    normal: Vec3D,
    operation: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let labels = super::components::labels(faces.len(), ledger, control, |i| {
        mesh.faces[faces[i].0 as usize]
            .corners
            .iter()
            .map(|corner| corner.vertex)
    })?;
    if labels.iter().all(|label| *label == labels[0]) {
        return Ok(());
    }
    ledger.charge_buffer(
        faces.len(),
        size_of::<(usize, FaceId)>() + size_of::<Vec3D>(),
    )?;
    let mut labeled: Vec<_> = labels.into_iter().zip(faces.iter().copied()).collect();
    ledger.charge_work(product(labeled.len(), 1 + labeled.len().ilog2() as usize)?)?;
    labeled.sort_unstable_by_key(|&(label, face)| (label, face));
    let mut centers = Vec::new();
    let mut region = Vec::new();
    for group in labeled.chunk_by(|a, b| a.0 == b.0) {
        control.check()?;
        region.clear();
        region.extend(group.iter().map(|&(_, face)| face));
        centers.push(face_centroid(mesh, &region, normal, ledger, control)?);
    }
    Err(invalid(format!(
        "{operation} matched {} disconnected regions (centers: {centers:.6?}); narrow the selector or set allow_multi_region = true",
        centers.len()
    )))
}

struct Workplane {
    origin: Vec3D,
    x_axis: Vec3D,
    y_axis: Vec3D,
    z_axis: Vec3D,
}

impl From<SocketFrame> for Workplane {
    fn from(frame: SocketFrame) -> Self {
        let [x_axis, y_axis, z_axis] = frame.axes();
        Self {
            origin: frame.origin(),
            x_axis,
            y_axis,
            z_axis,
        }
    }
}

impl Workplane {
    fn from_faces(
        mesh: &PolyMesh,
        faces: &[FaceId],
        (up, default_up): (Option<Vec3D>, UpAxis),
        origin: FaceFrameOrigin,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let z_axis = mean_normal(mesh, faces, ledger, control)?;
        let [x_axis, y_axis] = plane_axes(z_axis, up, default_up)?;
        let anchor = mesh.positions[mesh.faces[faces[0].0 as usize].corners[0].vertex.0 as usize];
        let mut bounds = Aabb64::from_point([0.0; 3]);
        for &id in faces {
            let corners = &mesh.faces[id.0 as usize].corners;
            ledger.charge_work(corners.len())?;
            for corner in corners {
                control.check()?;
                let relative =
                    planar_position(mesh, id, corner.vertex, anchor, z_axis, ledger, control)?;
                bounds.expand([dot(relative, x_axis), dot(relative, y_axis), 0.0]);
            }
        }
        let [x, y, _] = match origin {
            FaceFrameOrigin::Center => bounds.anchor_point(BuiltInAnchor::Center),
            FaceFrameOrigin::BoundsMin => bounds.min,
        };
        Ok(Self {
            origin: add(anchor, add(mul_scalar(x_axis, x), mul_scalar(y_axis, y))),
            x_axis,
            y_axis,
            z_axis,
        })
    }

    fn extrusion_transform(&self, [x, y]: [f64; 2], z: f64) -> Mat4D {
        let offset = add(mul_scalar(self.x_axis, x), mul_scalar(self.y_axis, y));
        let center = add(add(self.origin, offset), mul_scalar(self.z_axis, z));
        // The extrusion primitive maps (u, v) to (X, Z). Mapping its +Y to
        // -normal keeps the sketch coordinates and preserves outward winding.
        let mut mat = IDENTITY;
        for (i, row) in mat.iter_mut().take(3).enumerate() {
            *row = [self.x_axis[i], -self.z_axis[i], self.y_axis[i], center[i]];
        }
        debug_assert!((det3(&mat) - 1.0).abs() < 1e-12);
        mat
    }
}

fn planar_position(
    mesh: &PolyMesh,
    id: FaceId,
    vertex: crate::mesh::VertId,
    anchor: Vec3D,
    normal: Vec3D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    let relative = sub(mesh.positions[vertex.0 as usize], anchor);
    let distance = dot(relative, normal).abs();
    if distance > PLANAR_TOLERANCE_M {
        ledger.charge_work(mesh.faces[id.0 as usize].corners.len())?;
        let face_normal = mesh.face_normal_with(id, &mut || control.check())?;
        return Err(invalid(format!(
            "face_feature requires coplanar faces. Face {} with normal {face_normal:.6?} has a vertex at distance {distance:.6e} m from the plane with normal {normal:.6?}. The tolerance is {PLANAR_TOLERANCE_M} m",
            id.0,
        )));
    }
    Ok(relative)
}

fn face_centroid(
    mesh: &PolyMesh,
    faces: &[FaceId],
    normal: Vec3D,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    let anchor = mesh.positions[mesh.faces[faces[0].0 as usize].corners[0].vertex.0 as usize];
    let mut weighted = [0.0; 3];
    let mut twice_area = 0.0;
    for &id in faces {
        let corners = &mesh.faces[id.0 as usize].corners;
        ledger.charge_work(corners.len())?;
        let mut points = corners.iter().map(|corner| {
            control.check()?;
            planar_position(mesh, id, corner.vertex, anchor, normal, ledger, control)
        });
        let a = points.next().expect("face has at least three corners")?;
        let mut b = points.next().expect("face has at least three corners")?;
        for point in points {
            let c = point?;
            // Signed fan areas give the centroid for concave planar faces as well.
            let area = dot(cross(sub(b, a), sub(c, a)), normal);
            twice_area += area;
            weighted = add(weighted, mul_scalar(add(add(a, b), c), area));
            b = c;
        }
    }
    let centroid = add(anchor, weighted.map(|sum| (sum / twice_area) / 3.0));
    if twice_area <= 0.0 || !is_finite(centroid) {
        return Err(invalid(
            "face_frame requires a finite, positive selected face area",
        ));
    }
    Ok(centroid)
}

fn mean_normal(
    mesh: &PolyMesh,
    faces: &[FaceId],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    ledger.charge_buffer(faces.len(), size_of::<Vec3D>())?;
    ledger.charge_work(faces.len())?;
    let mut normals = Vec::with_capacity(faces.len());
    let mut weighted = [0.0; 3];
    for &id in faces {
        ledger.charge_work(mesh.faces[id.0 as usize].corners.len())?;
        let area = mesh.face_area_vector_with(id, &mut || control.check())?;
        let normal = normalize(area).ok_or_else(|| {
            invalid(format!(
                "face_feature selected face {} with no usable normal",
                id.0
            ))
        })?;
        normals.push(normal);
        // Each area vector is already weighted by twice the polygon's area.
        weighted = add(weighted, area);
    }
    // A cancelled mean still yields an angular mismatch against the first face.
    let z_axis = normalize(weighted).unwrap_or(normals[0]);
    let min_alignment = 1.0_f64.to_radians().cos();
    for (&id, normal) in faces.iter().zip(normals) {
        control.check()?;
        if dot(normal, z_axis) < min_alignment {
            return Err(invalid(format!(
                "face_feature requires coplanar faces. Face {} normal {normal:.6?} differs from the workplane normal {z_axis:.6?} by more than 1 degree",
                id.0,
            )));
        }
    }
    Ok(z_axis)
}

fn plane_axes(z_axis: Vec3D, up: Option<Vec3D>, up_axis: UpAxis) -> Result<[Vec3D; 2], ModelError> {
    let default_up = up_axis.direction();
    let reference = match up {
        Some(up) => {
            normalize(up).ok_or_else(|| invalid("face_feature up must be finite and nonzero"))?
        }
        None if dot(z_axis, default_up).abs() > 0.999 => match up_axis {
            UpAxis::PosY => [0.0, 0.0, -1.0],
            UpAxis::PosZ => [0.0, 1.0, 0.0],
        },
        None => default_up,
    };
    let sideways = cross(reference, z_axis);
    if length(sideways) <= 1e-12 {
        return Err(invalid(
            "face_feature up is parallel to the workplane normal",
        ));
    }
    let x_axis = normalize(sideways).expect("nonzero cross product of unit vectors");
    // z × (up × z) is the projection of up onto the workplane.
    Ok([x_axis, cross(z_axis, x_axis)])
}

struct FeatureExtrusion<'a> {
    profile: &'a Profile2D,
    offset: [f64; 2],
    min_z: f64,
    max_z: f64,
    chamfer: Option<f64>,
    fillet: Option<f64>,
    fillet_segments: u32,
    boolean: BooleanOp,
}

impl<'a> FeatureExtrusion<'a> {
    fn new(operation: &'a FaceFeatureOp) -> Result<Self, ModelError> {
        Ok(match *operation {
            FaceFeatureOp::CutExtrude {
                ref profile,
                depth,
                offset,
                through_margin,
            } => Self {
                profile,
                offset,
                min_z: -feature_length("depth", depth)?,
                max_z: feature_margin("through_margin", through_margin)?,
                chamfer: None,
                fillet: None,
                fillet_segments: 4,
                boolean: BooleanOp::Difference,
            },
            FaceFeatureOp::BossExtrude {
                ref profile,
                height,
                offset,
                top_chamfer,
                top_fillet_m,
                fillet_segments,
                embed_margin,
            } => Self {
                profile,
                offset,
                min_z: -feature_margin("embed_margin", embed_margin)?,
                max_z: feature_length("height", height)?,
                chamfer: top_chamfer,
                fillet: top_fillet_m,
                fillet_segments: fillet_segments.unwrap_or(4),
                boolean: BooleanOp::Union,
            },
            _ => return Err(invalid("a frame feature requires a cut or boss extrusion")),
        })
    }

    fn build(
        &self,
        frame: &Workplane,
        tag: Option<&str>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<ManifoldSolid, ModelError> {
        let mut tool = if self.fillet.is_some() {
            if !(2..=32).contains(&self.fillet_segments) {
                return Err(invalid("fillet_segments must be in 2..=32"));
            }
            PolyMesh::extrude_with_fillets(
                self.profile,
                self.max_z - self.min_z,
                [self.chamfer, None],
                [self.fillet, None],
                self.fillet_segments,
                ledger,
                control,
            )?
        } else {
            self.chamfered_tool(ledger)?
        };
        if let Some(tag) = tag {
            tag_tool(&mut tool, tag, ledger, control)?;
        }
        let placement = frame.extrusion_transform(self.offset, self.min_z.midpoint(self.max_z));
        ManifoldSolid::from_mesh(&tool, &placement, None, ledger, control)
    }

    fn chamfered_tool(&self, ledger: &mut ModelLedger) -> Result<PolyMesh, ModelError> {
        let vertices = product(
            self.profile.point_count()?,
            2 + usize::from(self.chamfer.is_some()),
        )?;
        let triangles = product(vertices, 2)?
            .saturating_sub(4)
            .checked_add(product(self.profile.holes.len(), 4)?)
            .ok_or_else(overflow)?;
        primitive_budget::reserve(ledger, vertices, triangles)?;
        // The primitive's bottom cap is the outermost end in the workplane.
        extrude_profile_with_budget(
            self.profile,
            self.max_z - self.min_z,
            None,
            self.chamfer,
            ledger.budget(),
        )
    }
}

fn tag_tool(
    mesh: &mut PolyMesh,
    name: &str,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    if mesh.tags.get(name).is_none() {
        ledger.charge_memory(128)?;
        ledger.charge_buffer(name.len(), 2)?;
    }
    let tag = mesh.tags.intern(name);
    for face in &mut mesh.faces {
        control.check()?;
        let tags = &mut face.meta.tags;
        ledger.charge_work(tags.len())?;
        if !tags.contains(&tag) {
            ledger.charge_buffer(tags.len().max(2), 2 * size_of::<TagId>())?;
            tags.push(tag);
        }
    }
    Ok(())
}

fn feature_length(name: &str, value: f64) -> Result<f64, ModelError> {
    if !value.is_finite() || value <= 0.0 {
        return Err(invalid(format!(
            "face_feature {name} must be finite and positive"
        )));
    }
    Ok(value)
}

fn feature_margin(name: &str, value: Option<f64>) -> Result<f64, ModelError> {
    let value = value.unwrap_or(DEFAULT_MARGIN_M);
    if !value.is_finite() || value < 0.0 {
        return Err(invalid(format!(
            "face_feature {name} must be finite and nonnegative"
        )));
    }
    Ok(value)
}

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
