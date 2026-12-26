from __future__ import annotations

import base64
import gc
import json
import struct
import subprocess
import sys
import textwrap
import threading
import warnings
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, Union, get_type_hints

import numpy as np
import pytest
from numpy.typing import ArrayLike, NDArray

import baozi3d
from baozi3d import _baozi3d

CORPUS = Path(__file__).resolve().parents[3] / "fuzz" / "corpus"
TRIANGLE = [[0, 0, 0], [1, 0, 0], [0, 1, 0]]
COLLINEAR_QUAD = b"v 2 0 0\nv 3 0 0\nv 4 0 0\nv 5 0 0\nf 1 2 3 4\n"
F64_POINT_PLY = b"""ply
format ascii 1.0
element vertex 1
property double x
property double y
property double z
end_header
1.000000000000125 2 3
"""

UV_TRIANGLE = b'''#usda 1.0
(
    defaultPrim = "Triangle"
    metersPerUnit = 1
    upAxis = "Y"
)
def Mesh "Triangle" {
    uniform token subdivisionScheme = "none"
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    normal3f[] normals = [(0, 0, 1), (0, 0, 1), (0, 0, 1)]
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1)] (
        interpolation = "faceVarying"
    )
    texCoord3f[] primvars:uvw = [(0, 0, 0.25), (1, 0, 0.5), (0, 1, 0.75)] (
        interpolation = "vertex"
    )
}
'''


@pytest.mark.parametrize("from_file", [False, True], ids=["bytes", "file"])
@pytest.mark.parametrize(
    ("seed", "format_id", "mode"),
    [
        ("obj_import/triangle.obj", "obj", "strict"),
        ("ply_import/binary_little_triangle.ply", "ply", "strict"),
        ("stl_import/binary_triangle.stl", "stl", "strict"),
        ("gltf_import/skinned_valid.gltf", "gltf", "strict"),
        ("gltf_import/triangle.glb", "gltf", "lenient"),
        ("gltf_import/vrm_avatar.gltf", "gltf", "strict"),
        ("threemf_import/cube.3mf", "3mf", "strict"),
        ("fbx_import/binary_mesh.fbx", "fbx", "strict"),
        ("collada_import/triangle.dae", "collada", "strict"),
        ("usd_import/moving_mesh.usda", "usd", "strict"),
        ("usd_import/moving_mesh.usdc", "usd", "strict"),
        ("usd_import/moving_mesh.usdz", "usd", "strict"),
        ("bvh_import/motion.bvh", "bvh", "strict"),
        ("urdf_import/hinge.urdf", "urdf", "strict"),
        ("mjcf_import/arm.mjcf", "mjcf", "strict"),
    ],
)
def test_import_formats(seed, format_id, mode, from_file):
    path = CORPUS / seed
    if from_file:
        report = baozi3d.load_file(path, mode=mode)
    else:
        report = baozi3d.load_bytes(path.name, path.read_bytes(), mode=mode)

    assert isinstance(report, baozi3d.ImportReport)
    assert report.format == format_id
    assert report.scene.validate() is None
    assert isinstance(report.scene.nodes[0], baozi3d.Node)
    if format_id == "bvh":
        assert isinstance(report.scene.animations[0], baozi3d.Animation)
    else:
        assert isinstance(report.scene.meshes[0], baozi3d.Mesh)
    primary = next(asset for asset in report.observed_assets if asset.path == path.name)
    assert isinstance(primary, baozi3d.ObservedAsset)
    assert (primary.status, primary.bytes) == ("loaded", path.stat().st_size)


@pytest.mark.parametrize("from_file", [False, True], ids=["bytes", "file"])
@pytest.mark.parametrize(
    ("attribute", "diagnostic", "exact_error"),
    [("rotation", "gltf-node-rotation", "unit quaternion"),
     ("normal", "gltf-direction-length", "non-unit direction")],
)
def test_gltf_strict_presets(from_file, attribute, diagnostic, exact_error, tmp_path):
    document = json.loads((CORPUS / "gltf_import/triangle_data_uri.gltf").read_bytes())
    document["accessors"][0].update(min=[0, 0, 0], max=[1, 1, 0])
    binary = bytearray(base64.b64decode(document["buffers"][0].pop("uri").split(",", 1)[1]))
    if attribute == "rotation":
        document["nodes"][0]["rotation"] = [0.0, 0.0, 0.0, 0.994]
    else:
        offset = document["bufferViews"][1]["byteOffset"]
        struct.pack_into("<9f", binary, offset, *([0.0, 0.0, 0.994] * 3))
    header = json.dumps(document).encode()
    header += b" " * (-len(header) % 4)
    data = (struct.pack("<4sII", b"glTF", 2, 28 + len(header) + len(binary))
            + struct.pack("<I4s", len(header), b"JSON") + header
            + struct.pack("<I4s", len(binary), b"BIN\0") + binary)
    path = tmp_path / "near-unit.glb"
    path.write_bytes(data)

    def load(**options):
        if from_file:
            return baozi3d.load_file(path, **options)
        return baozi3d.load_bytes(path.name, data, **options)

    for options in ({}, {"gltf_strict_preset": "khronos_validator"}):
        report = load(mode="strict", **options)
        report.scene.validate()
        assert diagnostic in {row.code for row in report.diagnostics}
        if attribute == "normal":
            np.testing.assert_array_equal(report.scene.meshes[0].primitives[0].normals(),
                                          [[0, 0, 1]] * 3)

    with pytest.raises(baozi3d.BaoziImportError, match=exact_error):
        load(mode="strict", gltf_strict_preset="exact")
    with pytest.raises(ValueError, match="gltf_strict_preset requires mode='strict'"):
        load(mode="lenient", gltf_strict_preset="khronos_validator")
    with pytest.raises(ValueError, match="gltf_strict_preset"):
        load(mode="strict", gltf_strict_preset="unknown")


def test_file_sidecars_and_import_diagnostics(tmp_path):
    seed = CORPUS / "obj_import/mtllib_missing.obj"
    data = seed.read_bytes()
    path = tmp_path / seed.name
    path.write_bytes(data)

    for report, status in [
        (baozi3d.load_bytes(path.name, data), "failed"),
        (baozi3d.load_file(str(path)), "missing"),
    ]:
        diagnostics = report.diagnostics
        warning = next(row for row in diagnostics if row.code == "obj.mtl_unavailable")
        diagnostics.clear()
        assert report.has_warnings is True
        assert report.has_errors is False
        assert warning in report.diagnostics
        assert isinstance(warning, baozi3d.Diagnostic)
        assert warning.severity == "warning"
        assert "missing.mtl" in warning.message
        location = warning.location
        assert isinstance(location, baozi3d.SourceLocation)
        assert (location.path, location.line, location.column) == (path.name, 1, 1)
        assert location.byte_span == (0, len(b"mtllib missing.mtl"))
        assert report.scene.diagnostics == []
        sidecar = next(asset for asset in report.observed_assets if asset.path == "missing.mtl")
        assert (sidecar.status, sidecar.bytes) == (status, None)

    mtl = b"newmtl default\nKd 1 0 0\n"
    path.with_name("missing.mtl").write_bytes(mtl)
    report = baozi3d.load_file(path, mode="strict")
    assert report.has_warnings is False
    assert report.has_errors is False
    for name in ("has_warnings", "has_errors"):
        with pytest.raises(AttributeError):
            setattr(report, name, True)
    sidecar = next(asset for asset in report.observed_assets if asset.path == "missing.mtl")
    assert (sidecar.status, sidecar.bytes) == ("loaded", len(mtl))
    material = report.scene.materials[0]
    assert isinstance(material, baozi3d.Material)
    assert (material.id, material.name) == (0, "default")
    assert report.scene.meshes[0].primitives[0].material == material.id


