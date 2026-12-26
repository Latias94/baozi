use baozi_core::{JointActuator, JointLimits, JointMimic, KinematicJoint};
use serde::{Deserialize, Serialize};

use super::{InstanceNode, NodeDef, Recipe, is_default};
use crate::budget::{ModelBudget, ModelLedger};
use crate::builder::normalize_numbers;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::normalize;

pub use baozi_core::{JointActuatorMode, KinematicJointKind, RigidBodyKind};

/// Rigid-body mode and optional mass properties authored for a link.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct RigidBodyDef {
    /// Determines how the link moves in a simulator.
    #[serde(with = "rigid_kind")]
    pub kind: RigidBodyKind,
    /// Explicit positive mass in kilograms, taking precedence over density.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass_kg: Option<f64>,
    /// Explicit positive density in kilograms per cubic meter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density_kg_m3: Option<f64>,
    /// Uses fixed positive micro-inertia in place of integrating link geometry.
    #[serde(default, skip_serializing_if = "is_default")]
    pub virtual_inertia: bool,
    /// Names of placements with which this body does not collide.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disable_collision_with: Vec<String>,
}

impl RigidBodyDef {
    pub(crate) fn validate(&self) -> Result<(), ModelError> {
        if self
            .mass_kg
            .into_iter()
            .chain(self.density_kg_m3)
            .all(|value| value.is_finite() && value > 0.0)
        {
            Ok(())
        } else {
            Err(invalid(
                "rigid_body mass_kg and density_kg_m3 must be finite and positive",
            ))
        }
    }
}

/// An affine coupling between two joint coordinates.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(try_from = "MimicFields")]
pub struct JointMimicDef {
    /// The name of the leader joint.
    pub joint: String,
    /// Scale applied to the leader coordinate. Defaults to one.
    pub multiplier: f64,
    /// Follower coordinate at leader coordinate zero, in degrees or meters.
    pub offset: f64,
    unit: OffsetUnit,
}

impl Serialize for JointMimicDef {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let offset_field = if is_default(&self.offset) {
            None
        } else {
            match self.unit {
                OffsetUnit::Implicit => Some("offset"),
                OffsetUnit::Degrees => Some("offset_deg"),
                OffsetUnit::Meters => Some("offset_m"),
            }
        };
        let mut state = serializer
            .serialize_struct("JointMimicDef", 2 + usize::from(offset_field.is_some()))?;
        state.serialize_field("joint", &self.joint)?;
        state.serialize_field("multiplier", &self.multiplier)?;
        if let Some(field) = offset_field {
            state.serialize_field(field, &self.offset)?;
        }
        state.end()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum OffsetUnit {
    Implicit,
    Degrees,
    Meters,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MimicFields {
    joint: String,
    #[serde(default = "default_one")]
    multiplier: f64,
    #[serde(default, deserialize_with = "present_offset")]
    offset: Option<f64>,
    #[serde(default, deserialize_with = "present_offset")]
    offset_deg: Option<f64>,
    #[serde(default, deserialize_with = "present_offset")]
    offset_m: Option<f64>,
}

// A missing offset defaults to zero, but an explicit null is not a number.
fn present_offset<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    f64::deserialize(input).map(Some)
}

impl TryFrom<MimicFields> for JointMimicDef {
    type Error = &'static str;

    fn try_from(fields: MimicFields) -> Result<Self, Self::Error> {
        let (offset, unit) = match (fields.offset, fields.offset_deg, fields.offset_m) {
            (value, None, None) => (value.unwrap_or_default(), OffsetUnit::Implicit),
            (None, Some(value), None) => (value, OffsetUnit::Degrees),
            (None, None, Some(value)) => (value, OffsetUnit::Meters),
            _ => return Err("joint mimic accepts only one of offset, offset_deg and offset_m"),
        };
        Ok(Self {
            joint: fields.joint,
            multiplier: fields.multiplier,
            offset,
            unit,
        })
    }
}

impl JointMimicDef {
    /// Couples to a leader with unit scale and zero offset in the follower's units.
    pub fn new(joint: impl Into<String>) -> Self {
        Self {
            joint: joint.into(),
            multiplier: 1.0,
            offset: 0.0,
            unit: OffsetUnit::Implicit,
        }
    }

