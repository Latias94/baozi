use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::Range;

use baozi_core::{MeshInstanceId, Scene};

use super::SceneLowerer;
use super::rig::{PlacedExternal, ordinal};
use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};

impl SceneLowerer<'_> {
    pub(super) fn resolve_morph_track(
        &mut self,
        target: &str,
        channel: &str,
    ) -> Result<(MeshInstanceId, u32), ModelError> {
        let (placement, mesh) = target
            .split_once('/')
            .map_or((target, None), |(placement, mesh)| (placement, Some(mesh)));
        let asset = self
            .rig_targets
            .external
            .get(placement)
            .ok_or_else(|| missing_morph_placement(placement))?;
        asset
            .resolve_morph(&self.scene, mesh, channel, &mut self.ledger, self.control)
            .map_err(|error| error.at_node(target))
    }

    pub(super) fn apply_morph_weights(
        &mut self,
        placement: &str,
        weights: &BTreeMap<String, f64>,
    ) -> Result<(), ModelError> {
        let asset = self
            .rig_targets
            .external
            .get(placement)
            .ok_or_else(|| missing_morph_placement(placement))?;
        let mut channels = BTreeSet::new();
        let entry_bytes = size_of::<(MeshInstanceId, u32)>() + 24;
        for (channel, &value) in weights {
            self.control.check()?;
            let (id, index) = asset
                .resolve_morph(&self.scene, None, channel, &mut self.ledger, self.control)
                .map_err(|error| error.at_node(placement))?;
            self.ledger.charge_memory(entry_bytes)?;
            if !channels.insert((id, index)) {
                return Err(morph_error(format!(
                    "conflicting morph weight overrides for {channel:?}"
                ))
                .at_node(placement));
            }
            if self.scene[id].morph_weights.is_none() {
                let defaults = &self.scene[self.scene[id].mesh].default_morph_weights;
                self.ledger
                    .charge_buffer(defaults.len(), size_of::<f32>())?;
                self.ledger.charge_work(defaults.len())?;
                self.scene[id].morph_weights = Some(defaults.clone());
            }
            self.scene[id]
                .morph_weights
                .as_mut()
                .expect("instance weight overrides")[index as usize] = value as f32;
        }
        self.ledger.release_memory(channels.len() * entry_bytes);
        Ok(())
    }
}