def test_scene_space_known_conventions():
    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb").scene
    space = scene.space
    assert isinstance(space, baozi3d.SceneSpace)
    assert space.handedness == "right"
    assert space.up_axis == "+y"
    assert space.front_axis == "+z"
    assert space.unit_scale_to_meters == 1.0
    assert space.front_face_winding == "ccw"
    assert space.uv_origin == "top_left"
    assert str(space) == "right-handed, +Y up, +Z front, 1 m/unit, CCW, top-left UV"
    assert repr(space).startswith('SceneSpace(handedness="right", up_axis="+y"')
    with pytest.raises(AttributeError):
        scene.space = space
    with pytest.raises(AttributeError):
        space.up_axis = "-y"


def test_scene_space_unknown_conventions():
    space = baozi3d.load_bytes("point.ply", F64_POINT_PLY).scene.space
    assert space.handedness is None
    assert space.up_axis is None
    assert space.front_axis is None
    assert space.unit_scale_to_meters is None
    assert space.front_face_winding is None
    assert space.uv_origin is None
    assert str(space) == "unknown"


@pytest.mark.parametrize(
    ("vertices", "faces", "vertex_count", "triangle_count", "boundary", "watertight", "area", "volume"),
    [
        (b"", b"f 1 2 3\n", 3, 1, 3, False, 0.5, 0.0),
        (
            b"v 0 0 1\n",
            b"f 1 3 2\nf 1 2 4\nf 2 3 4\nf 3 1 4\n",
            4, 4, 0, True, (3 + 3**0.5) / 2, 1 / 6,
        ),
    ],
    ids=["open-triangle", "closed-tetrahedron"],
)
def test_scene_quality(vertices, faces, vertex_count, triangle_count, boundary, watertight, area, volume):
    data = b"v 0 0 0\nv 1 0 0\nv 0 1 0\n" + vertices + faces
    quality = baozi3d.load_bytes("surface.obj", data, mode="strict").scene.quality()
    assert isinstance(quality, baozi3d.MeshQualityReport)
    assert quality.vertex_count == vertex_count
    assert quality.triangle_count == triangle_count
    assert quality.boundary_edges == boundary
    assert quality.non_manifold_edges == 0
    assert quality.non_manifold_vertices == 0
    assert quality.inconsistent_winding_edges == 0
    assert quality.degenerate_triangles == 0
    assert quality.duplicate_triangles == 0
    assert quality.is_watertight is watertight
    assert quality.surface_area == pytest.approx(area)
    assert quality.signed_volume == pytest.approx(volume)
    assert repr(quality).startswith("MeshQualityReport(")
    with pytest.raises(AttributeError):
        quality.boundary_edges = 5


def assert_cached_stream(
    read: Callable[[], NDArray[np.generic] | None],
    expected: ArrayLike,
    dtype: type[np.generic],
) -> NDArray[np.generic]:
    first, second = read(), read()
    assert isinstance(first, np.ndarray)
    assert isinstance(second, np.ndarray)
    target = np.asarray(expected, dtype=dtype)
    assert first.dtype == second.dtype == target.dtype
    assert first.strides == target.strides
    assert first.flags.c_contiguous
    assert not first.flags.owndata
    assert not first.flags.writeable
    assert not second.flags.writeable
    assert first.flags.aligned
    assert first.dtype.isnative
    assert first is not second
    assert np.shares_memory(first, second)
    np.testing.assert_array_equal(first, target)

    owner = first.base
    assert isinstance(owner, _baozi3d.ReadOnlyBuffer)
    assert owner is second.base
    interface = owner.__array_interface__
    pointer, readonly = interface["data"]
    assert pointer > 0 and pointer % first.dtype.alignment == 0
    assert readonly is True
    assert interface["version"] == 3
    assert interface["shape"] == target.shape
    assert interface["typestr"] == target.dtype.str
    interface["shape"] = (first.size,)
    interface["typestr"] = "|u1"
    assert owner.__array_interface__["shape"] == target.shape
    assert owner.__array_interface__["typestr"] == target.dtype.str
    assert not hasattr(owner, "release")
    for attr, value in [("shape", (first.size,)), ("dtype", np.uint8), ("__array_interface__", {})]:
        with pytest.raises(AttributeError):
            setattr(owner, attr, value)

    with pytest.raises(ValueError):
        first.flat[0] = 0
    with pytest.raises(ValueError):
        first.setflags(write=True)
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Setting the shape on a NumPy array", DeprecationWarning)
        first.shape = (1, *first.shape)
    np.testing.assert_array_equal(read(), target)
    return second


def test_mesh_snapshots_share_storage_and_outlive_owners():
    report = baozi3d.load_bytes("triangle.usda", UV_TRIANGLE, mode="strict")
    scene = report.scene
    meshes = scene.meshes
    mesh = meshes.pop()
    assert scene.meshes[0] is mesh
    assert (mesh.id, mesh.name) == (0, "Triangle")
    primitives = mesh.primitives
    primitive = primitives.pop()
    assert isinstance(primitive, baozi3d.Primitive)
    assert mesh.primitives[0] is primitive
    assert (primitive.topology, primitive.vertex_count, primitive.corner_count) == ("triangles", 3, 3)
    assert primitive.material is None
    assert primitive.normal_domain == "vertex"
    assert all(isinstance(uv, baozi3d.TexcoordInfo) for uv in primitive.texcoord_sets)
    assert [(uv.name, uv.domain, uv.components) for uv in primitive.texcoord_sets] == [
        ("st", "corner", 2),
        ("uvw", "vertex", 3),
    ]
    assert primitive.texcoords(set=-1) is None
    assert primitive.texcoords(set=2) is None
    assert primitive.texcoords(set=1 << 100) is None
    with pytest.raises(TypeError):
        primitive.texcoords(set="1")

    del report, scene, mesh
    gc.collect()
    uv0 = [[0, 0], [1, 0], [0, 1]]
    uv1 = [[0, 0, 0.25], [1, 0, 0.5], [0, 1, 0.75]]
    streams = [
        (primitive.positions, TRIANGLE, np.float32),
        (primitive.normals, [[0, 0, 1]] * 3, np.float32),
        (primitive.texcoords, uv0, np.float32),
        (lambda: primitive.texcoords(set=1), uv1, np.float32),
        (primitive.indices, [0, 1, 2], np.uint32),
    ]
    views = [assert_cached_stream(read, values, dtype) for read, values, dtype in streams]
    assert not np.shares_memory(views[2], views[3])
    expected = [values for _, values, _ in streams]
    del streams, primitive
    gc.collect()
    for view, values in zip(views, expected):
        np.testing.assert_array_equal(view, values)


