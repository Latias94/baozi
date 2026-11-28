use baozi_core::AttributeDomain;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use super::{Face, MeshSource, checkpoint, edges::Edges};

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
}

impl Projection<'_> {
    pub(super) fn collect<T>(
        &self,
        domain: AttributeDomain,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
        mut value: impl FnMut(Sample) -> T,
    ) -> Result<Vec<T>, ImportError> {
        self.collect_lanes::<1, T>(domain, budget, context, |sample| [value(sample)])
    }

    pub(super) fn collect_lanes<const N: usize, T>(
        &self,
        domain: AttributeDomain,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
        mut value: impl FnMut(Sample) -> [T; N],
    ) -> Result<Vec<T>, ImportError> {
        let rows = match domain {
            AttributeDomain::Vertex => self.control_points.len(),
            AttributeDomain::Face => self.faces.len(),
            AttributeDomain::Corner => self.corner_count,
            _ => unreachable!("only supported attribute domains are constructed"),
        };
        let count = rows
            .checked_mul(N)
            .ok_or_else(|| crate::invalid("FBX attribute count overflow"))?;
        let mut values = budget.array(count, "FBX projected attributes")?;
        let mut append = |sample| {
            checkpoint(values.len() / N, context)?;
            values.extend(value(sample));
            Ok::<(), ImportError>(())
        };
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
        Ok(values)
    }
}
