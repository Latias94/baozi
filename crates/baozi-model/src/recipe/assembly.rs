use serde::{Deserialize, Serialize};

use crate::recipe::is_default;
use crate::socket::SocketRef;

/// Positions a child relative to its parent's source geometry before applying local TRS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AttachToParent {
    /// Aligns the child's bottom center to the parent's top center.
    OnTop {
        /// Signed separation in meters along the parent's positive Y axis.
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
    },
}

impl AttachToParent {
    pub(crate) fn gap_mut(&mut self) -> &mut f64 {
        match self {
            Self::OnTop { gap } | Self::Socket { gap, .. } => gap,
        }
    }
}
