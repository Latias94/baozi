"""Static type-checking fixture for the public Python package."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal, Mapping, Optional, Union

import numpy as np
from numpy.typing import NDArray
from typing_extensions import assert_type

from baozi3d import (
    Animation,
    AuditFinding,
    AuditMetrics,
    AuditReport,
    AuditTarget,
    BaoziError,
    BaoziInvalidInputError,
    BaoziSessionError,
    Bounds,
    CancellationToken,
    ContactAuditReport,
    ContactBody,
    ContactClassification,
    ContactDiagnostics,
    ContactMatingExemption,
    ContactPairReport,
    ContactStatusCounts,
    ContactUnknownReason,
    Diagnostic,
    ExportBytesResult,
    ExportReport,
    GltfStrictPreset,
    ImageAuditEntry,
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
    Session,
    SourceLocation,
    TexcoordInfo,
    load_bytes,
    load_file,
)
from baozi3d._baozi3d import ReadOnlyBuffer
from baozi3d._typing import ParamValue

if TYPE_CHECKING:
    ReadOnlyBuffer()  # type: ignore[call-arg]
    ExportBytesResult()  # type: ignore[call-arg]


def smoke(path: Path, data: bytes) -> None:
    limits = ImportLimits(max_file_bytes=4_000_000, max_asset_observation_bytes=8_192)
    pipeline: PipelineOptions = {"triangulate": True, "generate_normals": True, "target_space": "wgpu"}
    token = CancellationToken()
    assert_type(token.is_cancelled, bool)

    def progress(event: ProgressEvent) -> None:
        assert_type(event.stage, str)
        assert_type(event.fraction, Optional[float])
        assert_type(event.path, Optional[str])

    report = assert_type(load_file(path, mode="strict", limits=limits, cancellation=token), ImportReport)
    preset: GltfStrictPreset = "exact"
    assert_type(load_file(path, mode="strict", gltf_strict_preset=preset), ImportReport)
    assert_type(load_bytes("triangle.glb", data, mode="strict", gltf_strict_preset="khronos_validator"), ImportReport)
    assert_type(load_file(path, include_collision_geometry=True), ImportReport)
    assert_type(load_bytes("arm.urdf", data, include_collision_geometry=True), ImportReport)
    if TYPE_CHECKING:
        load_file(path, mode="strict", gltf_strict_preset="permissive")  # type: ignore[arg-type]
    assert_type(load_bytes("triangle.obj", data, pipeline=pipeline, on_progress=progress), ImportReport)
    assert_type(report.format, str)
    assert_type(report.diagnostics, list[Diagnostic])
    assert_type(report.observed_assets, list[ObservedAsset])
    assert_type(report.has_warnings, bool)
    assert_type(report.has_errors, bool)
    for diagnostic in report.diagnostics:
        assert_type(diagnostic.severity, Literal["info", "warning", "error"])
        assert_type(diagnostic.location, Optional[SourceLocation])
        if diagnostic.location is not None:
            assert_type(diagnostic.location.byte_span, Optional[tuple[int, int]])
    for asset in report.observed_assets:
        assert_type(asset.status, Literal["loaded", "missing", "failed"])
        assert_type(asset.bytes, Optional[int])

    scene = assert_type(report.scene, Scene)
    assert_type(scene.meshes, list[Mesh])
    assert_type(scene.nodes, list[Node])
    assert_type(scene.materials, list[Material])
    assert_type(scene.animations, list[Animation])
    assert_type(scene.diagnostics, list[Diagnostic])
    space = assert_type(scene.space, SceneSpace)
    assert_type(space.handedness, Optional[Literal["left", "right"]])
    assert_type(space.up_axis, Optional[Literal["+x", "-x", "+y", "-y", "+z", "-z"]])
    assert_type(space.front_axis, Optional[Literal["+x", "-x", "+y", "-y", "+z", "-z"]])
    assert_type(space.unit_scale_to_meters, Optional[float])
    assert_type(space.front_face_winding, Optional[Literal["ccw", "cw"]])
    assert_type(space.uv_origin, Optional[Literal["top_left", "bottom_left"]])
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

    report_at_pose = assert_type(scene.audit(target="web", pose_at=.25, clip="spin", cancellation=token), AuditReport)
    assert_type(report_at_pose.target, AuditTarget)
    assert_type(report_at_pose.pose_at, Optional[float])
    assert_type(report_at_pose.clip_index, Optional[int])
    assert_type(report_at_pose.clip_name, Optional[str])
    assert_type(report_at_pose.metrics, AuditMetrics)
    assert_type(report_at_pose.metrics.bounds_min_meters, Optional[tuple[float, float, float]])
    assert_type(report_at_pose.images, tuple[ImageAuditEntry, ...])
    assert_type(report_at_pose.findings, tuple[AuditFinding, ...])
    assert_type(report_at_pose.warning_count, int)
    assert_type(report_at_pose.has_errors, bool)

    for node in scene.nodes:
        assert_type(node.local_transform, list[list[float]])
        assert_type(node.meshes, list[int])
    for material in scene.materials:
        assert_type(material.base_color, Optional[tuple[float, float, float, float]])

    for mesh in scene.meshes:
        assert_type(mesh.primitives, list[Primitive])
        for primitive in mesh.primitives:
            positions = assert_type(primitive.positions(), Union[NDArray[np.float32], NDArray[np.float64]])
            owner = positions.base
            if isinstance(owner, ReadOnlyBuffer):
                interface = owner.__array_interface__
                assert_type(interface["data"], tuple[int, Literal[True]])
                assert_type(interface["shape"], Union[tuple[int], tuple[int, int]])
                assert_type(interface["version"], Literal[3])
            assert_type(primitive.normals(), Optional[NDArray[np.float32]])
            assert_type(primitive.tangents(), Optional[NDArray[np.float32]])
            assert_type(primitive.normal_domain, Optional[Literal["vertex", "corner", "face", "unknown"]])
            assert_type(primitive.tangent_domain, Optional[Literal["vertex", "corner", "face", "unknown"]])
            assert_type(primitive.texcoords(set=1), Optional[NDArray[np.float32]])
            assert_type(primitive.texcoord_sets, list[TexcoordInfo])
            for texcoord in primitive.texcoord_sets:
                assert_type(texcoord.components, Literal[2, 3])
                assert_type(texcoord.domain, Literal["vertex", "corner", "face", "unknown"])
            assert_type(primitive.indices(), Optional[NDArray[np.uint32]])

    bounds = assert_type(scene.compute_bounds(), Optional[Bounds])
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


def session_smoke(path: Path) -> None:
    session = assert_type(Session.init(path, asset_root=path, export_root=str(path)), Session)
    token = CancellationToken()
    reader = assert_type(Session.open(str(path), read_only=True, asset_root=path, export_root=path,
                                      cancellation=token), Session)
    assert_type(Session.in_memory(read_only=False), Session)
    assert_type(reader.head(cancellation=token), dict[str, Any])
    request: Mapping[str, Any] = {"tool": "history", "action": "status"}
    raw = '{"tool":"history","action":"status"}'
    assert_type(reader.execute(request, cancellation=token, read_only=True, asset_root=path,
                               export_root=str(path), lock_timeout_ms=50), dict[str, Any])
    assert_type(reader.execute(raw), dict[str, Any])
    assert_type(reader.execute_json(raw, cancellation=token, read_only=True, asset_root=str(path),
                                    export_root=path, lock_timeout_ms=50), str)
    source = "bzi 1\nparam width: length = 20mm\npart block(w: length) -> shape { box(w, 1m, 1m) }\nbody = block(width)"
    assert_type(session.execute({
        "tool": "edit",
        "request_id": "bzi-template",
        "expected_head": "force_latest",
        "ops": [{"op": "replace_recipe", "recipe": source}],
        "outputs": {"checkout_recipe": {"filename": "template.bzi", "template": True, "format": "bzi"}},
    }), dict[str, Any])
    assert_type(session.gc(cancellation=token), dict[str, Any])
    assert_type(session.recover(recreate=True, cancellation=token), dict[str, Any])
    assert_type(Session.describe(), dict[str, Any])
    assert_type(Session.describe("box"), dict[str, Any])
    error: BaoziSessionError = BaoziInvalidInputError("invalid session request")
    assert_type(error.code, str)
    assert_type(error.original_commit_seq, Optional[int])
    assert_type(error.original_commit_id, Optional[str])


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
    assert_type(compiled.cleanup_reports, list[dict[str, Any]])
    for diagnostic in compiled.diagnostics:
        assert_type(diagnostic, model.ModelDiagnostic)
        assert_type(diagnostic.severity, Literal["info", "warning"])
        assert_type(diagnostic.node, Optional[str])
    assert_type(model.Solid.external_part("asset").compile(assets={"asset": scene}), model.CompiledModel)
    error = BaoziModelError("failure")
    assert_type(error.code, str)
    assert_type(error.message, str)
    assert_type(error.node, Optional[str])


def model_text_smoke(scene: Scene, source: str, recipe: str) -> None:
    from baozi3d import ModelBudget, model

    budget = ModelBudget(max_recipe_bytes=32_000)
    text_budget = model.TextParseBudget(max_diagnostics=16, max_call_depth=8, max_eval_steps=8192)
    template_budget = model.TemplateBudget(max_expr_bytes=256)
    params: Mapping[str, ParamValue] = {"size": 2.0}
    check = assert_type(model.check_recipe_bzi(source, params=params, budget=budget,
                                               text_budget=text_budget, template_budget=template_budget),
                        model.TextCheckReport)
    assert_type(model.check_recipe_bzi(source, cli_params=[("size", "2m")]), model.TextCheckReport)
    assert_type(model.check_recipe_bzi(source), model.TextCheckReport)
    assert_type(check["lowered_digest"], Optional[str])
    assert_type(check["dropped_diagnostics"], int)
    assert_type(check["max_dropped_severity"], Optional[Literal["info", "warning", "error"]])
    assert_type(check["stats"]["usage"]["nodes"], int)
    for row in check["diagnostics"]:
        assert_type(row, model.TextDiagnostic)
        assert_type(row["severity"], Literal["info", "warning", "error"])
        assert_type(row["byte_span"], Optional[model.TextByteSpan])
        assert_type(row["line"], Optional[int])
        assert_type(row["column"], Optional[int])
        assert_type(row["loop_iterations"], list[tuple[str, int]])
        assert_type(row["hint"], Optional[str])
    assert_type(model.format_source_bzi(source, budget=budget, text_budget=text_budget), str)
    if TYPE_CHECKING:
        model.check_recipe_bzi(source, cli_params=[("size", 2.0)])  # type: ignore[list-item]
        model.check_recipe_bzi(source, params={}, cli_params=[])  # type: ignore[call-overload]
        model.check_recipe_bzi(source, params={"size": object()})  # type: ignore[dict-item]
        model.format_source_bzi(source, text_budget={"max_unknown": 4})  # type: ignore[arg-type]
    resolved = assert_type(model.parse_bzi_to_recipe_json(source, params={"size": 2.0}, budget=budget), str)
    assert_type(model.format_recipe_bzi(resolved), str)
    assert_type(model.format_recipe_bzi(recipe, params={"size": 2.0}, template=True, budget=budget), str)
    assert_type(model.compile_recipe_text(source, params={"size": 2.0}, budget=budget, engine="exact",
                                         validate_f32_precision=True, smooth_angle_deg=30.0, normal_weighting="face_weighted",
                                         check_coarse_overlap=True, embed_mating_metadata=True,
                                         assets={"scan.glb": scene}, cancellation=CancellationToken()),
                model.CompiledModel)
    cleaned = assert_type(model.Solid.external_part("scan.glb").condition_external([
        {"step": "remove_degenerates"}, {"step": "simplify", "target_ratio": model.ParamRef("ratio")},
    ]), model.Solid)
    fitted = assert_type(cleaned.fit_bounds(target_extent_m=model.ParamRef("size"), ground_y=True), model.Solid)
    assert_type(fitted.collision_proxy(kind="capsule", margin_m=0.05, segments=8), model.Solid)


def hard_surface_smoke(scene: Scene) -> None:
    from baozi3d import model
    from baozi3d._baozi3d import compile_recipe_json

    base = assert_type(model.Solid.box((0.04, 0.02, 0.03)).named("base"), model.Solid)
    cutter = model.Solid.box((0.01, 0.04, 0.01)).named("cutter")
    faces, edges = model.FaceSelector, model.EdgeSelector
    seam = assert_type(edges.and_(edges.on_seam("base", "cutter"), edges.boolean_seam()), model.EdgeSelector)
    rounded = (base - cutter).bevel_edges(seam, 0.0005)
    cap = assert_type(faces.from_part("base") & faces.top() & ~faces.bottom() & ~faces.sides(), model.FaceSelector)
    inset = assert_type(rounded.inset_faces(cap, 0.001, depth=0.0002, individual=True), model.Solid)
    raised = assert_type(inset.extrude_faces(faces.tag("inset_cap"), 0.002, scale=0.9), model.Solid)
    minimum: model.AlignAnchor = "min"
    placed = assert_type(raised.align(base, y=model.AxisAlign(minimum, "max", 0.0005)), model.Solid)
    weighting: model.NormalWeighting = "face_weighted"
    built = assert_type(placed.compile(normal_weighting=weighting), model.CompiledModel)
    assert_type(model.Assembly().add(placed).compile(normal_weighting=weighting), model.CompiledModel)
    assert_type(compile_recipe_json(placed.to_recipe_json(), normal_weighting=weighting), model.CompiledModel)
    mode: model.PreviewMode = "part_id"
    assert_type(built.preview(mode=mode, show_dimensions=True), bytes)
    assert_type(scene.preview(mode="clay", ssao=True, cancellation=CancellationToken()), bytes)
    assert_type(edges.or_(edges.sharp(), edges.vertical(), edges.horizontal(), edges.top_rim(), edges.bottom_rim()),
                model.EdgeSelector)
    if TYPE_CHECKING:
        placed.compile(normal_weighting="uniform")  # type: ignore[arg-type]
        scene.preview(mode="part-id")  # type: ignore[arg-type]


def m2_smoke(path: Path, scene: Scene) -> None:
    from baozi3d import PackUvsOptions, model
    from baozi3d._baozi3d import canonicalize_recipe_json, compile_recipe_json

    packing = PackUvsOptions(source_set=0, destination="new:1", padding_px=4, target_resolution=256,
                             scope="global_scene", texel_density="preserve_relative", allow_rotation=True)
    pipeline = PipelineOptions(pack_uvs=packing)
    assert_type(scene.condition(pack_uvs=packing), Scene)
    assert_type(load_file(path, pipeline=pipeline), ImportReport)
    assert_type(load_bytes("part.glb", b"", pack_uvs=True), ImportReport)

    controls = [(0., 0., 0.), (0., 1., 0.), (0., 2., 0.), (0., 3., 0.)]
    curve = assert_type(model.Path3D.arc(controls[0], 1, (0, 1, 0), (1, 0, 0), 90, 8), model.Path3D)
    assert_type(model.Path3D.cubic_bezier(controls[0], controls[1], controls[2], controls[3], 6), model.Path3D)
    assert_type(model.Path3D.catmull_rom(controls, False, 4), model.Path3D)
    assert_type(model.Path3D.polyline(controls, up_hint=(1, 0, 0), twist_deg=5), model.Path3D)
    assert_type(model.Path3D(controls), model.Path3D)
    profile = model.Profile2D.rect(1, 1)
    assert_type(model.Solid.sweep(profile, curve, scale_end=2), model.Solid)
    n = model.ParamRef("n")
    height = model.ParamRef("height")
    count = assert_type(model.clamp(model.abs_(-n), model.min_(1, 2), model.max_(n, 2)), model.ParamExpr)
    sections = [model.LoftSection(profile), model.LoftSection(profile, translate=(0, height, 0), seam_index=0)]
    body = assert_type(model.Solid.loft(sections, resample_segments=count), model.Solid)
    assert_type(body.shell(0.1, direction="outward", open_faces=model.FaceSelector.all(), expect_non_empty=True),
                model.Solid)
    assert_type(body.deform(model.DeformKind.bend("y", "z", height)), model.Solid)
    assert_type(body.deform(model.DeformKind.twist("x", 30), segments=n), model.Solid)
    assert_type(body.deform(model.DeformKind.taper("y", (1, 1), (1, 2))), model.Solid)
    assert_type(body.bend("x", "z", 20).twist("y", 30).taper("z", (1, 2), (2, 1)), model.Solid)
    edges = model.EdgeSelector
    selected = edges.and_(edges.convex(), edges.all(), edges.or_(edges.dihedral_angle_gt(20),
                          edges.face_tag("rim", "both")), edges.not_(edges.concave()))
    assert_type(body.bevel_edges(selected, height / 10, expect_count=n), model.Solid)
    assert_type(2 * height + model.round(2.5) - model.ceil(1.5) + model.floor(3.9), model.ParamExpr)
    solid = body.with_params(height=model.Param.float(2, min=1), n=model.Param.int(4))
    assert_type(solid.to_template_json(), str)
    assert_type(solid.to_recipe_json(params={"n": 6}), str)
    assert_type(solid.digest(params={"height": 2.5}), str)
    assert_type(solid.compile(params={"n": 6}), model.CompiledModel)
    assembly = model.Assembly(params={"label": model.Param.str("body"), "g": model.Param.bool(False)}).add(
        solid, name=model.ParamRef("label"), ground=model.ParamRef("g"))
    template = assert_type(assembly.to_template_json(), str)
    assert_type(assembly.to_recipe_json(params={"label": "post"}), str)
    assert_type(assembly.digest(params={"n": 5}), str)
    assert_type(assembly.compile(params={"g": True}), model.CompiledModel)
    assert_type(canonicalize_recipe_json(template, params={"n": 8}), tuple[str, str])
    assert_type(compile_recipe_json(template, params={"g": True}), model.CompiledModel)


def m4_smoke() -> None:
    from baozi3d import ModelBudget, model
    from baozi3d._baozi3d import compile_recipe_json

    count = model.ParamRef("count")
    crease = model.CreaseRule(model.EdgeSelector.convex(), 2.0, assertion=12)
    body = assert_type(model.Solid.box((2, 1, 2)).subdivide(count, creases=[crease]), model.Solid)
    heights = assert_type(model.ScalarPattern.sine((1, count)), model.ScalarPattern)
    normal = assert_type(model.Texture.normal_map(16, 16, heights), model.Texture)
    orm = model.Texture.metallic_roughness(16, 16, .8, .4, .2)
    seed = assert_type(model.Param.uint(7, max=2**64 - 1), model.ParamDecl)
    assert_type(seed.type, model.ParamKind)
    brushed = model.Texture.brushed_metal(16, 16, (0, 0, 0, 1), (1, 1, 1, 1), 4,
                                         seed=model.ParamRef("seed"))
    anchor = assert_type(model.SocketRef.anchor(model.ParamRef("anchor")), model.SocketRef)
    socket = assert_type(model.SocketRef.named(model.ParamRef("socket")), model.SocketRef)
    assert_type(model.Attach.socket(anchor, socket), model.Attach)
    assert_type(body.attach(anchor, body, socket), model.Solid)
    block = model.Solid.box((1, 1, 1))
    assert_type(model.Assembly(params={"seed": seed}).add_texture("brushed", brushed)
                .add(block, name="base", material=model.Material(base_color_texture="brushed"))
                .add(block, parent="base", attach=model.Attach.on_top()).compile(params={"seed": 2**64 - 1}),
                model.CompiledModel)
    if TYPE_CHECKING:
        model.Attach.socket(model.ParamRef("anchor"), "bottom_center")  # type: ignore[arg-type]
        model.Assembly().add(body, parent=model.ParamRef("parent"))  # type: ignore[arg-type]
    data_slot = model.TextureSlot("orm", offset=(0.25, 0), rotation_deg=90)
    paint = model.Material(transmission=.2, clearcoat=.8, clearcoat_roughness=.3,
                           ior=1.25, emissive_strength=2, alpha_mode=model.AlphaMode.mask(.4),
                           normal_texture="normal", normal_scale=1.5, metallic_roughness_texture=data_slot,
                           occlusion_texture=data_slot, occlusion_strength=.6)
    rig = model.Skeleton([model.Joint("root"), model.Joint("tip", "root", translate=(0, 1, 0))])
    skin = model.SkinBind.axis_gradient("rig", (0, 1, 0), [(0, "root"), (1, "tip")], smoothstep=True)
    assembly = (model.Assembly(params={"count": model.Param.int(1)})
                .add_texture("orm", orm).add_texture("normal", normal).add_skeleton("rig", rig)
                .add(body, name="base", ground=True, material=paint)
                .add(body, name="hub", parent="base", attach=model.Attach.on_top(), skin=skin)
                .add(body, name="blade", parent="hub", attach=model.Attach.socket("max_x", "min_x"))
                .add_spin("hub", "spin", axis=(0, 1, 0), angle_deg=360)
                .add_motion(model.Motion.spin("hub/tip", "spin", angle_deg=15))
                .add_oscillate("hub/tip", "wave", channel="rotate", amplitude=10)
                .add_orbit("blade", "orbit", center=(-1, 0, 0), samples=32)
                .add_axis_angle_animation("hub", "axis", (1, 0, 0), [(0, 0), (1, 360)])
                .add_euler_animation("hub", "euler", [(0, (0, 0, 0)), (1, (30, 0, 45))], order="zyx"))
    budget: ModelBudget = {
        "max_procedural_keyframes": 128,
        "max_textures": 2,
        "max_texture_dimension": 16,
        "max_total_texture_bytes": 200_000,
    }
    compiled = assert_type(assembly.compile(budget=budget, embed_mating_metadata=True), model.CompiledModel)
    assert_type(body.compile(embed_mating_metadata=True, params={"count": 1}), model.CompiledModel)
    assert_type(compile_recipe_json(assembly.to_recipe_json(), embed_mating_metadata=True), model.CompiledModel)
    relations = assert_type(compiled.mating_relations, tuple[ContactMatingExemption, ...])
    for relation in relations:
        assert_type(relation.target_leaf_nodes, tuple[int, ...])
        assert_type(relation.plane_normal_local, tuple[float, float, float])
        assert_type(relation.expected_gap_meters, float)
        if TYPE_CHECKING:
            relation.reference_node = 0  # type: ignore[misc]
    authored = ContactMatingExemption(target_leaf_nodes=[0], child_leaf_nodes=[1], reference_node=0,
                                      plane_point_local=(0, 0, 0), plane_normal_local=(0, 1, 0),
                                      u_axis_local=(1, 0, 0), v_axis_local=(0, 0, -1),
                                      footprint_min_uv=(-.5, -.5), footprint_max_uv=(.5, .5),
                                      expected_gap_meters=.002)
    audited = assert_type(compiled.audit(pose_at=.25, clip="spin", check_contacts=True,
                                        contact_tolerance=.0001, near_gap=.005, warn_on_near_gap=True), AuditReport)
    assert_type(compiled.scene.audit(pose_at=.25, clip=0, check_contacts=True,
                                    mating_exemptions=(*relations, authored)), AuditReport)
    contacts = assert_type(audited.contacts, Optional[ContactAuditReport])
    if contacts is not None:
        assert_type(contacts.bodies, tuple[ContactBody, ...])
        assert_type(contacts.pairs, tuple[ContactPairReport, ...])
        assert_type(contacts.status_counts, ContactStatusCounts)
        assert_type(contacts.diagnostics, ContactDiagnostics)
        for pair in contacts.pairs:
            assert_type(pair.classification, ContactClassification)
            assert_type(pair.unknown_reason, Optional[ContactUnknownReason])
            assert_type(pair.exempted_mating, bool)
            if TYPE_CHECKING:
                pair.exempted_mating = False  # type: ignore[misc]


def m10_smoke(scene: Scene) -> None:
    from baozi3d import model

    segments = model.ParamRef("segments")
    path = assert_type(model.PathSpec.arc((0, 0, 0), 1, (0, 1, 0), (1, 0, 0), 90, segments), model.PathSpec)
    assert_type(model.PathSpec.cubic_bezier((0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 2, 0), segments), model.PathSpec)
    assert_type(model.PathSpec.catmull_rom([(0, 0, 0), (0, 1, 0)], model.ParamRef("loop"), segments), model.PathSpec)
    solid = assert_type(model.Solid.sweep(model.Profile2D.rect(0.1, 0.1), path,
                                          profile_scale_curve=[(0, 1), (0.5, model.ParamRef("scale")), (1, 1)]),
                        model.Solid)
    uv = assert_type(solid.auto_uv(resolution=128), model.Solid)
    wear = model.EdgeWearSpec((0.8, 0.8, 0.8), 0.2, 1, 30, 0.005, 1)
    cavity = model.CavityAoSpec(0.2, 0.1, 4, 0.1)
    noise = model.RoughnessNoiseSpec(4, 2, 500, model.ParamRef("seed"), 0.05)
    baked = assert_type(uv.bake_surface_maps(edge_wear=wear, cavity_ao=cavity, micro_roughness_noise=noise), model.Solid)
    projector = assert_type(model.DecalProjection.planar((0, 0, 0), (0, 1, 0), (0, 0, 1), 1, 1, 0.05),
                            model.DecalProjection)
    red, white = (1, 0, 0, 1), (1, 1, 1, 1)
    label = assert_type(model.DecalPattern.text("M10", white, 0.05, background=red), model.DecalPattern)
    assert_type(model.DecalPattern.badge(red, white, "A", red), model.DecalPattern)
    assert_type(model.DecalPattern.polyline([(0, 0), (1, 1)], red, 0.05), model.DecalPattern)
    decal = assert_type(baked.project_decal(projector, label, face_selector=model.FaceSelector.all()), model.Solid)
    assert_type(model.Texture.perlin_fbm(16, 16, red, white, 4, 2, 500), model.Texture)
    assert_type(model.Texture.worley_cells(16, 16, red, white, 4, 500), model.Texture)
    assert_type(model.ScalarPattern.perlin_fbm(4, 2, 500), model.ScalarPattern)
    assert_type(model.ScalarPattern.worley(4, 500), model.ScalarPattern)
    assert_type(model.Texture.normal_map(16, 16, model.ScalarPattern.diamond_knurl(4, 6, 500)), model.Texture)
    recipe = (model.Assembly(params={"segments": model.Param.int(8), "scale": model.Param.float(1.2),
                                     "seed": model.Param.uint(7)})
              .add(decal, name="case"))
    assert_type(recipe.compile().preview(mode="shaded", studio_ibl=True, orbit=(30, 15), focus_part="case",
                                         ghost_alpha=0.25, clip_plane=((1, 0, 0), 0.1)), bytes)
    assert_type(scene.preview(clip_plane=([0, 0, 1], 0.2), cancellation=CancellationToken()), bytes)