def test_positions_preserve_double_precision_and_missing_streams():
    scene = baozi3d.load_bytes("point.ply", F64_POINT_PLY, mode="strict").scene
    primitive = scene.meshes[0].primitives[0]
    assert primitive.topology == "points"
    assert scene.inspect_features()["PositionsF64"] == ["mesh#0"]
    assert primitive.normals() is None
    assert primitive.tangents() is None
    assert primitive.normal_domain is None
    assert primitive.texcoords() is None
    assert primitive.texcoord_sets == []
    assert primitive.indices() is None
    expected = [[1.000000000000125, 2, 3]]
    positions = assert_cached_stream(primitive.positions, expected, np.float64)
    del scene, primitive
    gc.collect()
    np.testing.assert_array_equal(positions, expected)


def test_unindexed_stl_has_one_normal_per_face():
    scene = baozi3d.load_file(CORPUS / "stl_import/ascii_triangle.stl").scene
    primitive = scene.meshes[0].primitives[0]
    assert primitive.normal_domain == "face"
    assert primitive.indices() is None
    assert primitive.corner_count == 3
    assert_cached_stream(primitive.normals, [[0, 0, 1]], np.float32)


def test_empty_geometry_streams_have_typed_readonly_storage():
    scene = baozi3d.load_bytes("collinear.obj", COLLINEAR_QUAD).scene
    conditioned = scene.condition({"triangulate": True, "unify_vertices": True})
    [primitive] = conditioned.meshes[0].primitives
    assert primitive.vertex_count == 0
    assert primitive.corner_count == 0
    for read, shape, dtype in [(primitive.positions, (0, 3), np.float32), (primitive.indices, (0,), np.uint32)]:
        first, second = read(), read()
        assert first is not second
        assert first.shape == second.shape == shape
        assert first.dtype == second.dtype == dtype
        assert first.base is second.base
        assert isinstance(first.base, _baozi3d.ReadOnlyBuffer)
        pointer, readonly = first.base.__array_interface__["data"]
        assert pointer > 0 and pointer % first.dtype.alignment == 0
        assert readonly and first.flags.aligned and first.flags.c_contiguous
        with pytest.raises(ValueError):
            first.setflags(write=True)


def test_concurrent_first_reads_of_shared_scene_and_mesh():
    scene = baozi3d.load_bytes("triangle.usda", UV_TRIANGLE).scene
    workers = 8
    start, read_stream = threading.Barrier(workers), threading.Barrier(workers)

    def read(_):
        start.wait(timeout=10)
        [mesh] = scene.meshes
        [primitive] = mesh.primitives
        read_stream.wait(timeout=10)
        return mesh, primitive, primitive.positions(), primitive.indices()

    with ThreadPoolExecutor(max_workers=workers) as executor:
        results = list(executor.map(read, range(workers)))

    first_mesh, first_primitive, first_positions, first_indices = results[0]
    assert len({id(positions) for _, _, positions, _ in results}) == workers
    assert len({id(indices) for _, _, _, indices in results}) == workers
    for mesh, primitive, positions, indices in results:
        assert mesh is first_mesh and primitive is first_primitive
        assert positions.base is first_positions.base
        assert indices.base is first_indices.base
        assert not positions.flags.writeable and not indices.flags.writeable
        np.testing.assert_array_equal(positions, TRIANGLE)
        np.testing.assert_array_equal(indices, [0, 1, 2])


@pytest.mark.parametrize("mode", ["root_transform", "bake_geometry"])
def test_conditioning_and_normalization_create_independent_scenes(mode):
    path = CORPUS / "obj_import/quad.obj"
    data = path.read_bytes()
    scene = baozi3d.load_bytes(path.name, data).scene
    original = scene.meshes[0].primitives[0]
    original_positions = original.positions()
    assert original.topology == "polygons"
    assert original.normals() is None

    pipeline = baozi3d.PipelineOptions(triangulate=True, generate_normals=True, generate_bounds=True)
    conditioned = scene.condition(pipeline)
    from_import = baozi3d.load_bytes(path.name, data, pipeline=pipeline).scene
    assert conditioned is not scene
    for edited in (conditioned, from_import):
        primitive = edited.meshes[0].primitives[0]
        assert primitive.topology == "triangles"
        assert primitive.corner_count == 6
        assert primitive.normals() is not None
        edited.validate()

    normalized = conditioned.normalize(anchor="center", target_extent=4.0, mode=mode)
    assert normalized is not conditioned
    normalized.validate()
    fitted_bounds = normalized.compute_bounds()
    assert isinstance(fitted_bounds, baozi3d.Bounds)
    assert fitted_bounds.min == pytest.approx((-2.0, -2.0, 0.0))
    assert fitted_bounds.max == pytest.approx((2.0, 2.0, 0.0))
    for unchanged in (scene, conditioned):
        bounds = unchanged.compute_bounds()
        assert (bounds.min, bounds.max) == ((0.0, 0.0, 0.0), (1.0, 1.0, 0.0))
    assert original.topology == "polygons"
    assert original.normals() is None
    np.testing.assert_array_equal(original_positions, [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]])
    assert np.shares_memory(original.positions(), original_positions)


@pytest.mark.parametrize("extent", [0.0, -1.0, float("nan"), float("inf"), 1e300, 1e-300])
def test_normalize_rejects_invalid_extents(extent):
    scene = baozi3d.load_file(CORPUS / "obj_import/triangle.obj").scene
    with pytest.raises(baozi3d.BaoziPostProcessError, match="target extent") as invalid:
        scene.normalize(anchor="none", target_extent=extent)
    assert invalid.value.code == "postprocess.invalid_data"
    assert invalid.value.diagnostics == []


def test_normalize_without_fit_accepts_an_animated_scene():
    scene = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh").scene
    result = scene.normalize(anchor="none")
    assert result is not scene
    assert [node.local_transform for node in result.nodes] == [node.local_transform for node in scene.nodes]
    assert [clip.id for clip in result.animations] == [0]
    assert result.diagnostics == []


def test_bvh_bakes_a_static_pose():
    scene = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh", mode="strict").scene
    [clip] = scene.animations
    assert (clip.id, clip.duration_seconds, clip.channel_count) == (0, 0.25, 3)
    assert scene.compute_bounds() is None
    before = next(node for node in scene.nodes if node.name == "Hips")
    baked = scene.bake_frame(clip.id, 0.125)
    assert not baked.animations
    assert len(baked.nodes) == len(scene.nodes) == 3
    after = baked.nodes[before.id]
    assert before.local_transform[3] == [0.0, 1.0, 0.0, 1.0]
    assert after.local_transform[3] == pytest.approx([1.0, 3.0, 3.0, 1.0])
    assert scene.nodes[before.id].local_transform == before.local_transform
    assert len(scene.animations) == 1
    baked.validate()


