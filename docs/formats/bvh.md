# BVH

## Feature and inputs

Enable `format-bvh` in `baozi` or register `baozi_format_bvh::BvhImporter` with
`baozi-import`. The importer recognizes leading `HIERARCHY` and `ROOT` tokens
and uses `.bvh` as an extension hint. It reads a single UTF-8 asset and accepts
an optional UTF-8 BOM and LF, CRLF, or bare CR line endings.

## Scene data

- Each `ROOT`, `JOINT`, and `End Site` becomes a scene node. A capture can
  contain multiple roots. `OFFSET` values are local rest translations. End
  sites have no animation channels.
- Each animated joint declares three distinct rotation channels or all three
  position and all three rotation channels. Motion values follow hierarchy
  order and each joint's channel declaration. Translation keys add the joint's
  rest offset. Rotation keys store `[x, y, z]` radians and retain the declared
  intrinsic Euler order, including all six axis permutations.
- Each nonblank motion row describes one frame. The first sample occurs at
  zero seconds. Subsequent samples are spaced by `Frame Time`, and the clip
  ends at its last key. Zero complete frames produce the rest hierarchy alone.
- The coordinate basis is right-handed with `+Y` up. Scene space leaves the
  front direction and unit scale unspecified. Offsets and positions keep
  their authored length values.

## Import modes and limits

| Diagnostic | Strict | Lenient |
| --- | --- | --- |
| `bvh.duplicate_joint_name` | Rejects the repeated name. | Keeps both names and targets tracks by node ID. |
| `bvh.invalid_frame_time` | Rejects an invalid interval or one that overflows the retained timeline. | Uses `1/30` second. |
| `bvh.truncated_frames` | Rejects a short row or early end of input. | Keeps the complete frame prefix. |

Both modes reject malformed hierarchy declarations, unsupported channel
layouts, invalid samples in complete frames, rows wider than the declared
channels, and extra rows after all declared frames. Node and depth limits
include roots and end sites. The importer checks cancellation during hierarchy
and motion parsing. Decoded storage shares the import's byte budget, and
animation allocations use the number of complete rows available in the input.

## Verification

The integration tests cover import probing, hierarchy and animation mapping,
all six rotation orders, recovery, cancellation, and limit boundaries.
[BVH importer tests](../../crates/baozi-format-bvh/tests/import.rs)
