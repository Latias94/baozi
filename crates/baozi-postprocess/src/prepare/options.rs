use crate::{NormalOptions, TangentOptions};
use baozi_core::FrontFaceWinding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostProcessBudgets {
    /// Maximum attempted/consumed semantic actions under `typed-scene-preparation-actions/v32`.
    /// Compound actions have fixed bounds; control-cost credits are not work charges.
    pub max_work_actions: u64,
    pub storage_bytes: u64,
}
impl Default for PostProcessBudgets {
    fn default() -> Self {
        Self {
            max_work_actions: crate::operation::runtime::MAX_WORK,
            storage_bytes: crate::operation::runtime::MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TriangleLowering {
    /// Require existing TriangleList topology without changing its corner order.
    Preserve,
    /// Triangulate polygons and lower strips/fans to lists in exact source assembly order.
    #[default]
    Lists,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NormalOrientation {
    /// Cross product of the exact retained triangle tuple.
    #[default]
    StoredOrder,
    /// Outward normals according to the global declaration; Unknown needs an explicit assumption.
    SceneFrontFace {
        assume_unknown: Option<FrontFaceWinding>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TangentPolicy {
    /// Preserve existing tangents, rejecting an actual normal replacement that invalidates them.
    #[default]
    Preserve,
    Remove,
    Generate(TangentOptions),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrianglePreparationOptions {
    pub lowering: TriangleLowering,
    pub normals: Option<NormalOptions>,
    pub tangents: TangentPolicy,
    pub orientation: NormalOrientation,
    pub budgets: PostProcessBudgets,
}
