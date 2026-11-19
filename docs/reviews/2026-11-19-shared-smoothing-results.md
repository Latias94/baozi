# Keep shared OBJ normals and their original failure

The UV-width split keeps each partition's original texture coordinates. An
explicit `SmoothingVertex` attribute now supplies shared source vertex identity.
Core admits its dense Vertex-domain U32 triples through the existing attribute
writer. The two ordinal words and the mesh-local exclusive run end survive
reads, snapshots and field edits. A separately compiled format can author this
semantic or preserve arbitrary Custom fields. The v1 snapshot adds a semantic
tag while retaining the Custom tag.

The external format regression authors a Custom `obj:smoothing_vertex` with
the same packed triples on two oppositely wound triangles. The baseline
incorrectly merges the contributions and rejects with `InvalidSmoothSum`.
The typed binding now leaves those triangles independent. The test reads back
Face normals `+Z` and `−Z` and all nine original U32 values on each triangle.

A separate three-partition OBJ makes local group 1 contributions cancel in
the first partition. The second partition supplies the contribution that
resolves group 1. Its group 2 then cancels against the last partition. The
baseline reports group 1 after discarding the joint calculation and retrying
the first partition. The current run keeps valid earlier projections and
normal rows and reports group 2 at its first dependent member. An earlier
real tangent failure can still win. A witnessed zero-area face contributes
exactly zero while the run finishes the buckets needed by earlier members.
Unsupported projection or unresolved required face arithmetic returns the
actual error when those shared inputs cannot be completed.

The same fallback also produced a false group 1 error when the last partition
contained a collinear polygon. The explicit preparation now reports the
failed polygon projection. The negative integration cases retain the input
generation. The final candidate uses the existing work, control and storage
admission for the actual computation and output. Normal output is allocated
once per participating member that can finish before the first failure.

Rust 1.95.0 passes 833 Core and OBJ library tests with four skips. The typed
binding also passes 42 targeted public preparation tests, including the
external Custom regression. The completed shared failure path passes 368
Postprocess tests with two skips. Baseline fixture observations are retained
under `target/review/format-depth-execution/shared-smoothing-order-20261119-cases`.
The comparisons used the actual Prepare endpoint for the triangle cases.
The application packer's selection of a two-lane UV stream is a separate
constraint from retaining and preparing the three-lane authored stream.