@pytest.mark.parametrize("clip", [-1, 1 << 32, 1 << 100, -(1 << 100)])
def test_bake_out_of_range_clip_is_an_eval_error(clip):
    scene = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh").scene
    with pytest.raises(baozi3d.BaoziEvalError, match="clip index is out of range") as invalid:
        scene.bake_frame(clip, 0.0)
    assert invalid.value.code == "eval.invalid_data"
    assert invalid.value.diagnostics == []
    with pytest.raises(TypeError):
        scene.bake_frame(0.5, 0.0)


def test_node_visibility_and_bake_frame_sample_step_keys():
    fixture = CORPUS / "gltf_import/node_visibility.gltf"
    scene = baozi3d.load_file(fixture, mode="strict").scene
    assert [(node.visible, node.effective_visible) for node in scene.nodes] == [
        (False, False),
        (True, False),
    ]
    for time, visible in [(0.0, False), (0.999, False), (1.0, True)]:
        baked = scene.bake_frame(0, time)
        assert [(node.visible, node.effective_visible) for node in baked.nodes] == [
            (visible, visible),
            (True, visible),
        ]
        assert baked.nodes[1].meshes == [0]
        assert baked.animations == []
    assert not scene.nodes[0].visible


def test_skinned_baking_checks_the_node_limit_after_materialization():
    document = json.loads((CORPUS / "gltf_import/skinned_valid.gltf").read_bytes())
    document["nodes"][2]["translation"] = [1, 0, 0]
    data = json.dumps(document).encode()
    scene = baozi3d.load_bytes("moved-skin.gltf", data).scene
    assert len(scene.bake_frame(0, 0.0).nodes) == len(scene.nodes) + 1
    limited = baozi3d.load_bytes("moved-skin.gltf", data, limits={"max_nodes": len(scene.nodes)}).scene
    with pytest.raises(baozi3d.BaoziLimitExceededError, match="nodes limit exceeded") as error:
        limited.bake_frame(0, 0.0)
    assert error.value.code == "eval.limit_exceeded"
    assert error.value.diagnostics == []


def test_condition_limit_error_keeps_postprocess_diagnostics():
    quad = (CORPUS / "obj_import/quad.obj").read_bytes()
    collinear = COLLINEAR_QUAD.replace(b"f 1 2 3 4", b"f 5 6 7 8")
    data = b"mtllib missing.mtl\n" + quad + b"f 1 2 3 4\nf 1 2 3 4\n" + collinear
    pipeline = baozi3d.PipelineOptions(triangulate=True)
    limits = baozi3d.ImportLimits(max_indices=16)
    scene = baozi3d.load_bytes("quads.obj", data, limits=limits).scene
    with pytest.raises(baozi3d.BaoziLimitExceededError, match="indices limit exceeded") as error:
        scene.condition(pipeline)
    assert error.value.code == "postprocess.limit_exceeded"
    assert [row.code for row in error.value.diagnostics] == ["triangulate"]
    assert scene.meshes[0].primitives[0].corner_count == 16

    with pytest.raises(baozi3d.BaoziLimitExceededError, match="indices limit exceeded") as error:
        baozi3d.load_bytes("quads.obj", data, limits=limits, pipeline=pipeline)
    assert error.value.code == "import.limit_exceeded"
    assert [row.code for row in error.value.diagnostics] == ["obj.mtl_unavailable", "triangulate"]


def test_normalization_checks_limits_after_fitting():
    scene = baozi3d.load_file(CORPUS / "obj_import/triangle.obj", limits={"max_nodes": 1}).scene
    with pytest.raises(baozi3d.BaoziLimitExceededError, match="nodes limit exceeded") as error:
        scene.normalize(target_extent=2.0)
    assert error.value.code == "postprocess.limit_exceeded"
    assert error.value.diagnostics == []
    assert len(scene.nodes) == 1


@pytest.mark.parametrize(
    ("name", "bytes_format", "format_id", "magic"),
    [
        ("triangle.glb", "glb", "gltf", b"glTF"),
        ("triangle.GLB", "glb", "gltf", b"glTF"),
        ("triangle.usdz", "usd", "usd", b"PK\x03\x04"),
    ],
)
def test_export_and_strict_readback(name, bytes_format, format_id, magic, tmp_path):
    scene = baozi3d.load_file(CORPUS / "obj_import/triangle.obj").scene
    result = scene.export_bytes(name)
    assert isinstance(result, baozi3d.ExportBytesResult)
    assert type(result).__module__ == "baozi3d._baozi3d"
    assert result.format == bytes_format
    assert isinstance(result.bytes, bytes)
    assert result.bytes.startswith(magic)
    assert bytes(result) == result.bytes

    path = tmp_path / name
    export = scene.export_file(path)
    assert isinstance(export, baozi3d.ExportReport)
    assert export.format == format_id
    assert export.written_sidecars == []
    assert path.read_bytes().startswith(magic)

    for report in (
        baozi3d.load_bytes(name, result.bytes, mode="strict"),
        baozi3d.load_file(path, mode="strict"),
    ):
        assert report.format == format_id
        report.scene.validate()
        primitive = report.scene.meshes[0].primitives[0]
        assert primitive.vertex_count == primitive.corner_count == 3
        assert {tuple(row) for row in primitive.positions()} == {tuple(row) for row in TRIANGLE}


@pytest.mark.parametrize(
    ("source", "codes"),
    [
        ("point.ply", ["gltf.unknown_space", "gltf.position_precision"]),
        ("point.urdf", ["gltf.position_precision"]),
    ],
)
def test_export_preserves_f64_ply_diagnostics(source, codes, tmp_path):
    (tmp_path / "point.ply").write_bytes(F64_POINT_PLY)
    # A URDF mesh placement supplies scene conventions while retaining the PLY doubles.
    (tmp_path / "point.urdf").write_text(
        '<robot name="point"><link name="base"><visual><geometry>'
        '<mesh filename="point.ply"/>'
        '</geometry></visual></link></robot>',
        encoding="ascii",
    )
    scene = baozi3d.load_file(tmp_path / source, mode="strict").scene
    assert "PositionsF64" in scene.inspect_features()

    result = scene.export_bytes("point.glb")
    report = scene.export_file(tmp_path / "point.glb")
    assert result.format == "glb"
    assert report.format == "gltf"
    assert bytes(result) == result.bytes
    expected = [("warning", code) for code in codes]
    for rows in (result.diagnostics, report.diagnostics):
        assert [(row.severity, row.code) for row in rows] == expected
    for export in (result, report):
        diagnostics = export.diagnostics
        assert diagnostics is not export.diagnostics
        assert diagnostics[0] is export.diagnostics[0]
        diagnostics.clear()
        assert len(export.diagnostics) == len(expected)
        assert export.has_losses is True
        assert export.is_lossless is False
    assert repr(result) == f'ExportBytesResult(format="glb", diagnostics={len(expected)})'

    path = tmp_path / "strict.glb"
    with pytest.raises(baozi3d.BaoziExportError) as memory_error:
        scene.export_bytes(path.name, mode="strict")
    with pytest.raises(baozi3d.BaoziExportError) as file_error:
        scene.export_file(path, mode="strict")
    assert memory_error.value.code == file_error.value.code == codes[0]
    assert not path.exists()


