use baozi_core::{
    CollisionRole, GeometryRoleFlags, MeshInstanceId, MetadataValue, PhysicsMaterial,
    RigidBodyKind, RigidBodyPhysics, Scene,
};
use baozi_import::{ImportContext, ImportError};
use glam::{DMat3, DQuat, DVec3};

use crate::{
    copy_text, invalid,
    layer::{ListOp, Prim, Value, field},
    xform,
};

use super::Index;

pub(super) mod joints;
mod relationships;

pub(super) use relationships::{collision_filters, is_articulation_container, kinematic_parent};

const OMITTED: &str = "baozi.usd.physics_omitted";
const COLLIDER_APPROXIMATION: &str = "baozi.usd.collider_approximation";

#[derive(Clone, Copy)]
pub(crate) struct Units {
    pub(crate) meters: f64,
    kilograms: f64,
}

impl Units {
    pub(super) fn new(index: &Index<'_, '_>, scene: &Scene) -> Result<Self, ImportError> {
        let kilograms = field(&index.layer.fields, "kilogramsPerUnit")
            .map(xform::scalar)
            .transpose()?
            .unwrap_or(1.0);
        if kilograms <= 0.0 {
            return Err(invalid("kilogramsPerUnit must be positive"));
        }
        Ok(Self {
            meters: scene.space.unit_scale_to_meters.unwrap_or(1.0),
            kilograms,
        })
    }
}

fn schemas<'a>(prim: &'a Prim<'_>) -> impl Iterator<Item = &'a str> {
    prim.fields
        .iter()
        .filter(|field| {
            field.name == "apiSchemas"
                && !matches!(field.operation, Some(ListOp::Delete | ListOp::Reorder))
        })
        .flat_map(|field| match &field.value {
            Value::Array(values) => values.as_slice(),
            value => std::slice::from_ref(value),
        })
        .filter_map(Value::text)
}

pub(crate) fn has_schema(prim: &Prim<'_>, schema: &str) -> bool {
    schemas(prim).any(|name| name == schema)
}

pub(super) fn inspect(
    index: &Index<'_, '_>,
    row: usize,
    geometry: bool,
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let prim = index.nth(row);
    for schema in schemas(prim).filter(|schema| schema.starts_with("Physics")) {
        let supported = match schema {
            "PhysicsRigidBodyAPI" => true,
            "PhysicsMassAPI" => has_schema(prim, "PhysicsRigidBodyAPI"),
            "PhysicsCollisionAPI" => geometry,
            "PhysicsMeshCollisionAPI" => {
                prim.type_name == "Mesh" && has_schema(prim, "PhysicsCollisionAPI")
            }
            "PhysicsMaterialAPI" => prim.type_name == "Material",
            "PhysicsArticulationRootAPI" | "PhysicsFilteredPairsAPI" => true,
            "PhysicsDriveAPI:angular" => prim.type_name == "PhysicsRevoluteJoint",
            "PhysicsDriveAPI:linear" => prim.type_name == "PhysicsPrismaticJoint",
            _ => false,
        };
        if !supported {
            omit(
                scene,
                ctx,
                index.path(row),
                format_args!("unsupported applied schema {schema}"),
            )?;
        }
    }
    for property in &prim.properties {
        if (property.name.starts_with("physics:") || property.name.starts_with("drive:"))
            && (property.name.ends_with(".timeSamples") || property.name.ends_with(".connect"))
            && property.value.as_ref().is_some_and(super::authored_samples)
        {
            omit(
                scene,
                ctx,
                index.path(row),
                format_args!("animated or connected {}", property.name),
            )?;
        }
    }
    Ok(())
}

pub(super) fn apply_collider(
    index: &Index<'_, '_>,
    row: usize,
    instance: MeshInstanceId,
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    let prim = index.nth(row);
    let guide = index
        .inherited(row, "purpose")
        .and_then(|(_, value)| value.text())
        == Some("guide");
    let applied = has_schema(prim, "PhysicsCollisionAPI");
    let collision = applied && boolean(prim, "physics:collisionEnabled", true)?;
    if applied && !collision {
        omit(
            scene,
            ctx,
            index.path(row),
            "disabled collider cannot be represented",
        )?;
    }
    if collision && prim.type_name == "Mesh" {
        let approximation = if has_schema(prim, "PhysicsMeshCollisionAPI") {
            authored(prim, "physics:approximation").map_or(Some("none"), Value::text)
        } else {
            Some("none")
        };
        match approximation {
            Some("convexHull") => (),
            Some("none") => {
                scene[instance].metadata.insert(
                    copy_text(COLLIDER_APPROXIMATION, ctx)?,
                    MetadataValue::String(copy_text("none", ctx)?),
                );
            }
            _ => omit(
                scene,
                ctx,
                index.path(row),
                format_args!("unsupported mesh collider approximation {approximation:?}"),
            )?,
        }
    }
    scene[instance].collision_role = if guide {
        CollisionRole::Collision
    } else if collision {
        CollisionRole::VisualAndCollision
    } else {
        CollisionRole::Visual
    };
    if let Some(roles) = authored(prim, "baozi:geometryRoles") {
        scene[instance].collision_role = roles
            .integer()
            .and_then(|bits| u8::try_from(bits).ok())
            .and_then(GeometryRoleFlags::from_bits)
            .ok_or_else(|| invalid("invalid baozi:geometryRoles mask"))?;
    }
    Ok(())
}

