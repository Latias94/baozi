//! Declarative joint forests and weight assignment for skinned mesh placements.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{invert_affine, trs};
use crate::recipe::{TransformDef, is_default};

mod dependencies;
mod heat;
mod transfer;
mod weights;

pub(crate) use dependencies::{SkinDependencies, order_placement_skins, order_skin_bindings};
pub(crate) use transfer::{TransferCollector, TransferWeights};
pub(crate) use weights::{PreparedWeights, WeightRow};

const MAX_JOINTS: usize = 256;

/// A reusable forest of 1–256 joints, in any authoring order.
///
/// Core and glTF retain the authored palette. USD includes all joint ancestors.
/// A single-root rig directly under a top-level wrapper expands from 255 to 256
/// joints in USD. With 256 authored joints it expands to 257, beyond Bevy's
/// 256-joint limit on USD reimport. More ancestors (including a forest root)
/// reduce the round-trip ceiling accordingly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkeletonDef {
    /// Named joints with optional parent references within this skeleton.
    pub joints: Vec<JointDef>,
}

/// One named joint in a recipe skeleton.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointDef {
    /// Unique joint name, without a slash.
    pub name: String,
    /// Parent joint by name, or absent for a root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Rest transform relative to the parent, with positive scale on each axis.
    #[serde(default, skip_serializing_if = "is_default")]
    pub transform: TransformDef,
}

/// Binds a mesh placement to a reusable recipe skeleton or a placed external skin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinBindDef {
    /// Name of a skeleton in the recipe. Exactly one skin source is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skeleton: Option<String>,
    /// Name of a placement providing a live external skin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_placement: Option<String>,
    /// Zero-based source skin ordinal. Required if the source has multiple skins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_index: Option<usize>,
    /// Method for assigning the mesh's bind-space vertices to the joints.
    pub weights: WeightStrategy,
}

impl SkinBindDef {
    pub(crate) fn validate_source(&self) -> Result<(), ModelError> {
        match (&self.skeleton, &self.from_placement) {
            (Some(_), None) if self.skin_index.is_some() => {
                Err(invalid("skin_index requires from_placement"))
            }
            (Some(_), None) => Ok(()),
            (None, Some(name)) if !name.is_empty() => Ok(()),
            (None, Some(_)) => Err(invalid("from_placement requires a nonempty placement name")),
            _ => Err(invalid(
                "skin requires exactly one of skeleton and from_placement",
            )),
        }?;
        self.weights.validate_parameters()
    }
}

/// Strategy for generating normalized skin influences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum WeightStrategy {
    /// Assign every vertex to one joint.
    Rigid {
        /// Joint in the referenced skeleton.
        joint: String,
    },
    /// Blend adjacent stops along a normalized axis in the mesh's bind space.
    AxisGradient {
        /// Finite nonzero axis direction in the common wrapper frame.
        axis: [f64; 3],
        /// At least two stops, strictly ordered by coordinate.
        stops: Vec<WeightStop>,
        /// Apply cubic smoothstep to the interpolation fraction.
        #[serde(default, skip_serializing_if = "is_default")]
        smoothstep: bool,
    },
    /// Weight a vertex by its distance to bones in the mesh's bind space.
    /// Each joint uses its nearest outgoing bone. A leaf continues its incoming
    /// bone by one bone length, or uses its position if there is no incoming
    /// length. Near-zero segments are treated as points at their head joints.
    /// After retaining the strongest influences,
    /// normalized weights below `1e-6` are removed and the row is renormalized.
    BoneProximity {
        /// Finite inverse-distance exponent of at least one.
        falloff: f64,
        /// Maximum number of retained influences, from one to four.
        max_influences: usize,
        /// Joint names eligible to receive weights. An empty list allows all joints.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        allowed_bones: Vec<String>,
    },
    /// Diffuse visible interior bone seeds over a closed bind-space surface.
    BoneHeat {
        /// Maximum number of retained influences per vertex, in `1..=4` (default 4).
        #[serde(default = "default_max_influences")]
        max_influences: usize,
        /// Finite diffusion stiffness greater than zero (default 1.0). Higher values smooth joint transitions.
        #[serde(default = "default_heat_diffusion")]
        diffusion: f64,
        /// Maximum conjugate gradient iterations per bone, in `16..=512` (default 200).
        #[serde(default = "default_heat_iterations")]
        max_iterations: u32,
        /// Eligible joint names. An empty list allows all joints.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        allowed_bones: Vec<String>,
    },
    /// Project onto a placement's bind-space surface and interpolate its skin weights.
    Transfer {
        /// Named skinned placement using the same joint palette.
        source: String,
        /// Maximum number of retained influences per vertex, in `1..=4` (default 4).
        #[serde(default = "default_max_influences")]
        max_influences: usize,
        /// Optional maximum projection distance in meters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_distance: Option<f64>,
        /// Optional source mesh names, node names, or procedural face tags.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        source_regions: Vec<String>,
    },
    /// Rigidly bind faces using their original semantic tags, splitting shared
    /// vertices when incident faces resolve to different joints.
    ByFaceTag {
        /// Map from source face tag names to joint names.
        rules: BTreeMap<String, String>,
        /// Joint used when a face has no matching tag.
        fallback_joint: String,
    },
}

pub(crate) const fn default_max_influences() -> usize {
    4
}

