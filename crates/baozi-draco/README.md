# baozi-draco

Pure Rust Draco 2.2 mesh decoding for the Baozi glTF importer. Supported streams include
sequential triangle connectivity and standard and valence Edgebreaker, with integer, quantized,
and octahedral attributes. The crate targets Rust 1.88 and WebAssembly and does not require a
native codec. Earlier versions and Draco point clouds are outside this profile.
Triangle strips support three-face edges for identity `POSITION` mappings when folded edges
do not share a vertex fan. Higher edge incidence and interacting folds are rejected.

Enable `draco` on the `baozi` facade to install the decoder by default. A decoder supplied through
`GltfOptions::with_draco_decoder` takes precedence. Users of `baozi-format-gltf` directly can
install `DracoMeshDecoder` through the same option.

The importer budgets decoded glTF accessor bytes. `DracoMeshDecoder` additionally checks
bitstream sections before decoding and applies per-primitive storage and work limits. Use
`DracoMeshDecoder::with_work_limits` to select smaller or larger limits for your application.

The codec backend is `draco-core`, qualified against Google Draco 1.5.7 and Khronos glTF
fixtures. Baozi source is licensed under MIT or Apache-2.0.
