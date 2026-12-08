use std::f64::consts::PI;

use baozi_core::{RigidBodyKind, RigidBodyPhysics};
use baozi_import::{ImportContext, ImportError};

use crate::{
    numbers::{floats64, scalar64},
    orientation,
    physics::{rigid_body, rotation_columns},
    xml::Element,
};

use super::{
    at,
    defaults::{Attributes, Pose, RigidPose, read_rotation},
    document::{Compiler, boolean, integer},
    geometry, location,
};

pub(super) fn inertial(
    attributes: Attributes<'_>,
    frame: RigidPose,
    compiler: Compiler<'_>,
) -> Option<RigidBodyPhysics> {
    let mass = attributes.parse("mass", scalar64).ok()??;
    let center = attributes.parse("pos", floats64).ok()?.unwrap_or([0.0; 3]);
    let tensor = match (
        attributes.attr("diaginertia"),
        attributes.attr("fullinertia"),
    ) {
        (Some(diagonal), None) => {
            let [x, y, z] = floats64(diagonal).ok()?;
            [x, y, z, 0.0, 0.0, 0.0]
        }
        (None, Some(full)) => floats64(full).ok()?,
        _ => return None,
    };
    let rotation = read_rotation(attributes.element, compiler)
        .ok()?
        .unwrap_or(orientation::IDENTITY);
    let rotation =
        orientation::normalize_rotation(orientation::multiply(frame.rotation(), rotation))?;
    rigid_body(
        mass,
        frame.transform_point(center),
        tensor,
        rotation_columns(rotation),
    )
}

const TENSOR_LANES: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (0, 1), (0, 2), (1, 2)];

#[derive(Default)]
pub(super) struct Inertia {
    mass: f64,
    center: [f64; 3],
    tensor: [f64; 6],
}

impl Inertia {
    pub(super) fn include_geom(
        &mut self,
        attributes: Attributes<'_>,
        frame: RigidPose,
        compiler: Compiler<'_>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<bool, ImportError> {
        let group = attributes.parse("group", integer)?.unwrap_or(0);
        let [first, last] = compiler.inertia_groups;
        if !(first..=last).contains(&group) {
            return Ok(true);
        }

        let element = attributes.element;
        let kind = geometry::kind(attributes);
        let mass = attributes.parse("mass", scalar64)?;
        let mass_or_density = match mass {
            Some(value) => value,
            None => attributes.parse("density", scalar64)?.unwrap_or(1000.0),
        };
        if mass_or_density < 0.0 {
            return Err(at(
                element,
                "MJCF geom mass and density must be nonnegative",
            ));
        }
        if mass_or_density == 0.0 || (kind == "plane" && mass.is_none()) {
            return Ok(true);
        }
        let mesh_fit = attributes.attr("mesh").is_some_and(|name| !name.is_empty());
        let supported_shape = matches!(
            kind,
            "box" | "ellipsoid" | "sphere" | "cylinder" | "capsule"
        );
        let reason = if mesh_fit && kind != "mesh" {
            Some("it is fitted to a mesh")
        } else if !supported_shape {
            Some("its geom type has no analytical mass properties in this importer")
        } else if attributes.parse("shellinertia", boolean)?.unwrap_or(false) {
            Some("it uses shell inertia")
        } else {
            None
        };
        if let Some(reason) = reason {
            let name = element
                .attr("name")
                .or(attributes.attr("mesh"))
                .unwrap_or("<unnamed>");
            ctx.recover(
                "mjcf.derived_inertia",
                format!(
                    "cannot derive MJCF body inertia from {kind} geom {name:?} because {reason}"
                ),
                Some(location(element)),
            )?;
            return Ok(false);
        }

        let pose = Pose::read(attributes, compiler)?;
        let size = geometry::dimensions(kind, attributes, pose.segment_length)?;
        let (volume, diagonal) = solid_inertia(kind, size)
            .ok_or_else(|| at(element, "MJCF solid geom dimensions must be positive"))?;
        let mass = mass.unwrap_or(mass_or_density * volume);
        let pose = frame.compose(pose.rigid, element)?;
        let rotation = rotation_columns(pose.rotation());
        let tensor = TENSOR_LANES.map(|(i, j)| {
            (0..3)
                .map(|k| diagonal[k] * rotation[k][i] * rotation[k][j])
                .sum::<f64>()
                * mass
        });
        self.add(mass, pose.translation, tensor);
        Ok(true)
    }

