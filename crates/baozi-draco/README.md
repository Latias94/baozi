# baozi-draco

Pure Rust Draco 2.2 mesh decoding for the Baozi glTF importer. Supported streams include
sequential triangle connectivity and standard and valence Edgebreaker, with integer, quantized,
and octahedral attributes. The crate targets Rust 1.95 and WebAssembly and does not require a
native codec. Earlier versions and Draco point clouds are outside this profile.
The Draco prediction transform `PREDICTION_TRANSFORM_DELTA` (0) is outside the supported profile.
Triangle strips support three-face edges for identity `POSITION` mappings when folded edges
do not share a vertex fan. Higher edge incidence and interacting folds are rejected.

Enable `draco` on the `baozi` facade to install the decoder by default. A decoder supplied through
`GltfOptions::with_draco_decoder` takes precedence. Users of `baozi-format-gltf` directly can
install `DracoMeshDecoder` through the same option.

The importer charges packed accessor bytes separately from Draco working storage. The built-in
decoder reserves its estimated working peak on the import's shared byte budget and releases it
when the call returns. The facade derives its working and cumulative work allowances from
`ImportLimits::max_total_bytes`. A parallel batch starts only when all of its declared working
allowances fit, and when each Draco call can take its full work allowance. A call near the work
limit runs serially with the remaining quota. `DracoMeshDecoder::with_work_limits` configures
reusable per-primitive limits for direct use.

The decoder rejects Boolean storage. It caps the sum of unrequested attribute storage estimates
at 256 KiB plus 16 times the validated packed output size. The estimate includes mappings,
prediction buffers, and entropy tables. Each quantized or octahedral attribute also needs a
retained portable point map, even for sequential identity order. The unrequested estimate
includes groups and associated seams used only by unrequested attributes. Shared connectivity,
traversal scratch, and compatibility copies remain covered by the total working budget.
Edgebreaker prediction consumers use the point mapping of their quantized or integer
`POSITION` parent.

The preflight and backend input adaptation are qualified against `draco-core` 2.5.1, which
both the workspace and fuzz lockfiles select. Recheck allocation lifetimes, work estimates,
and attribute mapping when changing that resolution. The existing Google Draco 1.5.7 inputs
cover byte and draw order. The Khronos Box and CesiumMan fixtures cover the facade and
CesiumMan's sampled skin deformation.

Baozi source is licensed under MIT or Apache-2.0.
