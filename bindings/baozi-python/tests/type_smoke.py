"""Static type-checking fixture for the public Python package."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING, Literal

import numpy as np
from numpy.typing import NDArray
from typing_extensions import assert_type

from baozi3d import (
    Animation,
    BaoziError,
    Bounds,
    CancellationToken,
    Diagnostic,
    ExportBytesResult,
    ExportReport,
    ImportLimits,
    ImportReport,
    Material,
    Mesh,
    MeshQualityReport,
    Node,
    ObservedAsset,
    PipelineOptions,
    Primitive,
    ProgressEvent,
    Scene,
    SceneSpace,
    SourceLocation,
    TexcoordInfo,
    load_bytes,
    load_file,
)
from baozi3d._baozi3d import ReadOnlyBuffer

if TYPE_CHECKING:
    ReadOnlyBuffer()  # type: ignore[call-arg]
    ExportBytesResult()  # type: ignore[call-arg]


def smoke(path: Path, data: bytes) -> None:
    limits = ImportLimits(max_file_bytes=4_000_000, max_asset_observation_bytes=8_192)
    pipeline: PipelineOptions = {"triangulate": True, "generate_normals": True}
    token = CancellationToken()
    assert_type(token.is_cancelled, bool)

    def progress(event: ProgressEvent) -> None:
        assert_type(event.stage, str)
        assert_type(event.fraction, float | None)
        assert_type(event.path, str | None)

    report = assert_type(load_file(path, mode="strict", limits=limits, cancellation=token), ImportReport)
    assert_type(load_bytes("triangle.obj", data, pipeline=pipeline, on_progress=progress), ImportReport)
    assert_type(report.format, str)
    assert_type(report.diagnostics, list[Diagnostic])
    assert_type(report.observed_assets, list[ObservedAsset])
    assert_type(report.has_warnings, bool)
    assert_type(report.has_errors, bool)
    for diagnostic in report.diagnostics:
        assert_type(diagnostic.severity, Literal["info", "warning", "error"])
        assert_type(diagnostic.location, SourceLocation | None)
        if diagnostic.location is not None:
            assert_type(diagnostic.location.byte_span, tuple[int, int] | None)
    for asset in report.observed_assets:
        assert_type(asset.status, Literal["loaded", "missing", "failed"])
        assert_type(asset.bytes, int | None)

    scene = assert_type(report.scene, Scene)
    assert_type(scene.meshes, list[Mesh])
    assert_type(scene.nodes, list[Node])
    assert_type(scene.materials, list[Material])
    assert_type(scene.animations, list[Animation])
    assert_type(scene.diagnostics, list[Diagnostic])
    space = assert_type(scene.space, SceneSpace)
    assert_type(space.handedness, Literal["left", "right"] | None)
    assert_type(space.up_axis, Literal["+x", "-x", "+y", "-y", "+z", "-z"] | None)
    assert_type(space.front_axis, Literal["+x", "-x", "+y", "-y", "+z", "-z"] | None)
    assert_type(space.unit_scale_to_meters, float | None)
    assert_type(space.front_face_winding, Literal["ccw", "cw"] | None)
    assert_type(space.uv_origin, Literal["top_left", "bottom_left"] | None)
    assert_type(space.__str__(), str)
    assert_type(space.__repr__(), str)

    quality = assert_type(scene.quality(cancellation=token), MeshQualityReport)
    assert_type(quality.vertex_count, int)
    assert_type(quality.triangle_count, int)
    assert_type(quality.boundary_edges, int)
    assert_type(quality.non_manifold_edges, int)
    assert_type(quality.non_manifold_vertices, int)
    assert_type(quality.inconsistent_winding_edges, int)
    assert_type(quality.degenerate_triangles, int)
    assert_type(quality.duplicate_triangles, int)
    assert_type(quality.is_watertight, bool)
    assert_type(quality.surface_area, float)
    assert_type(quality.signed_volume, float)
    assert_type(quality.__repr__(), str)

    if TYPE_CHECKING:
        scene.space = space  # type: ignore[misc]
        space.up_axis = "+y"  # type: ignore[misc]
        quality.boundary_edges = 0  # type: ignore[misc]

    for node in scene.nodes:
        assert_type(node.local_transform, list[list[float]])
        assert_type(node.meshes, list[int])
    for material in scene.materials:
        assert_type(material.base_color, tuple[float, float, float, float] | None)

    for mesh in scene.meshes:
        assert_type(mesh.primitives, list[Primitive])
        for primitive in mesh.primitives:
            positions = assert_type(primitive.positions(), NDArray[np.float32] | NDArray[np.float64])
            owner = positions.base
            if isinstance(owner, ReadOnlyBuffer):
                interface = owner.__array_interface__
                assert_type(interface["data"], tuple[int, Literal[True]])
                assert_type(interface["shape"], tuple[int] | tuple[int, int])
                assert_type(interface["version"], Literal[3])
            assert_type(primitive.normals(), NDArray[np.float32] | None)
            assert_type(primitive.normal_domain, Literal["vertex", "corner", "face", "unknown"] | None)
            assert_type(primitive.texcoords(set=1), NDArray[np.float32] | None)
            assert_type(primitive.texcoord_sets, list[TexcoordInfo])
            for texcoord in primitive.texcoord_sets:
                assert_type(texcoord.components, Literal[2, 3])
                assert_type(texcoord.domain, Literal["vertex", "corner", "face", "unknown"])
            assert_type(primitive.indices(), NDArray[np.uint32] | None)

    bounds = assert_type(scene.compute_bounds(), Bounds | None)
    if bounds is not None:
        assert_type(bounds.min, tuple[float, float, float])
        assert_type(bounds.max, tuple[float, float, float])
    assert_type(scene.inspect_features(), dict[str, list[str]])
    assert_type(scene.__repr__(), str)
    scene.validate()
    assert_type(scene.condition(pipeline=pipeline, cancellation=token, on_progress=progress), Scene)
    assert_type(scene.normalize(anchor="ground", mode="bake_geometry", target_extent=2.0), Scene)
    assert_type(scene.bake_frame(0, 0.125, cancellation=token), Scene)
    result = assert_type(scene.export_bytes("triangle.glb", mode="strict", compression="meshopt"), ExportBytesResult)
    assert_type(result.bytes, bytes)
    assert_type(bytes(result), bytes)
    assert_type(result.format, str)
    assert_type(result.diagnostics, list[Diagnostic])
    assert_type(result.has_losses, bool)
    assert_type(result.is_lossless, bool)
    assert_type(result.loss_occurred, bool)
    assert_type(result.diagnostics_truncated, bool)
    if TYPE_CHECKING:
        result.bytes = b""  # type: ignore[misc]
    export = assert_type(scene.export_file(path, max_output_bytes=100_000, on_progress=progress), ExportReport)
    assert_type(export.has_losses, bool)
    assert_type(export.is_lossless, bool)
    assert_type(export.loss_occurred, bool)
    assert_type(export.diagnostics_truncated, bool)


def error_details(error: BaoziError) -> None:
    assert_type(error.code, str)
    assert_type(error.diagnostics, list[Diagnostic])
    assert_type(BaoziError("message").diagnostics, list[Diagnostic])


def model_smoke(scene: Scene) -> None:
    from baozi3d import BaoziModelError, model
    from baozi3d._baozi3d import canonicalize_recipe_json, compile_recipe_json

    profile = assert_type(model.Profile2D.rect(2, 3).fillet_corner(0, 0.1), model.Profile2D)
    material = model.Material(base_color=(1, 0, 0, 1))
    selector = model.FaceSelector.facing((0, 1, 0)) & ~model.FaceSelector.tag("hidden")
    body = assert_type(model.Solid.extrude(profile, 1).paint(material, selector), model.Solid)
    cutter = model.Solid.cylinder(0.25, 2)
    result = assert_type(body - cutter, model.Solid)
    assembly = model.Assembly("part").add(result, name="body")
    recipe = assert_type(assembly.to_recipe_json(), str)
    assert_type(assembly.digest(), str)
    assert_type(canonicalize_recipe_json(recipe), tuple[str, str])
    budget: model.ModelBudget = {"max_instances": 10}
    compiled = assert_type(assembly.compile(budget=budget), model.CompiledModel)
    assert_type(compile_recipe_json(recipe), model.CompiledModel)
    assert_type(compiled.scene, Scene)
    assert_type(compiled.recipe_digest, str)
    assert_type(compiled.build_key, str)
    assert_type(compiled.stats, dict[str, int])
    assert_type(compiled.sockets, dict[str, dict[str, list[float]]])
    for diagnostic in compiled.diagnostics:
        assert_type(diagnostic, model.ModelDiagnostic)
        assert_type(diagnostic.severity, Literal["info", "warning"])
        assert_type(diagnostic.node, str | None)
    assert_type(model.Solid.external_part("asset").compile(assets={"asset": scene}), model.CompiledModel)
    error = BaoziModelError("failure")
    assert_type(error.code, str)
    assert_type(error.message, str)
    assert_type(error.node, str | None)
