use baozi_core::{AnimationChannel, EulerBakeConfig, EulerBakeError, lower_euler_rotation_channel};

use crate::{ExportContext, ExportError};

/// Converts a `Step`, `Linear`, `CubicSpline`, or `Bezier` intrinsic Euler channel to a
/// unit, hemisphere-aligned quaternion channel.
///
/// Multi-axis and cubic curves are adaptively resampled within `1e-3` chord error and emit a
/// representation loss using `approximation_code`. Tracks that use a different target or
/// interpolation return `None`. Input timestamps must be finite and strictly increasing.
///
/// # Errors
///
/// Returns an error on cancellation, invalid channels, output limits or rejected loss.
pub fn lower_euler_rotation(
    channel: &AnimationChannel,
    ctx: &mut ExportContext<'_>,
    approximation_code: &'static str,
) -> Result<Option<AnimationChannel>, ExportError> {
    let mut config = EulerBakeConfig::default();
    // Target exporters emit their own extrapolation loss warning and clamp outside authored keys.
    config.allow_extrapolation_approximation = true;
    let mut cancelled = None;
    let result = lower_euler_rotation_channel(channel, config, || {
        if let Err(err) = ctx.check_cancelled() {
            cancelled = Some(err);
            true
        } else {
            false
        }
    });
    if let Some(err) = cancelled {
        return Err(err);
    }
    let Some(lowered) = result.map_err(|err| match err {
        EulerBakeError::Cancelled => ExportError::invalid_data("Euler baking cancelled"),
        other => ExportError::invalid_data(other.to_string()),
    })?
    else {
        return Ok(None);
    };
    if lowered.approximated {
        ctx.warn_loss(
            approximation_code,
            "resampled simultaneous or cubic Euler rotation to spherical quaternion keys",
        )?;
    }
    Ok(Some(lowered.channel))
}

#[cfg(test)]
mod tests {
    use baozi_core::{
        AnimationInterpolation, AnimationTarget, AnimationValues, EulerOrder, NodeId,
    };

    use super::*;
    use crate::{ExportErrorKind, ExportOptions};

    #[test]
    fn euler_timestamps_must_be_finite_and_strictly_increasing() {
        let options = ExportOptions::new();
        let mut ctx = ExportContext::new("animation.gltf", &options, false);
        let invalid_times: &[&[f64]] = &[
            &[f64::NAN],
            &[f64::INFINITY],
            &[f64::NEG_INFINITY],
            &[0.0, f64::NAN],
            &[0.0, f64::INFINITY],
            &[0.0, 0.0],
            &[1.0, 0.0],
        ];
        for interpolation in [AnimationInterpolation::Step, AnimationInterpolation::Linear] {
            for &times in invalid_times {
                let channel = AnimationChannel::new(
                    AnimationTarget::NodeEulerRotation {
                        node: NodeId(0),
                        order: EulerOrder::Xyz,
                    },
                    interpolation,
                    times.to_vec(),
                    AnimationValues::Vec3(vec![[0.0; 3]; times.len()]),
                );
                let error = lower_euler_rotation(&channel, &mut ctx, "test.euler").unwrap_err();
                assert!(
                    matches!(error.kind(), ExportErrorKind::InvalidData(message) if message.contains("finite and strictly increasing")),
                    "{interpolation:?} {times:?}: {error}"
                );
            }
        }
    }

    #[test]
    fn lowers_cubic_spline_euler_channels() {
        let options = ExportOptions::new();
        let mut ctx = ExportContext::new("animation.gltf", &options, false);
        let channel = AnimationChannel::new(
            AnimationTarget::NodeEulerRotation {
                node: NodeId(0),
                order: EulerOrder::Xyz,
            },
            AnimationInterpolation::CubicSpline,
            vec![0.0, 1.0],
            AnimationValues::Vec3(vec![
                [0.0; 3],
                [0.0, 0.0, 0.0],
                [0.5, 0.25, 0.0],
                [0.5, 0.25, 0.0],
                [1.0, 0.5, 0.25],
                [0.0; 3],
            ]),
        );
        let lowered = lower_euler_rotation(&channel, &mut ctx, "test.euler")
            .unwrap()
            .expect("cubic Euler channel should lower");
        assert_eq!(lowered.target, AnimationTarget::NodeRotation(NodeId(0)));
        assert_eq!(lowered.interpolation, AnimationInterpolation::Slerp);
        assert!(lowered.timestamps.len() >= 2);
    }
}