    fn validate_unit(&self, kind: KinematicJointKind) -> Result<(), ModelError> {
        match (kind, self.unit) {
            (KinematicJointKind::Prismatic, OffsetUnit::Degrees) => {
                Err(invalid("prismatic joint mimic cannot use offset_deg"))
            }
            (KinematicJointKind::Revolute | KinematicJointKind::Continuous, OffsetUnit::Meters) => {
                Err(invalid("angular joint mimic cannot use offset_m"))
            }
            _ => Ok(()),
        }
    }

    fn lower(&self, kind: KinematicJointKind) -> Result<JointMimic, ModelError> {
        let offset = match kind {
            KinematicJointKind::Revolute | KinematicJointKind::Continuous => {
                self.offset.to_radians()
            }
            KinematicJointKind::Prismatic => self.offset,
            _ => return Err(invalid("joint mimic requires a movable joint")),
        };
        if !self.multiplier.is_finite() || !offset.is_finite() {
            return Err(invalid("joint mimic multiplier and offset must be finite"));
        }
        Ok(JointMimic {
            joint: self.joint.clone(),
            multiplier: self.multiplier,
            offset,
        })
    }
}

/// Actuator settings for a movable joint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointActuatorDef {
    /// The quantity commanded by the actuator.
    #[serde(with = "actuator_mode")]
    pub mode: JointActuatorMode,
    /// Finite nonnegative joint-output proportional gain in Nm/rad or N/m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kp: Option<f64>,
    /// Finite nonnegative joint-output velocity feedback gain in Nms/rad or Ns/m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kd: Option<f64>,
    /// Finite nonzero signed ratio of actuator motion to joint motion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gear: Option<f64>,
    /// Finite nonnegative effort limit at the joint output, in newtons or newton-meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<f64>,
}

impl JointActuatorDef {
    fn lower(self) -> JointActuator {
        let mut actuator = JointActuator::new(self.mode);
        actuator.kp = self.kp;
        actuator.kd = self.kd;
        actuator.gear = self.gear;
        actuator.effort = self.effort;
        actuator
    }

    fn normalize(&mut self) -> Result<(), ModelError> {
        normalize_numbers(
            self.kp
                .iter_mut()
                .chain(&mut self.kd)
                .chain(&mut self.gear)
                .chain(&mut self.effort),
        )
    }
}

/// A joint connecting a placement to its parent link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointAuthoringDef {
    /// Nonempty joint name, unique across the compiled scene.
    pub name: String,
    /// Determines the relative motion at the joint.
    #[serde(with = "joint_kind")]
    pub kind: KinematicJointKind,
    /// Motion axis in the link frame, normalized during lowering. Defaults to local +Z.
    #[serde(default = "default_axis")]
    pub axis: [f64; 3],
    /// Optional joint coordinate at the authored rest pose, in degrees or meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qpos0: Option<f64>,
    /// Optional displacement bounds from the rest pose, in degrees or meters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<JointLimitsDef>,
    /// Optional finite nonnegative damping in Nms/rad or Ns/m.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damping: Option<f64>,
    /// Optional finite nonnegative joint friction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
    /// Optional finite nonnegative spring stiffness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f64>,
    /// Optional finite nonnegative reflected inertia in kg·m² or mass in kg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armature: Option<f64>,
    /// Optional actuator settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actuator: Option<Box<JointActuatorDef>>,
    /// Optional coupling that drives this joint from a leader joint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mimic: Option<JointMimicDef>,
}

impl JointAuthoringDef {
    pub(super) fn validate_settings(&self) -> Result<(), ModelError> {
        if let Some(mimic) = &self.mimic {
            mimic.validate_unit(self.kind)?;
        }
        let Some(actuator) = &self.actuator else {
            return Ok(());
        };
        if actuator
            .gear
            .is_some_and(|gear| !gear.is_finite() || gear == 0.0)
        {
            return Err(invalid("joint actuator gear must be finite and nonzero"));
        }
        for (field, value) in [
            ("kp", actuator.kp),
            ("kd", actuator.kd),
            ("effort", actuator.effort),
        ] {
            if value.is_some_and(|value| !value.is_finite() || value < 0.0) {
                return Err(invalid(&format!(
                    "joint actuator {field} must be finite and nonnegative"
                )));
            }
        }
        if self.kind == KinematicJointKind::Fixed && actuator.mode != JointActuatorMode::Passive {
            return Err(invalid(
                "joint actuator mode must be passive for a fixed joint",
            ));
        }
        Ok(())
    }

