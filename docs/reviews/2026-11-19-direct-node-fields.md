# Read immutable node fields from their actual rows

`NodeRef` previously constructed a complete semantic node for every field
getter. Reading its transform, camera or light also resolved the optional name,
checked the child range and constructed a mechanical traversal cursor. The
Scene was already immutable and validated. These unrelated projections served
no public read obligation.

The reader now accesses the actual stored node row. Transform reads reuse
`base_pose_transform`; name reads resolve only the name. `NodeChildren` borrows
the actual child slice and takes its remaining length from the slice iterator.
Roots use their existing synthetic-root child range. Remove the two semantic
random-access entry points that lose their final callers; complete snapshot
traversal keeps its actual cursor and failure handling. No unsafe access,
unchecked public ID lookup, cache, new stored field or compatibility route is
introduced. Generation checks in `ValidatedScene::node(id)` remain in place.

The Assets consumer also reuses the child/root iterator whose length it just
queried instead of constructing another one. Assimp 6.0.6's `aiNode` in
`include/assimp/scene.h` at `a79ff6bbce54d3e01186a918dc6374ed55317426`
likewise exposes transformation and ordered child storage directly. Baozi
retains its immutable borrow and scene-bound ID interface.

## Matched public-reader results

Reference source is `4a6b647e`. The separate public caller imports a named
binary hierarchy containing either 32 or 1,024 nodes, source TRS translations,
camera/light attachments and ordered child ranges. It resolves opaque public
IDs by unique names and independently verifies every name, translation bit,
attachment and ordered child list. Import, setup and those assertions precede
the clock. One child performs 256 complete traversals of that already imported
Scene and checks the complete observed result afterwards.

Each binary has twenty retained fresh children after three excluded children
per case, in two reversed binary orders. All 368 children pass. Rust
1.95/O3/ThinLTO/CGU1/System/unwind, caller bytes, source document, selected
fields and clock are identical. All task-owned agents, builds and competing collectors
have ended before collection. The reference/candidate executable SHA-256 values
are `b1ef576fd2db5a7b2154bbd24e4eccac58bba52daf4022d28b28c662d89bb8b4`
and `ce4f5552109f16a17a9556c4d7c6c7493a0e97788eda8ce391531b3023a00fc4`.

Values are microseconds per traversal, round one / round two. This is a
repeated read of an existing Scene, not first-use import latency or an Assimp
time comparison. The [sixteen-row export](2026-11-19-direct-node-fields.csv)
retains absolute medians and inclusive-quartile IQRs in nanoseconds.

| Nodes / selected fields | Reference | Direct reader | Reference / direct |
| --- | ---: | ---: | ---: |
| 32 / transform | 0.5148 / 0.4873 | 0.0556 / 0.0557 | 9.262 / 8.755 |
| 32 / all node fields | 2.4773 / 2.5444 | 0.4927 / 0.4808 | 5.028 / 5.292 |
| 1,024 / transform | 17.0217 / 16.5698 | 1.6339 / 1.6713 | 10.418 / 9.914 |
| 1,024 / all node fields | 84.9855 / 83.4233 | 16.2824 / 16.3181 | 5.219 / 5.112 |

All four gains exceed both endpoint IQRs in both rounds. These values locate
the cost of the public node projection; they do not price geometry extraction,
the Assets packing change, whole-process RSS or the remaining original tiny
OBJ/STL first-use gap. The caller's initial preparation errors are kept in
local receipts: private ID-index access, missing glTF feature selection and an
incorrect source-order iteration assumption. They are corrected before either
accepted comparison and are not library regressions.

## Behavior and remaining qualification

Core all-feature library nextest passes 749 tests with four existing skips,
including ordered non-topological identities, authored matrix/TRS readers,
spatial attachments, base-pose queries and complete snapshot traversal.
Workspace and Assets formatting pass; both release callers pass all four
public preflights. There is no new dependency or public signature change.

The subsequent [integrated qualification](2026-11-19-library-depth-qualification.md)
covers shared strict checks, consumers, exact packages and both original110
rounds/five RSS cases under runtime `42f25f72`. Its remaining timing failures
are explicit; the node-only measurements do not replace them. The parent
goal remains active.
