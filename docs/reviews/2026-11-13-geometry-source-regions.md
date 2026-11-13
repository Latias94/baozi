# Locate actual geometry and source-profile work after responsibility cleanup

The repeated numerical intermediate is a concrete ownership opportunity, but its surrounding
work has very different weights across inputs. Shared1024 spends about 39% of this diagnostic's
import in format geometry production plus Core geometry construction; Unique256 spends about
14.5%. Neither percentage is a removable-time estimate. Source-profile population and retained
profile construction are measured separately rather than credited to numerical staging.

Accepted source is `6699294`, whose [full ordinary qualification](2026-11-13-repeated-responsibilities-audit.md)
retains 52 / 53 paths above 1.2 times Assimp, with 51 repeated. All five process RSS cases pass
the existing memory criterion. This diagnostic does not replace those ordinary measurements.

## Method

An isolated overlay instruments four existing disjoint regions:

| Region | Exact original work enclosed |
| --- | --- |
| Format geometry | `normalize_document` calls `build_geometry_storage`, including numerical conversion/bounds, actual staging, metadata/descriptors, work/control and storage admission. |
| Format source profile | `SelectedSourceProfile::from_document`, the actual normalized-object move and `source_profile::associate`. It excludes the preceding buffer teardown and geometry production. |
| Core geometry | `GeometryConstruction::measure`, remaining-limit computation and actual `retain_geometry`. It includes final independent fields, checked writes and necessary topology/descriptor construction. |
| Core profile | `ProfileConstruction::measure`, remaining-limit computation and actual `retain_profile`. The preceding owner-layout calculation is outside this region. |

One fixed four-element thread-local array receives completed spans. The elapsed value is read
before writing the array. There is no per-item clock, omitted service, source-prewarming or
printing inside these regions. The comparison caller emits the array in JSON after the original
endpoint clocks. There is no explicit diagnostic priming or empty-clock subtraction. Added
calls, clock reads and linked layout affect cold execution; particularly small spans are locating
evidence, not ordinary gains.

Five inputs use 20 retained fresh children after three excluded warmups, twice with reversed
input order. All 230 imports pass the original analytic geometry and precision validator. The
same absolute isolated source path, Rust 1.95 / O3 / ThinLTO / one codegen unit / System allocator /
unwind remain. Binary SHA-256 is `d0c022f9bbb5fdbeb1a3416660f08ff11967b20ec3c31899bd531fb49b15f3f6`.
The build restores all 1666 original isolated inputs; main production source is unchanged.

## Actual values

[All ten summaries](2026-11-13-geometry-source-regions.csv) retain medians, IQRs and within-child
fractions. Times below are microseconds, round one / round two. The two format regions do not
run on STL and correctly report zero; the Core regions still measure its real construction.

| Input | Public import | Format geometry | Format source profile | Core geometry | Core profile |
| --- | ---: | ---: | ---: | ---: | ---: |
| GLB1 | 158.688 / 152.250 | 5.396 / 5.438 | 3.249 / 3.271 | 5.104 / 4.917 | 6.146 / 5.750 |
| GLB32 | 247.438 / 268.500 | 20.959 / 21.937 | 8.396 / 9.042 | 30.375 / 31.229 | 17.041 / 17.542 |
| STL1 | 67.333 / 68.646 | 0 / 0 | 0 / 0 | 4.188 / 4.229 | 4.417 / 4.646 |
| Shared1024 | 3134.688 / 3152.020 | 471.250 / 479.000 | 141.833 / 142.563 | 756.750 / 765.167 | 379.938 / 376.104 |
| Unique256 | 2194.042 / 2191.500 | 125.979 / 125.062 | 108.604 / 107.521 | 189.021 / 188.020 | 214.230 / 214.146 |

Fractions are calculated from each retained child's actual disjoint spans and public interval,
then summarized. They are not formed by dividing or subtracting independently summarized medians.

| Input | Both geometry regions, % | Both profile regions, % |
| --- | ---: | ---: |
| GLB1 | 6.700 / 6.793 | 5.962 / 5.913 |
| GLB32 | 20.830 / 20.556 | 10.119 / 9.929 |
| STL1 | 6.124 / 6.322 | 6.233 / 6.596 |
| Shared1024 | 39.018 / 39.538 | 16.799 / 16.253 |
| Unique256 | 14.615 / 14.470 | 14.776 / 14.709 |

## Consequences for the next cut

The [consumer audit](2026-11-13-repeated-responsibilities-audit.md#larger-next-ownership-cut)
establishes a real repeated data path: selected base numbers enter glTF-owned F32/U32 pools;
their sole production consumer presents slices to Core; Core copies them into final checked
fields. Source-profile readers, node mapping, influences and morph input do not need the
completed base numerical pools. Assimp extracts Accessor data directly into actual `aiMesh`
arrays, which is the relevant mature construction pattern.

A direct destination could remove those staging allocations, appends and replay copies. It must
still decode source encodings, qualify stored/decoded bounds and directions, build actual final
fields and topology, enforce real budgets, poll control and preserve detailed format errors.
The complete 471-us format region and 757-us Core region contain those necessary responsibilities;
they cannot both be deleted. There is no extra final finite-only sweep to switch off.

Shared1024 justifies examining a complete base-geometry destination interface. Unique256's much
smaller geometry share establishes its limited reach on that input. GLB32 also has substantial
cost outside these four regions. STL1's roughly four-us geometry region cannot explain its
ordinary 82 / 85-us versus 17 / 15-us Assimp gap. Do not revive rejected empty-domain, inline
payload or generic factory-sharing treatments from these mixed spans, and do not infer missing
async or worker threads from them.

Before implementation, resolve the source lifetime, one-operation loan and source-error mapping
at the existing construction input. The input shape is untrusted; checked destinations retain
real capacity/finiteness/cardinality and short/long emission checks. Preserve descriptors and
independent final owners, with no old/new glTF numerical fallback, payload interning, success
certificate or generic producer registry. Keep the existing borrowed-slice interface only for
real formats/consumers that still supply slices, through the same final checked writer.

Local `geometry-source-regions-{build-manifest,source-inputs,receipt}.json`, the overlay/build/
collector and 230 raw stdout/stderr pairs under `target/review/format-depth-execution/` retain
the full diagnostic. No optimization, ordinary improvement or completed 1.2-times goal is
claimed by this capture.
