from __future__ import annotations

import builtins
import gc
import json
import struct
import sys
import threading
import warnings
from pathlib import Path
from typing import Callable

import numpy as np
import pytest
from numpy.typing import ArrayLike, NDArray

import baozi

CORPUS = Path(__file__).resolve().parents[3] / "fuzz" / "corpus"
TRIANGLE = [[0, 0, 0], [1, 0, 0], [0, 1, 0]]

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
        report = baozi.load_file(path, mode=mode)
    else:
        report = baozi.load_bytes(path.name, path.read_bytes(), mode=mode)

    assert isinstance(report, baozi.ImportReport)
    assert report.format == format_id
    assert report.scene.validate() is None
    assert isinstance(report.scene.nodes[0], baozi.Node)
    if format_id == "bvh":
        assert isinstance(report.scene.animations[0], baozi.Animation)
    else:
        assert isinstance(report.scene.meshes[0], baozi.Mesh)
    primary = next(asset for asset in report.observed_assets if asset.path == path.name)
    assert isinstance(primary, baozi.ObservedAsset)
    assert (primary.status, primary.bytes) == ("loaded", path.stat().st_size)


def test_file_sidecars_and_import_diagnostics(tmp_path):
    seed = CORPUS / "obj_import/mtllib_missing.obj"
    data = seed.read_bytes()
    path = tmp_path / seed.name
    path.write_bytes(data)

    for report, status in [
        (baozi.load_bytes(path.name, data), "failed"),
        (baozi.load_file(str(path)), "missing"),
    ]:
        warning = next(row for row in report.diagnostics if row.code == "obj.mtl_unavailable")
        assert isinstance(warning, baozi.Diagnostic)
        assert warning.severity == "warning"
        assert "missing.mtl" in warning.message
        location = warning.location
        assert isinstance(location, baozi.SourceLocation)
        assert (location.path, location.line, location.column) == (path.name, 1, 1)
        assert location.byte_span == (0, len(b"mtllib missing.mtl"))
        assert report.scene.diagnostics == []
        sidecar = next(asset for asset in report.observed_assets if asset.path == "missing.mtl")
        assert (sidecar.status, sidecar.bytes) == (status, None)

    mtl = b"newmtl default\nKd 1 0 0\n"
    path.with_name("missing.mtl").write_bytes(mtl)
    report = baozi.load_file(path, mode="strict")
    sidecar = next(asset for asset in report.observed_assets if asset.path == "missing.mtl")
    assert (sidecar.status, sidecar.bytes) == ("loaded", len(mtl))
    material = report.scene.materials[0]
    assert isinstance(material, baozi.Material)
    assert (material.id, material.name) == (0, "default")
    assert report.scene.meshes[0].primitives[0].material == material.id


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
    assert first is not second
    assert np.shares_memory(first, second)
    np.testing.assert_array_equal(first, target)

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
    report = baozi.load_bytes("triangle.usda", UV_TRIANGLE, mode="strict")
    scene = report.scene
    meshes = scene.meshes
    mesh = meshes.pop()
    assert scene.meshes[0] is mesh
    assert (mesh.id, mesh.name) == (0, "Triangle")
    primitives = mesh.primitives
    primitive = primitives.pop()
    assert isinstance(primitive, baozi.Primitive)
    assert mesh.primitives[0] is primitive
    assert (primitive.topology, primitive.vertex_count, primitive.corner_count) == ("triangles", 3, 3)
    assert primitive.material is None
    assert primitive.normal_domain == "vertex"
    assert all(isinstance(uv, baozi.TexcoordInfo) for uv in primitive.texcoord_sets)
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
    data = b"""ply
format ascii 1.0
element vertex 1
property double x
property double y
property double z
end_header
1.000000000000125 2 3
"""
    scene = baozi.load_bytes("point.ply", data, mode="strict").scene
    primitive = scene.meshes[0].primitives[0]
    assert primitive.topology == "points"
    assert scene.inspect_features()["PositionsF64"] == ["mesh#0"]
    assert primitive.normals() is None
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
    scene = baozi.load_file(CORPUS / "stl_import/ascii_triangle.stl").scene
    primitive = scene.meshes[0].primitives[0]
    assert primitive.normal_domain == "face"
    assert primitive.indices() is None
    assert primitive.corner_count == 3
    assert_cached_stream(primitive.normals, [[0, 0, 1]], np.float32)


@pytest.mark.parametrize("mode", ["root_transform", "bake_geometry"])
def test_conditioning_and_normalization_create_independent_scenes(mode):
    path = CORPUS / "obj_import/quad.obj"
    data = path.read_bytes()
    scene = baozi.load_bytes(path.name, data).scene
    original = scene.meshes[0].primitives[0]
    original_positions = original.positions()
    assert original.topology == "polygons"
    assert original.normals() is None

    pipeline = baozi.PipelineOptions(triangulate=True, generate_normals=True, generate_bounds=True)
    conditioned = scene.condition(pipeline)
    from_import = baozi.load_bytes(path.name, data, pipeline=pipeline).scene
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
    assert isinstance(fitted_bounds, baozi.Bounds)
    assert fitted_bounds.min == pytest.approx((-2.0, -2.0, 0.0))
    assert fitted_bounds.max == pytest.approx((2.0, 2.0, 0.0))
    for unchanged in (scene, conditioned):
        bounds = unchanged.compute_bounds()
        assert (bounds.min, bounds.max) == ((0.0, 0.0, 0.0), (1.0, 1.0, 0.0))
    assert original.topology == "polygons"
    assert original.normals() is None
    np.testing.assert_array_equal(original_positions, [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]])
    assert np.shares_memory(original.positions(), original_positions)