def test_export_bytes_result_is_read_only():
    scene = baozi3d.load_file(CORPUS / "obj_import/triangle.obj").scene
    result = scene.export_bytes("triangle.glb")
    with pytest.raises(TypeError):
        baozi3d.ExportBytesResult()
    for name, value in (
        ("bytes", b""), ("format", "gltf"), ("diagnostics", []),
        ("has_losses", False), ("is_lossless", True),
    ):
        with pytest.raises(AttributeError):
            setattr(result, name, value)


def test_lossless_export_flags(tmp_path):
    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb").scene
    result = scene.export_bytes("triangle.glb", mode="strict")
    report = scene.export_file(tmp_path / "triangle.glb", mode="strict")
    for export in (result, report):
        assert export.diagnostics == []
        assert export.has_losses is False
        assert export.is_lossless is True
        for name in ("has_losses", "is_lossless"):
            with pytest.raises(AttributeError):
                setattr(export, name, False)


def test_export_obj_with_material_sidecar(tmp_path):
    source = tmp_path / "source.obj"
    source.write_bytes((CORPUS / "obj_import/mtllib_missing.obj").read_bytes())
    source.with_name("missing.mtl").write_text("newmtl default\nKd 1 0 0\n", encoding="ascii")
    scene = baozi3d.load_file(source, mode="strict").scene
    destination = tmp_path / "roundtrip.obj"
    report = scene.export_file(destination)
    assert report.format == "obj"
    assert report.written_sidecars == ["roundtrip.mtl"]
    assert destination.read_bytes().startswith(b"mtllib roundtrip.mtl\n")
    assert destination.with_suffix(".mtl").read_bytes().startswith(b"newmtl default\n")
    roundtrip = baozi3d.load_file(destination, mode="strict")
    assert roundtrip.scene.materials[0].name == "default"
    assert roundtrip.scene.meshes[0].primitives[0].material == 0
    assert {asset.path for asset in roundtrip.observed_assets if asset.status == "loaded"} == {
        "roundtrip.obj",
        "roundtrip.mtl",
    }


def test_cancelled_token_is_honored_by_import_scene_operations_and_export(tmp_path):
    source = CORPUS / "obj_import/triangle.obj"
    data = source.read_bytes()
    scene = baozi3d.load_bytes(source.name, data).scene
    animated = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh").scene
    output = tmp_path / "triangle.glb"
    token = baozi3d.CancellationToken()
    assert token.is_cancelled is False
    token.cancel()
    assert token.is_cancelled is True

    for operation, code in (
        (lambda: baozi3d.load_file(source, cancellation=token), "import.cancelled"),
        (lambda: baozi3d.load_bytes(source.name, data, cancellation=token), "import.cancelled"),
        (lambda: scene.condition(cancellation=token), "postprocess.cancelled"),
        (lambda: scene.quality(cancellation=token), "eval.cancelled"),
        (lambda: animated.bake_frame(0, 0.125, cancellation=token), "eval.cancelled"),
        (lambda: scene.export_bytes(output.name, cancellation=token), "export.cancelled"),
        (lambda: scene.export_file(output, cancellation=token), "export.cancelled"),
    ):
        with pytest.raises(baozi3d.BaoziCancelledError) as raised:
            operation()
        assert raised.value.code == code
    assert not output.exists()


def test_progress_and_cross_thread_cancellation():
    source = CORPUS / "obj_import/triangle.obj"
    token = baozi3d.CancellationToken()
    events = []
    report = baozi3d.load_file(source, cancellation=token, on_progress=events.append)
    assert all(isinstance(event, baozi3d.ProgressEvent) for event in events)
    assert any(event.fraction is None for event in events)
    assert (events[-1].stage, events[-1].fraction, events[-1].path) == (
        "complete", 1.0, source.name,
    )
    with pytest.raises(AttributeError):
        events[-1].stage = "other"

    events.clear()
    report.scene.condition({"generate_normals": True}, on_progress=events.append)
    assert len(events) > 1
    assert (events[-1].stage, events[-1].fraction, events[-1].path) == ("complete", 1.0, None)

    events.clear()
    report.scene.export_bytes("triangle.glb", on_progress=events.append)
    assert events[0].stage == "validate"
    assert (events[-1].stage, events[-1].fraction, events[-1].path) == (
        "complete", 1.0, "triangle.glb",
    )

    start = threading.Event()
    with ThreadPoolExecutor(max_workers=1) as pool:
        def cancel():
            assert start.wait(5)
            token.cancel()

        worker = pool.submit(cancel)

        def on_progress(event):
            start.set()
            worker.result(timeout=5)

        with pytest.raises(baozi3d.BaoziCancelledError):
            baozi3d.load_bytes(source.name, source.read_bytes(), cancellation=token,
                               on_progress=on_progress)
    assert token.is_cancelled


@pytest.mark.parametrize("exception", [RuntimeError("stop"), KeyboardInterrupt()])
def test_progress_propagates_original_exception_and_cancels_token(exception, tmp_path):
    source = CORPUS / "obj_import/triangle.obj"
    scene = baozi3d.load_file(source).scene
    output = tmp_path / "triangle.glb"
    for operation in (
        lambda **options: baozi3d.load_bytes(source.name, source.read_bytes(), **options),
        lambda **options: scene.condition({"generate_normals": True}, **options),
        lambda **options: scene.export_bytes(output.name, **options),
        lambda **options: scene.export_file(output, **options),
    ):
        token = baozi3d.CancellationToken()
        calls = 0

        def fail(event):
            nonlocal calls
            calls += 1
            raise exception

        with pytest.raises(type(exception)) as raised:
            operation(cancellation=token, on_progress=fail)
        assert raised.value is exception
        assert calls == 1
        assert token.is_cancelled
    assert not output.exists()


def test_meshopt_compression_and_export_byte_limits(tmp_path):
    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb", pipeline={"generate_normals": True}).scene
    result = scene.export_bytes("triangle.glb", compression="meshopt")
    length = struct.unpack_from("<I", result.bytes, 12)[0]
    assert "EXT_meshopt_compression" in json.loads(result.bytes[20:20 + length])["extensionsUsed"]
    baozi3d.load_bytes("triangle.glb", result.bytes, mode="strict").scene.validate()
    limit = len(result.bytes)
    assert scene.export_bytes("triangle.glb", compression="meshopt", max_output_bytes=limit).bytes == result.bytes
    with pytest.raises(baozi3d.BaoziLimitExceededError) as raised:
        scene.export_bytes("triangle.glb", compression="meshopt", max_output_bytes=limit - 1)
    assert raised.value.code == "export.limit_exceeded"

    path = tmp_path / "triangle.glb"
    path.write_bytes(b"original")
    with pytest.raises(baozi3d.BaoziLimitExceededError):
        scene.export_file(path, compression="meshopt", max_output_bytes=limit - 1)
    assert path.read_bytes() == b"original"
    events = []
    scene.export_file(path, compression="meshopt", max_output_bytes=limit, on_progress=events.append)
    assert path.read_bytes() == result.bytes
    assert [event.stage for event in events].count("publish") == 1
    assert events[-1].stage == "complete"
    for invalid in ("draco", 1):
        with pytest.raises(ValueError, match="compression"):
            scene.export_bytes("triangle.glb", compression=invalid)


