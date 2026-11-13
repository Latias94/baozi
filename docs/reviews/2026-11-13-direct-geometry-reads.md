# Read immutable geometry without construction-row projections

Public geometry readers now borrow the final typed mesh, primitive and instance rows directly.
They construct the existing eager `AttributeRef` once from its final stored descriptor and
payload, instead of first creating a construction semantic row and then converting it into
the public view. This is a common Core change. It adds no format branch or format-specific
reader, and requires no public API or consumer change.

## Concrete unnecessary work

The qualified reference is runtime `409802d`, ordinary binary SHA-256
`ad3bfd1ff68736ea66af018cd569b749002a052fa3ab7461d9a65aeddfe0d5e2`.
Its actual `DrawReader::new` calls `PrimitiveRef::read` twice, then
`NodeSceneGeometryTables::attribute_at` and `AttributeRef::from_semantic`. These calls survive
in the linked executable; the intermediate representation is not entirely optimized away.

That construction projection prepares leaf cursors, scalar kind, sparse/presence counts and
checked serialization totals, even though the public reader needs typed borrowed slices. It
also resolves a mesh name during range-only access and topology streams during descriptor-only
primitive access. The final public adapter then translates semantic, tangent and payload variants
again. Those complete projections still serve the real semantic snapshot cursor, so that cursor
and its checks remain. They do not belong on every immutable geometry read.

The replacement directly borrows the same sealed storage. Custom/tangent names and payloads come
from the same receiver Scene; metadata uses its current generation and global row. Primitive IDs
retain their local ordinal within their mesh. Stored canonical node indices still exclude the
synthetic root when converted to public node indices. All external generation, owner and range
checks remain at the original lookup boundaries.

`AttributeRef` retains its existing eager fields, derived traits and public `const` accessors.
Its element lookup, dense slicing and sparse search are unchanged. The eight dense/sparse scalar
variants preserve original F32/F64/U32/I32 slices, sparse logical count and exact explicit/default
presence. Material assignment, authored emptiness, custom names and versioned tangent declarations
retain their meaning. No new cache, proof token, registry, owner clone, unsafe access, virtual
scalar dispatch or per-element descriptor reconstruction appears. The compiler-confirmed unused
geometry leaf `into_slice` method is deleted; actual snapshot traversal remains.

Assimp 6.0.6's [mesh fields and accessors](../../repo-ref/assimp/include/assimp/mesh.h) expose final
data directly. That separation informs this cut. Baozi keeps its richer domain, sparse, precision
and authored-presence semantics rather than adopting Assimp's mutable representation or its
zero-vertex presence rules. The earlier rejected sealed-constructor experiment changed only the
table-view entry point; this change removes the intermediate public-row path itself.

The candidate binary is
`6826c13d835c99003ffb04c19d5d7f98c5a26893d450ced1708e572438ff3d9e`.
Its actual draw-reader body has no construction-geometry or `PrimitiveRef::read` calls and calls
the direct attribute adapter instead. Mach-O text changes from 4,400,084 to 4,398,176 bytes.
The draw-reader's next-symbol span changes from 1,644 to 1,520 bytes, including alignment. These
figures establish the linked change, not an independent estimate of elapsed savings.

## Ordinary two-round comparison

Both variants use the same main source path, Rust 1.95, O3, ThinLTO, one codegen unit, System
allocation and unwind. No instrumentation, imported-scene priming, work omission or clock change
is introduced. Each complete 14-case/110-path report retains 20 fresh children per engine and
lane after three excluded warmups. Round one runs reference then candidate; round two reverses
them. The pinned Assimp 6.0.6 controls retain their separate F64 PLY build. All original semantic
and precision observations pass. No Cargo, tests, sampling or second collector overlaps collection.

The [220 paired observations](2026-11-13-direct-geometry-reads-lanes.csv) retain both variants'
exact medians, IQRs and contemporary Assimp values. Two paths improve beyond both endpoint IQRs
in both rounds; zero paths satisfy the corresponding repeated-regression rule. Values below are
microseconds, round one / round two:

| Input / endpoint | Reference Baozi | Direct reads | Candidate IQR | Contemporary Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: |
| GLB32 extract, memory | 14.208 / 14.146 | 11.355 / 11.667 | 1.302 / 1.323 | 5.771 / 5.958 | 1.968 / 1.958 |
| GLB32 extract, file | 14.104 / 13.646 | 11.542 / 11.730 | 0.980 / 0.657 | 6.271 / 6.354 | 1.840 / 1.846 |
| GLB1 extract, memory | 3.917 / 3.771 | 4.688 / 4.125 | 1.385 / 0.969 | 0.729 / 0.688 | 6.430 / 6.000 |
| STL1 extract, memory | 3.646 / 3.542 | 3.646 / 3.667 | 1.344 / 1.490 | 0.417 / 0.500 | 8.742 / 7.333 |
| OBJ1 prepare, memory | 53.626 / 46.897 | 49.876 / 48.792 | 6.188 / 15.135 | 5.542 / 5.042 | 9.000 / 9.677 |
| STL1 import, memory | 97.521 / 93.771 | 89.854 / 91.959 | 34.845 / 43.958 | 15.146 / 14.896 | 5.933 / 6.173 |
| STL1024 import, memory | 127.229 / 146.584 | 132.521 / 137.042 | 39.292 / 37.834 | 36.605 / 38.479 | 3.620 / 3.561 |
| OBJ16384 import, memory | 2,626.542 / 2,378.042 | 2,598.062 / 2,413.084 | 120.334 / 81.593 | 2,491.500 / 2,410.125 | 1.043 / 1.001 |
| Grid128 import, memory | 11,178.709 / 10,928.292 | 11,221.479 / 11,311.355 | 227.469 / 442.615 | 7,528.042 / 7,649.854 | 1.491 / 1.479 |

