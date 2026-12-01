use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{invalid, properties::PropertySet, tree::reserve_row};

use super::{
    TimeRange,
    connections::{Component, Target},
    curve::Curve,
    signal::Signal,
};

mod scalar;

pub(super) struct Controls {
    muted: bool,
    solo: bool,
}

impl Controls {
    pub(super) fn read(props: PropertySet<'_, '_>) -> Result<Self, ImportError> {
        let flag = |key| props.integer(key).map(|value| value.unwrap_or(0) != 0);
        let [mute, muted_for_solo, muted_by_parent] =
            [flag("Mute")?, flag("MutedForSolo")?, flag("MutedByParent")?];
        Ok(Self {
            muted: mute || muted_for_solo || muted_by_parent,
            solo: flag("Solo")?,
        })
    }

    pub(super) fn active_solo(&self) -> bool {
        self.solo && !self.muted
    }

    pub(super) fn active(&self, any_solo: bool) -> bool {
        !self.muted && (!any_solo || self.solo)
    }
}

pub(super) enum WeightSource<'a> {
    Authored,
    Curve(Option<&'a Curve>, Option<f64>),
    Unsupported(&'static str),
}

pub(super) struct LayerSource<'a> {
    base: bool,
    blend_mode: i64,
    compose_rotation: bool,
    compose_scale: bool,
    authored_weight: f64,
    pub(super) weight: WeightSource<'a>,
}

impl<'a> LayerSource<'a> {
    pub(super) fn read(props: PropertySet<'_, '_>, base: bool) -> Result<Self, ImportError> {
        Ok(Self {
            base,
            blend_mode: props.integer("BlendMode")?.unwrap_or(0),
            compose_rotation: props.integer("RotationAccumulationMode")?.unwrap_or(0) == 0,
            compose_scale: props.integer("ScaleAccumulationMode")?.unwrap_or(0) == 0,
            authored_weight: props.number("Weight")?.unwrap_or(100.0),
            weight: WeightSource::Authored,
        })
    }

    pub(super) fn uses_weight(&self) -> bool {
        !self.base && matches!(self.blend_mode, 0 | 2)
    }

    pub(super) fn project(
        self,
        range: TimeRange,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Layer, ImportError> {
        let weight = match self.weight {
            WeightSource::Authored => Ok(Signal::Constant(self.authored_weight)),
            WeightSource::Unsupported(reason) => Err(reason),
            WeightSource::Curve(curve, default) => {
                if let Some(curve) = curve
                    && let Some(reason) = curve.unsupported(range, context)?
                {
                    Err(reason)
                } else {
                    let signal = Signal::read(
                        curve,
                        default.unwrap_or(self.authored_weight),
                        range,
                        budget,
                        context,
                    )?;
                    let first = signal.at(range.start, range).value;
                    Ok(if signal.unchanged(first) {
                        Signal::Constant(first)
                    } else {
                        signal
                    })
                }
            }
        };
        Ok(Layer {
            base: self.base,
            blend_mode: self.blend_mode,
            compose_rotation: self.compose_rotation,
            compose_scale: self.compose_scale,
            weight,
        })
    }
}

pub(super) struct Layer {
    base: bool,
    blend_mode: i64,
    compose_rotation: bool,
    compose_scale: bool,
    weight: Result<Signal, &'static str>,
}

#[derive(Clone, Copy)]
pub(super) enum Effect<'a> {
    Replace,
    Blend(Blend<'a>),
    Skip,
    Unsupported(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Accumulation {
    Affine,
    Rotation,
    Scale,
}

#[derive(Clone, Copy)]
pub(super) struct Blend<'a> {
    pub(super) weight: &'a Signal,
    pub(super) additive: bool,
    pub(super) accumulation: Accumulation,
}

impl Layer {
    pub(super) fn effect(&self, target: Target) -> Effect<'_> {
        // Filtering keeps the authored base index. An additive layer still uses its weight
        // when the base is hidden and the model's rest value supplies the starting pose.
        if self.base || self.blend_mode == 1 {
            return Effect::Replace;
        }
        if !matches!(self.blend_mode, 0 | 2) {
            return Effect::Unsupported("unknown animation layer blend mode");
        }
        let weight = match &self.weight {
            Ok(weight) => weight,
            Err(reason) => return Effect::Unsupported(reason),
        };
        let additive = self.blend_mode == 0;
        if let Signal::Constant(percent) = weight {
            let weight = fraction(*percent);
            if weight == 0.0 {
                return Effect::Skip;
            }
            if !additive && weight == 1.0 {
                return Effect::Replace;
            }
        }
        let accumulation = match target {
            Target::Node(_, Component::Rotation) if self.compose_rotation => Accumulation::Rotation,
            Target::Node(_, Component::Scale) if self.compose_scale => Accumulation::Scale,
            _ => Accumulation::Affine,
        };
        Effect::Blend(Blend {
            weight,
            additive,
            accumulation,
        })
    }
}

impl Blend<'_> {
    pub(super) fn default(self, authored: f64) -> f64 {
        match (self.additive, self.accumulation) {
            (true, Accumulation::Scale) => 1.0,
            (true, _) => 0.0,
            (false, _) => authored,
        }
    }