def test_file_export_budget_includes_sidecar_bytes(tmp_path):
    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb").scene
    path = tmp_path / "triangle.gltf"
    scene.export_file(path)
    primary_bytes = path.stat().st_size
    sidecar = path.with_suffix(".bin")
    total_bytes = primary_bytes + sidecar.stat().st_size
    path.unlink()
    sidecar.unlink()
    with pytest.raises(baozi3d.BaoziLimitExceededError):
        scene.export_file(path, max_output_bytes=total_bytes - 1)
    assert list(tmp_path.iterdir()) == []

    def cancel_before_publish(event):
        if event.stage == "publish":
            raise KeyboardInterrupt()

    with pytest.raises(KeyboardInterrupt):
        scene.export_file(path, max_output_bytes=total_bytes, on_progress=cancel_before_publish)
    assert list(tmp_path.iterdir()) == []
    assert scene.export_file(path, max_output_bytes=total_bytes).written_sidecars == [sidecar.name]


def test_export_loss_and_diagnostic_truncation_flags(tmp_path):
    scene = baozi3d.load_bytes("point.ply", F64_POINT_PLY, limits={"max_diagnostics": 0}).scene
    for report in (scene.export_bytes("point.glb"), scene.export_file(tmp_path / "point.glb")):
        assert report.loss_occurred is True
        assert report.diagnostics_truncated is True
        assert report.diagnostics == []

    clean = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb").scene.export_bytes("triangle.glb")
    assert clean.loss_occurred is False
    assert clean.diagnostics_truncated is False


def test_inspect_and_convert_example(tmp_path):
    script = Path(__file__).resolve().parents[1] / "examples" / "inspect_and_convert.py"
    run = subprocess.run([sys.executable, script], cwd=tmp_path, capture_output=True, text=True, check=True)
    assert "Scene space" in run.stdout
    assert "MeshQualityReport" in run.stdout
    assert "complete" in run.stderr
    assert list(tmp_path.iterdir()) == []

    inputs = tmp_path / "source"
    inputs.mkdir()
    (inputs / "triangle.obj").write_bytes((CORPUS / "obj_import/triangle.obj").read_bytes())
    output = tmp_path / "converted"
    run = subprocess.run(
        [sys.executable, script, inputs, "--out", output, "--compression", "meshopt", "--json"],
        cwd=tmp_path, capture_output=True, text=True, check=True,
    )
    row, = json.loads(run.stdout)
    assert row["quality"]["triangle_count"] == 1
    assert row["export"]["written_sidecars"] == []
    assert (output / "triangle.glb").read_bytes().startswith(b"glTF")


def test_python_thread_progresses_during_native_import():
    seed = (CORPUS / "stl_import/binary_triangle.stl").read_bytes()
    facets = 250_000
    data = seed[:80] + struct.pack("<I", facets) + seed[84:] * facets
    ready, start, advanced = threading.Event(), threading.Event(), threading.Event()

    def witness():
        ready.set()
        start.wait()
        advanced.set()

    worker = threading.Thread(target=witness, daemon=True)
    interval = sys.getswitchinterval()
    # Prevent periodic GIL handoffs around the call and wake a waiting thread just before it.
    sys.setswitchinterval(60.0)
    try:
        worker.start()
        assert ready.wait(10.0)
        assert not advanced.is_set()
        start.set()
        report = baozi3d.load_bytes("many-facets.stl", data, mode="strict")
        assert advanced.is_set(), "the waiting Python thread did not run during import"
    finally:
        sys.setswitchinterval(interval)
        start.set()
        worker.join(timeout=10.0)

    assert report.scene.meshes[0].primitives[0].corner_count == 3 * facets


def test_structured_errors():
    obj = CORPUS / "obj_import/triangle.obj"
    invalid = (CORPUS / "obj_import/malformed_face.obj").read_bytes()
    with pytest.raises(baozi3d.BaoziImportError) as malformed:
        baozi3d.load_bytes("malformed.obj", invalid, mode="strict")
    with pytest.raises(baozi3d.BaoziLimitExceededError) as limited:
        baozi3d.load_bytes(obj.name, obj.read_bytes(), limits=baozi3d.ImportLimits(max_file_bytes=1))

    scene = baozi3d.load_file(obj).scene
    with pytest.raises(baozi3d.BaoziExportError) as export:
        scene.export_bytes("no-exporter.unknown")
    with pytest.raises(baozi3d.BaoziEvalError) as evaluation:
        scene.bake_frame(0, 0.0)
    animated = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh").scene
    with pytest.raises(baozi3d.BaoziPostProcessError) as postprocess:
        animated.normalize(mode="bake_geometry")

    for error, code in [
        (malformed.value, "import.invalid_data"),
        (limited.value, "import.limit_exceeded"),
        (export.value, "export.unknown_format"),
        (evaluation.value, "eval.invalid_data"),
        (postprocess.value, "postprocess.invalid_data"),
    ]:
        assert isinstance(error, baozi3d.BaoziError)
        assert isinstance(error, Exception)
        assert error.code == code
        assert isinstance(error.diagnostics, list)
        assert all(isinstance(row, baozi3d.Diagnostic) for row in error.diagnostics)
    assert issubclass(baozi3d.BaoziValidationError, baozi3d.BaoziError)
    assert issubclass(baozi3d.BaoziCancelledError, baozi3d.BaoziError)


def test_import_validation_has_a_structured_error():
    document = json.loads((CORPUS / "gltf_import/triangle_data_uri.gltf").read_bytes())
    document["images"] = [{"uri": "data:image/png;base64,"}]
    document["textures"] = [{"source": 0}]
    document["materials"] = [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}]
    document["meshes"][0]["primitives"][0]["material"] = 0
    with pytest.raises(baozi3d.BaoziValidationError, match="invalid image 0") as invalid:
        baozi3d.load_bytes("empty-texture.gltf", json.dumps(document).encode())
    assert invalid.value.code == "import.validation"
    assert isinstance(invalid.value.diagnostics, list)


