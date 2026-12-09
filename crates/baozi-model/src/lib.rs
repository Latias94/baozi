#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Headless pure-Rust procedural 3D modeling kernel, `.bzi 1` language, and canonical `Recipe` v1
//! compiler for Baozi scenes.
//!
//! Compiles bounded, deterministic hard-surface CAD, stylized characters (`skeleton_hull`,
//! `lattice_deform`, `transfer_normals`, `bone_heat`, `transfer`, live `external_part`), CPU PBR
//! baking and decals, and SimReady rigid-body/joint physics into [`baozi_core::Scene`].

/// Version of the `baozi-model` crate used to compile recipes.
pub const CRATE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Current canonical `Recipe` schema version supported by this crate.
pub const RECIPE_SCHEMA_VERSION: u32 = 1;

/// Returns whether the optional manifold CSG backend is compiled into this crate.
#[must_use]
pub const fn has_csg_backend() -> bool {
    cfg!(feature = "csg")
}

pub mod budget;
pub mod builder;
pub mod compile;
pub mod csg;
pub mod error;
pub mod external;
pub mod lower;
pub mod material;
pub mod math;
pub mod mating;
pub mod mesh;
pub mod ops;
pub mod path;
pub mod physics;
pub mod primitives;
pub mod profile;
pub mod recipe;
pub mod rig;
pub mod selector;
pub mod socket;
pub mod texture;

pub use budget::{ModelBudget, ModelLedger};
pub use builder::RecipeBuilder;
pub use compile::{CompileOptions, CompileStats, CompiledModel, NormalWeighting, compile_recipe};
pub use error::{
    DiagnosticSeverity, ModelDiagnostic, ModelError, ModelErrorKind, ModelErrorSubject,
};
pub use external::{
    ExternalCleanupControl, ExternalCleanupDiagnostic, ExternalCleanupReport,
    ExternalCleanupSeverity, ExternalCleanupStepReport, ExternalCleanupStepStatus,
};
pub use mating::MatingRelation;
pub use path::Path3D;
pub use primitives::{HullCapStyle, LoftSection, SkeletonHullNode};
pub use recipe::{
    CollisionProxyKind, ExternalCleanupStep, FaceFeatureOp, FaceFrameOrigin, NormalTransferMode,
    PathSpec, Recipe,
};
