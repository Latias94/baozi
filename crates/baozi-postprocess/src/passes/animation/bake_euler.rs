use baozi_core::{
    AnimationTarget, DEFAULT_EULER_MAX_CHORD_ERROR, DEFAULT_EULER_MAX_KEYS, EulerBakeConfig,
    EulerBakeError, Scene, lower_euler_rotation_channel,
};

use crate::{PassContext, PostProcessError, PostProcessPass};

const NAME: &str = "bake_euler_rotations";
/// Default scene-wide cumulative key budget across all Euler channels baked in one pass.
const DEFAULT_MAX_TOTAL_KEYS: usize = 4_000_000;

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
    /// Positive upper bound on cumulative output keys emitted across the entire scene.
    pub max_total_keys: usize,
    /// Allow lowering multi-axis or cubic `Linear`-extrapolated Euler channels with approximate
    /// `Slerp` extrapolation instead of skipping them with a warning.
    pub approximate_extrapolation: bool,
}

impl Default for BakeEulerRotations {
    fn default() -> Self {
        Self {
            max_chord_error: DEFAULT_EULER_MAX_CHORD_ERROR,
            max_keys_per_channel: DEFAULT_EULER_MAX_KEYS,
            max_total_keys: DEFAULT_MAX_TOTAL_KEYS,
            approximate_extrapolation: false,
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

    /// Sets the cumulative output key budget across the entire scene.
    #[must_use]
    pub const fn with_max_total_keys(mut self, value: usize) -> Self {
        self.max_total_keys = value;
        self
    }

    /// Sets whether multi-axis or cubic `Linear`-extrapolated Euler channels may be lowered
    /// with approximate `Slerp` extrapolation instead of being skipped with a warning.
    #[must_use]
    pub const fn with_approximate_extrapolation(mut self, value: bool) -> Self {
        self.approximate_extrapolation = value;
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

        let mut stats = BakeEulerRotationsStats::default();
        for clip in &mut scene.animations {
            for channel in &mut clip.channels {
                ctx.check_cancelled()?;
                if !matches!(channel.target, AnimationTarget::NodeEulerRotation { .. }) {
                    continue;
                }
                let remaining = self.max_total_keys.saturating_sub(stats.keys_generated);
                if remaining == 0 {
                    return Err(PostProcessError::invalid(
                        "baked Euler rotation keys exceeded scene total key budget",
                    ));
                }
                let mut config = EulerBakeConfig::default();
                config.max_chord_error = self.max_chord_error;
                config.max_keys_per_channel = self.max_keys_per_channel.min(remaining);
                config.allow_extrapolation_approximation = self.approximate_extrapolation;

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
                    Err(EulerBakeError::UnsupportedExtrapolation) => {
                        ctx.warn(
                            NAME,
                            "skipped Euler rotation channel with Linear extrapolation that cannot be represented faithfully as Slerp",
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
        if self.max_keys_per_channel == 0 || self.max_total_keys == 0 {
            return Err(PostProcessError::invalid(
                "max_keys_per_channel and max_total_keys must be positive",
            ));
        }
        Ok(())
    }

    fn run(&self, scene: &mut Scene, ctx: &mut PassContext<'_>) -> Result<(), PostProcessError> {
        self.run_with_stats(scene, ctx).map(|_| ())
    }
}
