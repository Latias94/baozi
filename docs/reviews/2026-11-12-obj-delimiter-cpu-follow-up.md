# Confirm the removed delimiter cost and compare Assimp's parser work

After `ed58e51`, rebuild the same public grid import-and-drop loop with the same symbolized
Rust release settings. Two native five-second, 1 ms samples contain 3,551/3,763 samples and
527/548 successful imports in their seven-second loops. Every sampled leaf belongs to a group
whose counts sum exactly to its root. The previous `CharSearcher` and comparison frames disappear
entirely from both call graphs. Text conformance/line conversion now occupies 20.75%/21.42% of
exclusive samples; index resolution 5.49%/4.97%, float conversion 4.06%/4.04%, source SHA256
5.83%/4.89%. Shares are relative hot CPU observations, not ordinary elapsed-time deltas.

This directly supports the [ordinary measured delimiter gain](2026-11-12-obj-reference-delimiter.md):
the implicated work is removed, rather than merely shifted to another service. The public normal
release comparison remains the authority for the 802/944 us grid import reduction.

For a separate source comparison, link a small C++ loop against the identical existing f32 Assimp
6.0.6 static library. It repeatedly creates an importer, calls `ReadFileFromMemory` with no processing
flags on the same 1,830,715-byte grid and checks the 32,768-face output before destruction. Two native
five-second samples in seven-second loops observe 987/980 successful imports, with 3,605/3,603
samples. This loop is diagnostic only: its memory entry point differs from the qualified comparator's
exact-primary IOSystem, and its face-count check is not the full output/precision check.

| Assimp exclusive leaf group | Round 1 | Round 2 |
| --- | ---: | ---: |
| Source line scanner/copy |23.88%|23.26%|
| Face parser body |21.03%|19.68%|
| Direct float conversion |6.02%|5.88%|
| Numeric component-count scan |4.69%|4.50%|
| Vertex output copy |4.38%|4.80%|
| Other, including real allocations/destruction |40.00%|41.88%|

Both observed imports execute on the main thread. Assimp also scans records and components more
than once and performs real heap allocation for faces. It is not an absent thread pool or an
entirely allocation-free single pass. Baozi's combined text conformance/line work still has visible
CPU cost, but the Assimp line share also represents required input work. Investigate the concrete
extra traversals and safe UTF-8 representation before assigning all Baozi text CPU to redundancy.
The sample shares use different total import times and cannot be subtracted as percentages.

Local raw graphs, complete leaf/group summaries, source and receipts are under
`.git/baozi-review/format-depth-execution/{delimiter-grid-import-profile,current-assimp-grid-profile}`.
Post-delimiter Rust diagnostic SHA-256:
`af56782d1087e04b70ad33d00992e93b414caf8335a83606b965766134368924`.
Assimp diagnostic SHA-256:
`0f8c5af5fb37862052b66de22bb4cf3cfd29d325a25d45e72e4cda7276a4b43e`.