pub(super) fn rigid_body(
    prim: &Prim<'_>,
    units: Units,
) -> Result<Option<RigidBodyPhysics>, ImportError> {
    if !has_schema(prim, "PhysicsRigidBodyAPI") {
        return Ok(None);
    }
    let kind = if !boolean(prim, "physics:rigidBodyEnabled", true)? {
        RigidBodyKind::Static
    } else if boolean(prim, "physics:kinematicEnabled", false)? {
        RigidBodyKind::Kinematic
    } else {
        RigidBodyKind::Dynamic
    };
    let mut body = RigidBodyPhysics::new(kind, 0.0, [0.0; 3], [0.0; 6]);
    body.virtual_inertia = boolean(prim, "baozi:virtualInertia", false)?;
    if has_schema(prim, "PhysicsMassAPI") {
        body.mass_kg = scalar(prim, "physics:mass")?.unwrap_or(0.0) * units.kilograms;
        body.center_of_mass = tuple(prim, "physics:centerOfMass", [0.0; 3])?;
        let diagonal = tuple(prim, "physics:diagonalInertia", [0.0; 3])?;
        // The schema's zero quaternion indicates that no orientation was authored.
        let axes = match authored(prim, "physics:principalAxes") {
            Some(value) if xform::tuple::<4>(value)? != [0.0; 4] => {
                xform::orientation(value, false)?
            }
            _ => DQuat::IDENTITY,
        };
        let frame = DMat3::from_quat(axes);
        let diagonal = DMat3::from_diagonal(DVec3::from_array(diagonal) * units.kilograms);
        let [x, y, z] = (frame * diagonal * frame.transpose()).to_cols_array_2d();
        body.inertia_tensor = [x[0], y[1], z[2], x[1], x[2], y[2]];
    }
    if !body.is_valid() {
        return Err(invalid(
            "rigid body requires representable mass and inertia; automatically computed mass properties are unsupported",
        ));
    }
    Ok(Some(body))
}

pub(crate) fn material(
    prim: &Prim<'_>,
    units: Units,
) -> Result<Option<PhysicsMaterial>, ImportError> {
    if !has_schema(prim, "PhysicsMaterialAPI") {
        return Ok(None);
    }
    let mut material = PhysicsMaterial::default();
    material.static_friction = scalar(prim, "physics:staticFriction")?;
    material.dynamic_friction = scalar(prim, "physics:dynamicFriction")?;
    material.restitution = scalar(prim, "physics:restitution")?;
    material.density_kg_m3 = scalar(prim, "physics:density")?
        .filter(|&density| density != 0.0)
        .map(|density| density * units.kilograms / units.meters.powi(3));
    if !material.is_valid() {
        return Err(invalid(
            "physics material values are outside the supported range",
        ));
    }
    Ok(Some(material))
}

pub(crate) fn omit(
    scene: &mut Scene,
    ctx: &mut ImportContext<'_>,
    path: &str,
    reason: impl std::fmt::Display,
) -> Result<(), ImportError> {
    ctx.recover(
        "usd.physics_omitted",
        format!("OpenUSD physics at {path}: {reason}"),
        None,
    )?;
    if !scene.metadata.contains_key(OMITTED) {
        scene
            .metadata
            .insert(copy_text(OMITTED, ctx)?, MetadataValue::Bool(true));
    }
    Ok(())
}

fn authored<'a, 'data>(prim: &'a Prim<'data>, name: &str) -> Option<&'a Value<'data>> {
    prim.value(name)
        .filter(|value| !matches!(value, Value::None))
}

fn boolean(prim: &Prim<'_>, name: &str, default: bool) -> Result<bool, ImportError> {
    match authored(prim, name) {
        None => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid(format_args!("{name} must be a boolean"))),
    }
}

fn scalar(prim: &Prim<'_>, name: &str) -> Result<Option<f64>, ImportError> {
    authored(prim, name).map(xform::scalar).transpose()
}

fn tuple<const N: usize>(
    prim: &Prim<'_>,
    name: &str,
    default: [f64; N],
) -> Result<[f64; N], ImportError> {
    authored(prim, name).map_or(Ok(default), xform::tuple)
}

fn rotation(prim: &Prim<'_>, name: &str) -> Result<DQuat, ImportError> {
    authored(prim, name).map_or(Ok(DQuat::IDENTITY), |value| {
        xform::orientation(value, false)
    })
}
