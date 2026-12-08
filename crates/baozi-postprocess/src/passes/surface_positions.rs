use std::{borrow::Cow, collections::HashSet};

use baozi_core::{Positions, Primitive, TopologyKind};

use super::{
    float_scale::{canonical_f32_bits, canonical_f64_bits},
    topology::checkpoint,
};
use crate::{PassContext, PostProcessError};

#[derive(Clone, Copy)]
struct Bounds {
    min: [f64; 3],
    max: [f64; 3],
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }
}

impl Bounds {
    fn include(&mut self, other: Self) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
    }

    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|axis| self.min[axis] <= other.max[axis] && other.min[axis] <= self.max[axis])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PositionPrecision {
    #[default]
    Stored,
    Gltf,
}

impl PositionPrecision {
    pub(super) fn point(self, point: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Stored => point,
            Self::Gltf => point.map(|value| f64::from(gltf_component(value))),
        }
    }

    pub(super) fn key(self, point: [f64; 3]) -> [u64; 3] {
        match self {
            Self::Stored => point.map(canonical_f64_bits),
            Self::Gltf => point.map(|value| u64::from(canonical_f32_bits(gltf_component(value)))),
        }
    }
}

fn gltf_component(value: f64) -> f32 {
    // Match the glTF writer's conversion of double-precision positions.
    value.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
}

/// Surface positions in the frame where the resulting logical mesh will be stored.
#[derive(Default)]
pub(super) struct PositionSet<'a> {
    precision: PositionPrecision,
    bounds: Bounds,
    pending: Vec<Cow<'a, Positions>>,
    keys: HashSet<[u64; 3]>,
}

impl<'a> PositionSet<'a> {
    pub(super) fn new(precision: PositionPrecision) -> Self {
        Self {
            precision,
            ..Self::default()
        }
    }

    pub(super) fn from_draws(
        draws: impl IntoIterator<Item = &'a Primitive>,
        precision: PositionPrecision,
        context: &PassContext<'_>,
    ) -> Result<Self, PostProcessError> {
        let mut set = Self::new(precision);
        for draw in draws {
            context.check_cancelled()?;
            if !matches!(
                draw.topology,
                TopologyKind::Triangles
                    | TopologyKind::TriangleStrip
                    | TopologyKind::TriangleFan
                    | TopologyKind::Polygons
            ) || draw.corner_count() == 0
            {
                continue;
            }
            set.include(Cow::Borrowed(&draw.positions), context)?;
        }
        Ok(set)
    }

    pub(super) fn include(
        &mut self,
        positions: Cow<'a, Positions>,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        for row in 0..positions.len() {
            checkpoint(Some(context), row)?;
            let point = self.precision.point(positions.get_f64(row));
            self.bounds.include(Bounds {
                min: point,
                max: point,
            });
        }
        self.pending.try_reserve(1)?;
        self.pending.push(positions);
        Ok(())
    }

    pub(super) fn shares_vertex(
        &mut self,
        other: &Self,
        context: &PassContext<'_>,
    ) -> Result<bool, PostProcessError> {
        debug_assert_eq!(self.precision, other.precision);
        if !self.bounds.overlaps(other.bounds) {
            return Ok(false);
        }
        self.index_pending(context)?;
        let (smaller, larger) = if self.keys.len() <= other.keys.len() {
            (&self.keys, &other.keys)
        } else {
            (&other.keys, &self.keys)
        };
        for (index, key) in smaller.iter().enumerate() {
            checkpoint(Some(context), index)?;
            if larger.contains(key) {
                return Ok(true);
            }
        }
        // A rejected placement can check its rows against the batch without allocating an index.
        for positions in &other.pending {
            for row in 0..positions.len() {
                checkpoint(Some(context), row)?;
                let key = self.precision.key(positions.get_f64(row));
                if self.keys.contains(&key) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn extend(
        &mut self,
        mut other: Self,
        context: &PassContext<'_>,
    ) -> Result<(), PostProcessError> {
        debug_assert_eq!(self.precision, other.precision);
        self.bounds.include(other.bounds);
        // Leave these rows unhashed until a later candidate overlaps the component bounds.
        self.pending.try_reserve(other.pending.len())?;
        self.pending.append(&mut other.pending);
        if self.keys.len() < other.keys.len() {
            std::mem::swap(&mut self.keys, &mut other.keys);
        }
        self.keys.try_reserve(other.keys.len())?;
        for (index, key) in other.keys.into_iter().enumerate() {
            checkpoint(Some(context), index)?;
            self.keys.insert(key);
        }
        Ok(())
    }

    fn index_pending(&mut self, context: &PassContext<'_>) -> Result<(), PostProcessError> {
        for positions in self.pending.drain(..) {
            self.keys.try_reserve(positions.len())?;
            for row in 0..positions.len() {
                checkpoint(Some(context), row)?;
                self.keys.insert(self.precision.key(positions.get_f64(row)));
            }
        }
        Ok(())
    }
}
