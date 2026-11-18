# Retain opened shared primary bytes

Memory-backed primary imports now retain the original immutable `Arc<[u8]>`
instead of reading it through a boxed Cursor into another complete buffer.
This removes real primary capacity and copying. Two reversed sidecar-bundle
rounds do not establish a stable latency gain. Integrated checks, actual
archives and the complete comparison are qualified; the parent timing goal
remains open with nine breaches in each round.

## Common ownership and Assimp reference

`OpenedAsset` stores its real reader or shared immutable bytes. The public
`from_shared_bytes` constructor derives exact length from the actual payload;
`shared_bytes` exposes that allocation only while it is active and unread.
Both real memory providers and an external provider use the same capability.
An already-open object keeps its selected payload even if the mutable
namespace later replaces that path. Ordinary chunk reading still works.

The import session checks the same opened authority/path and retains the
original allocation through detection and parsing. Every invocation admits
its actual PrimaryBytes/TotalAssetBytes, backend cap, open work and one real
retain action. It reports one actual acquisition completion, including an
empty payload. There is no simulated read/EOF work or reservation for a
payload it did not allocate. Selected-format raw caps still constrain the
verified input. Reader snapshots, dependency cache/storage, first causes,
cancellation and final detached Scene storage keep their existing owners.

Assimp 6.0.6, commit `a79ff6bbce54d3e01186a918dc6374ed55317426`, supplies
the responsibility precedent. Its `MemoryIOSystem` retains the caller buffer
separately from opened stream wrappers and delegates sidecars to existing IO.
`MemoryIOStream::Read` still copies bytes. Baozi can retain its existing Arc
without copying the primary; this is not an equivalent Assimp zero-copy API
or an Assimp performance result. The separately advanced reference checkout
was not changed.

## Affected checks

The IO/Import all-feature nextest run passes 525 tests across 26 binaries.
The four formats and facade pass 1,011 tests across 107 binaries. Strict
all-target/all-feature IO/Import Clippy and formatting pass. Eight selected
text-profile tests subsequently pass with the existing Exact/Hint/unknown
reader cases and the shared below/equal/above-cap cases.

Tests check original allocation addresses at detector/parser, both actual
providers and an external provider, identity rejection, request/aggregate/
backend limits, work denial before retention, acquisition observer cancellation
and panic, fresh invocation reuse, empty input and final primary-image
detachment after provider/caller destruction. The bounded static review finds
zero actionable defects; it does not replace executed qualification.

## Separate sidecar-bundle measurements

The public `read_asset` probe uses OBJ, a nested MTL and one encoded image
referenced by both diffuse and opacity bindings. Each invocation verifies
the complete geometry counts, three acquired resources, three physical opens,
one image, two bindings, no diagnostics/loss and detached output after the
original primary is released. Namespace/caller setup precedes the clock;
complete import, finalization and owned report return are inside it.

Compare immutable and mutable production providers with a reader control
over the same payloads in the same executable. The control opens through
the immutable provider and wraps its shared bytes in an ordinary Cursor;
it includes that transparent Arc-reference conversion. It is not the old
implementation and does not isolate pure copy latency. The executable SHA-256
is `c6d9c996ab5d8886899845ca5dd6efdfb436491a44a5972939b0d6e2cb41f68f`.
Each mode/size retains twenty fresh children after three excluded children.
The second round reverses mode order. No agent, build, test, profiler or
other collector competes. Every preflight and retained oracle passes.

Times are microseconds, with inclusive-quartile IQRs in parentheses:

| Faces / primary bytes | Backing | Round 1 median (IQR) | Round 2 median (IQR) |
| --- | --- | ---: | ---: |
| 1 / 97 | Reader control | 102.0415 (26.1770) | 93.5210 (17.5208) |
| 1 / 97 | Immutable shared | 88.4585 (3.9688) | 91.3750 (15.6460) |
| 1 / 97 | Mutable shared | 91.1665 (11.9788) | 91.5630 (9.3743) |
| 16,384 / 229,459 | Reader control | 11,296.4585 (541.2078) | 11,403.6250 (390.9798) |
| 16,384 / 229,459 | Immutable shared | 11,410.1255 (854.6870) | 11,197.6040 (601.4165) |
| 16,384 / 229,459 | Mutable shared | 11,350.7085 (633.7290) | 11,370.9790 (359.9790) |

No difference exceeds both endpoint IQRs; no stable latency improvement or
equivalence is established. The [twelve-row export](2026-11-18-opened-shared-primary-bundle.csv)
includes exact medians, IQRs and observed work ranges.

