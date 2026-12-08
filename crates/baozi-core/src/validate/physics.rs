use std::collections::HashMap;

use crate::{NodeId, Scene, ValidationError};

use super::{ValidationCheck, check_id};

pub(super) fn validate_mimic(
    scene: &Scene,
    names: &HashMap<&str, NodeId>,
    check: ValidationCheck<'_>,
) -> Result<(), ValidationError> {
    // Each completed walk has reached a valid leader. Revisiting a node within
    // the same walk indicates a cycle.
    let mut visits = HashMap::new();
    for (start, _) in scene.nodes_iter() {
        check.at(start.index())?;
        let mut current = start;
        while let Some(mimic) = scene[current].joint.as_ref().and_then(|j| j.mimic.as_ref()) {
            check.check()?;
            if let Some(&previous) = visits.get(&current) {
                if previous == start {
                    return Err(ValidationError::InvalidJointMimic(
                        current,
                        "dependency cycle",
                    ));
                }
                break;
            }
            visits.insert(current, start);
            current =
                *names
                    .get(mimic.joint.as_str())
                    .ok_or(ValidationError::InvalidJointMimic(
                        current,
                        "leader joint does not exist",
                    ))?;
        }
    }
    Ok(())
}

pub(super) fn validate_collision_filters(
    scene: &Scene,
    check: ValidationCheck<'_>,
) -> Result<(), ValidationError> {
    for (index, &[a, b]) in scene.collision_filter_pairs.iter().enumerate() {
        check.at(index)?;
        for node in [a, b] {
            check_id("node", node.0, scene.nodes.len())?;
        }
        if a == b {
            return Err(ValidationError::SelfCollisionFilter(a));
        }
    }
    Ok(())
}