@pytest.mark.parametrize(
    "name",
    [
        "BaoziError",
        "BaoziImportError",
        "BaoziValidationError",
        "BaoziPostProcessError",
        "BaoziEvalError",
        "BaoziExportError",
        "BaoziLimitExceededError",
        "BaoziCancelledError",
    ],
)
def test_direct_native_exceptions_have_independent_defaults(name):
    exception = getattr(_baozi3d, name)
    assert exception is getattr(baozi3d, name)
    assert exception.__module__ == "baozi3d"
    first, second = exception("message", 42), exception()
    assert isinstance(first, baozi3d.BaoziError)
    assert first.args == ("message", 42)
    assert first.code == second.code == ""
    assert first.diagnostics == second.diagnostics == []
    assert first.diagnostics is not second.diagnostics


@pytest.mark.parametrize(
    ("options", "exception"),
    [
        ({"mode": "permissive"}, ValueError),
        ({"limits": {"max_faces": 1}}, ValueError),
        ({"pipeline": {"triangulate": "yes"}}, TypeError),
        ({"pipeline": {"unknown_pass": True}}, ValueError),
        ({"limits": {"max_vertices": "many"}}, TypeError),
        ({"limits": {"max_file_bytes": True}}, TypeError),
        ({"limits": {"max_diagnostics": False}}, TypeError),
    ],
)
def test_invalid_import_options(options, exception):
    with pytest.raises(exception):
        baozi3d.load_file(CORPUS / "obj_import/triangle.obj", **options)


def test_byte_import_rejects_boolean_limits():
    with pytest.raises(TypeError, match="max_vertices"):
        baozi3d.load_bytes("collinear.obj", COLLINEAR_QUAD, limits={"max_vertices": True})


def test_concise_representations(tmp_path):
    obj = baozi3d.load_file(CORPUS / "obj_import/mtllib_missing.obj")
    warning = next(row for row in obj.diagnostics if row.code == "obj.mtl_unavailable")
    uv_scene = baozi3d.load_bytes("triangle.usda", UV_TRIANGLE).scene
    mesh = uv_scene.meshes[0]
    primitive = mesh.primitives[0]
    animation = baozi3d.load_file(CORPUS / "bvh_import/motion.bvh").scene.animations[0]
    material = baozi3d.load_file(CORPUS / "gltf_import/skinned_valid.gltf").scene.materials[0]
    export = obj.scene.export_file(tmp_path / "triangle.glb")
    export_bytes = obj.scene.export_bytes("triangle.glb")
    for value in (
        obj, obj.observed_assets[0], warning, warning.location, uv_scene, uv_scene.nodes[0],
        uv_scene.compute_bounds(), mesh, primitive, primitive.texcoord_sets[0], animation,
        material, export, export_bytes,
    ):
        text = repr(value)
        assert text.startswith(f"{type(value).__name__}(") and text.endswith(")")
        assert " object at " not in text


def run_in_fresh_interpreter(source):
    subprocess.run(
        [sys.executable, "-c", textwrap.dedent(source), UV_TRIANGLE.decode("ascii")],
        check=True,
        timeout=30,
    )


def test_numpy_import_is_lazy_retryable_reentrant_and_cached():
    run_in_fresh_interpreter("""
        import builtins
        import sys

        import pytest

        original_import = builtins.__import__
        attempts = []

        def block(name, *args, **kwargs):
            if name == "numpy":
                attempts.append(name)
                raise ModuleNotFoundError("numpy unavailable", name=name)
            return original_import(name, *args, **kwargs)

        builtins.__import__ = block
        import baozi3d

        data = sys.argv[1].encode("ascii")
        mesh = baozi3d.load_bytes("triangle.usda", data).scene.meshes[0]
        [primitive] = mesh.primitives
        assert primitive.vertex_count == 3
        assert primitive.texcoords(set=99) is None
        assert attempts == []
        with pytest.raises(ImportError, match="NumPy") as unavailable:
            primitive.positions()
        assert isinstance(unavailable.value.__cause__, ModuleNotFoundError)
        assert attempts == ["numpy"]

        reentered = False

        def reenter(name, *args, **kwargs):
            global reentered
            if name == "numpy" and not reentered:
                reentered = True
                assert mesh.primitives[0] is primitive
                with pytest.raises(ImportError, match="reentrant NumPy"):
                    primitive.positions()
            return original_import(name, *args, **kwargs)

        builtins.__import__ = reenter
        assert primitive.positions().shape == (3, 3)
        assert reentered
        import numpy

        def broken(*args, **kwargs):
            raise AssertionError("used numpy.asarray after it was replaced")

        numpy.asarray = broken
        builtins.__import__ = block
        fresh = baozi3d.load_bytes("triangle.usda", data).scene.meshes[0].primitives[0]
        assert fresh.positions().shape == (3, 3)
        assert primitive.normals().shape == (3, 3)
        assert attempts == ["numpy"]
    """)


def test_numpy_import_preserves_base_exceptions_and_can_retry():
    run_in_fresh_interpreter("""
        import builtins
        import sys

        import pytest

        import baozi3d

        primitive = baozi3d.load_bytes("triangle.usda", sys.argv[1].encode()).scene.meshes[0].primitives[0]
        original_import = builtins.__import__
        for failure in (KeyboardInterrupt("cancel NumPy import"), SystemExit(42)):
            def interrupt(name, *args, **kwargs):
                if name == "numpy":
                    raise failure
                return original_import(name, *args, **kwargs)

            builtins.__import__ = interrupt
            with pytest.raises(type(failure)) as caught:
                primitive.positions()
            assert caught.value is failure

        builtins.__import__ = original_import
        assert primitive.positions().shape == (3, 3)
    """)


def test_numpy_accessor_lookup_recovers_after_failures():
    run_in_fresh_interpreter("""
        import builtins
        import sys

        import numpy
        import pytest

        import baozi3d

        primitive = baozi3d.load_bytes("triangle.usda", sys.argv[1].encode()).scene.meshes[0].primitives[0]
        numpy.asarray = None
        with pytest.raises(ImportError, match="numpy.asarray") as invalid:
            primitive.positions()
        assert isinstance(invalid.value.__cause__, TypeError)

        original_getattr = numpy.__getattr__
        del numpy.asarray

        def broken(name):
            if name == "asarray":
                raise RuntimeError("asarray getter failed")
            return original_getattr(name)

        numpy.__getattr__ = broken
        with pytest.raises(ImportError, match="numpy.asarray") as invalid:
            primitive.positions()
        assert isinstance(invalid.value.__cause__, RuntimeError)
        numpy.__getattr__ = original_getattr

        original_import = builtins.__import__

        def block_fallback(name, *args, **kwargs):
            if name in {"numpy._core.multiarray", "numpy.core.multiarray"}:
                raise ModuleNotFoundError("NumPy fallback unavailable", name=name)
            return original_import(name, *args, **kwargs)

        builtins.__import__ = block_fallback
        with pytest.raises(ImportError, match="numpy.asarray") as invalid:
            primitive.positions()
        assert isinstance(invalid.value.__cause__, ModuleNotFoundError)
        builtins.__import__ = original_import

        # A NumPy version may expose asarray through its multiarray implementation.
        assert primitive.positions().shape == (3, 3)
    """)


