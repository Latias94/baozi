"""Types for the native functions' keyword options."""

from __future__ import annotations

import typing
from typing import TYPE_CHECKING, Callable, Literal, Union

if TYPE_CHECKING:
    from . import _baozi3d

_ProgressCallback = Callable[["_baozi3d.ProgressEvent"], None]

AuditTarget = Union[Literal["none"], Literal["unity"], Literal["unreal"], Literal["godot"], Literal["bevy"], Literal["web"]]
ContactClassification = Union[
    Literal["disjoint"], Literal["contact"], Literal["near_gap"], Literal["unknown"], Literal["intersecting"]
]
ContactUnknownReason = Union[
    Literal["budget_exceeded"], Literal["degenerate_geometry"],
    Literal["numeric_indeterminate"], Literal["unsupported_primitive"]
]
GltfStrictPreset = Union[Literal["khronos_validator"], Literal["exact"]]

# Both signed and unsigned recipe integers are represented by Python int.
ParamKind = Union[Literal["float"], Literal["int"], Literal["uint"], Literal["bool"], Literal["string"]]
ParamValue = Union[float, int, bool, str]


class ImportLimits(typing.TypedDict, total=False):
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


class PackUvsOptions(typing.TypedDict, total=False):
    """Configure atlas packing. Destination accepts auto, new:<index>, or replace:<index>."""

    source_set: int
    destination: str
    padding_px: int
    target_resolution: int
    scope: Literal["per_material", "global_scene"]
    texel_density: Literal["normalize_mesh_local_area", "preserve_relative"]
    allow_rotation: bool


class PipelineOptions(typing.TypedDict, total=False):
    """Select conditioning passes by name."""

    pack_uvs: Union[PackUvsOptions, bool, None]
    triangulate: bool
    remove_degenerates: bool
    generate_normals: bool
    generate_tangents: bool
    unify_vertices: bool
    generate_bounds: bool
    optimize_vertex_cache: bool


class ModelBudget(typing.TypedDict, total=False):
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
    max_procedural_keyframes: int
    max_textures: int
    max_texture_dimension: int
    max_total_texture_bytes: int