    fn add(&mut self, mass: f64, center: [f64; 3], tensor: [f64; 6]) {
        if self.mass == 0.0 {
            *self = Self {
                mass,
                center,
                tensor,
            };
            return;
        }
        // Combine the two tensors at the combined COM using the parallel-axis theorem.
        let total_mass = self.mass + mass;
        let (heavy_mass, heavy_center, light_mass, light_center) = if self.mass >= mass {
            (self.mass, self.center, mass, center)
        } else {
            (mass, center, self.mass, self.center)
        };
        let delta = std::array::from_fn(|i| light_center[i] - heavy_center[i]);
        let [x, y, z] = delta;
        let offset = [
            y * y + z * z,
            x * x + z * z,
            x * x + y * y,
            -x * y,
            -x * z,
            -y * z,
        ];
        let reduced_mass = light_mass * (heavy_mass / total_mass);
        for (i, lane) in self.tensor.iter_mut().enumerate() {
            *lane += tensor[i] + reduced_mass * offset[i];
        }
        let weight = light_mass / total_mass;
        self.center = std::array::from_fn(|i| heavy_center[i] + weight * delta[i]);
        self.mass = total_mass;
    }

    pub(super) fn finish(
        self,
        body: &Element,
        ctx: &mut ImportContext<'_>,
    ) -> Result<Option<RigidBodyPhysics>, ImportError> {
        if self.mass == 0.0 {
            return Ok(None);
        }
        let physics =
            RigidBodyPhysics::new(RigidBodyKind::Dynamic, self.mass, self.center, self.tensor);
        if physics.is_valid() {
            return Ok(Some(physics));
        }
        let name = body.attr("name").unwrap_or("<unnamed>");
        ctx.recover(
            "mjcf.derived_inertia",
            format!("derived MJCF inertia for body {name:?} is outside the supported mass or tensor range"),
            Some(location(body)),
        )?;
        Ok(None)
    }
}

/// Volume and principal moments per kilogram for a uniform solid.
fn solid_inertia(kind: &str, [x, y, z]: [f64; 3]) -> Option<(f64, [f64; 3])> {
    let [xx, yy, zz] = [x * x, y * y, z * z];
    match kind {
        "box" | "ellipsoid" if x > 0.0 && y > 0.0 && z > 0.0 => {
            let (volume, factor) = if kind == "box" {
                (8.0 * x * y * z, 1.0 / 3.0)
            } else {
                (4.0 * PI / 3.0 * x * y * z, 0.2)
            };
            Some((volume, [yy + zz, xx + zz, xx + yy].map(|sum| factor * sum)))
        }
        "sphere" if x > 0.0 => Some((4.0 * PI / 3.0 * xx * x, [0.4 * xx; 3])),
        "cylinder" | "capsule" if x > 0.0 && (y > 0.0 || (kind == "capsule" && y == 0.0)) => {
            let cylinder_volume = 2.0 * PI * xx * y;
            let transverse = 0.25 * xx + yy / 3.0;
            let axial = 0.5 * xx;
            if kind == "cylinder" {
                return Some((cylinder_volume, [transverse, transverse, axial]));
            }
            let sphere_volume = 4.0 * PI / 3.0 * xx * x;
            let volume = cylinder_volume + sphere_volume;
            let cylinder_fraction = cylinder_volume / volume;
            let sphere_fraction = sphere_volume / volume;
            // Hemispheres have their COMs 3r/8 from the centers of their equators.
            let transverse =
                cylinder_fraction * transverse + sphere_fraction * (0.4 * xx + yy + 0.75 * x * y);
            let axial = cylinder_fraction * axial + sphere_fraction * 0.4 * xx;
            Some((volume, [transverse, transverse, axial]))
        }
        _ => None,
    }
}