impl PlacedExternal {
    fn resolve_morph(
        &self,
        scene: &Scene,
        mesh_selector: Option<&str>,
        channel: &str,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(MeshInstanceId, u32), ModelError> {
        let (selector, name) = match mesh_selector {
            Some(selector) => (Some(selector), channel),
            None => channel
                .split_once('/')
                .map_or((None, channel), |(selector, name)| (Some(selector), name)),
        };
        let instances = self.map.mesh_instances.iter().copied().enumerate();
        let mut range = 0..instances.len();
        if let Some(selector) = selector {
            ledger.charge_work(instances.len())?;
            let mut found = None;
            for (ordinal, instance) in instances.clone() {
                control.check()?;
                if self.matches_mesh(scene, selector, ordinal, instance) {
                    if let Some(first) = found {
                        return Err(morph_error(format!(
                            "ambiguous morph mesh {selector:?}; use #<mesh_instance_ordinal>/{name} (including #{first}/{name} and #{ordinal}/{name})"
                        )));
                    }
                    found = Some(ordinal);
                }
            }
            let Some(ordinal) = found else {
                let available = self.available(scene, range, ledger, control)?;
                return Err(morph_error(format!(
                    "unknown morph mesh {selector:?}; available targets: {available}"
                )));
            };
            range = ordinal..ordinal + 1;
        }

        let mut found = None;
        let index_selector = ordinal(name);
        for ordinal in range.clone() {
            control.check()?;
            let instance = self.map.mesh_instances[ordinal];
            let targets = &scene[scene[instance].mesh].morph_targets;
            ledger.charge_work(targets.len())?;
            for (index, target) in targets.iter().enumerate() {
                if index.is_multiple_of(256) {
                    control.check()?;
                }
                if index_selector.map_or(target.name.as_deref() == Some(name), |selected| {
                    selected == index
                }) {
                    if let Some((first, first_index)) = found {
                        let first_candidate = self.candidate_label(scene, first, first_index);
                        let second_candidate = self.candidate_label(scene, ordinal, index);
                        return Err(morph_error(format!(
                            "ambiguous morph target {name:?}; use <mesh_or_node_name>/<morph_name> or #<mesh_instance_ordinal>/<morph_name> (candidates: {first_candidate}, {second_candidate})"
                        )));
                    }
                    found = Some((ordinal, index));
                }
            }
        }
        let Some((ordinal, index)) = found else {
            let available = self.available(scene, range, ledger, control)?;
            return Err(morph_error(format!(
                "unknown morph target {name:?}; available targets: {available}"
            )));
        };
        Ok((
            self.map.mesh_instances[ordinal],
            u32::try_from(index).map_err(|_| overflow())?,
        ))
    }

    fn matches_mesh(
        &self,
        scene: &Scene,
        selector: &str,
        index: usize,
        instance: MeshInstanceId,
    ) -> bool {
        ordinal(selector).map_or_else(
            || {
                scene[scene[instance].mesh].name.as_deref() == Some(selector)
                    || self.mesh_node_name(scene, index, instance) == Some(selector)
            },
            |selected| selected == index,
        )
    }

    fn candidate_label(&self, scene: &Scene, ordinal: usize, index: usize) -> String {
        let instance = self.map.mesh_instances[ordinal];
        let mesh = &scene[scene[instance].mesh];
        let mesh_label = mesh
            .name
            .as_deref()
            .filter(|name| !name.is_empty())
            .or_else(|| self.mesh_node_name(scene, ordinal, instance))
            .filter(|name| !name.is_empty());
        let target_label = mesh
            .morph_targets
            .get(index)
            .and_then(|target| target.name.as_deref())
            .filter(|name| !name.is_empty());
        match (mesh_label, target_label) {
            (Some(mesh_name), Some(target_name)) => {
                format!("{mesh_name}/{target_name} (#{ordinal}/#{index})")
            }
            (Some(mesh_name), None) => format!("{mesh_name}/#{index} (#{ordinal}/#{index})"),
            (None, Some(target_name)) => format!("#{ordinal}/{target_name} (#{ordinal}/#{index})"),
            (None, None) => format!("#{ordinal}/#{index}"),
        }
    }

    fn available(
        &self,
        scene: &Scene,
        range: Range<usize>,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<String, ModelError> {
        let mut names = String::new();
        let mut shown = 0;
        const MAX_LISTED_TARGETS: usize = 24;
        for ordinal in range {
            control.check()?;
            ledger.charge_work(1)?;
            let instance = self.map.mesh_instances[ordinal];
            let mesh = &scene[scene[instance].mesh];
            let label = mesh
                .name
                .as_deref()
                .filter(|name| !name.is_empty())
                .or_else(|| self.mesh_node_name(scene, ordinal, instance));
            let ordinal_label = format!("#{ordinal}");
            let label = label
                .filter(|name| !name.is_empty())
                .unwrap_or(&ordinal_label);
            for (index, target) in mesh.morph_targets.iter().enumerate() {
                if shown == MAX_LISTED_TARGETS {
                    names.push_str(", ...");
                    return Ok(names);
                }
                let index_label = format!("#{index}");
                let name = target
                    .name
                    .as_deref()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&index_label);
                ledger.charge_memory(label.len() + name.len() + 3)?;
                if shown != 0 {
                    names.push_str(", ");
                }
                write!(names, "{label}/{name}").expect("write to String");
                shown += 1;
            }
        }
        if names.is_empty() {
            names.push_str("none");
        }
        Ok(names)
    }
}

fn missing_morph_placement(placement: &str) -> ModelError {
    ModelError::new(ModelErrorKind::UnknownReference, format!(
        "placement {placement:?} has no addressable morph mesh instances; available targets: none"
    )).at_node(placement)
}

fn morph_error(message: String) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidRecipe, message)
}
