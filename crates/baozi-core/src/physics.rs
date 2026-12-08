//! Rigid bodies, articulated link joints, and geometry roles for simulation-ready scenes.

use crate::{Mat4, MetadataValue, Node, NodeId};

mod inertia;
mod roles;

pub use roles::{CollisionRole, GeometryRoleFilter, GeometryRoleFlags};

/// Returns the link that owns a leaf geometry node from a URDF or MJCF import.
/// Robotics importers retain these nodes for their local poses, names, and metadata.
pub fn robotics_geometry_parent(node: &Node) -> Option<NodeId> {
    if node.children.is_empty()
        && !node.is_site
        && node.joint.is_none()
        && node.rigid_body.is_none()
        && (matches!(
            node.metadata.get("urdf.geometry.kind"),
            Some(MetadataValue::String(kind)) if matches!(kind.as_str(), "visual" | "collision")
        ) || matches!(
            node.metadata.get("mjcf.geom.group"),
            Some(MetadataValue::Int(_))
        ))
    {
        node.parent
    } else {
        None
    }
}

/// Optional physical surface properties independent of scene length units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PhysicsMaterial {
    /// Finite positive density in kilograms per cubic meter.
    pub density_kg_m3: Option<f64>,
    /// Finite nonnegative coefficient of static friction.
    pub static_friction: Option<f64>,
    /// Finite nonnegative coefficient of dynamic friction.
    pub dynamic_friction: Option<f64>,
    /// Finite nonnegative resistance to twisting about the contact normal.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub torsional_friction: Option<f64>,
    /// Finite nonnegative resistance to rolling about the contact tangent axes.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub rolling_friction: Option<f64>,
    /// Finite coefficient of restitution in `[0, 1]`.
    pub restitution: Option<f64>,
}

impl PhysicsMaterial {
    /// Checks the bounds of each authored surface property.
    pub fn is_valid(&self) -> bool {
        self.density_kg_m3
            .is_none_or(|value| value.is_finite() && value > 0.0)
            && self.static_friction.is_none_or(nonnegative_finite)
            && self.dynamic_friction.is_none_or(nonnegative_finite)
            && self.torsional_friction.is_none_or(nonnegative_finite)
            && self.rolling_friction.is_none_or(nonnegative_finite)
            && self
                .restitution
                .is_none_or(|value| (0.0..=1.0).contains(&value))
    }

    /// Returns whether no physical surface properties are authored.
    pub fn is_empty(&self) -> bool {
        self.density_kg_m3.is_none()
            && self.static_friction.is_none()
            && self.dynamic_friction.is_none()
            && self.torsional_friction.is_none()
            && self.rolling_friction.is_none()
            && self.restitution.is_none()
    }
}

/// How a rigid body's pose is determined during simulation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RigidBodyKind {
    /// The simulation advances the pose in response to forces and constraints.
    #[default]
    Dynamic,
    /// External input drives the pose.
    Kinematic,
    /// The pose is fixed in the simulation.
    Static,
}

/// Mass properties in the owning node's local link frame.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct RigidBodyPhysics {
    /// How the simulation treats the body's pose.
    pub kind: RigidBodyKind,
    /// Mass in kilograms, strictly positive for dynamic bodies without virtual inertia.
    pub mass_kg: f64,
    /// Center of mass in scene length units (meters in an SI scene).
    pub center_of_mass: [f64; 3],
    /// Symmetric inertia about the center of mass in kilograms times squared scene length units.
    /// Stored as `[ixx, iyy, izz, ixy, ixz, iyz]`.
    pub inertia_tensor: [f64; 6],
    /// Requests synthetic micro-inertia for a massless or lightweight simulation link.
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "is_false"))]
    pub virtual_inertia: bool,
}

impl RigidBodyPhysics {
    /// Creates mass properties for the given body kind. Use [`Self::is_valid`] to check them.
    pub const fn new(
        kind: RigidBodyKind,
        mass_kg: f64,
        center_of_mass: [f64; 3],
        inertia_tensor: [f64; 6],
    ) -> Self {
        Self {
            kind,
            mass_kg,
            center_of_mass,
            inertia_tensor,
            virtual_inertia: false,
        }
    }

