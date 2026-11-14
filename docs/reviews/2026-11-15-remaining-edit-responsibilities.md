# Bound the remaining small-edit hypotheses before another rewrite

Current-source analysis finds repeated source interpretation and complete geometry descriptor
reconstruction, but the new locating measurements do **not** make either one the principal cause
of the small ordinary OBJ Prepare gap. Core's additional selection preflight takes about one
microsecond in the diagnostic; geometry planning takes less than one. Do not select a broad
source-binding interface rewrite as a demonstrated repair of the ordinary 41-us endpoint.

The [invocation-local storage change](2026-11-15-invocation-local-storage.md) is implemented,
qualified and committed as `a76a07ff31e7d05e11c566d602ec7e0ef837ac7c`. Its original comparison
remains the shipping measurement: OBJ1 memory Prepare 42.396 / 41.104 us versus Assimp
5.333 / 5.0625 us; STL1 memory Import 84.771 / 77.188 us versus 14.729 / 17.021 us.
This follow-up changes no production code and claims no new ordinary speedup.

## Source questions and Assimp comparison

Three bounded source analyses inspect the real consumers and current owning code:

- OBJ Prepare already shares node, spatial, appearance, deformation, animation, geometry
  directory and unchanged numerical payload owners. Its clock contains no OBJ parsing.
  Postprocess binds attributes for its kernel; Core interprets the target/dependencies again,
  then plans the destination mapping and writes the new flat primitive/attribute descriptor
  domain. Destination mapping is different work from source binding.
- Binary STL already decodes through a bounded typed chunk into the final checked numerical
  pool. There is no whole raw/decoded temporary numerical array to remove. Fresh construction
  still visits all domain owners, including empty deformation and animation. Profile and the
  default material are real STL output, not absent domains.
- A mutable-source edit with prepared output and one final commit is structurally possible.
  Public Scene is not Clone, and detached preparation reports retain facts/remaps rather than
  Scene or numerical owners. Nevertheless, inserting a Normal into the current flat attribute
  vector can shift a large suffix and update many primitive ranges. Moving those loops after
  consuming completion would lose their bounded cancellation and truthful work completion.

Assimp 6.0.6 prepares normals by modifying the existing `aiMesh::mNormals`; its dispatcher does
not produce Baozi's immutable destination descriptors, generation-bound reports or
failure-preserving candidate. Its STL importer allocates its actual mesh arrays directly and
represents absent arrays with null pointers. These are useful ownership/layout precedents.
They do not prove that every Baozi semantic or resource obligation is unnecessary.

An important negative result predates these analyses: the complete
[optional empty-domain representation](2026-11-13-empty-domains.md) already removed two shared
headers and their construction work without a repeated ordinary timing gain. The
[text/stack intervention](2026-11-14-current-small-import-causes.md) also found much greater
first-use sensitivity to executable pages than to stack pretouch. Neither rejected empty-domain
work nor a stack-pretouch experiment is selected again here.

## Current Import locating observation

An isolated copy of the exact current source adds eleven coarse inclusive clocks. It runs four
original cases, each with 23 fresh children, three excluded children and three new complete
imports per child. All 276 maintained analytic and precision checks pass. The original
consumer's setup, preloaded bytes, endpoint, observation and destruction boundaries remain.
The driver prints two repeated-call summaries before the retained first-call summary; the
collector explicitly maps printed order `[1, 2, 0]` to actual call order. It does not infer the
first call from the first output line.

This is one diagnostic round. Values below are medians in microseconds. Inclusive parents
contain their children and must not be summed or subtracted as independent stage prices.

| STL1 responsibility | First complete call | Third complete call |
| --- | ---: | ---: |
| Original Import endpoint | 84.4170 | 16.2500 |
| Direct session, inclusive | 77.4580 | 15.3750 |
| Primary binding | 5.3330 | 1.0415 |
| Detection | 10.6040 | 2.4795 |
| Selected parser, inclusive | 55.2500 | 9.8750 |
| Actual materialization, inclusive | 43.8540 | 8.4165 |
| Construction head, inclusive | 14.4585 | 2.2290 |
| Construction tail, inclusive | 13.8120 | 4.0630 |
| Report/Scene finish | 2.3330 | 0.9795 |

STL1024 first materialization is 56.4795 us, versus 21.8535 us on its third complete call;
its first/third Import endpoints are 93.2500 / 30.4790 us. The fixed first-use difference is
distributed, and geometry still has real data-dependent work. Subsequent calls preserve all
resource and ownership duties; their lower times are not qualification results or a prewarming
proposal. This observation does not separately identify code residency, allocator, cache or
prediction effects on the current executable.

The [144-row export](2026-11-15-current-committed-import-attribution.csv) retains all four
cases, three call positions and IQRs. Diagnostic executable SHA-256 is
`d35c98d2b48f02b796488d69bd2267a05e397907af08ae31f05d675073f10aa8`.

An independent inspection of the unchanged ordinary release instructions records individual
materialize stack frames of 3,696 or 3,744 bytes, a 3,312-byte head frame and a 5,136-byte tail
frame. These are emitted frame sizes, not an aggregate high-water mark, page-fault count or
time estimate. Rust move syntax alone remains insufficient evidence of a costly physical copy.

