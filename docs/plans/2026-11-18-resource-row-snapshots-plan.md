---
title: "Bind transient snapshot bytes to the resource row"
type: refactor
date: 2026-11-18
baseline: 150b97d45612a169f2b895fb1cd57d7a47f91187
status: complete
---

# Bind transient snapshot bytes to the resource row

Core accepts a resource identity slice and a parallel snapshot slice. Appearance
checks their cardinalities before resolving image bytes. Import creates both
slices even for the source-only STL path, where no image consumes the primary
snapshot. glTF reserves and fills a second vector for the same resource order.

Give `ObservedResourceAuthoring` an optional borrowed snapshot. Resource-backed
images resolve the selected row and read its bytes. Delete the parallel slice,
its alignment error and its public builder. Import attaches the primary bytes
when an image needs resource resolution and attaches the registered dependencies
under their existing resource IDs. glTF attaches external image bytes when
building its explicit resource rows. The resulting Scene retains the original
resource identity, stability and source locators, and owns its admitted image
payloads.

Migrate real source-only, primary-image, acquired-image and explicit-profile
callers. Test a missing referenced snapshot, out-of-range IDs, empty snapshots,
image ownership after source release, acquired resource authority and capacity
denial. Run the independent format and direct glTF consumers. Compare the
original STL Import and affected resource paths with the preceding source using
the established paired measurement.

Workspace and package verification pass. The paired comparison detects zero
stable changes. Two full runs retain the same three timing breaches.
[Implementation and measurements](../reviews/2026-11-18-resource-row-snapshots.md)
