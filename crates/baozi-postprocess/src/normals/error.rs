use super::{input::InputError, kernel::Error};
use crate::PostProcessCause;

/// A numerical or topology failure detected while generating a normal field.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NormalIssue {
    VertexOutOfBounds {
        corner: usize,
        vertex: usize,
        vertex_count: usize,
    },
    DegenerateFace {
        face: usize,
    },
    InvalidFaceCross {
        face: usize,
    },
    InvalidSmoothSum {
        vertex: usize,
        group: Option<u32>,
        corner: usize,
    },
    /// Binary64 scaling failed at an original Position component.
    PositionNumerical {
        vertex: usize,
        component: usize,
        issue: crate::GeometryNumericIssue,
    },
    /// Binary64 face estimation, normalization, or output validation failed.
    Numerical {
        face: usize,
        issue: crate::GeometryNumericIssue,
    },
    /// Binary64 area accumulation or normalization failed in a smoothing bucket.
    SmoothNumerical {
        vertex: usize,
        group: Option<u32>,
        /// Lowest original corner in the bucket, before deterministic sorting.
        corner: usize,
        issue: crate::GeometryNumericIssue,
    },
    InvalidKernelShape,
}

impl From<InputError> for PostProcessCause {
    fn from(error: InputError) -> Self {
        let error = match error {
            InputError::Kernel(error) => error,
            InputError::Runtime(cause) => return cause.into(),
        };
        let issue = match error {
            Error::Control(cause) => return cause.into(),
            Error::CornerCount { .. }
            | Error::GroupCount { .. }
            | Error::BufferLength { .. }
            | Error::InvalidPositionStorage { .. } => NormalIssue::InvalidKernelShape,
            Error::VertexOutOfBounds {
                corner,
                vertex,
                vertex_count,
            } => NormalIssue::VertexOutOfBounds {
                corner,
                vertex,
                vertex_count,
            },
            Error::DegenerateFace { face } => NormalIssue::DegenerateFace { face },
            Error::InvalidFaceCross { face } => NormalIssue::InvalidFaceCross { face },
            Error::InvalidSmoothSum {
                vertex,
                group,
                corner,
            } => NormalIssue::InvalidSmoothSum {
                vertex,
                group,
                corner,
            },
            Error::PositionNumerical {
                vertex,
                component,
                issue,
            } => NormalIssue::PositionNumerical {
                vertex,
                component,
                issue,
            },
            Error::Numerical { face, issue } => NormalIssue::Numerical { face, issue },
            Error::SmoothNumerical {
                vertex,
                group,
                corner,
                issue,
            } => NormalIssue::SmoothNumerical {
                vertex,
                group,
                corner,
                issue,
            },
        };
        Self::Normal(issue)
    }
}
