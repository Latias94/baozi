use baozi_core::{
    AnimationTarget, DEFAULT_EULER_MAX_CHORD_ERROR, DEFAULT_EULER_MAX_KEYS, EulerBakeConfig,
    EulerBakeError, Scene, lower_euler_rotation_channel,
};

use crate::{PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "bake_euler_rotations";

/// Direct mutation counts from [`BakeEulerRotations`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BakeEulerRotationsStats {
    /// Number of [`AnimationTarget::NodeEulerRotation`] channels lowered to quaternion tracks.
    pub channels_baked: usize,
    /// Total output quaternion keys emitted across all baked channels.
    pub keys_generated: usize,
}

/// Lowers [`AnimationTarget::NodeEulerRotation`] channels (`Step`, `Linear`, `CubicSpline`, and
/// `Bezier`) into unit, hemisphere-aligned [`AnimationTarget::NodeRotation`] quaternion channels.
///
/// Multi-axis and cubic Euler intervals are adaptively subdivided with analytic chord-error bounds
/// and dyadic timestamps. Run after [`crate::ConvertSpace`] so coordinate-basis axis permutations
/// remain lossless before baking.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct BakeEulerRotations {
    /// Positive maximum quaternion chord error for multi-axis or cubic intervals.
    pub max_chord_error: f64,
    /// Positive upper bound on total output keys emitted per baked channel.
    pub max_keys_per_channel: usize,
}

impl Default for BakeEulerRotations {
    fn default() -> Self {
        Self {
            max_chord_error: DEFAULT_EULER_MAX_CHORD_ERROR,
            max_keys_per_channel: DEFAULT_EULER_MAX_KEYS,
        }
    }
}

impl BakeEulerRotations {
    /// Sets the maximum quaternion chord error tolerance.
    #[must_use]
    pub const fn with_max_chord_error(mut self, value: f64) -> Self {
        self.max_chord_error = value;
        self
    }

    /// Sets the maximum output key budget per channel.
    #[must_use]
    pub const fn with_max_keys_per_channel(mut self, value: usize) -> Self {
        self.max_keys_per_channel = value;
        self
    }

    /// Lowers all Euler rotation channels in `scene` and returns summary statistics.
    pub fn run_with_stats(
        &self,
        scene: &mut Scene,
        ctx: &mut PassContext<'_>,
    ) -> Result<BakeEulerRotationsStats, PostProcessError> {
        ctx.check_cancelled()?;
        self.validate(scene)?;
        let mut config = EulerBakeConfig::default();
        config.max_chord_error = self.max_chord_error;
        config.max_keys_per_channel = self.max_keys_per_channel;

        let mut stats = BakeEulerRotationsStats::default();
        for clip in &mut scene.animations {
            for channel in &mut clip.channels {
                ctx.check_cancelled()?;
                if !matches!(channel.target, AnimationTarget::NodeEulerRotation { .. }) {
                    continue;
                }
                let mut cancel_err = None;
                let lowered = lower_euler_rotation_channel(channel, config, || {
                    if let Err(err) = ctx.check_cancelled() {
                        cancel_err = Some(err);
                        true
                    } else {
                        false
                    }
                });
                if let Some(err) = cancel_err {
                    return Err(err);
                }
                match lowered {
                    Ok(Some(baked)) => {
                        stats.channels_baked += 1;
                        stats.keys_generated += baked.channel.timestamps.len();
                        *channel = baked.channel;
                    }
                    Ok(None) => {
                        ctx.warn(
                            NAME,
                            format!(
                                "skipped Euler rotation channel with unsupported interpolation {:?}",
                                channel.interpolation
                            ),
                        );
                    }
                    Err(EulerBakeError::Cancelled) => {
                        ctx.check_cancelled()?;
                        return Err(PostProcessError::invalid("Euler baking cancelled"));
                    }
                    Err(err) => return Err(PostProcessError::invalid(err.to_string())),
                }
            }
        }
        Ok(stats)
    }
}

impl PostProcessPass for BakeEulerRotations {
    fn name(&self) -> &'static str {
        NAME
    }

    fn validate(&self, _: &Scene) -> Result<(), PostProcessError> {
        if !self.max_chord_error.is_finite() || self.max_chord_error <= 0.0 {
            return Err(PostProcessError::invalid(
                "max_chord_error must be positive and finite",
            ));
        }
        if self.max_keys_per_channel == 0 {
            return Err(PostProcessError::invalid(
                "max_keys_per_channel must be positive",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}
