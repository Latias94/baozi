#![forbid(unsafe_code)]

//! Indexed, headless rendering of prepared Baozi scenes.

mod appearance;
mod images;
mod material;
mod renderer;
mod spatial;

pub use renderer::{
    AdapterSelector, Backend, IndexedDraw, RenderMode, RenderSettings, RenderedFrame, Renderer,
    adapter_report, adapters,
};
pub use spatial::{CameraFrame, CameraInput, ExplicitOrthoCamera};

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Scene(String),
    #[error("{backend:?} adapter unavailable: {reason}")]
    Adapter { backend: Backend, reason: String },
    #[error("GPU operation failed: {0}")]
    Gpu(String),
    #[error("{0}")]
    Image(#[from] image::ImageError),
}
