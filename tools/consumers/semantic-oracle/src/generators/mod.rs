//! Bounded generators for the formats exercised by the shared oracle.

pub mod gltf;
pub mod model_recipe;
pub mod obj;
pub mod ply;
pub mod stl;
pub mod threemf;
pub mod usda;

pub use gltf::StructuredGltf;
pub use model_recipe::StructuredM2Recipe;
pub use obj::StructuredObj;
pub use ply::StructuredPly;
pub use stl::StructuredStl;
pub use threemf::Structured3mf;
pub use usda::StructuredUsda;