    pub(crate) fn lower(&self) -> Result<KinematicJoint, ModelError> {
        self.validate_settings()?;
        let axis = normalize(self.axis)
            .or_else(|| (self.kind == KinematicJointKind::Fixed).then_some(self.axis))
            .ok_or_else(|| invalid("joint axis must be a finite, nonzero direction"))?;
        let mut joint = KinematicJoint::new(&self.name, self.kind, axis);
        joint.qpos0 = self.qpos0.map(|reference| match self.kind {
            KinematicJointKind::Revolute | KinematicJointKind::Continuous => reference.to_radians(),
            _ => reference,
        });
        joint.limits = self
            .limits
            .map(|limits| limits.lower(self.kind))
            .transpose()?;
        joint.damping = self.damping;
        joint.friction = self.friction;
        joint.stiffness = self.stiffness;
        joint.armature = self.armature;
        joint.actuator = self
            .actuator
            .as_deref()
            .copied()
            .map(JointActuatorDef::lower);
        joint.mimic = self
            .mimic
            .as_ref()
            .map(|mimic| mimic.lower(self.kind))
            .transpose()?;
        if !joint.is_valid() {
            return Err(invalid(
                "joint requires a name, finite axis, valid reference, ordered bounds and nonnegative dynamics",
            ));
        }
        Ok(joint)
    }

    pub(crate) fn normalize(&mut self) -> Result<(), ModelError> {
        normalize_numbers(
            self.axis
                .iter_mut()
                .chain(&mut self.qpos0)
                .chain(&mut self.damping)
                .chain(&mut self.friction)
                .chain(&mut self.stiffness)
                .chain(&mut self.armature),
        )?;
        if let Some(limits) = &mut self.limits {
            limits.normalize()?;
        }
        if let Some(mimic) = &mut self.mimic {
            normalize_numbers([&mut mimic.multiplier, &mut mimic.offset])?;
        }
        self.lower()?;
        if let Some(actuator) = &mut self.actuator {
            actuator.normalize()?;
        }
        Ok(())
    }
}

/// Authored bounds, encoded with explicit degree or meter field names in Recipe JSON.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
#[non_exhaustive]
pub enum JointLimitsDef {
    /// Angular bounds, converted to radians during lowering.
    Revolute {
        /// Lower bound in degrees.
        lower_deg: f64,
        /// Upper bound in degrees.
        upper_deg: f64,
        /// Maximum actuator torque in newton-meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<f64>,
        /// Maximum angular speed in radians per second.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity: Option<f64>,
    },
    /// Linear bounds in meters.
    Prismatic {
        /// Lower bound in meters.
        lower_m: f64,
        /// Upper bound in meters.
        upper_m: f64,
        /// Maximum actuator force in newtons.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<f64>,
        /// Maximum linear speed in meters per second.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity: Option<f64>,
    },
}

impl JointLimitsDef {
    fn lower(self, kind: KinematicJointKind) -> Result<JointLimits, ModelError> {
        let (lower, upper, effort, velocity) = match (self, kind) {
            (
                Self::Revolute {
                    lower_deg,
                    upper_deg,
                    effort,
                    velocity,
                },
                KinematicJointKind::Revolute,
            ) => (
                lower_deg.to_radians(),
                upper_deg.to_radians(),
                effort,
                velocity,
            ),
            (
                Self::Prismatic {
                    lower_m,
                    upper_m,
                    effort,
                    velocity,
                },
                KinematicJointKind::Prismatic,
            ) => (lower_m, upper_m, effort, velocity),
            _ => {
                return Err(invalid(
                    "joint limits require degrees for revolute joints or meters for prismatic joints",
                ));
            }
        };
        let mut limits = JointLimits::new(lower, upper);
        limits.effort = effort;
        limits.velocity = velocity;
        Ok(limits)
    }

    fn normalize(&mut self) -> Result<(), ModelError> {
        let (lower, upper, effort, velocity) = match self {
            Self::Revolute {
                lower_deg,
                upper_deg,
                effort,
                velocity,
            } => (lower_deg, upper_deg, effort, velocity),
            Self::Prismatic {
                lower_m,
                upper_m,
                effort,
                velocity,
            } => (lower_m, upper_m, effort, velocity),
        };
        normalize_numbers([lower, upper].into_iter().chain(effort).chain(velocity))
    }
}

fn default_axis() -> [f64; 3] {
    [0.0, 0.0, 1.0]
}

