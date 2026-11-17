# Current construction costs are distributed across real writers

After the [small terminal region](2026-11-17-current-terminal-cost.md) gives no
basis for a broad output-transport rewrite, locate current Core construction.
Accepted runtime remains `5a153ec6`, normal `9ba20096`, with its
[ordinary complete qualification](2026-11-17-terminal-ownership.md).
The measurements here use a separate diagnostic executable.

## One actual construction body

A private overlay changes only
`canonical_scene/store/construction/node_scene/materialization.rs` in the
existing isolated build source. It adds clocks around six disjoint regions in
the actual `materialize` body and around that body as a whole. The existing
head, geometry source preflight/write, tail, Validate event and relations
execute once with their original inputs. There is no replacement importer,
empty-domain omission, new output slot or changed budget.

Diagnostic SHA-256 is
`bd60e90f2bbb07ec245d678fce0e66b218c69ffab4f775f3e877a357a955fc15`,
5,408,000 bytes. Rust1.95, O3, ThinLTO, one codegen unit, System, unwind and the
absolute isolation path stay unchanged. All 1,011 original isolation inputs
are restored; 1,012 current production input states remain unchanged.

Each case executes 23 complete fresh diagnostic children with the first three
discarded. Four total normal controls run before and after the two cases.
All **46 diagnostic calls and four normal controls** pass the original
analytical, source-width, precision and model oracles. Every non-time stdout
field matches the corresponding normal control exactly.

Clocks exclude transport before the function body's first statement and after
its final statement. Logging follows every measured region but remains inside
the diagnostic whole Import. The body contains extra clock/local-array work.
These limitations prevent using these figures as ordinary latency, predicted
savings or a price for removing an entire semantic responsibility.

## Actual values

Microseconds, twenty retained children per case; each cell is median / IQR:

| Materialize region | STL1 | GLB32 |
| --- | ---: | ---: |
| Setup, work tightening, common input and origin | 0.2500 / 0.17750 | 0.2710 / 0.22975 |
| Common head: spatial, nodes and appearance | 9.3545 / 2.53125 | 9.2915 / 2.42700 |
| Geometry source/shape measurement and remaining limits | 3.4790 / 1.08400 | 5.1040 / 1.18775 |
| Actual geometry retention | 7.4790 / 2.92700 | 35.9580 / 5.16550 |
| Common tail: deformation, animation and profile | 6.3960 / 4.15625 | 10.5000 / 3.27100 |
| Actual Validate delivery and final relations | 2.0005 / 0.74000 | 2.2085 / 0.93800 |
| Materialize body including clock/gap overhead | 29.3955 / 10.70825 | 63.8125 / 12.90675 |
| Whole diagnostic Import, including logging | 64.6875 / 14.28125 | 259.5210 / 43.99975 |

The [two-row export](2026-11-17-current-construction-cost.csv) includes counts,
minima and maxima. Regions are disjoint within each call; medians are not
additive. Do not subtract these values from another diagnostic or the normal
ordinary results.

## What this changes

The current whole relation/Validate region is small beside the measured
construction body. The [current responsibility audit](2026-11-17-current-responsibility-audit.md)
already identifies its remaining unique placement, target, partition and
compatibility duties. This measurement supplies no reason to remove that
whole stage or weaken actual Validate/DraftBuilt cancellation.

Keep shared and format-local work distinct. Head/tail are common construction
regions; they build actual final owners and preserve source associations.
Geometry retention varies with the real input: GLB32 has thirty-two authored
primitives and their descriptors, whereas STL1 has one facet's geometry.
That difference is not evidence of a universal language penalty. The glTF JSON
and typed declarations precede this body; they are outside these regional
prices. Earlier JSON and first-use native observations retain their own source
and executable identities.

The bounded independent head/tail audit is complete and read in full. It finds
**zero complete redundant stages or temporary conversions**. The input groups
borrowed batches; the head already owns final spatial/node/appearance storage,
which the tail moves into final Scene tables. Shape/count constructions do not
hold another numerical model. Node graph scratch uniquely establishes cycles
and depth before final storage; profile owners normalize real source/metadata
references. Assimp's direct final STL ownership is already reflected in this
route. No replacement writer or new ownership framework is selected.

A region's elapsed time does not make its entire implementation redundant.
This bounded finding does not establish irreducibility or performance
equivalence. No runtime change or ordinary speedup is claimed by this locating
measurement. The parent goal remains active and unmet.

Machine-local `construction-span-20261117-*` retains the exact one-file patch,
diagnostic build/input/restoration receipts and all original outputs.
The completed source audit is
`.git/baozi-review/format-depth-execution/current-common-construction-necessity-20261117.md`;
its agent is closed before further compilation or collection.