    /// Checks finite mass properties and the inertia requirements of the body kind.
    pub fn is_valid(&self) -> bool {
        nonnegative_finite(self.mass_kg)
            && self.center_of_mass.into_iter().all(f64::is_finite)
            && match self.kind {
                RigidBodyKind::Dynamic => {
                    if self.virtual_inertia {
                        self.inertia_tensor.into_iter().all(f64::is_finite)
                    } else {
                        self.mass_kg > 0.0
                            && Self::inertia_is_positive_definite(self.inertia_tensor)
                    }
                }
                RigidBodyKind::Kinematic | RigidBodyKind::Static => {
                    self.inertia_tensor.into_iter().all(f64::is_finite)
                        && (self.mass_kg == 0.0
                            || self.inertia_tensor[..3].iter().all(|&value| value >= 0.0))
                }
            }
    }

    /// Checks Cholesky pivots of the symmetric tensor after ordering its axes and
    /// normalizing by the largest diagonal. All pivots must be strictly greater than `1e-9`.
    pub fn inertia_is_positive_definite(inertia: [f64; 6]) -> bool {
        inertia::positive_definite(inertia)
    }
}

/// Allowed motion of a child link relative to its parent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum KinematicJointKind {
    /// No relative motion.
    #[default]
    Fixed,
    /// Rotation about an axis, with optional angular bounds.
    Revolute,
    /// Rotation about an axis without angular bounds.
    Continuous,
    /// Translation along an axis, with optional linear bounds.
    Prismatic,
}

/// Bounds and optional actuator limits for a revolute or prismatic joint.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct JointLimits {
    /// Finite lower bound in radians or scene length units (meters in an SI scene).
    pub lower: f64,
    /// Finite upper bound in the same units as [`Self::lower`], no smaller than it.
    pub upper: f64,
    /// Finite nonnegative maximum actuator effort, in newtons or newton-meters.
    pub effort: Option<f64>,
    /// Finite nonnegative maximum speed, in radians or scene length units per second.
    pub velocity: Option<f64>,
}

impl JointLimits {
    /// Creates bounds with neither an effort nor a velocity limit.
    pub const fn new(lower: f64, upper: f64) -> Self {
        Self {
            lower,
            upper,
            effort: None,
            velocity: None,
        }
    }

    /// Checks that the bounds are finite and ordered, with valid optional effort and speed.
    pub fn is_valid(&self) -> bool {
        self.lower.is_finite()
            && self.upper.is_finite()
            && self.lower <= self.upper
            && self.effort.is_none_or(nonnegative_finite)
            && self.velocity.is_none_or(nonnegative_finite)
    }
}

/// An affine coupling between two joint coordinates.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct JointMimic {
    /// Name of the leader joint being mimicked.
    pub joint: String,
    /// Linear scale factor applied to the leader's coordinate in radians or meters.
    pub multiplier: f64,
    /// Follower coordinate when the leader's coordinate is zero, in radians or meters.
    pub offset: f64,
}

impl JointMimic {
    /// Returns the follower's displacement from its rest pose when the leader is at rest.
    pub fn displacement_offset(&self, leader: &KinematicJoint, follower: &KinematicJoint) -> f64 {
        self.offset
            + self
                .multiplier
                .mul_add(leader.qpos0.unwrap_or(0.0), -follower.qpos0.unwrap_or(0.0))
    }
}

/// Determines the command accepted by a joint actuator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[non_exhaustive]
pub enum JointActuatorMode {
    /// No independent command is applied.
    #[default]
    Passive,
    /// Drives towards a target position or angle.
    Position,
    /// Drives towards a target linear or angular velocity.
    Velocity,
    /// Applies a commanded force or torque.
    Torque,
}

/// Actuator gains, transmission, and effort bound for a joint.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
#[non_exhaustive]
pub struct JointActuator {
    /// Determines the commanded quantity.
    pub mode: JointActuatorMode,
    /// Finite nonnegative joint-output proportional gain in Nm/rad or N/m.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub kp: Option<f64>,
    /// Finite nonnegative joint-output velocity feedback gain in Nms/rad or Ns/m.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub kd: Option<f64>,
    /// Finite nonzero signed ratio of actuator motion to joint motion.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub gear: Option<f64>,
    /// Finite nonnegative maximum effort at the joint output, in newtons or newton-meters.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub effort: Option<f64>,
}

impl JointActuator {
    /// Creates an actuator with the given command mode and no overrides.
    pub const fn new(mode: JointActuatorMode) -> Self {
        Self {
            mode,
            kp: None,
            kd: None,
            gear: None,
            effort: None,
        }
    }

    /// Checks the actuator gains, transmission ratio, and effort limit.
    pub fn is_valid(&self) -> bool {
        self.kp.is_none_or(nonnegative_finite)
            && self.kd.is_none_or(nonnegative_finite)
            && self.gear.is_none_or(|gear| gear.is_finite() && gear != 0.0)
            && self.effort.is_none_or(nonnegative_finite)
    }
}

