#![forbid(unsafe_code)]

mod animation_pointer;
mod decoded_limits;
mod draco;
mod extensions;
mod gltf;
mod instancing;
mod integer_encoding;
mod meshopt;
#[cfg(all(feature = "parallel", not(target_family = "wasm")))]
mod parallel;
mod variants;
#[cfg(feature = "vrm")]
mod vrm;
mod xmp;