@pytest.mark.parametrize("preset,up,front,scale,winding", [
    ("gltf", "+y", "+z", 1, "ccw"), ("wgpu", "+y", "-z", 1, "ccw"),
    ("unity", "+y", "+z", 1, "cw"), ("unreal", "+z", "+x", .01, "cw"),
    ("blender", "+z", "-y", 1, "ccw"), ("vulkan", "+y", "-z", 1, "ccw"),
    ("directx", "+y", "+z", 1, "cw"), ("opengl", "+y", "-z", 1, "ccw"),
    ("maya", "+y", "-z", .01, "ccw"), ("godot", "+y", "-z", 1, "cw"),
    ("cad", "+z", "-y", .001, "ccw"), ("z_up", "+z", "-y", 1, "ccw"),
])
def test_target_space_converts_on_import_and_condition(preset, up, front, scale, winding):
    path = CORPUS / "gltf_import/triangle.glb"
    original = baozi3d.load_file(path).scene
    pipeline = baozi3d.PipelineOptions(target_space=preset)
    for scene in [original.condition(pipeline), baozi3d.load_bytes(path.name, path.read_bytes(), pipeline=pipeline).scene]:
        space = scene.space
        assert (space.up_axis, space.front_axis, space.unit_scale_to_meters, space.front_face_winding) == (
            up, front, scale, winding)
        scene.validate()
    assert original.space.front_axis == "+z"


def test_tangent_stream_is_cached_read_only_and_survives_owner():
    scene = baozi3d.load_bytes("triangle.usda", UV_TRIANGLE).scene
    with pytest.raises(ValueError, match="target_space"):
        scene.condition({"target_space": "unknown"})
    primitive = scene.condition({"generate_tangents": True}).meshes[0].primitives[0]
    assert primitive.tangent_domain == "corner"
    assert scene.meshes[0].primitives[0].tangent_domain is None
    view = primitive.tangents()
    assert view.shape == (3, 4)
    expected = view.copy()
    np.testing.assert_allclose(expected[:, :3], [[1, 0, 0]] * 3)
    np.testing.assert_array_equal(np.abs(expected[:, 3]), np.ones(3))
    result = assert_cached_stream(primitive.tangents, expected, np.float32)
    del primitive, scene, view
    gc.collect()
    np.testing.assert_array_equal(result, expected)


def test_mapping_limits_count_repeated_items_and_utf8_bytes():
    from itertools import repeat

    class Endless(dict):
        def items(self):
            return repeat(next(iter(super().items())))

    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb", limits={"max_nodes": 10}).scene
    with pytest.raises(baozi3d.BaoziLimitExceededError, match="joint values"):
        scene.evaluate_joint_pose(Endless(joint=0))
    with pytest.raises(baozi3d.BaoziLimitExceededError, match="joint values"):
        scene.evaluate_joint_pose({"雪" * 1_500_000: 0})
    # Zero custom-property budget must not block valid joint pose inputs.
    no_props = baozi3d.load_file(
        CORPUS / "gltf_import/triangle.glb",
        limits={"max_custom_property_bytes": 0},
    ).scene
    assert len(no_props.evaluate_joint_pose({})) >= 0
    for options in [Endless(source_set=0), {"destination": "雪" * 22_000}]:
        with pytest.raises(ValueError, match="budget"):
            scene.condition(pack_uvs=options)


def test_mating_exemptions_generator_stops_immediately_on_deep_memory_limit():
    scene = baozi3d.load_file(CORPUS / "gltf_import/triangle.glb").scene
    emitted = 0
    big = baozi3d.ContactMatingExemption(
        target_leaf_nodes=[0],
        child_leaf_nodes=[0],
        reference_node=0,
        plane_point_local=(0.0, 0.0, 0.0),
        plane_normal_local=(0.0, 0.0, 1.0),
        u_axis_local=(1.0, 0.0, 0.0),
        v_axis_local=(0.0, 1.0, 0.0),
        footprint_min_uv=(0.0, 0.0),
        footprint_max_uv=(1.0, 1.0),
        expected_gap_meters=0.0,
        label="x" * (1024 * 1024),
    )

    def endless_big_exemptions():
        nonlocal emitted
        while True:
            emitted += 1
            yield big

    with pytest.raises(baozi3d.BaoziLimitExceededError, match="contact mating exemptions"):
        scene.audit(
            check_contacts=True,
            mating_exemptions=endless_big_exemptions(),
        )
    assert emitted <= 65


def test_pipeline_options_have_runtime_type_hints():
    hints = get_type_hints(baozi3d.PipelineOptions)
    assert hints["pack_uvs"] == Union[baozi3d.PackUvsOptions, bool, None]


def test_pack_uvs_preserves_bound_uvs_and_rejects_their_replacement():
    path = CORPUS / "gltf_import/skinned_valid.gltf"
    original = baozi3d.load_file(path).scene
    source = original.meshes[0].primitives[0].texcoords()
    options = baozi3d.PackUvsOptions(source_set=0, destination="auto", padding_px=4, target_resolution=128,
                                     scope="global_scene", texel_density="preserve_relative", allow_rotation=False)
    packed = original.condition(pack_uvs=options).meshes[0].primitives[0]
    assert len(original.meshes[0].primitives[0].texcoord_sets) == 1
    assert len(packed.texcoord_sets) == 2
    np.testing.assert_array_equal(packed.texcoords(), source)
    atlas = packed.texcoords(set=1)
    assert np.all((atlas >= 4 / 128) & (atlas <= 1 - 4 / 128))
    for report in (baozi3d.load_bytes(path.name, path.read_bytes(), pipeline={"pack_uvs": options}),
                   baozi3d.load_file(path, pack_uvs=options)):
        np.testing.assert_array_equal(report.scene.meshes[0].primitives[0].texcoords(set=1), atlas)
    with pytest.raises(baozi3d.BaoziPostProcessError, match="sampled"):
        original.condition(pack_uvs={"destination": "replace:0"})


def test_pack_uvs_procedural_replacement_and_pipeline_order():
    original = baozi3d.model.Solid.box((2, 2, 2)).compile().scene
    stages = []
    packed = original.condition({"generate_tangents": True}, pack_uvs={"destination": "replace:0"},
                                on_progress=lambda event: stages.append(event.stage))
    assert stages.index("pack_uvs") < stages.index("generate_tangents")
    source = original.meshes[0].primitives[0]
    target = packed.meshes[0].primitives[0]
    assert len(target.texcoord_sets) == len(source.texcoord_sets) == 1
    assert np.all((target.texcoords() >= 0) & (target.texcoords() <= 1))
    assert not np.array_equal(target.texcoords(), source.texcoords())
    for options in [True, {"destination": "new:1"}]:
        assert len(original.condition(pack_uvs=options).meshes[0].primitives[0].texcoord_sets) == 2
    assert len(original.condition(pack_uvs=False).meshes[0].primitives[0].texcoord_sets) == 1
    with pytest.raises(ValueError, match="destination"):
        original.condition(pack_uvs={"destination": "replace:-1"})