fn default_one() -> f64 {
    1.0
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}

pub(crate) fn validate_rigid_body_scale(scale: [f64; 3]) -> Result<(), ModelError> {
    let [x, y, z] = scale.map(f64::abs);
    let max = x.max(y).max(z);
    let min = x.min(y).min(z);
    if scale.into_iter().all(f64::is_finite) && min > 0.0 && max - min <= 1e-12 * max {
        Ok(())
    } else {
        Err(invalid(
            "rigid_body requires a finite, uniform, nonsingular scale",
        ))
    }
}

pub(crate) fn validate_collision_references(
    recipe: &Recipe,
    ledger: Option<&mut ModelLedger>,
) -> Result<(), ModelError> {
    validate_collision_references_with_control(recipe, ledger, CsgControl::default())
}

pub(super) fn validate_collision_references_with_control(
    recipe: &Recipe,
    ledger: Option<&mut ModelLedger>,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    fn has_collision(nodes: &[InstanceNode], control: CsgControl<'_>) -> Result<bool, ModelError> {
        for node in nodes {
            control.check()?;
            if node.collision.is_some() || has_collision(&node.children, control)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    control.check()?;
    let mut has_references = has_collision(&recipe.roots, control)?;
    if !has_references {
        for def in recipe.defs.values() {
            control.check()?;
            if let NodeDef::Group { children } = def
                && has_collision(children, control)?
            {
                has_references = true;
                break;
            }
        }
    }
    if has_references {
        let mut fallback;
        let ledger = if let Some(ledger) = ledger {
            ledger
        } else {
            fallback = ModelLedger::new(&ModelBudget::default());
            &mut fallback
        };
        crate::compile::validate_graph(recipe, ledger, control)?;
    }
    Ok(())
}

// Core types retain their existing scene wire format. Recipe kinds use BZI tokens.
macro_rules! kind_tokens {
    ($module:ident, $kind:ident, $($value:ident => $token:literal),+ $(,)?) => {
        mod $module {
            use super::$kind;
            use serde::{Deserialize, Deserializer, Serializer, de, ser};

            pub(super) fn serialize<S: Serializer>(value: &$kind, serializer: S) -> Result<S::Ok, S::Error> {
                let token = match value {
                    $($kind::$value => $token,)+
                    _ => return Err(ser::Error::custom("unsupported physics kind")),
                };
                serializer.serialize_str(token)
            }

            pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<$kind, D::Error> {
                let token = String::deserialize(deserializer)?;
                match token.as_str() {
                    $($token => Ok($kind::$value),)+
                    _ => Err(de::Error::unknown_variant(&token, &[$($token),+])),
                }
            }
        }
    };
}

kind_tokens!(rigid_kind, RigidBodyKind, Dynamic => "dynamic", Kinematic => "kinematic", Static => "static");
kind_tokens!(joint_kind, KinematicJointKind, Fixed => "fixed", Revolute => "revolute", Continuous => "continuous", Prismatic => "prismatic");
kind_tokens!(actuator_mode, JointActuatorMode, Passive => "passive", Position => "position", Velocity => "velocity", Torque => "torque");

#[cfg(test)]
mod mimic_unit_tests {
    use super::*;

    #[test]
    fn mimic_serde_roundtrip_and_normalize_preserve_explicit_unit_validation() {
        let prismatic_with_deg = serde_json::json!({
            "name": "slide",
            "kind": "prismatic",
            "axis": [1.0, 0.0, 0.0],
            "mimic": { "joint": "leader", "multiplier": 1.0, "offset_deg": 15.0 }
        });
        let joint: JointAuthoringDef = serde_json::from_value(prismatic_with_deg).unwrap();
        let roundtripped: JointAuthoringDef =
            serde_json::from_str(&serde_json::to_string(&joint).unwrap()).unwrap();
        assert!(roundtripped.validate_settings().is_err());

        let revolute_with_deg = serde_json::json!({
            "name": "hinge",
            "kind": "revolute",
            "axis": [0.0, 1.0, 0.0],
            "mimic": { "joint": "leader", "multiplier": 1.0, "offset_deg": 15.0 }
        });
        let mut valid_joint: JointAuthoringDef = serde_json::from_value(revolute_with_deg).unwrap();
        valid_joint.normalize().unwrap();
        valid_joint.kind = KinematicJointKind::Prismatic;
        assert!(valid_joint.validate_settings().is_err());
    }
}
