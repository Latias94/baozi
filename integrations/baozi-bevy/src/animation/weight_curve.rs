use std::{any::TypeId, fmt::Debug};

use bevy::{
    animation::{
        AnimationEntityMut, AnimationEvaluationError,
        animatable::Animatable,
        animation_curves::{AnimationCurve, AnimationCurveEvaluator, EvaluatorId},
        graph::AnimationNodeIndex,
    },
    math::curve::{Interval, iterable::IterableCurve},
    mesh::morph::MorphWeights,
};

#[derive(Clone, Debug)]
pub(super) struct WeightsCurve<C>(pub(super) C);

impl<C> AnimationCurve for WeightsCurve<C>
where
    C: IterableCurve<f32> + Clone + Debug + Send + Sync + 'static,
{
    fn clone_value(&self) -> Box<dyn AnimationCurve> {
        Box::new(self.clone())
    }

    fn domain(&self) -> Interval {
        self.0.domain()
    }

    fn evaluator_id(&self) -> EvaluatorId<'_> {
        EvaluatorId::Type(TypeId::of::<WeightsEvaluator>())
    }

    fn create_evaluator(&self) -> Box<dyn AnimationCurveEvaluator> {
        Box::new(WeightsEvaluator::default())
    }

    fn apply(
        &self,
        evaluator: &mut dyn AnimationCurveEvaluator,
        time: f32,
        weight: f32,
        node: AnimationNodeIndex,
    ) -> Result<(), AnimationEvaluationError> {
        let evaluator_type = TypeId::of::<WeightsEvaluator>();
        let evaluator = evaluator
            .downcast_mut::<WeightsEvaluator>()
            .ok_or(AnimationEvaluationError::InconsistentEvaluatorImplementation(evaluator_type))?;
        evaluator.push_sample(weight, node, self.0.sample_iter_clamped(time));
        Ok(())
    }
}

struct Sample {
    start: usize,
    weight: f32,
    node: AnimationNodeIndex,
}

#[derive(Default)]
struct WeightsEvaluator {
    stack: Vec<Sample>,
    values: Vec<f32>,
    blended: Vec<f32>,
    blend_weight: Option<f32>,
}

impl WeightsEvaluator {
    fn push_sample(
        &mut self,
        weight: f32,
        node: AnimationNodeIndex,
        values: impl IntoIterator<Item = f32>,
    ) {
        self.stack.push(Sample {
            start: self.values.len(),
            weight,
            node,
        });
        self.values.extend(values);
    }

    fn combine(&mut self, node: AnimationNodeIndex, additive: bool) {
        if self.stack.last().is_none_or(|sample| sample.node != node) {
            return;
        }
        let sample = self.stack.pop().unwrap();
        let incoming = self.values.drain(sample.start..);
        if let Some(total) = &mut self.blend_weight {
            *total += sample.weight;
            if additive {
                for (current, value) in self.blended.iter_mut().zip(incoming) {
                    *current += value * sample.weight;
                }
            } else if *total != 0.0 {
                for (current, value) in self.blended.iter_mut().zip(incoming) {
                    *current = f32::interpolate(current, &value, sample.weight / *total);
                }
            }
        } else {
            self.blend_weight = Some(sample.weight);
            if additive {
                self.blended
                    .extend(incoming.map(|value| value * sample.weight));
            } else {
                self.blended.extend(incoming);
            }
        }
    }
}

impl AnimationCurveEvaluator for WeightsEvaluator {
    fn blend(&mut self, node: AnimationNodeIndex) -> Result<(), AnimationEvaluationError> {
        self.combine(node, false);
        Ok(())
    }

    fn add(&mut self, node: AnimationNodeIndex) -> Result<(), AnimationEvaluationError> {
        self.combine(node, true);
        Ok(())
    }

    fn push_blend_register(
        &mut self,
        weight: f32,
        node: AnimationNodeIndex,
    ) -> Result<(), AnimationEvaluationError> {
        if self.blend_weight.take().is_some() {
            self.stack.push(Sample {
                start: self.values.len(),
                weight,
                node,
            });
            self.values.append(&mut self.blended);
        }
        Ok(())
    }

    fn commit(
        &mut self,
        mut entity: AnimationEntityMut<'_, '_>,
    ) -> Result<(), AnimationEvaluationError> {
        let result = if let Some(sample) = self.stack.pop() {
            entity
                .get_mut::<MorphWeights>()
                .ok_or(AnimationEvaluationError::ComponentNotPresent(TypeId::of::<
                    MorphWeights,
                >(
                )))
                .map(|mut morph| {
                    for (weight, &value) in morph
                        .weights_mut()
                        .iter_mut()
                        .zip(&self.values[sample.start..])
                    {
                        *weight = value;
                    }
                })
        } else {
            Ok(())
        };
        self.stack.clear();
        self.values.clear();
        self.blended.clear();
        self.blend_weight = None;
        result
    }
}
