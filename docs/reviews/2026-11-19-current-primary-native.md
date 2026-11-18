# Locate the current small Import and Prepare differences

The current ordinary source remains `11b1c976`, executable
`2bed7b760d03d2d93606878c7401aa8ac66fcf1572a1a07571e122ce6184b024`.
Its [complete comparison](2026-11-19-direct-spatial-fields.md) still records
OBJ1 memory Prepare at 28.166/28.292 us versus Assimp 4.979/4.708 us, and
STL1 memory Import at 58.229/66.709 us versus 14.063/15.584 us. This follow-up
collects diagnostic attribution on those actual original endpoints before
selecting another implementation. No source or timing endpoint changes.

## Four actual recordings

Run one Processor Trace capture for each Baozi/Assimp and Import/Prepare
combination, using the saved ordinary binaries and exact original STL/OBJ
inputs. All four recording commands and target processes exit zero.
Every original model/precision oracle passes. Actual image UUIDs and
function-start address ranges qualify endpoint rows, including split
intervals; each selected self row is counted once. No endpoint has a trace
gap. All task agents and toolchains are closed before recording.

The Assimp control is 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, executable
`f56e9b791d2a16121d221c1d75e7df7a2f0d3bc895afa65f5fd7166eda180d71`.
All 602 current Baozi runtime inputs still match the qualified source.
No capture is eligible as ordinary timing: the profiler substantially
perturbs its recorded worker duration.

| Original endpoint / engine | Instructions | Main-image self | Distinct main text fault pages | Qualified memcpy descendants |
| --- | ---: | ---: | ---: | ---: |
| STL1 Import / Baozi | 84,736 | 56,447 | 39 | 11,344 |
| STL1 Import / Assimp | 85,444 | 12,851 | 3 | 379 |
| OBJ1 Prepare / Baozi | 28,480 | 16,269 | 20 | 3,593 |
| OBJ1 Prepare / Assimp | 7,790 | 3,746 | 2 | 33 |

External-call attribution uses the first actual main-image parent PC,
its ARM64 direct-branch target and the original Mach-O indirect symbol table.
Unresolved external parents remain explicit. The memcpy column counts
qualified descendant instructions, not copied bytes, dynamic call count or
removable microseconds. The code-page count is observed footprint, not
elapsed time per fault.

The named main-text map covers 55,733/11,651 Import instructions and
15,921/3,638 Prepare instructions for Baozi/Assimp, respectively. Main-image
self outside that function-start map remains unassigned:
714/1,200 Import and 348/108 Prepare. No claim assigns all instructions to
named source functions.

## Prepare: the numerical kernel is not the observed instruction excess

The inclusive `normals::input::generate` subtree uses 3,802 instructions.
Assimp's `GenVertexNormalsProcess::GenMeshVertexNormals` subtree uses 4,343.
These are independently observed subtree memberships; neither is a pure
floating-point operation count. Nonetheless the measured Baozi generation
subtree is smaller while its complete endpoint is much larger. Replacing
normal mathematics is not supported as the first repair by these traces.

Outside that subtree, Baozi's complete preparation enters discovery,
same-operation startup, scratch capture, selected-field qualification,
destination storage and reversible publication. Native self counts locate
`execute_prepared` at 1,355, `materialize_geometry` at 1,265 and action
`begin_action` at 1,170. Their inclusive intervals overlap and must not be
added to form a cost. Qualified external rows include allocation, free,
mutex and result transport. No stack width or memcpy PC independently
identifies a source type whose complete owner can be removed.

A bounded source audit follows the actual three-vertex, one-face, no-normal
OBJ from discovery through kernel and selected-field construction. Position
and indices are borrowed. At three corners, grouping scratch, sorting and
direct eligibility do not execute; F32 skips the wide-magnitude pass. The
first discovered primitive's binding is already reused. Generated normals
remain metered mutable scratch until the checked immutable output is built.

Repeated Core schema inspection and the final generated-buffer copy are
real. The audit admits no complete local deletion: simply interleaving the
selection-wide qualifier with local mapping changes first-error order;
transferring the mutable generated allocation requires an actual storage
classification/root transfer and finite-value seal that neither current
owner supplies. Retaining a borrow longer prevents scratch retirement,
and allocating final output during generation changes capacity-vs-kernel
failure order. These are specific unclosed ownership duties, not proof that
the overall architecture is optimal.

Pinned Assimp's normal process also uses temporary normal arrays and a
spatial sort. Its position-proximity/unit-face averaging differs from
Baozi's source-identity/group area weighting and numerical rejection
contract. Its source is a mature responsibility reference, not evidence
that substituting its algorithm preserves Baozi's admitted task.

## Import: current evidence still separates count from footprint

The current total instruction counts are close, while Baozi uses more
main-image instructions and distinct code pages. Qualified memcpy descendants
and operation administration remain substantial observed work. This is
consistent with the earlier first-use footprint finding; it does not prove
the full elapsed difference or assign a removable budget to a phase.

The current leading named self rows include session completion 2,156,
materialization closure 2,047, polling 2,016 and limits/startup 1,993. The
STL parser's own named row is 1,204. These rows do not imply the parser is
free: its subtree includes Core construction. No evidence here supports a
missing-thread or async explanation.

## Decision and provenance

Do not replace normal math or repeat retired layout, PGO, empty-domain,
Box-root, source-error factoring or control-erasure experiments on the
basis of these counts. No new production treatment is selected by this
bounded investigation. The next accepted change needs a complete actual
ownership/execution cut and an ordinary before/after comparison; another
partial loop rewrite does not follow from a large endpoint ratio alone.

Local immutable receipts use prefix
`target/review/format-depth-execution/current-primary-endpoints-20261119-`:
`native-receipt.json`, `native-summary.json`, per-engine/stage `functions.json`,
`external-call-attribution.json` and `verified.json`. The source audit is
`.git/baozi-review/format-depth-execution/current-normal-preparation-cut-20261119.md`,
read in full with its agent closed. The four captures and both analyzers
are terminal. There is no new ordinary110/RSS/package campaign because the
production source is unchanged. U9 and the original goal remain active.
