# Measure the surviving GLB geometry descriptor bridge before rewriting it

The remaining normalized-to-authoring geometry bridge takes **7.667/7.729 us** on GLB32 in
two diagnostic rounds. Its enclosing complete Imports take 277.5835/289.6875 us in that same
instrumented executable. This locates a small part of those calls, rather than explaining the
principal remaining Import cost. Do not begin another descriptor representation or pooling
rewrite from the number of its loops alone.

The [source audit](2026-11-16-host-local-work-ownership-audit.md) asks this one question after
finding no new complete glTF representation deletion. The interval starts immediately before
`let mut logical_meshes` in `parser/normalized.rs` and ends immediately before
`let mut skin_authoring`. It includes counting/reservation, mesh/primitive/attribute descriptor
lowering, Attribute source-ID lookup, and copying instance descriptors. It excludes JSON,
selected preflight, actual numerical storage, other-domain adapters, source inventory/association
and Core submission. GLB32 has 32 primitives and 96 attributes; GLB1 is the original small control.

Only a private source copy adds one timer and two atomic observations, with four changed files:
the glTF library/normalized adapter, facade export and existing comparison caller. It retains
the original public memory Import clock, actual formats, limits, callbacks, source/precision,
normal policy and analytical validators. The caller reads the observations after that clock.
There are no per-row clocks, new workloads, warming or disabled services. These diagnostics
are ineligible for the ordinary performance goal.

| Endpoint | Round | Bridge median us | Bridge IQR us | Enclosing Import median us |
| --- | ---: | ---: | ---: | ---: |
| GLB1 | 1 | 1.458 | 0.45825 | 155.5625 |
| GLB1 | 2 | 2.104 | 0.64550 | 203.8335 |
| GLB32 | 1 | 7.667 | 0.85400 | 277.5835 |
| GLB32 | 2 | 7.729 | 0.75050 | 289.6875 |

Two rounds reverse case order, excluding three and retaining twenty fresh children for each
case/round. All **92 complete calls and two ordinary controls** pass the original validators;
every non-time output equals its plain control. The interval fires exactly once and is no larger
than its actual containing Import in every child. Residuals are calculated per child before
aggregation. The [12-row export](2026-11-16-gltf-descriptor-bridge-spans.csv) retains median/IQR
values for the interval, enclosing endpoint and remaining interval.

The program changes compilation/layout and observation context. Do not subtract its 7.7 us
from ordinary 325/338-us Imports, splice independent medians or interpret deleting this interval
as a measured saving. Its inclusive duration bounds only its direct execution in these named
calls, before any replacement cost. It does not price whole-program compiler/first-use effects
of a future representation change.

Production source is the qualified compact-result `850527be`, ordinary SHA-256
`8a4790b8ff2ae1d18409c7e2ce6251a9e9e04356cf9c39d634fe7089c0fbaffb`.
The successful private v2 executable is
`6adbc952dafe61d0294e569276adba74eed295650d103b1a56cdbe0ffe34c9ca`.
The first private build incorrectly gates its diagnostic facade export with `gltf` instead of
the existing `format-gltf` feature and fails E0425. Retain its failed source/manifest/log; v2
corrects that spelling in a separate private directory. No production source or lock changes.

All agents are closed before collection; no build, test or sampler overlaps it. Original/private
source and binary identities remain exact afterward. Machine-local
`gltf-descriptor-span-20261116[-v2]-*` retains build and complete child receipts. This finding
selects no descriptor rewrite and claims no new ordinary gain. The separate host-local work
ownership plan removes a demonstrated duplicate responsibility; it has no measured latency yet.
