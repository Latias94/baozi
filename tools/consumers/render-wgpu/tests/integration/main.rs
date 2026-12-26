#![forbid(unsafe_code)]

#[path = "../common/animated_roundtrip.rs"]
#[allow(dead_code)]
mod animated_roundtrip;

#[path = "../../../assets/tests/support/gltf_corpus.rs"]
#[allow(dead_code)]
mod gltf_corpus;

#[path = "../common/mod.rs"]
mod common;

mod cpu_gpu_parity;
mod m4_procedural_pbr;
mod render_collada;
mod render_compression;
mod render_fbx;
mod render_mesh_formats;
mod render_quantization;
mod render_readback;
mod render_upstream;
mod render_usd;
mod render_usd_instancing;
mod render_vrm;
