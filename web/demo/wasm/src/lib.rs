#![forbid(unsafe_code)]
//! Pure-Rust WebAssembly bridge for the Baozi interactive browser workbench.

pub mod engine;

#[cfg(target_arch = "wasm32")]
mod wasm_api;
