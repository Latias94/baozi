use baozi_core::{AnimationChannel, AnimationTarget, AnimationValues, MeshInstanceId, Scene};
use baozi_import::ImportError;

use crate::{invalid, tree::push};

use super::Signal;
use super::{Bindings, Projection, Target, Timeline, inbetween, narrow, product, stride};

impl Projection<'_, '_> {
    pub(super) fn morph(
        &mut self,
        scene: &Scene,
        instance_id: MeshInstanceId,
        bindings: &Bindings<'_, '_, '_>,
    ) -> Result<(), ImportError> {
        let instance = &scene[instance_id];
        let mesh = &scene[instance.mesh];
        let weights = instance
            .morph_weights
            .as_deref()
            .unwrap_or(&mesh.default_morph_weights);
        let mut signals = self
            .budget
            .array(weights.len(), "FBX morph animation lanes")?;
        for &weight in weights {
            self.context.check_cancelled()?;
            signals.push(Signal::Constant(f64::from(weight) * 100.0));
        }
        let mut animated = self.budget.array(
            bindings.len().min(weights.len()),
            "FBX animated morph lanes",
        )?;
        let channels_before = self.channels.len();
        for entries in bindings.chunk_by(|a, b| a.target == b.target) {
            self.context.check_cancelled()?;
            let Target::Morph(_, target_index) = entries[0].target else {
                continue;
            };
            let index = target_index as usize;
            let authored = weights
                .get(index)
                .copied()
                .map(|value| f64::from(value) * 100.0)
                .ok_or_else(|| invalid("morph animation target index is outside the mesh"))?;
            let basis = entries[0].inbetween;
            let default = basis.map_or(authored, |basis| basis.authored_percent);
            let Some(active) = self.active_bindings(entries)? else {
                continue;
            };
            let Some(signal) = self.lane(
                active,
                0,
                &["d|DeformPercent", "DeformPercent", "d|X", "X", "d"],
                default,
            )?
            else {
                continue;
            };
            if signal.unchanged(default) {
                continue;
            }
            if let Some(basis) = basis {
                let target = AnimationTarget::SparseMorphWeight {
                    instance: instance_id,
                    target_index,
                };
                if let Some(channel) = inbetween::channel(
                    &signal,
                    basis,
                    self.range,
                    target,
                    self.budget,
                    self.context,
                )? {
                    push(&mut self.channels, channel, self.context)?;
                }
                continue;
            }
            let mode = match self.shape([&signal])? {
                Ok(mode) => mode,
                Err(reason) => {
                    self.loss(entries[0].target, reason)?;
                    continue;
                }
            };
            signals[index] = signal;
            animated.push((index, mode));
        }
        if animated.is_empty() {
            return Ok(());
        }
        match self.shape(&signals)? {
            Ok(interpolation) if self.channels.len() == channels_before => {
                let target_count = weights.len();
                let Some(Timeline { ticks, times }) =
                    self.timeline(&signals, bindings[0].target)?
                else {
                    return Ok(());
                };
                let stride = stride(interpolation);
                let mut values = self.budget.array(
                    product(product(ticks.len(), stride)?, target_count)?,
                    "FBX grouped morph animation samples",
                )?;
                for tick in ticks {
                    let start = values.len();
                    values.resize(start + stride * target_count, 0.0);
                    for (lane, signal) in signals.iter().enumerate() {
                        self.context.check_cancelled()?;
                        let (rows, _) = signal.at(tick, self.range).rows(interpolation);
                        for row in 0..stride {
                            values[start + row * target_count + lane] = narrow(rows[row] * 0.01)?;
                        }
                    }
                }
                let target = AnimationTarget::MeshInstanceMorphWeights(instance_id);
                let channel = AnimationChannel::new(
                    target,
                    interpolation,
                    times,
                    AnimationValues::MorphWeights {
                        target_count,
                        values,
                    },
                );
                push(&mut self.channels, channel, self.context)
            }
            _ => {
                // If a hat has its own timeline, all weights on this instance must be sparse.
                for (index, interpolation) in animated {
                    let signal = &signals[index];
                    let target_index = index as u32;
                    let Some(Timeline { ticks, times }) =
                        self.timeline([signal], Target::Morph(instance.mesh, target_index))?
                    else {
                        continue;
                    };
                    let mut values = self.budget.array(
                        product(ticks.len(), stride(interpolation))?,
                        "FBX sparse morph animation samples",
                    )?;
                    for tick in ticks {
                        self.context.check_cancelled()?;
                        let (rows, count) = signal.at(tick, self.range).rows(interpolation);
                        for &row in &rows[..count] {
                            values.push(narrow(row * 0.01)?);
                        }
                    }
                    let target = AnimationTarget::SparseMorphWeight {
                        instance: instance_id,
                        target_index,
                    };
                    let channel = AnimationChannel::new(
                        target,
                        interpolation,
                        times,
                        AnimationValues::Scalar(values),
                    );
                    push(&mut self.channels, channel, self.context)?;
                }
                Ok(())
            }
        }
    }
}
