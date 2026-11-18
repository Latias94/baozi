# Keep the common UV indexing key inline

The Assets consumer previously built a `Vec<[u64; 2]>` for every selected
vertex tuple before checking its deduplication map. A hit discarded that
allocation immediately. This is the application's output packing policy,
not a parser or shared Scene storage requirement.

Use a private `UvKey` with empty, inline single-pair and multiple-pair forms.
The common single-UV case stores its two exact `f64::to_bits` values in the
key; multiple UV sets keep fallible Vec storage. Source vertex identity,
selected position/normal/tangent/color bits, UV set ordering and first tuple
encounter still determine reuse. No numeric comparison, welding, fixed set
limit, dependency or public API is added.

## Actual allocation result

The existing public-import fixture supplies a real primitive ID. Prepare one
indexed vertex and enough final index capacity before measuring 1,024 repeated
hits. The same vertex, source and single UV pair `[-0.0, 16_777_217.0]` must
produce one final vertex and 1,025 zero indices.

Before the change, the focused nextest fails with **1,024 allocations** in
the single-UV case; the empty-UV case already passes. After the change, both
cases record **zero allocations and zero allocated bytes** in that same
interval. This measures complete repeated map-hit calls, not merely key
construction, and does not hide map growth by reserving after measurement
starts. It makes no full-asset latency or RSS claim.

The targeted all-feature Assets library/indexing run passes all 25 tests
across two binaries, run `cc3a530c-11b7-4531-9ec5-b75e5f181d0a`. Existing
multi-UV, every-lane-bit, signed-zero and source seam checks pass unchanged.
Assets formatting passes. The original failure and passing receipts are
retained separately; shared strict checks and complete consumers belong to
the next integrated source qualification.

The static CesiumMan corner/output counts motivated this inspection but are
not new allocation measurements for that model. This result addresses the
specific per-hit allocation and leaves the original Assimp import comparison
and parent goal active.
