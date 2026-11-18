# Bound the current format-registration scan cost

The current selection implementation counts its extension cohort, admits
actual detection-evidence capacity, then scans it for detection. Registry
iteration creates an owned entry and clones its snapshot Arc for each row,
including unrelated rows. Those are real repeated traversals and atomic
operations. They do not, by themselves, establish a material portion of the
small-model first-use gap.

Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` also scans every
importer to collect extension candidates in `code/Common/Importer.cpp`.
One candidate selects that importer; a shared extension invokes content
checks, followed by full signature fallback if needed. A linear extension
scan is therefore not an independent reason to build another extension
index. Baozi additionally keeps deterministic confidence/tie handling,
bounded evidence and actual detector progress.

## Fixed STL, variable registry size

Use the same actual binary STL importer, a 134-byte one-facet STL and
unchanged `plan.read_bytes` endpoint. Register 1, 4, 16, 64 or 256 formats;
extra fixtures have unique format IDs and an unrelated extension. Build
registry, compiled defaults and plan before the clock. A fresh child performs
one complete import and checks selected format, exact positions, face/vertex
counts, diagnostics, loss and unrelated detector calls afterwards.

Twenty retained fresh children follow three excluded children per count.
The second round reverses the format-count order. All 230 children pass;
unrelated detector calls remain zero, consumed work is 132 and live peak is
3,513 bytes for every count. All task-owned agents, toolchains and other collectors have
ended before collection. The standalone release executable is
`218337c17537bee25605f1216ef9091cb03587a6959ebb7d637042713756608b`, built
with Rust 1.95/O3/ThinLTO/CGU1/System/unwind against the current
resource-observation/Node/UV source. This separate caller is a locating
experiment, not a replacement for the original110 endpoint.

Values are microseconds, median (inclusive-quartile IQR). The
[ten-row export](2026-11-19-format-selection-scale.csv) retains nanoseconds.

| Registered formats | Round one | Round two |
| --- | ---: | ---: |
| 1 | 43.6460 (7.9370) | 40.3750 (5.8848) |
| 4 | 41.6040 (10.9680) | 39.9795 (5.1555) |
| 16 | 37.4785 (6.7810) | 41.7085 (13.0308) |
| 64 | 46.1875 (13.0730) | 40.5000 (7.6248) |
| 256 | 47.6040 (15.0310) | 44.8540 (8.5830) |

The 1-to-256 differences are +3.9580/+4.4790 us, below the larger endpoint
IQRs 15.0310/8.5830 us in their respective rounds. Counts do not produce a
separated monotonic elapsed effect here. This does not establish equivalence,
zero scan cost or absence of a different effect in another workload.

Defer the source treatment as a principal-latency priority. A two-file
borrowed-descriptor sketch prepared in isolation would avoid unrelated entry
Arc clones while keeping cohort admission and selection semantics. It was
not integrated, built or measured; only its own changes were reversed and
the two source files verified against their original bytes. The initial
private fixture's missing Encoding field is corrected before this accepted
measurement. No production selection code changes follow this experiment,
and the parent performance goal remains active.
