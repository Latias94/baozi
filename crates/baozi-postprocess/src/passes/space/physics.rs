use baozi_core::{JointLimits, KinematicJoint, KinematicJointKind, Node, RigidBodyPhysics};

use super::SpaceMap;
use crate::{PassContext, PostProcessError, passes::normals::unit};

pub(super) struct PhysicsEdit {
    index: usize,
    body: Option<RigidBodyPhysics>,
    joint: Option<JointEdit>,
}

struct JointEdit {
    axis: [f64; 3],
    limits: Option<JointLimits>,
}

impl PhysicsEdit {
    pub(super) fn apply(self, nodes: &mut [Node]) {
        let node = &mut nodes[self.index];
        node.rigid_body = self.body;
        if let Some(edit) = self.joint {
            let joint = node
                .joint
                .as_mut()
                .expect("joint retained during space conversion");
            joint.axis = edit.axis;
            joint.limits = edit.limits;
        }
    }
}

impl SpaceMap {
    pub(super) fn physics_edits(
        &self,
        nodes: &[Node],
        ctx: &PassContext<'_>,
    ) -> Result<Vec<PhysicsEdit>, PostProcessError> {
        let mut edits = Vec::new();
        for (index, node) in nodes.iter().enumerate() {
            ctx.check_cancelled()?;
            if node.rigid_body.is_none() && node.joint.is_none() {
                continue;
            }
            let body = node
                .rigid_body
                .map(|body| self.rigid_body(body))
                .transpose()?;
            let joint = node
                .joint
                .as_ref()
                .map(|joint| self.joint(joint))
                .transpose()?;
            edits.try_reserve(1)?;
            edits.push(PhysicsEdit { index, body, joint });
        }
        Ok(edits)
    }

    fn rigid_body(&self, mut body: RigidBodyPhysics) -> Result<RigidBodyPhysics, PostProcessError> {
        body.center_of_mass = self.point(body.center_of_mass);
        let [xx, yy, zz, xy, xz, yz] = body.inertia_tensor;
        let tensor = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
        let [a, b, c] = self.basis.lanes;
        let [sa, sb, sc] = self.basis.signs.map(f64::from);
        // Each entry of R * I * R^T is one signed entry of I. Scaling twice avoids
        // overflowing the squared unit ratio when the final tensor is representable.
        body.inertia_tensor = [
            tensor[a][a],
            tensor[b][b],
            tensor[c][c],
            sa * sb * tensor[a][b],
            sa * sc * tensor[a][c],
            sb * sc * tensor[b][c],
        ]
        .map(|value| value * self.units * self.units);
        if !body.is_valid() {
            return Err(PostProcessError::invalid(
                "invalid rigid-body mass properties after space conversion",
            ));
        }
        Ok(body)
    }

    fn joint(&self, joint: &KinematicJoint) -> Result<JointEdit, PostProcessError> {
        let mut axis = self.basis.direction64(joint.axis);
        if joint.kind != KinematicJointKind::Fixed || axis != [0.0; 3] {
            axis = unit(axis).ok_or_else(|| {
                PostProcessError::invalid("invalid joint axis after space conversion")
            })?;
        }
        if self.basis.reflected
            && matches!(
                joint.kind,
                KinematicJointKind::Revolute | KinematicJointKind::Continuous
            )
        {
            axis = axis.map(|value| -value);
        }
        let mut limits = joint.limits;
        if joint.kind == KinematicJointKind::Prismatic
            && let Some(limits) = &mut limits
        {
            limits.lower *= self.units;
            limits.upper *= self.units;
            limits.velocity = limits.velocity.map(|velocity| velocity * self.units);
            if !limits.is_valid() {
                return Err(PostProcessError::invalid(
                    "invalid prismatic joint limits after space conversion",
                ));
            }
        }
        Ok(JointEdit { axis, limits })
    }
}
