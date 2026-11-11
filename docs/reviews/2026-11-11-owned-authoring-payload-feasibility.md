# Do not start a decoded-payload ownership rewrite

The current source has no small ownership handoff that removes the final payload
copy while preserving its flat retained pools. Do not start an implementation,
second authoring backend or general transfer framework on this evidence. This
read-only assessment changes no runtime, measurement task or completion target.

`MeteredVec` owns separate format-normalization buffers. `StaticSceneBuilder` and
Core's `SceneAuthoringBatch` borrow their contents; neither consumes those owners.
`GeometryStoragePlan::build` allocates geometry-wide typed scalar pools, copies
the input streams in canonical order and records their exact ranges. Central
validation qualifies the actual retained tables afterward.

For supported numeric streams, the scalar values and widths already match their
final representation. Their allocation layout differs:

| Maintained case | Initialized decoded numeric bytes | Parser numeric backings to final nonempty scalar pools |
| --- | ---: | ---: |
| STL1 without colors | 48 | 2 to 1 |
| STL1024 without colors | 49,152 | 2 to 1 |
| GLB32 | 3,456 | 128 to 2 |

These are source-derived initialized values, excluding actual capacity slack,
row tables, names, shared headers and RSS. STL color composition and glTF decoding,
direction/index checks and RGB expansion remain real semantic work. No accessor
sharing or primary/BIN borrowing change belongs to this opportunity.

Adopting every input Vec would need multiple retained blocks and block addressing,
and would retain each stream's spare capacity. Concatenating them first keeps the
copy and only moves its phase. Writing final pools from the first decode could
remove a materialization, but requires resolving interleaved STL streams and
unknown ASCII counts, glTF stream ordering, allocation growth and final ownership.
The present analysis establishes no net work reduction for that larger replacement.

Accounting also needs an actual settlement. The numerical subsystem already has
an atomic phase/dimension transition; another general role-transfer framework is
unnecessary. Ordinary parser scratch, however, has no retained physical lease.
Reclassification alone cannot satisfy final `SharedRetainedStorage` binding.
A valid replacement must use the original invocation's physical account and keep
the allocation, actual capacity, attribution and storage-first cleanup inseparable.

If later justified, public context/authoring, actual format producers, Core pools
and materialization, and Operation physical binding must change together. Delete
their superseded staging and allocate/copy paths after migration, while keeping
one retained representation and validator. Metadata/row planning, source domains,
precision, failure precedence, real Validate/DraftBuilt and bounded cancellation
remain mandatory. An additional owned builder beside the old backend does not
satisfy that deletion.

The only missing evidence relevant to reopening this direction is current-source
exclusive cost of the redundant materialization itself, separated from decoding,
finite/index qualification, control and allocation, with copied bytes and ordinary
endpoint context. Historical KTD24 GLB32 checked writes of 2.793/0.875 us do not
provide that attribution or predict a speedup.

The private report at
`.git/baozi-review/format-depth-execution/owned-authoring-payload-feasibility.md`
retains exact lifecycle and file/line references for the accepted `ec1ab0e`
runtime. No Cargo, tests, timings, sampling or production edits were performed
for this assessment.