pub(crate) const fn default_heat_diffusion() -> f64 {
    1.0
}

pub(crate) const fn default_heat_iterations() -> u32 {
    200
}

impl WeightStrategy {
    fn validate_parameters(&self) -> Result<(), ModelError> {
        match self {
            Self::BoneHeat {
                max_influences,
                diffusion,
                max_iterations,
                ..
            } => {
                if !(1..=4).contains(max_influences) {
                    return Err(invalid("bone_heat needs max_influences in 1..=4"));
                }
                if !diffusion.is_finite() || *diffusion <= 0.0 {
                    return Err(invalid("bone_heat needs finite diffusion > 0"));
                }
                if !(16..=512).contains(max_iterations) {
                    return Err(invalid("bone_heat needs max_iterations in 16..=512"));
                }
            }
            Self::Transfer {
                source,
                max_influences,
                max_distance,
                ..
            } => {
                if source.is_empty() {
                    return Err(invalid(
                        "transfer requires a nonempty source placement name",
                    ));
                }
                if !(1..=4).contains(max_influences) {
                    return Err(invalid("transfer needs max_influences in 1..=4"));
                }
                if max_distance.is_some_and(|d| !d.is_finite() || d <= 0.0) {
                    return Err(invalid("transfer needs finite max_distance > 0"));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// A point on an axis gradient with one fully weighted joint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightStop {
    /// Signed distance along the normalized axis in meters.
    pub coord: f64,
    /// Joint at this stop.
    pub joint: String,
}

pub(crate) type ValidatedSkeletons = BTreeMap<String, ValidatedSkeleton>;

pub(crate) struct ValidatedSkeleton {
    pub(crate) joints: Vec<ValidatedJoint>,
}

pub(crate) struct ValidatedJoint {
    pub(crate) name: String,
    pub(crate) parent: Option<usize>,
    pub(crate) transform: TransformDef,
}

pub(crate) fn validate_skeletons(
    skeletons: &BTreeMap<String, SkeletonDef>,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<ValidatedSkeletons, ModelError> {
    ledger.charge_buffer(skeletons.len(), size_of::<(String, ValidatedSkeleton)>())?;
    skeletons
        .iter()
        .map(|(name, skeleton)| {
            control.check()?;
            ledger.charge_memory(name.len())?;
            let validated =
                validate_skeleton(skeleton, ledger).map_err(|error| error.at_node(name))?;
            Ok((name.clone(), validated))
        })
        .collect()
}

fn validate_skeleton(
    skeleton: &SkeletonDef,
    ledger: &mut ModelLedger,
) -> Result<ValidatedSkeleton, ModelError> {
    let count = skeleton.joints.len();
    if !(1..=MAX_JOINTS).contains(&count) {
        return Err(invalid("a skeleton must have between 1 and 256 joints"));
    }
    ledger.charge_buffer(count, size_of::<ValidatedJoint>() + 64)?;
    ledger.charge_work(count)?;
    let mut names = BTreeMap::new();
    for (index, joint) in skeleton.joints.iter().enumerate() {
        if joint.name.is_empty() || joint.name.contains('/') {
            return Err(invalid(format!(
                "joint name {:?} must be nonempty and contain no slash",
                joint.name
            )));
        }
        if names.insert(joint.name.as_str(), index).is_some() {
            return Err(invalid(format!("duplicate joint {:?}", joint.name)));
        }
        validate_local(joint)?;
        ledger.charge_memory(joint.name.len())?;
    }
    let parents = skeleton
        .joints
        .iter()
        .map(|joint| {
            joint
                .parent
                .as_deref()
                .map(|parent| {
                    names.get(parent).copied().ok_or_else(|| {
                        invalid(format!(
                            "joint {:?} has unknown parent {parent:?}",
                            joint.name
                        ))
                    })
                })
                .transpose()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut pending = Vec::new();
    let mut visited = vec![false; count];
    let mut slots = vec![None; count];
    let mut joints = Vec::with_capacity(count);
    for index in 0..count {
        let mut current = Some(index);
        while let Some(index) = current.filter(|&index| slots[index].is_none()) {
            if std::mem::replace(&mut visited[index], true) {
                return Err(invalid(format!(
                    "joint hierarchy has a cycle at {:?}",
                    skeleton.joints[index].name
                )));
            }
            pending.push(index);
            current = parents[index];
        }
        while let Some(index) = pending.pop() {
            let joint = &skeleton.joints[index];
            slots[index] = Some(joints.len());
            joints.push(ValidatedJoint {
                name: joint.name.clone(),
                parent: parents[index].and_then(|parent| slots[parent]),
                transform: joint.transform,
            });
        }
    }
    Ok(ValidatedSkeleton { joints })
}

fn validate_local(joint: &JointDef) -> Result<(), ModelError> {
    let TransformDef {
        translate,
        rotate_deg,
        scale,
    } = joint.transform;
    if !scale
        .into_iter()
        .all(|value| value.is_finite() && value > 0.0)
        || !translate.into_iter().chain(rotate_deg).all(f64::is_finite)
    {
        return Err(invalid(format!(
            "joint {:?} requires finite TRS and positive scale",
            joint.name
        )));
    }
    invert_affine(&trs(translate, rotate_deg, scale))
        .map_err(|error| error.at_node(&joint.name))?;
    Ok(())
}

pub(crate) fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
