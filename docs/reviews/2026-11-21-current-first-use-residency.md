# Price first-use executable mappings on the current comparison

The complete `e29bacbf` comparison still has three paths above 3× in both
rounds. The two engines' executable mappings explain a substantial part of the
small OBJ Prepare and STL Import differences. A same-binary intervention
reproduces the effect on the current code. The normal-generation arithmetic and
the shape reuse trial supply separate evidence about source work.
[Ordinary timing and package evidence](2026-11-21-selected-metadata-and-small-endpoints.md)

## Match the original endpoint clocks

The Baozi worker has SHA-256
`96431caa5f50ae4d4c3f8bfcb484bb3c4314a344d8accc6b23b4f369c5351325`.
The Assimp F32 worker has SHA-256
`0d8b0113cfd0a559839dd4b1c07b27394ef14c9cf3e6a20a8b6dc30165f60d29`
and uses Assimp 6.0.6 `a79ff6bbce54d3e01186a918dc6374ed55317426`.
Each fresh process runs its original memory call on the unchanged corpus.
OBJ Prepare follows a complete import in the same process. The probe logs
the actual start and stop clock sites. Disassembly verifies each site's call
and its parent frame on both workers. The STL clock includes the Import
storage policy and session. The OBJ clock includes the public Prepare call
and cleanup of its local report.

Both modes use the existing task-local Darwin mapping observer. Three fresh
children agree on the exact new main-image `__TEXT` pages for each worker and
endpoint. The treatment reads one byte per identified page before the original
start clock. It performs no model operation. The same interposition library
collects minor faults and CPU times in both modes, and the stop-side `getrusage`
overhead stays in the interval. The observer verifies zero new main-image
pages on every treated call. The sets include 34 code pages and one constant
page for Baozi STL, three code pages and one string page for Assimp STL,
and 17 and two code pages respectively for OBJ Prepare.
[Original observer method](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

Each of two reversed rounds keeps 20 fresh processes per engine, endpoint
and mode after three excluded children. Mode order alternates. All 368 calls,
12 mapping calibrations and four clock preflight runs pass the original
geometry and precision checks. Non-time output agrees within each treatment
pair. There are no concurrent builds or collectors. Medians are in
microseconds, with each cell showing round one and round two.

| Memory call | Engine | Added main-image pages | Untreated median | With those pages resident | System CPU before → after |
| --- | --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare | Baozi | 17 | 17.9795 / 20.2085 | 6.7920 / 8.2085 | 9.0 / 9.5 → 1.0 / 1.0 |
| OBJ1 Prepare | Assimp | 2 | 4.6040 / 5.2915 | 3.1250 / 3.6250 | 2.0 / 2.0 → 1.0 / 1.0 |
| STL1 Import | Baozi | 35 | 40.5000 / 41.5835 | 20.1880 / 20.1250 | 19.0 / 19.0 → 2.0 / 2.0 |
| STL1 Import | Assimp | 4 | 14.5415 / 15.3960 | 11.6245 / 13.1875 | 3.0 / 4.0 → 1.0 / 1.0 |

Baozi loses 17 OBJ minor faults and 35 STL minor faults in each round. STL
Import still observes two minor faults after the intervention. The resident
ratios are 2.17× / 2.26× for OBJ Prepare and 1.74× / 1.53× for STL Import.
These are diagnostic ratios. The intervention shifts actual page access
outside the interval, so it cannot qualify the ordinary timing criterion.
The remaining cost includes source work, allocator activity and observer
overhead. It cannot be assigned to one validation or accounting function.

## Reuse the leading Position shape

Core resolves the leading Position during topology derivation and again at
the first descriptor write. An isolated one-file trial lends the original
shape to that first write and resolves a referenced recipe only once per
write. The aggregate input admission, declaration checks and actual checked
numeric writer keep their existing boundaries. STL has no new format-only
path. Both 28-path file and memory comparisons keep the original clocks and
pass their model and precision checks. Reference and trial order reverse
in round two.

| Memory call | Reference Baozi median (IQR), µs | Trial Baozi median (IQR), µs | Trial-round Assimp median, µs |
| --- | ---: | ---: | ---: |
| STL1 Import, round 1 | 49.1040 (18.5625) | 46.0420 (11.7818) | 14.3750 |
| STL1 Import, round 2 | 48.1670 (17.8745) | 44.8335 (19.1145) | 14.5630 |
| STL1024 Import, round 1 | 85.4790 (13.2293) | 64.6250 (11.3123) | 34.7085 |
| STL1024 Import, round 2 | 65.0205 (15.8643) | 66.4790 (15.9900) | 35.8750 |

The STL1 deltas stay inside each round's dispersion. None of the 28 paths
has a timing change in the same direction that exceeds both IQRs and one
microsecond twice. The trial binary is
`5582eaad21e629d87b845878cdd654275f5d2eaf3c2998b2482b1ba042713b5f`.
The patch remains in the local experiment. The 606 original release inputs
and the isolated source directory are hash-verified after the trial. The
experimental source has no independent unit or package qualification.

The earlier native OBJ capture assigns 3,460 instructions to Baozi's normal
generation and 4,343 to Assimp's. The broader Prepare visits discovery,
runtime setup, candidate construction and field installation. A single
changed row already uses inline selection storage. Combining scopes is
worth testing only if the same operation can generate, qualify and install
the replacement while preserving its real bounded work and failure recovery.
The two observations support investigating that executed path and its page
footprint. They supply no evidence that adding threads or asynchronous IO
would reduce either single-call latency.
[Matched instruction traces](2026-11-21-obj-material-first-use.md#current-small-file-traces)

The machine-local artifacts use `current-image-residency-20261121` and
`leading-position-shape-20261121` under `target/review/format-depth-execution`.
They retain the clock disassembly, page sets, binary identities, raw timing
reports and isolated patch. The ordinary U9 timing gate remains open.
