use baozi_core::LogicalMesh;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::layer::{Prim, Value};
use crate::mesh::{self, checkpoint, invalid, owned_name, recover, value};

mod display;
mod tessellate;

use tessellate::{Axis, Surface};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Cube,
    Sphere,
    Cylinder,
    Cylinder1,
    Cone,
    Capsule,
    Capsule1,
}

impl Kind {
    fn from_schema(name: &str) -> Option<Self> {
        Some(match name {
            "Cube" => Self::Cube,
            "Sphere" => Self::Sphere,
            "Cylinder" => Self::Cylinder,
            "Cylinder_1" => Self::Cylinder1,
            "Cone" => Self::Cone,
            "Capsule" => Self::Capsule,
            "Capsule_1" => Self::Capsule1,
            _ => return None,
        })
    }

    fn uses_axis(self) -> bool {
        !matches!(self, Self::Cube | Self::Sphere)
    }

    fn uses_property(self, name: &str) -> bool {
        match name {
            "orientation"
            | "doubleSided"
            | "primvars:displayColor"
            | "primvars:displayOpacity"
            | "primvars:displayColor:indices"
            | "primvars:displayOpacity:indices" => true,
            "size" => self == Self::Cube,
            "radius" => matches!(
                self,
                Self::Sphere | Self::Cylinder | Self::Cone | Self::Capsule
            ),
            "radiusTop" | "radiusBottom" => matches!(self, Self::Cylinder1 | Self::Capsule1),
            "height" | "axis" => self.uses_axis(),
            _ => false,
        }
    }

    fn surface(self, prim: &Prim<'_>, ctx: &mut ImportContext<'_>) -> Result<Surface, ImportError> {
        let dimension =
            |name, fallback, ctx: &mut ImportContext<'_>| dimension(prim, name, fallback, ctx);
        match self {
            Self::Cube => {
                let size = dimension("size", 2.0, ctx)?;
                if (size * 0.5) as f32 == 0.0 {
                    return Err(invalid(
                        prim,
                        "size must produce a nonzero half extent",
                        ctx,
                    ));
                }
                Ok(Surface::Cube(size))
            }
            Self::Sphere => {
                let radius = dimension("radius", 1.0, ctx)?;
                if radius == 0.0 {
                    return Err(invalid(prim, "radius must be positive", ctx));
                }
                Ok(Surface::Sphere(radius))
            }
            _ => {
                let capsule = matches!(self, Self::Capsule | Self::Capsule1);
                let height = dimension("height", if capsule { 1.0 } else { 2.0 }, ctx)?;
                let radius = if capsule { 0.5 } else { 1.0 };
                let (bottom, top) = match self {
                    Self::Cylinder1 | Self::Capsule1 => (
                        dimension("radiusBottom", radius, ctx)?,
                        dimension("radiusTop", radius, ctx)?,
                    ),
                    _ => {
                        let radius = dimension("radius", radius, ctx)?;
                        (radius, if self == Self::Cone { 0.0 } else { radius })
                    }
                };
                if bottom == 0.0 && top == 0.0 {
                    return Err(invalid(prim, "at least one radius must be positive", ctx));
                }
                if capsule {
                    if height == 0.0 && bottom != top {
                        return Err(invalid(
                            prim,
                            "unequal capsule radii require a positive height",
                            ctx,
                        ));
                    }
                    Ok(Surface::Capsule {
                        height,
                        bottom,
                        top,
                    })
                } else if (height * 0.5) as f32 == 0.0 {
                    Err(invalid(
                        prim,
                        "height must produce a nonzero half extent",
                        ctx,
                    ))
                } else {
                    Ok(Surface::Cylinder {
                        height,
                        bottom,
                        top,
                    })
                }
            }
        }
    }
}

pub(crate) fn supported(kind: &str) -> bool {
    Kind::from_schema(kind).is_some()
}

pub(crate) fn consumes_property(kind: &str, name: &str) -> bool {
    Kind::from_schema(kind).is_some_and(|kind| kind.uses_property(name))
}

