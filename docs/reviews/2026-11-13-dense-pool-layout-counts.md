# Actual dense finite-pool allocation populations and retained layout

The concrete dense-only inline/heap representation fits within the existing payload budget on this target: both actual baseline and candidate data declarations are **80 bytes / alignment 8**, and the real Operation retained-header calculation returns **136 bytes** for each. The candidate capacity is **14 F32 / 7 F64 scalars**, derived from the existing three-Vec sparse arm after accounting for the nested tag and length. Sparse pools remain Vec-backed. No storage capacity was selected from a benchmark's geometry.

This is a locating diagnostic, not a production implementation or performance gain. The five successful public import checks establish actual baseline finite-pool allocation populations and capacities. They do not execute an inline writer or measure removed allocator requests. In these inspected fresh-import paths, the recorded allocation call sites are the actual dense F32/F64 constructors; no sparse/default pool appears.

| Input | Actual finite pools | Nonempty pools fitting dense budget | Their used bytes | Their actual Vec capacity bytes |
| --- | ---: | ---: | ---: | ---: |
| obj-grid-128 | 3 | 0 | 0 | 0 |
| gltf-shared-32 | 96 | 96 | 3072 | 3072 |
| stl-repeated-1 | 2 | 2 | 48 | 48 |
| ply-f64-neighbors | 1 | 0 | 0 | 0 |
| gltf-dependency-shared-1024 | 3072 | 3072 | 98304 | 98304 |

[Every observed histogram bucket](2026-11-13-dense-pool-layout-counts.csv) retains scalar width, logical planned length, actual Vec capacity, instrumented caller line and count. GLB32 has 64 nine-scalar and 32 six-scalar F32 pools; Shared1024 has 2,048 nine-scalar and 1,024 six-scalar pools. STL1 has nine and three scalars. Grid128 has three large F32 pools of 49,923, 294,912 and 196,608 scalars and would retain heap storage. The F64 precision input has nine scalars, above this candidate's seven-scalar bound, and also keeps heap storage. Used bytes and capacity bytes happen to match in these observations; they are distinct accounting quantities.

## Method and limits

Accepted runtime is `794eeabc74eabfcd59ea84c0948943496d5a915c`; documentation HEAD is `9d7a866a565431f7987ed2e32ecb8d46b072f3e3`. A three-file diagnostic overlay is built in the existing isolated same-path source, then all 1,666 original isolated inputs are restored by the builder's checked finalizer. The live working tree is untouched. Diagnostic executable SHA-256 is `943211be91b791a6e50da24226ae8192337c1c4093508c8980d1a34a462a3782`.

The finite pool records scalar width, plan length, actual returned Vec capacity and caller line into one aggregate histogram. Geometry completion prints the histogram and actual baseline/candidate size/alignment. A temporary Operation-only diagnostic accessor calls the original private `SharedRetainedStorage::header_bytes` calculation and returns its scalar result; no header formula is copied into a script. The candidate data declaration keeps the original sparse pools and changes only the Dense members to the hypothetical wrapper. An initial diagnostic build failed because a temporary public method exposed a private error type; its red logs remain, and the accessor was repaired to return u64 after the original calculation. This was confined to the isolated overlay.

All five children pass the existing analytic geometry and original-precision checks, reused directly from `scripts/run_asset_profile.py`. There are no per-field clocks. Instrumentation, its histogram allocations and its enlarged binary invalidate elapsed timing; every recorded result is diagnostic-only. These observations establish neither RSS reduction, allocator size-class cost nor behavior on other compilation targets. The ordinary accepted performance remains the [raw-index qualification](2026-11-13-raw-json-index.md).

The earlier 16-F32/8-F64 nested wrapper increased payload size to 88 bytes. The one bounded repair reserves space for its actual nested tag as well, producing 14/7 and the matching 80-byte payload/136-byte shared header. A new production implementation must recheck those actual types rather than treating standalone copied layouts as an ABI guarantee.

A bounded implementation can now use one shared checked finite-write cursor for the original sparse Vec pool and the new dense wrapper, preserving outer Dense tags and independent field ownership. It must retain logical length separately from genuine heap capacity, admit zero backing for inline values, reconcile only actual heap bytes/allocations, and avoid counting inline used bytes twice in canonical size. Complete-source qualification, original error coordinates, precision, generated vectors, Space correspondence, work/control frontiers and failure cleanup remain. The wrapper adds no spill route or mutable slice escape.

The opportunity is still unknown. Whole-import warmed allocator leaves were roughly 3% on Shared1024, while approximately 20% retained-factory ancestry includes actual semantic writing; neither is removable cold time. Ordinary paired measurements must decide whether fewer allocations and smaller actual backing outweigh initialization/movement and dispatch. Reject the production candidate if it establishes no repeated endpoint gain. Baozi/Assimp <=1.2 remains open.
