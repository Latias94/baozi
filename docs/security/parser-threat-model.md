# Parser and Asset IO Threat Model

Treat the primary asset, every sidecar or archive member, and their declared relationships as
untrusted. Baozi checks the data it admits and validates the resulting `Scene`. It does not
authenticate the asset, sandbox the caller, or certify that its contents are safe to render.
Importer, exporter and post-process plugins, extension handlers, and callbacks run as trusted
application code. Baozi's `forbid(unsafe_code)` does not extend to dependencies or caller code.

## Panic and recovery

Host-provided plugins, IO and sink backends, and progress and read-observer callbacks run directly
in process. With `panic = "unwind"`, their panics propagate through the invoking operation.
Structured diagnostics and failure reports apply to ordinary return paths. An interrupted pass
may leave partial scene edits, and export completion callbacks can unwind after files have been
published. The host owns any unwind boundary, recovery of poisoned application state, and cleanup
of externally visible effects. First-party parser panics are defects. Use a bounded worker process
when the host needs isolation from aborts, native faults, or untrusted code.
[Panic policy and call sites](../adr/0014-parser-security-unsafe-ffi-and-panic-boundary-policy.md#panic-boundary)

## Import admission

The driver checks cancellation and primary file and byte limits before probing. Automatic
detection sees at most 4 KiB, the admitted asset length and an extension hint. A top-score tie
is an error. A probe or discovery result is not an import verdict. Even with a custom plugin,
a successful import passes scene validation and the final hierarchy and geometry limits.
`Lenient` can recover from selected format deviations. `Strict` rejects those recoveries.
Neither mode waives resource limits or changes backend authorization.
[Import driver](../../crates/baozi-import/src/registry.rs) ·
[Import context](../../crates/baozi-import/src/context.rs)

| `ImportLimits` field | Default | Scope |
| --- | ---: | --- |
| `max_file_bytes` | 512 MiB | One admitted file or embedded resource. |
| `max_total_bytes` | 1 GiB | Shared ledger for input and sidecar bytes and charged decoding, archive and listing work. |
| `max_files` | 4,096 | Admitted files including the primary. Also bounds each directory listing and, separately, ZIP directory records. |
| `max_asset_observation_bytes` | 16 MiB | Charged storage for distinct resolved paths and their outcomes, including missing files. |
| `max_vertices` | 16,000,000 | Vertices across mesh primitives. |
| `max_indices` | 48,000,000 | Explicit indices across primitives. Implicit indices do not spend this count. |
| `max_meshes` | 65,536 | Logical meshes. |
| `max_nodes` | 65,536 | Scene nodes, including projected occurrences when a format expands source instances. |
| `max_depth` | 256 | Scene depth with roots at depth one. Syntax and composition layers can impose tighter bounds. |
| `max_image_bytes` | 512 MiB | Distinct encoded or raw scene image payload bytes, not future decoder output. |
| `max_custom_properties` | 16,384 | Selected authored custom properties captured across one import. |
| `max_custom_property_bytes` | 4 MiB | Captured property keys, owned values, and metadata entry slots. The charge also counts toward `max_total_bytes`. |
| `max_diagnostics` | 1,024 | Retained diagnostics, not the number of issues detected. |

Seekable inputs are buffered in steps of at most 64 KiB. Keep the source and backing stable
during a read. Missing sidecars do not spend the file count, so `max_files` is not a request
rate limit. The byte ledger charges selected expansions, not every allocation or unit of CPU
time. Set job concurrency, resource and time limits at the application boundary. Cancellation
is cooperative and cannot interrupt a blocked backend call.
[Limit definitions](../../crates/baozi-import/src/limits.rs) ·
[Byte accounting](../../crates/baozi-import/src/budget.rs)

## Authorization and shared readers

| Boundary | Checks and residual risk |
| --- | --- |
| Memory | `SharedBytes` gives asset handles and owned image payloads shared, immutable byte storage. The import still applies its resource quotas to the admitted data. Bytes-only imports have no external sidecar backend. `MemoryAssetIo` can supply an explicit per-job map without fetching URIs. Internal package members remain accessible to package readers. |
| Native filesystem | `FsAssetIo` defaults to `SameRoot`. It checks lexical paths and canonical targets. `OutsideRoot` is a confinement failure and `Deny` reports `ExternalDenied` on external resolution. `Unrestricted` is not suitable for untrusted assets. Canonicalization, metadata and open are separate operations. A concurrent directory or symlink change can race those checks. Use a stable application-owned tree or a backend that enforces confinement when opening. |
| URI and data URI | `AssetPath` does not authorize a resource. `resolve_uri_relative` can change origins. The same-origin helper rejects userinfo in either URI and compares scheme, host and effective port, not DNS, addresses or redirects. Local URI decoding rejects malformed escapes and decoded separators, colons and controls. glTF checks decoded data URI size before allocation and charges image bytes separately to the image quota. |
| ZIP | `ZipAssetIo` does not extract to the host. It rejects paths that escape its namespace, duplicate normalized names, encryption, unsupported entry types and methods other than Store and DEFLATE. It checks directory and member bounds before reading and verifies decoded length, valid end of compressed input and CRC before caching. CRC is not authentication. |
| FBX zlib | Declared array counts and widths bound decoded bytes and reserve them in the shared ledger. Chunked decoding polls cancellation and requires exact decoded length, complete framing and no trailing compressed bytes. |
| USDC / LZ4 | The Crate reader checks section ranges and overlap, bounded table and path references, and value recursion. The LZ4 reader bounds declared expansion and scratch, checks each span and match offset, and requires exact output for fixed-size streams. |
| XML | The shared 3MF and COLLADA reader accepts UTF-8 XML 1.0 and rejects DTDs. Only predefined and numeric character references are allowed. There is no external entity resolution. Both readers cap attributes at 256 per element and encoded attribute values at 64 KiB. COLLADA uses `max_depth` for XML depth and 3MF allows a minimum syntax depth of eight without increasing its scene limit. |
| Plugin binary records | `BinaryReader` checks cursor ranges. Attach the import budget and cancellation token with `with_budget`, and pass `ImportLimits::max_depth` through `with_max_depth` to use the job's depth limit. Otherwise managed reads default to 256 levels. Each managed record and nonempty counted array adds a level. The `BinaryRead` derive can enforce magic, field constraints, and count ceilings. A failed record restores its cursor and releases its managed charges, including successful nested reads. The plugin owns allocations, IO, and other side effects outside the record transaction. |

A network-backed `AssetIo` is a caller capability, not a built-in transport. Prefer a manifest of
approved assets. If the backend fetches on demand, authorize the initial URL, every redirect and
the actual connected address. Bound redirects, requests, response bytes and connection time. Do
not forward ambient credentials to sidecars. Same-origin checking alone is not an SSRF defense.
[Filesystem tests](../../crates/baozi-import/tests/import.rs) ·
[URI policy](../../crates/baozi-import/src/path.rs) · [ZIP](../../crates/baozi-import/src/archive.rs) ·
[XML](../../crates/baozi-import/src/util/xml.rs) ·
[Crate compression](../../crates/baozi-format-usd/src/usdc/compression.rs) ·
[Binary record tests](../../crates/baozi-import/tests/binary_derive.rs)

`ObservingAssetIo` delegates resolution and authorization to its wrapped backend. A trusted
callback receives the bytes of a successful memory open or each successful nonempty stream
read. An observation is not an admission or validation result. The wrapper does not read ahead,
and a probe or seekable reader may see only part of the file or read ranges more than once.
Use `with_read_events` to distinguish opens and offsets if you compute fingerprints. The caller
owns callback time and memory, and must decide whether asset bytes may be logged or retained.
The import report's path ledger, which includes `Missing` and `Failed`, is a separate record.
[Observation tests](../../crates/baozi-import/tests/observations.rs)

## Import format boundaries

| Format | Admission and expansion checks | Regression evidence |
| --- | --- | --- |
| glTF / GLB | Checks framing, buffer, view and accessor spans, strides and indices. Budgets implicit zeros, sparse data, meshopt views, skin, animation and instancing. Validates the whole node graph and rejects cycles, multiple parents and unsupported required extensions. | [Geometry and graph](../../crates/baozi-format-gltf/tests/gltf.rs), [decode quotas](../../crates/baozi-format-gltf/tests/decoded_limits.rs), [meshopt](../../crates/baozi-format-gltf/tests/meshopt.rs) |
| Draco in glTF / GLB | Optional `baozi-draco` admits the Draco 2.2 triangle mesh profile, not point clouds or older bitstreams. Preflight checks bitstream sections, connectivity counts and attribute layouts before decoding. glTF budgets the accessor output and validates the returned layouts, counts and byte lengths. The built-in decoder charges temporary working bytes to the shared ledger and caps traversal work per primitive and across a facade import. A custom decoder is trusted code and must bound its own working memory and CPU use. | [Draco decoder tests](../../crates/baozi-draco/tests/decode.rs), [glTF decoder contract](../../crates/baozi-format-gltf/src/draco.rs) |
| VRM 1.0 | Uses the glTF decoder with typed extension, version, index and scene projection checks. Validates constraint cycles, SpringBone shapes and links, and budgets VRM metadata. | [VRM tests](../../crates/baozi-format-gltf/tests/vrm.rs) |
| 3MF | Uses ZIP and XML in an OPC namespace with internal relationships. Validates resource IDs and cycles. Parsed placements and expanded nodes are independently bounded. Parsed resource slots, property entries, attribute values and metadata have limits before projection. | [3MF tests](../../crates/baozi-format-3mf/tests/threemf.rs) |
| OBJ / MTL | Checks indices and projected geometry and budgets copied group names. Caps line and continued-record lengths, names, and numeric tokens. MTL paths are relative to the OBJ and texture paths to the declaring MTL. | [OBJ](../../crates/baozi/tests/formats/obj.rs), [MTL](../../crates/baozi/tests/formats/mtl.rs) |
| PLY | Checks record spans before decoding and bounds list and index counts and strip expansion. Variable lists cannot consume bytes reserved for unread fixed fields. Non-finite values and positive-count zero-property records fail. | [PLY tests](../../crates/baozi/tests/formats/ply.rs), [seed regressions](../../fuzz/src/format_seed_tests.rs) |
| STL | Checks the binary facet span before decoding. Rejects truncated facets and non-finite coordinates. ASCII checks facet structure and accumulated geometry. Both count three vertices per facet without charging implicit indices. | [STL tests](../../crates/baozi/tests/formats/stl.rs) |
| FBX 7.x | Bounds binary record spans and inflated arrays. ASCII validates array counts and numeric range. Both cap element depth. Scene projection checks cycles, synthesized nodes and split geometry. | [Binary](../../crates/baozi-format-fbx/tests/binary.rs), [ASCII](../../crates/baozi-format-fbx/tests/ascii.rs), [assembly](../../crates/baozi-format-fbx/tests/assembly.rs) |
| COLLADA | Rejects duplicate IDs and invalid accessor ranges. Checks active-path cycles, scene occurrence counts and depth, and bounds repeated clip/channel work. A filesystem denial is not a missing-image recovery. | [Document](../../crates/baozi-format-collada/tests/document.rs), [appearance](../../crates/baozi-format-collada/tests/appearance.rs), [animation](../../crates/baozi-format-collada/tests/animation.rs) |
| OpenUSD | Bounds USDA nesting and names, Crate value recursion and reference-layer composition. Checks active layer/prim cycles and expanded counts. USDZ requires stored, 64-byte-aligned file payloads and verified local-record coverage. The first file must be a supported layer. Package references cannot fall back to the host backend. Static `PointInstancer` checks prototype scope, cycles, depth, placement arrays and expanded transform counts. UsdSkel blend shapes check sparse indices, offset and weight rows, and budget remaps across seams and material subsets. Animated instancers and blend-shape in-betweens are outside the profile. | [USDA](../../crates/baozi-format-usd/src/usda/tests.rs), [Crate](../../crates/baozi-format-usd/src/usdc/tests.rs), [references](../../crates/baozi-format-usd/tests/usd.rs), [USDZ](../../crates/baozi-format-usd/tests/usdz.rs), [instancing](../../crates/baozi-format-usd/tests/point_instancer.rs), [blend shapes](../../crates/baozi-format-usd/tests/blendshapes.rs) |

## Parallel decoding

`parallel` is opt-in and takes a host-owned Rayon pool through `ImportOptions::with_thread_pool`
on native targets. The built-in paths batch independent FBX mesh or array work, glTF
primitives and OpenUSD primvars. Work shares the applicable byte limits and cancellation
token. The importer consumes results and diagnostics in source order. Where a batch cannot be
admitted, decoding can continue serially. No pool is required on WASM. A pool is not a sandbox
or a new quota for each worker. Concurrent jobs can overlap scratch storage, and cancellation
is cooperative. Size the pool and the number of simultaneous imports for the host's memory
and latency limits.
[FBX ordered decode tests](../../crates/baozi-format-fbx/tests/binary/ordered.rs) ·
[glTF parallel tests](../../crates/baozi-format-gltf/tests/parallel.rs) ·
[OpenUSD parallel tests](../../crates/baozi-format-usd/tests/parallel.rs)

## Writer boundaries

`Exporter` validates the scene first. Its loss mode is independent of import mode. `Strict`
rejects representation losses, not every potentially unwanted asset. `Lenient` reports losses
with a default cap of 1,024 diagnostics. There is no general export byte quota. Bound application
scenes and output volume independently. Writers can allocate before the first sink write,
so a byte-capped sink alone cannot bound working memory. Size limits for expanded placements,
names, and dense deformation arrays belong at the application boundary as well.

| Writer | Output checks | Regression evidence |
| --- | --- | --- |
| GLB / glTF | Checks alignment and 32-bit chunk and container lengths. Unhandled raw extensions and precision loss go through the loss policy. Images are emitted from owned bytes, never fetched by the writer. | [Loss tests](../../crates/baozi/tests/gltf_export_losses.rs), [image tests](../../crates/baozi-export/src/formats/gltf/appearance/tests.rs) |
| OBJ / MTL | Checks index offsets and rejects or cleans unrepresentable statement names. Stages MTL and image sidecars through the driver's name policy. | [OBJ writer tests](../../crates/baozi-export/tests/obj.rs) |
| PLY | Chooses representable scalar and list widths. Reports unsupported domains and does not turn explicitly empty surfaces into point geometry. | [PLY writer tests](../../crates/baozi-export/tests/ply.rs) |
| STL | Validates output coordinates and facet counts. Reports or rejects F64 narrowing and unrepresentable appearance, names and hierarchy. | [STL writer tests](../../crates/baozi-export/tests/stl.rs) |
| 3MF | Checks topology and property representation. Writes escaped XML, generated member names and package-local targets. Copies supported encoded PNG and JPEG textures without decoding. | [3MF writer tests](../../crates/baozi-export/tests/threemf/mod.rs) |
| OpenUSD (`UsdExporter`) | Sanitizes stage identifiers, writes Crate 0.8.0 with checked section offsets and LZ4-compressed tables, and generates contained texture paths. USDZ writes an uncompressed ZIP with `scene.usdc` first, CRCs, checked ZIP32 sizes and 64-byte-aligned member payloads. The writer can buffer the layer and encoded root before writing. It stages only supported owned PNG or JPEG payloads and does not fetch external textures. | [USD writer tests](../../crates/baozi-export/tests/usd.rs), [Crate tests](../../crates/baozi-export/src/formats/usd/usdc/tests.rs), [USDZ layout tests](../../crates/baozi-export/src/formats/usd/usdz/tests.rs) |

Memory and sink exports stage the bundle before returning or publishing. The driver rejects
invalid sibling names and case-insensitive collisions. A direct `Write` can leave partial output.
A custom sink writes the primary last and owns cleanup. Native file export also publishes the
primary last, reuses only identical sidecars by default, and attempts rollback after failure.
It checks sidecar leaf types, but its process-local lock does not exclude concurrent directory
or symlink replacement by other processes. Multi-file rollback is not atomic. Use a stable
destination or a confined transactional sink.
[Native publication](../../crates/baozi-export/src/registry/file.rs) ·
[Overwrite tests](../../crates/baozi-export/tests/file_overwrite.rs) ·
[Sink tests](../../crates/baozi-export/tests/plugin.rs)

## Images and verification

`max_image_bytes` does not bound renderer allocations. `ImageLoadPolicy::ExternalRefOnly` keeps
referenced images unopened but still admits inline images. `Skip` omits images and their texture
bindings. Neither policy changes authorization for buffers or other dependencies. Built-in
writers check encoded framing as needed for their output profiles but do not fully decode pixels.

The optional `image-codec` passes have their own per-image input, dimension and pixel-plane
limits and aggregate replacement budgets. `DecodeImagesToRaw` makes RGBA8 replacements for
supported encoded images and leaves authored pixels and unresolved references alone. The PNG
target can pass through validated PNG/JPEG framing without validating compressed pixel data.
`TextureTranscoder::webp()` accounts for encoder working planes and caps output at the sink,
but the upstream encoder can allocate its compressed frame before calling that sink.
`TextureTranscoder::ktx2_uastc()` checks block-aligned dimensions, mip layout and container
size before allocating encoded output. KTX2 is an output target, not a raw decoder.
The passes do not fetch external images and stage replacements before changing scene images.
JPEG preflight checks frame dimensions, component and sampling layouts, scan counts, and the
work budget for scanlines, coefficient planes, color conversion, and retained metadata before
pixel decode with `zune-jpeg` 0.5. The decoder header must agree with the preflight. The host must
allow for additional codec-internal scratch and for synchronous codec calls that cannot be
interrupted.
[Image codec limits](../../crates/baozi-image-codec/README.md) ·
[JPEG preflight](../../crates/baozi-image-codec/src/raster/jpeg.rs)

CI runs deterministic regressions, parser and edit-lifecycle fuzzing, and in-memory round trips
covering all six writers. The separate Draco target exercises the decoder directly. Differential
and GPU tests exercise representative supported inputs.
Those checks do not establish an application backend's policy or prove the absence of defects.
[CI](../contributing/ci.md) · [Fuzzing](../contributing/fuzzing.md)
