# Render intent from caller IO and resolved field slot installation

`NormalIntent::Render` is available through `process` with any `AssetIo` and
the caller's `Options`. The file convenience entry uses the same lifecycle
with standard space. The mixed Unlit morph and lit strip control loads from
disk and a virtual directory. Both paths return the same indices, positions
and normals. The memory report lists the primary file and its relative
buffer under the virtual directory. The lit morph negative still reports
its original `NormalPolicyFailure` and owns the original import report.
[File and memory regression](../../tools/consumers/render-wgpu/tests/deformation.rs#L463)

Core uses the planned replacement slots when installing a primary field
block. The same selection determines the backing capacity and the moved
metadata owners. Generated Normal precedes the retained primary block's
fields. Generated Tangent follows them. This removes a second semantic
filter and its iterator state. Full production and selection validation
still precede the first retained field admission. Completion, rollback and
the original generated-vector validation retain their existing owners.
[Field installation](../../crates/baozi-core/src/canonical_scene/store/typed_storage/edit/selected/writer.rs)

## Current Assimp comparison

The worker for `36e37bff` uses Rust 1.95.0, O3, ThinLTO, one codegen unit,
System allocation and unwind. Its SHA-256 is
`381031e640ee94eeef691c085a657c8660ecfc347685d1d5b57f637d6fd99b58`.
The two rounds retain 20 fresh observations per engine and path after
three warmups. They use the original 14 cases, 110 paths and original model
and precision checks. Both Assimp 6.0.6 builds use
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Baozi is faster on 71 paths in
each round and within 1.2× on 79 and 78. The same three paths exceed 3×.
Medians are in microseconds, round one / round two.

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 23.9790 / 22.5415 | 5.0415 / 5.0835 | 4.756 / 4.434 |
| OBJ1 memory Prepare | 25.9375 / 24.8330 | 4.9585 / 4.5835 | 5.231 / 5.418 |
| STL1 memory Import | 54.3750 / 52.1250 | 16.6455 / 17.2085 | 3.267 / 3.029 |
| Grid128 memory Pipeline | 10,539.8330 / 10,329.2290 | 8,844.8540 / 8,603.9585 | 1.192 / 1.201 |
| GLB32 memory Import | 267.5000 / 252.8335 | 162.5420 / 158.4795 | 1.646 / 1.595 |
| OBJ16384 memory Extract | 42.0625 / 42.1250 | 172.2915 / 174.9995 | 0.244 / 0.241 |

The 24-path paired comparison against `e6ec52fd` reverses the order in its
second round. No change in either direction exceeds both Baozi IQRs and
one microsecond twice. U9 remains open on per-path timing.
[All 220 medians and IQRs](2026-11-22-render-intent-and-field-slots-lanes.csv)

The five Darwin `/usr/bin/time -l` comparisons use three fresh retained
memory Pipeline children per engine and case. The table gives median bytes.

| Case | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,468,224 | 26,886,144 | 0.464 |
| OBJ Grid128 | 30,015,488 | 38,092,800 | 0.788 |
| GLB32 | 4,800,512 | 3,031,040 | 1.584 |
| F64 PLY neighbors | 3,702,784 | 4,489,216 | 0.825 |
| STL1024 | 3,768,320 | 2,834,432 | 1.329 |

## First-use attribution on the measured worker

Processor Trace captures the original memory STL1 Import and OBJ1 Prepare
workers. Both processes pass their model and precision checks, and the
UUID-qualified endpoint ranges contain no trace gaps.

| Qualified region | Baozi instructions | Main text pages first mapped in the endpoint |
| --- | ---: | ---: |
| STL1 import session | 52,577 | 34 |
| STL1 Scene materialization | 30,010 | |
| STL1 geometry retention | 11,059 | |
| STL1 Profile retention | 5,972 | |
| OBJ1 Prepare | 18,076 | 18 |
| OBJ1 normal-generation subtree | 3,477 | |
| OBJ1 edit materialization | 4,584 | |
| OBJ1 retained field writer | 2,863 | |

Inclusive regions overlap. In the earlier matched Assimp trace, the OBJ1
generator uses 4,343 instructions within a 7,794-instruction Prepare and the
endpoint maps two code pages. STL1 uses 34 code pages on this revision, and
the earlier same-binary intervention reduced the elapsed diagnostic import
by 18–19 microseconds when its identified pages were already resident. The
current trace again locates the expense across materialization and the
surrounding session. Instrumented elapsed values are excluded from the
ordinary comparisons. These figures locate executed work and page activity.
[Earlier Assimp trace](2026-11-21-obj-material-first-use.md#current-small-file-traces)
· [Earlier page intervention](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)

## Verification

The final production sources pass 3,112 workspace tests with six skips,
31 doctests, 178 Assets tests, 52 renderer tests, 10 Scene tests, eight glTF
conformance tests and 16 fuzz library tests. All fuzz binaries check. The
512-cell Assets workflow, strict workspace and consumer Clippy, formatting
and Git diff checks pass. Renderer tests that require an explicit native
adapter account for 31 skips. The updated virtual-directory test passed its
two focused cases after a test-only iterator borrow fix.

The ten archives match their 619 Rust members and their ten READMEs. All
twelve offline installation configurations run successfully. The independent
format and glTF conformance suites each pass eight tests from the archives.
Local receipts use `slot-mapping-and-render-intent-20261122` under
`target/review/format-depth-execution`.
[Previous rendering and morph controls](2026-11-22-coverage-and-morph-evaluation.md)
