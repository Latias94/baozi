//! Shared building blocks for custom post-process passes.

/// Vertex, corner, and face remapping, including skin influences and morph deltas.
pub mod remap {
    pub use crate::passes::attribute_remap::replace_corner_face_attributes;
    pub use crate::passes::vertex_map::{Rows, VertexMap, VertexOrder, VertexSource};
}

/// Checked topology conversion, face replacement, and cancellation checkpoints.
pub mod topology {
    pub use crate::passes::topology::{
        checked_vertex, checkpoint, collinear, lower_strips_with_context as lower_strips,
        replace_faces, validate_topology,
    };
    pub use crate::passes::triangulate::triangulate_primitive;
}

/// Reference checks and metadata updates for edits that change scene arena IDs.
pub mod references {
    pub use crate::passes::scene_references::{
        PIN_METADATA_KEY, VrmProjectionRemap, animated_node_subtrees, has_pointer_animation,
        is_pinned, needs_draw_sorting, remap_vrm_projection, vrm_referenced,
    };
}
