use std::sync::Arc;

use super::{Evaluated, Evaluator, Shape, primitive_budget};
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::{BooleanOp, CsgControl, ManifoldSolid};
use crate::error::{ModelError, ModelErrorKind};
use crate::material::TagId;
use crate::math::{
    IDENTITY, Mat4D, Vec3D, add, cross, det3, dot, length, mul_scalar, normalize, sub,
};
use crate::mesh::{FaceId, PolyMesh};
use crate::primitives::extrude_profile_with_budget;
use crate::profile::Profile2D;
use crate::recipe::{FaceFeatureOp, FaceFrameOrigin, NodeDef};
use crate::selector::SelectorAssertion;
use crate::socket::{Aabb64, BuiltInAnchor};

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
            up,
            origin,
            operation,
            assertion,
            tag,
        } = node
        else {
            unreachable!("face feature dispatch");
        };
        if !crate::has_csg_backend() {
            return Err(ModelError::new(
                ModelErrorKind::CsgBackendUnavailable,
                "enable the csg feature to evaluate face_feature",
            ));
        }
        let (mesh, sockets) = self.modifier_input(source, None)?;
        let faces =
            selector.select_with_origin(&mesh, Some(source), &mut self.ledger, self.control)?;
        assertion
            .check(faces.len())
            .and_then(|()| SelectorAssertion::NonEmpty.check(faces.len()))
            .map_err(|error| self.face_mismatch(error, Some(selector), &mesh, source))?;
        let frame =
            Workplane::from_faces(&mesh, &faces, *up, *origin, &mut self.ledger, self.control)?;
        let extrusion = FeatureExtrusion::new(operation)?;
        let mut tool = extrusion.build(&frame, tag.as_deref(), &mut self.ledger, self.control)?;
        tool.stamp_origin(name, &mut self.ledger, self.control)?;

        // Recover polygons for selection, then apply the Boolean to the original solid
        // so previous Manifold runs retain their geometry and provenance.
        let value = self.eval(source)?;
        let mut source_solid = self.place_solid(&value.shape, &value.mat, None)?;
        source_solid.stamp_origin(source, &mut self.ledger, self.control)?;
        let solid = source_solid.boolean(
            &tool,
            extrusion.boolean,
            self.options.default_engine,
            &mut self.ledger,
            self.control,
        )?;
        let bounds = solid.bounds();
        Ok(Evaluated {
            sockets,
            ..Evaluated::new(Shape::Solid(Arc::new(solid)), bounds)
        })
    }
}

struct Workplane {
    origin: Vec3D,
    x_axis: Vec3D,
    y_axis: Vec3D,
    z_axis: Vec3D,
}

impl Workplane {
    fn from_faces(
        mesh: &PolyMesh,
        faces: &[FaceId],
        up: Option<Vec3D>,
        origin: FaceFrameOrigin,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        let z_axis = mean_normal(mesh, faces, ledger, control)?;
        let [x_axis, y_axis] = plane_axes(z_axis, up)?;
        let anchor = mesh.positions[mesh.faces[faces[0].0 as usize].corners[0].vertex.0 as usize];
        let mut bounds = Aabb64::from_point([0.0; 3]);
        for &id in faces {
            let corners = &mesh.faces[id.0 as usize].corners;
            ledger.charge_work(corners.len())?;
            for corner in corners {
                control.check()?;
                let relative = sub(mesh.positions[corner.vertex.0 as usize], anchor);
                let distance = dot(relative, z_axis).abs();
                if distance > PLANAR_TOLERANCE_M {
                    ledger.charge_work(corners.len())?;
                    let normal = mesh.face_normal_with(id, &mut || control.check())?;
                    return Err(invalid(format!(
                        "face_feature requires coplanar faces. Face {} with normal {normal:.6?} has a vertex at distance {distance:.6e} m from the plane with normal {z_axis:.6?}. The tolerance is {PLANAR_TOLERANCE_M} m",
                        id.0,
                    )));
                }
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

fn plane_axes(z_axis: Vec3D, up: Option<Vec3D>) -> Result<[Vec3D; 2], ModelError> {
    let default_up = [0.0, 1.0, 0.0];
    let reference = match up {
        Some(up) => {
            normalize(up).ok_or_else(|| invalid("face_feature up must be finite and nonzero"))?
        }
        None if dot(z_axis, default_up).abs() > 0.999 => [0.0, 0.0, -1.0],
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
                boolean: BooleanOp::Difference,
            },
            FaceFeatureOp::BossExtrude {
                ref profile,
                height,
                offset,
                top_chamfer,
                embed_margin,
            } => Self {
                profile,
                offset,
                min_z: -feature_margin("embed_margin", embed_margin)?,
                max_z: feature_length("height", height)?,
                chamfer: top_chamfer,
                boolean: BooleanOp::Union,
            },
        })
    }

    fn build(
        &self,
        frame: &Workplane,
        tag: Option<&str>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<ManifoldSolid, ModelError> {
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
        let mut tool = extrude_profile_with_budget(
            self.profile,
            self.max_z - self.min_z,
            None,
            self.chamfer,
            ledger.budget(),
        )?;
        if let Some(tag) = tag {
            tag_tool(&mut tool, tag, ledger, control)?;
        }
        let placement = frame.extrusion_transform(self.offset, self.min_z.midpoint(self.max_z));
        ManifoldSolid::from_mesh(&tool, &placement, None, ledger, control)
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
