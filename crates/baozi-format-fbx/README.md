# baozi-format-fbx

Import FBX 7.x documents into an owned Baozi scene. Register `FbxImporter` with
`baozi_import::Importer`, or enable `baozi/format-fbx` to use the built-in
registry. Both the ASCII and binary decoders use Baozi's import limits and
cooperative cancellation.

On native targets, enable `parallel` and pass a host-owned Rayon pool through
`ImportOptions::with_thread_pool` to decode independent binary zlib arrays and
project independent meshes concurrently. Imports without a pool and all WebAssembly
imports are serial. Discovery does not inflate binary arrays in either mode.

Set `CustomPropertiesOptions::CaptureAll` through `Importer::with_option` to
retain authored `Properties70` rows with the `U` flag. Use
`PrefixAllowlist` to select by case-sensitive FBX property name. Captured
booleans, integers, finite numbers, strings, and vectors are stored on nodes,
materials, and logical meshes under `fbx.user_properties`. Vectors that need
more precision than `f32` use metadata arrays. Capture is disabled by default.
Both import modes enforce the operation-wide custom property count and byte
limits.
