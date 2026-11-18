# Retain immutable dependency bytes through the opened input owner

Primary acquisition already accepts the pristine `Arc<[u8]>` exposed by an
opened asset. Dependencies still forced that same immutable backing through
a reader and a newly allocated `AccountedVec`. The input copy has no semantic
or authorization role. A 4-MiB encoded-image bundle demonstrates its actual
extra retained capacity beside the independent final Scene copy.

Move the existing primary byte-owner enum into `asset_open::AssetSnapshot`
and use it for both primary and dependency acquisition. The common helper
retains a pristine shared owner or runs the unchanged real reader path.
Dependencies still own their original `Arc<SharedDependencySnapshot>` wrapper
and real envelope reservation. Cache and registration use wrapper identity;
equal backing pointers, labels or contents do not merge acquisitions. There
is one owner representation and one acquisition algorithm, with no new IO
trait, provider capability, registry, public option or compatibility route.

Every miss admits and consumes its actual logical bytes under the original
local, aggregate and backend limits. Sharing performs one real retained-owner
action, including empty input; it invents no read or EOF work. Dependency
progress reports cumulative consumed bytes and an unknown total. Primary
retains its exact-length progress. Cleanup stays within `OpenedAssetOwner`,
and acquisition completion occurs only after that boundary succeeds.
Authorization before cache, authority isolation, cycle/depth checks, first
failure, optional failure rules, source zero, source IDs and digests remain
with their existing owners. Final Scene image bytes are still a real admitted
copy and outlive the provider independently.

Assimp 6.0.6's MemoryIO wrapper and sidecar routing separate input ownership
from format and output storage. Its stream `Read` still copies; this supplies
a responsibility boundary, not an equivalent Arc implementation or a
zero-copy claim. The reference remains
`a79ff6bbce54d3e01186a918dc6374ed55317426`, inspected without changing its
independently advanced checkout.

## Matched full-bundle result

Use the unchanged public OBJ/MTL/encoded-image caller from the preceding
byte-copy experiment: one face, nested MTL, one image used by Diffuse and
Opacity, three physical opens and detached Scene bytes. Reader mode wraps
the provider payload as a genuine reader in both binaries; immutable mode
uses the actual shared capability. Namespace and source setup precede the
complete `plan.read_asset` clock. These are Baozi before/after measurements;
default Assimp OBJ import does not perform the equivalent image acquisition.

Reference runtime is `53556d1a`, with executable
`ca2e0e905cf3b9d036d8e53c8903662efa8ffbebc49ec7bd1d7f4d0223e3ab52`.
The candidate executable is
`4a9a80e45423d19dea51991f57c2f41c9db7cadc179178ca1efe3d4faf805a9f`.
Both binaries use the identical caller, fields, payloads, Rust
1.95/O3/ThinLTO/CGU1/System/unwind and twenty retained fresh children after
three excluded children. Two rounds reverse the binary order. All 368
children pass exact model, image, resource, open and destruction checks;
all task-owned agents, toolchains and competing collectors have ended before collection.
The [sixteen-row export](2026-11-19-shared-dependency-input.csv) retains
absolute times, IQRs, charged capacities and actual work ranges.

Values are microseconds, round one / round two:

| IO / image bytes | Reference | Shared dependency owner |
| --- | ---: | ---: |
| Reader / 64 | 91.3120 / 89.9790 | 95.9170 / 93.9160 |
| Reader / 4,194,304 | 666.6875 / 660.6045 | 671.1670 / 681.0415 |
| Immutable / 64 | 92.5835 / 113.5415 | 88.1460 / 101.6245 |
| Immutable / 4,194,304 | 662.2915 / 680.4585 | 412.2505 / 441.2705 |

The large immutable gains exceed both endpoint IQRs in both rounds. The
reader and small-image changes do not separate from their endpoint IQRs;
their nominal values remain explicit without an equivalence claim.

Large immutable invocation-owned live peak changes from **8,416,078 to
4,221,646 bytes**, a 4,194,432-byte reduction. The input backing already
owned by the provider is not charged again as a new import allocation.
This is a charged-capacity result, not whole-process RSS or a claim that all
process memory halved. Final encoded-image output storage stays real. Reader
peak remains 8,416,206 bytes. Staging remains 27,135 bytes in every case.
Large immutable work changes from 4,195,566 to 4,195,309: 257 actual reader
actions disappear when image and MTL acquisition retain their owners. Logical
asset bytes and final byte-copy work do not disappear. Reader work is unchanged.

## Verification and remaining acceptance

All 497 Import all-feature tests pass, run
`d687c8a8-d543-48d5-a385-a2a6114eb846`. Extended existing fixtures check original
Arc addresses, cached reuse, two paths sharing backing but retaining distinct
registered resources, provider replacement and fresh-session behavior, exact
byte/work refusal, empty completion, cumulative progress and actual observer
cancellation/panic cleanup. Final image addresses differ from source backing;
dropping providers and evidence leaves Scene bytes and snapshot results valid.
Existing real-reader, authorization, graph and first-cause tests pass unchanged
apart from actual shared-acquisition work expectations. Both release binaries
also pass six reader/immutable/mutable and 64-byte/4-MiB preflights.

The subsequent [integrated qualification](2026-11-19-library-depth-qualification.md)
passes workspace 2,962/six skips, thirty docs, strict checks, consumers, fuzz,
ten exact archives, both original110 model checks and all five RSS ratios.
Twelve/eight original paths exceed 3x in the respective rounds, eight repeating.
The small STL/OBJ first-use gap and parent goal remain active; the bundle
results are not substituted for the complete campaign.