pub(crate) fn read<'a>(
    prim: &'a Prim<'_>,
    budget: &DecodeBudget,
    ctx: &mut ImportContext<'_>,
) -> Result<mesh::Geometry<'a>, ImportError> {
    ctx.check_cancelled()?;
    let kind = Kind::from_schema(&prim.type_name)
        .ok_or_else(|| invalid(prim, "unsupported implicit geometry", ctx))?;
    check_animation(kind, prim, ctx)?;
    let axis = if kind.uses_axis() {
        match value(prim, "axis", ctx)? {
            None => Axis::Z,
            Some(Value::Text(token)) if token == "X" => Axis::X,
            Some(Value::Text(token)) if token == "Y" => Axis::Y,
            Some(Value::Text(token)) if token == "Z" => Axis::Z,
            _ => return Err(invalid(prim, "axis must be X, Y, or Z", ctx)),
        }
    } else {
        Axis::Z
    };
    let reverse_winding = match value(prim, "orientation", ctx)? {
        Some(Value::Text(name)) if name == "leftHanded" => true,
        Some(Value::Text(name)) if name == "rightHanded" => false,
        None => false,
        _ => {
            recover(
                prim,
                "usd.orientation",
                "unsupported orientation; using rightHanded",
                ctx,
            )?;
            false
        }
    };

    let mut primitive = kind
        .surface(prim, ctx)?
        .tessellate(axis, reverse_winding, budget, ctx)?;
    display::apply(prim, &mut primitive, budget, ctx)?;
    let point_count = primitive.positions.len();
    let mut primitives = budget.array(1, "OpenUSD primitives")?;
    let mut source_points = budget.array(1, "OpenUSD point maps")?;
    let mut points = budget.array(point_count, "OpenUSD generated vertex map")?;
    let mut bindings = budget.array(1, "OpenUSD mesh material bindings")?;
    let mut binding_owners = budget.array(1, "OpenUSD material binding owners")?;
    let mut subset_physics = budget.array(1, "OpenUSD subset physics materials")?;
    for point in 0..point_count {
        checkpoint(point, ctx)?;
        points.push(point as u32);
    }
    source_points.push(points);
    bindings.push(mesh::material_binding(prim, ctx)?.map(|binding| binding.target));
    binding_owners.push(None);
    subset_physics.push(None);
    primitives.push(primitive);
    let mut mesh = LogicalMesh::new(primitives);
    mesh.name = Some(owned_name(&prim.name, budget)?);
    ctx.check_cancelled()?;
    Ok(mesh::Geometry {
        mesh,
        point_count,
        source_points,
        bindings,
        binding_owners,
        subset_physics,
    })
}

fn check_animation(
    kind: Kind,
    prim: &Prim<'_>,
    ctx: &mut ImportContext<'_>,
) -> Result<(), ImportError> {
    for (row, property) in prim.properties.iter().enumerate() {
        checkpoint(row, ctx)?;
        if let Some(name) = property.name.strip_suffix(".timeSamples")
            && kind.uses_property(name)
            && property.value.as_ref().is_some_and(|value| {
                !matches!(value, Value::None)
                    && !matches!(value, Value::Dictionary(samples) if samples.is_empty())
            })
        {
            recover(
                prim,
                "usd.mesh_time_samples",
                format_args!("time-sampled {name} will be read as static when supported"),
                ctx,
            )?;
        }
    }
    Ok(())
}

fn dimension(
    prim: &Prim<'_>,
    name: &str,
    fallback: f64,
    ctx: &mut ImportContext<'_>,
) -> Result<f64, ImportError> {
    let Some(value) = value(prim, name, ctx)? else {
        return Ok(fallback);
    };
    value
        .number()
        .filter(|&value| {
            value.is_finite()
                && (0.0..=f64::from(f32::MAX)).contains(&value)
                && (value == 0.0 || value as f32 > 0.0)
        })
        .ok_or_else(|| {
            invalid(
                prim,
                format_args!("{name} must be a finite nonnegative dimension in f32 range"),
                ctx,
            )
        })
}
