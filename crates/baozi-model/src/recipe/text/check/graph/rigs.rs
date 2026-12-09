use super::{Graph, unknown};
use crate::error::ModelError;
use crate::rig::{JointDef, SkinBindDef, WeightStrategy, invalid};

impl Graph<'_, '_, '_> {
    pub(super) fn validate_skin(&mut self, skin: &SkinBindDef) -> Result<(), ModelError> {
        let Some(name) = &skin.skeleton else {
            return Ok(());
        };
        let skeleton = self
            .recipe
            .skeletons
            .get(name)
            .ok_or_else(|| unknown("skeleton", name))?;
        let joints = &skeleton.joints;
        match &skin.weights {
            WeightStrategy::Rigid { joint } => self.require_weight_joint(joints, joint),
            WeightStrategy::AxisGradient { stops, .. } => {
                for stop in stops {
                    self.require_weight_joint(joints, &stop.joint)?;
                }
                Ok(())
            }
            WeightStrategy::ByFaceTag {
                rules,
                fallback_joint,
            } => {
                self.require_weight_joint(joints, fallback_joint)?;
                for joint in rules.values() {
                    self.require_weight_joint(joints, joint)?;
                }
                Ok(())
            }
            WeightStrategy::BoneProximity { allowed_bones, .. } => {
                for name in allowed_bones {
                    self.require_weight_joint(joints, name)?;
                }
                Ok(())
            }
        }
    }

    fn require_weight_joint(&mut self, joints: &[JointDef], name: &str) -> Result<(), ModelError> {
        self.control.check()?;
        self.ledger.charge_work(joints.len())?;
        if joints.iter().any(|joint| joint.name == name) {
            Ok(())
        } else {
            Err(invalid(format!("weight references unknown joint {name:?}")))
        }
    }
}