/// A joint connecting the owning child node directly to its parent link.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct KinematicJoint {
    /// Nonempty joint name, unique within the scene.
    pub name: String,
    /// Allowed relative motion.
    pub kind: KinematicJointKind,
    /// Axis in the child link's local frame. Movable joints require a unit vector.
    pub axis: [f64; 3],
    /// Coordinate corresponding to the authored rest pose, in radians or meters.
    /// Joint motion and position bounds are measured as displacements from this pose.
    /// An absent reference uses coordinate zero.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub qpos0: Option<f64>,
    /// Optional motion and actuator bounds for revolute and prismatic joints.
    pub limits: Option<JointLimits>,
    /// Finite nonnegative damping coefficient.
    pub damping: Option<f64>,
    /// Finite nonnegative joint friction.
    pub friction: Option<f64>,
    /// Finite nonnegative spring stiffness.
    pub stiffness: Option<f64>,
    /// Finite nonnegative reflected inertia in the joint coordinate.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub armature: Option<f64>,
    /// Optional actuator. Mimic followers obtain motion from their leader.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub actuator: Option<JointActuator>,
    /// Optional coupling to another joint in the scene.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "Option::is_none")
    )]
    pub mimic: Option<JointMimic>,
}

impl KinematicJoint {
    /// Creates a joint with no bounds or dynamics. Use [`Self::is_valid`] to check it.
    pub fn new(name: impl Into<String>, kind: KinematicJointKind, axis: [f64; 3]) -> Self {
        Self {
            name: name.into(),
            kind,
            axis,
            qpos0: None,
            limits: None,
            damping: None,
            friction: None,
            stiffness: None,
            armature: None,
            actuator: None,
            mimic: None,
        }
    }

    /// Checks the name, local axis, limits, and dynamics. Scene validation checks the parent
    /// link and uniqueness of the name.
    pub fn is_valid(&self) -> bool {
        !self.name.is_empty()
            && self.axis.into_iter().all(f64::is_finite)
            && (self.kind == KinematicJointKind::Fixed
                || (self.axis[0].hypot(self.axis[1]).hypot(self.axis[2]) - 1.0).abs() <= 1e-3)
            && self.qpos0.is_none_or(|reference| {
                self.kind != KinematicJointKind::Fixed && reference.is_finite()
            })
            && self.limits.as_ref().is_none_or(|limits| {
                matches!(
                    self.kind,
                    KinematicJointKind::Revolute | KinematicJointKind::Prismatic
                ) && limits.is_valid()
            })
            && self.damping.is_none_or(nonnegative_finite)
            && self.friction.is_none_or(nonnegative_finite)
            && self.stiffness.is_none_or(nonnegative_finite)
            && self.armature.is_none_or(nonnegative_finite)
            && self.actuator.as_ref().is_none_or(|actuator| {
                (self.kind != KinematicJointKind::Fixed
                    || actuator.mode == JointActuatorMode::Passive)
                    && actuator.is_valid()
            })
            && self
                .mimic
                .as_ref()
                .is_none_or(|mimic| mimic.multiplier.is_finite() && mimic.offset.is_finite())
    }
}

fn nonnegative_finite(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

#[cfg(feature = "serde")]
fn is_false(value: &bool) -> bool {
    !*value
}

pub(crate) fn valid_rigid_body_transform(transform: Mat4) -> bool {
    const MIN_SCALE: f64 = 1e-12;
    const TOLERANCE: f64 = 1e-4;
    if !transform.is_finite() || !transform.is_affine() {
        return false;
    }

    let [x, y, z, _] = transform.to_cols_array_2d();
    let columns = [x, y, z].map(|[x, y, z, _]| [f64::from(x), f64::from(y), f64::from(z)]);
    let lengths = columns.map(|column| dot(column, column).sqrt());
    let [a, b, c] = lengths;
    let max = a.max(b).max(c);
    if !max.is_finite()
        || max <= MIN_SCALE
        || lengths
            .into_iter()
            .any(|length| (length / max - 1.0).abs() > TOLERANCE)
    {
        return false;
    }

    let [x, y, z] = columns.map(|column| column.map(|value| value / max));
    let cross_xy = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    dot(x, y).abs() <= TOLERANCE
        && dot(x, z).abs() <= TOLERANCE
        && dot(y, z).abs() <= TOLERANCE
        && dot(cross_xy, z) > 0.5
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
