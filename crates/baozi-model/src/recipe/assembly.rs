use serde::{Deserialize, Serialize};

use crate::builder::normalize_numbers;
use crate::error::ModelError;
use crate::recipe::is_default;
use crate::socket::SocketRef;

/// Position on one axis of a definition's evaluated bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AlignAnchor {
    /// Minimum coordinate.
    Min,
    /// Midpoint of the minimum and maximum coordinates.
    Center,
    /// Maximum coordinate.
    Max,
}

/// Aligns two bounds anchors along one coordinate axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisAlign {
    /// Anchor on the definition being moved.
    pub source: AlignAnchor,
    /// Anchor on the reference definition.
    pub target: AlignAnchor,
    /// Signed offset from the target anchor in meters.
    #[serde(default, skip_serializing_if = "is_default")]
    pub offset: f64,
}

pub(crate) const ALIGN_AXES_REQUIRED: &str = "align requires at least one of x, y, or z";

/// Positions a child relative to its parent's source geometry before applying local TRS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum AttachToParent {
    /// Aligns the child's bottom center to the parent's top center.
    OnTop {
        /// Signed separation in meters along the parent's positive up axis.
        #[serde(default, skip_serializing_if = "is_default")]
        gap: f64,
    },
    /// Aligns a child socket to a socket on the parent.
    Socket {
        /// Parent's mating frame.
        parent_socket: SocketRef,
        /// Child's pivot in its source geometry.
        child_socket: SocketRef,
        /// Signed separation in meters along the geometric mating normal.
        #[serde(default, skip_serializing_if = "is_default")]
        gap: f64,
        /// Signed right-handed rotation about the parent socket's forward axis, in degrees.
        #[serde(default, skip_serializing_if = "is_default")]
        twist_deg: f64,
    },
}

impl AttachToParent {
    pub(crate) fn normalize(&mut self) -> Result<(), ModelError> {
        match self {
            Self::OnTop { gap } => normalize_numbers([gap]),
            Self::Socket { gap, twist_deg, .. } => normalize_numbers([gap, twist_deg]),
        }
    }
}