## Separate source binding, planning and actual destination work

A second isolated executable keeps the same complete consumer and adds locating clocks around
Postprocess attribute binding, Core selection preflight, geometry planning/count mapping,
geometry destination writing, profile retention and normal generation. It measures OBJ1,
OBJ1024 and the existing 32/256 named-mesh missing-normal controls. Two rounds reverse case
order; each retains 20 children after three excluded children and observes three new complete
calls per child. All **552 complete analytic/precision validations pass**. No build, test,
sampler or analysis worker overlaps retained collection.

First-call medians, in microseconds:

| Responsibility | OBJ1 R1 / R2 | Named256 R1 / R2 |
| --- | ---: | ---: |
| Postprocess source binding | 0.1250 / 0.1250 | 7.8135 / 7.4560 |
| Core selection preflight | 1.0000 / 1.0415 | 12.9790 / 12.1875 |
| Geometry plan, inclusive | 0.7080 / 0.7290 | 16.0205 / 15.2085 |
| Count/mapping within that plan | 0.3960 / 0.4380 | 9.4170 / 8.9585 |
| Geometry destination, including new numerical writes | 3.0000 / 3.1665 | 37.5830 / 36.7080 |
| Profile retention | 0.0625 / 0.0625 | 0.0830 / 0.0830 |
| Normal generation, including its staging | 4.4170 / 4.4375 | 43.1055 / 41.6450 |
| Original Prepare endpoint in this diagnostic | 27.3960 / 28.4580 | 181.0420 / 176.9375 |

The [480-row export](2026-11-15-selected-responsibility-attribution.csv) includes every call
position and IQR, including the large small-case dispersion. For example OBJ1 first-endpoint
IQRs are 14.5935 / 13.5310 us. Geometry planning contains the count/mapping row. Geometry
destination contains checked generated-value construction as well as descriptor writing; it
is not a price for removable unchanged rows. These per-stage medians do not form an exclusive
sum and do not predict savings from a rewrite.

OBJ1024 normal generation is 39.7090 / 40.6040 us on its first call and 34.5620 / 33.5415 us
on its third. Its geometry destination is roughly three microseconds on the first call,
similar to OBJ1, because both have one primitive. Named256 instead contains 256 normal
requests and 256 changed primitive descriptors. This establishes different scaling duties,
not an experiment holding normal work fixed while adding unchanged descriptors.

The diagnostic's 27–28-us OBJ1 endpoint is not a measured improvement over the ordinary
41-us executable. Instrumentation changes compilation and linked layout. No source treatment
is selected from that cross-executable subtraction. Diagnostic SHA-256 is
`4ef1a920d8059ac9cd6af60b9b34cc7d7fdb62836c2a23816afaffe7f095205a`.

## Decision

Repeated source interpretation is real, but its measured small-case envelope is too small to
explain the outstanding ordinary gap. A whole descriptor reconstruction is also real, and
becomes material for many changed primitives; the present measurement does not price a
replacement representation or isolate unchanged-row cost. No large source-binding interface,
new persistent overlay or optional empty-domain implementation follows from these numbers.

The source-owned in-place proposal remains unimplemented. Full new backing must be admitted
when old and new allocations coexist; current fields couple two Vec capacities to one
attribution. Merely adding mutable access would not fix that ownership boundary. More
decisively, a general large descriptor application after terminal completion cannot silently
give up bounded cancellation or record completed work before it executes. A large undo log,
detached certificate or second production route is not an acceptable substitute.

A narrower changed-domain result could retain all fallible Geometry/Profile construction and
use a constant-size final replacement, leaving unchanged Scene owners in the original root.
That removes unnecessary sharing/root reconstruction, but has no established ordinary
latency benefit and does not eliminate the measured geometry work. It is a candidate to price
as one complete ownership change, not a reason to rush another wrapper patch or claim that
all 41 microseconds have been explained.

The confirmed causes and repairs remain in the
[performance-cause report](2026-11-14-performance-causes.md). The current residual is still a
distributed first-use execution cost plus actual domain construction and numerical work.
Its complete causal partition is unfinished. Neither a Rust/C++ language limit nor a missing
thread/async mechanism follows from these single small synchronous memory requests.

The subsequent [same-program cross-format observation](2026-11-15-cross-format-first-use.md)
narrows that question: a complete prior OBJ/PLY/glTF import reduces the next new STL1 import
from roughly 67/71 us to 30–32 us in its diagnostic, with common head/tail most affected.
All 1,748 checks pass. This locates shared first-use state, without isolating code, allocator
or cache shares or changing the shipping endpoint. The common head/tail already have one
concrete linked entry each; another format-sharing abstraction is not selected by the result.

Machine-local `current-committed-import-attribution-*`, `selected-responsibility-attribution-*`
and `invocation-local-native-{symbols,assembly}.txt` preserve exact overlays, compiler builds,
observations, summaries and emitted instructions under `target/review/format-depth-execution/`.
The three bounded source memos live under `.git/baozi-review/format-depth-execution/` and are
not shipping review receipts. All 942 verification-input hashes and 606 ordinary release-input
hashes still match `a76a07f`. The original two 110-path measurements and five RSS results remain
current; the four repeated timing breaches keep the active goal open.
