"""Types for the native functions' keyword options."""

from typing import TYPE_CHECKING, Callable, TypedDict

if TYPE_CHECKING:
    from ._baozi3d import ProgressEvent

_ProgressCallback = Callable[["ProgressEvent"], None]


class ImportLimits(TypedDict, total=False):
    """Override individual import limits, leaving omitted limits at their defaults."""

    max_file_bytes: int
    max_total_bytes: int
    max_files: int
    max_asset_observation_bytes: int
    max_vertices: int
    max_indices: int
    max_meshes: int
    max_nodes: int
    max_depth: int
    max_image_bytes: int
    max_custom_properties: int
    max_custom_property_bytes: int
    max_diagnostics: int


class PipelineOptions(TypedDict, total=False):
    """Select conditioning passes by name."""

    triangulate: bool
    remove_degenerates: bool
    generate_normals: bool
    generate_tangents: bool
    unify_vertices: bool
    generate_bounds: bool
    optimize_vertex_cache: bool
