use baozi_core::{JointLimits, KinematicJoint, KinematicJointKind, RigidBodyPhysics};
use baozi_import::{ImportContext, ImportError};

use crate::{
    copy_text,
    numbers::{floats64, nonnegative, scalar64},
    physics::{rigid_body, rotation_columns, unit_axis},
};

use super::{
    defaults::{Attributes, Pose, RigidPose},
    document::Compiler,
};

pub(super) fn inertial(
    attributes: Attributes<'_>,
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
    let pose = Pose::read(attributes, compiler).ok()?;
    rigid_body(
        mass,
        center,
        tensor,
        rotation_columns(pose.rigid.rotation()),
    )
}

pub(super) struct JointSource<'a> {
    pub(super) attributes: Attributes<'a>,
    pub(super) frame: RigidPose,
    pub(super) limited: bool,
}

impl JointSource<'_> {
    pub(super) fn typed(
        self,
        compiler: Compiler<'_>,
        ctx: &ImportContext<'_>,
    ) -> Result<Option<KinematicJoint>, ImportError> {
        let kind = match (
            self.attributes.attr("type").unwrap_or("hinge"),
            self.limited,
        ) {
            ("hinge", true) => KinematicJointKind::Revolute,
            ("hinge", false) => KinematicJointKind::Continuous,
            ("slide", _) => KinematicJointKind::Prismatic,
            _ => return Ok(None),
        };
        let Some(name) = self
            .attributes
            .element
            .attr("name")
            .filter(|name| !name.trim().is_empty())
        else {
            return Ok(None);
        };
        let axis = self
            .attributes
            .parse("axis", floats64)?
            .unwrap_or([0.0, 0.0, 1.0]);
        let rotation = rotation_columns(self.frame.rotation());
        let [x, y, z] = axis;
        let axis = std::array::from_fn(|row| {
            rotation[0][row] * x + rotation[1][row] * y + rotation[2][row] * z
        });
        let Some(axis) = unit_axis(axis) else {
            return Ok(None);
        };

        let mut limits = None;
        if self.limited
            && let Some([mut lower, mut upper]) = self.attributes.parse("range", floats64)?
        {
            if kind == KinematicJointKind::Revolute && compiler.degrees {
                lower = lower.to_radians();
                upper = upper.to_radians();
            }
            let bounds = JointLimits::new(lower, upper);
            limits = bounds.is_valid().then_some(bounds);
        }
        if kind == KinematicJointKind::Revolute && limits.is_none() {
            return Ok(None);
        }

        let mut joint = KinematicJoint::new(copy_text(name, ctx)?, kind, axis);
        joint.limits = limits;
        joint.damping = self.attributes.attr("damping").and_then(nonnegative);
        joint.friction = self.attributes.attr("frictionloss").and_then(nonnegative);
        joint.stiffness = self.attributes.attr("stiffness").and_then(nonnegative);
        Ok(Some(joint))
    }
}