    pub(super) fn scalar(
        self,
        base: Signal,
        layer: Signal,
        range: TimeRange,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Result<Signal, &'static str>, ImportError> {
        scalar::blend(self, base, layer, range, budget, context)
    }

    pub(super) fn base_weight(self, weight: f64) -> f64 {
        if self.additive { 1.0 } else { 1.0 - weight }
    }
}

pub(super) fn fraction(percent: f64) -> f64 {
    let weight = (percent * 0.01).clamp(0.0, 1.0);
    if weight > 0.99999 { 1.0 } else { weight }
}

pub(super) fn evaluate([a, b, c, d]: [f64; 4], u: f64) -> f64 {
    a + u * (b + u * (c + u * d))
}

pub(super) fn push_sample<T>(
    values: &mut Vec<T>,
    value: T,
    budget: &DecodeBudget,
) -> Result<(), ImportError> {
    reserve_row(
        values,
        |bytes| {
            let bytes =
                usize::try_from(bytes).map_err(|_| invalid("FBX sample storage overflow"))?;
            budget.charge_arrays(&[(bytes, 1)])
        },
        |()| {},
    )?;
    values.push(value);
    Ok(())
}

pub(super) fn refine<T: Copy>(
    [a, b]: [(i64, T); 2],
    max_span: i128,
    context: &ImportContext<'_>,
    value: &impl Fn(i64) -> Result<T, ImportError>,
    fits: &impl Fn(T, [T; 2], f64) -> bool,
    emit: &mut impl FnMut((i64, T)) -> Result<(), ImportError>,
) -> Result<(), ImportError> {
    context.check_cancelled()?;
    let span = i128::from(b.0) - i128::from(a.0);
    if span <= 1 {
        return emit(b);
    }
    let at = |offset| (i128::from(a.0) + offset) as i64;
    let midpoint = at(span / 2);
    let middle = value(midpoint)?;
    // Multiple probes catch curves that cross the interpolant at the midpoint.
    if span <= max_span && fits(middle, [a.1, b.1], (span / 2) as f64 / span as f64) {
        let mut accepted = true;
        for part in [1, 2, 3, 5, 6, 7] {
            let offset = span * part / 8;
            if offset != 0 && !fits(value(at(offset))?, [a.1, b.1], offset as f64 / span as f64) {
                accepted = false;
                break;
            }
        }
        if accepted {
            return emit(b);
        }
    }
    // The signed FBX tick range limits the recursion to 64 splits on any path.
    let middle = (midpoint, middle);
    refine([a, middle], max_span, context, value, fits, emit)?;
    refine([middle, b], max_span, context, value, fits, emit)
}
