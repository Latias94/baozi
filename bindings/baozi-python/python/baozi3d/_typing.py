"""Types for the native functions' keyword options."""

from __future__ import annotations

from typing import TYPE_CHECKING, Callable, Literal, TypedDict, Union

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


class PackUvsOptions(TypedDict, total=False):
    """Configure atlas packing. Destination accepts auto, new:<index>, or replace:<index>."""

    source_set: int
    destination: str
    padding_px: int
    target_resolution: int
    scope: Literal["per_material", "global_scene"]
    texel_density: Literal["normalize_mesh_local_area", "preserve_relative"]
    allow_rotation: bool


class PipelineOptions(TypedDict, total=False):
    """Select conditioning passes by name."""

    pack_uvs: Union[PackUvsOptions, bool, None]
    triangulate: bool
    remove_degenerates: bool
    generate_normals: bool
    generate_tangents: bool
    unify_vertices: bool
    generate_bounds: bool
    optimize_vertex_cache: bool


class ModelBudget(TypedDict, total=False):
    """Override individual native modeling resource ceilings."""

    max_recipe_bytes: int
    max_nodes: int
    max_depth: int
    max_profile_points: int
    max_segments: int
    max_instances: int
    max_vertices: int
    max_triangles: int
    max_csg_ops: int
    max_memory_bytes: int
