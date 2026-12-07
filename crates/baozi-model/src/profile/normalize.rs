//! Winding normalization for authored rings and serialized profile values.

use std::fmt;

use serde::de::{MapAccess, SeqAccess, Visitor, value};
use serde::{Deserialize, Deserializer};

use super::{Point, Profile2D, cross2, delta, dot2, length2, unit, validate_loops};
use crate::budget::{ModelBudget, ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;

pub(super) const VERTEX_TOLERANCE: f64 = 1e-12;

impl Profile2D {
    /// Removes consecutive coincident and redundant collinear vertices, orients the
    /// outer ring counterclockwise and holes clockwise, and validates the result.
    pub fn from_loops_auto(
        outer: Vec<[f64; 2]>,
        holes: Vec<Vec<[f64; 2]>>,
    ) -> Result<Self, ModelError> {
        Self { outer, holes }.normalize_with_ledger(
            &mut ModelLedger::new(&ModelBudget::default()),
            CsgControl::default(),
        )
    }

    pub(crate) fn normalize_with_ledger(
        mut self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        let count = self.point_count()?;
        super::sketch::check_points(ledger, count)?;
        ledger.charge_work(count)?;
        for (index, ring) in std::iter::once(&mut self.outer)
            .chain(&mut self.holes)
            .enumerate()
        {
            control.check()?;
            clean_ring(ring, |point| point);
            orient_ring(ring, index == 0, |point| point);
        }
        charge_validation(ledger, self.point_count()?)?;
        validate_loops(&self.outer, &self.holes, control)?;
        Ok(self)
    }
}

pub(super) fn charge_validation(ledger: &mut ModelLedger, count: usize) -> Result<(), ModelError> {
    // Validation compares the edges within each ring and across different rings.
    ledger.charge_work(product(count, count / 2 + 1)?)
}

pub(super) fn orient_ring<T: Copy>(ring: &mut [T], ccw: bool, position: impl Fn(T) -> Point) {
    if ring.len() < 3 {
        return;
    }
    let origin = position(ring[0]);
    let area: f64 = ring[1..]
        .windows(2)
        .map(|edge| super::turn(origin, position(edge[0]), position(edge[1])))
        .sum();
    if (ccw && area < 0.0) || (!ccw && area > 0.0) {
        // Retain the authored start vertex when reversing the orientation.
        ring[1..].reverse();
    }
}

pub(super) fn clean_ring<T: Copy>(ring: &mut Vec<T>, position: impl Fn(T) -> Point) {
    let mut len = 0;
    for read in 0..ring.len() {
        let vertex = ring[read];
        let point = position(vertex);
        if len > 0 && coincident(position(ring[len - 1]), point) {
            continue;
        }
        while len > 1 && collinear_between(position(ring[len - 2]), position(ring[len - 1]), point)
        {
            len -= 1;
        }
        ring[len] = vertex;
        len += 1;
    }
    let mut start = 0;
    while len - start > 1 {
        let first = position(ring[start]);
        let last = position(ring[len - 1]);
        if coincident(first, last)
            || (len - start > 2 && collinear_between(position(ring[len - 2]), last, first))
        {
            len -= 1;
        } else if len - start > 2 && collinear_between(last, first, position(ring[start + 1])) {
            start += 1;
        } else {
            break;
        }
    }
    ring.truncate(len);
    ring.drain(..start);
}

fn coincident(a: Point, b: Point) -> bool {
    length2(delta(a, b)) <= VERTEX_TOLERANCE
}

fn collinear_between(a: Point, b: Point, c: Point) -> bool {
    let first = delta(b, a);
    let second = delta(c, b);
    dot2(first, second) >= 0.0
        && unit(delta(c, a)).is_some_and(|axis| cross2(axis, first).abs() <= VERTEX_TOLERANCE)
}

#[derive(Deserialize)]
#[serde(rename = "Profile2D", deny_unknown_fields)]
struct ProfileLoops {
    outer: Vec<Point>,
    #[serde(default)]
    holes: Vec<Vec<Point>>,
}

impl ProfileLoops {
    fn into_profile(mut self) -> Profile2D {
        for (index, ring) in std::iter::once(&mut self.outer)
            .chain(&mut self.holes)
            .enumerate()
        {
            // Keep collinear vertices in stored profiles, where they may define a loft seam.
            ring.dedup_by(|a, b| coincident(*a, *b));
            while ring.len() > 1 && coincident(ring[0], ring[ring.len() - 1]) {
                ring.pop();
            }
            orient_ring(ring, index == 0, |point| point);
        }
        Profile2D {
            outer: self.outer,
            holes: self.holes,
        }
    }
}

impl<'de> Deserialize<'de> for Profile2D {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SingleProfile;

        impl<'de> Visitor<'de> for SingleProfile {
            type Value = Profile2D;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a single connected profile")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                ProfileLoops::deserialize(value::MapAccessDeserializer::new(map))
                    .map(ProfileLoops::into_profile)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                ProfileLoops::deserialize(value::SeqAccessDeserializer::new(seq))
                    .map(ProfileLoops::into_profile)
                    .map_err(|_| serde::de::Error::custom(
                        "expected a single connected profile here; the sketch is empty or has disjoint regions",
                    ))
            }
        }

        deserializer.deserialize_struct("Profile2D", &["outer", "holes"], SingleProfile)
    }
}
