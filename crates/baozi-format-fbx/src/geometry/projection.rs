//! Project FBX layer data onto material-split Baozi primitives.
//! ByControlPoint, ByPolygon and ByPolygonVertex address source control points,
//! faces and corners respectively. AllSame broadcasts source row zero.

use baozi_core::AttributeDomain;
use baozi_import::{CancellationToken, DecodeBudget, ImportError};

use super::{Face, MeshSource, edges::Edges};
use crate::check_cancelled;

#[derive(Clone, Copy)]
pub(super) enum Output<'a> {
    Serial(&'a DecodeBudget),
    Prepare(&'a DecodeBudget),
    Fill,
}

impl<'a> Output<'a> {
    pub(super) fn budget(self) -> Option<&'a DecodeBudget> {
        // Parallel preparation allocates and charges each output slot once.
        // Workers only fill the reserved slots, without charging them again.
        match self {
            Self::Serial(budget) | Self::Prepare(budget) => Some(budget),
            Self::Fill => None,
        }
    }

    pub(super) fn fills(self) -> bool {
        !matches!(self, Self::Prepare(_))
    }

    pub(super) fn reserve<T>(
        self,
        values: &mut Vec<T>,
        count: usize,
        resource: &'static str,
    ) -> Result<(), ImportError> {
        if let Some(budget) = self.budget() {
            *values = budget.array(count, resource)?;
        }
        Ok(())
    }

    pub(super) fn slot<T>(
        self,
        values: &mut Vec<T>,
        index: usize,
        create: impl FnOnce(&DecodeBudget) -> Result<T, ImportError>,
    ) -> Result<&mut T, ImportError> {
        if let Some(budget) = self.budget() {
            debug_assert_eq!(index, values.len());
            values.push(create(budget)?);
        }
        Ok(&mut values[index])
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Sample {
    pub(super) point: usize,
    pub(super) face: usize,
    pub(super) corner: usize,
    pub(super) edge: Option<usize>,
}

impl Sample {
    pub(super) fn corner(
        source: &MeshSource,
        edges: Option<&Edges>,
        face: usize,
        corner: usize,
    ) -> Self {
        Self {
            point: source.point(corner) as usize,
            face,
            corner,
            edge: edges.and_then(|edges| edges.at(corner)),
        }
    }
}

pub(super) struct Projection<'a> {
    pub(super) source: &'a MeshSource,
    pub(super) faces: &'a [Face],
    pub(super) control_points: &'a [u32],
    pub(super) corner_count: usize,
    pub(super) edges: Option<&'a Edges>,
    pub(super) output: Output<'a>,
    pub(super) token: &'a CancellationToken,
}

impl Projection<'_> {
    pub(super) fn check_cancelled(&self) -> Result<(), ImportError> {
        check_cancelled(self.token)
    }

    pub(super) fn collect<T>(
        &self,
        domain: AttributeDomain,
        values: &mut Vec<T>,
        mut value: impl FnMut(Sample) -> T,
    ) -> Result<(), ImportError> {
        self.collect_lanes::<1, T>(domain, values, |sample| [value(sample)])
    }

    pub(super) fn collect_lanes<const N: usize, T>(
        &self,
        domain: AttributeDomain,
        values: &mut Vec<T>,
        mut value: impl FnMut(Sample) -> [T; N],
    ) -> Result<(), ImportError> {
        let rows = match domain {
            AttributeDomain::Vertex => self.control_points.len(),
            AttributeDomain::Face => self.faces.len(),
            AttributeDomain::Corner => self.corner_count,
            _ => unreachable!("only supported attribute domains are constructed"),
        };
        let count = rows
            .checked_mul(N)
            .ok_or_else(|| crate::invalid("FBX attribute count overflow"))?;
        self.output
            .reserve(values, count, "FBX projected attributes")?;
        if !self.output.fills() {
            return Ok(());
        }
        debug_assert!(values.is_empty() && values.capacity() >= count);
        let mut append = |sample| {
            if (values.len() / N).is_multiple_of(1024) {
                self.check_cancelled()?;
            }
            values.extend(value(sample));
            Ok::<(), ImportError>(())
        };
        // Emit rows in primitive-local order but retain source indices
        // for layer lookups after remapping control points and faces.
        match domain {
            AttributeDomain::Vertex => {
                for &point in self.control_points {
                    append(Sample {
                        point: point as usize,
                        ..Sample::default()
                    })?;
                }
            }
            AttributeDomain::Face => {
                for face in self.faces {
                    append(Sample {
                        face: face.index,
                        ..Sample::default()
                    })?;
                }
            }
            AttributeDomain::Corner => {
                for face in self.faces {
                    for corner in self.source.corners(face.index) {
                        append(Sample::corner(self.source, self.edges, face.index, corner))?;
                    }
                }
            }
            _ => unreachable!("only supported attribute domains are constructed"),
        }
        Ok(())
    }
}