The actual invocation-owned storage peaks are identical across both rounds
and both shared providers:

| Faces | Reader peak live bytes | Shared peak live bytes | Removed bytes | Peak staging, both |
| --- | ---: | ---: | ---: | ---: |
| 1 | 27,692 | 27,564 | 128 | 27,199 |
| 16,384 | 8,532,867 | 8,270,723 | 262,144 | 8,270,563 |

This is an actual primary-capacity reduction, not whole-process RSS. Existing
dependency snapshots and parser staging remain. Mutable-provider work is
conservatively higher because its namespace may change before open; work
counters are not instruction counts. The ordinary comparison memory endpoint
already uses `read_bytes` and receives no direct acquisition-copy benefit.

## Complete integrated qualification

Current Rust 1.95 all-feature workspace nextest passes 2,956 tests with six
existing skips across 168 binaries, run
`6ce0d8e3-30a2-4533-a1c1-0d06052193c4`. All 29 doctests, strict workspace
all-target/all-feature Clippy, formatting and diff checks pass. Assets passes
145 with one existing skip; Scene passes ten, fuzz passes sixteen and all
fuzz binaries compile. Ten actual offline archives match all 613 Rust
members and ten READMEs; twelve feature configurations execute, the
independent format passes eight and glTF conformance passes eight with its
existing export-only ignore. The unchanged pinned Assimp F32/F64 controls
retain their successful ten/seven CTest receipts.

The ordinary executable is 5,346,272 bytes, SHA-256
`09fd37cf9bd4f51c548dc6ad90243ea14afeb6d8dfabdbbf0be164fabf80bcdc`.
It is distinct from the separate bundle probe above. All 1,069 qualification
inputs and 602 ordinary inputs remain frozen through checks and collection.
The build restores only the established isolated source; no production
checkout is restored and the user's independently owned review is excluded.

Both original 14-case/110-path rounds pass every analytic and precision
check, including separate F64 PLY. Each retains twenty fresh children per
engine/path after three excluded children. Baozi is faster on 59/57 paths
and within 1.2x on 67/69. Nine paths exceed 3x in each round, with eight
identities repeating. The [220-row export](2026-11-18-opened-shared-primary-complete-lanes.csv)
retains every absolute median and IQR. Representative microsecond values:

| Memory endpoint | Baozi R1 / R2 | Assimp R1 / R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 28.3955 / 28.0420 | 5.3125 / 4.8330 |
| STL1 Import | 64.6250 / 61.2085 | 13.7080 / 14.0625 |
| GLB32 Import | 274.1460 / 245.5620 | 159.3960 / 145.0835 |
| Grid128 Pipeline | 10,567.0620 / 10,563.5420 | 8,496.7290 / 8,524.4795 |
| OBJ16384 Extract | 42.3540 / 42.3540 | 176.5415 / 174.3755 |
| PLY F64 neighbors Import | 81.8125 / 94.4165 | 125.6460 / 133.0210 |

The original OBJ1 Prepare file/memory and STL1 memory Import breaches remain.
Five small Extract identities also repeat above 3x: GLB1 file/memory, STL1
file/memory and PLY triangle file. PLY F64 memory exceeds 3x only in round
one; PLY triangle memory does so only in round two. Keep every such lane.
These are current complete observations, not a matched old/new latency
experiment. They do not attribute nominal changes to shared primary storage,
especially because the original memory caller uses `read_bytes`.

Five original Darwin whole-child Pipeline RSS observations use three fresh
children per engine and no warmups. Every oracle passes and every median
ratio is below 3x. Values are MiB; the [exact-byte export](2026-11-18-opened-shared-primary-rss.csv)
preserves the method's raw units.

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.906250 | 25.640625 | 0.581 |
| Grid128 | 24.250000 | 36.312500 | 0.668 |
| GLB32 | 4.671875 | 2.906250 | 1.608 |
| PLY F64 neighbors | 3.578125 | 4.234375 | 0.845 |
| STL1024 | 3.718750 | 2.671875 | 1.392 |

Current whole-process RSS is not the primary-capacity comparison above.
No principal first-call repair or completed timing target is claimed.
Machine-local `opened-shared-primary-20261118-*` and
`opened-shared-primary-final-20261118-*` retain source associations, commands,
full check logs, actual archives, both binaries, raw child observations,
bounded source review and verified summaries. U9 and the original goal
remain active; the previous [shared acquisition campaign](2026-11-18-shared-acquisition.md)
keeps its original source identity.
