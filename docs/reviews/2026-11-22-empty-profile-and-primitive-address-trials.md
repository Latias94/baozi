# Empty Profile metadata and primitive row address trials

Two common Core changes were isolated against `ba2c8e56`. The first omitted
seven empty metadata capacity plans and the separate metadata writer when
no metadata entries were present. Source resources, objects and origins
still used the normal construction path. The second used the canonical row
in a primitive handle and removed the row copy from its edit mapping. The
handle kept its original width. The trial derived the local mesh index when
the caller requested it.

Both changes used the maintained release build, Assimp 6.0.6 and the original
endpoint clocks. Each round retained 20 fresh children per engine and path
after three warmups. The worker order reversed in the second round. All
model and precision checks passed on both 28-path rounds for Profile and
both 56-path rounds for primitive addresses. Each column gives two median
times in microseconds.

| Trial and path | Reference Baozi | Trial Baozi | Trial-round Assimp |
| --- | ---: | ---: | ---: |
| Empty metadata, STL1 memory Import | 56.3750 / 54.5835 | 54.9795 / 50.6455 | 16.5835 / 16.1670 |
| Row address, OBJ1 file Prepare | 24.2920 / 23.9580 | 21.7920 / 22.5005 | 4.8335 / 4.7500 |
| Row address, OBJ1 memory Prepare | 24.4585 / 24.7915 | 21.3540 / 24.1250 | 4.7705 / 4.5210 |
| Row address, STL1 memory Import | 44.9375 / 44.8955 | 46.5210 / 45.5625 | 15.2710 / 14.1250 |
| Row address, OBJ16384 memory Extract | 41.6665 / 41.8750 | 42.7920 / 42.2290 | 180.4585 / 175.5420 |

Neither trial shows a repeatable change beyond both Baozi IQRs and the
applicable timing floor. STL1 uses 120 metered import work units in both
metadata builds. The first row-address build exposed two internal uses of
the removed mapping field, including the production metadata rewrite. The
revised candidate reads the selected handle there and in the test fixture.
Its ordinary model checks pass. The candidates were not promoted to the
workspace. The exact patches, first compile failure, binaries and raw samples
remain local. Both detached worktrees were removed after verifying their
patches and restoring their clean baseline.

The samples retain the remaining first-use gap. An earlier same-binary
intervention prices materialization and other import code pages separately.
Normal generation already uses fewer measured instructions than Assimp on
the matched OBJ1 trace. The outstanding comparison includes discovery,
installation and reversible edit completion.
[STL page attribution](2026-11-22-display-and-placements-qualification.md#first-use-cost-in-the-current-stl-import)
· [OBJ page residency](2026-11-21-current-first-use-residency.md)

Two source reviews checked whether those traced intervals could lose a whole
responsibility. STL1 installs one resource, one source object and two origin
edges, with no metadata. The mesh and primitive origins answer separate
public queries about the same source. The Scene's sanitized resource label
and the report's acquired-resource path can differ for an independent format.
The loader writes 48 bytes of Position and Face Normal directly into final
storage. Profile retention and the original geometry writer therefore still
have concrete duties on that input. Assimp fills its final mesh arrays and
attaches them to a node, with less source provenance in its STL representation.
[Assimp STL output writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/STL/STLLoader.cpp#L471-L547)

OBJ1 appends a Face Normal to an empty primary attribute block. Its old
field-filter loop visits zero fields. The measured Core writer still admits
the descriptor and payload header, checks the generated vectors and adopts
their original backing. Assimp's normal pass installs its final array directly,
and an exception destroys the partially modified scene. Baozi preserves the
caller's original Scene and its handles on failure. Sharing resolved field
slots simplifies edits with existing fields. The empty OBJ1 loop cannot
account for the remaining gap.
[Assimp normal installation](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L174-L229)
· [Assimp failure cleanup](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/BaseProcess.cpp#L78-L92)
