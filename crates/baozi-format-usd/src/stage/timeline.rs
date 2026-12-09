use baozi_core::{AnimationChannel, AnimationClip, NodeId, Scene};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    copy_text, invalid,
    layer::{Field, Layer, Value, field, push},
    xform,
};

pub(crate) struct Timeline {
    start: Option<f64>,
    end: Option<f64>,
    rate: f64,
    motions: Vec<(NodeId, xform::Motion)>,
    raw_channels: Vec<AnimationChannel>,
}

pub(crate) fn time_code_rate(fields: &[Field<'_>]) -> Result<f64, ImportError> {
    let read = |name| field(fields, name).map(xform::scalar).transpose();
    let rate = read("timeCodesPerSecond")?
        .or(read("framesPerSecond")?)
        .unwrap_or(24.0);
    if rate <= 0.0 {
        return Err(invalid("invalid stage animation rate"));
    }
    Ok(rate)
}

impl Timeline {
    pub(super) fn new(layer: &Layer<'_>) -> Result<Self, ImportError> {
        let value = |name| field(&layer.fields, name).map(xform::scalar).transpose();
        let start = value("startTimeCode")?;
        let end = value("endTimeCode")?;
        let rate = time_code_rate(&layer.fields)?;
        if start.zip(end).is_some_and(|(start, end)| start > end) {
            return Err(invalid("invalid stage animation time range"));
        }
        Ok(Self {
            start,
            end,
            rate,
            motions: Vec::new(),
            raw_channels: Vec::new(),
        })
    }

    pub(super) fn add_motion(
        &mut self,
        node: NodeId,
        motion: xform::Motion,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        push(&mut self.motions, (node, motion), budget)
    }

    pub(super) fn has_motion(&self, node: NodeId) -> bool {
        self.motions
            .binary_search_by_key(&node, |(id, _)| *id)
            .is_ok()
    }

    pub(crate) fn add_channel(
        &mut self,
        channel: AnimationChannel,
        budget: &DecodeBudget,
    ) -> Result<(), ImportError> {
        push(&mut self.raw_channels, channel, budget)
    }

    pub(super) fn finish(
        self,
        scene: &mut Scene,
        layer: &Layer<'_>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.motions.is_empty() && self.raw_channels.is_empty() {
            return Ok(());
        }
        let times = self
            .motions
            .iter()
            .map(|(_, motion)| motion.times.as_slice())
            .chain(
                self.raw_channels
                    .iter()
                    .map(|channel| channel.timestamps.as_slice()),
            );
        let mut first = self.start.unwrap_or(f64::INFINITY);
        let mut last = self.end.unwrap_or(f64::NEG_INFINITY);
        for timeline in times {
            if let (Some(&start), Some(&end)) = (timeline.first(), timeline.last()) {
                first = first.min(start);
                last = last.max(end);
            }
        }
        let mut channels = self.raw_channels;
        for channel in &mut channels {
            for time in &mut channel.timestamps {
                *time = (*time - first) / self.rate;
            }
            if channel.timestamps.iter().any(|time| !time.is_finite())
                || channel.timestamps.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(invalid(
                    "time codes lose ordering when converted to seconds",
                ));
            }
        }
        for (node, motion) in self.motions {
            push(
                &mut channels,
                motion.channel(node, first, self.rate)?,
                budget,
            )?;
        }
        let duration = (last - first) / self.rate;
        if !duration.is_finite() {
            return Err(invalid("time-code range exceeds finite clip duration"));
        }
        let mut clip = AnimationClip::new(duration, channels);
        if let Some(Value::Text(documentation)) = field(&layer.fields, "documentation") {
            let name = documentation.trim();
            if !name.is_empty() {
                clip.name = Some(copy_text(name, context)?);
            }
        }
        push(&mut scene.animations, clip, budget)
    }
}
