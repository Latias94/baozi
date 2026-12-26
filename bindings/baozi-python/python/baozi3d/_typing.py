"""Types for the native functions' keyword options."""

from __future__ import annotations

import typing
from typing import TYPE_CHECKING, Callable, Literal, Optional, Union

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
NormalWeighting = Union[Literal["triangle_area"], Literal["face_weighted"]]
PreviewMode = Union[Literal["clay"], Literal["normals"], Literal["wireframe"], Literal["part_id"], Literal["shaded"]]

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
    target_space: Literal["gltf", "wgpu", "unity", "unreal", "blender", "vulkan", "directx", "opengl",
                          "maya", "godot", "cad", "z_up"]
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


class TextParseBudget(typing.TypedDict, total=False):
    """Override individual limits for BZI source, expansion, and formatting."""

    max_source_bytes: int
    max_tokens: int
    max_nesting_depth: int
    max_pipe_stages: int
    max_loop_iterations: int
    max_total_loop_iterations: int
    max_lowered_json_bytes: int
    max_resolved_json_bytes: int
    max_formatted_bytes: int
    max_call_depth: int
    max_part_instantiations: int
    max_fn_calls: int
    max_eval_steps: int
    max_diagnostics: int
    max_def_name_bytes: int


class TemplateBudget(typing.TypedDict, total=False):
    """Override limits for template parameters, markers, and expressions."""

    max_params: int
    max_substitutions: int
    max_expr_bytes: int
    max_expr_tokens: int
    max_expr_depth: int
    max_eval_steps: int
    max_override_bytes: int
    max_expanded_bytes: int


_TextDiagnosticSeverity = Union[Literal["info"], Literal["warning"], Literal["error"]]


class TextByteSpan(typing.TypedDict):
    """Zero-based, half-open UTF-8 byte offsets into the original source."""

    start: int
    end: int


class TextDiagnostic(typing.TypedDict):
    """A source diagnostic with optional one-based line and column."""

    code: str
    severity: _TextDiagnosticSeverity
    message: str
    byte_span: Optional[TextByteSpan]
    line: Optional[int]
    column: Optional[int]
    loop_iterations: list[tuple[str, int]]
    hint: Optional[str]


class TextCheckUsage(typing.TypedDict):
    """Cumulative resource usage reported by the model ledger."""

    recipe_bytes: int
    nodes: int
    instances: int
    vertices: int
    triangles: int
    csg_ops: int
    memory_bytes: int
    procedural_keyframes: int
    textures: int
    texture_bytes: int


class TextCheckStats(typing.TypedDict):
    """Resource usage and counters for the active BZI expansion."""

    loop_iterations: int
    part_instantiations: int
    fn_calls: int
    eval_steps: int
    usage: TextCheckUsage


class TextCheckReport(typing.TypedDict):
    """Static diagnostics and the digest of a successfully lowered recipe."""

    diagnostics: list[TextDiagnostic]
    dropped_diagnostics: int
    max_dropped_severity: Optional[_TextDiagnosticSeverity]
    lowered_digest: Optional[str]
    stats: TextCheckStats