GLB32 memory extraction decreases by 20.084% / 17.525%, and file extraction by
18.169% / 14.044%. This shape has 32 draws and 64 placements, repeating both field binding and
instance traversal; the common reader cut therefore has a measurable consumer. The comparison
does not assign the entire gain to one getter. No format-specific optimization is inferred from the case
name. The import rows and small extractors do not establish comparable gains. GLB1's nominal
increases, 0.771 / 0.354 us, remain within candidate dispersion; zero repeated regressions is not
a claim that every individual median improves.

Reference ratios above 1.2 are 52 / 52 and above 3 are 18 / 18 in this paired collection.
Candidate ratios above 1.2 are 47 / 48, with 43 repeated paths; above 3 are 17 / 17, all repeated.
Crossing a ratio threshold is not a separate causal speedup claim: only the two paths above
satisfy the paired improvement rule. Small extraction, changed OBJ preparation and STL import
still require attribution. Neither the historical timing ceiling nor the 1.2 aspiration is met.

Five separate whole-child Darwin pipeline/memory observations use three fresh children per
engine and zero warmups. They include the existing setup, output and destruction work; they
are not allocation-only measurements or a paired memory-speedup claim:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,203,776 | 26,853,376 | 0.6034 |
| Grid128 | 25,296,896 | 38,043,648 | 0.6649 |
| GLB32 | 5,259,264 | 3,047,424 | 1.7258 |
| PLY F64 neighbors | 4,128,768 | 4,456,448 | 0.9265 |
| STL1024 | 4,390,912 | 2,818,048 | 1.5581 |

## Correctness and evidence boundary

The first implementation omitted the synthetic-root offset in `MeshInstanceRef::node`. The
existing Core/Postprocess suite returned 1,029 passes and 19 failures; no test was changed.
Restoring the original checked subtraction fixes the node identity, transform and metadata
coordinate. The original static review retains its one P1 finding; a separate corrected-source
closure records zero remaining P1/P2. The actual red logs and both receipts remain intact.

Corrected-source Core/Postprocess tests pass 1,048 with six existing skips. Assets passes 145
with one existing skip. Strict all-target/all-feature Core/Postprocess Clippy, all eleven
relevant doctests including lifetime compile-fail cases, and formatting pass. Final frozen-source
qualification then completes with all eleven serial command groups returning zero:

| Scope | Executed result |
| --- | --- |
| Rust 1.95 workspace, all features | 2,871 passed, six existing skips |
| Rust 1.95 workspace, all targets/features, strict Clippy | Pass |
| Workspace doctests, warnings denied | 29 passed |
| Independent assets consumer | 145 passed, one existing skip |
| Independent Scene consumer, all four formats and external parser | Nine passed |
| Fuzz library and all fuzz binaries | 16 passed; all binaries compile |
| Rust 1.100 workspace libraries, strict Clippy | Pass |
| Rust 1.100 independent Scene consumer | Nine passed |
| Formatting | Pass |
| Offline package archives | Ten archives; all 617 Rust members match current source bytes |
| Archive-based consumers | Twelve feature executions; external format eight and glTF conformance eight passed, one existing exporter skip |

All 610 frozen ordinary-build inputs and 886 qualification Rust inputs/manifests remain
unchanged through their corresponding runs. The archive member count includes packaged test
sources and is distinct from the earlier runtime's exported member count; it is not a growth
or pruning claim. The actual package rehearsal verifies registry identities and archive source
selection before executing consumers. This is local aarch64-apple-darwin evidence; it adds no
other-platform, WASM, native-backend or publication claim.

Machine-local `direct-geometry-reads-*` artifacts under
`target/review/format-depth-execution/` retain both source overlays, frozen input hashes, initial
and corrected checks, ordinary build identity, all four complete timing reports, five RSS cases,
linked inspection and exact numerical exports. The two bounded reviews and correction closure
are in `.git/baozi-review/format-depth-execution/`. Main product source was never instrumented.
The earlier [factory diagnostic](2026-11-13-retained-factory-cost.md) remains a no-change result;
its instrumented times are not mixed into these ordinary comparisons.
