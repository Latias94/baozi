# Resolve resource observations through their owner

The public observation ID was an unbranded `usize` accepted by any report's
`resource(id)`. A real two-import STL reproduction takes A's primary ID zero,
passes it to B and successfully receives `b.stl`, 184 bytes. There is no error
or indication that the ID came from another report. Documentation describing
report-local scope does not prevent that wrong query.

Delete `ResourceRecordId`, `ImportResource::id()` and `resource(id)` as one
breaking v1 change. `primary()` returns its actual `&ImportResource` and
`acquired()` keeps the existing borrowed slice. `requests()` returns an
allocation-free exact-size, double-ended, fused, cloneable iterator of
`ResourceRequest<'r>` values. Each request carries its actual resource owner
and private record. Its origin and optional target resolve through that
owner; no method accepts a different report. Reference, role and authored
detail borrow the owner rather than a temporary request wrapper. Available
targets and unavailable typed identity evidence borrow through the by-value
`ResourceRequestOutcome<'r>`.

Private owning request records retain the actual payloads, reservations and
graph coordinates. Output admission uses those records' real size rather
than the two-reference public view. Remove the redundant per-acquisition
index field. Keep payload-before-reservation destruction, final control
polling and the existing allocation-free seal transfer. No generation
registry, compatibility alias, new lookup coordinate or second validation
scan is introduced. Parser-issued origins and authoring resource/source IDs
remain separate and retain their original authorization and mapping duties.

No actual consumer requires a detachable observation ID. Independent
consumers using acquired counts or slices need no change. Equal resource
labels and byte values do not establish acquisition equality: simultaneous
reports and distinct authorities retain distinct actual rows. Assimp 6.0.6's
`ReadFile`/`GetScene`, explicit `GetOrphanedScene` transfer and scene-local
node mesh arrays provide the owner-local traversal precedent. C++ integer
indices themselves do not prevent the original error; Baozi keeps the owner
borrow in the request interface.

## Verification

The original public STL reproduction fails its required foreign-ID rejection
assertion exactly because B returns `b.stl`. After the API change, two-report
facade and nested-dependency regressions verify actual resource row addresses,
origin/target membership, repeated aliases, distinct authority rows and
temporary-view getters. They split reports before borrowing, drop Scenes and
the other evidence, then continue querying the surviving evidence. Existing
reverse-drop tests still verify Scene-owned encoded image bytes.

All 579 Import/facade all-feature tests pass, run
`2bf92c4b-2af3-44b8-b64b-04dad20b2ad3`. All eighteen Import doctests pass,
including the focused compile-fail example showing that a used request
prevents destroying its evidence. Existing bounded unavailable reasons,
redaction, backing-pointer, capacity denial, authorization, cache, cycle/depth,
source IDs, cancellation and first-cause checks remain in place. Workspace
and fuzz formatting pass. The initial compile failure from one stale private
test's `primary().index()` call is retained; it now checks the actual first
resource row instead of an obsolete numeric query.

This correctness and API simplification has no isolated speedup or RSS claim.
The subsequent [integrated qualification](2026-11-19-library-depth-qualification.md)
covers strict, workspace/format/fuzz consumers and complete packages/110/RSS
after the shared-dependency input work. Its remaining timing failures stay
explicit; the parent timing goal remains active.