def test_bvh_bakes_a_static_pose():
    scene = baozi.load_file(CORPUS / "bvh_import/motion.bvh", mode="strict").scene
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


def test_skinned_baking_checks_the_node_limit_after_materialization():
    document = json.loads((CORPUS / "gltf_import/skinned_valid.gltf").read_bytes())
    document["nodes"][2]["translation"] = [1, 0, 0]
    data = json.dumps(document).encode()
    scene = baozi.load_bytes("moved-skin.gltf", data).scene
    assert len(scene.bake_frame(0, 0.0).nodes) == len(scene.nodes) + 1
    limited = baozi.load_bytes("moved-skin.gltf", data, limits={"max_nodes": len(scene.nodes)}).scene
    with pytest.raises(baozi.BaoziLimitExceededError, match="nodes limit exceeded"):
        limited.bake_frame(0, 0.0)


@pytest.mark.parametrize(
    ("name", "format_id", "magic"),
    [("triangle.glb", "gltf", b"glTF"), ("triangle.usdz", "usd", b"PK\x03\x04")],
)
def test_export_and_strict_readback(name, format_id, magic, tmp_path):
    scene = baozi.load_file(CORPUS / "obj_import/triangle.obj").scene
    encoded = scene.export_bytes(name)
    assert isinstance(encoded, bytes)
    assert encoded.startswith(magic)

    path = tmp_path / name
    export = scene.export_file(path)
    assert isinstance(export, baozi.ExportReport)
    assert export.format == format_id
    assert export.written_sidecars == []
    assert path.read_bytes().startswith(magic)

    for report in (baozi.load_bytes(name, encoded, mode="strict"), baozi.load_file(path, mode="strict")):
        assert report.format == format_id
        report.scene.validate()
        primitive = report.scene.meshes[0].primitives[0]
        assert primitive.vertex_count == primitive.corner_count == 3
        assert {tuple(row) for row in primitive.positions()} == {tuple(row) for row in TRIANGLE}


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
        report = baozi.load_bytes("many-facets.stl", data, mode="strict")
        assert advanced.is_set(), "the waiting Python thread did not run during import"
    finally:
        sys.setswitchinterval(interval)
        start.set()
        worker.join(timeout=10.0)

    assert report.scene.meshes[0].primitives[0].corner_count == 3 * facets


def test_structured_errors():
    obj = CORPUS / "obj_import/triangle.obj"
    invalid = (CORPUS / "obj_import/malformed_face.obj").read_bytes()
    with pytest.raises(baozi.BaoziImportError) as malformed:
        baozi.load_bytes("malformed.obj", invalid, mode="strict")
    with pytest.raises(baozi.BaoziLimitExceededError) as limited:
        baozi.load_bytes(obj.name, obj.read_bytes(), limits=baozi.ImportLimits(max_file_bytes=1))

    scene = baozi.load_file(obj).scene
    with pytest.raises(baozi.BaoziExportError) as export:
        scene.export_bytes("no-exporter.unknown")
    with pytest.raises(baozi.BaoziEvalError) as evaluation:
        scene.bake_frame(0, 0.0)
    animated = baozi.load_file(CORPUS / "bvh_import/motion.bvh").scene
    with pytest.raises(baozi.BaoziPostProcessError) as postprocess:
        animated.normalize(mode="bake_geometry")

    for error, code in [
        (malformed.value, "import.invalid_data"),
        (limited.value, "import.limit_exceeded"),
        (export.value, "export.unknown_format"),
        (evaluation.value, "eval.invalid_data"),
        (postprocess.value, "postprocess.invalid_data"),
    ]:
        assert isinstance(error, baozi.BaoziError)
        assert isinstance(error, Exception)
        assert error.code == code
        assert isinstance(error.diagnostics, list)
        assert all(isinstance(row, baozi.Diagnostic) for row in error.diagnostics)
    assert issubclass(baozi.BaoziValidationError, baozi.BaoziError)
    assert issubclass(baozi.BaoziCancelledError, baozi.BaoziError)


@pytest.mark.parametrize(
    ("options", "exception"),
    [
        ({"mode": "permissive"}, ValueError),
        ({"limits": {"max_faces": 1}}, ValueError),
        ({"pipeline": {"triangulate": "yes"}}, TypeError),
        ({"pipeline": {"unknown_pass": True}}, ValueError),
        ({"limits": {"max_vertices": "many"}}, TypeError),
    ],
)
def test_invalid_import_options(options, exception):
    with pytest.raises(exception):
        baozi.load_file(CORPUS / "obj_import/triangle.obj", **options)
def test_cached_index_layout_survives_metadata_edits_to_the_buffer_owner():
    primitive = baozi.load_bytes("triangle.usda", UV_TRIANGLE).scene.meshes[0].primitives[0]
    indices = primitive.indices()
    owner = indices.base
    if isinstance(owner, memoryview):
        owner = owner.obj
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", "Setting the dtype on a NumPy array", DeprecationWarning)
        owner.dtype = np.int32
    assert primitive.indices().dtype == np.uint32
    np.testing.assert_array_equal(indices, primitive.indices())


def test_reentrant_numpy_import_cannot_lock_mesh_preparation(monkeypatch):
    mesh = baozi.load_bytes("triangle.usda", UV_TRIANGLE).scene.meshes[0]
    original_import = builtins.__import__
    reentered = False

    def reenter(name, *args, **kwargs):
        nonlocal reentered
        if name == "numpy" and not reentered:
            reentered = True
            with pytest.raises(RuntimeError, match="reentrant mesh stream preparation"):
                mesh.primitives
        return original_import(name, *args, **kwargs)

    monkeypatch.setattr(builtins, "__import__", reenter)
    assert mesh.primitives[0].positions().shape == (3, 3)
    assert reentered
